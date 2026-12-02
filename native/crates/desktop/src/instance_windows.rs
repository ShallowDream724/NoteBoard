use std::{
    ffi::{OsStr, OsString, c_void},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    slice,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_INVALID_WINDOW_HANDLE, GetLastError, HANDLE, HWND, LPARAM, LRESULT,
        SetLastError, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    },
    Security::{GetLengthSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
    System::{
        DataExchange::COPYDATASTRUCT,
        LibraryLoader::GetModuleHandleW,
        Threading::{
            CreateEventW, CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex,
            ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, FindWindowExW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW,
        GetWindowThreadProcessId, HWND_MESSAGE, IsIconic, IsWindowVisible, MB_ICONERROR, MSG,
        MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
        SMTO_ERRORONEXIT, SW_RESTORE, SW_SHOW, SendMessageTimeoutW, SetForegroundWindow,
        SetWindowLongPtrW, ShowWindowAsync, WM_APP, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_NCCREATE,
        WNDCLASSW,
    },
};

use super::{Inbox, PushError};

const CLASS: windows_sys::core::PCWSTR = windows_sys::w!("NoteBoardCPUIActivation");
const PROTOCOL: usize = 0x4e42_5031;
const ACCEPTED: usize = 1;
const CLOSING: usize = 2;
const ACTIVATE_WINDOW: u32 = WM_APP + 1;
const MAX_PAYLOAD: usize = 1024 * 1024;
const MAX_PATHS: usize = 4096;
const DELIVERY_LIMIT: Duration = Duration::from_secs(15);

pub(crate) enum Startup {
    Primary(Instance),
    Forwarded,
}

pub(crate) struct Instance {
    inbox: Inbox,
    server: Option<Server>,
    ready: Handle,
    // The calling (UI) thread owns the mutex until the listener has stopped.
    _owner: Ownership,
}

impl Instance {
    pub fn inbox(&self) -> Inbox {
        self.inbox.clone()
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { ResetEvent(self.ready.0) };
        drop(self.server.take());
    }
}

struct Handle(HANDLE);

impl Handle {
    fn checked(raw: HANDLE) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct Ownership(Handle);

impl Drop for Ownership {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0.0) };
    }
}

/// Claim the installed application/profile pair, or submit one launch request
/// to its existing owner. The ready event covers the interval before any CPUI
/// window or subscription has been created.
pub(crate) fn start(paths: &[PathBuf]) -> io::Result<Startup> {
    let scope = scope_key()?;
    let mutex_name = wide(format!("Local\\NoteBoard.CPUI.v1.{scope}.owner"));
    let ready_name = wide(format!("Local\\NoteBoard.CPUI.v1.{scope}.ready"));
    let window_name = wide(format!("NoteBoard.CPUI.v1.{scope}"));
    let mutex = Handle::checked(unsafe { CreateMutexW(null(), 0, mutex_name.as_ptr()) })?;
    let ready = Handle::checked(unsafe { CreateEventW(null(), 1, 0, ready_name.as_ptr()) })?;
    let deadline = Instant::now() + DELIVERY_LIMIT;
    let handles = [mutex.0, ready.0];
    let wait = unsafe {
        WaitForMultipleObjects(
            handles.len() as u32,
            handles.as_ptr(),
            0,
            remaining(deadline)?,
        )
    };
    if wait == WAIT_OBJECT_0 + 1 {
        if forward(&window_name, paths, deadline)? {
            return Ok(Startup::Forwarded);
        }
        // A closing owner can answer before releasing the mutex. A stale ready
        // event can also outlive a just-exited process. Wait for ownership once.
        let wait = unsafe { WaitForSingleObject(mutex.0, remaining(deadline)?) };
        require_ownership(wait)?;
    } else {
        require_ownership(wait)?;
    }
    let owner = Ownership(mutex);
    if unsafe { ResetEvent(ready.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let inbox = Inbox::default();
    let server = Server::spawn(window_name, inbox.clone())?;
    if unsafe { SetEvent(ready.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Startup::Primary(Instance {
        inbox,
        server: Some(server),
        ready,
        _owner: owner,
    }))
}

fn require_ownership(wait: u32) -> io::Result<()> {
    match wait {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(()),
        WAIT_TIMEOUT => Err(timeout()),
        _ => Err(io::Error::last_os_error()),
    }
}

fn timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "等待已运行的 NoteBoard 响应超时。")
}

fn remaining(deadline: Instant) -> io::Result<u32> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(timeout())
    } else {
        Ok(left.as_millis().max(1) as u32)
    }
}

