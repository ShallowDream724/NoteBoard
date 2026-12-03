use std::{cell::RefCell, collections::HashMap};

use crate::Palette;
use cpui::{IconName, Rect, Ui};

use super::titlebar::{action, action_group};

const SUBCLASS_ID: usize = 1;
const GWL_STYLE: i32 = -16;
const WS_CAPTION: i32 = 0x00c0_0000;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCDESTROY: u32 = 0x0082;
const WM_STYLECHANGING: u32 = 0x007c;
const HTCAPTION: isize = 2;
const HTCLIENT: isize = 1;
const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SW_RESTORE: i32 = 9;
const MONITOR_DEFAULTTONEAREST: u32 = 2;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
struct StyleChange {
    old: i32,
    new: i32,
}

#[repr(C)]
#[derive(Default)]
struct WindowRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: WindowRect,
    work: WindowRect,
    flags: u32,
}

type SubclassProc = unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(hwnd: isize, proc: SubclassProc, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(hwnd: isize, proc: SubclassProc, id: usize) -> i32;
    fn DefSubclassProc(hwnd: isize, message: u32, wparam: usize, lparam: isize) -> isize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongW(hwnd: isize, index: i32) -> i32;
    fn SetWindowLongW(hwnd: isize, index: i32, value: i32) -> i32;
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn ScreenToClient(hwnd: isize, point: *mut Point) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut WindowRect) -> i32;
    fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn IsZoomed(hwnd: isize) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
}

thread_local! {
    static DRAG_REGIONS: RefCell<HashMap<isize, Option<Rect>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy)]
pub(super) struct WindowChrome(isize);

impl WindowChrome {
    pub fn attach(hwnd: isize) -> Option<Self> {
        if DRAG_REGIONS.with_borrow(|regions| regions.contains_key(&hwnd)) {
            return Some(Self(hwnd));
        }
        unsafe {
            if SetWindowSubclass(hwnd, subclass, SUBCLASS_ID, 0) == 0 {
                return None;
            }
            DRAG_REGIONS.with_borrow_mut(|regions| regions.insert(hwnd, None));
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            // Retain the native resize frame and system menu. The client owns the caption.
            SetWindowLongW(hwnd, GWL_STYLE, style & !WS_CAPTION);
        }
        fit_initial_frame(hwnd);
        Some(Self(hwnd))
    }

    pub fn set_drag_region(self, rect: Option<Rect>) {
        DRAG_REGIONS.with_borrow_mut(|regions| {
            if let Some(stored) = regions.get_mut(&self.0) {
                *stored = rect;
            }
        });
    }

    pub fn controls(self, ui: &mut Ui<'_>, palette: Palette) -> bool {
        let maximized = unsafe { IsZoomed(self.0) != 0 };
        let (label, icon, show) = if maximized {
            ("向下还原", IconName::WindowRestore, SW_RESTORE)
        } else {
            ("最大化", IconName::WindowMaximize, SW_MAXIMIZE)
        };
        ui.container(action_group()).children(|ui| {
            for (label, icon, show) in [
                ("最小化", IconName::Minus, SW_MINIMIZE),
                (label, icon, show),
            ] {
                if action(ui, label, icon, palette).clicked() {
                    unsafe { ShowWindow(self.0, show) };
                }
            }
            action(ui, "关闭窗口", IconName::Close, palette)
                .colors(
                    palette.titlebar.alpha(0.0),
                    cpui::Color::hex(0xe81123),
                    cpui::Color::hex(0xc4101e),
                    palette.muted.mix(palette.ink, 0.3),
                    cpui::Color::hex(0xffffff),
                )
                .tooltip("关闭")
                .clicked()
        })
    }
}

// Cascaded startup windows may otherwise open with the status bar below the work area.
fn fit_initial_frame(hwnd: isize) {
    let mut current = WindowRect::default();
    let mut monitor = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        monitor: WindowRect::default(),
        work: WindowRect::default(),
        flags: 0,
    };
    let base = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    let valid = unsafe {
        GetWindowRect(hwnd, &mut current) != 0
            && GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) != 0
            && IsZoomed(hwnd) == 0
    };
    let work = monitor.work;
    if valid && work.right > work.left && work.bottom > work.top {
        let width = (current.right - current.left).min(work.right - work.left);
        let height = (current.bottom - current.top).min(work.bottom - work.top);
        let x = current.left.clamp(work.left, work.right - width);
        let y = current.top.clamp(work.top, work.bottom - height);
        unsafe { SetWindowPos(hwnd, 0, x, y, width, height, base) };
    } else {
        unsafe { SetWindowPos(hwnd, 0, 0, 0, 0, 0, base | SWP_NOMOVE | SWP_NOSIZE) };
    }
}

unsafe extern "system" fn subclass(
    hwnd: isize,
    message: u32,
    wparam: usize,
    lparam: isize,
    id: usize,
    _data: usize,
) -> isize {
    if message == WM_NCDESTROY {
        DRAG_REGIONS.with_borrow_mut(|regions| regions.remove(&hwnd));
        unsafe { RemoveWindowSubclass(hwnd, subclass, id) };
    }
    // Winit reapplies its full style on visibility and maximize changes. Keep its new flags
    // while retaining the single client caption through every such transition.
    if message == WM_STYLECHANGING && wparam as i32 == GWL_STYLE && lparam != 0 {
        let style = unsafe { &mut *(lparam as *mut StyleChange) };
        style.new &= !WS_CAPTION;
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if message == WM_NCHITTEST
        && result == HTCLIENT
        && let Some(rect) =
            DRAG_REGIONS.with_borrow(|regions| regions.get(&hwnd).copied().flatten())
    {
        let mut point = Point {
            x: i32::from(lparam as i16),
            y: i32::from((lparam >> 16) as i16),
        };
        let hit = crate::platform::preview_bounds(hwnd, rect);
        if unsafe { ScreenToClient(hwnd, &mut point) } != 0
            && (hit.x..hit.x + hit.width).contains(&point.x)
            && (hit.y..hit.y + hit.height).contains(&point.y)
        {
            return HTCAPTION;
        }
    }
    result
}
