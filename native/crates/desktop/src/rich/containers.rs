use super::{Draw, RichAction, attr, parse_color, toolbar::{FILLS, INKS, style_swatches}};
use crate::{glyphs::Glyph, palette::Palette};
use cpui::{Color, CursorIcon, Painter, Rect, Response, Style, Ui};
use noteboard_document::{
    CalloutColor, CalloutKind, ContainerEdit, ContainerKind, needs_container_tail,
};
use serde_json::Value;

const EXTRA_ICONS: [(&str, &str, Glyph); 7] = [
    ("success", "完成", Glyph::CircleCheck),
    ("bookmark", "收藏", Glyph::Bookmark),
    ("quote", "摘录", Glyph::Quote),
    ("clock", "时间", Glyph::Clock),
    ("code", "代码", Glyph::CodeXml),
    ("attachment", "附件", Glyph::Paperclip),
    ("target", "目标", Glyph::Target),
];
const EMOJI: [&str; 12] = [
    "💡", "📌", "✨", "🎯", "📝", "✅", "❓", "⚠️", "🔍", "🌱", "❤️", "🚀",
];
const RANDOM_BACKGROUNDS: [u32; 7] = [
    0xf1f5f9, 0xfff1f2, 0xfff7ed, 0xfefce8, 0xf0fdf4, 0xeff6ff, 0xfaf5ff,
];

impl Draw<'_, '_> {
    pub(super) fn quote(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let has_nested_handle = self.path.len() == 1
            && self.content.bookmarks.is_some()
            && self
                .block
                .node
                .as_ref()
                .is_some_and(|root| super::kind(root) == "disclosure");
        let fill = parse_color(attr(node, "blockBackground"))
            .map(|c| super::toolbar::screen_fill(c, palette));
        let background = fill.unwrap_or_else(|| {
            palette
                .paper
                .mix(palette.accent, if palette.dark { 0.09 } else { 0.045 })
        });
        let ink = authored_ink(parse_color(attr(node, "blockTextColor")), fill, palette)
            .unwrap_or_else(|| palette.muted.mix(palette.ink, 0.34));
        ui.row()
            .w_fill()
            .items_stretch()
            .bg(background)
            .rounded_r(8)
            .rounded_l(2)
            .children(|ui| {
                ui.column()
                    .w(3)
                    .rounded_l(2)
                    .bg(palette.accent)
                    .children(|_| {});
                ui.row()
                    .w_fill()
                    .gap(0)
                    .items_start()
                    .py(10)
                    .pl(16)
                    .pr(self.corner_inset().max(16.))
                    .children(|ui| {
                        ui.column().w_fill().children(|ui| {
                            self.container_body(
                                ui,
                                node,
                                depth,
                                ContainerKind::Quote,
                                Palette { ink, heading: ink, ..palette },
                            );
                        });
                        if self.content.note_layout && !self.path.is_empty() && !has_nested_handle {
                            if self.content.read_only {
                                ui.row().size(ACTION_SIZE, ACTION_SIZE);
                                return;
                            }
                            let hovered = ui
                                .container_rect()
                                .zip(ui.input().pointer)
                                .is_some_and(|(rect, (x, y))| rect.contains(x, y));
                            let anchor = action_button_with_visibility(
                                ui,
                                palette,
                                Glyph::Pencil,
                                "编辑引用块",
                                hovered,
                            );
                            if let Some(edit) = block_menu(ui, &anchor, ContainerKind::Quote) {
                                self.container_edit(ContainerKind::Quote, edit);
                            }
                        }
                    });
            });
    }

