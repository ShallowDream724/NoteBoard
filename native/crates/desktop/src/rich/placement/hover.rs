//! A placement can open a folded block or turn a carousel without releasing the image.

use std::time::{Duration, Instant};

use cpui::{Id, Rect, Ui};

use crate::rich::Draw;

const DELAY: Duration = Duration::from_millis(600);

#[derive(Default)]
pub(super) struct Hover {
    areas: Vec<(Id, Rect)>,
    waiting: Option<(Id, Instant)>,
    ready: Option<Id>,
}

impl Draw<'_, '_> {
    /// Register a currently enabled control and consume its timed activation in the
    /// control's own scope, where the carousel track and disclosure state are available.
    pub(in crate::rich) fn placement_hover(&mut self, id: Id, rect: Rect) -> bool {
        let Some(state) = &mut self.placement else {
            return false;
        };
        let hover = &mut state.zones.hover;
        hover.areas.push((id, rect));
        state.active && hover.ready.take_if(|ready| *ready == id).is_some()
    }
}

impl Hover {
    pub(super) fn clear_areas(&mut self) {
        self.areas.clear();
    }

    pub(super) fn reset(&mut self) {
        self.waiting = None;
        self.ready = None;
    }

    /// Run after drawing, once the placement source has supplied this frame's point.
    pub(super) fn advance(&mut self, point: Option<(f32, f32)>, viewport: Rect, ui: &mut Ui<'_>) {
        // A target may have disappeared or become disabled before it consumed the activation.
        self.ready = None;
        let control = point
            .filter(|&(x, y)| viewport.contains(x, y))
            .and_then(|(x, y)| {
                self.areas
                    .iter()
                    .rev()
                    .find(|(_, rect)| rect.contains(x, y))
                    .map(|&(id, _)| id)
            });
        let Some(id) = control else {
            self.reset();
            return;
        };
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let since = self
            .waiting
            .filter(|(previous, _)| *previous == id)
            .map_or(now, |(_, since)| since);
        let remaining = DELAY.saturating_sub(now.saturating_duration_since(since));
        if remaining.is_zero() {
            self.ready = Some(id);
            self.waiting = Some((id, now));
            ui.request_repaint();
        } else {
            self.waiting = Some((id, since));
            ui.request_repaint_after(remaining);
        }
    }
}
