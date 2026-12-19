//! Dragging an image that is already in the note. It moves by default and
//! copies while Ctrl is held; the drop point resolves like any other source.

use super::{Origin, Via};
use crate::palette::Palette;
use crate::rich::{Draw, RichAction, RichView};
use cpui::{CursorIcon, Key, Response, Ui};
use noteboard_document::{Document, PlaceSource, SemanticAnchor};

const START: f32 = 5.0;

pub(in crate::rich) struct Drag {
    image: SemanticAnchor,
    origin: (f32, f32),
    version: u64,
    /// A carousel keeps horizontal drags for turning pages.
    swipe: bool,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Pressed,
    Dragging,
    /// Cancelled with the button still down: the release is not a click.
    Cancelled,
}

impl Draw<'_, '_> {
    /// Arms a drag when `target`, the photo at `self.path`, is pressed.
    /// Returns whether that photo is being dragged, so it ignores the click.
    pub(in crate::rich) fn press_image(
        &mut self,
        ui: &Ui<'_>,
        target: &Response,
        swipe: bool,
        moving: bool,
    ) -> bool {
        let read_only = self.content.read_only;
        let image = SemanticAnchor {
            block_index: self.index,
            path: self.path.clone(),
            byte_in_value: 0,
        };
        let Some(state) = self.placement.as_deref_mut() else {
            return false;
        };
        let input = ui.input();
        if input.pressed
            && target.pressed()
            && !moving
            && !read_only
            && !input.touch
            && let Some(origin) = input.pointer
        {
            state.drag = Some(Drag {
                image: image.clone(),
                origin,
                version: self.version,
                swipe,
                phase: Phase::Pressed,
            });
        }
        state.drag.as_ref().is_some_and(|drag| {
            drag.phase != Phase::Pressed && drag.image == image
        })
    }
}

impl super::State {
    /// The photo at `block`, `path` is being dragged and should look lifted.
    pub(in crate::rich) fn lifted(&self, block: usize, path: &[usize]) -> bool {
        self.drag.as_ref().is_some_and(|drag| {
            drag.phase == Phase::Dragging
                && drag.image.block_index == block
                && drag.image.path == path
        })
    }
}

impl RichView {
    /// Advances an image drag after the frame has registered its drop areas.
    pub(in crate::rich) fn drag_image(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        palette: Palette,
    ) -> Option<RichAction> {
        let mut drag = self.placement.drag.take()?;
        let input = ui.input();
        let (pointer, down, released, copy) =
            (input.pointer, input.down, input.released, input.command);
        let cancelled = input.cancel
            || ui.key_pressed(Key::Escape)
            || self.version != Some(drag.version);
        if drag.phase == Phase::Cancelled {
            if down {
                self.placement.drag = Some(drag);
            }
            return None;
        }
        if drag.phase == Phase::Pressed {
            if let Some((x, y)) = pointer {
                let (dx, dy) = ((x - drag.origin.0).abs(), (y - drag.origin.1).abs());
                if dx.max(dy) >= START {
                    if drag.swipe && dx > dy {
                        return None;
                    }
                    drag.phase = Phase::Dragging;
                }
            }
            if drag.phase == Phase::Pressed {
                if down && !cancelled {
                    self.placement.drag = Some(drag);
                }
                return None;
            }
        }
        if cancelled || !(down || released) {
            self.end_placement();
            ui.request_repaint();
            if down {
                drag.phase = Phase::Cancelled;
                self.placement.drag = Some(drag);
            }
            return None;
        }
        if pointer.is_none() {
            // The button can stay down outside the window. Re-entry starts a fresh hover.
            self.end_placement();
        }
        let origin = Origin::Existing {
            image: drag.image.clone(),
            copy,
        };
        let plan = pointer
            .and_then(|point| self.placement(document, point, &origin, Via::Drop, palette, ui));
        if released {
            self.end_placement();
            ui.request_repaint();
            return plan.map(|plan| RichAction::Place {
                source: PlaceSource::Existing {
                    image: drag.image,
                    copy,
                },
                anchor: pointer.map(|point| self.placement_anchor(point, &plan.target)),
                target: plan.target,
            });
        }
        let inside = pointer.is_some_and(|(x, y)| self.scroll.viewport.contains(x, y));
        ui.set_drag_cursor(match (&plan, copy) {
            (Some(_), true) => CursorIcon::Copy,
            (Some(_), false) => CursorIcon::Move,
            (None, _) if inside => CursorIcon::Grabbing,
            (None, _) => CursorIcon::NotAllowed,
        });
        self.placement.drag = Some(drag);
        None
    }
}
