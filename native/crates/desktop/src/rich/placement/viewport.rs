//! Keep a drop in view across source removal, virtual layout and image decoding.
use crate::rich::{Draw, RichView};
use cpui::{Input, Response, Ui};
use noteboard_document::SemanticAnchor;

/// The pointer and the receiving surface, relative to the viewport at release.
#[derive(Clone, Copy)]
pub(crate) struct PlacementAnchor {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) offset: f32,
    pub(super) interaction: u64,
    top: f32,
}

pub(in crate::rich) struct Landing {
    pub(in crate::rich) image: SemanticAnchor,
    top: f32,
    revision: u64,
    widget: Option<(Response, f32)>,
}

impl RichView {
    pub(crate) fn placement_anchor(&self, (x, y): (f32, f32), top: f32) -> PlacementAnchor {
        let viewport = self.scroll.viewport;
        PlacementAnchor {
            x: x - viewport.x,
            y: y - viewport.y,
            offset: self.scroll.offset,
            interaction: self.placement.interaction,
            top: top - viewport.y,
        }
    }

    pub(in crate::rich) fn finish_drop(&mut self, anchor: PlacementAnchor, image: SemanticAnchor, revision: u64) {
        // Rebinding the old prose selection to the end of the edited source
        // would reveal unrelated text, sometimes many screens away.
        self.editor.clear_selection();
        self.placement.landing = Some(Landing {
            image, revision, top: anchor.top, widget: None,
        });
    }
}

impl super::State {
    pub(in crate::rich) fn still_at_drop(&self, anchor: PlacementAnchor) -> bool {
        self.interaction == anchor.interaction
    }

    /// A queued download and a pending layout both yield to new input.
    pub(in crate::rich) fn begin_frame(
        &mut self, input: &Input, revision: u64, shown: &[usize], navigating: bool,
    ) -> Option<usize> {
        if navigating || self.active || input.pressed
            || input.cancel || input.scroll != 0. || input.scroll_x != 0.
            || !input.keys.is_empty() || !input.shortcuts.is_empty() || !input.text.is_empty()
        {
            self.interaction = self.interaction.wrapping_add(1);
            self.landing = None;
        }
        let mut landing = self.landing.take()?;
        if landing.revision != revision {
            return None;
        }
        let slot = shown.binary_search(&landing.image.block_index).ok()?;
        landing.widget = None;
        self.landing = Some(landing);
        Some(slot)
    }

    pub(in crate::rich) fn anchor_viewport(&self, ui: &mut Ui<'_>, area: &Response) {
        if let Some((widget, y)) = self.landing.as_ref().and_then(|landing| landing.widget) {
            ui.anchor_scroll_y(area, &widget, y);
        }
    }
}

impl Draw<'_, '_> {
    pub(in crate::rich) fn dropped_page(&self) -> Option<usize> {
        let image = &self.placement.as_ref()?.landing.as_ref()?.image;
        let &[page, 0] = image.path.strip_prefix(self.path.as_slice())? else { return None };
        (image.block_index == self.index).then_some(page)
    }

    pub(in crate::rich) fn anchor_drop(&mut self, target: &Response, height: f32) {
        let Some(drop) = self.placement.as_mut().and_then(|state| state.landing.as_mut()) else { return };
        if drop.image.block_index != self.index || drop.image.path != self.path {
            return;
        }
        // Keep the receiving row where it was. At an edge, make room for
        // the result without letting a tall photo displace the entire view.
        let view = self.content.viewport.h.max(0.);
        let inset = 8.0_f32.min(view * 0.5);
        let visible = height.min(view * 0.5 - inset);
        let y = drop.top.clamp(inset + visible - height, view - inset - visible);
        drop.widget = Some((*target, y));
    }
}