    pub(super) fn callout(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let preset = CalloutKind::from_name(attr(node, "kind")).unwrap_or(CalloutKind::Note);
        let accent = preset_color(preset, palette);
        let custom_background = parse_color(attr(node, "backgroundColor"))
            .map(|color| super::toolbar::screen_fill(color, palette));
        let background = custom_background.unwrap_or_else(|| {
            palette
                .paper
                .mix(accent, if palette.dark { 0.12 } else { 0.05 })
        });
        let border = parse_color(attr(node, "borderColor")).unwrap_or_else(|| {
            if palette.dark {
                palette.paper.mix(accent, 0.48)
            } else {
                accent.alpha(0.24)
            }
        });
        let title = callout_title(node, preset);
        // The legacy textColor field belongs to the title and built-in glyph only.
        let mut color = parse_color(attr(node, CalloutColor::Text.field())).unwrap_or(accent);
        let mut body = palette;
        if let Some(ink) = parse_color(attr(node, "blockTextColor")) {
            body.ink = ink;
            body.heading = ink;
        }
        if custom_background.is_some() || palette.dark {
            let surface = palette.paper.mix(background, background.a);
            color = super::toolbar::screen_ink(color, surface);
            body.ink = super::toolbar::screen_ink(body.ink, surface);
            body.heading = super::toolbar::screen_ink(body.heading, surface);
            body.link = super::toolbar::screen_ink(body.link, surface);
        }
        let size = self.content.presentation.size;
        let bounds = ui.local("callout-bounds", Rect::default);
        let marker_inset = self.container_corner_inset(bounds);
        let controls = marker_inset + if self.content.note_layout { 5. + ACTION_SIZE + 4. } else { 0. };
        let visible = ui
            .input()
            .pointer
            .is_some_and(|(x, y)| bounds.contains(x, y))
            || self.editor.focus_block() == Some(self.index);
        let (_, frame) = ui
            .column()
            .w_fill()
            .rounded(10)
            .bg(background)
            .border(1, border)
            .px(size)
            .py(size * 0.8)
            .gap(size * 0.3)
            .children_with_response(|ui| {
                ui.stack().w_fill().children(|ui| {
                    ui.row()
                        .w_fill()
                        // Reserve the corner before hover, even for a titleless callout.
                        .pr((controls - size).max(0.))
                        .items_start()
                        .gap(size * 0.6)
                        .children(|ui| {
                            if let Some(edit) = callout_icon(
                                ui,
                                node,
                                preset,
                                color,
                                size,
                                self.content.read_only,
                                self.content.note_layout,
                                palette,
                            ) {
                                self.container_edit(ContainerKind::Callout, edit);
                            }
                            if title.is_empty() {
                                ui.column().w_fill().children(|ui| {
                                    self.container_body(
                                        ui,
                                        node,
                                        depth,
                                        ContainerKind::Callout,
                                        body,
                                    );
                                });
                            } else {
                                // A clipped column has no intrinsic height. Reserve the same
                                // line box as the icon, including when editing is disabled.
                                ui.column().w_fill().min_w(0).h(size * 1.5).overflow_hidden().children(|ui| {
                                    if !self.content.note_layout {
                                        ui.text(title)
                                            .text_color(color)
                                            .text_size(size)
                                            .font(cpui::FontKind::Custom(0))
                                            .line_height(size * 1.5)
                                            .w_fill()
                                            .truncate()
                                            .font_weight(cpui::FontWeight(650));
                                    } else {
                                        let clear = background.alpha(0.0);
                                        let mut theme = ui.theme();
                                        theme.disabled_opacity = 1.;
                                        let response = ui.with_theme(theme, |ui| {
                                            ui.button(title)
                                                .ghost()
                                                .colors(
                                                    clear,
                                                    color.alpha(0.08),
                                                    color.alpha(0.15),
                                                    color,
                                                    color,
                                                )
                                                .metrics(size * 1.5, 0.0, 4.0, size, size)
                                                .font(cpui::FontKind::Custom(0))
                                                .font_weight(cpui::FontWeight(650))
                                                .aria_label("编辑提示块标题")
                                                .tooltip("编辑提示块标题")
                                                .disabled(self.content.read_only)
                                                .response()
                                        });
                                        if !self.content.read_only
                                            && let Some(edit) =
                                                appearance_popover(ui, &response, node, preset, palette)
                                        {
                                            self.container_edit(ContainerKind::Callout, edit);
                                        }
                                    }
                                });
                            }
                        });
                    if self.content.note_layout {
                        ui.row()
                            .justify_self_end()
                            .self_start()
                            .offset(size - 5.0 - marker_inset, 5.0 - size * 0.8)
                            .children(|ui| {
                                if self.content.read_only {
                                    ui.row().size(ACTION_SIZE, ACTION_SIZE);
                                    return;
                                }
                                let anchor = action_button_with_visibility(
                                    ui,
                                    palette,
                                    Glyph::Palette,
                                    "提示块外观",
                                    visible,
                                );
                                if let Some(edit) =
                                    appearance_popover(ui, &anchor, node, preset, palette)
                                {
                                    self.container_edit(ContainerKind::Callout, edit);
                                }
                            });
                    }
                });
                if !title.is_empty() {
                    ui.column().w_fill().children(|ui| {
                        self.container_body(
                            ui,
                            node,
                            depth,
                            ContainerKind::Callout,
                            body,
                        );
                    });
                }
            });
        if frame.rect() != bounds {
            ui.local_mut("callout-bounds", Rect::default, |bounds| {
                *bounds = frame.rect()
            });
            ui.request_repaint();
        }
    }

