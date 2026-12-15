use super::{RichAction, RichView};
use crate::Palette;
use cpui::{Align, IconName, Key, Side, Ui};
use noteboard_document::{
    Document, NumberingEdit, NumberingPreview, NumberingStyle, SemanticAnchor,
};
use std::{cell::RefCell, time::Duration};

#[derive(Default)]
pub(super) struct Preview(RefCell<Option<Restart>>);

struct Restart {
    seen: Duration,
    revision: u64,
    from: SemanticAnchor,
    to: SemanticAnchor,
    value: u64,
    labels: NumberingPreview,
}

impl Preview {
    pub(super) fn invalidate(&self, revision: u64) {
        let mut data = self.0.borrow_mut();
        if data
            .as_ref()
            .is_some_and(|draft| draft.revision != revision)
        {
            data.take();
        }
    }
    fn update(
        &self,
        doc: &Document,
        from: &SemanticAnchor,
        to: &SemanticAnchor,
        value: Option<u64>,
        seen: Duration,
    ) {
        let mut draft = self.0.borrow_mut();
        *draft = value.and_then(|value| {
            Some(Restart {
                labels: doc.preview_numbering_restart(from, to, value)?,
                value,
                from: from.clone(),
                to: to.clone(),
                revision: doc.revision(),
                seen,
            })
        });
    }

    pub(super) fn run(&self, block: usize, path: &[usize]) -> Option<(usize, u64)> {
        self.0.borrow().as_ref()?.labels.run(block, path)
    }

    pub(super) fn finish_if_closed(&self, ui: &Ui<'_>, revision: u64) -> Option<RichAction> {
        let mut data = self.0.borrow_mut();
        if data.as_ref().is_some_and(|d| d.seen != ui.elapsed()) {
            let d = data.take()?;
            if d.revision == revision && !ui.input().keys.contains(&Key::Escape) {
                return Some(numbering(d.from, d.to, NumberingEdit::Restart(d.value)));
            }
        }
        None
    }
}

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
        let selection = self.authoring_target(document, source_caret);
        let action = numbering_control(
            ui,
            document,
            selection,
            palette,
            &self.numbering_preview,
            Side::Bottom,
        );
        if ui.local("number-menu-open", || false) {
            self.top_format_menu_open.set(true);
        }
        action
    }

    pub(crate) fn finish_numbering_preview(&self, revision: u64) -> Option<RichAction> {
        let d = self.numbering_preview.0.borrow_mut().take()?;
        (d.revision == revision).then(|| numbering(d.from, d.to, NumberingEdit::Restart(d.value)))
    }
}

pub(super) fn numbering_control(
    ui: &mut Ui<'_>,
    document: &Document,
    selection: Option<(SemanticAnchor, SemanticAnchor)>,
    palette: Palette,
    preview: &Preview,
    side: Side,
) -> Option<RichAction> {
    numbering_control_for(ui, document, selection, palette, preview, side, None)
}

pub(super) fn selection_control(
    ui: &mut Ui<'_>,
    document: &Document,
    selection: (SemanticAnchor, SemanticAnchor),
    palette: Palette,
    preview: &Preview,
    blocks: &[SemanticAnchor],
    all_ordered: bool,
) -> Option<RichAction> {
    numbering_control_for(
        ui,
        document,
        Some(selection),
        palette,
        preview,
        Side::Right,
        Some((blocks, all_ordered)),
    )
}

