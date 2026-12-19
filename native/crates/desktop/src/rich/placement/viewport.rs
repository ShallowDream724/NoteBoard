//! Keep a drop in view across source removal, virtual layout and image decoding.
use crate::rich::{Draw, RichView};
use cpui::{Input, Response, Ui};
use noteboard_document::{PlaceTarget, SemanticAnchor};

/// The pointer and the destination block, relative to the viewport at release.
#[derive(Clone, Copy)]
pub(crate) struct PlacementAnchor {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) offset: f32,
    pub(super) interaction: u64,
    block_top: f32,
}

pub(in crate::rich) struct Landing {
    pub(in crate::rich) image: SemanticAnchor,
    block_top: f32,
    revision: u64,
    settled: bool,
}

impl RichView {
    pub(crate) fn placement_anchor(&self, (x, y): (f32, f32), target: &PlaceTarget) -> PlacementAnchor {
        let at = match target {
            PlaceTarget::Cell { slot, .. } => slot,
            PlaceTarget::Gap { collection, .. } | PlaceTarget::Append { collection } => collection,
            PlaceTarget::Image { image, .. } | PlaceTarget::Beside { image, .. } => image,
            PlaceTarget::Boundary { at, .. } => at,
        };
        let below = at.path.is_empty() && matches!(target, PlaceTarget::Boundary { after: true, .. });
        let top = self.block_controls.mounted.iter()
            .find(|(index, _)| *index == at.block_index)
            .map_or(y, |(_, rect)| if below { rect.bottom() } else { rect.y });
        let viewport = self.scroll.viewport;
        PlacementAnchor {
            x: x - viewport.x,
            y: y - viewport.y,
            offset: self.scroll.offset,
            interaction: self.placement.interaction,
            block_top: top - viewport.y,
        }
    }

    pub(in crate::rich) fn finish_drop(&mut self, anchor: PlacementAnchor, image: SemanticAnchor, revision: u64) {
        // Rebinding the old prose selection to the end of the edited source
        // would reveal unrelated text, sometimes many screens away.
        self.editor.clear_selection();
        self.placement.landing = Some(Landing {
            image, revision, block_top: anchor.block_top, settled: false,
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
    ) -> Option<(usize, f32)> {
        if navigating || self.active || input.pressed
            || input.cancel || input.scroll != 0. || input.scroll_x != 0.
            || !input.keys.is_empty() || !input.shortcuts.is_empty() || !input.text.is_empty()
        {
            self.interaction = self.interaction.wrapping_add(1);
            self.landing = None;
        }
        let landing = self.landing.take()?;
        if landing.revision != revision || landing.settled {
            return None;
        }
        let slot = shown.binary_search(&landing.image.block_index).ok()?;
        let top = landing.block_top;
        self.landing = Some(landing);
        Some((slot, top))
    }
}

impl Draw<'_, '_> {
    pub(in crate::rich) fn dropped_page(&self) -> Option<usize> {
        let image = &self.placement.as_ref()?.landing.as_ref()?.image;
        let &[page, 0] = image.path.strip_prefix(self.path.as_slice())? else { return None };
        (image.block_index == self.index).then_some(page)
    }

    pub(in crate::rich) fn reveal_drop(&mut self, ui: &mut Ui<'_>, target: &Response, height: f32, pending: bool) {
        let Some(drop) = self.placement.as_mut().and_then(|state| state.landing.as_mut()) else { return };
        if drop.image.block_index != self.index || drop.image.path != self.path {
            return;
        }
        // CPUI reveals the actual photo after layout, even inside a tall grid.
        // Wait for the decoded size to reach the previous frame's bounds.
        ui.scroll_into_view(target);
        let rect = target.rect();
        let viewport = self.content.viewport;
        drop.settled = !pending && (rect.h - height).abs() < 1.
            && rect.intersect(viewport).h > 0.;
    }
}
