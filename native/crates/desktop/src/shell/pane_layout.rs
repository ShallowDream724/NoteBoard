use cpui::{Rect, Response, Style, Ui};

use super::{EmbeddedPane, HEADER};
use crate::{
    Palette,
    app::{
        Desktop,
        panes::{DragTab, GroupId, Layout, Side},
    },
};

const DIVIDER: f32 = 4.;
const MIN_PANE: f32 = 160.;

impl Desktop {
    pub(super) fn editor_panes(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        palette: Palette,
        menu_open: &mut bool,
    ) -> Option<EmbeddedPane> {
        let split = self.panes.split() && self.active.is_some();
        if split
            && ui.input().pressed
            && !self.panes.body_blocked
            && !*menu_open
            && self.pending_close.is_none()
            && self.save_dialog.is_none()
            && !self.preferences.is_open(ui)
            && !self.move_dialog_open()
            && let Some((x, y)) = ui.pointer()
            && let Some((group, id)) = self.panes.body_rects.iter().find_map(|(&group, rect)| {
                (group != self.panes.active && rect.contains(x, y))
                    .then(|| self.panes.selected(group).map(|id| (group, id)))
                    .flatten()
            })
        {
            self.activate_in_group(group, id, ui);
            if self.panes.active == group {
                ui.clear_focus();
            }
        }
        self.panes.body_rects.clear();
        let layout = if split {
            self.panes.layout.clone()
        } else {
            Layout::Group(self.panes.active)
        };
        let mut surface = None;
        self.render_panes(
            ui,
            &layout,
            width,
            height,
            split,
            palette,
            menu_open,
            &mut surface,
        );
        surface
    }

    fn render_panes(
        &mut self,
        ui: &mut Ui<'_>,
        layout: &Layout,
        width: f32,
        height: f32,
        split: bool,
        palette: Palette,
        menu_open: &mut bool,
        surface: &mut Option<EmbeddedPane>,
    ) {
        match layout {
            Layout::Group(group) => ui.key(("pane-group", group), |ui| {
                self.render_pane(
                    ui, *group, width, height, split, palette, menu_open, surface,
                );
            }),
            Layout::Split {
                id,
                vertical,
                first,
                second,
            } => ui.key(("pane-divider", id), |ui| {
                let available = (if *vertical { height } else { width } - DIVIDER).max(2.);
                let min = MIN_PANE.min(available * 0.33);
                let previous = self.panes.ratios.get(id).copied().unwrap_or(0.5);
                let initial = (available * previous).clamp(min, available - min);
                let mut length = initial;
                let dimensions = |value| {
                    if *vertical {
                        (width, value)
                    } else {
                        (value, height)
                    }
                };
                ui.container(Style::column().size(width, height).overflow_hidden())
                    .children(|ui| {
                        let resize = ui
                            .resizable(&mut length)
                            .min(min)
                            .max(available - min)
                            .divider(DIVIDER, 10., palette.tree_border, palette.accent_strong);
                        let resize = if *vertical { resize.vertical() } else { resize };
                        resize
                            .first(|ui| {
                                let (w, h) = dimensions(initial);
                                self.render_panes(
                                    ui, first, w, h, split, palette, menu_open, surface,
                                );
                            })
                            .second(|ui| {
                                let (w, h) = dimensions(available - initial);
                                self.render_panes(
                                    ui, second, w, h, split, palette, menu_open, surface,
                                );
                            });
                    });
                if length != initial {
                    self.panes.ratios.insert(*id, length / available);
                    ui.request_repaint();
                }
            }),
        }
    }

    fn render_pane(
        &mut self,
        ui: &mut Ui<'_>,
        group: GroupId,
        width: f32,
        height: f32,
        split: bool,
        palette: Palette,
        menu_open: &mut bool,
        surface: &mut Option<EmbeddedPane>,
    ) {
        let tabs_height = if split {
            HEADER.min((height - 1.).max(0.))
        } else {
            0.
        };
        let height = (height - tabs_height).max(1.);
        ui.container(
            Style::column()
                .size(width, height + tabs_height)
                .overflow_hidden(),
        )
        .children(|ui| {
            if split {
                ui.container(
                    Style::row()
                        .size(width, tabs_height)
                        .overflow_hidden()
                        .bg(palette.titlebar),
                )
                .children(|ui| *menu_open |= self.tab_strip(ui, group, width, palette).0);
            }
            let active = self.panes.active == group;
            let id = if active {
                self.active
            } else {
                self.panes.selected(group)
            };
            let previous_owner = id.and_then(|id| self.pane_view_owner(id));
            if let Some(id) = id {
                self.use_pane_view(group, id);
            } else if split {
                return;
            }
            let (_, response) = ui
                .container(Style::stack().size(width, height).overflow_hidden())
                .children_with_response(|ui| {
                    let embedded =
                        self.editor_area(ui, id, active, width, height, palette, menu_open);
                    if active {
                        *surface = embedded;
                    }
                });
            if !active && let (Some(owner), Some(id)) = (previous_owner, id) {
                self.use_pane_view(owner, id);
            }
            self.panes.body_rects.insert(group, response.rect());
            self.pane_drop(ui, group, &response, width, height, palette);
        });
    }

    fn pane_drop(
        &mut self,
        ui: &mut Ui<'_>,
        group: GroupId,
        body: &Response,
        width: f32,
        height: f32,
        palette: Palette,
    ) {
        let target = ui.drop_target::<DragTab>(body);
        let (Some((x, y)), Some(drag)) = (target.pointer_relative(), target.payload().copied())
        else {
            return;
        };
        let side = drop_side(x, y);
        let allowed = match side {
            Some(side) => self.can_split_tab(drag, group, false).then_some(Some(side)),
            None => (drag.0 != group).then_some(None),
        };
        let Some(side) = allowed else {
            return;
        };
        let dropped = ui.drop_target::<DragTab>(body).drop();
        let (x, y, w, h) = match side {
            Some(Side::Left) => (0., 0., width / 2., height),
            Some(Side::Right) => (width / 2., 0., width / 2., height),
            Some(Side::Top) => (0., 0., width, height / 2.),
            Some(Side::Bottom) => (0., height / 2., width, height / 2.),
            None => (0., 0., width, height),
        };
        let bounds = body.rect();
        let parent = ui.container_rect().unwrap_or_default();
        ui.container(
            Style::stack()
                .size(w, h)
                .absolute()
                .offset(x + bounds.x - parent.x, y + bounds.y - parent.y),
        )
        .children(|ui| {
            ui.canvas(w, h).decorative().paint(|p| {
                p.rect(Rect::new(0., 0., w, h), palette.accent.alpha(0.18));
            });
        });
        if let Some(drag) = dropped {
            if let Some(side) = side {
                self.split_tab(drag, group, side, false, ui);
            } else {
                self.move_tab_into(drag, group, None, ui);
            }
        }
    }
}

fn drop_side(x: f32, y: f32) -> Option<Side> {
    [
        (x, Side::Left),
        (1. - x, Side::Right),
        (y, Side::Top),
        (1. - y, Side::Bottom),
    ]
    .into_iter()
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .and_then(|(distance, side)| (distance < 0.24).then_some(side))
}
