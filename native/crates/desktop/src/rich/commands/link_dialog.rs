use super::{INSERT_DIALOG, InsertDraft, Palette, RichAction, RichFormat};
use crate::{glyphs::Glyph, rich::links::valid_href};
use cpui::{Color, IconName, Rect, Response, Ui};
use serde_json::json;

#[cfg(test)]
mod tests;

impl InsertDraft {
    pub(super) fn show_link(&mut self, ui: &mut Ui<'_>, palette: Palette) -> Option<RichAction> {
        let editing = self.replace_link;
        let title = if editing {
            "编辑超链接"
        } else {
            "插入超链接"
        };
        let focus_url = !editing && !self.initial_title.trim().is_empty();
        let width = (ui.window_size().0 * 0.92).min(440.);
        let mut close = false;
        let mut remove = false;
        let mut submit = false;
        ui.dialog(INSERT_DIALOG)
            .title(title)
            .frame(width, 276.)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(48)
                    .px(16)
                    .items_center()
                    .gap(8)
                    .children(|ui| {
                        ui.canvas(16., 16.).paint(|p| {
                            p.icon(IconName::Link, Rect::new(0., 0., 16., 16.), palette.accent);
                        });
                        ui.text(title)
                            .font_semibold()
                            .text_size(14)
                            .text_color(palette.ink);
                        ui.spacer();
                        close = ui
                            .button("关闭")
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .tooltip("关闭 (Esc)")
                            .w(24)
                            .metrics(24., 0., 4., 12., 16.)
                            .colors(
                                palette.paper.alpha(0.),
                                palette.hover,
                                palette.selected,
                                palette.faint,
                                palette.ink,
                            )
                            .clicked();
                    });
                ui.separator();
                ui.scroll().w_fill().h_fill().children(|ui| {
                    ui.column().w_fill().p(16).children(|ui| {
                        let name = field(ui, palette, &mut self.title, false);
                        ui.column().h(14);
                        let url = field(ui, palette, &mut self.source, true);
                        if self.focus_link {
                            let (input, length) = if focus_url {
                                (&url, self.source.len())
                            } else {
                                (&name, self.title.len())
                            };
                            ui.focus_on_open(input);
                            // The first animation frame can precede the form's layout.
                            // Wait for a mounted input before selecting its current text.
                            if input.rect().w > 0. {
                                ui.focus(input);
                                ui.select_text(input, 0..length);
                                self.focus_link = false;
                            } else {
                                ui.request_repaint();
                            }
                        }
                        let href = self.source.trim();
                        let invalid = !href.is_empty() && !valid_href(href);
                        let enter =
                            (name.submitted() || url.submitted()) && ui.input().preedit.is_empty();
                        if invalid {
                            ui.text("链接地址无效")
                                .text_size(12)
                                .text_color(palette.save_error);
                        } else {
                            ui.column().h(18);
                        }
                        ui.separator();
                        ui.row()
                            .w_fill()
                            .pt(10)
                            .items_center()
                            .gap(8)
                            .children(|ui| {
                                if editing {
                                    let red = Color::hex(0xef4444);
                                    remove = ui
                                        .button("移除链接")
                                        .icon(IconName::Trash)
                                        .outline()
                                        .metrics(32., 10., 6., 12., 13.)
                                        .colors(
                                            palette.paper,
                                            red.alpha(0.1),
                                            red.alpha(0.15),
                                            red,
                                            red,
                                        )
                                        .clicked();
                                }
                                ui.spacer();
                                close |= ui
                                    .button("取消")
                                    .outline()
                                    .w(54)
                                    .metrics(32., 10., 6., 12., 13.)
                                    .clicked();
                                let theme = ui.theme();
                                let text = if palette.dark {
                                    theme.accent_foreground
                                } else {
                                    Color::hex(0xffffff)
                                };
                                let pressed = ui
                                    .button(if editing { "保存" } else { "插入" })
                                    .icon(IconName::Check)
                                    .primary()
                                    .colors(
                                        theme.accent,
                                        theme.accent_hover,
                                        theme.accent_active,
                                        text,
                                        text,
                                    )
                                    .w(75)
                                    .metrics(32., 10., 6., 12., 13.)
                                    .disabled(invalid)
                                    .clicked();
                                submit = !invalid && (pressed || enter);
                            });
                    });
                });
            })?;
        if !close && !remove && !submit {
            return None;
        }
        ui.close_dialog(INSERT_DIALOG);
        if close {
            return None;
        }
        self.link_action(remove)
    }

    fn link_action(&self, remove: bool) -> Option<RichAction> {
        let (from, to) = self.target.clone();
        let href = self.source.trim();
        if remove || href.is_empty() {
            return self.replace_link.then_some(RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::Link(None),
            });
        }
        if !valid_href(href) {
            return None;
        }
        let title = self.title.trim();
        let label = if title.is_empty() { href } else { title };
        // Preserve all other marks when an existing selection only changes URL.
        if from != to && (self.title == self.initial_title || label == self.initial_title) {
            return Some(RichAction::FormatSelection {
                from,
                to,
                format: RichFormat::Link(Some(href.to_owned())),
            });
        }
        Some(RichAction::PasteSelection {
            from,
            to,
            nodes: vec![
                json!({"type":"paragraph","content":[{"type":"text","text":label,"marks":[{"type":"link","attrs":{"href":href}}]}]}),
            ],
            fallback: String::new(),
        })
    }
}

fn field(ui: &mut Ui<'_>, palette: Palette, value: &mut String, url: bool) -> Response {
    let (label, hint) = if url {
        ("链接地址 (URL)", "https://... 或相对路径文档如 ./doc.md")
    } else {
        (
            "展示名称（选填）",
            "输入链接要显示的文本（留空则默认使用链接地址）",
        )
    };
    ui.row().h(19).items_center().gap(5).children(|ui| {
        ui.canvas(13., 13.).paint(|p| {
            let ink = palette.muted.alpha(0.8);
            if url {
                p.bitmap(&Glyph::Link2.bitmap(ink), Rect::new(0., 0., 13., 13.));
            } else {
                for (a, b) in [
                    ((2., 4.), (2., 2.)),
                    ((2., 2.), (11., 2.)),
                    ((11., 2.), (11., 4.)),
                    ((6.5, 2.), (6.5, 11.)),
                    ((4.5, 11.), (8.5, 11.)),
                ] {
                    p.line(a, b, 1.1, ink);
                }
            }
        });
        ui.text(label).text_size(12).text_color(palette.muted);
    });
    ui.column().h(6);
    ui.row()
        .w_fill()
        .h(34)
        .px(10)
        .items_center()
        .rounded(6)
        .border(1, palette.border)
        .focus_within(|s| {
            s.border(1, palette.accent)
                .ring(2, palette.accent.alpha(0.2))
        })
        .children(|ui| {
            let response = ui
                .text_input(value)
                .aria_label(label)
                .placeholder(hint)
                .unframed()
                .small()
                .h(32)
                .w_fill()
                .response();
            if url && response.pasted() {
                // Paste stays in the native text field, isolated from document HTML import.
                let trimmed = value.trim();
                if trimmed.len() != value.len() {
                    ui.replace_text(&response, 0..value.len(), trimmed);
                }
            }
            response
        })
}
