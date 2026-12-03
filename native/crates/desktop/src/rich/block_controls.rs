use std::{
    ops::Range,
    time::{Duration, Instant},
};

use cpui::{CursorIcon, IconName, Key, Place, Rect, Side, Style, Ui};
use noteboard_document::{BlockEdit, Document, RichFormat, SemanticAnchor, TextAlignment};
use serde_json::Value;

use super::commands::{Command, InsertKind};
use super::{
    AnnotationTarget, Content, FORM_DIALOG, Form, Palette, RichAction, attr, children, kind,
    selection,
};

const HANDLE_WIDTH: f32 = 42.0;
const HANDLE_HEIGHT: f32 = 26.0;
const HANDLE_GAP: f32 = 7.0;
const DRAG_DISTANCE: f32 = 4.0;

#[derive(Default)]
pub(super) struct Controls {
    pub(super) mounted: Vec<(usize, Rect)>,
    pub(super) nested: Vec<(SemanticAnchor, Rect)>,
    target: Option<SemanticAnchor>,
    left_at: Option<Instant>,
    menu: bool,
    drag: Option<Drag>,
}

struct Drag {
    blocks: Range<usize>,
    parent: Option<SemanticAnchor>,
    selection: Option<Selection>,
    origin: (f32, f32),
    moving: bool,
}

impl Controls {
    pub(super) fn reset(&mut self) {
        self.target = None;
        self.left_at = None;
        self.menu = false;
        self.drag = None;
    }

    pub(super) fn obscures_selection_toolbar(&self) -> bool {
        self.menu || self.drag.is_some()
    }

    pub(super) fn active_index(&self) -> Option<usize> {
        self.target
            .as_ref()
            .filter(|at| at.path.is_empty())
            .map(|at| at.block_index)
    }

