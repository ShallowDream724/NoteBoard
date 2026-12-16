//! An empty, single-use image editor. No file, output path, or key is
//! attached until the user chooses Edit.
use super::{PreviewBounds, SpecialtySurface, TabId, preview_bounds, staged, window_handle};
use cpui::{Rect, Ui};
use noteboard_web_surface::ImageStandby;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    UI::WindowsAndMessaging::IsIconic,
};

const DWELL: Duration = Duration::from_millis(140);
const BETWEEN_IMAGES: Duration = Duration::from_millis(850);
const IDLE: Duration = Duration::from_secs(8);
const MAX_LIFE: Duration = Duration::from_secs(30);
const CHECK_MEMORY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Slot {
    clock: Clock,
    editor: Option<ImageStandby>,
    pressure_check: Option<Instant>,
}

#[derive(Default)]
struct Clock {
    preview: Option<TabId>,
    dwell: Option<Instant>,
    expires: Option<Instant>,
    hard_stop: Option<Instant>,
}

impl Clock {
    // The deadline is armed by entering a preview, never by ordinary frames
    // or pointer motion. Remaining in one preview after expiry stays cold.
    fn advance_after(&mut self, now: Instant, preview: Option<TabId>, delay: Duration) -> bool {
        if self.preview != preview {
            self.preview = preview;
            match (preview, self.hard_stop) {
                (Some(_), None) => self.dwell = Some(now + delay),
                (Some(_), Some(limit)) => self.expires = Some((now + IDLE).min(limit)),
                (None, Some(limit)) => self.expires = Some((now + BETWEEN_IMAGES).min(limit)),
                (None, None) => self.dwell = None,
            }
        }
        if self.expires.is_some_and(|t| now >= t) {
            self.expire();
        }
        if self.dwell.is_some_and(|t| now >= t) {
            self.dwell = None;
            self.hard_stop = Some(now + MAX_LIFE);
            self.expires = Some(now + IDLE);
            return true;
        }
        false
    }

    fn expire(&mut self) {
        self.dwell = None;
        self.expires = None;
        self.hard_stop = None;
    }
}

impl Slot {
    pub(super) fn update(
        &mut self,
        ui: &mut Ui<'_>,
        preview: Option<(TabId, bool)>,
        rect: Rect,
        stop: bool,
    ) {
        let now = Instant::now();
        // Opening a lightbox is explicit. In the explorer let the user
        // arrow through multiple photos before allocating a WebView.
        let delay = if preview.is_some_and(|(_, lightbox)| lightbox) {
            Duration::ZERO
        } else {
            DWELL
        };
        let preview = preview.map(|(id, _)| id);
        if stop {
            self.clock.preview = preview;
            self.clock.expire();
        } else if self.clock.advance_after(now, preview, delay) {
            self.editor = self.start(ui, rect);
            if self.editor.is_none() {
                self.clock.expire();
            }
            self.pressure_check = Some(now + CHECK_MEMORY);
        }
        if self.editor.is_some() && self.pressure_check.is_some_and(|at| now >= at) {
            if !memory_available()
                || window_handle().is_none_or(|w| unsafe { IsIconic(w as _) != 0 })
            {
                self.clock.expire();
            }
            self.pressure_check = Some(now + CHECK_MEMORY);
        }
        if self.clock.expires.is_none() {
            self.editor = None;
            self.pressure_check = None;
        }
        if let Some(next) = [self.clock.dwell, self.clock.expires, self.pressure_check]
            .into_iter()
            .flatten()
            .min()
        {
            ui.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn start(&self, ui: &Ui<'_>, rect: Rect) -> Option<ImageStandby> {
        let hwnd = window_handle()?;
        if rect.w < 2. || rect.h < 2. || unsafe { IsIconic(hwnd as _) != 0 } || !memory_available()
        {
            return None;
        }
        let companion = std::env::var_os("NOTEBOARD_CPUI_COMPANION").map(PathBuf::from);
        let wake = ui.waker();
        // Avoid allocating a monitor-sized compositor surface in advance.
        // Assignment sets the final dimensions before the first document draw.
        let mut bounds = preview_bounds(hwnd, rect);
        bounds.width = bounds.width.min(480);
        bounds.height = bounds.height.min(320);
        ImageStandby::start(hwnd, staged(bounds), companion.as_deref(), move || {
            wake.wake()
        })
    }

    pub(super) fn take(
        &mut self,
        bounds: PreviewBounds,
        path: &Path,
        document: Option<(&Path, &str)>,
    ) -> Option<SpecialtySurface> {
        self.clock.expire();
        self.editor.take()?.assign(bounds, path, document)
    }
}

fn memory_available() -> bool {
    let mut status = MEMORYSTATUSEX::default();
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // Leave room for the resident app, image decode and other programs.
    (unsafe { GlobalMemoryStatusEx(&mut status) != 0 })
        && status.dwMemoryLoad < 90
        && status.ullAvailPhys >= 1536 * 1024 * 1024
        && status.ullAvailPageFile >= 768 * 1024 * 1024
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standby_bursts_reuse_one_slot_and_do_not_restart_at_timeout() {
        let mut clock = Clock::default();
        let now = Instant::now();
        assert!(!clock.advance_after(now, Some(1), DWELL));
        assert!(!clock.advance_after(now + DWELL / 2, None, DWELL));
        assert!(!clock.advance_after(now + DWELL, Some(2), DWELL));
        let start = now + DWELL * 2;
        assert!(clock.advance_after(start, Some(2), DWELL));
        for n in 1..30 {
            let at = start + Duration::from_secs(n);
            assert!(!clock.advance_after(at, None, DWELL));
            assert!(!clock.advance_after(at + BETWEEN_IMAGES / 2, Some(n as TabId), DWELL));
            assert!(clock.expires.is_some());
        }
        assert!(!clock.advance_after(start + MAX_LIFE, Some(29), DWELL));
        assert!(!clock.advance_after(start + MAX_LIFE + IDLE, Some(29), DWELL));
        assert!(clock.expires.is_none() && clock.dwell.is_none());
    }

    #[test]
    fn standby_ends_after_leaving_or_staying_idle() {
        let mut clock = Clock::default();
        let now = Instant::now();
        assert!(clock.advance_after(now, Some(1), Duration::ZERO));
        clock.advance_after(now + IDLE, Some(1), DWELL);
        assert!(clock.expires.is_none());
        let next = now + IDLE * 2;
        clock.advance_after(next, Some(2), DWELL);
        assert!(clock.advance_after(next + DWELL, Some(2), DWELL));
        clock.advance_after(next + DWELL, None, DWELL);
        clock.advance_after(next + DWELL + BETWEEN_IMAGES, None, DWELL);
        assert!(clock.expires.is_none());
    }
}
