use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};

use windows::{
    core::{w, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, RECT},
        Graphics::Gdi::InvalidateRect,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
        UI::WindowsAndMessaging::{
            GetAncestor, GetClassNameW, GetClientRect, GetWindowThreadProcessId, SetPropW, GA_ROOT,
        },
    },
};

#[derive(Clone, Copy)]
pub(super) struct Host {
    hwnd: usize,
    pid: u32,
}

impl Host {
    pub(super) fn authenticate(hwnd: usize) -> Result<Self, String> {
        let pid = creator_process()?;
        let host = Self { hwnd, pid };
        host.client_size()?;

        let host_program = dunce::canonicalize(process_image(pid)?).map_err(|e| e.to_string())?;
        let child_program =
            dunce::canonicalize(std::env::current_exe().map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let name = |path: &std::path::Path| path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let pair = (name(&host_program), name(&child_program));
        if !matches!((pair.0.as_str(), pair.1.as_str()),
             ("noteboard-cpui.exe", "noteboard.exe") | ("noteboard.exe", "noteboard-web.exe"))
            || host_program.parent() != child_program.parent()
        {
            return Err("专用窗口只能由同一安装目录中的 NoteBoard 原生窗口启动".into());
        }
        Ok(host)
    }

    pub(super) fn window(self) -> windows61::Win32::Foundation::HWND {
        windows61::Win32::Foundation::HWND(self.hwnd as *mut _)
    }

    pub(super) fn cancel_close(self) -> Result<(), String> {
        self.client_size()?;
        let host = HWND(self.hwnd as *mut _);
        unsafe {
            // The native process consumes this one-shot flag from its host HWND.
            SetPropW(
                host,
                w!("NoteBoard.Specialty.CloseCancelled"),
                HANDLE(1 as *mut _),
            )
            .map_err(|error| error.to_string())?;
            let _ = InvalidateRect(GetAncestor(host, GA_ROOT), None, false);
        }
        Ok(())
    }

    pub(super) fn client_size(self) -> Result<(u32, u32), String> {
        let hwnd = HWND(self.hwnd as *mut _);
        let mut pid = 0;
        let mut root_pid = 0;
        let mut class = [0_u16; 32];
        let mut rect = RECT::default();
        unsafe {
            let root = GetAncestor(hwnd, GA_ROOT);
            let owner_thread = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let top_thread = GetWindowThreadProcessId(root, Some(&mut root_pid));
            let length = GetClassNameW(hwnd, &mut class) as usize;
            if owner_thread == 0
                || owner_thread != top_thread
                || pid != self.pid
                || root_pid != pid
                || root == hwnd
                || String::from_utf16_lossy(&class[..length]).to_ascii_uppercase() != "STATIC"
            {
                return Err("专用窗口的宿主句柄与启动进程不匹配".into());
            }
            GetClientRect(hwnd, &mut rect).map_err(|err| err.to_string())?;
        }
        Ok((
            (rect.right - rect.left).max(1) as u32,
            (rect.bottom - rect.top).max(1) as u32,
        ))
    }
}

struct KernelHandle(HANDLE);

impl Drop for KernelHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn creator_process() -> Result<u32, String> {
    let snapshot = KernelHandle(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
            .map_err(|err| err.to_string())?,
    );
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        Process32FirstW(snapshot.0, &mut entry).map_err(|err| err.to_string())?;
        loop {
            if entry.th32ProcessID == std::process::id() {
                return Ok(entry.th32ParentProcessID);
            }
            Process32NextW(snapshot.0, &mut entry).map_err(|err| err.to_string())?;
        }
    }
}

fn process_image(pid: u32) -> Result<PathBuf, String> {
    let handle = KernelHandle(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(|err| err.to_string())?,
    );
    let mut path = vec![0_u16; 32_768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_FORMAT(0),
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(PathBuf::from(OsString::from_wide(&path[..length as usize])))
}
