use cpui::Ui;
use noteboard_update::{DownloadTarget, InstallProcess, UpdateCheckResult};
use std::{
    sync::{
        Arc,
        atomic::{AtomicI32, AtomicU32, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Default)]
pub(super) struct Updates {
    result: Option<UpdateCheckResult>,
    work: Option<mpsc::Receiver<Result<Outcome, String>>>,
    progress: Option<Arc<AtomicU32>>,
    helper: Option<InstallProcess>,
    close_requested: bool,
    exit_signal: Arc<AtomicI32>,
    error: Option<String>,
}

enum Outcome {
    Checked(UpdateCheckResult),
    Prepared,
    Ready(InstallProcess),
}

impl Updates {
    pub(super) fn poll(&mut self) {
        let Some(work) = &self.work else { return };
        let result = match work.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("更新任务已中断。".into()),
        };
        self.work = None;
        self.progress = None;
        match result {
            Ok(Outcome::Checked(release)) => self.result = Some(release),
            Ok(Outcome::Prepared) => {}
            Ok(Outcome::Ready(helper)) => {
                self.helper = Some(helper);
                self.close_requested = true;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        version: &'static str,
        ignored: &str,
    ) -> Option<String> {
        ui.text(format_args!("NoteBoard {version}")).font_semibold();
        if ui.button("发布记录").ghost().clicked()
            && let Err(error) = open_releases()
        {
            self.error = Some(error);
        }
        if ui
            .button("检查更新")
            .outline()
            .disabled(self.work.is_some())
            .clicked()
        {
            self.start(ui, move || {
                run_async(noteboard_update::check_for_updates(version)).map(Outcome::Checked)
            });
        }
        if let Some(progress) = &self.progress {
            ui.text(format_args!(
                "正在校验下载 · {}%",
                progress.load(Ordering::Relaxed)
            ))
            .muted();
        } else if self.work.is_some() {
            ui.text("正在检查更新…").muted();
        }
        if let Some(error) = &self.error {
            let danger = ui.theme().danger;
            ui.text(error).text_color(danger);
        }
        let result = self.result.as_ref()?;
        if result.latest_version.is_empty() {
            ui.text("尚未发布正式版本。").muted();
            return None;
        }
        if !result.update_available {
            ui.text("当前已是最新版本。").muted();
            return None;
        }
        let next = result.latest_version.clone();
        ui.text(format_args!("可用版本 {next}"));
        if ignored == next {
            ui.text("已跳过此版本。").muted();
            return None;
        }
        if result.installer_asset_name.is_none() {
            ui.text("当前版本的安装包尚未提供。").muted();
        } else {
            let is_prepared = noteboard_update::prepared_version().as_deref() == Some(&next);
            if is_prepared {
                if ui
                    .button("重启并更新")
                    .primary()
                    .disabled(self.work.is_some())
                    .clicked()
                {
                    let install_version = next.clone();
                    self.start(ui, move || {
                        noteboard_update::arm_install(&install_version, true).map(Outcome::Ready)
                    });
                }
            } else if ui
                .button("下载更新")
                .outline()
                .disabled(self.work.is_some())
                .clicked()
            {
                let progress = Arc::new(AtomicU32::new(0));
                self.progress = Some(progress.clone());
                let wake = ui.waker();
                let download_version = next.clone();
                self.start(ui, move || {
                    let directory = noteboard_workspace::state_directory()
                        .map_err(|error| error.to_string())?;
                    let target = DownloadTarget::new(directory, move |value| {
                        progress.store(value.percent, Ordering::Relaxed);
                        wake.wake();
                    });
                    run_async(noteboard_update::prepare(target, &download_version))
                        .map(|()| Outcome::Prepared)
                });
            }
        }
        ui.button("跳过此版本")
            .ghost()
            .disabled(self.work.is_some())
            .clicked()
            .then_some(next)
    }

    fn start(
        &mut self,
        ui: &Ui<'_>,
        work: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) {
        self.error = None;
        let wake = ui.waker();
        let (send, receive) = mpsc::channel();
        match thread::Builder::new()
            .name("NoteBoard update".into())
            .spawn(move || {
                let _ = send.send(work());
                wake.wake();
            }) {
            Ok(_) => self.work = Some(receive),
            Err(error) => {
                self.progress = None;
                self.error = Some(error.to_string());
            }
        }
    }

    pub(super) fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_requested)
    }

    pub(super) fn cancel_close(&mut self) {
        self.helper = None;
        self.close_requested = false;
    }

    pub(super) fn commit_exit(&mut self, ignored: &str) {
        let process = self.helper.take().or_else(|| {
            let version =
                noteboard_update::prepared_version().filter(|version| version != ignored)?;
            noteboard_update::arm_install(&version, false).ok()
        });
        if let Some(process) = process {
            process.detach();
            self.exit_signal
                .store(noteboard_update::UPDATE_EXIT_CODE, Ordering::Release);
        }
    }

    pub(super) fn exit_signal(&self) -> Arc<AtomicI32> {
        self.exit_signal.clone()
    }
}

fn open_releases() -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(format!("{}/releases", noteboard_update::GITHUB_REPO_URL))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开发布记录：{error}"))
}

fn run_async<T>(future: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?
        .block_on(future)
}