fn numbering_control_for(
    ui: &mut Ui<'_>,
    document: &Document,
    selection: Option<(SemanticAnchor, SemanticAnchor)>,
    palette: Palette,
    preview: &Preview,
    side: Side,
    blocks: Option<(&[SemanticAnchor], bool)>,
) -> Option<RichAction> {
    let context = selection.as_ref().and_then(|(from, to)| {
        ui.local(("list-context", document.revision(), from.block_index, &from.path, to.block_index, &to.path), || {
            document.numbering_selection_context(from, to).map(std::rc::Rc::new)
        })
    });
    let mut operation = None;
    let mut accepted_input = None;
    let seen = ui.elapsed();
    let block = matches!(side, Side::Right);
    let active = blocks.map_or(context.is_some(), |(_, all_ordered)| all_ordered);
    let restart = context.is_some();
    let transparent = palette.bar.alpha(0.);
    let was_open = ui.local("number-menu-open", || false);
    let mut start = if was_open {
        ui.local("restart-start", || "1".to_owned())
    } else {
        "1".to_owned()
    };
    let row = ui.row();
    let row = if blocks.is_some() { row.w_fill() } else { row };
    let opened = row
        .h(if blocks.is_some() { 34. } else if block { 30. } else { 28. })
        .items_center()
        .gap(0)
        .rounded(5)
        .bg(if active {
            palette.selected
        } else {
            transparent
        })
        .border(1., if active { palette.accent } else { transparent })
        .children(|ui| {
            let w = if block { 24. } else { 27. };
            let ink = if active {
                palette.accent_strong
            } else {
                palette.ink
            };
            let toggle = if blocks.is_some() {
                let label = if active { "取消有序列表" } else { "改为有序列表" };
                ui.menu_item(label).icon(IconName::ListOrdered).clicked()
            } else {
                ui.stack().w(w).h(26).children(|ui| {
                let r = ui
                    .button("")
                    .aria_label("有序列表")
                    .tooltip("切换有序列表 (Ctrl+Shift+7)")
                    .disabled(selection.is_none())
                    .ghost()
                    .w(w)
                    .metrics(26., 0., 4., 13., 18.)
                    .colors(transparent, palette.hover, palette.active, ink, ink)
                    .response();
                ui.canvas(w, 26.).decorative().paint(|p| {
                    p.bitmap(
                        &super::glyphs::Glyph::OrderedList.bitmap(ink),
                        cpui::Rect::new((w - 18.) / 2., 4., 18., 18.),
                    )
                });
                r.clicked()
                })
            };
            if toggle {
                operation = Some(NumberingEdit::Toggle);
            }
            let width = if block { 14. } else { 16. };
            let turn = ui.animate("number-menu-turn", f32::from(was_open));
            let anchor = ui.stack().size(width, 26.).children(|ui| {
                let trigger = ui.button("")
                    .aria_label("有序列表选项")
                    .tooltip("有序列表选项")
                    .ghost()
                    .w(width)
                    .metrics(26., 0., 4., 12., 11.)
                    .colors(if was_open { palette.hover } else { transparent }, palette.hover, palette.active, ink, ink)
                    .disabled(selection.is_none())
                    .response();
                ui.canvas(width, 26.).decorative().paint(|p| {
                    let ink = if selection.is_none() { palette.faint } else { ink };
                    super::toolbar::menu_arrow(p, ink, cpui::Rect::new((width - 11.) * 0.5, 7.5, 11., 11.), turn);
                });
                trigger
            });
            ui.dropdown_menu(&anchor)
                .side(side)
                .metrics(210., 4., 8., 32.)
                .hover_open(true)
                .children(|ui| {
                    let next = context.as_ref().and_then(|ctx| ctx.next);
                    let continued = menu_row(
                        ui,
                        palette,
                        "继续编号",
                        next.is_none(),
                        &next.map(|n| format!("从 {n} 继续")).unwrap_or_default(),
                        RowKind::Action,
                    );
                    if let (Some(next), Some(ctx)) = (next, &context) {
                        continue_preview(ui, &continued, ctx, next, palette);
                    }
                    if continued.clicked() {
                        operation = Some(NumberingEdit::Continue);
                    }
                    ui.row()
                        .w_fill()
                        .h(32)
                        .px(8)
                        .gap(6)
                        .items_center()
                        .children(|ui| {
                            ui.text("从").text_size(13).text_color(palette.muted);
                            let field = ui
                                .text_input(&mut start)
                                .aria_label("重新编号起始值")
                                .small()
                                .w(54.)
                                .disabled(!restart)
                                .response();
                            let value = parse_start(&start);
                            if field.changed()
                                && let Some((from, to)) = selection.as_ref()
                            {
                                preview.update(document, from, to, value, seen);
                                ui.request_repaint();
                            }
                            // Settle on press so a subsequent menu action (on release)
                            // works on the list and caret resulting from the restart.
                            if ui.input().pressed
                                && !field.hovered()
                                && let Some(draft) = preview.0.borrow_mut().take()
                                && document.revision() == draft.revision
                            {
                                accepted_input = Some(numbering(
                                    draft.from,
                                    draft.to,
                                    NumberingEdit::Restart(draft.value),
                                ));
                            }
                            let apply = ui
                                .button("重新编号")
                                .ghost()
                                .small()
                                .metrics(25., 3., 4., 13., 12.)
                                .disabled(!restart || value.is_none())
                                .clicked();
                            if restart && (field.submitted() || apply)
                                && let Some(v) = value
                            {
                                operation = Some(NumberingEdit::Restart(v));
                            }
                        });
                    if !start.is_empty() && parse_start(&start).is_none() {
                        ui.text("请输入 1–999,999,999 的整数")
                            .text_size(11)
                            .text_color(palette.muted);
                    }
                    let label = context
                        .as_ref()
                        .map(|c| c.style.format(1))
                        .unwrap_or_default();
                    let style = menu_row(ui, palette, "编号样式", context.is_none(), &label, RowKind::Submenu);
                    if let Some(ctx) = &context {
                        ui.dropdown_menu(&style)
                            .metrics(204., 7., 8., 60.)
                            .side(Side::Right)
                            .hover_open(true)
                            .children(|ui| {
                                ui.column().gap(4).children(|ui| {
                                    for row in STYLES.chunks_exact(3) {
                                        ui.row().gap(4).children(|ui| {
                                            for &(choice, label) in row {
                                                if style_tile(
                                                    ui,
                                                    palette,
                                                    label,
                                                    choice,
                                                    choice == ctx.style,
                                                ) {
                                                    operation = Some(NumberingEdit::Style(choice));
                                                }
                                            }
                                        });
                                    }
                                });
                                if operation.is_some() {
                                    ui.accept_menu_choice();
                                }
                            });
                    }
                    if operation.is_some() {
                        ui.accept_menu_choice();
                    }
                })
                .is_some()
        });
    // CPUI still draws the menu while it fades out. Only an open, interactive
    // menu owns a restart preview, so Escape can discard it in the same frame.
    if opened && let Some(draft) = preview.0.borrow_mut().as_mut() {
        draft.seen = seen;
    }
    ui.local_mut("number-menu-open", || false, |v| *v = opened);
    ui.local_mut("restart-start", String::new, |v| *v = start);
    if operation.is_some() {
        preview.0.borrow_mut().take();
    }
    let (from, to) = selection?;
    if let (Some((blocks, _)), Some(NumberingEdit::Toggle)) = (blocks, operation) {
        return Some(RichAction::ToggleOrderedBlocks {
            blocks: blocks.to_vec(),
            selection: (from, to),
        });
    }
    operation
        .map(|operation| numbering(from, to, operation))
        .or(accepted_input)
}

