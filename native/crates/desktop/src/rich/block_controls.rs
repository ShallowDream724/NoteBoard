use std::{
    ops::Range,
    time::{Duration, Instant},
};

use cpui::{CursorIcon, IconName, Key, Place, Rect, Side, Ui};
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
    target: Option<usize>,
    left_at: Option<Instant>,
    menu: bool,
    drag: Option<Drag>,
}

struct Drag {
    blocks: Range<usize>,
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
                let drop = pointer
                    .and_then(|point| drop_target(&self.mounted, &drag.blocks, viewport, point));
                if down || released {
                    range_feedback(ui, &self.mounted, &drag.blocks, viewport, palette);
                    if let Some((_, _, indicator)) = drop {
                        paint(ui, indicator, palette.accent, false);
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
                        .map(|(target, after, _)| RichAction::BlockEdit {
                            range: drag.blocks,
                            operation: BlockEdit::Move { target, after },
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
                self.mounted
                    .iter()
                    .find(|(_, rect)| {
                        let gutter = handle_rect(*rect, viewport);
                        rect.contains(x, y)
                            || Rect::new(gutter.x, gutter.y, gutter.w + HANDLE_GAP, gutter.h)
                                .contains(x, y)
                    })
                    .map(|&(index, _)| index)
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
        let Some(index) = self.target else {
            return None;
        };
        let selection = editor.selection().filter(|(a, b)| a != b);
        let selected = selection.map(|(a, b)| document.rich_block_span(a, b));
        let blocks = selected
            .filter(|span| span.len() > 1 && span.contains(&index))
            .unwrap_or(index..index + 1);
        let index = blocks.start;
        let Some((_, bounds)) = self.mounted.iter().find(|&&(i, _)| i == index) else {
            self.reset();
            return None;
        };
        let bounds = *bounds;
        if viewport.intersect(bounds).h <= 0.0 {
            self.reset();
            return None;
        }
        static EMPTY_PARAGRAPH: std::sync::LazyLock<Value> =
            std::sync::LazyLock::new(|| serde_json::json!({"type":"paragraph"}));
        let node = if document.block_slice().is_empty() {
            &EMPTY_PARAGRAPH
        } else {
            document.block_slice().get(index)?.node.as_ref()?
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
            range_feedback(ui, &self.mounted, &blocks, viewport, palette);
        }
        let mut action = None;
        ui.key(("block-control", index), |ui| {
            ui.overlay(Place::At(rect.x, rect.y)).children(|ui| {
                let (icon, heading) = handle_icon(node, empty, blocks.len() > 1);
                let label = if empty {
                    "添加内容"
                } else if kind(node) == "blockquote" {
                    "编辑引用块"
                } else {
                    "内容块操作"
                };
                let heading = heading.map(|level| format!("H{level}"));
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
                    Some(icon) => button.icon(icon).icon_end(IconName::GripVertical),
                    None if empty => button.icon(IconName::Plus).icon_only(),
                    None => button.icon_end(IconName::GripVertical),
                };
                let response = button.response();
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
                        origin,
                        moving: false,
                    });
                }
                self.menu = ui
                    .dropdown_menu(&response)
                    .side(Side::Left)
                    .hover_open(!editor.selecting_text())
                    .children(|ui| {
                        action = menu(
                            ui, document, index, node, empty, &blocks, selection, content, form,
                        );
                    })
                    .is_some()
                    && action.is_none();
            });
        });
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
    index: usize,
    node: &Value,
    empty: bool,
    blocks: &Range<usize>,
    selection: Option<&Selection>,
    content: Content<'_>,
    form: &mut Option<Form>,
) -> Option<RichAction> {
    let change = |operation| RichAction::BlockEdit {
        range: blocks.clone(),
        operation,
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
            .danger()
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

    let anchor = SemanticAnchor {
        block_index: index,
        path: vec![],
        byte_in_value: 0,
    };
    let text = document.rich_block_text_range(index);
    let current = selection.filter(|(a, b)| a.block_index == index && b.block_index == index);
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
        let special = match name {
            "image" => super::media::image_alignment_actions(ui, block, raw, content.palette),
            "imageCollection" => super::media::collection_actions(ui, block, raw, content.palette),
            "table" => super::table::block_actions(ui, node, index, content.three_line_tables),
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
                    Form::figure_caption(block, raw, vec![])
                } else {
                    Form::caption(block, raw, vec![])
                };
                if form.is_some() {
                    ui.open_dialog(FORM_DIALOG);
                }
                return None;
            }
        }
        if matches!(name, "image" | "imageCollection" | "table") {
            ui.menu_separator();
        }
    }
    let prose = matches!(
        name,
        "paragraph" | "heading" | "blockquote" | "orderedList" | "bulletList" | "taskList"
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
            if toolbar_icon(ui, palette, IconName::Braces, "代码块", false, !inline).clicked() {
                return Some(change(BlockEdit::ToggleCode));
            }
            if toolbar_icon(
                ui,
                palette,
                IconName::Quote,
                "引用",
                name == "blockquote",
                !(inline || name == "blockquote"),
            )
            .clicked()
            {
                return Some(change(BlockEdit::ToggleQuote));
            }
            if toolbar_icon(ui, palette, IconName::Callout, "设为提示块", false, false).clicked()
            {
                return Some(RichAction::WrapBlockInCallout(index));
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
            path: vec![],
            expected: ContainerKind::Quote,
            operation: ContainerEdit::Convert(ContainerKind::Disclosure),
        });
    }
    if ui.menu_item("添加书签").icon(IconName::Bookmark).clicked() {
        return Some(RichAction::BookmarkBlock(index));
    }
    if prose
        || matches!(
            name,
            "table" | "image" | "imageCollection" | "disclosure" | "githubAlert" | "mathBlock"
        )
    {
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
            return match document
                .rich_block_copy(index)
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
        .danger()
        .clicked()
    {
        return Some(change(BlockEdit::Delete));
    }
    ui.menu_separator();
    if ui
        .menu_item("在下方插入段落")
        .icon(IconName::Plus)
        .clicked()
    {
        return Some(RichAction::InsertBelow(anchor));
    }
    None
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
                "blockquote" | "githubAlert" => IconName::Quote,
                "image" | "imageCollection" => IconName::Image,
                "table" => IconName::Table,
                "codeBlock" => IconName::Code,
                "mathBlock" => IconName::Sigma,
                "orderedList" => IconName::ListOrdered,
                "bulletList" => IconName::List,
                "taskList" => IconName::SquareCheck,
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
    mounted: &[(usize, Rect)],
    source: &Range<usize>,
    viewport: Rect,
    (x, y): (f32, f32),
) -> Option<(usize, bool, Rect)> {
    if viewport.h < 2.0 || !viewport.contains(x, y) {
        return None;
    }
    let &(index, bounds) = mounted
        .iter()
        .filter(|(_, rect)| viewport.intersect(*rect).h > 0.0)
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
    mounted: &[(usize, Rect)],
    source: &Range<usize>,
    viewport: Rect,
    palette: Palette,
) {
    let mut rects = mounted
        .iter()
        .filter(|(index, _)| source.contains(index))
        .map(|(_, rect)| *rect);
    if let Some(first) = rects.next() {
        let last = rects.last().unwrap_or(first);
        let rect = viewport.intersect(Rect::new(
            first.x,
            first.y,
            first.w,
            last.y + last.h - first.y,
        ));
        paint(ui, rect, palette.accent.alpha(0.48), true);
    }
}

fn paint(ui: &mut Ui<'_>, rect: Rect, color: cpui::Color, outline: bool) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    ui.overlay(Place::At(rect.x, rect.y)).children(|ui| {
        ui.canvas(rect.w, rect.h).paint(move |paint| {
            paint.rect(
                Rect::new(0.0, 0.0, rect.w, if outline { 1.0 } else { rect.h }),
                color,
            );
            if outline {
                paint.rect(Rect::new(0.0, rect.h - 1.0, rect.w, 1.0), color);
                paint.rect(Rect::new(0.0, 0.0, 1.0, rect.h), color);
                paint.rect(Rect::new(rect.w - 1.0, 0.0, 1.0, rect.h), color);
            }
        });
    });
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
        for label in ["行内代码", "段落对齐", "添加说明", "模糊内容"] {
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
}
