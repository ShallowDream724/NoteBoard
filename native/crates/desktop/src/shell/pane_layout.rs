use cpui::{Rect, Style, Ui};

use super::{EmbeddedPane, HEADER};
use crate::{
    Palette,
    app::{
        Desktop,
        panes::{GroupId, Layout, PANE_DIVIDER},
    },
};

#[cfg(test)]
mod tests;

impl Desktop {
    pub(super) fn top_pane_tabs(&self, editor: Rect) -> Vec<(GroupId, Rect)> {
        let mut tabs = Vec::new();
        if self.panes.split() && self.active.is_some() {
            self.collect_top_pane_tabs(&self.panes.layout, editor.x, editor.w, &mut tabs);
        }
        tabs
    }

    fn collect_top_pane_tabs(&self, layout: &Layout, x: f32, width: f32, tabs: &mut Vec<(GroupId, Rect)>) {
        match layout {
            Layout::Group(group) => tabs.push((*group, Rect::new(x, 0., width, HEADER))),
            Layout::Split { vertical: true, first, .. } => {
                self.collect_top_pane_tabs(first, x, width, tabs);
            }
            Layout::Split { id, first, second, .. } => {
                let (available, _, initial) = self.panes.split_lengths(*id, width);
                self.collect_top_pane_tabs(first, x, initial, tabs);
                self.collect_top_pane_tabs(second, x + initial + PANE_DIVIDER, available - initial, tabs);
            }
        }
    }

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
            && self.drops.pane_drag(ui).is_none()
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
        self.panes.group_rects.clear();
        let layout = if split {
            self.panes.layout.clone()
        } else {
            Layout::Group(self.panes.active)
        };
        let mut surface = None;
        let (_, response) = ui.container(Style::column().size(width, height).overflow_hidden())
            .children_with_response(|ui| self.render_panes(
                ui, &layout, width, height, split, true, palette, menu_open, &mut surface,
            ));
        self.panes.layout_area = Some(response);
        surface
    }

    fn render_panes(
        &mut self,
        ui: &mut Ui<'_>,
        layout: &Layout,
        width: f32,
        height: f32,
        split: bool,
        touches_titlebar: bool,
        palette: Palette,
        menu_open: &mut bool,
        surface: &mut Option<EmbeddedPane>,
    ) {
        match layout {
            Layout::Group(group) => ui.key(("pane-group", group), |ui| {
                self.render_pane(
                    ui, *group, width, height, split, touches_titlebar, palette, menu_open, surface,
                );
            }),
            Layout::Split {
                id,
                vertical,
                first,
                second,
            } => ui.key(("pane-divider", id), |ui| {
                // The top pane already has its tab row in the window header.
                // Include that row in the split's proportion to keep both pane
                // frames equally tall at the default position.
                let titlebar = if *vertical && touches_titlebar { HEADER } else { 0. };
                let length = if *vertical { height } else { width };
                let (available, min, first_length) = self.panes.split_lengths(*id, length + titlebar);
                let min_first = (min - titlebar).max(1.);
                let initial = (first_length - titlebar).max(min_first);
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
                            .min(min_first)
                            .min_rest(min)
                            .max(available - min - titlebar)
                            .divider(PANE_DIVIDER, PANE_DIVIDER, palette.tree_border, palette.accent_strong);
                        let resize = if *vertical { resize.vertical() } else { resize };
                        resize
                            .first(|ui| {
                                let (w, h) = dimensions(initial);
                                self.render_panes(
                                    ui, first, w, h, split, touches_titlebar, palette, menu_open, surface,
                                );
                            })
                            .second(|ui| {
                                let (w, h) = dimensions(available - titlebar - initial);
                                self.render_panes(
                                    ui, second, w, h, split, touches_titlebar && !*vertical, palette, menu_open, surface,
                                );
                            });
                    });
                if length != initial {
                    self.panes.ratios.insert(*id, (length + titlebar) / available);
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
        touches_titlebar: bool,
        palette: Palette,
        menu_open: &mut bool,
        surface: &mut Option<EmbeddedPane>,
    ) {
        let tabs_height = if split && !touches_titlebar {
            HEADER.min((height - 1.).max(0.))
        } else {
            0.
        };
        let height = (height - tabs_height).max(1.);
        let (_, frame) = ui.container(
            Style::column()
                .size(width, height + tabs_height)
                .overflow_hidden(),
        )
        .children_with_response(|ui| {
            if tabs_height > 0. {
                ui.container(
                    Style::row()
                        .size(width, tabs_height)
                        .overflow_hidden()
                        .bg(palette.titlebar),
                )
                .children(|ui| *menu_open |= self.tab_strip(ui, group, width, tabs_height, palette).0);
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
                    let embedded = self.with_pane_input(ui, |desktop, ui| {
                        desktop.editor_area(ui, group, id, active, width, height, palette, menu_open)
                    });
                    if active {
                        *surface = embedded;
                    }
                });
            if self.panes.active != group && let (Some(owner), Some(id)) = (previous_owner, id) {
                self.use_pane_view(owner, id);
            }
            self.panes.body_rects.insert(group, response.rect());
        });
        let mut rect = frame.rect();
        if split && touches_titlebar && rect.h > 0. {
            rect.y -= HEADER;
            rect.h += HEADER;
        }
        self.panes.group_rects.insert(group, rect);
    }
}