    pub(super) fn disclosure(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let (label, annotation_body) = if super::kind(node) == "annotationBody" {
            (attr(node, "id"), true)
        } else {
            (node["attrs"]["title"].as_str().unwrap_or("更多内容"), false)
        };
        let reveal = self
            .reveal_path
            .is_some_and(|path| path.len() > self.path.len() && path.starts_with(&self.path));
        if reveal {
            self.disclosures
                .edit(self.block.range.start, &self.path)
                .expanded = Some(true);
        }
        let open = self
            .disclosures
            .get(self.block.range.start, &self.path)
            .expanded
            .unwrap_or_else(|| node["attrs"]["open"].as_bool().unwrap_or(true));
        let size = self.content.presentation.size;
        // One value drives the chevron and the body's height, so both move together.
        let turn = crate::shell::disclosure::turn(ui, open);
        let measured = ui.local("fold-body-height", || 0f32);
        let mut toggle = false;
        let (_, region) = ui
            .column()
            .w_fill()
            .border(1, palette.border)
            .rounded(FOLD_RADIUS)
            .bg(palette.paper)
            .p(1)
            .children_with_response(|ui| {
                let frame = ui.container_rect().unwrap_or_default();
                let gutter = self.container_corner_inset(frame);
                if self.path.is_empty() && frame.w > 0. {
                    self.block_markers.align(frame.right(), frame.y + 21.);
                }
                let toggle_label = if open { "收起内容" } else { "展开内容" };
                let header = Style::row()
                    .w_fill()
                    .items_center()
                    .gap(6)
                    .pl(FOLD_INSET)
                    .pr(FOLD_INSET + gutter)
                    .py(6)
                    .min_h(40);
                let header = if turn > 0. {
                    header.rounded_t(FOLD_RADIUS - 1.)
                } else {
                    header.rounded(FOLD_RADIUS - 1.)
                };
                ui.container(header)
                    .hover(|style| style.bg(palette.hover.alpha(0.6)))
                    .children(|ui| {
                        let hovered = ui
                            .container_rect()
                            .zip(ui.input().pointer)
                            .is_some_and(|(rect, (x, y))| rect.contains(x, y));
                        let chevron = ui.stack().size(FOLD_CHEVRON, FOLD_CHEVRON).children(|ui| {
                            let response = ui
                                .button("")
                                .ghost()
                                .aria_label(toggle_label)
                                .metrics(FOLD_CHEVRON, 0.0, 5.0, size, 14.0)
                                .w(FOLD_CHEVRON)
                                .tooltip(toggle_label)
                                .response();
                            let ink = if response.hovered() || hovered {
                                palette.ink
                            } else {
                                palette.muted
                            };
                            let inset = (FOLD_CHEVRON - 12.) / 2.;
                            ui.canvas(FOLD_CHEVRON, FOLD_CHEVRON).decorative().paint(|p| {
                                crate::shell::disclosure::paint(
                                    p,
                                    Rect::new(inset, inset, 12., 12.),
                                    ink,
                                    turn,
                                    crate::shell::disclosure::ROUND,
                                );
                            });
                            response
                        });
                        toggle |= chevron.clicked();
                        if !open && !annotation_body && let Some(rect) = ui.container_rect() {
                            toggle |= self.placement_hover(chevron.id(), rect);
                        }
                        let reserved = FOLD_INSET * 2. + gutter + FOLD_CHEVRON + 6. + 24.
                            + if self.content.note_layout { ACTION_SIZE + 6. } else { 0. };
                        let room = (frame.w - reserved).max(48.);
                        if !self.content.note_layout || annotation_body {
                            let font = cpui::Font::new(cpui::FontKind::Custom(0), size * 0.94)
                                .weight(cpui::FontWeight::SEMIBOLD);
                            let width = (ui.measure_text(font, label).ceil() + 2.).min(room);
                            ui.text(label)
                                .w(width)
                                .truncate()
                                .font(cpui::FontKind::Custom(0))
                                .text_size(size * 0.94)
                                .font_semibold()
                                .text_color(palette.ink);
                        } else if let Some(title) = disclosure_title(
                            ui,
                            label,
                            size * 0.94,
                            room,
                            self.content.read_only,
                        ) {
                            self.container_edit(
                                ContainerKind::Disclosure,
                                ContainerEdit::Title(Some(title)),
                            );
                        }
                        // The rest of the row expands and collapses, as the chevron does.
                        let (_, rest) = ui
                            .container(Style::row().w_fill().h(28))
                            .children_with_response(|_| {});
                        if rest.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        toggle |= rest.clicked();
                        if self.content.note_layout && !annotation_body {
                            if self.content.read_only {
                                ui.row().size(ACTION_SIZE, ACTION_SIZE);
                                return;
                            }
                            let anchor = action_button_with_visibility(
                                ui,
                                palette,
                                Glyph::Ellipsis,
                                "折叠块操作",
                                hovered,
                            );
                            if let Some(edit) = block_menu(ui, &anchor, ContainerKind::Disclosure) {
                                self.container_edit(ContainerKind::Disclosure, edit);
                            }
                        }
                    });
                if turn <= 0. {
                    return;
                }
                ui.row().w_fill().px(FOLD_INSET + 2.).children(|ui| {
                    ui.row()
                        .w_fill()
                        .h(1)
                        .bg(palette.border.alpha(0.75 * turn))
                        .children(|_| {});
                });
                // The body's text starts under the title's, and its right margin matches the
                // header's left one.
                let body = Style::column()
                    .w_fill()
                    .pl(FOLD_INSET + FOLD_CHEVRON + 6. + 2.)
                    .pr(FOLD_INSET + 8.)
                    .pt(12)
                    .pb(14);
                let mut draw = |ui: &mut Ui<'_>| {
                    ui.container(body).children_with_response(|ui| {
                        if annotation_body {
                            self.nested(ui, node, depth);
                        } else {
                            let ink = parse_color(attr(node, "blockTextColor"))
                                .unwrap_or(palette.ink);
                            self.container_body(
                                ui,
                                node,
                                depth,
                                ContainerKind::Disclosure,
                                Palette { ink, heading: ink, ..palette },
                            );
                        }
                    }).1
                };
                if turn < 1. && measured > 0. {
                    ui.column()
                        .w_fill()
                        .h(measured * turn)
                        .overflow_hidden()
                        .children(|ui| {
                            draw(ui);
                        });
                } else {
                    let height = draw(ui).rect().h;
                    if (height - measured).abs() > 0.5 {
                        ui.local_mut("fold-body-height", || 0f32, |stored| *stored = height);
                    }
                }
            });
        if toggle {
            self.disclosures
                .edit(self.block.range.start, &self.path)
                .expanded = Some(!open);
            ui.request_repaint();
        }
        if self.has_disclosure_ancestor()
            && let Some(blocked) = &mut self.blocked_handle_regions
        {
            blocked.push(region.rect());
        }
    }

    fn container_body(
        &mut self,
        ui: &mut Ui<'_>,
        node: &Value,
        depth: usize,
        kind: ContainerKind,
        body: Palette,
    ) {
        let palette = std::mem::replace(&mut self.content.palette, body);
        self.nested(ui, node, depth);
        self.content.palette = palette;
        if self.content.note_layout && needs_container_tail(node) {
            let height = self.content.presentation.size * 1.5;
            if self.content.read_only {
                ui.row().w_fill().h(height);
                return;
            }
            let label = match kind {
                ContainerKind::Quote => "在引用块末尾继续输入",
                ContainerKind::Callout => "在提示块末尾继续输入",
                ContainerKind::Disclosure => "在折叠块末尾继续输入",
            };
            let clear = palette.paper.alpha(0.0);
            if ui
                .button("")
                .aria_label(label)
                .ghost()
                .w_fill()
                .metrics(height, 0.0, 3.0, 12.0, 12.0)
                .colors(clear, clear, clear, clear, clear)
                .clicked()
            {
                self.container_edit(kind, ContainerEdit::AppendParagraph);
            }
        }
    }

    fn container_edit(&mut self, expected: ContainerKind, operation: ContainerEdit) {
        *self.action = Some(RichAction::Container {
            index: self.index,
            path: self.path.clone(),
            expected,
            operation,
        });
    }
}

const ACTION_SIZE: f32 = 25.;
const FOLD_RADIUS: f32 = 10.;
/// The header's left padding, and the body's right one.
const FOLD_INSET: f32 = 8.;
const FOLD_CHEVRON: f32 = 24.;

fn action_button_with_visibility(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: Glyph,
    label: &str,
    visible: bool,
) -> Response {
    ui.key(("container-action", label), |ui| {
        ui.stack().size(ACTION_SIZE, ACTION_SIZE).children(|ui| {
            let response = ui
                .button("")
                .ghost()
                .aria_label(label)
                .metrics(ACTION_SIZE, 0.0, 6.0, 13.0, 15.0)
                .w(ACTION_SIZE)
                .tooltip(label)
                .response();
            let shown = visible || response.focused() || response.hovered();
            let opacity = ui.animate("visibility", f32::from(shown));
            if opacity > 0.0 {
                let ink = if response.hovered() {
                    palette.ink
                } else {
                    palette.muted
                };
                ui.canvas(ACTION_SIZE, ACTION_SIZE).decorative().paint(|p| {
                    if icon == Glyph::Palette {
                        let rect = Rect::new(0., 0., ACTION_SIZE, ACTION_SIZE);
                        p.rounded(rect, 6., palette.border.alpha(opacity));
                        let bg = if response.hovered() {
                            palette.hover
                        } else {
                            palette.paper
                        };
                        p.rounded(rect.inset(1., 1.), 5., bg.alpha(opacity));
                    }
                    p.bitmap(
                        &icon.bitmap(ink.alpha(opacity)),
                        Rect::new(5., 5., 15., 15.),
                    );
                });
            }
            response
        })
    })
}