fn forward(window_name: &[u16], paths: &[PathBuf], deadline: Instant) -> io::Result<bool> {
    let hwnd = unsafe { FindWindowExW(HWND_MESSAGE, null_mut(), CLASS, window_name.as_ptr()) };
    if hwnd.is_null() {
        return Ok(false);
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != 0 {
        unsafe { AllowSetForegroundWindow(pid) };
    }
    let mut payload = encode(paths)?;
    let packet = COPYDATASTRUCT {
        dwData: PROTOCOL,
        cbData: payload.len() as u32,
        lpData: payload.as_mut_ptr().cast(),
    };
    let mut ack = 0;
    let wait_ms = remaining(deadline)?;
    let sent = unsafe {
        SetLastError(0);
        SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            0,
            (&packet as *const COPYDATASTRUCT) as LPARAM,
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            wait_ms,
            &mut ack,
        )
    };
    if sent == 0 {
        // Delivery may already have happened. Avoid applying an unconfirmed
        // request a second time in a separately started process.
        let code = unsafe { GetLastError() };
        if code == ERROR_INVALID_WINDOW_HANDLE {
            return Ok(false);
        }
        return Err(if code == 0 {
            timeout()
        } else {
            io::Error::from_raw_os_error(code as i32)
        });
    }
    match ack {
        ACCEPTED => Ok(true),
        CLOSING => Ok(false),
        _ => Err(io::Error::other("已运行的 NoteBoard 未接受这次打开请求。")),
    }
}

struct Server {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn spawn(title: Vec<u16>, inbox: Inbox) -> io::Result<Self> {
        let (send, receive) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("noteboard-activation".into())
            .spawn(move || {
                let result = create_window(&title, &inbox);
                let hwnd = result.as_ref().copied().unwrap_or(0);
                if send.send(result).is_err() {
                    if hwnd != 0 {
                        unsafe { DestroyWindow(hwnd as HWND) };
                    }
                    return;
                }
                if hwnd == 0 {
                    return;
                }
                let mut message = MSG::default();
                while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
                    unsafe { DispatchMessageW(&message) };
                }
                unsafe { DestroyWindow(hwnd as HWND) };
            })?;
        let hwnd = receive
            .recv_timeout(DELIVERY_LIMIT)
            .map_err(|_| timeout())??;
        Ok(Self {
            hwnd,
            thread: Some(thread),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        unsafe { PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn create_window(title: &[u16], inbox: &Inbox) -> io::Result<isize> {
    let module = unsafe { GetModuleHandleW(null()) };
    let class = WNDCLASSW {
        hInstance: module,
        lpfnWndProc: Some(receive_message),
        lpszClassName: CLASS,
        ..WNDCLASSW::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            CLASS,
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            module,
            (inbox as *const Inbox).cast(),
        )
    };
    if hwnd.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(hwnd as isize)
    }
}

unsafe extern "system" fn receive_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NCCREATE => {
            // The listening thread keeps this Inbox alive until after DestroyWindow.
            let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
        }
        WM_COPYDATA => {
            let inbox = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Inbox;
            let packet = lparam as *const COPYDATASTRUCT;
            if inbox.is_null() || packet.is_null() {
                return 0;
            }
            let packet = unsafe { &*packet };
            let len = packet.cbData as usize;
            if packet.dwData != PROTOCOL
                || packet.lpData.is_null()
                || !(4..=MAX_PAYLOAD).contains(&len)
            {
                return 0;
            }
            let bytes = unsafe { slice::from_raw_parts(packet.lpData.cast::<u8>(), len) };
            let Some(paths) = decode(bytes) else { return 0 };
            // Keep window management outside the synchronous WM_COPYDATA dispatch.
            return match unsafe { &*inbox }.push(paths, len) {
                Ok(()) => {
                    unsafe { PostMessageW(hwnd, ACTIVATE_WINDOW, 0, 0) };
                    ACCEPTED as LRESULT
                }
                Err(PushError::Closing) => CLOSING as LRESULT,
                Err(PushError::Full) => 0,
            };
        }
        ACTIVATE_WINDOW => {
            // Minimized windows can miss redraws. Restore after the synchronous delivery returns.
            let inbox = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Inbox;
            if let Some(window) = unsafe { inbox.as_ref() }.and_then(Inbox::window) {
                restore_window(window as HWND);
            }
            return 0;
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn encode(paths: &[PathBuf]) -> io::Result<Vec<u8>> {
    if paths.len() > MAX_PATHS {
        return Err(payload_error());
    }
    let mut bytes = (paths.len() as u32).to_le_bytes().to_vec();
    for path in paths {
        let units: Vec<u16> = path.as_os_str().encode_wide().collect();
        if units.is_empty()
            || units.contains(&0)
            || !path.is_absolute()
            || bytes.len() + 4 + units.len() * 2 > MAX_PAYLOAD
        {
            return Err(payload_error());
        }
        bytes.extend_from_slice(&(units.len() as u32).to_le_bytes());
        bytes.extend(units.into_iter().flat_map(u16::to_le_bytes));
    }
    Ok(bytes)
}

fn decode(mut bytes: &[u8]) -> Option<Vec<PathBuf>> {
    let read_u32 = |bytes: &mut &[u8]| -> Option<usize> {
        let (head, tail) = bytes.split_at_checked(4)?;
        *bytes = tail;
        Some(u32::from_le_bytes(head.try_into().ok()?) as usize)
    };
    let count = read_u32(&mut bytes)?;
    if count > MAX_PATHS {
        return None;
    }
    let mut paths = Vec::with_capacity(count);
    for _ in 0..count {
        let size = read_u32(&mut bytes)?.checked_mul(2)?;
        let (encoded, tail) = bytes.split_at_checked(size)?;
        let units: Vec<_> = encoded
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        if units.contains(&0) {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(&units));
        if !path.is_absolute() {
            return None;
        }
        paths.push(path);
        bytes = tail;
    }
    bytes.is_empty().then_some(paths)
}

fn payload_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "打开请求中的文件路径无效或过多。",
    )
}

fn scope_key() -> io::Result<String> {
    let executable = noteboard_workspace::file_key(&std::env::current_exe()?)?;
    let profile = noteboard_workspace::file_key(&noteboard_workspace::state_directory()?)?;
    Ok(scoped_hash(&user_sid()?, &executable, &profile))
}

fn scoped_hash(sid: &[u8], executable: &Path, profile: &Path) -> String {
    let mut hash = Sha256::new();
    hash.update(b"NoteBoard.CPUI.Activation.v1\0");
    hash.update(sid);
    for path in [executable, profile] {
        hash.update([0, 0]);
        for unit in path.as_os_str().encode_wide() {
            hash.update(unit.to_le_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}

fn user_sid() -> io::Result<Vec<u8>> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Handle(token);
    let mut size = 0;
    unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut size) };
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut words = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            words.as_mut_ptr().cast::<c_void>(),
            size,
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // The token's returned SID points into the aligned caller-owned buffer.
    let sid = unsafe {
        words
            .as_ptr()
            .cast::<TOKEN_USER>()
            .as_ref()
            .unwrap()
            .User
            .Sid
    };
    let length = unsafe { GetLengthSid(sid) } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { slice::from_raw_parts(sid.cast::<u8>(), length) }.to_vec())
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

pub(crate) fn bring_to_front() {
    let Some(hwnd) = crate::platform::window_handle().map(|value| value as HWND) else {
        return;
    };
    restore_window(hwnd);
}

fn restore_window(hwnd: HWND) {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != std::process::id() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOW);
        }
        SetForegroundWindow(hwnd);
    }
}

