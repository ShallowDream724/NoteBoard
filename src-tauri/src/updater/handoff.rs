use crate::state::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tokio::sync::oneshot;

const REQUEST_CLOSE: &str = "nb://update-close-requested";
const CANCEL_CLOSE: &str = "nb://update-close-cancelled";
const COMMIT_CLOSE: &str = "nb://update-close-committing";
pub(crate) const UPDATE_EXIT_CODE: i32 = 0x4e42;
static EXIT_ARMED: AtomicBool = AtomicBool::new(false);
static ACTIVE_CLOSE: Mutex<Option<CloseRequest>> = Mutex::new(None);

struct CloseRequest {
    attempt: String,
    response: Option<(String, oneshot::Sender<bool>)>,
}

pub fn is_exit_armed() -> bool {
    EXIT_ARMED.load(Ordering::Acquire)
}

pub(crate) fn armed_exit_code(code: i32) -> bool {
    code == UPDATE_EXIT_CODE && is_exit_armed()
}

struct UpdateClose {
    app: AppHandle,
    id: String,
    windows: Vec<WebviewWindow>,
    approved: usize,
    committed: bool,
}

impl UpdateClose {
    async fn resolve(&self, window: &WebviewWindow, event: &str) -> Result<bool, String> {
        let (send, receive) = oneshot::channel();
        ACTIVE_CLOSE.lock().unwrap().as_mut().unwrap().response =
            Some((window.label().into(), send));
        self.app
            .emit_to(window.label(), event, &self.id)
            .map_err(|error| error.to_string())?;
        Ok(
            tokio::time::timeout(std::time::Duration::from_secs(1800), receive)
                .await
                .map_err(|_| "等待窗口确认关闭超时")?
                .unwrap_or(false),
        )
    }
}

impl Drop for UpdateClose {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for window in self.windows.iter().take(self.approved) {
            let _ = window.set_enabled(true);
        }
        for window in self.windows.iter().take(self.approved + 1) {
            let _ = self.app.emit_to(window.label(), CANCEL_CLOSE, &self.id);
        }
        *ACTIVE_CLOSE.lock().unwrap() = None;
    }
}

#[tauri::command]
pub fn resolve_update_close(
    window: WebviewWindow,
    attempt: String,
    approved: bool,
) -> Result<(), String> {
    let mut active = ACTIVE_CLOSE.lock().unwrap();
    let active = active
        .as_mut()
        .filter(|active| active.attempt == attempt)
        .ok_or("更新关闭请求已结束")?;
    if active.response.as_ref().map(|response| response.0.as_str()) != Some(window.label()) {
        return Err("此窗口没有等待中的更新关闭请求".into());
    }
    let (_, response) = active.response.take().unwrap();
    if approved {
        if let Err(error) = window.set_enabled(false) {
            let _ = response.send(false);
            return Err(error.to_string());
        }
    }
    if response.send(approved).is_err() && approved {
        let _ = window.set_enabled(true);
    }
    Ok(())
}

pub fn window_destroyed(label: &str) {
    let mut active = ACTIVE_CLOSE.lock().unwrap();
    if let Some(active) = active.as_mut() {
        if active
            .response
            .as_ref()
            .is_some_and(|response| response.0 == label)
        {
            if let Some((_, response)) = active.response.take() {
                let _ = response.send(false);
            }
        }
    }
}

fn ensure_can_close(state: &AppState) -> Result<(), String> {
    if !state.closing_windows.is_empty()
        || state.windows.values().any(|window| !window.is_ready)
        || state.transfers.values().any(|transfer| {
            !matches!(
                transfer.state,
                crate::dto::TransferState::Committed | crate::dto::TransferState::Aborted
            )
        })
    {
        return Err("有窗口正在打开、关闭或迁移文档，请稍后重新启动".into());
    }
    if !state.orphan_requests.is_empty()
        || state.open_requests.values().any(|queue| !queue.is_empty())
    {
        return Err("有文件正在打开，请稍后重新启动".into());
    }
    Ok(())
}