    pub(super) fn drag_scroll_distance(&self, ui: &Ui<'_>, viewport: Rect) -> f32 {
        let input = ui.input();
        let Some((_, y)) = input.pointer.filter(|_| {
            viewport.h > 0.0 && input.down && self.drag.as_ref().is_some_and(|drag| drag.moving)
        }) else {
            return 0.0;
        };
        let margin = 30.0_f32.min(viewport.h * 0.25);
        y - y.clamp(viewport.y + margin, viewport.y + viewport.h - margin)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        editor: &selection::Editor,
        viewport: Rect,
        content: Content<'_>,
        form: &mut Option<Form>,
    ) -> Option<RichAction> {
        let palette = content.palette;
        let input = ui.input();
        let (pointer, pressed, down, released) =
            (input.pointer, input.pressed, input.down, input.released);
        if input.cancel
            || input.file_hover
            || (pointer.is_none() && !released && self.drag.is_some())
            || (input.keys.contains(&Key::Escape) && self.drag.is_some())
        {
            self.reset();
            return None;
        }
        if let Some(drag) = &mut self.drag {
            if let Some((x, y)) = pointer {
                drag.moving |= (x - drag.origin.0).hypot(y - drag.origin.1) >= DRAG_DISTANCE;
            }
            if drag.moving {
                let drop = pointer.and_then(|point| {
                    drop_target(
                        siblings(&self.mounted, &self.nested, drag.parent.as_ref()),
                        &drag.blocks,
                        viewport,
                        point,
                        drag.parent.is_some(),
                    )
                });
                if down || released {
                    range_feedback(
                        ui,
                        siblings(&self.mounted, &self.nested, drag.parent.as_ref()),
                        &drag.blocks,
                        viewport,
                        palette,
                        true,
                    );
                    if let Some((_, _, indicator)) = drop {
                        ui.decorative_overlay(
                            Place::At(indicator.x, indicator.y),
                            Style::column()
                                .w(indicator.w)
                                .h(indicator.h)
                                .bg(palette.accent),
                        );
                    }
                    ui.set_cursor(if drop.is_some() {
                        CursorIcon::Grabbing
                    } else {
                        CursorIcon::NotAllowed
                    });
                    if let Some((x, y)) = pointer {
                        let width = 128.0;
                        let (window_width, window_height) = ui.window_size();
                        let x = (x + 14.0).clamp(0.0, (window_width - width).max(0.0));
                        let y = (y + 14.0).clamp(0.0, (window_height - 34.0).max(0.0));
                        ui.overlay(Place::At(x, y))
                            .w(width)
                            .p(6)
                            .bg(palette.bar)
                            .rounded(6)
                            .border(1.0, palette.border)
                            .children(|ui| {
                                if drop.is_some() {
                                    ui.text(format_args!("移动 {} 个内容块", drag.blocks.len()))
                                        .text_sm();
                                } else {
                                    ui.text("这里不能放置").text_sm().text_color(palette.muted);
                                }
                            });
                    }
                }
                if released || !down {
                    let drag = self.drag.take().unwrap();
                    ui.request_repaint();
                    return released
                        .then_some(drop)
                        .flatten()
                        .map(|(target, after, _)| {
                            block_edit(
                                drag.parent,
                                drag.blocks,
                                BlockEdit::Move { target, after },
                                drag.selection,
                            )
                        });
                }
                return None;
            }
            if !down && !released {
                self.drag = None;
            }
        }

        let hovered = pointer
            .filter(|&(x, y)| viewport.contains(x, y))
            .and_then(|(x, y)| {
                let hit = |rect: Rect| {
                    let gutter = handle_rect(rect, viewport);
                    rect.contains(x, y)
                        || Rect::new(gutter.x, gutter.y, gutter.w + HANDLE_GAP, gutter.h)
                            .contains(x, y)
                };
                self.nested
                    .iter()
                    .filter(|(_, rect)| hit(*rect))
                    .max_by_key(|(at, _)| at.path.len())
                    .map(|(at, _)| at.clone())
                    .or_else(|| {
                        self.mounted
                            .iter()
                            .find(|(_, rect)| hit(*rect))
                            .map(|&(index, _)| address(index, vec![]))
                    })
            });
        if !self.menu && self.drag.is_none() && !editor.selecting_text() {
            if hovered.is_some() {
                self.left_at = None;
            } else if self.target.is_some() {
                let now = ui.input().time.unwrap_or_else(Instant::now);
                let at = *self.left_at.get_or_insert(now) + Duration::from_millis(140);
                if now < at {
                    ui.request_repaint_after(at - now);
                } else {
                    self.target = None;
                    self.left_at = None;
                    ui.request_repaint();
                }
            }
            if hovered.is_some() && self.target != hovered {
                self.target = hovered;
                ui.request_repaint();
            }
        }
        let target = self.target.as_ref()?;
        let (parent, slot) = target
            .path
            .split_last()
            .map_or((None, target.block_index), |(&slot, path)| {
                (Some(address(target.block_index, path.to_vec())), slot)
            });
        let selection = editor.selection().filter(|(a, b)| a != b);
        let selected = selection.and_then(|(a, b)| match &parent {
            Some(parent) => document.rich_child_span(parent, a, b),
            None => Some(document.rich_block_span(a, b)),
        });
        let blocks = selected
            .filter(|span| span.len() > 1 && span.contains(&slot))
            .unwrap_or(slot..slot + 1);
        let anchor = parent.as_ref().map_or_else(
            || address(blocks.start, vec![]),
            |parent| {
                let mut path = parent.path.clone();
                path.push(blocks.start);
                address(parent.block_index, path)
            },
        );
        let target_bounds = siblings(&self.mounted, &self.nested, parent.as_ref())
            .find(|&(slot, _)| slot == blocks.start);
        let Some((_, bounds)) = target_bounds else {
            self.reset();
            return None;
        };
        if viewport.intersect(bounds).h <= 0.0 {
            self.reset();
            return None;
        }
        static EMPTY_PARAGRAPH: std::sync::LazyLock<Value> =
            std::sync::LazyLock::new(|| serde_json::json!({"type":"paragraph"}));
        let node = if document.block_slice().is_empty() {
            &EMPTY_PARAGRAPH
        } else {
            document.rich_subtree_node(&anchor)?
        };
        if matches!(
            kind(node),
            "annotationStore" | "documentPresentation" | "nativeError"
        ) {
            return None;
        }
        let empty = blocks.len() == 1 && kind(node) == "paragraph" && children(node).is_empty();
        let rect = handle_rect(bounds, viewport);
        if rect.w < 16.0 || rect.h < 16.0 {
            return None;
        }
        let over_handle = pointer.is_some_and(|(x, y)| rect.contains(x, y));
        if (over_handle || self.menu) && !editor.selecting_text() && !empty {
            range_feedback(
                ui,
                siblings(&self.mounted, &self.nested, parent.as_ref()),
                &blocks,
                viewport,
                palette,
                false,
            );
        }
        let mut action = None;
        let menu_was_open = self.menu;
        ui.key(("block-control", anchor.block_index, &anchor.path), |ui| {
            ui.overlay(Place::At(rect.x, rect.y)).children(|ui| {
                let (icon, heading) = handle_icon(node, empty, blocks.len() > 1);
                let label = if empty {
                    "添加内容"
                } else if kind(node) == "blockquote" {
                    "编辑引用块"
                } else if matches!(kind(node), "listItem" | "taskItem") {
                    "编辑列表项"
                } else {
                    "内容块操作"
                };
                let heading = heading.map(|level| format!("H{level}"));
                let quote = !empty && blocks.len() == 1 && kind(node) == "blockquote";
                let response = ui.stack().w(rect.w).h(rect.h).children(|ui| {
                    let button = ui
                        .button(heading.as_deref().unwrap_or(""))
                        .outline()
                        .colors(
                            palette.bar,
                            palette.hover,
                            palette.active,
                            palette.ink,
                            palette.ink,
                        )
                        .small()
                        .metrics(rect.h, 5.0, 3.0, 11.0, 14.0)
                        .w(rect.w)
                        .disabled(editor.selecting_text())
                        .aria_label(label);
                    let button = match icon {
                        _ if quote => button,
                        Some(icon) => button.icon(icon).icon_end(IconName::GripVertical),
                        None if empty => button.icon(IconName::Plus).icon_only(),
                        None => button.icon_end(IconName::GripVertical),
                    };
                    let response = button.response();
                    if quote {
                        let color = if response.hovered() || response.focused() || self.menu {
                            palette.ink
                        } else {
                            palette.muted
                        };
                        ui.canvas(rect.w, rect.h).decorative().paint(|p| {
                            let x = (rect.w - 32.0) * 0.5;
                            let y = (rect.h - 14.0) * 0.5;
                            super::containers::quote_symbol(p, x, y, color);
                            p.icon(
                                IconName::GripVertical,
                                Rect::new(x + 18.0, y, 14.0, 14.0),
                                color,
                            );
                        });
                    }
                    response
                });
                if response.hovered() && !empty && !editor.selecting_text() {
                    ui.set_cursor(CursorIcon::Grab);
                }
                if !empty
                    && !editor.selecting_text()
                    && pressed
                    && response.pressed()
                    && self.drag.is_none()
                    && let Some(origin) = pointer
                {
                    self.drag = Some(Drag {
                        blocks: blocks.clone(),
                        parent: parent.clone(),
                        selection: selection.cloned(),
                        origin,
                        moving: false,
                    });
                }
                let menu_width = (if empty { 260.0_f32 } else { 228.0 })
                    .min((ui.window_size().0 - 24.0).max(1.0));
                self.menu = ui
                    .dropdown_menu(&response)
                    .side(Side::Left)
                    .hover_open(!editor.selecting_text())
                    .metrics(menu_width, 7.0, 10.0, 34.0)
                    .children(|ui| {
                        action = menu(
                            ui,
                            document,
                            &anchor,
                            parent.as_ref(),
                            node,
                            empty,
                            &blocks,
                            selection,
                            content,
                            form,
                        );
                    })
                    .is_some()
                    && action.is_none();
            });
        });
        if self.menu != menu_was_open {
            ui.request_repaint();
        }
        if released {
            self.drag = None;
        }
        action
    }
}

