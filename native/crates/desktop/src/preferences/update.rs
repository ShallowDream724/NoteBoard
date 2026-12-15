use super::layout;
use cpui::{IconName, Ui};
use noteboard_update::{DownloadTarget, InstallProcess, UpdateCheckResult};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicI32, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const START_DELAY: Duration = Duration::from_secs(3);
const PERIOD: Duration = Duration::from_secs(30 * 60);
const MAX_BACKOFF: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_RATE_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);
const NETWORK_POLL: Duration = Duration::from_secs(15);

#[derive(Clone, Default)]
pub(super) struct Updates(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    allow_install: bool,
    schedule: Option<Schedule>,
    rate_limit: Option<Instant>,
    result: Option<UpdateCheckResult>,
    task: Option<Task>,
    install: Installation,
    helper: Option<InstallProcess>,
    close_requested: bool,
    exit_signal: Arc<AtomicI32>,
    check_error: Option<String>,
    link_error: Option<String>,
}

#[derive(Default)]
enum Installation {
    #[default]
    Idle,
    Ready,
    DownloadFailed(String),
    RestartFailed(String),
}

struct Task {
    kind: Kind,
    response: mpsc::Receiver<Result<Outcome, String>>,
}

enum Kind {
    Check,
    Connectivity,
    Download(Arc<AtomicU32>),
    Restart,
}

enum Outcome {
    Checked(UpdateCheckResult),
    Offline,
    Connectivity(bool),
    Prepared,
    Ready(InstallProcess),
}

struct Schedule {
    check_at: Instant,
    probe_at: Option<Instant>,
    was_offline: bool,
    consecutive_failures: u32,
}

impl Schedule {
    fn new(now: Instant) -> Self {
        Self {
            check_at: now + START_DELAY,
            probe_at: None,
            was_offline: false,
            consecutive_failures: 0,
        }
    }

    fn success(&mut self, now: Instant) {
        self.check_at = now + PERIOD;
        self.probe_at = None;
        self.was_offline = false;
        self.consecutive_failures = 0;
    }

    fn failure(&mut self, now: Instant, rate_limit: Option<Instant>, network_error: bool) {
        self.consecutive_failures = (self.consecutive_failures + 1).min(5);
        let retry = PERIOD.saturating_mul(1 << (self.consecutive_failures - 1));
        self.check_at = later(now + retry.min(MAX_BACKOFF), rate_limit);
        self.probe_at = network_error.then_some(now + NETWORK_POLL);
        self.was_offline = false;
    }

    fn offline(&mut self, now: Instant, rate_limit: Option<Instant>) {
        self.check_at = later(now + MAX_BACKOFF, rate_limit);
        self.probe_at = Some(now + NETWORK_POLL);
        self.was_offline = true;
    }

    fn connectivity(&mut self, now: Instant, online: bool, rate_limit: Option<Instant>) {
        if self.was_offline && online {
            self.check_at = self.check_at.min(later(now + START_DELAY, rate_limit));
            self.probe_at = None;
        } else {
            self.probe_at = Some(now + NETWORK_POLL);
        }
        self.was_offline = !online;
    }
}

impl Updates {
    pub(super) fn new(restore: bool) -> Self {
        let enabled = restore
            && cfg!(windows)
            && !cfg!(test)
            && std::env::var_os("NOTEBOARD_DISABLE_AUTO_UPDATE").as_deref()
                != Some(std::ffi::OsStr::new("1"));
        Self(Rc::new(RefCell::new(State {
            allow_install: enabled,
            schedule: enabled.then(|| Schedule::new(Instant::now())),
            ..State::default()
        })))
    }

    pub(super) fn tick(&self, ui: &mut Ui<'_>, ignored: &str) {
        self.0.borrow_mut().tick(ui, ignored);
    }

    pub(super) fn ui(&self, ui: &mut Ui<'_>, ignored: &str) -> Option<String> {
        self.0.borrow_mut().ui(ui, ignored)
    }

    /// Returns whether the user requested update details in Settings.
    pub(super) fn status(&self, ui: &mut Ui<'_>, ignored: &str) -> bool {
        self.0.borrow_mut().status(ui, ignored)
    }

