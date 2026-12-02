use super::{RichAction, RichView};
use crate::Palette;
use cpui::{Align, IconName, Side, Ui};
use noteboard_document::{Document, NumberingEdit, NumberingStyle, SemanticAnchor};

const STYLES: [(NumberingStyle, &str); 9] = [
    (NumberingStyle::Decimal, "数字"),
    (NumberingStyle::Circle, "圆圈"),
    (NumberingStyle::Box, "方框"),
    (NumberingStyle::Chinese, "中文"),
    (NumberingStyle::Paren, "括号"),
    (NumberingStyle::UpperRoman, "大写罗马"),
    (NumberingStyle::LowerRoman, "小写罗马"),
    (NumberingStyle::UpperAlpha, "大写字母"),
    (NumberingStyle::LowerAlpha, "小写字母"),
];

impl RichView {
    pub(crate) fn numbering_toolbar(
        &self,
        ui: &mut Ui<'_>,
        document: &Document,
        source_caret: usize,
        palette: Palette,
    ) -> Option<RichAction> {
        let selection = self.editor.selection().cloned().or_else(|| {
            document
                .semantic_anchor_at(source_caret)
                .map(|caret| (caret.clone(), caret))
        });
        let context = selection
            .as_ref()
            .and_then(|(_, head)| document.numbering_context(head));
        let mut operation = None;
        let mut start = ui.local("restart-start", || "1".to_owned());
        ui.row().items_center().gap(0).children(|ui| {
            let toggle = ui
                .button("有序列表")
                .icon(IconName::ListOrdered)
                .icon_only()
                .small()
                .tooltip("切换有序列表 (Ctrl+Shift+7)");
            let toggle = if context.is_some() {
                toggle.outline()
            } else {
                toggle.ghost()
            };
            if toggle.disabled(selection.is_none()).clicked() {
                operation = Some(NumberingEdit::Toggle);
            }
            let anchor = ui
                .button("有序列表选项")
                .icon(IconName::ChevronDown)
                .icon_only()
                .ghost()
                .small()
                .tooltip("有序列表选项")
                .disabled(context.is_none())
                .response();
            if anchor.clicked() {
                start = "1".to_owned();
            }
            let Some(context) = &context else { return };
            ui.popover(&anchor).children(|ui| {
                ui.column().w(248.0).gap(5).children(|ui| {
                    let next = context.next;
                    let label = next.map_or_else(
                        || "继续编号".into(),
                        |value| format!("继续编号  ·  从 {value} 继续"),
                    );
                    let response = ui
                        .button(label)
                        .ghost()
                        .small()
                        .w_fill()
                        .disabled(next.is_none())
                        .response();
                    if let Some(next) = next {
                        let previous = context.previous_style.format(next.saturating_sub(1));
                        let current = context.style.format(next);
                        ui.tooltip(
                            &response,
                            format!(
                                "{previous} {}\n{current} {}",
                                context.previous_text, context.current_text
                            ),
                        );
                    }
                    if response.clicked() {
                        operation = Some(NumberingEdit::Continue);
                    }
                    ui.row().items_center().gap(5).children(|ui| {
                        ui.text("从").text_sm().text_color(palette.muted);
                        let field = ui.text_input(&mut start).small().w(100.0).response();
                        let value = start
                            .parse::<u64>()
                            .ok()
                            .filter(|value| (1..=999_999_999).contains(value));
                        let applied = ui
                            .button("重新编号")
                            .small()
                            .outline()
                            .disabled(value.is_none())
                            .clicked();
                        if (field.submitted() || applied)
                            && let Some(value) = value
                        {
                            operation = Some(NumberingEdit::Restart(value));
                        }
                    });
                    if !start.is_empty()
                        && start
                            .parse::<u64>()
                            .ok()
                            .is_none_or(|number| !(1..=999_999_999).contains(&number))
                    {
                        ui.text("请输入 1–999,999,999 的整数")
                            .text_sm()
                            .text_color(palette.muted);
                    }
                    let style = ui
                        .button(format!("编号样式  {}", context.style.format(1)))
                        .ghost()
                        .small()
                        .w_fill()
                        .icon(IconName::ChevronRight)
                        .response();
                    ui.popover(&style).side(Side::Right).children(|ui| {
                        ui.column().gap(6).children(|ui| {
                            for row in STYLES.chunks_exact(3) {
                                ui.row().gap(6).children(|ui| {
                                    for &(style, label) in row {
                                        ui.column().w(90.0).p(4).gap(2).children(|ui| {
                                            let button = ui.button(label).small().w_fill();
                                            let button = if style == context.style {
                                                button.outline()
                                            } else {
                                                button.ghost()
                                            };
                                            if button.clicked() {
                                                operation = Some(NumberingEdit::Style(style));
                                            }
                                            for value in 1..=3 {
                                                ui.row().items_center().gap(6).children(|ui| {
                                                    marker(ui, style, value, 34.0, palette);
                                                    ui.column()
                                                        .w(28.0)
                                                        .h(1)
                                                        .bg(palette.border)
                                                        .children(|_| {});
                                                });
                                            }
                                        });
                                    }
                                });
                            }
                        });
                        if operation.is_some() {
                            ui.close_popover();
                        }
                    });
                });
                if operation.is_some() {
                    ui.close_popover();
                }
            });
        });
        ui.local_mut("restart-start", || String::new(), |value| *value = start);
        let (from, to) = selection?;
        operation.map(|operation| numbering(from, to, operation))
    }
}

fn numbering(from: SemanticAnchor, to: SemanticAnchor, operation: NumberingEdit) -> RichAction {
    RichAction::Numbering {
        from,
        to,
        operation,
    }
}

pub(super) fn marker_width(style: NumberingStyle, value: u64) -> f32 {
    style.format(value).chars().count() as f32 * 12.0 + 5.0
}

pub(super) fn marker(
    ui: &mut Ui<'_>,
    style: NumberingStyle,
    value: u64,
    width: f32,
    palette: Palette,
) {
    let label = style.format(value);
    if matches!(style, NumberingStyle::Circle | NumberingStyle::Box) {
        ui.row()
            .w(width)
            .h(23.0)
            .items_center()
            .justify_end()
            .children(|ui| {
                ui.column()
                    .min_w(18.0)
                    .h(18.0)
                    .px(4)
                    .center()
                    .border(1, palette.muted)
                    .rounded(if style == NumberingStyle::Circle {
                        10
                    } else {
                        2
                    })
                    .children(|ui| {
                        ui.text(label).text_size(12).text_color(palette.muted);
                    });
            });
    } else {
        ui.text(label)
            .w(width)
            .text_size(16)
            .text_align(Align::End)
            .text_color(palette.muted);
    }
}
