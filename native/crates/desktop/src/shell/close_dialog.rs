use super::{Desktop, Palette, Tab, display_path};
use crate::app::CLOSE_DIALOG;
use cpui::{Color, Font, FontWeight, IconName, Style, Ui};

#[derive(Clone, Copy)]
enum Action {
    Cancel,
    Discard,
    Stage,
    Save,
}

impl Desktop {
    pub(super) fn close_dialog(&mut self, ui: &mut Ui<'_>) -> bool {
        let Some(review) = &self.pending_close else {
            if ui.is_dialog_open(CLOSE_DIALOG) {
                ui.close_dialog(CLOSE_DIALOG);
            }
            return false;
        };
        if !ui.is_dialog_open(CLOSE_DIALOG) {
            ui.open_dialog(CLOSE_DIALOG);
        }
        let tabs = if let [doc] = review.documents.as_slice() {
            self.tab(doc.id).into_iter().collect()
        } else {
            let by_id: std::collections::HashMap<_, _> =
                self.tabs.iter().map(|tab| (tab.id, tab)).collect();
            review
                .documents
                .iter()
                .filter_map(|doc| by_id.get(&doc.id).copied())
                .collect()
        };
        let dialog = Confirmation {
            tabs,
            updated: review.updated,
            annotation: review.annotation_tab().is_some(),
            can_stage: self.recovery.available(),
        };
        let action = ui.key((review.target, &review.documents), |ui| {
            dialog.show(ui, self.theme.palette())
        });
        if let Some(action) = action
            && let Some(review) = self.pending_close.take()
        {
            ui.close_dialog(CLOSE_DIALOG);
            match action {
                Action::Discard => self.close_approved(review, ui),
                Action::Save => self.save_and_close(review, ui),
                Action::Stage => self.stage_and_close(review, ui),
                Action::Cancel => {
                    self.preferences.cancel_update_close();
                    self.focus_editor = true;
                }
            }
        }
        true
    }
}

struct Confirmation<'a> {
    tabs: Vec<&'a Tab>,
    updated: bool,
    annotation: bool,
    can_stage: bool,
}

#[cfg(test)]
pub(super) fn preview(ui: &mut Ui<'_>, palette: Palette, tabs: &[Tab]) {
    if !ui.is_dialog_open(CLOSE_DIALOG) {
        ui.open_dialog(CLOSE_DIALOG);
    }
    Confirmation {
        tabs: tabs.iter().collect(),
        updated: false,
        annotation: false,
        can_stage: true,
    }
    .show(ui, palette);
}

fn path_label(tab: &Tab) -> String {
    tab.path
        .as_ref()
        .map_or_else(|| tab.title.clone(), |path| display_path(path))
}

