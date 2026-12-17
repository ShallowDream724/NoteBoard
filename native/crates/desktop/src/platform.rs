use std::path::Path;

#[cfg(windows)]
use {
    crate::TITLE,
    cpui::{Rect, Waker},
    noteboard_web_surface::{PreviewAction, PreviewBounds, ScriptNotice, WebSurface},
    std::{os::windows::ffi::OsStrExt, path::PathBuf},
};

#[cfg(windows)]
#[derive(Default)]
pub(crate) struct HtmlPreview {
    surface: Option<WebSurface>,
    token: Option<(u64, u64, Option<PathBuf>, Option<PathBuf>)>,
    bounds: Option<PreviewBounds>,
    visible: bool,
}

#[cfg(windows)]
pub(crate) struct HtmlContent {
    pub tab: u64,
    pub revision: u64,
    pub path: Option<PathBuf>,
    pub project_root: Option<PathBuf>,
    pub source: String,
}

#[cfg(windows)]
impl HtmlPreview {
    pub fn needs_content(
        &self,
        tab: u64,
        revision: u64,
        path: Option<&Path>,
        root: Option<&Path>,
    ) -> bool {
        !self
            .token
            .as_ref()
            .is_some_and(|(shown_tab, shown_revision, shown_path, shown_root)| {
                (
                    *shown_tab,
                    *shown_revision,
                    shown_path.as_deref(),
                    shown_root.as_deref(),
                ) == (tab, revision, path, root)
            })
    }

    pub fn show(
        &mut self,
        rect: Rect,
        visible: bool,
        waker: Waker,
        content: Option<HtmlContent>,
    ) -> Result<(), String> {
        let Some(hwnd) = window_handle().filter(|_| rect.w > 1.0 && rect.h > 1.0) else {
            waker.wake();
            return Ok(());
        };
        if self.surface.is_none() {
            self.surface = Some(WebSurface::new(hwnd, move || waker.wake())?);
        }
        let surface = self.surface.as_ref().expect("initialized HTML host");
        let bounds = preview_bounds(hwnd, rect);
        if self.bounds.as_ref().is_none_or(|old| {
            (old.x, old.y, old.width, old.height)
                != (bounds.x, bounds.y, bounds.width, bounds.height)
        }) {
            self.bounds = Some(PreviewBounds { ..bounds });
            surface.set_bounds(bounds)?;
        }
        if let Some(content) = content {
            surface.show_html_in_project(
                content.path.as_deref(),
                content.project_root.as_deref(),
                &content.source,
            )?;
            self.token = Some((
                content.tab,
                content.revision,
                content.path,
                content.project_root,
            ));
        }
        if self.visible != visible {
            surface.set_visible(visible)?;
            self.visible = visible;
        }
        Ok(())
    }

    pub fn overlay_host(&mut self) -> Option<noteboard_web_surface::OverlayHost<'_>> {
        self.surface.as_mut()?.overlay_host()
    }

    pub fn shutdown(&mut self) {
        if self.surface.take().is_some()
            && let Some(hwnd) = window_handle()
        {
            unsafe { SetFocus(hwnd) };
        }
        *self = Self::default();
    }

    pub fn take_action(&self) -> Option<PreviewAction> {
        self.surface.as_ref().and_then(WebSurface::take_action)
    }

    pub fn take_error(&self) -> Option<String> {
        self.surface.as_ref()?.take_error()
    }

    pub fn script_notice(&self, tab: u64, revision: u64) -> Option<&'static str> {
        let (shown_tab, shown_revision, _, _) = self.token.as_ref()?;
        if (*shown_tab, *shown_revision) != (tab, revision) {
            return None;
        }
        Some(match self.surface.as_ref()?.script_notice()? {
            ScriptNotice::Canvas => "应用内预览不会运行此页面的 JavaScript，画布内容可能为空。",
            ScriptNotice::EmptyBody => "应用内预览不会运行此页面的 JavaScript，脚本生成的内容和交互可能不可用。",
        })
    }
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn EnumThreadWindows(
        thread: u32,
        callback: unsafe extern "system" fn(isize, isize) -> i32,
        data: isize,
    ) -> i32;
    fn GetWindowTextW(hwnd: isize, value: *mut u16, capacity: i32) -> i32;
    fn GetDpiForWindow(hwnd: isize) -> u32;
    fn SetFocus(hwnd: isize) -> isize;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        parent: isize,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

