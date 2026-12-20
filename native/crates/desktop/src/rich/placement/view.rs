//! The rich view's side of placement: resolving the pointer against the
//! areas drawn last frame, and showing what releasing there will do.

use super::{Hit, Origin, Plan, Via, Zone, Zones, boundary, plan};
use crate::palette::Palette;
use crate::rich::{RichView, block_handle_view::drop_indicator, kind};
use cpui::{Color, Font, FontWeight, Place, Rect, Style, Ui};
use noteboard_document::{Document, SemanticAnchor};

#[derive(Default)]
pub(in crate::rich) struct State {
    pub(in crate::rich) zones: Zones,
    held: Option<Zone>,
    /// A gesture is under way: hover controls stay out of the preview's way.
    pub(in crate::rich) active: bool,
    /// Where the gesture was last resolved, for scrolling at the viewport's edges.
    point: Option<(f32, f32)>,
    pub(super) drag: Option<super::drag::Drag>,
    pub(super) confirm: Option<super::paste::Confirm>,
    pub(in crate::rich) options: Option<super::Options>,
    pub(in crate::rich) landing: Option<super::viewport::Landing>,
    pub(in crate::rich) paste_origin: Option<super::PlacementAnchor>,
    pub(super) interaction: u64,
}

impl RichView {
    /// What releasing `origin` at `point` would do, with its preview drawn.
    /// Call every frame while the gesture lasts, then `end_placement`.
    pub(crate) fn placement(
        &mut self,
        document: &Document,
        point: (f32, f32),
        origin: &Origin,
        via: Via,
        palette: Palette,
        ui: &mut Ui<'_>,
    ) -> Option<(Plan, super::PlacementAnchor)> {
        if !self.placement.active {
            // An external drag starts outside the window, so no pointer press
            // has released a previous search or outline navigation target.
            self.center = None;
            self.placement.active = true;
            ui.request_repaint();
        }
        self.placement.point = Some(point);
        if via == Via::Drop {
            self.placement.zones.hover.advance(self.placement.point, self.scroll.viewport, ui);
        }
        let hit = self.placement_hit(document, point, ui);
        self.placement.held = hit.as_ref().map(|hit| hit.zone.clone());
        let hit = hit?;
        let plan = plan(origin, &hit.zone, via, self.presentation.ask_before_replacing)?;
        if via == Via::Drop {
            preview(ui, palette, &hit, &plan.label, self.scroll.viewport, point);
        }
        Some((plan, self.placement_anchor(point, hit.top)))
    }

    pub(crate) fn end_placement(&mut self) {
        self.placement.zones.hover.reset();
        self.placement.held = None;
        self.placement.point = None;
        self.placement.active = false;
    }

    /// Scrolling speed while a gesture rests near the top or bottom edge.
    pub(in crate::rich) fn placement_scroll_speed(&self) -> f32 {
        self.placement
            .point
            .filter(|_| self.placement.active)
            .map_or(0.0, |(_, y)| crate::rich::scroll::edge_speed(self.scroll.viewport, y))
    }

    fn placement_hit(&self, document: &Document, (x, y): (f32, f32), ui: &Ui<'_>) -> Option<Hit> {
        let viewport = self.scroll.viewport;
        if self.read_only
            || self.annotation_body
            || self.dialog_open(ui)
            || self.viewer.is_some()
            || !viewport.contains(x, y)
        {
            return None;
        }
        let held = self.placement.held.as_ref();
        if let Some(hit) = self.placement.zones.hit((x, y), held) {
            return Some(hit);
        }
        let top = self.block_controls.mounted.iter().map(|&(index, rect)| (SemanticAnchor::block(index), rect));
        let nested = self.block_controls.nested.iter().cloned();
        let entries = top
            .chain(nested)
            .filter(|(at, _)| takes_media_beside(document, at))
            .map(|(at, rect)| (at, rect, false))
            .collect();
        let (at, after, line) = boundary(entries, viewport, viewport, (x, y))?;
        Some(Hit { zone: Zone::Boundary { at, after }, rect: line, top: line.y })
    }
}

/// Media can sit beside top-level blocks and beside blocks directly inside a
/// quote, callout or disclosure — not between list items or table cells.
fn takes_media_beside(document: &Document, at: &SemanticAnchor) -> bool {
    let Some((_, parent)) = at.path.split_last() else {
        return true;
    };
    let parent = SemanticAnchor { path: parent.to_vec(), ..at.clone() };
    document
        .rich_subtree_node(&parent)
        .is_some_and(|node| matches!(kind(node), "blockquote" | "githubAlert" | "disclosure"))
}

fn preview(ui: &mut Ui<'_>, palette: Palette, hit: &Hit, label: &str, viewport: Rect, pointer: (f32, f32)) {
    let rect = hit.rect;
    let area = |ui: &mut Ui<'_>, fill: Color| {
        let visible = viewport.intersect(rect);
        if visible.w > 0. && visible.h > 0. {
            ui.decorative_overlay(
                Place::At(visible.x, visible.y),
                Style::column()
                    .w(visible.w)
                    .h(visible.h)
                    .rounded(8)
                    .bg(fill)
                    .border(2.0, palette.accent),
            );
        }
    };
    match &hit.zone {
        Zone::Cell { filled: false, .. } | Zone::Append { .. } => area(ui, palette.accent.alpha(0.10)),
        // Dim what is about to be replaced or swapped.
        Zone::Cell { filled: true, .. } | Zone::Photo { part: super::Part::Center, .. } => {
            area(ui, Color::hex(0).alpha(0.32))
        }
        Zone::Photo { part: super::Part::Left | super::Part::Right, .. } => {
            area(ui, palette.accent.alpha(0.16))
        }
        Zone::Gap { .. } => area(ui, palette.accent),
        Zone::Photo { .. } | Zone::Boundary { .. } => drop_indicator(ui, palette, rect, viewport),
    }
    chip(ui, palette, label, pointer);
}

/// The action's name beside the pointer.
fn chip(ui: &mut Ui<'_>, palette: Palette, label: &str, (x, y): (f32, f32)) {
    let font = Font::ui(12.0).weight(FontWeight::SEMIBOLD);
    let width = ui.measure_text(font, label) + 20.;
    let (window_width, window_height) = ui.window_size();
    let x = (x + 16.).clamp(4., (window_width - width - 4.).max(4.));
    let y = (y + 18.).clamp(4., (window_height - 30.).max(4.));
    let style = Style::column()
        .w(width)
        .h(26.)
        .rounded(13)
        .bg(palette.accent)
        .shadow(16, 6, Color::hex(0).alpha(0.18));
    ui.decorative_overlay_with(Place::At(x, y), style, |ui| {
        ui.canvas(width, 26.).decorative().paint(|p| {
            p.text(font, (10., 5.), label, palette.paper);
        });
    });
}