type Selection = (SemanticAnchor, SemanticAnchor);

fn menu(
    ui: &mut Ui<'_>,
    document: &Document,
    anchor: &SemanticAnchor,
    parent: Option<&SemanticAnchor>,
    node: &Value,
    empty: bool,
    blocks: &Range<usize>,
    selection: Option<&Selection>,
    content: Content<'_>,
    form: &mut Option<Form>,
) -> Option<RichAction> {
    let index = anchor.block_index;
    let change = |operation| {
        block_edit(
            parent.cloned(),
            blocks.clone(),
            operation,
            selection.cloned(),
        )
    };
    if blocks.len() > 1
        && let Some(selection) = selection
    {
        for (label, icon, cut) in [
            ("剪切所选内容", IconName::Scissors, true),
            ("复制所选内容", IconName::Copy, false),
        ] {
            if ui.menu_item(label).icon(icon).clicked() {
                return match selection::clipboard::copy(
                    ui,
                    document,
                    &selection.0,
                    &selection.1,
                    content.path,
                ) {
                    Ok(true) if cut => Some(delete_selection(selection)),
                    Ok(_) => None,
                    Err(error) => Some(RichAction::Rejected(error)),
                };
            }
        }
        if ui
            .menu_item("删除所选内容")
            .icon(IconName::Trash)
            .danger_on_hover()
            .clicked()
        {
            return Some(delete_selection(selection));
        }
        for (label, icon, format) in [
            ("清除文字样式", IconName::Eraser, RichFormat::ClearText),
            ("还原为正文", IconName::Type, RichFormat::Paragraph),
        ] {
            if ui.menu_item(label).icon(icon).clicked() {
                return Some(Command::Format(format).action(selection.clone()));
            }
        }
        return None;
    }

    let text = document.rich_subtree_text_range(anchor);
    let in_block =
        |at: &SemanticAnchor| at.block_index == index && at.path.starts_with(&anchor.path);
    let current = selection.filter(|(a, b)| in_block(a) && in_block(b));
    if empty {
        let target = (anchor.clone(), anchor.clone());
        for (label, _, command) in &super::commands::COMMANDS[1..] {
            if ui.menu_item(label).clicked() {
                return Some(command.clone().action(target));
            }
        }
        return None;
    }

    let name = kind(node);
    if let Some(block) = document.block_slice().get(index) {
        let raw = document
            .source()
            .get(block.range.clone())
            .unwrap_or_default();
        let special = match (parent.is_none(), name) {
            (true, "image") => super::media::image_alignment_actions(ui, block, content.palette),
            (true, "imageCollection") => {
                super::media::collection_actions(ui, block, content.palette)
            }
            (true, "table") => {
                super::table::block_actions(ui, node, index, content.three_line_tables)
            }
            _ => None,
        };
        if special.is_some() {
            return special;
        }
        if matches!(name, "image" | "table") {
            let has_caption = node["attrs"]["captionContent"]
                .as_array()
                .is_some_and(|runs| !runs.is_empty())
                || !attr(node, "caption").is_empty();
            let label = match (name, has_caption) {
                ("image", true) => "编辑图注",
                ("image", false) => "添加图注",
                (_, true) => "编辑表注",
                (_, false) => "添加表注",
            };
            if ui.menu_item(label).icon(IconName::MessageSquare).clicked() {
                *form = if name == "image" {
                    Form::figure_caption(block, raw, anchor.path.clone())
                } else {
                    Form::caption(block, raw, anchor.path.clone())
                };
                if form.is_some() {
                    ui.open_dialog(FORM_DIALOG);
                }
                return None;
            }
        }
        if matches!(name, "image" | "imageCollection" | "table") && has_caption_styles(node) {
            let label = if name == "table" {
                "清除表注文字格式"
            } else {
                "清除图注文字格式"
            };
            if ui.menu_item(label).icon(IconName::Eraser).clicked() {
                return super::editing::rewrite_node(block, &anchor.path, clear_caption_styles);
            }
        }
        if matches!(name, "image" | "imageCollection" | "table") {
            ui.menu_separator();
        }
    }
    let prose = matches!(
        name,
        "paragraph"
            | "heading"
            | "blockquote"
            | "orderedList"
            | "bulletList"
            | "taskList"
            | "listItem"
            | "taskItem"
    );
    let inline = matches!(name, "paragraph" | "heading");
    if let Some(target) = &text
        && prose
    {
        let palette = content.palette;
        use super::toolbar::{FILLS, INKS, swatches, toolbar_button, toolbar_icon};
        if let Some(action) = ui.row().gap(1).children(|ui| {
            for level in 1..=6 {
                let active = node["attrs"]["level"].as_u64() == Some(level as u64);
                let label = format!("标题 {level}");
                if toolbar_button(ui, palette, &format!("H{level}"), active)
                    .aria_label(&label)
                    .tooltip(&label)
                    .w(31)
                    .clicked()
                {
                    return Some(
                        Command::Format(RichFormat::Heading(level)).action(target.clone()),
                    );
                }
            }
            None
        }) {
            return Some(action);
        }
        if let Some(action) = ui.row().items_center().gap(1).children(|ui| {
            if toolbar_icon(
                ui,
                palette,
                IconName::List,
                "无序列表",
                name == "bulletList",
                false,
            )
            .clicked()
            {
                return Some(Command::Bullet.action(target.clone()));
            }
            if let Some(action) =
                super::numbering::numbering_control(ui, document, Some(target.clone()), palette)
            {
                return Some(action);
            }
            if toolbar_icon(
                ui,
                palette,
                IconName::SquareCheck,
                "待办列表",
                name == "taskList",
                false,
            )
            .clicked()
            {
                return Some(Command::Task.action(target.clone()));
            }
            let (from, to) = current.unwrap_or(target);
            let quote_code = if name == "blockquote" {
                let depth = anchor.path.len();
                from.path
                    .get(depth)
                    .copied()
                    .filter(|slot| current.is_none() || to.path.get(depth) == Some(slot))
                    .and_then(|slot| {
                        let child = children(node).get(slot)?;
                        matches!(kind(child), "paragraph" | "heading" | "codeBlock")
                            .then_some((slot, kind(child) == "codeBlock"))
                    })
            } else {
                None
            };
            if toolbar_icon(
                ui,
                palette,
                IconName::Braces,
                "代码块",
                quote_code.is_some_and(|(_, active)| active),
                !inline && quote_code.is_none(),
            )
            .clicked()
            {
                return Some(if let Some((slot, _)) = quote_code {
                    block_edit(
                        Some(anchor.clone()),
                        slot..slot + 1,
                        BlockEdit::ToggleCode,
                        None,
                    )
                } else {
                    change(BlockEdit::ToggleCode)
                });
            }
            let quote = ui.stack().w(27).h(27).children(|ui| {
                let button = toolbar_button(ui, palette, "", name == "blockquote")
                    .w(27)
                    .aria_label("引用")
                    .tooltip("引用")
                    .disabled(!(inline || name == "blockquote"))
                    .response();
                let color = if name == "blockquote" {
                    palette.accent
                } else {
                    palette.muted
                };
                ui.canvas(27.0, 27.0).decorative().paint(|p| {
                    super::containers::quote_symbol(p, 6.5, 6.5, color);
                });
                button
            });
            if quote.clicked() {
                return Some(change(BlockEdit::ToggleQuote));
            }
            if toolbar_icon(ui, palette, IconName::Callout, "设为提示块", false, false).clicked()
            {
                if parent.is_none() {
                    return Some(RichAction::WrapBlockInCallout(index));
                }
            }
            if toolbar_icon(ui, palette, IconName::Link, "链接", false, false).clicked() {
                return Some(
                    Command::Insert(InsertKind::Link).action(current.unwrap_or(target).clone()),
                );
            }
            None
        }) {
            return Some(action);
        }
        ui.menu_separator();
        if let Some(action) = ui.row().items_center().gap(2).children(|ui| {
            let align = toolbar_icon(ui, palette, IconName::AlignLeft, "段落对齐", false, false);
            if let Some(Some(value)) = ui.dropdown_menu(&align).side(Side::Right).children(|ui| {
                [
                    ("左对齐", IconName::AlignLeft, TextAlignment::Left),
                    ("居中", IconName::AlignCenter, TextAlignment::Center),
                    ("右对齐", IconName::AlignRight, TextAlignment::Right),
                    ("两端对齐", IconName::AlignJustify, TextAlignment::Justify),
                ]
                .into_iter()
                .find_map(|(label, icon, value)| {
                    ui.menu_item(label).icon(icon).clicked().then_some(value)
                })
            }) {
                return Some(Command::Format(RichFormat::Alignment(value)).action(target.clone()));
            }
            let colors = toolbar_icon(ui, palette, IconName::Palette, "块颜色", false, false);
            ui.popover(&colors)
                .side(Side::Right)
                .children(|ui| {
                    ui.column().w(278.0).gap(6).children(|ui| {
                        let ink =
                            swatches(ui, "文字颜色", "默认", &INKS).map(|rgb| BlockEdit::Color {
                                background: false,
                                rgb,
                            });
                        let fill =
                            swatches(ui, "块背景", "透明", &FILLS).map(|rgb| BlockEdit::Color {
                                background: true,
                                rgb,
                            });
                        ink.or(fill)
                    })
                })
                .flatten()
                .map(change)
        }) {
            return Some(action);
        }
        ui.menu_separator();
    }
    if prose || matches!(name, "disclosure" | "githubAlert" | "table") {
        if ui
            .menu_item("清除文字样式")
            .icon(IconName::Eraser)
            .clicked()
        {
            return Some(current.map_or_else(
                || change(BlockEdit::ClearText),
                |selection| Command::Format(RichFormat::ClearText).action(selection.clone()),
            ));
        }
    }
    if prose || matches!(name, "codeBlock" | "disclosure" | "githubAlert") {
        if ui.menu_item("还原为正文").icon(IconName::Type).clicked() {
            return Some(current.map_or_else(
                || change(BlockEdit::RestoreParagraph),
                |selection| Command::Format(RichFormat::Paragraph).action(selection.clone()),
            ));
        }
    }
    if name == "blockquote" && ui.menu_item("转为折叠块").icon(IconName::Details).clicked() {
        use noteboard_document::{ContainerEdit, ContainerKind};
        return Some(RichAction::Container {
            index,
            path: anchor.path.clone(),
            expected: ContainerKind::Quote,
            operation: ContainerEdit::Convert(ContainerKind::Disclosure),
        });
    }
    let supports_annotation = prose
        || matches!(
            name,
            "table" | "image" | "imageCollection" | "disclosure" | "githubAlert" | "mathBlock"
        );
    if supports_annotation {
        let annotation = attr(node, "annotationId");
        let label = if annotation.is_empty() {
            "添加说明"
        } else {
            "编辑说明"
        };
        if ui
            .menu_item(label)
            .icon(if annotation.is_empty() {
                IconName::Help
            } else {
                IconName::MessageSquare
            })
            .clicked()
        {
            return Some(RichAction::OpenAnnotation(if annotation.is_empty() {
                AnnotationTarget::Selection(anchor.clone(), anchor.clone())
            } else {
                AnnotationTarget::Existing(annotation.to_owned())
            }));
        }
    }
    if ui.menu_item("添加书签").icon(IconName::Bookmark).clicked() {
        return Some(RichAction::BookmarkBlock(anchor.clone()));
    }
    if supports_annotation {
        let label = if node["attrs"]["concealed"].as_bool() == Some(true) {
            "取消模糊"
        } else {
            "模糊内容"
        };
        if ui.menu_item(label).icon(IconName::EyeOff).clicked() {
            return Some(change(BlockEdit::Conceal));
        }
    }
    ui.menu_separator();
    for (label, icon, cut) in [
        ("剪切内容块", IconName::Scissors, true),
        ("复制内容块", IconName::Copy, false),
    ] {
        if ui.menu_item(label).icon(icon).clicked() {
            let copied = match parent {
                Some(parent) => document.rich_child_copy(parent, blocks.start),
                None => document.rich_block_copy(index),
            };
            return match copied
                .map_err(|error| error.to_string())
                .and_then(|(text, nodes)| {
                    selection::clipboard::write(ui, text, &nodes, content.path)
                }) {
                Ok(()) => cut.then(|| change(BlockEdit::Delete)),
                Err(error) => Some(RichAction::Rejected(error)),
            };
        }
    }
    if ui
        .menu_item("删除内容块")
        .icon(IconName::Trash)
        .danger_on_hover()
        .clicked()
    {
        return Some(change(BlockEdit::Delete));
    }
    ui.menu_separator();
    let label = if matches!(name, "listItem" | "taskItem") {
        "在下方插入列表项"
    } else {
        "在下方插入段落"
    };
    if ui.menu_item(label).icon(IconName::Plus).clicked() {
        return Some(if parent.is_some() {
            change(BlockEdit::InsertBelow)
        } else {
            RichAction::InsertBelow(anchor.clone())
        });
    }
    None
}

