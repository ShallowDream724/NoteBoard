use std::{
    cell::Cell,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, mpsc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::{
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                DestroyWindow, FindWindowExW, GetPropW, GetWindowThreadProcessId,
                GA_ROOT, GUITHREADINFO, GetAncestor, GetForegroundWindow, GetGUIThreadInfo,
                IsChild, IsIconic, IsWindowVisible, PostMessageW, RemovePropW,
                SW_HIDE, SW_SHOWNA, SWP_ASYNCWINDOWPOS,
                SWP_NOACTIVATE, SWP_NOZORDER, SetPropW, SetWindowPos, ShowWindow, WM_CLOSE,
            },
        },
    },
    core::{PCWSTR, w},
};

use crate::{OverlayHost, PreviewBounds, host};

const EXPORT_RESULT_NAME: &str = "result.json";
const DOCUMENT_SAVED: PCWSTR = w!("NoteBoard.Specialty.DocumentSaved");
const MAX_EXPORT_RESULT_BYTES: u64 = 8 * 1024 * 1024;
const BOARD_PRESENTATION: PCWSTR = w!("NoteBoard.Specialty.BoardPresentation");
const BOARD_SWITCH_TAB: PCWSTR = w!("NoteBoard.Specialty.BoardSwitchTab");
const IMAGE_PAINTED: PCWSTR = w!("NoteBoard.Specialty.ImagePainted");
const UPDATE_CLOSE_READY: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseReady");
const UPDATE_CLOSE_REQUEST: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseRequest");
const UPDATE_CLOSE_REPLY: PCWSTR = w!("NoteBoard.Specialty.UpdateCloseReply");

#[derive(Clone, Copy)]
pub enum UpdateCloseAction {
    Prepare = 1,
    Abort = 2,
    Commit = 3,
}

pub enum UpdateCloseReply {
    Approved { image: bool },
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PrintKind {
    Markdown,
    Noteboard,
}

/// Immutable contents of the active editor. Native snapshots use the usual
/// on-disk NB representation; the original path supplies asset resolution.
#[derive(Serialize)]
pub struct PrintSnapshot<'a> {
    pub title: &'a str,
    pub path: Option<&'a Path>,
    pub kind: PrintKind,
    pub source: &'a str,
}

#[derive(Deserialize)]
pub struct ExportResult {
    pub path: PathBuf,
    pub warnings: Option<String>,
}

/// Hosts a dedicated stable NoteBoard editor or export window. Keep the
/// surface until the child process exits to honor its save-before-close flow.
pub struct SpecialtySurface {
    parent: HWND,
    host: HWND,
    clip: host::Clip,
    shared: Arc<ChildState>,
    bounds: Cell<PreviewBounds>,
    visible: Cell<bool>,
    placement: Cell<Option<(HWND, i32, i32)>>,
}

#[derive(Default)]
struct ChildState {
    process_id: AtomicU32,
    exited: AtomicBool,
    close_requested: AtomicBool,
    standby_claimed: AtomicBool,
    error: Mutex<Option<String>>,
    export: Mutex<Option<ExportResult>>,
    document_reply: Mutex<Option<tempfile::TempDir>>,
}

/// A WebView with no target or file access. Consuming it assigns it to one
/// image for the rest of its lifetime. Dropping it closes the empty pipe.
pub struct ImageStandby {
    assign: mpsc::Sender<ImageAssignment>,
    surface: SpecialtySurface,
}

// Windows of the same desktop process share one speculative startup budget.
static STANDBY_IN_USE: AtomicBool = AtomicBool::new(false);
struct StandbySlot;

impl Drop for StandbySlot {
    fn drop(&mut self) {
        STANDBY_IN_USE.store(false, Ordering::Release);
    }
}

#[derive(Serialize)]
struct ImageAssignment {
    path: PathBuf,
    document_image: Option<(PathBuf, String)>,
}