fn confirm_window_set(state: &AppState, windows: &[WebviewWindow]) -> Result<(), String> {
    ensure_can_close(state)?;
    if state.windows.len() != windows.len()
        || windows
            .iter()
            .any(|window| !state.windows.contains_key(window.label()))
    {
        return Err("窗口发生变化，请重试".into());
    }
    Ok(())
}

fn commit_close(
    app: &AppHandle,
    windows: &[WebviewWindow],
) -> Result<Vec<tauri::async_runtime::JoinHandle<()>>, String> {
    let state = app.state::<Mutex<AppState>>();
    let mut state = state.lock().unwrap();
    confirm_window_set(&state, windows)?;
    EXIT_ARMED.store(true, Ordering::Release);
    // This runs on the event loop thread. The close requests queue behind this
    // callback, so all of them are posted before releasing window-owned files.
    for window in windows {
        if let Err(error) = window.close() {
            EXIT_ARMED.store(false, Ordering::Release);
            return Err(error.to_string());
        }
    }
    for window in windows {
        state.mark_closing(window.label());
    }
    drop(state);
    Ok(windows
        .iter()
        .filter_map(|window| crate::fsio::import_history::release_window(window.label()))
        .collect())
}

#[tauri::command]
pub async fn restart_to_update(
    app: AppHandle,
    window: WebviewWindow,
    version: String,
) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("自动安装仅适用于 Windows".into());
    }
    let state = app.state::<Mutex<AppState>>();
    let mut labels = {
        let state = state.lock().unwrap();
        ensure_can_close(&state)?;
        state.windows.keys().cloned().collect::<Vec<_>>()
    };
    if !labels.iter().any(|label| label == window.label()) {
        return Err("当前窗口尚未就绪".into());
    }
    labels.sort_by_key(|label| (label != window.label(), label.clone()));
    let windows = labels
        .iter()
        .map(|label| {
            app.get_webview_window(label)
                .ok_or_else(|| "窗口发生变化，请重试".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let id = uuid::Uuid::new_v4().to_string();
    {
        let mut active = ACTIVE_CLOSE.lock().unwrap();
        if active.is_some() || is_exit_armed() {
            return Err("更新关闭正在进行".into());
        }
        *active = Some(CloseRequest {
            attempt: id.clone(),
            response: None,
        });
    }
    let mut request = UpdateClose {
        app: app.clone(),
        id,
        windows,
        approved: 0,
        committed: false,
    };

    for window in &request.windows {
        crate::window::manager::bring_to_front(window);
        if !request.resolve(window, REQUEST_CLOSE).await? {
            return Ok(());
        }
        request.approved += 1;
    }

    let helper = start_helper(version, true).await?;
    confirm_window_set(&state.lock().unwrap(), &request.windows)?;
    // Explicit discard cleanup waits until every window has accepted.
    for window in &request.windows {
        if !request.resolve(window, COMMIT_CLOSE).await? {
            return Ok(());
        }
    }
    let (complete, wait_for_commit) = oneshot::channel();
    let handle = app.clone();
    let windows = request.windows.clone();
    app.run_on_main_thread(move || {
        let _ = complete.send(commit_close(&handle, &windows));
    })
    .map_err(|error| error.to_string())?;
    let cleanup = wait_for_commit.await.map_err(|_| "无法提交更新关闭")??;
    request.committed = true;
    for task in cleanup {
        let _ = task.await;
    }
    // A file-open launch arriving after commit reserves a new window because
    // the existing windows are closing. Keep the process and that window alive.
    if state
        .lock()
        .unwrap()
        .windows
        .keys()
        .any(|label| !labels.contains(label))
    {
        EXIT_ARMED.store(false, Ordering::Release);
        *ACTIVE_CLOSE.lock().unwrap() = None;
        return Ok(());
    }
    helper.detach();
    let _ = crate::perf::flush_to_disk("update-restart");
    app.exit(UPDATE_EXIT_CODE);
    Ok(())
}

pub async fn normal_exit_installer() -> Option<InstallHelper> {
    if !cfg!(windows) || ACTIVE_CLOSE.lock().unwrap().is_some() || is_exit_armed() {
        return None;
    }
    let version = automatic_version(
        super::commands::prepared_version(),
        &crate::settings::load().updates,
    )?;
    match start_helper(version, false).await {
        Ok(helper) => Some(helper),
        Err(error) => {
            log::warn!("Could not set up update on exit: {error}");
            None
        }
    }
}

fn automatic_version(
    prepared: Option<String>,
    settings: &crate::settings::UpdateSettings,
) -> Option<String> {
    prepared.filter(|version| version != &settings.ignored_version)
}

pub struct InstallHelper {
    child: Option<std::process::Child>,
    version: String,
}

impl InstallHelper {
    pub fn arm(self) -> i32 {
        if automatic_version(
            super::commands::prepared_version(),
            &crate::settings::load().updates,
        )
        .as_deref()
            != Some(&self.version)
        {
            return 0;
        }
        EXIT_ARMED.store(true, Ordering::Release);
        self.detach();
        UPDATE_EXIT_CODE
    }

    fn detach(mut self) {
        self.child.take();
    }
}

impl Drop for InstallHelper {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

async fn start_helper(version: String, restart: bool) -> Result<InstallHelper, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let installer = super::commands::prepared_installer(&version)?;
        let helper = spawn_helper(&installer.path, version, restart);
        // The helper opens a second read lease before acknowledging readiness.
        drop(installer.file);
        helper
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(windows)]
fn spawn_helper(
    installer: &std::path::Path,
    version: String,
    restart: bool,
) -> Result<InstallHelper, String> {
    use std::io::{BufRead, BufReader};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let shell = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").ok_or("无法定位 Windows 安装交接程序")?,
    )
    .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let child = Command::new(shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            INSTALL_HANDOFF_SCRIPT,
        ])
        .env(
            "NOTEBOARD_UPDATE_PARENT_PID",
            std::process::id().to_string(),
        )
        .env("NOTEBOARD_UPDATE_EXIT_CODE", UPDATE_EXIT_CODE.to_string())
        .env("NOTEBOARD_UPDATE_PARENT_EXE", exe)
        .env("NOTEBOARD_UPDATE_INSTALLER", installer)
        .env("NOTEBOARD_UPDATE_RESTART", if restart { "1" } else { "0" })
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|error| format!("无法启动更新交接程序：{error}"))?;
    let mut helper = InstallHelper {
        child: Some(child),
        version,
    };
    let stdout = helper.child.as_mut().unwrap().stdout.take().unwrap();
    let (report, ready) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = report.send(result);
        })
        .map_err(|error| error.to_string())?;
    let line = ready
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|_| "等待更新交接程序超时")?
        .map_err(|error| error.to_string())?;
    match line.trim() {
        "READY" => Ok(helper),
        "NOT_INSTALLED" => Err("当前运行位置与 NoteBoard 安装目录不一致，请手动更新".into()),
        _ => Err("更新交接程序未就绪".into()),
    }
}

#[cfg(not(windows))]
fn spawn_helper(_: &std::path::Path, _: String, _: bool) -> Result<InstallHelper, String> {
    Err("自动安装仅适用于 Windows".into())
}

#[cfg(windows)]
const INSTALL_HANDOFF_SCRIPT: &str = include_str!("handoff.ps1");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_install_requires_prepared_version_that_is_not_skipped() {
        let settings = crate::settings::UpdateSettings {
            ignored_version: "2.0.0".into(),
        };
        assert_eq!(automatic_version(None, &settings), None);
        assert_eq!(automatic_version(Some("2.0.0".into()), &settings), None);
        assert_eq!(
            automatic_version(Some("2.0.1".into()), &settings),
            Some("2.0.1".into())
        );
    }
}