fn has_caption_styles(node: &Value) -> bool {
    match kind(node) {
        "image" | "table" => caption_runs_have_styles(&node["attrs"]["captionContent"]),
        "imageCollection" | "imageSlot" => children(node).iter().any(has_caption_styles),
        "paragraph" => caption_runs_have_styles(&node["content"]),
        _ => false,
    }
}

fn caption_runs_have_styles(runs: &Value) -> bool {
    runs.as_array().into_iter().flatten().any(|run| {
        run["marks"]
            .as_array()
            .is_some_and(|marks| marks.iter().any(RichFormat::is_text_style_mark))
    })
}

fn clear_caption_styles(node: &mut Value) {
    let runs = match kind(node) {
        "image" | "table" => node
            .get_mut("attrs")
            .and_then(|attrs| attrs.get_mut("captionContent")),
        "paragraph" => node.get_mut("content"),
        "imageCollection" | "imageSlot" => {
            if let Some(children) = node.get_mut("content").and_then(Value::as_array_mut) {
                for child in children {
                    clear_caption_styles(child);
                }
            }
            return;
        }
        _ => return,
    };
    for run in runs.and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(marks) = run
            .get_mut("marks")
            .and_then(Value::as_array_mut)
            .filter(|marks| marks.iter().any(RichFormat::is_text_style_mark))
        {
            RichFormat::ClearText.apply_text_marks(marks, false);
            if marks.is_empty()
                && let Some(run) = run.as_object_mut()
            {
                run.remove("marks");
            }
        }
    }
}