/// The title, as wide as its text up to `room`, so the rest of the row stays a toggle.
fn disclosure_title(
    ui: &mut Ui<'_>,
    label: &str,
    size: f32,
    room: f32,
    read_only: bool,
) -> Option<String> {
    let (mut value, was_focused) =
        ui.local(("disclosure-title", label), || (label.to_owned(), false));
    let mut theme = ui.theme();
    theme.font_size = size;
    theme.disabled_opacity = 1.;
    let shown = if value.is_empty() { "标题" } else { value.as_str() };
    // The title is document text: measure and edit it in the document's font.
    let font = cpui::Font::new(cpui::FontKind::Custom(0), size).weight(cpui::FontWeight::SEMIBOLD);
    let text = ui.measure_text(font, shown);
    let width = (text.ceil() + 4. + size).clamp(48., room);
    let field = ui.column().w(width).px(2).pt(2).pb(1).children(|ui| {
        let field = ui.with_theme(theme, |ui| {
            let field = ui.text_input(&mut value)
                .unframed()
                .font(cpui::FontKind::Custom(0))
                .font_weight(cpui::FontWeight::SEMIBOLD)
                .w_fill()
                .aria_label("折叠块标题")
                .placeholder("标题")
                .max_length(500);
            if read_only {
                field.read_only().disabled(true).response()
            } else {
                field.response()
            }
        });
        let underline = theme.ring.alpha(if field.focused() { 1. } else { 0. });
        ui.column().w_fill().h(1).bg(underline).children(|_| {});
        field
    });
    if read_only {
        return None;
    }
    let escape = super::cancelled_input(ui, &field);
    let submitted = field.submitted();
    if field.focused() && (submitted || escape) {
        ui.clear_focus();
    }
    let finished = submitted || escape || was_focused && !field.focused();
    let title = (finished && !escape && value.trim() != label).then(|| value.trim().to_owned());
    if finished {
        // Undo can restore this same title. Drop its old draft after a commit.
        value = label.to_owned();
    }
    ui.local_mut(
        ("disclosure-title", label),
        || (String::new(), false),
        |draft| {
            *draft = (value, field.focused() && !finished);
        },
    );
    title
}

fn block_menu(ui: &mut Ui<'_>, anchor: &Response, current: ContainerKind) -> Option<ContainerEdit> {
    ui.dropdown_menu(anchor)
        .children(|ui| conversion_items(ui, current))
        .flatten()
}

fn conversion_items(ui: &mut Ui<'_>, current: ContainerKind) -> Option<ContainerEdit> {
    for (target, label, icon) in [
        (ContainerKind::Quote, "转为引用块", Glyph::Quote),
        (ContainerKind::Callout, "设为提示块", Glyph::Info),
        (ContainerKind::Disclosure, "转为折叠块", Glyph::ChevronRight),
    ] {
        let ink = ui.theme().foreground;
        if target != current && ui.menu_item(label).icon(&icon.bitmap(ink)).clicked() {
            return Some(ContainerEdit::Convert(target));
        }
    }
    let ink = ui.theme().foreground;
    ui.menu_item("还原为正文")
        .icon(&Glyph::AlignLeft.bitmap(ink))
        .clicked()
        .then_some(ContainerEdit::Unwrap)
}

fn callout_title(node: &Value, preset: CalloutKind) -> &str {
    node["attrs"]["title"].as_str().unwrap_or(preset.title())
}

pub(super) fn callout_icon_name(preset: CalloutKind) -> Glyph {
    match preset {
        CalloutKind::Note => Glyph::Info,
        CalloutKind::Tip => Glyph::Lightbulb,
        CalloutKind::Important => Glyph::MessageSquareWarning,
        CalloutKind::Warning => Glyph::TriangleAlert,
        CalloutKind::Caution => Glyph::Flame,
    }
}

fn callout_icon(
    ui: &mut Ui<'_>,
    node: &Value,
    preset: CalloutKind,
    color: Color,
    size: f32,
    read_only: bool,
    note_layout: bool,
    palette: Palette,
) -> Option<ContainerEdit> {
    let icon = attr(node, "icon");
    let glyph = CalloutKind::from_name(icon)
        .map(callout_icon_name)
        .or_else(|| {
            EXTRA_ICONS
                .iter()
                .find(|(id, _, _)| *id == icon)
                .map(|(_, _, glyph)| *glyph)
        })
        .or_else(|| (icon.is_empty() || icon.is_ascii()).then_some(callout_icon_name(preset)));
    if !note_layout {
        if let Some(glyph) = glyph {
            ui.canvas(size * 1.3, size * 1.5).decorative().paint(|p| {
                p.bitmap(
                    &glyph.stroked_bitmap(color, 22),
                    Rect::new(size * 0.075, size * 0.175, size * 1.15, size * 1.15),
                );
            });
        } else {
            ui.text(icon).text_size(size).text_color(palette.ink);
        }
        return None;
    }
    let color = if glyph.is_some() { color } else { palette.ink };
    let clear = color.alpha(0.0);
    let label = "更换提示块图标";
    let mut theme = ui.theme();
    theme.disabled_opacity = 1.;
    let anchor = ui.with_theme(theme, |ui| {
        let mut button = ui
            .button(if glyph.is_some() { label } else { icon })
            .ghost()
            .aria_label(label)
            .tooltip(label)
            .w(size * 1.3)
            .metrics(size * 1.5, 0.0, 4.0, size, size * 1.15)
            .colors(clear, color.alpha(0.09), color.alpha(0.16), color, color)
            .disabled(read_only);
        if let Some(glyph) = glyph {
            button = button.icon(&glyph.stroked_bitmap(color, 22)).icon_only();
        }
        button.response()
    });
    if read_only {
        return None;
    }
    ui.popover(&anchor)
        .children(|ui| {
            let mut edit = None;
            ui.column().w(236).gap(6).children(|ui| {
                ui.text("提示块图标").text_sm().font_semibold();
                let mut current = ui.local("emoji-input", String::new);
                if anchor.clicked() {
                    current.clear();
                }
                ui.column().gap(4).children(|ui| {
                    ui.row().gap(4).children(|ui| {
                        for item in CalloutKind::ALL {
                            if icon_option(
                                ui,
                                item.title(),
                                Some(callout_icon_name(item)),
                                icon == item.name() || icon.is_empty() && preset == item,
                            ) {
                                edit = Some(ContainerEdit::Preset(item));
                            }
                        }
                        let (key, label, glyph) = EXTRA_ICONS[0];
                        if icon_option(ui, label, Some(glyph), icon == key) {
                            edit = Some(ContainerEdit::Icon(Some(key.to_owned())));
                        }
                    });
                    ui.row().gap(4).children(|ui| {
                        for (key, label, glyph) in EXTRA_ICONS.into_iter().skip(1) {
                            if icon_option(ui, label, Some(glyph), icon == key) {
                                edit = Some(ContainerEdit::Icon(Some(key.to_owned())));
                            }
                        }
                    });
                });
                ui.column().gap(4).children(|ui| {
                    for row in EMOJI.chunks(6) {
                        ui.row().gap(4).children(|ui| {
                            for &emoji in row {
                                if icon_option(ui, emoji, None, icon == emoji) {
                                    edit = Some(ContainerEdit::Icon(Some(emoji.to_owned())));
                                }
                            }
                        });
                    }
                });
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    let field = ui
                        .text_input(&mut current)
                        .w(182)
                        .aria_label("输入表情图标")
                        .placeholder("粘贴一个 emoji")
                        .max_length(32)
                        .response();
                    let valid = noteboard_document::valid_callout_icon(&current);
                    if (ui
                        .button("使用")
                        .w(48)
                        .metrics(32., 0., 5., 12., 14.)
                        .disabled(!valid)
                        .clicked()
                        || field.submitted())
                        && valid
                    {
                        edit = Some(ContainerEdit::Icon(Some(current.clone())));
                    }
                });
                ui.local_mut("emoji-input", String::new, |state| *state = current);
                if ui
                    .button("恢复预设图标")
                    .small()
                    .ghost()
                    .colors(
                        palette.paper.alpha(0.),
                        palette.hover,
                        palette.active,
                        palette.muted,
                        palette.ink,
                    )
                    .clicked()
                {
                    edit = Some(ContainerEdit::Icon(None));
                }
            });
            if edit.is_some() {
                ui.close_popover();
            }
            edit
        })
        .flatten()
}