fn parse_start(value: &str) -> Option<u64> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|v| (1..=999_999_999).contains(v))
}

pub(super) fn quick_continue(
    ui: &mut Ui<'_>,
    document: &Document,
    target: &(SemanticAnchor, SemanticAnchor),
    palette: Palette,
) -> Option<RichAction> {
    let ctx = ui.local(("quick-numbering", document.revision(), target.0.block_index, &target.0.path, target.1.block_index, &target.1.path), || {
        document.numbering_selection_context(&target.0, &target.1).map(std::rc::Rc::new)
    })?;
    let next = ctx.next.filter(|next| *next != ctx.start)?;
    let row = menu_row(ui, palette, "继续编号", false, &format!("从 {next} 继续"), RowKind::QuickContinue);
    continue_preview(ui, &row, &ctx, next, palette);
    row.clicked().then(|| {
        ui.accept_menu_choice();
        numbering(target.0.clone(), target.1.clone(), NumberingEdit::Continue)
    })
}

#[derive(PartialEq)]
enum RowKind {
    Action, Submenu, QuickContinue,
}

fn menu_row(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    disabled: bool,
    hint: &str,
    kind: RowKind,
) -> cpui::Response {
    ui.stack().w_fill().h(32).children(|ui| {
        let response = ui
            .button("")
            .aria_label(label)
            .ghost()
            .w_fill()
            .metrics(32., 8., 5., 13., 13.)
            .disabled(disabled)
            .response();
        ui.canvas(cpui::Sizing::FILL, 32.).decorative().paint(|p| {
            let ink = if disabled {
                palette.muted.alpha(0.55)
            } else {
                palette.ink
            };
            let (w, _) = p.size();
            let x = if kind == RowKind::QuickContinue {
                p.bitmap(&super::glyphs::Glyph::ListRestart.bitmap(ink), cpui::Rect::new(8., 8., 16., 16.));
                30.
            } else { 8. };
            p.text(cpui::Font::ui(13.), (x, 7.), label, ink);
            let hf = cpui::Font::ui(11.);
            let hw = p.measure(hf, hint);
            p.text(
                hf,
                (w - 8. - hw - if kind == RowKind::Submenu { 17. } else { 0. }, 8.),
                hint,
                ink,
            );
            if kind == RowKind::Submenu {
                p.icon(
                    IconName::ChevronRight,
                    cpui::Rect::new(w - 21., 9., 13., 13.),
                    ink,
                );
            }
        });
        response
    })
}

