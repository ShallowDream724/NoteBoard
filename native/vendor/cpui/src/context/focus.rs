//! Keyboard: focus movement, revealing the focused widget, claimed keys and Escape.

use super::Context;
use crate::id::Id;
use crate::input::{Key, KeySet, Shortcut};
use crate::layout::NONE;

impl Context {
    /// Claims `keys`, so [`Ui::key_pressed`](crate::Ui::key_pressed) no longer reports them.
    pub(crate) fn claim_keys(&mut self, keys: KeySet) {
        self.handling = self.handling.union(keys);
    }

    pub(crate) fn key_claimed(&self, key: Key) -> bool {
        self.handled.union(self.handling).contains(key)
    }

    pub(crate) fn shortcut_claimed(&self, shortcut: Shortcut) -> bool {
        self.handled.union(self.handling).covers(shortcut)
    }

    /// Focuses a widget and builds again to apply it this frame. Key-driven focus shows the ring.
    pub(crate) fn request_focus(&mut self, id: Id) {
        // Skip if focused, else per-frame callers never idle or scroll away.
        if self.focus == Some(id) {
            return;
        }
        (self.focus, self.reveal_focus) = (Some(id), true);
        self.focus_visible = !self.input.shortcuts.is_empty() || !self.input.keys.is_empty();
        self.settle = true;
    }

    /// Waits for layout to establish which widgets are inside an open or just closing modal.
    pub(crate) fn request_widget_focus(&mut self, id: Id) {
        if self.modal_before || self.modal.is_some() {
            self.deferred_focus = Some(id);
        } else {
            self.deferred_focus = None;
            self.request_focus(id);
        }
    }

    pub(super) fn apply_deferred_focus(&mut self) {
        let Some(id) = self.deferred_focus else {
            return;
        };
        let node = self
            .focusables
            .iter()
            .chain(&self.menu_items)
            .find(|&&(target, _)| target == id)
            .map(|&(_, node)| node);
        let Some(node) = node else {
            self.deferred_focus = None;
            return;
        };
        if self.layers[node as usize] >= self.modal_floor() {
            self.deferred_focus = None;
            self.request_focus(id);
        }
    }

    /// Returns whether Escape should close this popup: it is the topmost closable one, or none was
    /// laid out last pass. Also registers it as closable and claims Escape.
    pub(crate) fn escape_closes(&mut self, closer: Id) -> bool {
        self.closers.push(closer);
        self.claim_keys(crate::input::KeySet::of(&[Key::Escape]));
        self.input.keys.contains(&Key::Escape) && self.escape_target.is_none_or(|t| t == closer)
    }

    pub(crate) fn modal_floor(&self) -> u16 {
        self.modal.map_or(0, |node| self.layers[node as usize])
    }

    /// Drops keyboard focus below the top modal, after its opening has saved the prior focus.
    pub(super) fn contain_modal_focus(&mut self) {
        if std::mem::take(&mut self.modal_focus_restored) {
            // A button can close its own dialog after this pass laid out its scrim.
            self.settle = true;
            return;
        }
        let Some(focus) = self.focus.filter(|_| self.modal.is_some()) else {
            return;
        };
        let floor = self.modal_floor();
        let inside = self
            .focusables
            .iter()
            .chain(&self.menu_items)
            .any(|&(id, node)| id == focus && self.layers[node as usize] >= floor);
        if !inside {
            self.focus = None;
            self.settle = true;
        }
    }