fn icon_option(ui: &mut Ui<'_>, label: &str, icon: Option<Glyph>, active: bool) -> bool {
    let theme = ui.theme();
    let button = ui.button(label).metrics(32., 0., 6., 20., 20.).w(36);
    let button = if let Some(icon) = icon {
        button
            .icon(&icon.stroked_bitmap(theme.foreground, 22))
            .icon_only()
            .tooltip(label)
    } else {
        button.aria_label(format!("图标 {label}"))
    };
    let button = if active {
        button.outline()
    } else {
        button.ghost()
    };
    button
        .colors(
            if active {
                theme.muted
            } else {
                theme.muted.alpha(0.)
            },
            theme.muted,
            theme.selection,
            theme.foreground,
            theme.foreground,
        )
        .clicked()
}

fn appearance_popover(
    ui: &mut Ui<'_>,
    anchor: &Response,
    node: &Value,
    preset: CalloutKind,
    palette: Palette,
) -> Option<ContainerEdit> {
    ui.popover(anchor)
        .children(|ui| {
            let mut edit = None;
            ui.column().w(278).gap(7).children(|ui| {
                ui.text("提示块外观")
                    .text_color(palette.ink)
                    .text_sm()
                    .font_semibold();
                let label = callout_title(node, preset);
                let mut title = ui.local(("callout-title", label), || label.to_owned());
                if anchor.clicked() {
                    title = label.to_owned();
                }
                ui.row().w_fill().items_center().gap(6).children(|ui| {
                    ui.text("标题").text_sm();
                    let field = ui
                        .text_input(&mut title)
                        .small()
                        .w_fill()
                        .aria_label("提示块标题")
                        .placeholder("无标题")
                        .max_length(500)
                        .response();
                    if (ui.button("应用").small().disabled(title == label).clicked()
                        || field.submitted())
                        && title != label
                    {
                        edit = Some(ContainerEdit::Title(Some(title.clone())));
                    }
                });
                ui.local_mut(("callout-title", label), String::new, |draft| {
                    *draft = title
                });
                ui.row().w_fill().justify_between().gap(5).children(|ui| {
                    if ui.button("隐藏标题").small().ghost().clicked() {
                        edit = Some(ContainerEdit::Title(Some(String::new())));
                    }
                    if ui.button("预设标题").small().ghost().clicked() {
                        edit = Some(ContainerEdit::Title(None));
                    }
                });
                let mut scope = ui.local("color-scope", || CalloutColor::Background);
                ui.row()
                    .w_fill()
                    .p(3)
                    .rounded(7)
                    .bg(palette.hover)
                    .gap(5)
                    .children(|ui| {
                        for (field, label) in [
                            (CalloutColor::Text, "标题与图标"),
                            (CalloutColor::Border, "边框"),
                            (CalloutColor::Background, "背景"),
                        ] {
                            let button = ui.button(label).small().w_fill();
                            let button = if scope == field {
                                button.outline().colors(
                                    palette.selected,
                                    palette.selected,
                                    palette.active,
                                    palette.accent,
                                    palette.accent,
                                )
                            } else {
                                button.ghost()
                            };
                            if button.clicked() {
                                scope = field;
                            }
                        }
                    });
                ui.local_mut(
                    "color-scope",
                    || CalloutColor::Background,
                    |state| *state = scope,
                );
                let (label, reset, colors): (_, _, &[_]) = match scope {
                    CalloutColor::Text => ("标题与图标颜色", "默认标题与图标颜色", &INKS),
                    CalloutColor::Border => ("边框颜色", "默认边框颜色", &INKS),
                    CalloutColor::Background => ("背景颜色", "默认背景颜色", &FILLS),
                };
                let source = attr(node, scope.field());
                let current = u32::from_str_radix(source.trim_start_matches('#'), 16).ok();
                let picked = ui.column().w_fill().items_center().gap(5).children(|ui| {
                    style_swatches(ui, palette, "", reset, colors, scope == CalloutColor::Text, current)
                });
                if let Some(color) = picked {
                    edit = Some(ContainerEdit::Color(scope, color.map(rgb_hex)));
                }
                let mut custom = ui.local(("custom-color", scope.field(), source), || {
                    parse_color(source).unwrap_or_else(|| {
                        if scope == CalloutColor::Background {
                            Color::hex(0xeff6ff)
                        } else {
                            Color::hex(0x64748b)
                        }
                    })
                });
                ui.row().w_fill().items_center().gap(5).children(|ui| {
                    ui.text(format!("自定义{label}"))
                        .text_sm()
                        .text_color(palette.muted);
                    ui.spacer();
                    ui.color_picker(&mut custom).alpha();
                    if ui.button("应用颜色").small().clicked() {
                        edit = Some(ContainerEdit::Color(scope, Some(color_hex(custom))));
                    }
                });
                ui.local_mut(
                    ("custom-color", scope.field(), source),
                    || custom,
                    |state| *state = custom,
                );
                ui.row().w_fill().justify_between().gap(5).children(|ui| {
                    if ui
                        .button("随机背景")
                        .icon(&Glyph::Shuffle.bitmap(palette.ink))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        edit = Some(ContainerEdit::Color(
                            CalloutColor::Background,
                            Some(random_background(attr(node, "backgroundColor"))),
                        ));
                    }
                    if ui
                        .button("重置颜色")
                        .icon(&Glyph::RotateCcw.bitmap(palette.ink))
                        .small()
                        .ghost()
                        .clicked()
                    {
                        edit = Some(ContainerEdit::ResetColors);
                    }
                });
                let menu = ui
                    .button("提示块操作")
                    .icon(&Glyph::Ellipsis.bitmap(palette.ink))
                    .small()
                    .ghost()
                    .response();
                if let Some(conversion) = block_menu(ui, &menu, ContainerKind::Callout) {
                    edit = Some(conversion);
                }
            });
            if edit.is_some() {
                ui.close_popover();
            }
            edit
        })
        .flatten()
}

