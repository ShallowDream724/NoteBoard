use super::super::block_handle_view::{DropFeedback, show_drag};
use super::{CursorIcon, Draw, Key, Rect, Response, RichAction, SemanticAnchor, Ui};

#[derive(Clone, Copy)]
struct Press {
    origin: (f32, f32),
    version: u64,
    direction: Direction,
}

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Pending,
    Vertical,
    Cancelled,
}

impl Draw<'_, '_> {
    /// A vertical drag can move a slot's photo immediately before or after
    /// the group. Horizontal drags stay with the carousel until release.
    pub(super) fn detach_drag(
        &mut self,
        ui: &mut Ui<'_>,
        target: &Response,
        group: Rect,
        moving: bool,
    ) -> bool {
        if self.content.read_only || ui.input().touch {
            return false;
        }
        let mut press = ui.local_mut("slot-photo-press", || None::<Press>, Option::take);
        let input = ui.input();
        if input.pressed {
            press = input
                .pointer
                .filter(|_| target.pressed() && !moving)
                .map(|origin| Press {
                    origin,
                    version: self.version,
                    direction: Direction::Pending,
                });
        }
        let Some(mut drag) = press else { return false };
        let pointer = input.pointer;
        let released = input.released;
        let ended = released || input.cancel || !input.down;
        if input.cancel
            || moving
            || self.version != drag.version
            || input.keys.contains(&Key::Escape)
        {
            drag.direction = Direction::Cancelled;
        }
        if let Some((x, y)) = pointer
            && drag.direction == Direction::Pending
        {
            let dx = (x - drag.origin.0).abs();
            let dy = (y - drag.origin.1).abs();
            if dx.max(dy) >= 5. {
                drag.direction = if dy >= dx {
                    Direction::Vertical
                } else {
                    Direction::Cancelled
                };
            }
        }
        if !ended && target.pressed() {
            ui.local_mut(
                "slot-photo-press",
                || None::<Press>,
                |stored| *stored = Some(drag),
            );
        }
        if drag.direction != Direction::Vertical {
            return drag.direction == Direction::Cancelled;
        }
        let viewport = self.content.viewport;
        let drop = pointer.and_then(|(x, y)| {
            if !viewport.contains(x, y) || group.h <= 0. || (y - drag.origin.1).abs() < 14. {
                return None;
            }
            if y < group.y - 4. {
                Some(false)
            } else if y > group.bottom() + 4. {
                Some(true)
            } else {
                None
            }
        });
        if ended {
            if released
                && target.released()
                && let Some(after) = drop
            {
                *self.action = Some(RichAction::DetachImage {
                    at: SemanticAnchor {
                        block_index: self.index,
                        path: self.path.clone(),
                        byte_in_value: 0,
                    },
                    after,
                });
            }
            ui.request_repaint();
        } else {
            ui.set_drag_cursor(if drop.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::NotAllowed
            });
            let line = drop.map(|after| {
                let y = if after { group.bottom() } else { group.y };
                Rect::new(group.x, y - 1., group.w, 2.)
            });
            let feedback = if drop.is_some() {
                DropFeedback::Allowed
            } else if pointer.is_some_and(|(x, y)| viewport.contains(x, y)) {
                DropFeedback::Invalid
            } else {
                DropFeedback::Outside
            };
            show_drag(
                ui,
                self.content.palette,
                viewport,
                pointer,
                line,
                "图片",
                feedback,
            );
        }
        true
    }
}
