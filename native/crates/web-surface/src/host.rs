//! A windowed browser paints above its parent's client area. Punch out just
//! the parts occupied by native panels, without moving or refocusing the page.
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{
            CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, HRGN, RGN_DIFF, RGN_ERROR,
            SetWindowRgn,
        },
        UI::{
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::{CreateWindowExW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS},
        },
    },
    core::{Result, w},
};

use crate::PreviewBounds;

pub(crate) fn create_host(parent: HWND, bounds: PreviewBounds) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!(""),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            bounds.x,
            bounds.y,
            bounds.width.max(0),
            bounds.height.max(0),
            Some(parent),
            None,
            None,
            None,
        )
    }
}

type Panel = (PreviewBounds, i32);

#[derive(Default)]
pub(crate) struct Clip {
    applied: Vec<Panel>,
    pending: Vec<Panel>,
    size: (i32, i32),
    blocked: bool,
}

/// The visible child surface for one frame. Coordinates are physical pixels
/// relative to the top-level client area, including for partially covered tips.
pub struct OverlayHost<'a> {
    pub(crate) hwnd: HWND,
    pub(crate) bounds: PreviewBounds,
    pub(crate) clip: &'a mut Clip,
}

impl OverlayHost<'_> {
    pub fn sync(self, panels: impl Iterator<Item = Panel>, block_input: bool) {
        let Self { hwnd, bounds, clip } = self;
        if clip.blocked != block_input {
            // Clicking outside an interactive menu must reach the main window
            // to dismiss the menu. Passive hints keep the browser interactive.
            unsafe {
                let _ = EnableWindow(hwnd, !block_input);
            }
            clip.blocked = block_input;
        }
        let size = (bounds.width, bounds.height);
        clip.pending.clear();
        for (mut panel, radius) in panels {
            panel.x -= bounds.x;
            panel.y -= bounds.y;
            if panel.width > 0
                && panel.height > 0
                && panel.x < bounds.width
                && panel.y < bounds.height
                && panel.x + panel.width > 0
                && panel.y + panel.height > 0
            {
                // Keep the complete outline: clipping the rectangle before rounding
                // would round off the panel where it crosses the browser's edge.
                clip.pending.push((panel, radius));
            }
        }
        if clip.pending == clip.applied && (clip.pending.is_empty() || size == clip.size) {
            return;
        }
        if set_clip(hwnd, size, &clip.pending) {
            std::mem::swap(&mut clip.applied, &mut clip.pending);
            clip.size = size;
        } else if !clip.applied.is_empty() && set_clip(hwnd, size, &[]) {
            clip.applied.clear();
        }
    }
}

struct Region(HRGN);

impl Drop for Region {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

fn set_clip(hwnd: HWND, (width, height): (i32, i32), panels: &[Panel]) -> bool {
    if panels.is_empty() {
        return unsafe { SetWindowRgn(hwnd, None, true) != 0 };
    }
    let sheet = Region(unsafe { CreateRectRgn(0, 0, width, height) });
    if sheet.0.is_invalid() {
        return false;
    }
    for &(p, radius) in panels {
        let (right, bottom) = (p.x + p.width, p.y + p.height);
        let d = (radius * 2).min(p.width).min(p.height);
        let hole = Region(unsafe {
            if d > 1 {
                // GDI's rounded rectangle excludes the last pixel on both axes.
                CreateRoundRectRgn(p.x, p.y, right + 1, bottom + 1, d, d)
            } else {
                CreateRectRgn(p.x, p.y, right, bottom)
            }
        });
        if hole.0.is_invalid()
            || unsafe { CombineRgn(Some(sheet.0), Some(sheet.0), Some(hole.0), RGN_DIFF) }
                == RGN_ERROR
        {
            return false;
        }
    }
    if unsafe { SetWindowRgn(hwnd, Some(sheet.0), true) } == 0 {
        return false;
    }
    // Windows owns the region from this point on.
    std::mem::forget(sheet);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Graphics::Gdi::{GetWindowRgn, PtInRegion},
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            WindowsAndMessaging::{DestroyWindow, WS_OVERLAPPEDWINDOW},
        },
    };

    #[test]
    fn crossing_panels_preserve_the_rest_of_the_view_and_restore_input() {
        let parent = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                800,
                600,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let bounds = PreviewBounds {
            x: 240,
            y: 72,
            width: 480,
            height: 400,
        };
        let hwnd = create_host(parent, bounds).unwrap();
        let mut clip = Clip::default();
        let mut sync = |panels: &[Panel], blocked| {
            OverlayHost {
                hwnd,
                bounds,
                clip: &mut clip,
            }
            .sync(panels.iter().copied(), blocked);
        };
        let tip = (
            PreviewBounds {
                x: 350,
                y: 64,
                width: 120,
                height: 50,
            },
            8,
        );
        let menu = (
            PreviewBounds {
                x: 180,
                y: 90,
                width: 250,
                height: 300,
            },
            10,
        );
        let region = Region(unsafe { CreateRectRgn(0, 0, 0, 0) });
        let read = || unsafe { GetWindowRgn(hwnd, region.0) };
        let visible = |x, y| unsafe { PtInRegion(region.0, x, y).as_bool() };
        sync(&[tip], false);
        assert_ne!(read(), RGN_ERROR);
        assert!(!visible(111, 0) && !visible(170, 41));
        assert!(visible(110, 41) && visible(170, 42) && visible(300, 20));
        assert!(unsafe { IsWindowEnabled(hwnd) }.as_bool());
        sync(&[tip, menu], true);
        assert_ne!(read(), RGN_ERROR);
        assert!(!visible(0, 100) && !visible(200, 20) && visible(300, 350));
        assert!(!unsafe { IsWindowEnabled(hwnd) }.as_bool());
        sync(&[], false);
        assert_eq!(read(), RGN_ERROR);
        assert!(unsafe { IsWindowEnabled(hwnd) }.as_bool());
        unsafe { DestroyWindow(parent) }.unwrap();
    }
}
