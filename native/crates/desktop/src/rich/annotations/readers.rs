use super::{Document, Palette, Path, RichAction, RichView, Target};
use crate::rich::Presentation;
use cpui::{Color, CursorIcon, Font, IconName, Key, Place, Rect, Response, Ui};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const ENTER: Duration = Duration::from_millis(270);
const LEAVE: Duration = Duration::from_millis(300);

struct Trigger {
    id: String,
    widget: Response,
    rect: Rect,
    immediate: bool,
    keyboard: bool,
}

#[derive(Default)]
pub(in crate::rich) struct Readers {
    hit: Option<Trigger>,
    pending: Option<(String, Instant)>,
    panels: Vec<Panel>,
    suppressed: Option<String>,
}

struct Panel {
    id: String,
    trigger: Response,
    revision: u64,
    document: Document,
    view: Box<RichView>,
    rect: Rect,
    pinned: bool,
    keyboard: bool,
    focus: bool,
    leave: Option<Instant>,
    gesture: Option<(bool, Rect, (f32, f32))>,
    resized: bool,
}

impl Readers {
    pub(in crate::rich) fn trigger(
        &mut self,
        id: &str,
        widget: Response,
        rect: Rect,
        immediate: bool,
        keyboard: bool,
    ) {
        self.hit = Some(Trigger {
            id: id.into(),
            widget,
            rect,
            immediate,
            keyboard,
        });
    }

    pub(in crate::rich) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        parent: &Document,
        bounds: Rect,
        palette: Palette,
        path: Option<&Path>,
        mut presentation: Presentation,
    ) -> Option<RichAction> {
        let now = Instant::now();
        let hit = self.hit.take();
        if hit
            .as_ref()
            .is_none_or(|t| t.immediate || Some(&t.id) != self.suppressed.as_ref())
        {
            self.suppressed = None;
        }
        let hovered = hit.as_ref().map(|t| t.id.as_str());
        if let Some(t) = hit.as_ref().filter(|_| self.suppressed.is_none()) {
            if let Some(panel) = self.panels.iter_mut().find(|p| p.id == t.id) {
                panel.focus |= t.keyboard;
                panel.keyboard |= t.keyboard;
                panel.leave = None;
                self.pending = None;
            } else {
                if self.pending.as_ref().is_none_or(|(id, _)| *id != t.id) {
                    self.pending = Some((t.id.clone(), now + ENTER));
                }
                let deadline = self.pending.as_ref().unwrap().1;
                if t.immediate || self.panels.iter().any(|p| !p.pinned) || now >= deadline {
                    self.pending = None;
                    if let Ok(document) = parent.annotation_draft(Some(&t.id)) {
                        self.panels.retain(|p| p.pinned);
                        let mut view = RichView::read_only();
                        view.annotation_body = true;
                        self.panels.push(Panel {
                            id: t.id.clone(),
                            trigger: t.widget,
                            revision: parent.revision(),
                            document,
                            view: Box::new(view),
                            rect: Rect::new(t.rect.x, t.rect.y + t.rect.h + 6., 340., 180.),
                            pinned: false,
                            keyboard: t.keyboard,
                            focus: t.keyboard,
                            leave: None,
                            gesture: None,
                            resized: false,
                        });
                        ui.request_repaint();
                    }
                } else {
                    ui.request_repaint_after(deadline - now);
                }
            }
        } else {
            self.pending = None;
        }
        presentation.size = 13.;
        presentation.line_height = 1.65;
        let mut action = None;
        let mut escape = ui.input().keys.contains(&Key::Escape);
        let top = self.panels.last().map(|p| p.id.clone());
        self.panels.retain_mut(|panel| {
            if parent.revision() != panel.revision {
                let Ok(document) = parent.annotation_draft(Some(&panel.id)) else {
                    return false;
                };
                panel.document = document;
                panel.revision = parent.revision();
            }
            let inside = ui.pointer().is_some_and(|(x, y)| panel.rect.contains(x, y));
            if !panel.pinned && !inside && hovered != Some(&panel.id) {
                if ui.input().pressed {
                    ui.request_repaint();
                    return false;
                }
                if !panel.keyboard {
                    let deadline = *panel.leave.get_or_insert(now + LEAVE);
                    if now >= deadline {
                        ui.request_repaint();
                        return false;
                    }
                    ui.request_repaint_after(deadline - now);
                }
            } else {
                panel.leave = None;
            }
            if ui.input().cancel
                && let Some((_, rect, _)) = panel.gesture.take()
            {
                panel.rect = rect;
                ui.request_repaint();
            }
            if escape && top.as_ref() == Some(&panel.id) {
                escape = false;
                if let Some((_, rect, _)) = panel.gesture.take() {
                    panel.rect = rect;
                } else {
                    self.suppressed = Some(panel.id.clone());
                    ui.focus(&panel.trigger);
                    ui.request_repaint();
                    return false;
                }
            }
            panel.view.configure(presentation);
            panel.constrain(bounds);
            let id = panel.id.clone();
            let mut close = false;
            ui.key(("annotation-reader", id.as_str()), |ui| {
                let r = panel.rect;
                ui.overlay(Place::At(r.x, r.y))
                    .w(r.w)
                    .h(r.h)
                    .rounded(10)
                    .bg(palette.paper)
                    .border(1, palette.border)
                    .shadow(18, 5, Color::hex(0).alpha(0.14))
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(36)
                            .px(8)
                            .items_center()
                            .gap(2)
                            .children(|ui| {
                                let title = ui
                                    .canvas((r.w - 134.).max(1.), 32.)
                                    .keys(&[Key::Left, Key::Right, Key::Up, Key::Down])
                                    .aria_label(if panel.pinned {
                                        "移动说明，使用方向键"
                                    } else {
                                        "补充说明"
                                    })
                                    .paint(|p| {
                                        let font = Font::ui(12.).bold();
                                        p.text(
                                            font,
                                            (4., (32. - p.font_line_height(font)) / 2.),
                                            "补充说明",
                                            palette.ink,
                                        );
                                        if p.response().focus_ring() > 0. {
                                            p.line((3., 29.), (54., 29.), 1., palette.accent);
                                        }
                                    });
                                if panel.pinned {
                                    panel.handle(ui, title, false);
                                }
                                let delete =
                                    button(ui, palette, "删除说明及全部引用", IconName::Trash);
                                if delete.clicked() {
                                    action = Some(RichAction::RemoveAnnotation(id.clone()));
                                    close = true;
                                }
                                let edit = button(ui, palette, "编辑说明", IconName::Edit);
                                if std::mem::take(&mut panel.focus) {
                                    ui.focus(&edit);
                                }
                                if edit.clicked() {
                                    action = Some(RichAction::OpenAnnotation(Target::Existing(
                                        id.clone(),
                                    )));
                                }
                                if button(
                                    ui,
                                    palette,
                                    if panel.pinned {
                                        "取消固定"
                                    } else {
                                        "固定说明"
                                    },
                                    IconName::Pin,
                                )
                                .clicked()
                                {
                                    panel.pinned = !panel.pinned;
                                    panel.keyboard = false;
                                    ui.request_repaint();
                                }
                                close |= button(ui, palette, "关闭说明", IconName::Close).clicked();
                            });
                        ui.separator();
                        if !close {
                            let body = panel.view.show(
                                ui,
                                &panel.document,
                                panel.revision,
                                0,
                                0,
                                palette,
                                (r.h - 42.).max(1.),
                                path,
                            );
                            if let Some(link @ RichAction::FollowLink(_)) = body {
                                action = Some(link);
                            }
                            if !panel.resized {
                                let height =
                                    (panel.view.scroll.space(0, panel.view.visible_blocks.len())
                                        + 71.)
                                        .clamp(101., 400.)
                                        .min((bounds.h - 16.).max(1.));
                                if (height - r.h).abs() > 1. {
                                    panel.rect.h = height;
                                    ui.request_repaint();
                                }
                            }
                        }
                    });
                if panel.pinned {
                    let grip = ui
                        .overlay(Place::At(r.x + r.w - 16., r.y + r.h - 16.))
                        .scroll_through()
                        .w(15)
                        .h(15)
                        .children(|ui| {
                            ui.canvas(15., 15.)
                                .keys(&[Key::Left, Key::Right, Key::Up, Key::Down])
                                .aria_label("调整说明大小，使用方向键")
                                .paint(|p| {
                                    for start in [2., 6., 10.] {
                                        p.line(
                                            (start, 13.),
                                            (13., start),
                                            1.,
                                            if p.response().focus_ring() > 0. {
                                                palette.accent
                                            } else {
                                                palette.faint
                                            },
                                        );
                                    }
                                })
                        });
                    panel.handle(ui, grip, true);
                }
            });
            if close {
                self.suppressed = Some(panel.id.clone());
                ui.focus(&panel.trigger);
                ui.request_repaint();
            }
            !close
        });
        action
    }
}