impl ImageStandby {
    pub fn start(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        STANDBY_IN_USE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).ok()?;
        let slot = StandbySlot;
        let (assign, input) = mpsc::channel();
        let surface = SpecialtySurface::open(hwnd, bounds, companion, Launch::Image(input, slot), wake).ok()?;
        Some(Self { assign, surface })
    }

    pub fn assign(
        self,
        bounds: PreviewBounds,
        path: &Path,
        document: Option<(&Path, &str)>,
    ) -> Option<SpecialtySurface> {
        if self.surface.has_exited()
            || self.surface.shared.standby_claimed.swap(true, Ordering::AcqRel)
            || self.surface.set_bounds(bounds).is_err()
        {
            return None;
        }
        self.assign.send(ImageAssignment {
            path: path.to_owned(),
            document_image: document.map(|(output, key)| (output.to_owned(), key.to_owned())),
        }).ok()?;
        Some(self.surface)
    }
}

enum Launch {
    Document(PathBuf),
    Image(mpsc::Receiver<ImageAssignment>, StandbySlot),
    File {
        path: PathBuf,
        document_image: Option<(PathBuf, String)>,
    },
    Print {
        title: String,
        path: Option<PathBuf>,
        kind: PrintKind,
        source: String,
    },
}

impl SpecialtySurface {
    /// A bare name describes a new in-memory document. Existing files are absolute.
    pub fn open_document(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        document: &Path,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        Self::open(hwnd, bounds, companion, Launch::Document(document.into()), wake)
    }

    pub fn open_file(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        file: &Path,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        if !file.is_absolute() || !file.is_file() {
            return Err("需要可打开的本地文件".into());
        }
        let extension = file
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(extension.as_str(), "md" | "markdown" | "nb" | "nbdoc") {
            return Err("笔记应在当前窗口的原生编辑器中打开".into());
        }
        Self::open(
            hwnd,
            bounds,
            companion,
            Launch::File {
                path: file.to_path_buf(),
                document_image: None,
            },
            wake,
        )
    }

    pub fn open_document_image(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        file: &Path,
        output: &Path,
        draft_key: &str,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        if !file.is_absolute() || !output.is_absolute() || !file.is_file() || !output.is_dir() {
            return Err("无法打开文档图片".into());
        }
        Self::open(
            hwnd,
            bounds,
            companion,
            Launch::File {
                path: file.to_owned(),
                document_image: Some((output.to_owned(), draft_key.to_owned())),
            },
            wake,
        )
    }

