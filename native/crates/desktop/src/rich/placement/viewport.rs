//! Keep a drop in view across source removal, virtual layout and image decoding.
use crate::rich::{Draw, RichView};
use cpui::{Input, Response, Ui};
use noteboard_document::{Document, PlaceTarget, SemanticAnchor};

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
    pub(crate) fn media_target_anchor(&self, target: &PlaceTarget) -> Option<PlacementAnchor> {
        let (rect, top) = self.placement.zones.destination(target)?;
        Some(self.placement_anchor((rect.x + rect.w / 2., rect.y), top))
    }

    pub(in crate::rich) fn capture_paste_position(&mut self) {
        if self.editor.pasting() && self.editor.pending_paste.is_none() {
            let rect = self.editor.selection().and_then(|(a, b)| {
                self.editor.caret_rect(a).or_else(|| self.editor.caret_rect(b))
            }).unwrap_or(self.scroll.viewport);
            self.placement.paste_origin = Some(self.placement_anchor((rect.x, rect.y), rect.y));
        } else if self.editor.pending_paste.is_none() {
            self.placement.paste_origin = None;
        }
    }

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

/// A block paste leaves a writable paragraph immediately after the media.
/// Resolve in that paragraph's own parent, including nested lists and callouts.
pub(in crate::rich) fn pasted_image(
    document: &Document, caret: &SemanticAnchor, count: usize,
) -> Option<SemanticAnchor> {
    let mut tail = caret.clone();
    tail.byte_in_value = 0;
    while !matches!(crate::rich::kind(document.rich_subtree_node(&tail)?), "paragraph" | "heading") {
        tail.path.pop()?;
    }
    let mut image = tail.sibling(-(count as isize))?;
    let node = document.rich_subtree_node(&image)?;
    if crate::rich::kind(node) == "imageCollection" {
        let slot = node["content"].as_array()?.iter().position(|slot|
            slot["content"][0]["type"] == "image")?;
        image.path.extend([slot, 0]);
    } else if crate::rich::kind(node) != "image" {
        return None;
    }
    Some(image)
}

pub(in crate::rich) fn media_count(action: &crate::rich::RichAction) -> usize {
    use crate::rich::RichAction;
    let nodes = match action {
        RichAction::PasteSelection { nodes, .. } | RichAction::PasteAtBoundary { nodes, .. } => nodes,
        RichAction::PreparedPaste(paste) => return paste.media_count,
        _ => return 0,
    };
    let visible = nodes.iter().filter(|n| crate::rich::kind(n) != "annotationStore");
    if visible.clone().all(|n| matches!(crate::rich::kind(n), "image" | "imageCollection")) {
        visible.count()
    } else {
        0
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
        // Keep the landing as close as possible to the preview while fitting
        // the entire frame. Give up padding first, then show a tall photo from the top.
        let room = (self.content.viewport.h - height).max(0.);
        let inset = 8.0_f32.min(room * 0.5);
        let y = drop.top.clamp(inset, room - inset);
        drop.widget = Some((*target, y));
    }
}