fn rgb_hex(rgb: u32) -> String {
    format!("#{rgb:06x}")
}

pub(crate) fn color_hex(color: Color) -> String {
    let byte = |component: f32| (component * 255.0).round() as u32;
    let rgb = (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b);
    if byte(color.a) == 255 {
        rgb_hex(rgb)
    } else {
        format!("#{rgb:06x}{:02x}", byte(color.a))
    }
}

fn random_background(previous: &str) -> String {
    let choices = RANDOM_BACKGROUNDS.map(rgb_hex);
    let choices: Vec<_> = choices
        .into_iter()
        .filter(|color| color != previous)
        .collect();
    let value = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    choices[value.subsec_nanos() as usize % choices.len()].clone()
}

pub(super) fn preset_color(kind: CalloutKind, palette: Palette) -> Color {
    let (day, amber, night) = match kind {
        CalloutKind::Note => (0x0969da, 0x2b6cb0, 0x4493f8),
        CalloutKind::Tip => (0x1a7f37, 0x276749, 0x3fb950),
        CalloutKind::Important => (0x8250df, 0x6b46c1, 0xa371f7),
        CalloutKind::Warning => (0x9a6700, 0x975a16, 0xd29922),
        CalloutKind::Caution => (0xcf222e, 0xc53030, 0xf85149),
    };
    Color::hex(if palette.dark {
        night
    } else if palette.amber {
        amber
    } else {
        day
    })
}

pub(super) fn quote_symbol(painter: &mut Painter<'_>, x: f32, y: f32, color: Color) {
    painter.bitmap(&Glyph::Quote.bitmap(color), Rect::new(x, y, 14., 14.));
}