    pub fn open_print(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        snapshot: PrintSnapshot<'_>,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        if snapshot.path.is_some_and(|path| !path.is_absolute()) {
            return Err("打印文档路径需要是绝对路径".into());
        }
        Self::open(
            hwnd,
            bounds,
            companion,
            Launch::Print {
                title: snapshot.title.to_owned(),
                path: snapshot.path.map(Path::to_path_buf),
                kind: snapshot.kind,
                source: snapshot.source.to_owned(),
            },
            wake,
        )
    }

    fn open(
        hwnd: isize,
        bounds: PreviewBounds,
        companion: Option<&Path>,
        launch: Launch,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let parent = HWND(hwnd as *mut _);
        let owner = unsafe { GetWindowThreadProcessId(parent, None) };
        if owner == 0 || owner != unsafe { GetCurrentThreadId() } {
            return Err("专用视图需要当前 UI 线程的有效窗口".into());
        }
        let executable = companion_executable(companion)?;
        let host = host::create_host(parent, bounds).map_err(|error| error.to_string())?;
        let shared = Arc::new(ChildState::default());
        let status = shared.clone();
        let host_raw = host.0 as isize;
        let watcher = thread::Builder::new()
            .name("noteboard-specialty".into())
            .spawn(move || {
                let host = HWND(host_raw as *mut _);
                if let Err(error) = run_child(&executable, host, launch, &status, &wake) {
                    status
                        .error
                        .lock()
                        .expect("child error lock")
                        .replace(error);
                }
                status.exited.store(true, Ordering::Release);
                let _ = unsafe { PostMessageW(Some(host), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                wake();
            });
        if let Err(error) = watcher {
            let _ = unsafe { DestroyWindow(host) };
            return Err(error.to_string());
        }
        Ok(Self {
            parent,
            host,
            clip: host::Clip::default(),
            shared,
            bounds: Cell::new(bounds),
            visible: Cell::new(false),
            placement: Cell::new(None),
        })
    }

    pub fn overlay_host(&mut self) -> Option<OverlayHost<'_>> {
        (self.visible.get() && !self.has_exited()).then(|| OverlayHost {
            hwnd: self.host,
            bounds: self.bounds.get(),
            clip: &mut self.clip,
        })
    }

    pub fn set_bounds(&self, bounds: PreviewBounds) -> Result<(), String> {
        if self.has_exited() {
            return Ok(());
        }
        let width = bounds.width.max(0);
        let height = bounds.height.max(0);
        if self.bounds.get() != bounds {
            unsafe {
                SetWindowPos(
                    self.host,
                    None,
                    bounds.x,
                    bounds.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            }
            .map_err(|error| error.to_string())?;
            self.bounds.set(bounds);
        }
        if let Some(child) = self.child_window() {
            let placement = (child, width, height);
            if self.placement.get() != Some(placement) {
                unsafe {
                    SetWindowPos(
                        child,
                        None,
                        0,
                        0,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS,
                    )
                }
                .map_err(|error| error.to_string())?;
                self.placement.set(Some(placement));
            }
        }
        Ok(())
    }

    pub fn set_visible(&self, visible: bool) -> Result<(), String> {
        if self.visible.replace(visible) == visible {
            return Ok(());
        }
        if !visible {
            self.restore_parent_focus();
        }
        if !self.has_exited() {
            let _ = unsafe { ShowWindow(self.host, if visible { SW_SHOWNA } else { SW_HIDE }) };
        }
        Ok(())
    }

    fn restore_parent_focus(&self) {
        let mut state = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // The companion can own the foreground queue's focus, or leave it empty on exit.
        // SetFocus lets CPUI receive WM_SETFOCUS without activating a background window.
        unsafe {
            if GetGUIThreadInfo(0, &mut state).is_ok()
                && state.hwndActive == self.parent
                && (state.hwndFocus.0.is_null()
                    || state.hwndFocus == self.host
                    || IsChild(self.host, state.hwndFocus).as_bool())
                && GetForegroundWindow() == self.parent
            {
                let _ = SetFocus(Some(self.parent));
            }
        }
    }

    pub fn request_close(&self) -> Result<(), String> {
        if !self.has_exited() {
            let request = self.update_close_value(UPDATE_CLOSE_REQUEST);
            if request != 0 {
                if !self.update_close_aborted(request) {
                    return Err("请先完成当前升级确认。".into());
                }
                let _ = unsafe { RemovePropW(self.host, UPDATE_CLOSE_REQUEST) };
            }
            self.shared.close_requested.store(true, Ordering::Release);
            if let Some(child) = self.child_window() {
                close_if_requested(child, &self.shared).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    pub fn has_exited(&self) -> bool {
        self.shared.exited.load(Ordering::Acquire)
    }

    pub fn take_close_cancelled(&self) -> bool {
        // Shared with the stable Tauri companion's authenticated host window.
        !self.has_exited()
            && unsafe { RemovePropW(self.host, w!("NoteBoard.Specialty.CloseCancelled")) }.is_ok()
    }

    pub fn update_close_ready(&self) -> bool {
        let request = self.update_close_value(UPDATE_CLOSE_REQUEST);
        !self.has_exited()
            && self.update_close_value(UPDATE_CLOSE_READY) != 0
            && (request == 0 || self.update_close_aborted(request))
    }

    pub fn send_update_close(&self, token: u32, action: UpdateCloseAction) -> Result<(), String> {
        let child = self.child_window().ok_or("专用编辑器窗口已关闭")?;
        let request = ((token as usize) << 3) | action as usize;
        unsafe {
            SetPropW(
                self.host,
                UPDATE_CLOSE_REQUEST,
                Some(HANDLE(request as *mut _)),
            )
            .map_err(|error| error.to_string())?;
            if let Err(error) = PostMessageW(Some(child), WM_CLOSE, WPARAM(0), LPARAM(0)) {
                let _ = RemovePropW(self.host, UPDATE_CLOSE_REQUEST);
                return Err(error.to_string());
            }
        }
        Ok(())
    }

    pub fn update_close_reply(&self, token: u32) -> Option<UpdateCloseReply> {
        let reply = self.update_close_value(UPDATE_CLOSE_REPLY);
        if reply >> 3 != token as usize {
            return None;
        }
        match reply & 7 {
            1 => Some(UpdateCloseReply::Approved { image: false }),
            2 => Some(UpdateCloseReply::Cancelled),
            4 => Some(UpdateCloseReply::Approved { image: true }),
            _ => None,
        }
    }

    fn update_close_value(&self, property: PCWSTR) -> usize {
        unsafe { GetPropW(self.host, property) }.0 as usize
    }

    fn update_close_aborted(&self, request: usize) -> bool {
        request & 7 == UpdateCloseAction::Abort as usize
            && self.update_close_value(UPDATE_CLOSE_REPLY) == ((request & !7) | 3)
    }

    pub fn board_presentation_requested(&self) -> bool {
        !self.has_exited() && !unsafe { GetPropW(self.host, BOARD_PRESENTATION) }.is_invalid()
    }

    pub fn cancel_board_presentation(&self) -> bool {
        // The companion observes removal even when the board's WebView is hidden.
        unsafe { RemovePropW(self.host, BOARD_PRESENTATION) }.is_ok()
    }

    /// true selects the previous tab, false selects the next.
    pub fn take_board_tab_switch(&self) -> Option<bool> {
        if self.has_exited() {
            return None;
        }
        match unsafe { RemovePropW(self.host, BOARD_SWITCH_TAB) }.ok()?.0 as usize {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    pub fn has_child_window(&self) -> bool {
        self.child_window().is_some()
    }

    /// The authenticated image window has drawn its canvas or a recoverable error.
    pub fn image_painted(&self) -> bool {
        !self.has_exited() && !unsafe { GetPropW(self.host, IMAGE_PAINTED) }.is_invalid()
    }

    pub fn take_error(&self) -> Option<String> {
        self.shared.error.lock().expect("child error lock").take()
    }

    pub fn take_export(&self) -> Option<ExportResult> {
        self.shared.export.lock().expect("child export lock").take()
    }

    pub fn take_saved_path(&self) -> Result<Option<PathBuf>, String> {
        // The host HWND may have gone away before the last frame on close.
        if !self.has_exited() && unsafe { RemovePropW(self.host, DOCUMENT_SAVED) }.is_err() {
            return Ok(None);
        }
        let dir = self.shared.document_reply.lock().expect("document reply lock");
        let Some(dir) = dir.as_ref() else { return Ok(None) };
        Ok(read_export_result(&dir.path().join("document.json"))?.map(|reply| reply.path))
    }

    fn child_window(&self) -> Option<HWND> {
        child_window(self.host, self.shared.process_id.load(Ordering::Acquire))
    }
}

impl Drop for SpecialtySurface {
    fn drop(&mut self) {
        let _ = self.request_close();
    }
}

pub fn companion_executable(companion: Option<&Path>) -> Result<PathBuf, String> {
    let executable = match companion {
        Some(path) if path.is_absolute() => path.to_path_buf(),
        Some(_) => return Err("专用视图程序路径需要是绝对路径".into()),
        None => {
            let host = std::env::current_exe().map_err(|error| error.to_string())?;
            let installed = host
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("noteboard.exe"));
            host.with_file_name(if installed {
                "noteboard-web.exe"
            } else {
                "noteboard.exe"
            })
        }
    };
    if !executable.is_file() {
        return Err(format!("找不到专用视图程序：{}", executable.display()));
    }
    Ok(executable)
}

fn run_child(
    executable: &Path,
    host: HWND,
    launch: Launch,
    state: &ChildState,
    wake: impl Fn(),
) -> Result<(), String> {
    let mut command = Command::new(executable);
    let parent = (host.0 as isize).to_string();
    let mut reply = None;
    match &launch {
        Launch::Document(document) => {
            let dir = tempfile::Builder::new().prefix("noteboard-editor-").tempdir()
                .map_err(|error| error.to_string())?;
            command.args(["--native-specialty-file", &parent])
                .arg(document)
                .arg("--document-reply")
                .arg(dir.path().join("document.json"))
                .stdin(Stdio::null());
            *state.document_reply.lock().expect("document reply lock") = Some(dir);
        }
        Launch::Image(..) => {
            command.args(["--native-specialty-file", &parent, "--standby-image"])
                .stdin(Stdio::piped());
        }
        Launch::File {
            path,
            document_image,
        } => {
            command
                .args(["--native-specialty-file", &parent])
                .arg(path)
                .stdin(Stdio::null());
            if let Some((output, key)) = document_image {
                command.arg("--document-image").arg(output).arg(key);
            }
        }
        Launch::Print { .. } => {
            let directory = tempfile::Builder::new()
                .prefix("noteboard-export-")
                .tempdir()
                .map_err(|error| error.to_string())?;
            command
                .args(["--native-specialty-print", &parent])
                .arg(directory.path().join(EXPORT_RESULT_NAME))
                .stdin(Stdio::piped());
            reply = Some(directory);
        }
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    let process_id = child.id();
    state.process_id.store(process_id, Ordering::Release);
    if let Launch::Image(input, slot) = launch {
        // This is the child watcher, never the UI thread. An assignment wakes
        // it immediately even when the child has not created its HWND yet.
        let stdin = child.stdin.take().expect("image standby has a piped stdin");
        let root = unsafe { GetAncestor(host, GA_ROOT) };
        loop {
            match input.recv_timeout(Duration::from_millis(500)) {
                Ok(image) => {
                    if let Err(error) = serde_json::to_writer(stdin, &image) {
                        state.error.lock().expect("child error lock").replace(error.to_string());
                        wake();
                    }
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if child.try_wait().map_err(|error| error.to_string())?.is_some() {
                        return Ok(());
                    }
                    // A minimized or hidden CPUI window stops receiving frame
                    // deadlines. Claim only the *empty* pipe, never a real edit.
                    if unsafe { IsIconic(root).as_bool() || !IsWindowVisible(root).as_bool() }
                        && !state.standby_claimed.swap(true, Ordering::AcqRel)
                    {
                        break;
                    }
                }
            }
        }
        drop(slot);
    } else if let Launch::Print {
        title,
        path,
        kind,
        source,
    } = launch
    {
        let stdin = child.stdin.take().expect("print request has a piped stdin");
        let snapshot = PrintSnapshot {
            title: &title,
            path: path.as_deref(),
            kind,
            source: &source,
        };
        if let Err(error) = serde_json::to_writer(stdin, &snapshot) {
            state
                .error
                .lock()
                .expect("child error lock")
                .replace(error.to_string());
            wake();
        }
    }
    let exit = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if let Some(window) = child_window(host, process_id) {
            let _ = close_if_requested(window, state);
            wake();
            break child.wait().map_err(|error| error.to_string())?;
        }
        thread::sleep(Duration::from_millis(30));
    };
    if !exit.success() {
        return Err(format!("专用视图进程退出（{exit}）"));
    }
    if let Some(directory) = reply {
        let result = read_export_result(&directory.path().join(EXPORT_RESULT_NAME))?;
        *state.export.lock().expect("child export lock") = result;
    }
    Ok(())
}

fn read_export_result(path: &Path) -> Result<Option<ExportResult>, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let result: ExportResult = serde_json::from_reader(file.take(MAX_EXPORT_RESULT_BYTES))
        .map_err(|error| error.to_string())?;
    if !result.path.is_absolute() {
        return Err("导出结果路径必须为绝对路径".into());
    }
    Ok(Some(result))
}

fn child_window(host: HWND, process_id: u32) -> Option<HWND> {
    if process_id == 0 {
        return None;
    }
    let mut previous = None;
    while let Ok(window) =
        unsafe { FindWindowExW(Some(host), previous, PCWSTR::null(), PCWSTR::null()) }
    {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner == process_id {
            return Some(window);
        }
        previous = Some(window);
    }
    None
}

fn close_if_requested(window: HWND, state: &ChildState) -> windows::core::Result<()> {
    if state.close_requested.swap(false, Ordering::AcqRel) {
        unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) }?;
    }
    Ok(())
}