fn address(block_index: usize, path: Vec<usize>) -> SemanticAnchor {
    SemanticAnchor {
        block_index,
        path,
        byte_in_value: 0,
    }
}

fn block_edit(
    parent: Option<SemanticAnchor>,
    range: Range<usize>,
    operation: BlockEdit,
    selection: Option<Selection>,
) -> RichAction {
    match parent {
        Some(parent) => RichAction::NestedBlockEdit {
            parent,
            range,
            operation,
            selection,
        },
        None => RichAction::BlockEdit { range, operation },
    }
}

fn siblings<'a>(
    top: &'a [(usize, Rect)],
    nested: &'a [(SemanticAnchor, Rect)],
    parent: Option<&'a SemanticAnchor>,
) -> impl Iterator<Item = (usize, Rect)> + 'a {
    top.iter()
        .copied()
        .filter(move |_| parent.is_none())
        .chain(nested.iter().filter_map(move |(child, rect)| {
            let parent = parent?;
            let (&slot, path) = child.path.split_last()?;
            (child.block_index == parent.block_index && path == parent.path)
                .then_some((slot, *rect))
        }))
}

fn delete_selection((from, to): &Selection) -> RichAction {
    RichAction::ReplaceSelection {
        from: from.clone(),
        to: to.clone(),
        text: String::new(),
    }
}

fn handle_icon(node: &Value, empty: bool, batch: bool) -> (Option<IconName>, Option<u64>) {
    if empty {
        return (None, None);
    }
    (
        Some(if batch {
            IconName::List
        } else {
            match kind(node) {
                "heading" => return (None, Some(node["attrs"]["level"].as_u64().unwrap_or(1))),
                "blockquote" => IconName::Quote,
                "githubAlert" => IconName::Callout,
                "image" | "imageCollection" => IconName::Image,
                "table" => IconName::Table,
                "codeBlock" => IconName::Code,
                "mathBlock" => IconName::Sigma,
                "orderedList" => IconName::ListOrdered,
                "bulletList" | "listItem" => IconName::List,
                "taskList" | "taskItem" => IconName::SquareCheck,
                "disclosure" => IconName::ChevronDown,
                "horizontalRule" => IconName::Minus,
                _ => IconName::Type,
            }
        }),
        None,
    )
}

fn handle_rect(block: Rect, viewport: Rect) -> Rect {
    let right = block.x - HANDLE_GAP;
    let x = (right - HANDLE_WIDTH).max(viewport.x);
    Rect::new(
        x,
        block.y.max(viewport.y),
        (right - x).max(0.0),
        HANDLE_HEIGHT,
    )
    .intersect(viewport)
}