    /// Tab and Shift+Tab: cycles through reachable focusables within the active layer.
    pub(super) fn move_focus(&mut self) {
        let floor = self.modal_floor();
        let (tree, clips, layers) = (&self.tree, &self.clips, &self.layers);
        let reachable = |&&(_, node): &&(Id, u32)| {
            let n = node as usize;
            let seen = clips[n].intersect(tree.nodes[n].rect);
            layers[n] >= floor && ((seen.w > 0.0 && seen.h > 0.0) || self.can_reveal_for_tab(n))
        };
        let count = self.focusables.iter().filter(reachable).count();
        if count == 0 {
            return;
        }
        let current =
            (self.focusables.iter().filter(reachable)).position(|&(id, _)| Some(id) == self.focus);
        let next = match (current, self.input.shift) {
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        let id = self.focusables.iter().filter(reachable).nth(next).map(|&(id, _)| id);
        self.focus = id;
        (self.focus_visible, self.tabbed, self.reveal_focus) = (true, id, true);
    }

    fn can_reveal_for_tab(&self, node: usize) -> bool {
        let mut bounds = self.tree.nodes[node].rect;
        let mut ancestor = self.tree.nodes[node].parent;
        while bounds.w > 0.0 && bounds.h > 0.0 && ancestor != NONE {
            let n = &self.tree.nodes[ancestor as usize];
            if n.style.clip {
                let scroll = self.scrollers.iter().find(|&&(_, node)| node == ancestor);
                if let Some(state) = scroll.and_then(|(id, _)| self.scroll.get(id))
                    && state.focus_offscreen
                    && state.extent > state.viewport
                {
                    let viewport = self.clips[ancestor as usize].intersect(n.rect);
                    let overlap = viewport.intersect(bounds);
                    return viewport.w > 0.0
                        && viewport.h > 0.0
                        && if state.horizontal {
                            overlap.h > 0.0
                        } else {
                            overlap.w > 0.0
                        };
                }
                bounds = bounds.intersect(n.rect);
            }
            ancestor = n.parent;
        }
        false
    }

    /// Up and Down: cycles through the topmost menu, starting at an end if focus is outside.
    pub(super) fn move_in_menu(&mut self) {
        let step = (self.input.keys.iter()).fold(0i32, |step, key| match key {
            Key::Down => step + 1,
            Key::Up => step - 1,
            _ => step,
        });
        let layer_of = |&(_, node): &(Id, u32)| self.layers[node as usize];
        let floor = self.modal_floor();
        let Some(top) = self
            .menu_items
            .iter()
            .map(layer_of)
            .max()
            .filter(|&layer| step != 0 && layer >= floor)
        else {
            return;
        };
        let items = || self.menu_items.iter().filter(|item| layer_of(item) == top);
        let count = items().count() as i32;
        let current = items().position(|&(id, _)| Some(id) == self.focus);
        let next = match current {
            Some(i) => (i as i32 + step).rem_euclid(count),
            None if step > 0 => 0,
            None => count - 1,
        };
        self.focus = items().nth(next as usize).map(|&(id, _)| id);
        self.focus_visible = true;
        // Scroll the item into view in a tall menu.
        self.reveal_focus = true;
    }

    /// Scrolls enclosing scroll areas minimally to show the focused widget; laid out next pass.
    pub(super) fn reveal_focused(&mut self) {
        /// Margin to the scroll area edge.
        const MARGIN: f32 = 8.0;
        let Some(focus) = self.focus else {
            return;
        };
        // Menu items are not tab stops but arrows focus them.
        let mut candidates = self.focusables.iter().chain(&self.menu_items);
        let Some(&(_, node)) = candidates.find(|&&(id, _)| id == focus) else {
            return;
        };
        let mut rect = self.tree.nodes[node as usize].rect;
        let mut parent = self.tree.nodes[node as usize].parent;
        while parent != NONE {
            let n = &self.tree.nodes[parent as usize];
            let scroller = self.scrollers.iter().find(|&&(_, s)| s == parent);
            if let Some(state) = scroller.and_then(|&(id, _)| self.scroll.get_mut(&id)) {
                let p = n.style.padding;
                let len = state.viewport;
                let (start, item) = if state.horizontal {
                    (n.rect.x + p.left, (rect.x, rect.w))
                } else {
                    (n.rect.y + p.top, (rect.y, rect.h))
                };
                // Past the end scrolls back; if too big, align the start.
                let before = item.0 - (start + MARGIN);
                let after = item.0 + item.1 - (start + len - MARGIN);
                let delta = if before < 0.0 {
                    before
                } else if after > 0.0 {
                    after.min(before)
                } else {
                    0.0
                };
                let max = (state.extent - len).max(0.0);
                let offset = (state.offset + delta).clamp(0.0, max);
                let moved = offset - state.offset;
                if moved != 0.0 {
                    state.offset = offset;
                    self.relayout = true;
                    if state.horizontal {
                        rect.x -= moved;
                    } else {
                        rect.y -= moved;
                    }
                }
            }
            parent = n.parent;
        }
    }
}