fn style_tile(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    style: NumberingStyle,
    checked: bool,
) -> bool {
    ui.stack().size(60., 60.).children(|ui| {
        let r = ui
            .button("")
            .aria_label(label)
            .tooltip(label)
            .aria_value(if checked { "已选择" } else { "" })
            .ghost()
            .w(60.)
            .metrics(60., 0., 5., 10., 12.)
            .response();
        ui.canvas(60., 60.).decorative().paint(|p| {
            if checked {
                p.rounded(cpui::Rect::new(0., 0., 60., 60.), 5., palette.accent);
                p.rounded(cpui::Rect::new(1., 1., 58., 58.), 4., palette.selected);
            }
            for row in 0..3 {
                let y = 8. + row as f32 * 16.;
                let num = style.format(row + 1);
                let enclosed = matches!(style, NumberingStyle::Circle | NumberingStyle::Box);
                let font = cpui::Font::ui(if enclosed { 8. } else { 10. });
                let width = p.measure(font, &num);
                if enclosed {
                    let radius = if style == NumberingStyle::Circle {
                        6.
                    } else {
                        0.
                    };
                    p.rounded(cpui::Rect::new(19., y, 12., 12.), radius, palette.ink);
                    p.rounded(
                        cpui::Rect::new(20., y + 1., 10., 10.),
                        (radius - 1.).max(0.),
                        if checked {
                            palette.selected
                        } else {
                            palette.bar
                        },
                    );
                }
                p.text(
                    font,
                    (
                        if enclosed {
                            25. - width / 2.
                        } else {
                            31. - width
                        },
                        y,
                    ),
                    num,
                    palette.ink,
                );
                p.rounded(
                    cpui::Rect::new(35., y + 5., 17., 2.),
                    1.,
                    palette.ink.alpha(0.35),
                );
            }
        });
        r.clicked()
    })
}

fn continue_preview(
    ui: &mut Ui<'_>,
    target: &cpui::Response,
    ctx: &noteboard_document::NumberingContext,
    next: u64,
    p: Palette,
) {
    let now = ui.elapsed();
    let entered = ui.local("continue-hover", || None::<Duration>);
    if !target.hovered() || ui.input().down {
        ui.local_mut(
            "continue-hover",
            || None,
            |v: &mut Option<Duration>| *v = None,
        );
        return;
    }
    let enter = entered.unwrap_or(now);
    ui.local_mut("continue-hover", || None, |v| *v = Some(enter));
    let delay = Duration::from_millis(500).saturating_sub(now.saturating_sub(enter));
    if !delay.is_zero() {
        ui.request_repaint_after(delay);
        return;
    }
    let r = target.rect();
    let (width, height) = ui.window_size();
    let w = 244f32.min((width - 16.).max(1.));
    let x = if r.right() + 8. + w <= width {
        r.right() + 8.
    } else {
        (r.x - w - 8.).max(0.)
    };
    ui.decorative_overlay_with(
        cpui::Place::At(x, r.y.min((height - 108.).max(0.))),
        cpui::Style::column()
            .w(w)
            .p(10)
            .gap(5)
            .bg(p.bar)
            .rounded(8.)
            .border(1., p.border),
        |ui| {
            ui.text("接续上方列表").text_size(11).text_color(p.muted);
            for (n, s, t, color) in [
                (next - 1, ctx.previous_style, &ctx.previous_text, p.ink),
                (next, ctx.style, &ctx.current_text, p.accent),
            ] {
                if n == next {
                    ui.canvas(22., 12.).decorative().paint(|painter| {
                        painter.icon(IconName::ArrowRight, cpui::Rect::new(7., 0., 12., 12.), p.muted);
                    });
                }
                ui.row().gap(7).items_center().children(|ui| {
                    ui.text(s.format(n))
                        .w(22.)
                        .text_align(Align::End)
                        .text_size(12)
                        .text_color(color);
                    ui.text(if t.is_empty() { "空列表项" } else { t })
                        .text_size(12)
                        .text_color(color);
                });
            }
        },
    );
}

