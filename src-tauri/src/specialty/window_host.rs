use std::{ffi::OsString, num::NonZeroU32, os::windows::ffi::OsStringExt, path::PathBuf};

use windows::{
    core::{w, PCWSTR, PWSTR},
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
            GetAncestor, GetClassNameW, GetClientRect, GetPropW, GetWindowThreadProcessId, RemovePropW,
            SetPropW, GA_ROOT,
        },
    },
};

const BOARD_PRESENTATION: PCWSTR = w!("NoteBoard.Specialty.BoardPresentation");
const BOARD_SWITCH_TAB: PCWSTR = w!("NoteBoard.Specialty.BoardSwitchTab");
const UPDATE_CLOSE_READY: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseReady");
const UPDATE_CLOSE_REQUEST: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseRequest");
const UPDATE_CLOSE_REPLY: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseReply");

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum UpdateClosePhase {
    Prepare,
    Abort,
    Commit,
}

#[derive(Clone, Copy, serde::Serialize)]
pub(super) struct UpdateCloseCommand {
    pub(super) token: u32,
    pub(super) phase: UpdateClosePhase,
}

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
        self.signal(w!("NoteBoard.Specialty.CloseCancelled"), Some(1))
    }

    pub(super) fn image_painted(self) -> Result<(), String> {
        self.signal(w!("NoteBoard.Specialty.ImagePainted"), Some(1))
    }

    pub(super) fn update_close_ready(self) -> Result<(), String> {
        self.signal(UPDATE_CLOSE_READY, Some(1))
    }

    pub(super) fn document_saved(self) -> Result<(), String> {
        self.signal(w!("NoteBoard.Specialty.DocumentSaved"), Some(1))
    }

    pub(super) fn update_close_command(self) -> Result<Option<UpdateCloseCommand>, String> {
        self.client_size()?;
        let request = unsafe { GetPropW(HWND(self.hwnd as *mut _), UPDATE_CLOSE_REQUEST) }.0 as usize;
        let phase = match request & 7 {
            1 => UpdateClosePhase::Prepare,
            2 => UpdateClosePhase::Abort,
            3 => UpdateClosePhase::Commit,
            _ => return Ok(None),
        };
        let token = (request >> 3) as u32;
        Ok(Some(UpdateCloseCommand { token, phase }))
    }

    pub(super) fn update_close_reply(
        self,
        token: u32,
        approved: bool,
        image: bool,
    ) -> Result<(), String> {
        let Some(command) = self
            .update_close_command()?
            .filter(|command| command.token == token)
        else {
            return Ok(());
        };
        let reply = match command.phase {
            UpdateClosePhase::Prepare if approved && image => 4,
            UpdateClosePhase::Prepare if approved => 1,
            UpdateClosePhase::Prepare => 2,
            UpdateClosePhase::Abort if !approved => 3,
            _ => return Ok(()),
        };
        self.signal(UPDATE_CLOSE_REPLY, Some(((token as usize) << 3) | reply))
    }

    pub(super) fn set_board_presentation(self, request: Option<NonZeroU32>) -> Result<(), String> {
        self.signal(BOARD_PRESENTATION, request.map(|value| value.get() as usize))
    }

    pub(super) fn board_presentation(self) -> Option<NonZeroU32> {
        self.client_size().ok()?;
        let value = unsafe { GetPropW(HWND(self.hwnd as *mut _), BOARD_PRESENTATION) };
        NonZeroU32::new(u32::try_from(value.0 as usize).ok()?)
    }

    pub(super) fn switch_board_tab(self, reverse: bool) -> Result<(), String> {
        self.signal(BOARD_SWITCH_TAB, Some(if reverse { 1 } else { 2 }))
    }

    fn signal(self, property: PCWSTR, value: Option<usize>) -> Result<(), String> {
        self.client_size()?;
        let host = HWND(self.hwnd as *mut _);
        unsafe {
            if let Some(value) = value {
                SetPropW(host, property, HANDLE(value as *mut _)).map_err(|error| error.to_string())?;
            } else {
                let _ = RemovePropW(host, property);
            }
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