#[cfg(windows)]
pub(crate) fn window_handle() -> Option<isize> {
    FRAME_WINDOW.with(|window| window.get().unwrap_or_else(|| find_window(TITLE)))
}

#[cfg(windows)]
thread_local! {
    static FRAME_WINDOW: std::cell::Cell<Option<Option<isize>>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn with_window<R>(title: &str, draw: impl FnOnce() -> R) -> R {
    #[cfg(windows)]
    {
        struct Restore(Option<Option<isize>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                FRAME_WINDOW.with(|window| window.set(self.0));
            }
        }
        let _restore = Restore(FRAME_WINDOW.with(|window| window.replace(Some(find_window(title)))));
        draw()
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        draw()
    }
}

#[cfg(windows)]
pub(crate) fn is_foreground_window() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    window_handle().is_some_and(|hwnd| hwnd == unsafe { GetForegroundWindow() } as isize)
}

#[cfg(windows)]
fn find_window(expected: &str) -> Option<isize> {
    struct Lookup<'a> {
        expected: &'a str,
        hwnd: Option<isize>,
    }
    unsafe extern "system" fn exact_title(hwnd: isize, data: isize) -> i32 {
        let lookup = unsafe { &mut *(data as *mut Lookup<'_>) };
        let mut title = [0u16; 64];
        let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
        if len > 0
            && title[..len as usize]
                .iter()
                .copied()
                .eq(lookup.expected.encode_utf16())
        {
            // EnumThreadWindows invokes its callback synchronously on the owner thread.
            lookup.hwnd = Some(hwnd);
            return 0;
        }
        1
    }

    let mut lookup = Lookup { expected, hwnd: None };
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            exact_title,
            &mut lookup as *mut Lookup<'_> as isize,
        );
    }
    lookup.hwnd
}

#[cfg(windows)]
pub(crate) fn preview_bounds(hwnd: isize, rect: Rect) -> PreviewBounds {
    physical_bounds(rect, f32::from(window_dpi(hwnd)) / 96.0)
}

#[cfg(windows)]
pub(crate) fn physical_bounds(rect: Rect, scale: f32) -> PreviewBounds {
    let px = |value: f32| (value * scale).round() as i32;
    PreviewBounds {
        x: px(rect.x),
        y: px(rect.y),
        width: px(rect.right()) - px(rect.x),
        height: px(rect.bottom()) - px(rect.y),
    }
}

#[cfg(windows)]
fn window_dpi(hwnd: isize) -> u16 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    u16::try_from(dpi).ok().filter(|&dpi| dpi > 0).unwrap_or(96)
}

pub(crate) fn device_dpi() -> u16 {
    #[cfg(windows)]
    if let Some(hwnd) = window_handle() {
        return window_dpi(hwnd).clamp(96, 384);
    }
    96
}

pub(crate) fn open_external(path: &Path) -> Result<(), String> {
    let target = noteboard_workspace::file_key(path).map_err(|error| error.to_string())?;
    open_target(target.as_os_str())
}

pub(crate) fn open_link(link: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(link).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "https" | "http" | "mailto") {
        return Err("无法打开此链接。".into());
    }
    open_target(std::ffi::OsStr::new(url.as_str()))
}

fn open_target(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(windows)]
    {
        let path: Vec<u16> = target.encode_wide().chain(Some(0)).collect();
        let verb: Vec<u16> = "open".encode_utf16().chain(Some(0)).collect();
        let response = unsafe {
            ShellExecuteW(
                window_handle().unwrap_or_default(),
                verb.as_ptr(),
                path.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if response <= 32 {
            return Err(format!("无法使用系统应用打开文件（{response}）。"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(program)
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

pub(crate) fn reveal_external(path: &Path) -> Result<(), String> {
    let target = noteboard_workspace::file_key(path).map_err(|error| error.to_string())?;
    #[cfg(windows)]
    let result = {
        let mut argument = std::ffi::OsString::from("/select,");
        argument.push(target);
        std::process::Command::new("explorer.exe")
            .arg(argument)
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .arg(target)
        .spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = std::process::Command::new("xdg-open")
        .arg(target.parent().unwrap_or(&target))
        .spawn();
    result
        .map(|_| ())
        .map_err(|error| format!("无法在文件管理器中定位：{error}"))
}