    pub(super) fn take_close_request(&self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().close_requested)
    }

    pub(super) fn restart_armed(&self) -> bool {
        self.0.borrow().helper.is_some()
    }

    pub(super) fn cancel_close(&self) {
        self.0.borrow_mut().cancel_restart();
    }

    pub(super) fn commit_exit(&self, ignored: &str) {
        let mut state = self.0.borrow_mut();
        if !state.allow_install {
            return;
        }
        if state
            .result
            .as_ref()
            .is_some_and(|release| release.latest_version == ignored)
        {
            state.helper = None;
            return;
        }
        let process = state.helper.take().or_else(|| {
            let version =
                noteboard_update::prepared_version().filter(|version| version != ignored)?;
            noteboard_update::arm_install(&version, false).ok()
        });
        if let Some(process) = process {
            process.detach();
            state
                .exit_signal
                .store(noteboard_update::UPDATE_EXIT_CODE, Ordering::Release);
        }
    }

    pub(super) fn exit_signal(&self) -> Arc<AtomicI32> {
        self.0.borrow().exit_signal.clone()
    }
}

impl State {
    fn tick(&mut self, ui: &mut Ui<'_>, ignored: &str) {
        let now = Instant::now();
        if let Some(task) = &self.task {
            let result = match task.response.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("更新任务已中断，请重试。".into()),
            };
            let task = self.task.take().expect("polled task");
            self.complete(task.kind, result, now);
        }
        if self.helper.is_some() {
            return;
        }
        if self.may_prepare(ignored) {
            self.download(ui);
            return;
        }
        let Some(schedule) = &self.schedule else {
            return;
        };
        let check_at = later(schedule.check_at, self.rate_limit);
        if now >= check_at {
            self.check(ui, now);
        } else if schedule.probe_at.is_some_and(|probe| now >= probe) {
            self.start(ui, Kind::Connectivity, || {
                Ok(Outcome::Connectivity(noteboard_update::network_available()))
            });
        } else {
            let next = schedule
                .probe_at
                .map_or(check_at, |probe| probe.min(check_at));
            ui.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn complete(&mut self, kind: Kind, result: Result<Outcome, String>, now: Instant) {
        match result {
            Ok(Outcome::Checked(release)) => {
                self.check_error = None;
                self.rate_limit = None;
                if let Some(schedule) = &mut self.schedule {
                    schedule.success(now);
                }
                if !same_asset(self.result.as_ref(), &release)
                    || matches!(
                        self.install,
                        Installation::Ready | Installation::RestartFailed(_)
                    ) && noteboard_update::prepared_version().as_deref()
                        != Some(&release.latest_version)
                {
                    self.install = Installation::Idle;
                }
                self.result = Some(release);
            }
            Ok(Outcome::Offline) => {
                self.check_error = Some("网络离线，恢复连接后可检查更新。".into());
                if let Some(schedule) = &mut self.schedule {
                    schedule.offline(now, self.rate_limit);
                }
            }
            Ok(Outcome::Connectivity(online)) => {
                if let Some(schedule) = &mut self.schedule {
                    schedule.connectivity(now, online, self.rate_limit);
                }
            }
            Ok(Outcome::Prepared) => self.install = Installation::Ready,
            Ok(Outcome::Ready(helper)) => {
                self.helper = Some(helper);
                self.close_requested = true;
            }
            Err(error) => match kind {
                Kind::Check => {
                    self.rate_limit =
                        rate_limit_delay(&error, SystemTime::now()).map(|delay| now + delay);
                    if let Some(schedule) = &mut self.schedule {
                        schedule.failure(
                            now,
                            self.rate_limit,
                            error.starts_with("update_error:network:"),
                        );
                    }
                    self.check_error = Some(check_message(&error));
                }
                Kind::Connectivity => {
                    if let Some(schedule) = &mut self.schedule {
                        schedule.probe_at = Some(now + NETWORK_POLL);
                    }
                }
                Kind::Download(_) => {
                    self.install = Installation::DownloadFailed(operation_message(error))
                }
                Kind::Restart
                    if error == "update_error:installer_unavailable"
                        || error.starts_with("update_error:installer_invalid:") =>
                {
                    self.install = Installation::DownloadFailed(operation_message(error));
                }
                Kind::Restart => self.install = Installation::RestartFailed(error),
            },
        }
    }

    fn can_download(&self, ignored: &str) -> bool {
        self.allow_install
            && self
                .result
                .as_ref()
                .is_some_and(|result| result.latest_version != ignored && has_installer(result))
    }

    fn may_prepare(&self, ignored: &str) -> bool {
        matches!(self.install, Installation::Idle) && self.can_download(ignored)
    }

    fn check(&mut self, ui: &Ui<'_>, now: Instant) {
        if self.rate_limit.is_some_and(|until| now < until) {
            return;
        }
        self.check_error = None;
        self.start(ui, Kind::Check, || {
            if !noteboard_update::network_available() {
                return Ok(Outcome::Offline);
            }
            run_async(noteboard_update::check_for_updates(super::version())).map(Outcome::Checked)
        });
    }

    fn download(&mut self, ui: &Ui<'_>) {
        let version = self
            .result
            .as_ref()
            .expect("offered installer")
            .latest_version
            .clone();
        let progress = Arc::new(AtomicU32::new(0));
        let wake = ui.waker();
        self.start(ui, Kind::Download(progress.clone()), move || {
            let directory =
                noteboard_workspace::state_directory().map_err(|error| error.to_string())?;
            let target = DownloadTarget::new(directory, move |value| {
                progress.store(value.percent, Ordering::Relaxed);
                wake.wake();
            });
            run_async(noteboard_update::prepare(target, &version)).map(|()| Outcome::Prepared)
        });
    }

    fn restart(&mut self, ui: &Ui<'_>) {
        let version = self
            .result
            .as_ref()
            .expect("prepared installer")
            .latest_version
            .clone();
        self.start(ui, Kind::Restart, move || {
            noteboard_update::arm_install(&version, true).map(Outcome::Ready)
        });
    }

    fn busy(&self) -> bool {
        self.task.is_some() || self.helper.is_some()
    }

    fn cancel_restart(&mut self) {
        self.helper = None;
        self.close_requested = false;
        if matches!(
            self.task.as_ref().map(|task| &task.kind),
            Some(Kind::Restart)
        ) {
            self.task = None;
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>, ignored: &str) -> Option<String> {
        ui.column().w_fill().gap(12).children(|ui| {
            let size = ui.theme().font_size;
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                let edge = (size * 3.).round();
                ui.image(crate::file_icons::logo()).size(edge, edge);
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text("NoteBoard").text_size(size + 3.).font_semibold();
                    ui.text(format_args!("版本 {}", super::version()))
                        .muted()
                        .text_sm()
                        .selectable();
                });
            });
            self.update_controls(ui, ignored)
        })
    }

    fn update_controls(&mut self, ui: &mut Ui<'_>, ignored: &str) -> Option<String> {
        let now = Instant::now();
        let checking = matches!(self.task.as_ref().map(|task| &task.kind), Some(Kind::Check));
        ui.row()
            .items_center()
            .w_fill()
            .flex_wrap()
            .gap(6)
            .children(|ui| {
                if ui
                    .button("检查更新")
                    .outline()
                    .small()
                    .loading(checking)
                    .disabled(self.busy() || self.rate_limit.is_some_and(|until| now < until))
                    .clicked()
                {
                    self.check(ui, now);
                }
                if ui
                    .button("发布记录")
                    .icon_end(IconName::ExternalLink)
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.link_error = open_releases().err();
                }
            });
        for error in [self.check_error.as_deref(), self.link_error.as_deref()]
            .into_iter()
            .flatten()
        {
            let danger = ui.theme().danger;
            ui.text(error).text_sm().text_color(danger).w_fill();
        }
        let result = self.result.as_ref()?;
        if result.latest_version.is_empty() || !result.update_available {
            if !checking && self.check_error.is_none() {
                layout::hint(
                    ui,
                    if result.latest_version.is_empty() {
                        "尚未发布正式版本。"
                    } else {
                        "当前已是最新版本。"
                    },
                );
            }
            return None;
        }
        let latest = result.latest_version.clone();
        let mut skip = ignored == latest;
        ui.row()
            .w_fill()
            .items_center()
            .flex_wrap()
            .gap(12)
            .children(|ui| {
                ui.text(format_args!("可用版本 {latest}"));
                ui.checkbox(&mut skip, "跳过此版本");
            });
        if skip != (ignored == latest) {
            if skip {
                self.cancel_restart();
            }
            return Some(if skip { latest } else { String::new() });
        }
        if skip {
            return None;
        } else if !has_installer(result) {
            layout::hint(ui, "此版本的安装包尚未提供。");
        } else if self.allow_install {
            self.install_controls(ui);
        }
        None
    }

    fn install_controls(&mut self, ui: &mut Ui<'_>) {
        if let Some(Kind::Download(progress)) = self.task.as_ref().map(|task| &task.kind) {
            let percent = progress.load(Ordering::Relaxed).min(100);
            ui.row().w_fill().gap(10).items_center().children(|ui| {
                ui.text(format_args!("正在下载并校验 · {percent}%"))
                    .text_sm()
                    .muted();
                ui.progress(f64::from(percent) / 100.).w_fill();
            });
            return;
        }
        if self.helper.is_some()
            || matches!(
                self.task.as_ref().map(|task| &task.kind),
                Some(Kind::Restart)
            )
        {
            layout::hint(ui, "正在准备重启…");
            return;
        }
        let busy = self.busy();
        match &self.install {
            Installation::Ready | Installation::RestartFailed(_) => {
                if let Installation::RestartFailed(error) = &self.install {
                    let danger = ui.theme().danger;
                    ui.text(error).text_sm().text_color(danger).w_fill();
                }
                if ui
                    .button("重启更新")
                    .primary()
                    .small()
                    .disabled(busy)
                    .clicked()
                {
                    self.restart(ui);
                }
            }
            Installation::DownloadFailed(error) => {
                let danger = ui.theme().danger;
                ui.text(error).text_sm().text_color(danger).w_fill();
                if ui
                    .button("重试下载")
                    .outline()
                    .small()
                    .disabled(busy)
                    .clicked()
                {
                    self.download(ui);
                }
            }
            Installation::Idle => {}
        }
    }

    fn status(&mut self, ui: &mut Ui<'_>, ignored: &str) -> bool {
        let Some(result) = self.result.as_ref().filter(|release| {
            release.update_available && release.latest_version != ignored && self.allow_install
        }) else {
            return false;
        };
        if self.helper.is_some()
            || matches!(
                self.task.as_ref().map(|task| &task.kind),
                Some(Kind::Restart)
            )
        {
            ui.text("正在准备重启…").text_size(12).muted();
            return false;
        }
        if let Some(Kind::Download(progress)) = self.task.as_ref().map(|task| &task.kind) {
            return ui
                .button(format!("更新 · {}%", progress.load(Ordering::Relaxed)))
                .small()
                .ghost()
                .tooltip("查看更新详情")
                .clicked();
        }
        if matches!(self.install, Installation::Ready) {
            if ui
                .button("重启更新")
                .small()
                .ghost()
                .disabled(self.busy())
                .clicked()
            {
                self.restart(ui);
            }
            return false;
        }
        let label = match self.install {
            Installation::DownloadFailed(_) => "更新下载失败",
            Installation::RestartFailed(_) => "更新安装失败",
            _ if !has_installer(result) => "发现新版本",
            _ => return false,
        };
        ui.button(label)
            .small()
            .ghost()
            .tooltip("查看更新详情")
            .clicked()
    }

    fn start(
        &mut self,
        ui: &Ui<'_>,
        kind: Kind,
        work: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) {
        debug_assert!(self.task.is_none());
        let wake = ui.waker();
        let (send, response) = mpsc::channel();
        match thread::Builder::new()
            .name("NoteBoard update".into())
            .spawn(move || {
                if send.send(work()).is_ok() {
                    wake.wake();
                }
            }) {
            Ok(_) => self.task = Some(Task { kind, response }),
            Err(error) => {
                self.complete(kind, Err(error.to_string()), Instant::now());
                ui.waker().wake();
            }
        }
    }
}

