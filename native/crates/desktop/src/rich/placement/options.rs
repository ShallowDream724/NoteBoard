//! Change the last placement while it is still the top undo entry.
//! Retain the staged nodes, never the files or the clipboard that supplied them.

use crate::glyphs::Glyph;
use crate::palette::Palette;
use crate::rich::{RichAction, RichView, children, kind, toolbar::rich_dropdown};
use cpui::{Key, Place, Ui};
use noteboard_document::{Arrange, Document, OnFilled, PlaceSource, PlaceTarget};

/// Document coordinates, captured before an asynchronous read can outlive a scroll.
#[derive(Clone, Copy)]
pub(crate) struct PlacementAnchor {
    x: f32,
    y: f32,
}

pub(in crate::rich) struct Options {
    pub(in crate::rich) source: PlaceSource,
    pub(in crate::rich) anchor: PlacementAnchor,
    pub(in crate::rich) revision: u64,
    pub(in crate::rich) order: u64,
    /// Every arrangement of this placement; `current` is the one applied.
    choices: Vec<(&'static str, Glyph, PlaceTarget)>,
    current: usize,
}

impl Options {
    /// Test the original slot, before placement fills it. A copy cannot return
    /// the displaced photo to the source, even if the destination is occupied.
    pub(in crate::rich) fn available(doc: &Document, source: &PlaceSource, target: &PlaceTarget) -> bool {
        match (source, target) {
            (PlaceSource::New(images), PlaceTarget::Boundary { .. }) => images.len() > 1,
            (PlaceSource::Existing { copy: false, .. }, PlaceTarget::Image { .. }) => true,
            (PlaceSource::Existing { copy: false, .. }, PlaceTarget::Cell { slot, .. }) => doc
                .rich_subtree_node(slot)
                .and_then(|node| children(node).first())
                .is_some_and(|child| kind(child) == "image"),
            _ => false,
        }
    }

    pub(in crate::rich) fn new(
        source: PlaceSource,
        target: PlaceTarget,
        anchor: PlacementAnchor,
        revision: u64,
        order: u64,
    ) -> Self {
        let choices: Vec<_> = match &target {
            PlaceTarget::Boundary { at, after, .. } => [
                ("宫格", Glyph::Grid2X2, Arrange::Grid),
                ("逐张", Glyph::Rows2, Arrange::Separate),
                ("轮播", Glyph::GalleryHorizontalEnd, Arrange::Carousel),
            ]
            .into_iter()
            .map(|(label, glyph, arrange)| {
                let choice = PlaceTarget::Boundary { at: at.clone(), after: *after, arrange };
                (label, glyph, choice)
            })
            .collect(),
            PlaceTarget::Cell { .. } | PlaceTarget::Image { .. } => {
                [("互换", Glyph::ArrowLeftRight, OnFilled::Swap), ("替换", Glyph::Replace, OnFilled::Replace)]
                    .into_iter()
                    .map(|(label, glyph, other)| {
                        let mut choice = target.clone();
                        if let PlaceTarget::Cell { filled, .. } | PlaceTarget::Image { filled, .. } = &mut choice {
                            *filled = other;
                        }
                        (label, glyph, choice)
                    })
                    .collect()
            }
            _ => unreachable!("only placements with alternatives are retained"),
        };
        let current = choices.iter().position(|(_, _, choice)| *choice == target).unwrap_or(0);
        Self { source, anchor, revision, order, choices, current }
    }

    pub(in crate::rich) fn offers(&self, target: &PlaceTarget) -> bool {
        self.choices
            .iter()
            .enumerate()
            .any(|(index, (_, _, choice))| index != self.current && choice == target)
    }
}

impl RichView {
    pub(crate) fn placement_anchor(&self, (x, y): (f32, f32)) -> PlacementAnchor {
        let viewport = self.scroll.viewport;
        PlacementAnchor {
            x: x - viewport.x,
            y: y - viewport.y + self.scroll.offset,
        }
    }

    pub(in crate::rich) fn placement_options(
        &mut self,
        ui: &mut Ui<'_>,
        revision: u64,
        palette: Palette,
    ) -> Option<RichAction> {
        let options = self.placement.options.take()?;
        let viewport = self.scroll.viewport;
        let x = viewport.x + options.anchor.x;
        let y = viewport.y + options.anchor.y - self.scroll.offset;
        if options.revision != revision
            || !viewport.contains(x, y)
            || self.read_only
            || self.placement.active
            || self.dialog_open(ui)
            || ui.key_pressed(Key::Escape)
            || ui.input().cancel
        {
            return None;
        }

        // A labelled toolbar dropdown on a raised surface, like the paste options
        // of word processors. The menu is the same one every toolbar dropdown opens.
        const WIDTH: f32 = 79. + 8.;
        const HEIGHT: f32 = 28. + 8.;
        // The viewport includes the vertical scrollbar.
        let left = (x + 10.).min(viewport.right() - WIDTH - 12.).max(viewport.x + 4.);
        let top = (y + 10.).min(viewport.bottom() - HEIGHT - 4.).max(viewport.y + 4.);
        let mut action = None;
        let mut menu_open = false;
        let (_, panel) = ui.key("placement-options", |ui| {
            ui.overlay(Place::At(left, top))
                .scroll_through()
                .p(4)
                .bg(palette.bar)
                .border(1, palette.border)
                .rounded(8)
                .shadow_md()
                .children_with_response(|ui| {
                    let (label, glyph, _) = options.choices[options.current];
                    let trigger = rich_dropdown(ui, palette, glyph, label, "放置选项", false, false);
                    let picked = ui.dropdown_menu(&trigger).metrics(156., 4., 7., 30.).children(|ui| {
                        let mut picked = None;
                        for (index, (label, glyph, _)) in options.choices.iter().enumerate() {
                            let checked = index == options.current;
                            let ink = if checked { palette.accent } else { palette.ink };
                            if ui.menu_item(label).icon(&glyph.bitmap(ink)).choice(checked).clicked() {
                                picked = Some(index);
                            }
                        }
                        picked
                    });
                    // An outside press has already closed the menu; one inside it has not.
                    menu_open = ui.popup_open(&trigger);
                    if let Some(index) = picked.flatten().filter(|&index| index != options.current) {
                        action = Some(RichAction::Rearrange(options.choices[index].2.clone()));
                    }
                })
        });
        let input = ui.input();
        if !menu_open
            && (input.pressed || input.secondary || input.middle_pressed)
            && !input.pointer.is_some_and(|(x, y)| panel.rect().contains(x, y))
        {
            ui.request_repaint();
            return None;
        }
        self.placement.options = Some(options);
        action
    }
}
