use std::{cell::RefCell, collections::HashMap};

use crate::Palette;
use cpui::{IconName, Rect, Ui};

use super::titlebar::{action, action_group};

const SUBCLASS_ID: usize = 1;
const GWL_STYLE: i32 = -16;
const WS_THICKFRAME: i32 = 0x0004_0000;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_NCDESTROY: u32 = 0x0082;
const HTCAPTION: isize = 2;
const HTCLIENT: isize = 1;
const HTTOP: isize = 12;
const SM_CYFRAME: i32 = 33;
const SW_MAXIMIZE: i32 = 3;
const SW_MINIMIZE: i32 = 6;
const SW_RESTORE: i32 = 9;
const MONITOR_DEFAULTTONEAREST: u32 = 2;
const DWMWA_VISIBLE_FRAME_BORDER_THICKNESS: u32 = 37;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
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
    fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn ScreenToClient(hwnd: isize, point: *mut Point) -> i32;
    fn GetDpiForWindow(hwnd: isize) -> u32;
    fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    fn GetWindowRect(hwnd: isize, rect: *mut WindowRect) -> i32;
    fn MonitorFromRect(rect: *const WindowRect, flags: u32) -> isize;
    fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
    fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    fn IsZoomed(hwnd: isize) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(hwnd: isize, attribute: u32, value: *mut u32, size: u32) -> i32;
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

fn monitor_work_area(monitor: isize) -> Option<WindowRect> {
    let mut info = MonitorInfo {
        size: std::mem::size_of::<MonitorInfo>() as u32,
        monitor: WindowRect::default(),
        work: WindowRect::default(),
        flags: 0,
    };
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0
        && info.work.right > info.work.left
        && info.work.bottom > info.work.top)
        .then_some(info.work)
}

// Cascaded startup windows may otherwise open with the status bar below the work area.
fn fit_initial_frame(hwnd: isize) {
    let mut current = WindowRect::default();
    let base = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    if unsafe { GetWindowRect(hwnd, &mut current) != 0 && IsZoomed(hwnd) == 0 }
        && let Some(work) =
            monitor_work_area(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
    {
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
    if message == WM_NCCALCSIZE && lparam != 0 {
        // A RECT is provided directly or as the first field of NCCALCSIZE_PARAMS.
        // Preserve the native caption style for system maximize and snap.
        let rect = lparam as *mut WindowRect;
        if unsafe { IsZoomed(hwnd) } != 0 {
            if let Some(work) =
                monitor_work_area(unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) })
            {
                unsafe { *rect = work };
                return 0;
            }
        } else {
            // Retain only the visible DWM outline at the top, matching the old Tauri frame.
            let top = unsafe { (*rect).top };
            let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
            unsafe { (*rect).top = top + visible_frame_border(hwnd) };
            return result;
        }
    }
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if message == WM_NCHITTEST && result == HTCLIENT {
        return hit_client(hwnd, lparam);
    }
    result
}

fn visible_frame_border(hwnd: isize) -> i32 {
    let mut thickness = 0u32;
    // The attribute is available on Windows 11. Windows 10 needs no top inset.
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_VISIBLE_FRAME_BORDER_THICKNESS,
            &mut thickness,
            size_of::<u32>() as u32,
        )
    };
    if result >= 0 { thickness as i32 } else { 0 }
}

fn hit_client(hwnd: isize, lparam: isize) -> isize {
    let mut point = Point {
        x: i32::from(lparam as i16),
        y: i32::from((lparam >> 16) as i16),
    };
    if unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
        return HTCLIENT;
    }
    // The top resize band lies inside the custom caption, so it takes priority over dragging.
    if point.y >= 0
        && point.y <= unsafe { GetSystemMetricsForDpi(SM_CYFRAME, GetDpiForWindow(hwnd)) }
        && unsafe { IsZoomed(hwnd) } == 0
        && unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & WS_THICKFRAME != 0
    {
        return HTTOP;
    }
    if let Some(rect) = DRAG_REGIONS.with_borrow(|regions| regions.get(&hwnd).copied().flatten()) {
        let hit = crate::platform::preview_bounds(hwnd, rect);
        if (hit.x..hit.x + hit.width).contains(&point.x)
            && (hit.y..hit.y + hit.height).contains(&point.y)
        {
            return HTCAPTION;
        }
    }
    HTCLIENT
}