impl Panel {
    fn constrain(&mut self, bounds: Rect) {
        let w = (bounds.w - 16.).max(1.);
        let h = (bounds.h - 16.).max(1.);
        let r = &mut self.rect;
        r.w = r.w.clamp(w.min(240.), w);
        r.h = r.h.clamp(h.min(96.), h);
        r.x = r.x.clamp(bounds.x + 8., bounds.x + 8. + (w - r.w).max(0.));
        r.y = r.y.clamp(bounds.y + 8., bounds.y + 8. + (h - r.h).max(0.));
    }

    fn handle(&mut self, ui: &mut Ui<'_>, control: Response, resize: bool) {
        if ui.input().cancel || ui.input().keys.contains(&Key::Escape) {
            return;
        }
        ui.grab(&control);
        if control.hovered() || control.pressed() {
            ui.set_cursor(if resize {
                CursorIcon::ResizeNwse
            } else if control.pressed() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
        }
        let (origin, dx, dy) = if control.pressed()
            && let Some(point) = ui.pointer()
        {
            let (_, origin, start) = *self.gesture.get_or_insert((resize, self.rect, point));
            (origin, point.0 - start.0, point.1 - start.1)
        } else {
            if self.gesture.is_some_and(|(s, _, _)| s == resize) {
                self.gesture = None;
            }
            let step = match (resize, ui.input().shift) {
                (false, false) => 10.,
                (false, true) => 30.,
                (true, false) => 16.,
                (true, true) => 40.,
            };
            let key = |key| {
                if ui.key_pressed_on(&control, key) {
                    step
                } else {
                    0.
                }
            };
            (
                self.rect,
                key(Key::Right) - key(Key::Left),
                key(Key::Down) - key(Key::Up),
            )
        };
        if dx != 0. || dy != 0. || control.pressed() {
            if resize {
                self.resized = true;
                self.rect.w = origin.w + dx;
                self.rect.h = origin.h + dy;
            } else {
                self.rect.x = origin.x + dx;
                self.rect.y = origin.y + dy;
            }
            ui.request_repaint();
        }
    }
}

fn button(ui: &mut Ui<'_>, palette: Palette, text: &str, icon: IconName) -> Response {
    ui.button(text)
        .icon(icon)
        .icon_only()
        .tooltip(text)
        .ghost()
        .w(27)
        .metrics(27., 0., 4., 12., 14.)
        .colors(
            palette.paper.alpha(0.),
            palette.hover,
            palette.selected,
            palette.faint,
            palette.accent,
        )
        .response()
}