fn numbering(from: SemanticAnchor, to: SemanticAnchor, operation: NumberingEdit) -> RichAction {
    RichAction::Numbering {
        from,
        to,
        operation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    struct Panel {
        doc: Document,
        view: RichView,
        caret: usize,
        commands: Vec<NumberingEdit>,
    }
    impl App for Panel {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = ThemeName::ChenGuang.palette();
            let top = ui.row().w_fill().h(36).children(|ui| {
                self.view
                    .numbering_toolbar(ui, &self.doc, self.caret, palette)
            });
            let action = self.view.show(
                ui,
                &self.doc,
                self.doc.revision(),
                self.caret,
                0,
                palette,
                460.,
                None,
            );
            if let Some(RichAction::Numbering {
                from,
                to,
                operation,
            }) = top.or(action)
            {
                self.commands.push(operation);
                let at = self.doc.edit_numbering(&from, &to, operation).unwrap();
                self.caret = self.doc.source_byte_at(&at).unwrap();
            }
        }
    }
    fn click(cx: &mut Context, surface: &mut Offscreen, panel: &mut Panel, name: &str) {
        let bounds = cx
            .accessibility()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some(name))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing {name}"));
        cx.input.pointer = Some((
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        ));
        cx.input.down = true;
        cx.input.pressed = true;
        cx.frame(surface, panel);
        cx.input.down = false;
        cx.input.released = true;
        cx.frame(surface, panel);
        cx.frame(surface, panel);
    }
    #[test]
    fn top_menu_previews_without_writing_and_accepts_or_cancels_once() {
        let raw = "1. 第一项\n2. 第二项\n3. 第三项\n";
        let mut p = Panel {
            doc: Document::open(Format::Markdown, raw),
            view: RichView::new(),
            caret: raw.find("第二项").unwrap(),
            commands: vec![],
        };
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(660., 540., 1.).unwrap();
        for _ in 0..4 {
            cx.frame(&mut surface, &mut p);
        }
        for key in [Key::Escape, Key::Enter] {
            click(&mut cx, &mut surface, &mut p, "有序列表选项");
            click(&mut cx, &mut surface, &mut p, "重新编号起始值");
            cx.input.text.push_str("8");
            cx.frame(&mut surface, &mut p);
            let (slot, num) = p.view.numbering_preview.run(0, &[]).expect("live preview");
            assert_eq!(slot, 1);
            assert_eq!(p.doc.source(), raw);
            cx.input.keys.push(key);
            for _ in 0..3 {
                cx.frame(&mut surface, &mut p);
            }
            assert!(p.view.numbering_preview.run(0, &[]).is_none());
            if key == Key::Escape {
                assert!(p.commands.is_empty());
            } else {
                assert_eq!(p.commands, [NumberingEdit::Restart(num)]);
                assert!(p.doc.undo());
                assert_eq!(p.doc.source(), raw);
            }
        }
        p.caret = raw.find("第二项").unwrap();
        click(&mut cx, &mut surface, &mut p, "有序列表选项");
        click(&mut cx, &mut surface, &mut p, "编号样式");
        click(&mut cx, &mut surface, &mut p, "圆圈");
        assert_eq!(
            p.commands.last(),
            Some(&NumberingEdit::Style(NumberingStyle::Circle))
        );
    }
}

pub(super) fn marker_width(ui: &Ui<'_>, style: NumberingStyle, value: u64, size: f32) -> f32 {
    let font = cpui::Font::new(cpui::FontKind::Custom(0), size);
    let label = style.format(value);
    let text_width = ui.measure_text(font, &label);
    if matches!(style, NumberingStyle::Circle | NumberingStyle::Box) {
        (text_width + size * 0.24 + 2.0).max(size * 1.35)
    } else {
        text_width
    }
}

pub(super) fn marker(
    ui: &mut Ui<'_>,
    style: NumberingStyle,
    value: u64,
    width: f32,
    size: f32,
    line_height: f32,
    palette: Palette,
) {
    let label = style.format(value);
    if matches!(style, NumberingStyle::Circle | NumberingStyle::Box) {
        ui.row()
            .w(width)
            .h(line_height)
            .items_center()
            .justify_end()
            .children(|ui| {
                ui.column()
                    .min_w(size * 1.35)
                    .h(size * 1.35)
                    .px(size * 0.12)
                    .center()
                    .border(1, palette.ink)
                    .rounded(if style == NumberingStyle::Circle {
                        size
                    } else {
                        size * 0.1
                    })
                    .children(|ui| {
                        ui.text(label)
                            .font(cpui::FontKind::Custom(0))
                            .text_size(size)
                            .text_color(palette.ink);
                    });
            });
    } else {
        ui.text(label)
            .w(width)
            .font(cpui::FontKind::Custom(0))
            .text_size(size)
            .text_align(Align::End)
            .text_color(palette.ink);
    }
}