impl Confirmation<'_> {
    fn show(&self, ui: &mut Ui<'_>, palette: Palette) -> Option<Action> {
        let single = match self.tabs.as_slice() {
            [] => return Some(Action::Cancel),
            [tab] => Some(*tab),
            _ => None,
        };
        let title = match single {
            Some(tab) => format!("\"{}\" 未保存", tab.title),
            None => format!("{} 个文件未保存", self.tabs.len()),
        };
        let message = match (single.is_some(), self.can_stage) {
            (true, true) => "此文件有未保存的修改。可保存到原位置，或另存到暂存区后关闭。",
            (false, true) => "以下文件有未保存的修改。可保存到原位置，或另存到暂存区后关闭。",
            (true, false) => "此文件有未保存的修改。是否保存后关闭？",
            (false, false) => "以下文件有未保存的修改。是否保存后关闭？",
        };
        let notes = [
            self.updated.then_some("未保存的修改已变化，请重新确认。"),
            self.annotation.then_some(if self.can_stage {
                "保存正文前请先处理未保存的说明。暂存会保留说明草稿。"
            } else {
                "保存正文前请先处理未保存的说明。"
            }),
        ];
        let (window_w, window_h) = ui.window_size();
        let font = ui.theme().font_size;
        let scale = font / 13.;
        let heading = Font::ui(16. * scale).weight(FontWeight::SEMIBOLD);
        let width = (ui.measure_text(heading, &title) + 86.)
            .clamp(470. * scale, 560. * scale)
            .min(window_w - 32.);
        let pad = if width < 380. || window_h < 300. {
            14.
        } else {
            24.
        };
        let inner = (width - 2. - pad * 2.).max(1.);
        let header = 26. * scale;
        let line = 22. * scale;
        let lines = |text| (ui.measure_text(Font::ui(14. * scale), text) / inner).ceil();
        let mut body = header + 16. + lines(message) * line;
        for note in notes.into_iter().flatten() {
            body += 8. + lines(note) * line;
        }
        let list_top = body + 8.;
        let row_height = 24. * scale;
        if single.is_none() {
            body = list_top + self.tabs.len().min(9) as f32 * row_height;
        }
        let actions: &[_] = if self.can_stage {
            &[Action::Cancel, Action::Discard, Action::Stage, Action::Save]
        } else {
            &[Action::Cancel, Action::Discard, Action::Save]
        };
        let row_width = |actions: &[Action]| {
            actions
                .iter()
                .map(|action| action.width() * scale)
                .sum::<f32>()
                + 8. * (actions.len() - 1) as f32
        };
        let per_row = if inner >= row_width(actions) {
            actions.len()
        } else if inner >= row_width(&actions[actions.len() - 2..]) {
            2
        } else {
            1
        };
        let rows = actions.len().div_ceil(per_row) as f32;
        let footer = rows * 35. * scale + (rows - 1.) * 8.;
        let chrome = 2. + pad * 2. + 20. + footer;
        body = body.min((window_h - 32. - chrome).max(0.));
        let mut action = None;
        ui.dialog(CLOSE_DIALOG)
            .title(&title)
            .frame(width, body + chrome)
            .children(|ui| {
                ui.column().w_fill().p(pad).gap(20).children(|ui| {
                    // Only the review scrolls. The same choices stay reachable with long lists,
                    // additional validation messages, or a short window.
                    ui.scroll().w_fill().h(body).gap(0).children(|ui| {
                        ui.row()
                            .w_fill()
                            .h(header)
                            .gap(12)
                            .items_center()
                            .children(|ui| {
                                ui.icon(IconName::Warning)
                                    .size(24)
                                    .text_color(Color::hex(0xf59e0b));
                                let label = ui
                                    .text(&title)
                                    .w_fill()
                                    .truncate()
                                    .font_semibold()
                                    .text_size(16. * scale)
                                    .text_color(palette.heading);
                                if let Some(tab) = single {
                                    label.tooltip(path_label(tab));
                                }
                            });
                        ui.column()
                            .w_fill()
                            .pt(16)
                            .gap(8)
                            .text_size(14. * scale)
                            .line_height(line)
                            .text_color(palette.muted)
                            .children(|ui| {
                                ui.text(message).w_fill();
                                for note in notes.into_iter().flatten() {
                                    ui.text(note).w_fill();
                                }
                                if single.is_none() {
                                    self.file_list(
                                        ui,
                                        palette,
                                        (body - list_top).max(row_height),
                                        row_height,
                                    );
                                }
                            });
                    });
                    ui.column().w_fill().gap(8).children(|ui| {
                        for row in actions.chunks(per_row) {
                            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                                for &choice in row {
                                    if choice.button(ui, palette, scale, self.annotation) {
                                        action = Some(choice);
                                    }
                                }
                            });
                        }
                    });
                });
            });
        if ui.is_dialog_open(CLOSE_DIALOG) {
            action
        } else {
            Some(Action::Cancel)
        }
    }

    fn file_list(&self, ui: &mut Ui<'_>, p: Palette, height: f32, row_height: f32) {
        let font = ui.theme().font_size;
        ui.list(self.tabs.len())
            .h(height)
            .row_height(row_height)
            .show(|ui, i| {
                let tab = self.tabs[i];
                ui.row()
                    .w_fill()
                    .h(row_height)
                    .pl(6)
                    .gap(8)
                    .items_center()
                    .text_size(font)
                    .text_color(p.faint)
                    .children(|ui| {
                        ui.text("•");
                        ui.text(&tab.title)
                            .w_fill()
                            .truncate()
                            .tooltip(path_label(tab));
                    });
            });
    }
}

impl Action {
    fn width(self) -> f32 {
        match self {
            Self::Cancel => 56.,
            Self::Discard => 69.,
            Self::Stage => 76.,
            Self::Save => 80.,
        }
    }

    fn button(self, ui: &mut Ui<'_>, p: Palette, scale: f32, annotation: bool) -> bool {
        let accent = p.accent_strong;
        let red = Color::hex(0xef4444);
        let (label, icon, border, bg, hover, pressed, ink, over) = match self {
            Self::Cancel => (
                "取消", None, p.border, p.bar, p.hover, p.active, p.ink, p.ink,
            ),
            Self::Discard => {
                let ink = if p.dark { Color::hex(0xf87171) } else { red };
                (
                    "不保存",
                    None,
                    p.border.mix(ink, if p.dark { 0.35 } else { 0.30 }),
                    p.bar.mix(red, if p.dark { 0.14 } else { 0.08 }),
                    p.bar.mix(red, if p.dark { 0.24 } else { 0.18 }),
                    p.bar.mix(red, if p.dark { 0.32 } else { 0.28 }),
                    ink,
                    Color::hex(if p.dark { 0xfca5a5 } else { 0xdc2626 }),
                )
            }
            Self::Stage => (
                "暂存",
                Some(IconName::Archive),
                p.border.mix(accent, if p.dark { 0.38 } else { 0.28 }),
                p.bar.mix(accent, if p.dark { 0.14 } else { 0.09 }),
                p.bar.mix(accent, if p.dark { 0.24 } else { 0.18 }),
                p.bar.mix(accent, if p.dark { 0.34 } else { 0.28 }),
                if p.dark { Color::hex(0x93c5fd) } else { accent },
                if p.dark { Color::hex(0xbfdbfe) } else { accent },
            ),
            Self::Save => {
                return ui
                    .button("保存")
                    .primary()
                    .icon(IconName::Save)
                    .w(self.width() * scale)
                    .metrics(35. * scale, 0., 6., 13. * scale, 14. * scale)
                    .font_weight(FontWeight::MEDIUM)
                    .disabled(annotation)
                    .clicked();
            }
        };
        let mut clicked = false;
        ui.container(Style::column().border(1, border).rounded(6).p(1))
            .children(|ui| {
                let button = ui
                    .button(label)
                    .w(self.width() * scale - 2.)
                    .metrics(35. * scale - 2., 0., 5., 13. * scale, 14. * scale)
                    .colors(bg, hover, pressed, ink, over);
                let button = if let Some(icon) = icon {
                    button.icon(icon)
                } else {
                    button
                };
                clicked = button.clicked();
            });
        clicked
    }
}