fn later(time: Instant, other: Option<Instant>) -> Instant {
    other.map_or(time, |other| time.max(other))
}

fn has_installer(result: &UpdateCheckResult) -> bool {
    result.update_available
        && !result.latest_version.is_empty()
        && result.installer_asset_name.is_some()
        && result.installer_download_url.is_some()
        && result.installer_size.is_some_and(|size| size > 0)
}

fn same_asset(previous: Option<&UpdateCheckResult>, current: &UpdateCheckResult) -> bool {
    has_installer(current)
        && previous.is_some_and(|previous| {
            previous.latest_version == current.latest_version
                && previous.installer_asset_name == current.installer_asset_name
                && previous.installer_download_url == current.installer_download_url
                && previous.installer_size == current.installer_size
        })
}

fn rate_limit_delay(error: &str, wall: SystemTime) -> Option<Duration> {
    if error == "update_error:rate_limited" {
        return Some(PERIOD);
    }
    let reset = error
        .strip_prefix("update_error:rate_limited:")?
        .parse::<u64>()
        .ok()?;
    let now = wall.duration_since(UNIX_EPOCH).unwrap_or_default();
    Some(
        Duration::from_secs(reset)
            .saturating_sub(now)
            .min(MAX_RATE_LIMIT),
    )
}

