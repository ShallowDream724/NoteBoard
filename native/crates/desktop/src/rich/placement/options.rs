//! Change the last placement while it is still the top undo entry.
//! Retain the staged nodes, never the files or the clipboard that supplied them.

use crate::palette::Palette;
use crate::rich::{RichAction, RichView, children, kind};
use cpui::{IconName, Key, Place, Ui};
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
    choices: Vec<(&'static str, PlaceTarget)>,
    open: bool,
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
        mut target: PlaceTarget,
        anchor: PlacementAnchor,
        revision: u64,
        order: u64,
    ) -> Self {
        let choices = match &mut target {
            PlaceTarget::Boundary { at, after, arrange } => [
                ("宫格", Arrange::Grid),
                ("逐张", Arrange::Separate),
                ("轮播", Arrange::Carousel),
            ]
            .into_iter()
            .filter(|(_, mode)| mode != arrange)
            .map(|(label, arrange)| {
                (
                    label,
                    PlaceTarget::Boundary {
                        at: at.clone(),
                        after: *after,
                        arrange,
                    },
                )
            })
            .collect(),
            PlaceTarget::Cell { filled, .. } | PlaceTarget::Image { filled, .. } => {
                let (label, other) = match filled {
                    OnFilled::Swap => ("替换", OnFilled::Replace),
                    OnFilled::Replace => ("互换", OnFilled::Swap),
                };
                *filled = other;
                vec![(label, target)]
            }
            _ => unreachable!("only placements with alternatives are retained"),
        };
        Self {
            source,
            anchor,
            revision,
            order,
            choices,
            open: false,
        }
    }

    pub(in crate::rich) fn offers(&self, target: &PlaceTarget) -> bool {
        self.choices.iter().any(|(_, choice)| choice == target)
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
        let mut options = self.placement.options.take()?;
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

        const WIDTH: f32 = 102.;
        const ROW: f32 = 26.;
        let rows = if options.open {
            1 + options.choices.len()
        } else {
            1
        };
        let height = ROW * rows as f32 + 6.;
        // The viewport includes the vertical scrollbar.
        let left = (x + 10.).min(viewport.right() - WIDTH - 12.).max(viewport.x + 4.);
        let top = (y + 10.).min(viewport.bottom() - height - 4.).max(viewport.y + 4.);
        let mut action = None;
        let (_, panel) = ui.key("placement-options", |ui| {
            ui.overlay(Place::At(left, top))
                .scroll_through()
                .w(WIDTH)
                .p(2)
                .bg(palette.bar)
                .border(1, palette.border)
                .rounded(8)
                .shadow_md()
                .children_with_response(|ui| {
                    if ui
                        .button("放置选项")
                        .icon(if options.open { IconName::ChevronUp } else { IconName::ChevronDown })
                        .ghost()
                        .metrics(ROW, 6., 6., 13., 14.)
                        .w_fill()
                        .clicked()
                    {
                        options.open = !options.open;
                        ui.request_repaint();
                    }
                    if options.open {
                        for (label, target) in &options.choices {
                            if ui
                                .button(*label)
                                .ghost()
                                .metrics(ROW, 6., 6., 13., 14.)
                                .w_fill()
                                .clicked()
                            {
                                action = Some(RichAction::Rearrange(target.clone()));
                                ui.request_repaint();
                            }
                        }
                    }
                })
        });
        let input = ui.input();
        if (input.pressed || input.secondary || input.middle_pressed)
            && !input.pointer.is_some_and(|(x, y)| panel.rect().contains(x, y))
        {
            ui.request_repaint();
            return None;
        }
        self.placement.options = Some(options);
        action
    }
}