fn drop_target(
    mounted: impl Iterator<Item = (usize, Rect)>,
    source: &Range<usize>,
    viewport: Rect,
    (x, y): (f32, f32),
    nested: bool,
) -> Option<(usize, bool, Rect)> {
    if viewport.h < 2.0 || !viewport.contains(x, y) {
        return None;
    }
    let (index, bounds) = mounted
        .filter(|(_, rect)| viewport.intersect(*rect).h > 0.0)
        .filter(|(_, rect)| {
            !nested
                || Rect::new(
                    rect.x - HANDLE_WIDTH - HANDLE_GAP,
                    rect.y - 8.0,
                    rect.w + HANDLE_WIDTH + HANDLE_GAP,
                    rect.h + 16.0,
                )
                .contains(x, y)
        })
        .min_by(|(_, a), (_, b)| {
            let distance = |rect: &Rect| (y - y.clamp(rect.y, rect.y + rect.h)).abs();
            distance(a).total_cmp(&distance(b))
        })?;
    let after = y >= bounds.y + bounds.h / 2.0;
    let boundary = index + usize::from(after);
    if (source.start..=source.end).contains(&boundary) {
        return None;
    }
    let edge = (bounds.y + if after { bounds.h } else { 0.0 })
        .clamp(viewport.y, viewport.y + viewport.h - 2.0);
    Some((index, after, Rect::new(bounds.x, edge, bounds.w, 2.0)))
}