fn check_message(error: &str) -> String {
    let reason = error.strip_prefix("update_error:").unwrap_or(error);
    match reason.split(':').next().unwrap_or(reason) {
        "rate_limited" => "GitHub API 访问频次已达上限，请稍后重试。".into(),
        "forbidden" => "GitHub API 拒绝访问，请检查代理网络或前往发布页。".into(),
        "network" => "无法连接 GitHub，请检查网络或代理后重试。".into(),
        _ => format!("检查更新失败：{reason}"),
    }
}

fn operation_message(error: String) -> String {
    if error == "update_error:installer_unavailable" {
        return "安装包暂不可用，请重新检查更新。".into();
    }
    error
        .strip_prefix("update_error:installer_invalid:")
        .or_else(|| error.strip_prefix("update_error:prepare:"))
        .map(str::to_owned)
        .unwrap_or(error)
}

fn open_releases() -> Result<(), String> {
    crate::platform::open_link(&format!("{}/releases", noteboard_update::GITHUB_REPO_URL))
}

fn run_async<T>(future: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?
        .block_on(future)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_update_waits_and_backs_off_until_a_success() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        assert_eq!(schedule.check_at - now, Duration::from_secs(3));
        for minutes in [30, 60, 120, 240, 360, 360] {
            schedule.failure(now, None, false);
            assert_eq!(schedule.check_at - now, Duration::from_secs(minutes * 60));
        }
        schedule.success(now);
        assert_eq!(schedule.check_at - now, PERIOD);
        assert_eq!(schedule.consecutive_failures, 0);
        assert!(schedule.probe_at.is_none());
    }

    #[test]
    fn reconnect_rechecks_early_without_bypassing_rate_limits() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        let blocked = start + Duration::from_secs(600);
        schedule.offline(start, Some(blocked));
        assert_eq!(schedule.probe_at, Some(start + NETWORK_POLL));
        schedule.connectivity(start + NETWORK_POLL, false, Some(blocked));
        schedule.connectivity(start + 2 * NETWORK_POLL, true, Some(blocked));
        assert_eq!(schedule.check_at, blocked);
        assert!(schedule.probe_at.is_none());

        let epoch = UNIX_EPOCH + Duration::from_secs(10);
        assert_eq!(
            rate_limit_delay("update_error:rate_limited:25", epoch),
            Some(Duration::from_secs(15))
        );
        assert_eq!(
            rate_limit_delay("update_error:rate_limited:1000000", epoch),
            Some(MAX_RATE_LIMIT)
        );
    }

    #[test]
    fn failed_check_retains_offer_and_skips_the_ignored_version() {
        let now = Instant::now();
        let mut state = State {
            allow_install: true,
            ..State::default()
        };
        let release = UpdateCheckResult {
            latest_version: "1.0.6".into(),
            update_available: true,
            installer_asset_name: Some("NoteBoard_1.0.6_x64-setup.exe".into()),
            installer_download_url: Some("https://example.invalid/fixture.exe".into()),
            installer_size: Some(42),
            ..UpdateCheckResult::default()
        };
        state.complete(Kind::Check, Ok(Outcome::Checked(release)), now);
        state.complete(Kind::Check, Err("update_error:network:fixture".into()), now);
        assert!(state.check_error.is_some());
        assert_eq!(state.result.as_ref().unwrap().latest_version, "1.0.6");
        assert!(!state.may_prepare("1.0.6"));
        assert!(state.may_prepare("1.0.5"));
        state.complete(
            Kind::Download(Arc::default()),
            Err("update_error:prepare:fixture".into()),
            now,
        );
        assert!(!state.may_prepare("1.0.5"));
        assert!(matches!(state.install, Installation::DownloadFailed(_)));
        assert!(!Updates::new(false).0.borrow().allow_install);
    }
}
