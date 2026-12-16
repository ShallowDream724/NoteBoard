//! Pointer: hover, clicks, drags, scroll routing and which popup a press falls in.

use std::time::Duration;

use cpui_render::Rect;

use super::Context;
use crate::id::Id;
use crate::layout::NONE;
use crate::platform::Instant;

/// Longest gap within a double click.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(500);
/// Largest distance within a double click, in logical pixels.
const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

/// How near the edge of a scroll area a drag scrolls it, in logical pixels.
const SCROLL_EDGE: f32 = 32.0;
/// How fast a drag at the very edge of a scroll area scrolls it, in logical pixels per second.
const SCROLL_SPEED: f32 = 960.0;
/// Wheel and trackpad scrolls this close together make one gesture, which keeps to one area,
/// unless [`Input::scroll_began`](crate::Input::scroll_began) tells a new one began.
const GESTURE: Duration = Duration::from_millis(300);
/// Logical pixels of wheel scroll that zoom by a factor of e, with Command over a pinch target.
const WHEEL_ZOOM: f32 = 200.0;

/// What [`Context::under_pointer`] returns.
type Hovered = (
    Option<Id>,
    Option<Id>,
    Option<Id>,
    [Option<Id>; 2],
    [Option<Id>; 2],
);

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
        let hot = (
            self.hot,
            self.hot_decoration,
            self.hot_tooltip,
            self.hot_scroll,
            self.hot_edge,
        );
        self.under_pointer() != hot
            || self.hover_watches.iter().any(|&(rect, inside)| {
                self.input.pointer.is_some_and(|(x, y)| rect.contains(x, y)) != inside
            })
    }

    /// The widget under the pointer, the decoration in it the pointer is on, the vertical and
    /// horizontal scroll areas it hovers, which a touch does not, and those of them whose
    /// scrollbar's edge it is at. A finger that scrolls is over nothing.
    pub(super) fn under_pointer(&self) -> Hovered {
        if self.touch_scrolling {
            return (None, None, None, [None; 2], [None; 2]);
        }
        // A press holds the pointer past the edge, where its last point still tells a drag where
        // it is: nothing out there is hovered.
        if self.pointer_outside {
            return (None, None, None, [None; 2], [None; 2]);
        }
        let top = |hits| self.topmost(hits).map(|(id, _)| id);
        let scrollers = match self.input.touch {
            true => [None; 2],
            false => [top(&self.scroll_hits), top(&self.scroll_hits_x)],
        };
        let edges = scrollers.map(|area| area.filter(|&id| self.on_scrollbar_edge(id)));
        let (widget, decoration) =
            self.input.pointer.map_or((None, None), |at| self.pointer_hit(at));
        let tooltip = if self.input.touch || self.tooltip_labels.is_empty() {
            None
        } else {
            self.input
                .pointer
                .and_then(|at| self.tooltip_at_pointer(at, decoration.or(widget)))
        };
        (widget, decoration, tooltip, scrollers, edges)
    }

    /// Labels observe hover in layout order, without taking part in press or touch routing.
    fn tooltip_at_pointer(&self, (x, y): (f32, f32), hit: Option<Id>) -> Option<Id> {
        let &(id, node) = self
            .tooltip_labels
            .iter()
            .filter(|&&(id, _)| self.rects_of(id).is_some_and(|(rect, _)| rect.contains(x, y)))
            .max_by_key(|&&(_, node)| (self.layers[node as usize], node))?;
        let layer = self.layers[node as usize];
        let above = hit.and_then(|hit| self.widgets.iter().rev().find(|&&(id, _)| id == hit));
        above
            .is_none_or(|&(_, n)| (layer, node) >= (self.layers[n as usize], n))
            .then_some(id)
    }

    /// The press owner and any decoration passing its press through, at a point in the last layout.
    pub(crate) fn pointer_hit(&self, at: (f32, f32)) -> (Option<Id>, Option<Id>) {
        let widget = topmost_at(&self.hits, at).map(|(id, _)| id);
        match widget.and_then(|id| self.pressed_through.get(&id)) {
            Some(&owner) => (Some(owner), widget),
            None => (widget, None),
        }
    }

    /// Finds the widget that takes the presses on each decoration: the nearest one it is in on
    /// its layer that is not a decoration itself. A decoration in none takes its own.
    pub(super) fn press_through_decorations(&mut self) {
        self.pressed_through.clear();
        if self.decorations.is_empty() {
            return;
        }
        // The widget of each node, if any, but decorations.
        let owners = &mut self.node_widgets;
        owners.clear();
        owners.resize(self.tree.nodes.len(), None);
        for &(id, node) in &self.widgets {
            owners[node as usize] = Some(id);
        }
        for &(_, node) in &self.decorations {
            owners[node as usize] = None;
        }
        for &(id, node) in &self.decorations {
            let layer = self.layers[node as usize];
            let mut at = self.tree.nodes[node as usize].parent;
            while at != NONE && self.layers[at as usize] == layer {
                if let Some(owner) = owners[at as usize] {
                    self.pressed_through.insert(id, owner);
                    break;
                }
                at = self.tree.nodes[at as usize].parent;
            }
        }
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
        self.input
            .pointer
            .is_some_and(|at| self.pointer_hit(at).0.is_some_and(|id| self.grabbers.contains(&id)))
    }

    /// Whether the scroll area `id` is being dragged or flinging.
    pub(crate) fn scrolls(&self, id: Id) -> bool {
        self.inertia.iter().any(|i| i.target() == Some(id))
    }

    /// Stops a fling on a press in its scroll area that nothing above covers, and returns whether
    /// it did, so that the press is not a click. A press elsewhere reaches its widget, and the
    /// fling goes on.
    pub(crate) fn catch_fling(&mut self) -> bool {
        let Some((x, y)) = self.input.pointer else {
            return false;
        };
        let top = self.topmost(&self.hits).map(|(_, layer)| layer);
        let mut caught = false;
        for (inertia, hits) in self.inertia.iter_mut().zip([&self.scroll_hits, &self.scroll_hits_x])
        {
            let Some(id) = inertia.flinging() else {
                continue;
            };
            let on = hits.iter().any(|&(area, rect, layer)| {
                area == id && rect.contains(x, y) && top.is_none_or(|top| layer >= top)
            });
            caught |= on && inertia.catch();
        }
        caught
    }

    /// The area a scroll along `axis` (down, across) moves from `hit`, the innermost under the
    /// pointer. Keep a gesture in its starting area unless the area explicitly hands off
    /// at an edge. Never transfer an ongoing gesture into a newly hovered descendant.
    fn gesture_target(&self, axis: usize, hit: Id, delta: f32, now: Instant) -> Id {
        let chain = || std::iter::successors(Some(hit), |id| self.scroll.get(id)?.parent);
        let room = |id: &Id| self.scroll.get(id).is_some_and(|s| s.room(delta) > 0.0);
        if self.input.touch_scroll {
            if let Some(id) = self.inertia[axis].dragging() {
                return id;
            }
        } else if let Some((id, at)) = self.scroll_gesture[axis]
            && now.saturating_duration_since(at) < GESTURE
            && chain().any(|area| area == id)
        {
            if self.scroll.get(&id).is_some_and(|s| s.chain_at_edge) && !room(&id) {
                return chain()
                    .skip_while(|&area| area != id)
                    .find(room)
                    .unwrap_or(id);
            }
            return id;
        }
        chain().find(room).unwrap_or(hit)
    }

    pub(crate) fn scroll_canvas(&mut self, id: Id, node: u32, offset: f32, extent: f32) {
        let state = self.scroll.entry(id).or_default();
        if state.offset != offset {
            // The canvas clamped the input or moved its own caret or scrollbar.
            self.inertia[0].stop(id);
            state.offset = offset;
        }
        state.chain_at_edge = true;
        let n = &mut self.tree.nodes[node as usize];
        n.extent.1 = extent;
        n.scroll.1 = super::scroll_px(offset, self.scale);
        self.scrollers.push((id, node, false));
    }

    /// The axes (down, across) a finger drag moves `targets` along: both of an area scrolling
    /// both ways, else the one the drag started along.
    fn drag_axes(&self, targets: [Option<Id>; 2], (dy, dx): (f32, f32)) -> [bool; 2] {
        let dragging = [0, 1].map(|axis| self.inertia[axis].dragging().is_some());
        if dragging != [false, false] {
            return dragging;
        }
        if let [Some(down), Some(across)] = targets
            && across == super::across(down)
        {
            return [true, true];
        }
        let sideways = targets[1].is_some() && (dx.abs() > dy.abs() || targets[0].is_none());
        [!sideways, sideways]
    }

    /// Finds the widget this frame's pinch zooms: the topmost under its center that asked for
    /// pinches in the last frame, and not covered by a higher layer. Over one, Command with the
    /// wheel pinches instead of scrolling. `top` is the topmost widget under the pointer.
    pub(super) fn route_pinch(&mut self, top: Option<(Id, u16)>) {
        self.pinched = None;
        let input = &self.input;
        let control = input.command || input.wheel_control;
        let wheel = control && !input.touch_scroll && (input.scroll, input.scroll_x) != (0.0, 0.0);
        let Some((x, y)) = input.pinch.map(|p| p.center).or(input.pointer.filter(|_| wheel)) else {
            return;
        };
        let mut best: Option<(Id, u16)> = None;
        for &(id, rect, layer) in &self.hits {
            if self.pinchers.contains(&id)
                && rect.contains(x, y)
                && best.is_none_or(|(_, top)| layer >= top)
            {
                best = Some((id, layer));
            }
        }
        let Some((id, layer)) = best else {
            return;
        };
        if top.is_some_and(|(_, above)| layer < above) {
            return;
        }
        self.pinched = Some(id);
        if wheel && input.pinch.is_none() {
            // A wheel notch zooms by about a fifth.
            let factor = (-(input.scroll + input.scroll_x) / WHEEL_ZOOM).exp();
            self.input.pinch_by(factor, (x, y));
            (self.input.scroll, self.input.scroll_x) = (0.0, 0.0);
        }
    }

    /// Skip only opted-in overlay layers. A menu underneath a floating control must
    /// still shield the document, even when the two layers are siblings.
    fn scroll_floor(&self, top: Option<(Id, u16)>) -> u16 {
        let Some((_, layer)) = top else { return 0 };
        let through = |layer| {
            self.scroll_through
                .iter()
                .any(|&node| self.layers[node as usize] == layer)
        };
        if layer == 0 || !through(layer) {
            return layer;
        }
        let Some((x, y)) = self.input.pointer else {
            return 0;
        };
        self.hits
            .iter()
            .filter(|&&(_, rect, below)| {
                below < layer && below > 0 && rect.contains(x, y) && !through(below)
            })
            .map(|&(_, _, below)| below)
            .max()
            .unwrap_or(0)
    }

    /// `top` is the topmost widget under the pointer and its layer.
    pub(super) fn route_scroll(&mut self, top: Option<(Id, u16)>, now: Instant) {
        if self.input.scroll_began {
            self.scroll_gesture = [None; 2];
        }
        let (mut dx, mut dy) = (self.input.scroll_x, self.input.scroll);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let floor = self.scroll_floor(top);
        let reachable = |hits| self.topmost(hits).filter(|&(_, layer)| layer >= floor);
        let hits = [&self.scroll_hits, &self.scroll_hits_x].map(|h| reachable(h).map(|(id, _)| id));
        let touch = self.input.touch_scroll;
        let input = hits[1].is_some_and(|id| self.editables.contains(&id));
        if !touch && hits[0].is_none() && dx == 0.0 && !input {
            // Only a horizontal area: the vertical wheel scrolls it, unless it is a text input,
            // whose text a wheel does not move.
            (dx, dy) = (dy, 0.0);
        }
        let deltas = [dy, dx];
        let targets =
            [0, 1].map(|axis| Some(self.gesture_target(axis, hits[axis]?, deltas[axis], now)));
        let moved = if touch {
            self.drag_axes(targets, (dy, dx))
        } else {
            deltas.map(|delta| delta != 0.0)
        };
        // A wheel's notches glide, unless motion is off.
        let glides = self.input.scroll_notches && !touch && self.theme.motion > 0.0;
        for axis in 0..2 {
            let (Some(id), delta) = (targets[axis], deltas[axis]) else {
                continue;
            };
            if !moved[axis] {
                continue;
            }
            if !touch {
                self.scroll_gesture[axis] = Some((id, now));
            }
            if glides {
                let at = self.input.scroll_at.unwrap_or(now);
                self.inertia[axis].notch(id, delta, at, now, self.dt);
                continue;
            }
            if let Some(state) = self.scroll.get_mut(&id) {
                state.offset += delta;
                state.moved_at = Some(now);
            }
            if touch {
                self.inertia[axis].drag(id, delta, now);
            }
        }
    }

    /// Forgets the pointer as it leaves the window. A press, or the drag it began, holds it past
    /// the edge, where the system keeps sending its moves: its last point stays, so that drag
    /// selection and edge autoscroll go on until the release, and nothing out there is hovered.
    pub(crate) fn pointer_left(&mut self) {
        if self.input.down || self.drag.is_some() || self.moves_window {
            self.pointer_outside = true;
        } else {
            self.input.pointer = None;
        }
    }

    /// Drops a press and what it began: a window that loses focus may never see the release.
    pub(crate) fn cancel_pointer(&mut self) {
        self.input.down = false;
        self.input.pressed = false;
        self.input.released = false;
        self.input.middle_down = false;
        self.input.middle_pressed = false;
        self.input.middle_released = false;
        self.active = None;
        self.middle_active = None;
        self.moves_window = false;
        self.drag_window = false;
        // A drag out to another program goes on: the focus went with it.
        if self.drag_out.is_none() {
            self.drag = None;
            self.pending_drag = None;
        }
    }

    /// Releasing on the pressed widget clicks it.
    pub(super) fn release(&mut self) {
        self.clicked = self.active.filter(|&a| self.hot == Some(a));
        self.released = self.active.take().or(self.released);
    }

    /// The widget the mouse pointer hovers. A touch does not hover.
    pub(crate) fn hovered(&self) -> Option<Id> {
        self.hot.filter(|_| !self.input.touch)
    }

    pub(super) fn pointer_cursor(&self) -> crate::CursorIcon {
        use crate::CursorIcon;
        if let Some(cursor) = self.drag_cursor {
            return cursor;
        }
        if self.drag.as_ref().is_some_and(|drag| !drag.dropped) {
            return CursorIcon::Grabbing;
        }
        if self.cursor != CursorIcon::Default {
            return self.cursor;
        }
        // Only the topmost hit can supply a fallback. Decorations forward to their owner.
        if let Some(id) = self.hovered()
            && self.active.is_none_or(|active| active == id)
            && self.access.iter().rev().find(|a| a.is_of(id)).is_some_and(|a| a.clickable())
        {
            return CursorIcon::Pointer;
        }
        CursorIcon::Default
    }

    /// The decoration the mouse pointer is on in the hovered widget.
    pub(crate) fn hovered_decoration(&self) -> Option<Id> {
        self.hot_decoration.filter(|_| !self.input.touch)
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

    /// Whether the pointer is further from where the primary button was pressed than a click
    /// moves.
    pub(crate) fn moved_from_press(&self) -> bool {
        let (Some((x, y)), Some((_, (px, py)))) = (self.input.pointer, self.last_press) else {
            return false;
        };
        (x - px).abs() > DOUBLE_CLICK_DISTANCE || (y - py).abs() > DOUBLE_CLICK_DISTANCE
    }

    /// Held and moved from the press position.
    pub(crate) fn dragged(&self) -> bool {
        let pressed_at = self.last_press.map(|(_, at)| at);
        self.input.down && self.input.pointer != pressed_at
    }

    /// Moves the window with the press that is held, once the pointer is further from where the
    /// press began than a click moves: until then the press is still a click, and from then it
    /// ends in none.
    pub(crate) fn move_window_with_press(&mut self) {
        self.moves_window = true;
        self.start_window_drag();
    }

    pub(super) fn start_window_drag(&mut self) {
        // Asked of one press, it ends with that press.
        self.moves_window &= self.input.down && !self.input.cancel;
        if self.moves_window && self.moved_from_press() {
            (self.moves_window, self.drag_window, self.active) = (false, true, None);
        }
    }

    /// Higher layers win, then later declarations.
    pub(super) fn topmost(&self, hits: &[(Id, Rect, u16)]) -> Option<(Id, u16)> {
        topmost_at(hits, self.input.pointer?)
    }

    /// Returns whether a widget in a [title bar](crate::Container::drag_window), such as its close
    /// button, is at `(x, y)` by the last layout. A host that resizes a window without decorations
    /// by its edges leaves the pointer to the interface there, so that the button is pressed in
    /// all of itself, its corner too.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Bar;
    /// # impl cpui::App for Bar {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.row().w_fill().drag_window().children(|ui| {
    /// #             ui.button("Close");
    /// #         });
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Bar;
    /// # ctx.frame(&mut target, &mut app);
    /// let (x, y) = (2.0, 2.0);
    /// if (x < 5.0 || y < 5.0) && !ctx.title_bar_widget_at(x, y) {
    ///     // Resize the window by its top left corner.
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn title_bar_widget_at(&self, x: f32, y: f32) -> bool {
        let widget = topmost_at(&self.hits, (x, y)).map(|(id, _)| id);
        let widget = widget.map(|id| self.pressed_through.get(&id).copied().unwrap_or(id));
        widget.is_some_and(|id| self.title_bar_widgets.contains(&id))
    }

    /// Returns where the widget marked as the window's
    /// [maximize button](crate::Element::maximize_button) is shown, by the last layout, in logical
    /// pixels. A host on Windows answers hit testing there as over the system's maximize button,
    /// for Snap Layouts.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Bar;
    /// # impl cpui::App for Bar {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Maximize").maximize_button();
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Bar;
    /// ctx.frame(&mut target, &mut app);
    /// if let Some(button) = ctx.maximize_button() {
    ///     // Answer `HTMAXBUTTON` over `button`.
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn maximize_button(&self) -> Option<Rect> {
        let id = self.maximize_button?;
        self.rects.get(&id).map(|&(visible, _)| visible)
    }

    /// Returns whether the pointer is in `panel` or a popup opened from it, by the last layout.
    pub(crate) fn pointer_inside(&self, panel: Id) -> bool {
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

    /// Returns `(visible, full)` rects of `id` if `(x, y)` lies inside it without being occluded
    /// by a higher overlay layer.
    pub(crate) fn pointer_in_widget(&self, id: Id, x: f32, y: f32) -> Option<(Rect, Rect)> {
        let (visible, full) = self.rects_of(id)?;
        if !visible.contains(x, y) {
            return None;
        }
        let own = self.hits.iter().find(|h| h.0 == id).map(|h| h.2)?;
        if let Some((_, top)) = self.topmost(&self.hits)
            && top > own
        {
            return None;
        }
        Some((visible, full))
    }

    /// Scrolls the area under the pointer toward an edge it is near, faster nearer the edge.
    /// Returns whether it can go on scrolling, so that frames keep coming.
    pub(crate) fn drag_scroll(&mut self) -> bool {
        let Some((x, y)) = self.input.pointer else {
            return false;
        };
        // Areas covered by a higher layer, such as an open menu, do not scroll.
        let top = self.topmost(&self.hits).map(|(_, layer)| layer);
        let mut more = false;
        for horizontal in [false, true] {
            let hits = if horizontal {
                &self.scroll_hits_x
            } else {
                &self.scroll_hits
            };
            let Some((id, layer)) = self.topmost(hits) else {
                continue;
            };
            let Some(&(_, area, _)) = hits.iter().find(|h| h.0 == id) else {
                continue;
            };
            if top.is_some_and(|top| layer < top) {
                continue;
            }
            let (at, start, len) = match horizontal {
                true => (x, area.x, area.w),
                false => (y, area.y, area.h),
            };
            let edge = SCROLL_EDGE.min(len / 4.0);
            let toward = if at < start + edge {
                (at - start) / edge - 1.0
            } else if at > start + len - edge {
                1.0 - (start + len - at) / edge
            } else {
                continue;
            };
            let Some(state) = self.scroll.get_mut(&id) else {
                continue;
            };
            let end = state.metrics().max_offset();
            state.offset = (state.offset + toward * SCROLL_SPEED * self.dt).clamp(0.0, end);
            more |= if toward < 0.0 {
                state.offset > 0.0
            } else {
                state.offset < end
            };
        }
        more
    }
}

/// The hit at `(x, y)`: higher layers win, then later declarations.
fn topmost_at(hits: &[(Id, Rect, u16)], (x, y): (f32, f32)) -> Option<(Id, u16)> {
    let mut best: Option<(Id, u16)> = None;
    for &(id, rect, layer) in hits {
        if rect.contains(x, y) && best.is_none_or(|(_, top)| layer >= top) {
            best = Some((id, layer));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    #[test]
    fn a_press_keeps_the_pointer_past_the_edge() {
        let mut ctx = Context::new(Theme::light());
        ctx.input.pointer = Some((120.0, 80.0));
        ctx.input.down = true;
        ctx.pointer_left();
        assert_eq!(
            ctx.input.pointer,
            Some((120.0, 80.0)),
            "a drag goes on past the edge"
        );
        assert!(ctx.pointer_outside, "nothing past the edge is hovered");

        // Its button let go elsewhere, the pointer leaves with nothing to hold it.
        ctx.input.down = false;
        ctx.pointer_left();
        assert_eq!(ctx.input.pointer, None);
    }
}