pub(crate) fn show_error(error: &io::Error) {
    let message = wide(format!("无法启动 NoteBoard 或打开文件。\n{error}"));
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            windows_sys::w!("NoteBoard"),
            MB_ICONERROR,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_paths_and_empty_launch_are_validated_on_the_wire() {
        let paths = vec![
            PathBuf::from(r"C:\笔记 文件\暑期 📝.nb"),
            PathBuf::from(r"D:\引用\数据.csv"),
        ];
        let payload = encode(&paths).unwrap();
        assert_eq!(decode(&payload), Some(paths));
        assert_eq!(decode(&encode(&[]).unwrap()), Some(vec![]));
        assert!(decode(&payload[..payload.len() - 1]).is_none());
        assert!(encode(&[PathBuf::from("relative.md")]).is_err());
        let mut trailing = payload;
        trailing.push(0);
        assert!(decode(&trailing).is_none());
    }

    #[test]
    fn activation_keys_separate_users_profiles_and_installations() {
        let app = Path::new(r"C:\Apps\NoteBoard.exe");
        let other_app = Path::new(r"D:\Apps\NoteBoard.exe");
        let profile = Path::new(r"C:\User\NoteBoard\CPUI");
        let private = Path::new(r"C:\QA\NoteBoard\CPUI");
        let scope = scoped_hash(b"user-a", app, profile);
        assert_ne!(scope, scoped_hash(b"user-b", app, profile));
        assert_ne!(scope, scoped_hash(b"user-a", other_app, profile));
        assert_ne!(scope, scoped_hash(b"user-a", app, private));
    }
}
