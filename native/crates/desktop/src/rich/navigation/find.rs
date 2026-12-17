use super::{Document, Navigation, Palette, RichView, matches};
use cpui::{IconName, Key, Place, Ui};

const RESULT_HEIGHT: f32 = 26.;

impl RichView {
    pub(in crate::rich) fn draw_document_find(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        source_caret: usize,
        palette: Palette,
    ) {
        let viewport = self.scroll.viewport;
        if viewport.w <= 0. {
            ui.request_repaint();
            return;
        }
        let width = (viewport.w - 24.).clamp(1., 380.);
        let x = viewport.right() - width - 12.;
        let y = viewport.y + 12.;
        let height = (viewport.h - 76.).clamp(RESULT_HEIGHT, 156.);
        let close = ui.key("document-find", |ui| {
            ui.overlay(Place::At(x, y))
                .w(width)
                .p(8)
                .gap(5)
                .bg(palette.paper)
                .border(1, palette.border)
                .rounded(8)
                .shadow_md()
                .children(|ui| {
                    self.navigation
                        .find_contents(ui, document, version, palette, height)
                })
        });
        if close {
            self.navigation.find_open = false;
            self.navigation.selected_match = None;
            self.editor.focus_at_source(document, source_caret);
            ui.request_repaint();
        }
    }
}

impl Navigation {
    fn find_contents(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        version: u64,
        palette: Palette,
        max_height: f32,
    ) -> bool {
        let mut chosen = None;
        let mut revised = false;
        let close = ui.row().w_fill().items_center().gap(4).children(|ui| {
            let input = ui
                .text_input(&mut self.query)
                .icon(IconName::Search)
                .small()
                .w_fill()
                .placeholder("查找正文")
                .aria_label("查找正文")
                .response();
            if std::mem::take(&mut self.focus_query) {
                ui.focus(&input);
            }
            revised = self
                .matches_for
                .as_ref()
                .is_none_or(|(rev, query)| *rev != version || query != &self.query);
            if revised {
                self.matches = matches(document, self.query.trim());
                self.matches_for = Some((version, self.query.clone()));
                self.selected_match = None;
            }
            let count = self.matches.len();
            let prev = find_button(
                ui,
                "上一个匹配项",
                "上一个匹配项 (Shift+Enter)",
                IconName::ChevronUp,
                count == 0,
            ) || input.submitted() && ui.input().shift;
            let next = find_button(
                ui,
                "下一个匹配项",
                "下一个匹配项 (Enter)",
                IconName::ChevronDown,
                count == 0,
            ) || input.submitted() && !ui.input().shift;
            if count > 0 && (prev || next) {
                chosen = Some(match (self.selected_match, prev) {
                    (None, true) => count - 1,
                    (None, false) => 0,
                    (Some(i), true) => (i + count - 1) % count,
                    (Some(i), false) => (i + 1) % count,
                });
            }
            let escape = crate::rich::cancelled_input(ui, &input)
                || (ui.input().preedit.is_empty() && ui.key_pressed(Key::Escape));
            if escape {
                ui.take_key(Key::Escape);
            }
            find_button(ui, "关闭查找", "关闭查找 (Esc)", IconName::Close, false) || escape
        });
        if close {
            return true;
        }
        if self.query.trim().is_empty() {
            return false;
        }
        if self.matches.is_empty() {
            ui.text("正文没有匹配项")
                .text_sm()
                .text_color(palette.muted);
            return false;
        }

        let count = self.matches.len();
        let status = match chosen.or(self.selected_match) {
            Some(index) => format!("第 {} 项 / 共 {count} 项", index + 1),
            None => format!("{count} 个匹配项"),
        };
        ui.text(status).text_sm().text_color(palette.muted);
        let height = (count as f32 * RESULT_HEIGHT).min(max_height);
        let selected = chosen.or(self.selected_match);
        let list = ui
            .list(count)
            .row_height(RESULT_HEIGHT)
            .h(height)
            .show(|ui, index| {
                if result(
                    ui,
                    &self.matches[index],
                    index,
                    selected == Some(index),
                    palette,
                ) {
                    chosen = Some(index);
                }
            });
        if revised || chosen.is_some() {
            ui.scroll_to_row(&list, chosen.unwrap_or_default());
        }
        if let Some(index) = chosen {
            self.selected_match = Some(index);
            self.center_match = true;
            self.focus_query = true;
            ui.request_repaint();
        }
        false
    }
}

fn result(ui: &mut Ui<'_>, hit: &super::FindHit, index: usize, selected: bool, p: Palette) -> bool {
    ui.stack().w_fill().h(RESULT_HEIGHT).children(|ui| {
        let row = ui
            .button("")
            .aria_label(&hit.label)
            .ghost()
            .metrics(RESULT_HEIGHT, 0., 4., 12., 14.)
            .colors(
                if selected { p.active } else { p.paper },
                p.hover,
                p.active,
                p.ink,
                p.ink,
            )
            .w_fill()
            .response();
        ui.row()
            .w_fill()
            .h(RESULT_HEIGHT)
            .items_center()
            .px(5)
            .gap(0)
            .overflow_hidden()
            .children(|ui| {
                ui.text((index + 1).to_string())
                    .text_size(11)
                    .text_color(p.muted)
                    .w(26);
                let label = &hit.label;
                let tail = if let Some(range) = &hit.emphasis {
                    if range.start > 0 {
                        ui.text(&label[..range.start])
                            .text_size(12)
                            .text_color(p.ink);
                    }
                    ui.text(&label[range.clone()])
                        .text_size(12)
                        .font_semibold()
                        .text_color(p.accent);
                    &label[range.end..]
                } else {
                    label.as_str()
                };
                ui.text(tail)
                    .text_size(12)
                    .text_color(p.ink)
                    .w_fill()
                    .truncate();
            });
        if row.hovered() && ui.measure_text(cpui::Font::ui(12.), &hit.label) > row.rect().w - 36. {
            ui.tooltip(&row, &hit.label);
        }
        row.clicked()
    })
}

fn find_button(
    ui: &mut Ui<'_>,
    label: &str,
    tooltip: &str,
    icon: IconName,
    disabled: bool,
) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .small()
        .ghost()
        .tooltip(tooltip)
        .disabled(disabled)
        .clicked()
}
