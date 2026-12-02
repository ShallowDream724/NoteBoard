//! Installs only the updater's verified asset after the current process exits.

pub const UPDATE_EXIT_CODE: i32 = 0x4e42;

pub struct InstallProcess {
    child: Option<std::process::Child>,
}

impl InstallProcess {
    pub fn detach(mut self) {
        self.child.take();
    }
}

impl Drop for InstallProcess {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn arm_install(version: &str, restart: bool) -> Result<InstallProcess, String> {
    let installer = super::staging::prepared_installer(version)?;
    let helper = spawn_helper(&installer.path, restart);
    drop(installer.file);
    helper
}

#[cfg(windows)]
fn spawn_helper(installer: &std::path::Path, restart: bool) -> Result<InstallProcess, String> {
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
    let mut helper = InstallProcess { child: Some(child) };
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
fn spawn_helper(_: &std::path::Path, _: bool) -> Result<InstallProcess, String> {
    Err("自动安装仅适用于 Windows".into())
}

#[cfg(windows)]
const INSTALL_HANDOFF_SCRIPT: &str = include_str!("handoff.ps1");