fn range_feedback(
    ui: &mut Ui<'_>,
    mounted: impl Iterator<Item = (usize, Rect)>,
    source: &Range<usize>,
    viewport: Rect,
    palette: Palette,
    dragging: bool,
) {
    let mut rects = mounted
        .filter(|(index, _)| source.contains(index))
        .map(|(_, rect)| rect);
    if let Some(first) = rects.next() {
        let last = rects.last().unwrap_or(first);
        let left = first.x.min(last.x) - 2.0;
        let right = (first.x + first.w).max(last.x + last.w) + 2.0;
        let rect = viewport.intersect(Rect::new(
            left,
            first.y - 2.0,
            right - left,
            last.y + last.h - first.y + 4.0,
        ));
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let fill = if dragging {
            palette.paper.alpha(0.48)
        } else {
            palette.accent.alpha(0.08)
        };
        let border = palette.accent.alpha(if dragging { 0.45 } else { 0.22 });
        ui.decorative_overlay(
            Place::At(rect.x, rect.y),
            Style::column()
                .w(rect.w)
                .h(rect.h)
                .bg(fill)
                .border(1, border)
                .rounded(6),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        palette::ThemeName,
        rich::{Presentation, RichView},
    };
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    struct Panel {
        view: RichView,
        document: Document,
        action: Option<RichAction>,
    }

    impl App for Panel {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let action = self.view.show(
                ui,
                &self.document,
                self.document.revision(),
                0,
                0,
                ThemeName::ChenGuang.palette(),
                410.0,
                None,
            );
            if let Some(action) = action
                && !matches!(action, RichAction::MoveSelection(_))
            {
                self.action = Some(action);
            }
        }
    }

    fn bounds(context: &Context, label: &str) -> Vec<Rect> {
        context
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, node)| node.label() == Some(label))
            .filter_map(|(_, node)| node.bounds())
            .map(|rect| {
                Rect::new(
                    rect.x0 as f32,
                    rect.y0 as f32,
                    rect.width() as f32,
                    rect.height() as f32,
                )
            })
            .collect()
    }

    #[test]
    fn body_gutter_opens_the_menu_and_drags_a_complete_block() {
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        view.configure(Presentation::new(&settings));
        let mut app = Panel {
            view,
            document: Document::open(Format::Markdown, "第一段\n\n第二段\n\n第三段"),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        let frames = |context: &mut Context, target: &mut Offscreen, app: &mut Panel| {
            for _ in 0..3 {
                context.frame(target, app);
            }
        };
        frames(&mut context, &mut target, &mut app);
        let mut rows = bounds(&context, "正文段落");
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(rows.len(), 3);
        let first = rows[0];
        context.input.pointer = Some((first.x + 5.0, first.y + first.h * 0.5));
        frames(&mut context, &mut target, &mut app);
        let handle = bounds(&context, "内容块操作")[0];
        assert!(handle.x + handle.w <= first.x);
        let handle_center = (handle.x + handle.w * 0.5, handle.y + handle.h * 0.5);
        context.input.pointer = Some(handle_center);
        let hover_at = std::time::Instant::now();
        context.input.time = Some(hover_at);
        context.frame(&mut target, &mut app);
        context.input.time = Some(hover_at + std::time::Duration::from_millis(190));
        context.frame(&mut target, &mut app);
        assert_eq!(bounds(&context, "删除内容块").len(), 1);
        context.input.time = None;
        context.input.down = true;
        context.input.pressed = true;
        context.frame(&mut target, &mut app);
        context.input.down = false;
        context.input.released = true;
        frames(&mut context, &mut target, &mut app);
        assert_eq!(bounds(&context, "删除内容块").len(), 1);
        context.input.pointer = None;
        context.frame(&mut target, &mut app);
        assert_eq!(bounds(&context, "删除内容块").len(), 1);
        context.input.pointer = Some(handle_center);
        context.input.keys.push(Key::Escape);
        frames(&mut context, &mut target, &mut app);
        assert!(bounds(&context, "删除内容块").is_empty());
        assert!(app.action.is_none());

        context.input.down = true;
        context.input.pressed = true;
        context.frame(&mut target, &mut app);
        let last = rows[2];
        context.input.pointer = Some((last.x + 10.0, last.y + last.h * 0.8));
        context.frame(&mut target, &mut app);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut app);
        let Some(RichAction::BlockEdit {
            range,
            operation: BlockEdit::Move { target, after },
        }) = app.action.take()
        else {
            panic!("the gutter drag must dispatch a block move");
        };
        assert_eq!((range.clone(), target, after), (0..1, 2, true));
        app.document
            .edit_rich_blocks(range, BlockEdit::Move { target, after })
            .unwrap();
        assert_eq!(app.document.block_slice()[2].text, "第一段");
    }

    #[test]
    fn carousel_block_menu_matches_released_geometry_and_leaves_pagination_clickable() {
        use noteboard_document::authored_block;
        use serde_json::json;

        let slot = |caption: &str| {
            json!({"type":"imageSlot","content":[
                {"type":"image","attrs":{"src":"missing-fixture.png","alt":caption}},
                {"type":"paragraph","content":[{"type":"text","text":caption}]}
            ]})
        };
        let source = authored_block(&json!({"type":"imageCollection",
            "attrs":{"layout":"carousel","width":"50%"},
            "content":[slot("第一页图注"), slot("第二页图注")]
        }));
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        view.configure(Presentation::new(&settings));
        let mut app = Panel {
            view,
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        let frames = |context: &mut Context, target: &mut Offscreen, app: &mut Panel| {
            for _ in 0..4 {
                context.frame(target, app);
            }
        };
        let click = |context: &mut Context, target: &mut Offscreen, app: &mut Panel, rect: Rect| {
            context.input.pointer = Some((rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
            context.input.pressed = true;
            context.input.down = true;
            context.frame(target, app);
            context.input.down = false;
            context.input.released = true;
            frames(context, target, app);
        };
        frames(&mut context, &mut target, &mut app);
        let (_, body) = app.view.block_controls.mounted[0];
        let fill_pixels = |target: &Offscreen| {
            let image = target.snapshot();
            let x = (body.x + body.w - 20.0) as usize;
            let far_end = (body.y + body.h - 10.0).min(image.height as f32 - 10.0);
            [body.y + 15.0, (body.y + far_end) * 0.5, far_end]
                .map(|y| image.pixels[y as usize * image.width as usize + x] & 0xffffff)
        };
        let before = fill_pixels(&target);
        context.input.pointer = Some((body.x + 5.0, body.y + 10.0));
        frames(&mut context, &mut target, &mut app);
        let handle = bounds(&context, "内容块操作")[0];
        click(&mut context, &mut target, &mut app, handle);
        let after = fill_pixels(&target);
        for (before, after) in before.into_iter().zip(after) {
            assert_ne!(after, before, "feedback covers the whole carousel row");
            assert!(
                (after & 0xff) > (after >> 16),
                "feedback uses the accent tint"
            );
        }
        let menu_width = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.role() == cpui::accesskit::Role::Menu)
            .and_then(|(_, node)| node.bounds())
            .unwrap()
            .width();
        assert!((menu_width - 228.0).abs() < 1.0, "menu width {menu_width}");

        let delete = bounds(&context, "删除内容块")[0];
        assert!((delete.h - 34.0).abs() < 1.0, "row height {}", delete.h);
        let red_pixels = |target: &Offscreen| {
            let image = target.snapshot();
            let (x0, x1) = (delete.x as usize, (delete.x + delete.w) as usize);
            let (y0, y1) = (delete.y as usize, (delete.y + delete.h) as usize);
            image
                .pixels
                .chunks_exact(image.width as usize)
                .skip(y0)
                .take(y1 - y0)
                .flat_map(|line| &line[x0..x1])
                .filter(|pixel| {
                    let [_, r, g, b] = pixel.to_be_bytes();
                    r > 140 && r > g.saturating_add(30) && r > b.saturating_add(30)
                })
                .count()
        };
        assert_eq!(red_pixels(&target), 0);
        context.input.pointer = Some((delete.x + delete.w * 0.5, delete.y + delete.h * 0.5));
        frames(&mut context, &mut target, &mut app);
        assert!(red_pixels(&target) > 0);

        let next = bounds(&context, "下一张图片")[0];
        let now = Instant::now();
        context.input.time = Some(now);
        click(&mut context, &mut target, &mut app, next);
        context.input.time = Some(now + Duration::from_millis(500));
        frames(&mut context, &mut target, &mut app);
        assert!(context.accessibility().nodes.iter().any(|(_, node)| {
            node.value() == Some("第二页图注") || node.label() == Some("第二页图注")
        }));
        assert!(bounds(&context, "删除内容块").is_empty());
        assert!(app.action.is_none());
        assert_eq!(app.document.source(), source);
    }

    #[test]
    fn selection_toolbar_routes_restore_to_the_reversed_text_range() {
        let document = Document::open(Format::Markdown, "# 选中文字");
        let (start, end) = document.rich_block_text_range(0).unwrap();
        let mut view = RichView::new();
        view.restore_selection(document.revision(), (end.clone(), start.clone()));
        let mut app = Panel {
            view,
            document,
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut app);
        }
        for label in [
            "行内代码",
            "应用文字颜色与高亮",
            "对齐与缩进",
            "添加说明",
            "模糊内容",
        ] {
            assert_eq!(bounds(&context, label).len(), 1, "{label}");
        }
        for label in ["清除与还原选项", "还原为正文"] {
            let button = bounds(&context, label)[0];
            context.input.pointer = Some((button.x + button.w * 0.5, button.y + button.h * 0.5));
            context.input.down = true;
            context.input.pressed = true;
            context.frame(&mut target, &mut app);
            context.input.down = false;
            context.input.released = true;
            context.frame(&mut target, &mut app);
            context.frame(&mut target, &mut app);
        }
        let Some(RichAction::FormatSelection {
            from,
            to,
            format: RichFormat::Paragraph,
        }) = app.action
        else {
            panic!("restore should dispatch a paragraph conversion");
        };
        assert_eq!((from, to), (end, start));
    }

    #[test]
    fn list_item_gutter_drags_between_siblings_without_losing_task_state() {
        let document = Document::open(Format::Markdown, "- [x] 已经完成\n- [ ] 接着完成");
        let mut view = RichView::new();
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        view.configure(Presentation::new(&settings));
        let mut app = Panel {
            view,
            document,
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut app);
        }
        let mut rows = bounds(&context, "正文段落");
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        let first = rows[0];
        context.input.pointer = Some((first.x + 6.0, first.y + first.h * 0.5));
        for _ in 0..3 {
            context.frame(&mut target, &mut app);
        }
        let handle = bounds(&context, "编辑列表项")[0];
        context.input.pointer = Some((handle.x + handle.w * 0.5, handle.y + handle.h * 0.5));
        context.input.down = true;
        context.input.pressed = true;
        context.frame(&mut target, &mut app);
        let last = rows[1];
        context.input.pointer = Some((last.x + 10.0, last.y + last.h * 0.8));
        context.frame(&mut target, &mut app);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut app);
        let Some(RichAction::NestedBlockEdit {
            parent,
            range,
            operation,
            selection,
        }) = app.action.take()
        else {
            panic!("the list item gutter must dispatch a sibling move");
        };
        let source = app.document.source().to_owned();
        app.document
            .edit_rich_children(&parent, range, operation, selection.as_ref())
            .unwrap();
        let list = app.document.rich_subtree_node(&parent).unwrap();
        assert_eq!(children(list)[0]["attrs"]["checked"].as_bool(), Some(false));
        assert_eq!(children(list)[1]["attrs"]["checked"].as_bool(), Some(true));
        assert!(app.document.undo());
        assert_eq!(app.document.source(), source);
    }

    #[test]
    fn figure_menu_clears_only_caption_styles_and_preserves_notes_through_undo() {
        use noteboard_document::authored_block;
        use serde_json::json;

        let id = "nb-caption-test";
        let notes = json!({"type":"annotationStore","content":[
            {"type":"annotationBody","attrs":{"id":id},"content":[
                {"type":"paragraph","content":[{"type":"text","text":"补充说明"}]}
            ]}
        ]});
        let runs = json!([
            {"type":"text","text":"带链接的图注","marks":[
                {"type":"italic"},{"type":"link","attrs":{"href":"chapter.nb"}}
            ]},
            {"type":"hardBreak"},
            {"type":"text","text":"第二行","marks":[{"type":"bold"}]}
        ]);
        let cleaned = json!([
            {"type":"text","text":"带链接的图注","marks":[
                {"type":"link","attrs":{"href":"chapter.nb"}}
            ]},
            {"type":"hardBreak"},
            {"type":"text","text":"第二行"}
        ]);
        let slot_text = json!({"type":"text","text":"宫格图注","marks":[
            {"type":"underline"},{"type":"annotationReference","attrs":{"id":id}}
        ]});
        let image = json!({"type":"image","attrs":{
            "src":"missing-fixture.png","alt":"替代文本","caption":"带链接的图注\n第二行",
            "captionContent":runs,"annotationId":id
        }});
        let collection = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2,"annotationId":id},"content":[
            {"type":"imageSlot","content":[
                {"type":"image","attrs":{"src":"missing-fixture.png","alt":"第一张"}},
                {"type":"paragraph","content":[slot_text]}
            ]},
            {"type":"imageSlot","content":[image.clone()]}
        ]});
        let table = json!({"type":"table","attrs":{
            "caption":"带链接的图注\n第二行","captionContent":runs,"annotationId":id
        },"content":[
            {"type":"tableRow","content":[{"type":"tableHeader","content":[
                {"type":"paragraph","content":[{"type":"text","text":"标题"}]}
            ]}]},
            {"type":"tableRow","content":[{"type":"tableCell","content":[
                {"type":"paragraph","content":[{"type":"text","text":"单元格","marks":[{"type":"bold"}]}]}
            ]}]}
        ]});
        for input in [image, collection, table] {
            let name = kind(&input);
            let source = format!("{}\n\n{}", authored_block(&input), authored_block(&notes));
            let document = Document::open(Format::Markdown, &source);
            let block = document
                .block_slice()
                .iter()
                .find(|block| block.node.as_ref().is_some_and(|node| kind(node) == name))
                .expect(name);
            let original = block.node.clone().unwrap();
            let original_note = document.rich_annotation(id).cloned().expect("source note");
            let mut view = RichView::new();
            let mut settings = noteboard_settings::Settings::default();
            settings.editor.enable_block_handle = true;
            view.configure(Presentation::new(&settings));
            let mut app = Panel {
                view,
                document,
                action: None,
            };
            let mut context = Context::new(ThemeName::ChenGuang.theme());
            let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
            for _ in 0..4 {
                context.frame(&mut target, &mut app);
            }
            let (_, body) = app.view.block_controls.mounted[0];
            context.input.pointer = Some((body.x + 5.0, body.y + 5.0));
            for _ in 0..3 {
                context.frame(&mut target, &mut app);
            }
            let label = if name == "table" {
                "清除表注文字格式"
            } else {
                "清除图注文字格式"
            };
            for label in ["内容块操作", label] {
                let rect = bounds(&context, label).first().copied().expect(label);
                context.input.pointer = Some((rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
                context.input.down = true;
                context.input.pressed = true;
                context.frame(&mut target, &mut app);
                context.input.down = false;
                context.input.released = true;
                for _ in 0..2 {
                    context.frame(&mut target, &mut app);
                }
            }
            let Some(RichAction::RewriteBlock {
                range,
                expected,
                replacement,
            }) = app.action.take()
            else {
                panic!("{name} caption menu must dispatch a semantic rewrite");
            };
            app.document
                .rewrite_rich_block(range, &expected, replacement)
                .unwrap();
            let result = app
                .document
                .block_slice()
                .iter()
                .filter_map(|block| block.node.as_ref())
                .find(|node| kind(node) == name)
                .unwrap();
            assert!(!has_caption_styles(result), "{name}");
            assert_eq!(
                result["attrs"]["annotationId"],
                original["attrs"]["annotationId"]
            );
            assert_eq!(
                app.document.rich_annotation(id),
                Some(&original_note),
                "{name}"
            );
            if name == "imageCollection" {
                assert_eq!(
                    result["content"][0]["content"][1]["content"][0],
                    json!({
                        "type":"text","text":"宫格图注",
                        "marks":[{"type":"annotationReference","attrs":{"id":id}}]
                    })
                );
                assert_eq!(
                    result["content"][1]["content"][0]["attrs"]["captionContent"],
                    cleaned
                );
            } else {
                assert_eq!(result["attrs"]["caption"], original["attrs"]["caption"]);
                assert_eq!(result["attrs"]["captionContent"], cleaned);
                assert_eq!(children(result), children(&original));
            }
            assert!(app.document.undo());
            assert_eq!(app.document.source(), source);
            assert!(!app.document.undo());
        }
    }
}
