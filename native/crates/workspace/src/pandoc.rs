//! Run the same Pandoc executable for the native settings probe and desktop exports.
use serde::Serialize;
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Process {
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Process {
    pub fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            Err("导出已取消".into())
        } else {
            Ok(())
        }
    }
    pub fn cancel(&self) {
        let mut child = self.child.lock().unwrap();
        self.cancelled.store(true, Ordering::Release);
        if let Some(child) = child.as_mut() {
            let _ = child.kill();
        }
    }
    /// Cancellation and publication must observe one another.
    pub fn publish<T>(&self, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let _guard = self.child.lock().unwrap();
        self.check()?;
        action()
    }
}

// Always drain child pipes, but bound retained warning/version output. The child
// remains accessible to cancellation while the waiter polls and reaps it.
fn drain(mut reader: impl Read) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 8192];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(bytes);
        }
        let keep = read.min((1024 * 1024_usize).saturating_sub(bytes.len()));
        bytes.extend_from_slice(&buffer[..keep]);
    }
}
pub fn run(
    job: &Process,
    cmd: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Output, String> {
    let (mut stdin, stdout, stderr) = {
        let mut slot = job.child.lock().unwrap();
        job.check()?;
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("无法运行 Pandoc，请在「设置 → 导出」选择程序：{e}"))?;
        let pipes = (
            child.stdin.take().unwrap(),
            child.stdout.take().unwrap(),
            child.stderr.take().unwrap(),
        );
        *slot = Some(child);
        pipes
    };
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let out = std::thread::spawn(move || drain(stdout));
    let err = std::thread::spawn(move || drain(stderr));
    let started = Instant::now();
    let status = loop {
        let mut slot = job.child.lock().unwrap();
        let child = slot.as_mut().ok_or("Pandoc 进程已结束")?;
        if started.elapsed() > timeout {
            job.cancelled.store(true, Ordering::Release);
            let _ = child.kill();
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                *slot = None;
                break Ok(status);
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                *slot = None;
                break Err(error.to_string());
            }
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(20));
    };
    let written = writer.join().map_err(|_| "Pandoc 输入失败")?;
    let stdout = out
        .join()
        .map_err(|_| "Pandoc 输出失败")?
        .map_err(|e| e.to_string())?;
    let stderr = err
        .join()
        .map_err(|_| "Pandoc 输出失败")?
        .map_err(|e| e.to_string())?;
    job.check()?;
    let status = status?;
    if status.success() {
        written.map_err(|e| e.to_string())?;
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub fn command(path: &str) -> Command {
    let mut cmd = Command::new(resolve_program(path));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

// Detection and conversion must resolve the same executable. A configured path
// is authoritative; otherwise check PATH and standard Windows installer locations.
fn resolve_program(configured: &str) -> PathBuf {
    if !configured.trim().is_empty() {
        return PathBuf::from(configured.trim());
    }
    let name = if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    for variable in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(variable) {
            let candidate = PathBuf::from(dir).join("Pandoc").join(name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(name)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub available: bool,
    pub version: String,
    pub resolved_path: Option<String>,
}

pub fn probe(configured: &str) -> Status {
    probe_with_process(configured, &Process::default())
}

pub fn probe_with_process(configured: &str, process: &Process) -> Status {
    let mut command = command(configured);
    let path = command.get_program().to_string_lossy().into_owned();
    match run(
        process,
        command.arg("--version"),
        Vec::new(),
        Duration::from_secs(10),
    ) {
        Ok(output) if output.status.success() => Status {
            available: true,
            version: String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("Pandoc")
                .to_owned(),
            resolved_path: Some(path),
        },
        _ => Status {
            available: false,
            version: String::new(),
            resolved_path: None,
        },
    }
}
