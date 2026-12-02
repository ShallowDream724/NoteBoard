//! Pointer: hover, clicks, drags, scroll routing and which popup a press falls in.

use std::time::Duration;

use cpui_render::Rect;

use super::Context;
use crate::id::Id;
use crate::platform::Instant;

/// Longest gap within a double click.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(500);
/// Largest distance within a double click, in logical pixels.
const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

impl Context {
    /// Returns whether pointer motion changed the hover, requiring a redraw.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// ctx.input.pointer = Some((10.0, 10.0));
    /// if ctx.hover_changed() {
    ///     ctx.frame(&mut target, &mut app);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn hover_changed(&self) -> bool {
        self.topmost(&self.hits).map(|(id, _)| id) != self.hot
            || self.scrollers_under_pointer() != self.hot_scroll
    }

    pub(super) fn scrollers_under_pointer(&self) -> [Option<Id>; 2] {
        [&self.scroll_hits, &self.scroll_hits_x].map(|hits| self.topmost(hits).map(|(id, _)| id))
    }

    /// Returns whether the hovered widget handles drags, so touch movement should not scroll.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// ctx.input.pointer = Some((10.0, 10.0));
    /// // Finger movement scrolls unless the widget under it handles dragging.
    /// let scroll_by_touch = !ctx.pointer_grabbed();
    /// assert!(scroll_by_touch);
    /// # Ok(())
    /// # }
    /// ```
    pub fn pointer_grabbed(&self) -> bool {
        (self.topmost(&self.hits)).is_some_and(|(id, _)| self.grabbers.contains(&id))
    }

    /// Scroll area being dragged or flinging.
    pub(crate) fn scrolling(&self) -> Option<Id> {
        self.inertia.target()
    }

    /// `top` is the topmost widget under the pointer and its layer.
    pub(super) fn route_scroll(&mut self, top: Option<(Id, u16)>, now: Instant) {
        let (mut dx, mut dy) = (self.input.scroll_x, self.input.scroll);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        // Areas covered by a higher layer do not scroll.
        let reachable = |hits| {
            (self.topmost(hits)).filter(|&(_, layer)| top.is_none_or(|(_, above)| layer >= above))
        };
        let vertical = reachable(&self.scroll_hits).map(|(id, _)| id);
        let horizontal = reachable(&self.scroll_hits_x).map(|(id, _)| id);
        if self.input.touch_scroll {
            // A drag keeps the axis it started with.
            let sideways = match self.inertia.dragging() {
                Some(id) => horizontal == Some(id),
                None => horizontal.is_some() && (dx.abs() > dy.abs() || vertical.is_none()),
            };
            if sideways {
                dy = 0.0;
            } else {
                dx = 0.0;
            }
        } else if vertical.is_none() && dx == 0.0 {
            // Only a horizontal area: the vertical wheel scrolls it.
            (dx, dy) = (dy, 0.0);
        }
        for (id, delta) in [(vertical, dy), (horizontal, dx)] {
            if let Some(id) = id
                && delta != 0.0
                && let Some(state) = self.scroll.get_mut(&id)
            {
                state.offset += delta;
                if self.input.touch_scroll {
                    self.inertia.drag(id, delta, now);
                }
            }
        }
    }

    /// Releasing on the pressed widget clicks it.
    pub(super) fn release(&mut self) {
        self.clicked = self.active.filter(|&a| self.hot == Some(a));
        self.active = None;
    }

    /// Extends the click count if within [`DOUBLE_CLICK_TIME`] and [`DOUBLE_CLICK_DISTANCE`].
    pub(super) fn count_click(&mut self, now: Instant) {
        let at = self.input.pointer.unwrap_or_default();
        let near = self.last_press.is_some_and(|(t, p)| {
            now.saturating_duration_since(t) <= DOUBLE_CLICK_TIME
                && (at.0 - p.0).abs() <= DOUBLE_CLICK_DISTANCE
                && (at.1 - p.1).abs() <= DOUBLE_CLICK_DISTANCE
        });
        self.clicks = if near { self.clicks + 1 } else { 1 };
        self.last_press = Some((now, at));
    }

    /// Held and moved from the press position.
    pub(crate) fn dragged(&self) -> bool {
        let pressed_at = self.last_press.map(|(_, at)| at);
        self.input.down && self.input.pointer != pressed_at
    }

    /// Higher layers win, then later declarations.
    pub(super) fn topmost(&self, hits: &[(Id, Rect, u16)]) -> Option<(Id, u16)> {
        let (x, y) = self.input.pointer?;
        let mut best: Option<(Id, u16)> = None;
        for &(id, rect, layer) in hits {
            if rect.contains(x, y) && best.is_none_or(|(_, top)| layer >= top) {
                best = Some((id, layer));
            }
        }
        best
    }

    /// Returns whether this press is in `panel` or a popup opened from it, by the last layout.
    pub(crate) fn press_inside(&self, panel: Id) -> bool {
        let Some((_, mut layer)) = self.topmost(&self.hits) else {
            return false;
        };
        let Some(own) = (self.hits.iter()).find(|h| h.0 == panel).map(|h| h.2) else {
            return false;
        };
        loop {
            if layer == own {
                return true;
            }
            if layer < own {
                return false;
            }
            layer = self.layer_parents[usize::from(layer)];
        }
    }
}