pub(super) fn authored_ink(
    ink: Option<Color>,
    fill: Option<Color>,
    palette: Palette,
) -> Option<Color> {
    let base = if palette.dark {
        Color::hex(0x1e293b)
    } else {
        palette.paper
    };
    if let Some(fill) = fill {
        let surface = base.mix(fill, fill.a);
        let default = if palette.dark { 0xc6cfdd } else { 0x18202b };
        return Some(super::toolbar::screen_ink(
            ink.unwrap_or(Color::hex(default)),
            surface,
        ));
    }
    ink.map(|ink| {
        if palette.dark {
            super::toolbar::screen_ink(ink, base)
        } else {
            ink
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;
    use crate::rich::RichView;
    use cpui::{App, Context, Offscreen};
    use noteboard_document::{Document, Format};

    struct Pane {
        view: RichView,
        document: Document,
        action: Option<RichAction>,
        theme: ThemeName,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(action) = self.view.show(
                ui,
                &self.document,
                self.document.revision(),
                0,
                0,
                self.theme.palette(),
                500.0,
                None,
            ) {
                self.action = Some(action);
            }
        }
    }

    fn click(context: &mut Context, target: &mut Offscreen, pane: &mut Pane, label: &str) {
        let rect = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"));
        context.input.pointer = Some((
            ((rect.x0 + rect.x1) * 0.5) as f32,
            ((rect.y0 + rect.y1) * 0.5) as f32,
        ));
        context.frame(target, pane);
        context.input.down = true;
        context.input.pressed = true;
        context.frame(target, pane);
        context.input.down = false;
        context.input.released = true;
        context.frame(target, pane);
        context.frame(target, pane);
    }

    #[test]
    fn passive_pane_preserves_callout_and_disclosure_layout() {
        let disclosure = noteboard_document::authored_block(&serde_json::json!({
            "type": "disclosure",
            "attrs": { "title": "可展开的例题", "open": true },
            "content": [
                { "type": "paragraph", "content": [{ "type": "text", "text": "折叠块正文" }] },
                { "type": "horizontalRule" }
            ]
        }));
        let mut document = Document::open(
            Format::Markdown,
            &format!(
                "> [!NOTE]\n> 带标题的提示块。\n\n> [!TIP]\n> 这段提示足够长，会在窄窗格中换行。\n\n{disclosure}\n\n后续正文。"
            ),
        );
        for edit in [
            ContainerEdit::Icon(Some("💡".into())),
            ContainerEdit::Title(Some(String::new())),
        ] {
            document
                .edit_container(1, &[], ContainerKind::Callout, edit)
                .unwrap();
        }
        let theme = ThemeName::ChenGuang;
        let mut pane = Pane {
            theme,
            view: RichView::new(),
            document,
            action: None,
        };
        let mut context = Context::new(theme.theme());
        let mut target = Offscreen::new(360., 500., 1.).unwrap();
        let controls = |context: &Context, disabled: bool| {
            let tree = context.accessibility();
            ["更换提示块图标", "编辑提示块标题", "折叠块标题"].map(|label| {
                let mut bounds: Vec<_> = tree
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        (node.label() == Some(label) && node.is_disabled() == disabled)
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .collect();
                bounds.sort_by(|a, b| a.y0.total_cmp(&b.y0));
                bounds
            })
        };
        for _ in 0..5 {
            context.frame(&mut target, &mut pane);
        }
        let active_pixels = target.snapshot().pixels.to_vec();
        let active_controls = controls(&context, false);
        assert_eq!(active_controls.each_ref().map(Vec::len), [2, 1, 1]);
        pane.view.set_pane_passive(true);
        for _ in 0..5 {
            context.frame(&mut target, &mut pane);
        }
        assert_eq!(controls(&context, true), active_controls);
        let passive = target.snapshot();
        let difference = active_pixels
            .iter()
            .zip(passive.pixels.iter())
            .position(|(a, b)| a != b);
        assert_eq!(
            difference.map(|i| (i % passive.width as usize, i / passive.width as usize)),
            None,
            "layout or paint changed when the pane became passive",
        );
        context.input.text.push_str("不应修改标题");
        assert!(!context.frame(&mut target, &mut pane).ime);
        assert!(pane.action.is_none());
    }

    #[test]
    fn callout_paints_its_preset_title_next_to_the_icon() {
        let theme = ThemeName::ChenGuang;
        let mut pane = Pane {
            theme,
            view: RichView::new(),
            document: Document::open(Format::Markdown, "> [!NOTE]\n> 备注适合放补充说明，不打断正文。\n\n> [!TIP]\n> 提示内容\n\n> [!IMPORTANT]\n> 重要信息\n\n> [!WARNING]\n> 警告\n\n> [!CAUTION]\n> 谨慎操作"),
            action: None,
        };
        let mut context = Context::new(theme.theme());
        let scale = 2.;
        let mut target = Offscreen::new(640., 500., scale).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut pane); }
        let snapshot = target.snapshot();
        if let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") {
            let pixels = snapshot.pixels.iter().flat_map(|p| {
                let [a, r, g, b] = p.to_be_bytes();
                [r, g, b, a]
            }).collect();
            image::RgbaImage::from_raw(snapshot.width, snapshot.height, pixels).unwrap()
                .save(std::path::PathBuf::from(dir).join("callout-titles.png")).unwrap();
        }
        let tree = context.accessibility();
        let titles: Vec<_> = tree.nodes.iter().filter_map(|(_, node)| {
            (node.label() == Some("编辑提示块标题")).then(|| node.bounds()).flatten()
        }).collect();
        assert_eq!(titles.len(), 5);
        // Hit rectangles survive clipping, so check for actual ink inside each title.
        for rect in titles {
            let px = |v: f64| (v * f64::from(scale)).round() as usize;
            let ink = (px(rect.y0)..px(rect.y1)).any(|y| {
                let row = y * snapshot.width as usize;
                snapshot.pixels[row + px(rect.x0)..row + px(rect.x1)].iter().any(|pixel| {
                    let [_, r, g, b] = pixel.to_be_bytes();
                    r.min(g).min(b) < 128
                })
            });
            assert!(ink, "missing callout title at {rect:?}");
        }
        click(&mut context, &mut target, &mut pane, "编辑提示块标题");
        assert!(context.accessibility().nodes.iter().any(|(_, node)| node.label() == Some("提示块标题")));
    }

    #[test]
    fn callout_accent_paints_only_the_title_and_builtin_icon() {
        use noteboard_document::{RichFormat, SemanticAnchor};

        for (theme, title) in [(ThemeName::ChenGuang, "Note"), (ThemeName::MoYe, "")] {
            let mut document = Document::open(
                Format::Markdown,
                "> [!NOTE]\n> 绿色 正文 [链接](https://example.org) `code`",
            );
            for edit in [
                ContainerEdit::Title(Some(title.into())),
                ContainerEdit::Color(CalloutColor::Text, Some("#dc2626".into())),
            ] {
                document
                    .edit_container(0, &[], ContainerKind::Callout, edit)
                    .unwrap();
            }
            let start = SemanticAnchor { block_index: 0, path: vec![0, 0], byte_in_value: 0 };
            let end = SemanticAnchor { byte_in_value: "绿色".len(), ..start.clone() };
            document
                .format_rich_selection(&start, &end, RichFormat::TextColor(Some(0x00aa00)))
                .unwrap();
            let mut pane = Pane { theme, view: RichView::new(), document, action: None };
            let mut context = Context::new(theme.theme());
            let scale = 2.;
            let mut target = Offscreen::new(640., 500., scale).unwrap();
            for _ in 0..4 {
                context.frame(&mut target, &mut pane);
            }
            let snapshot = target.snapshot();
            let tree = context.accessibility();
            let button = |label: &str| {
                let r = tree.nodes.iter().find(|(_, n)| n.label() == Some(label))
                    .and_then(|(_, n)| n.bounds()).unwrap();
                Rect::new(r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
            };
            let contains = |rect: Rect, matches: fn(u8, u8, u8) -> bool| {
                let px = |v: f32| (v * scale).round() as usize;
                (px(rect.y)..px(rect.bottom())).any(|y| {
                    let row = y * snapshot.width as usize;
                    snapshot.pixels[row + px(rect.x)..row + px(rect.right())].iter().any(|pixel| {
                        let [_, r, g, b] = pixel.to_be_bytes();
                        matches(r, g, b)
                    })
                })
            };
            let red = |r: u8, g: u8, b: u8| r > g.max(b).saturating_add(64);
            let green = |r: u8, g: u8, b: u8| g > r.max(b).saturating_add(64);
            assert!(contains(button("更换提示块图标"), red));
            if !title.is_empty() {
                assert!(contains(button("编辑提示块标题"), red));
            }
            let body = pane.view.editor.last_first_line(0, &[0]).unwrap();
            assert!(!contains(body, red), "title color leaked into the body");
            assert!(contains(body, green), "explicit inline color was lost");
        }
    }

    #[test]
    fn callout_corner_keeps_bookmark_note_and_appearance_separate_on_hover() {
        let mut document = Document::open(Format::Markdown, "> [!NOTE]\n> 提示内容");
        let block = noteboard_document::SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        let anchor = document.create_rich_annotation(&block, &block, "补充内容").unwrap();
        let at = document.block_slice()[anchor.block_index].range.start;
        let mut view = RichView::new();
        view.navigate(crate::rich::navigation::NavigationAction::Bookmark, at..at, &document);
        view.toggle_outline(&document);
        let theme = ThemeName::ChenGuang;
        let mut pane = Pane { theme, view, document, action: None };
        let mut context = Context::new(theme.theme());
        let mut target = Offscreen::new(360., 500., 1.).unwrap();
        let bounds = |context: &Context, label: &str| {
            context.accessibility().nodes.iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        for _ in 0..4 { context.frame(&mut target, &mut pane); }
        let note = bounds(&context, "补充说明");
        let bookmark = bounds(&context, "在书签面板查看");
        let appearance = bounds(&context, "提示块外观");
        assert!(appearance.x1 < bookmark.x0 && bookmark.x1 < note.x0);
        click(&mut context, &mut target, &mut pane, "提示块外观");
        assert_eq!(bounds(&context, "补充说明"), note);
        assert_eq!(bounds(&context, "在书签面板查看"), bookmark);
        assert!(bounds(&context, "提示块标题").x1 > 0.);
    }

    #[test]
    fn callout_picker_aligns_emoji_with_presets_and_leaves_room_for_input() {
        for theme in [ThemeName::ChenGuang, ThemeName::HuPo, ThemeName::MoYe] {
            let mut pane = Pane {
                theme,
                view: RichView::new(),
                document: Document::open(Format::Markdown, "> [!CAUTION]\n> 谨慎操作"),
                action: None,
            };
            let mut context = Context::new(theme.theme());
            let mut target = Offscreen::new(600.0, 530.0, 1.0).unwrap();
            for _ in 0..4 {
                context.frame(&mut target, &mut pane);
            }
            click(&mut context, &mut target, &mut pane, "更换提示块图标");
            let bounds = |label: &str| {
                context
                    .accessibility()
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            for (preset, emoji) in [("Note", "💡"), ("Caution", "📝"), ("目标", "🚀")] {
                let upper = bounds(preset);
                let lower = bounds(&format!("图标 {emoji}"));
                assert_eq!((upper.x0, upper.x1), (lower.x0, lower.x1));
                assert!(upper.y1 < lower.y0);
            }
            let input = bounds("输入表情图标");
            assert!(input.x1 - input.x0 >= 140. && input.x1 < bounds("使用").x0);
            click(&mut context, &mut target, &mut pane, "图标 🚀");
            assert!(matches!(pane.action, Some(RichAction::Container {
                operation: ContainerEdit::Icon(Some(ref icon)), ..
            }) if icon == "🚀"));
        }
    }

    #[test]
    fn quote_and_callout_controls_target_their_own_block() {
        let mut pane = Pane {
            theme: ThemeName::ChenGuang,
            view: RichView::new(),
            document: Document::open(Format::Markdown, "> > 引用内容\n\n> [!NOTE]\n> 提示内容"),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(710.0, 530.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        click(&mut context, &mut target, &mut pane, "编辑引用块");
        click(&mut context, &mut target, &mut pane, "转为折叠块");
        assert!(matches!(
            pane.action.take(),
            Some(RichAction::Container {
                index: 0,
                expected: ContainerKind::Quote,
                operation: ContainerEdit::Convert(ContainerKind::Disclosure),
                ..
            })
        ));
        click(&mut context, &mut target, &mut pane, "更换提示块图标");
        click(&mut context, &mut target, &mut pane, "Tip");
        assert!(matches!(
            pane.action.take(),
            Some(RichAction::Container {
                index: 1,
                expected: ContainerKind::Callout,
                operation: ContainerEdit::Preset(CalloutKind::Tip),
                ..
            })
        ));
    }

    #[test]
    fn partial_callout_marker_accepts_arrows_enter_tab_and_pointer() {
        let mut pane = Pane {
            theme: ThemeName::ChenGuang,
            view: RichView::new(),
            document: Document::open(Format::Markdown, "[!\n\n[!wa]"),
            action: None,
        };
        let block = &pane.document.block_slice()[0];
        let (path, byte_in_value) = block.semantic_anchor_at(block.range.end).unwrap();
        let opening = noteboard_document::SemanticAnchor {
            block_index: 0,
            path,
            byte_in_value,
        };
        pane.view
            .restore_selection(0, (opening.clone(), opening.clone()));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(710.0, 530.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        assert!(
            context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Caution"))
        );
        pane.action = None;
        context.input.keys.push(cpui::Key::Down);
        context.frame(&mut target, &mut pane);
        context.input.keys.push(cpui::Key::Enter);
        context.frame(&mut target, &mut pane);
        assert!(
            matches!(pane.action.take(), Some(RichAction::CompleteCallout {
            anchor, kind: CalloutKind::Tip,
        }) if anchor == opening)
        );

        let filtered = pane
            .document
            .semantic_anchor_at("[!\n\n[!wa".len())
            .unwrap();
        pane.view
            .restore_selection(0, (filtered.clone(), filtered.clone()));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        assert!(
            !context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Caution"))
        );
        click(&mut context, &mut target, &mut pane, "Warning");
        assert!(
            matches!(pane.action.take(), Some(RichAction::CompleteCallout {
            anchor, kind: CalloutKind::Warning,
        }) if anchor == filtered)
        );

        context.input.pointer = None;
        pane.view
            .restore_selection(0, (opening.clone(), opening.clone()));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        context.input.keys.push(cpui::Key::Tab);
        context.frame(&mut target, &mut pane);
        assert!(
            matches!(pane.action.take(), Some(RichAction::CompleteCallout {
            anchor, kind: CalloutKind::Note,
        }) if anchor == opening)
        );
        pane.view.restore_selection(0, (filtered.clone(), filtered));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        context.input.keys.push(cpui::Key::Escape);
        context.frame(&mut target, &mut pane);
        context.frame(&mut target, &mut pane);
        assert!(
            !context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Warning"))
        );
    }
}
