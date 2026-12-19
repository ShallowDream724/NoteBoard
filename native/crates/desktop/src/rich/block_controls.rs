use std::{
    ops::Range,
    time::{Duration, Instant},
};

use cpui::{CursorIcon, IconName, Key, Place, Rect, Side, Ui};
use noteboard_document::{
    BlockEdit, Document, RichBlockMove, RichFormat, SemanticAnchor, TextAlignment,
};
use serde_json::Value;

use super::commands::{Command, InsertKind};
use super::block_handle_view as view;
use super::glyphs::Glyph;
use super::{
    AnnotationTarget, Content, Palette, RichAction, attr, children, kind,
    selection,
};

const DRAG_DISTANCE: f32 = 4.0;

#[derive(Default)]
pub(super) struct Controls {
    pub(super) mounted: Vec<(usize, Rect)>,
    pub(super) nested: Vec<(SemanticAnchor, Rect)>,
    pub(super) blocked: Vec<Rect>,
    pub(super) visual_anchors: Vec<(SemanticAnchor, view::Anchor)>,
    target: Option<SemanticAnchor>,
    handle_area: Option<Rect>,
    handle_index: Option<usize>,
    scroll_pointer: Option<(f32, f32)>,
    left_at: Option<Instant>,
    menu: bool,
    drag: Option<Drag>,
}

struct Drag {
    blocks: Vec<SemanticAnchor>,
    plan: RichBlockMove,
    label: String,
    origin: (f32, f32),
    moving: bool,
}

impl Controls {
    pub(super) fn reset(&mut self) {
        self.target = None;
        self.handle_area = None;
        self.handle_index = None;
        self.scroll_pointer = None;
        self.left_at = None;
        self.menu = false;
        self.drag = None;
    }

    pub(super) fn obscures_selection_toolbar(&self) -> bool {
        self.menu || self.drag.is_some()
    }

    pub(super) fn active_index(&self) -> Option<usize> {
        self.handle_index
    }

    pub(super) fn drag_scroll_speed(&self, ui: &Ui<'_>, viewport: Rect) -> f32 {
        let input = ui.input();
        let Some((_, y)) = input.pointer.filter(|_| {
            viewport.h > 0.0 && input.down && self.drag.as_ref().is_some_and(|drag| drag.moving)
        }) else {
            return 0.0;
        };
        let margin = 56.0_f32.min(viewport.h * 0.5);
        let upper = viewport.y + margin;
        let lower = (viewport.y + viewport.h - margin).max(upper);
        let distance = y - y.clamp(upper, lower);
        let proximity = (distance / margin).clamp(-1.0, 1.0);
        840.0 * proximity * (0.15 + 0.85 * proximity.abs())
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        editor: &selection::Editor,
        viewport: Rect,
        content: Content<'_>,
    ) -> Option<RichAction> {
        let palette = content.palette;
        let input = ui.input();
        let (pointer, pressed, down, released) =
            (input.pointer, input.pressed, input.down, input.released);
        let blocked = pointer.is_some_and(|(x, y)| {
            self.blocked.iter().any(|rect| rect.contains(x, y))
        });
        if input.cancel
            || input.file_hover
            || self.drag.as_ref().is_some_and(|drag| !drag.plan.is_current(document))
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
                let drop = pointer.filter(|_| !blocked).and_then(|point| {
                    drop_target(
                        document,
                        &drag.plan,
                        &self.mounted,
                        &self.nested,
                        viewport,
                        point,
                    )
                }).map(|(mut target, after, indicator)| {
                    if after && target.path.is_empty()
                        && let Some(section) = content.heading_folds.section(target.block_index)
                        && let Some(last) = section.rev().find(|&index| {
                            document.rich_subtree_node(&address(index, Vec::new())).is_some()
                        })
                    {
                        target.block_index = last;
                    }
                    (target, after, indicator)
                });
                let valid = drop.as_ref().filter(|(target, after, _)| {
                    drag.plan.can_drop(document, target, *after)
                });
                if down || released {
                    self.menu = false;
                    if down {
                        ui.set_drag_cursor(if valid.is_some() {
                            CursorIcon::Grabbing
                        } else {
                            CursorIcon::NotAllowed
                        });
                    }
                    range_feedback(
                        ui,
                        block_regions(&self.mounted, &self.nested, &drag.blocks),
                        &(0..drag.blocks.len()),
                        viewport,
                        palette,
                        true,
                    );
                    if let Some(anchor) = drag.blocks.first()
                        && let Some(row) = block_region(&self.mounted, &self.nested, anchor)
                        && viewport.intersect(row).h > 0.0
                        && let Some(node) = document.rich_subtree_node(anchor)
                    {
                        let rect = visual_handle_rect(
                            &self.visual_anchors, anchor, row, viewport, node, false, content,
                        );
                        view::drag_handle(ui, rect, node, drag.blocks.len() > 1, palette);
                    }
                    let reason = if valid.is_some() {
                        view::DropFeedback::Allowed
                    } else if let Some((at, after, _)) = &drop {
                        if drag.plan.over_source(at, *after) {
                            view::DropFeedback::Source
                        } else {
                            view::DropFeedback::Unchanged
                        }
                    } else if pointer.is_some_and(|(x, y)| viewport.contains(x, y)) {
                        view::DropFeedback::Invalid
                    } else {
                        view::DropFeedback::Outside
                    };
                    view::show_drag(ui, palette, viewport, pointer, valid.map(|(_, _, line)| *line), &drag.label, reason);
                }
                if released || !down {
                    let drop = released.then(|| valid.cloned()).flatten();
                    let drag = self.drag.take().unwrap();
                    ui.request_repaint();
                    return drop.map(|(target, after, _)| RichAction::MoveBlocks {
                        plan: drag.plan,
                        target,
                        after,
                    });
                }
                return None;
            }
            if !down && !released {
                self.drag = None;
            }
        }

        if blocked {
            if self.target.is_some() {
                self.reset();
                ui.request_repaint();
            }
            return None;
        }
        if input.scroll != 0.0 && !self.menu && self.drag.is_none() {
            self.target = None;
            self.handle_area = None;
            self.handle_index = None;
            self.scroll_pointer = pointer;
            return None;
        }
        if self.scroll_pointer.is_some() {
            if self.scroll_pointer == pointer {
                return None;
            }
            self.scroll_pointer = None;
        }
        let hovered = pointer
            .filter(|&(x, y)| viewport.contains(x, y))
            .and_then(|(x, y)| {
                // Preserve the exact hit on the active handle, even if an
                // aligned block places it inside another row's gutter.
                if self.handle_area.is_some_and(|rect| rect.contains(x, y)) {
                    return self.target.clone();
                }
                let hit = |rect: Rect| {
                    y >= rect.y && y < rect.bottom()
                        && x < rect.x + rect.w
                        && x >= rect.x - view::HANDLE_GAP - 30.0
                };
                self.nested
                    .iter()
                    .filter(|(at, rect)| hit(*rect) && document.rich_block_move_target(at))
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
                let at = *self.left_at.get_or_insert(now) + Duration::from_millis(300);
                if now < at {
                    ui.request_repaint_after(at - now);
                } else {
                    self.target = None;
                    self.handle_area = None;
                    self.handle_index = None;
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
        let selection = editor.selection().filter(|(a, b)| a != b);
        let mut moving_blocks = selection
            .map(|(a, b)| document.rich_move_selection(a, b))
            .unwrap_or_default();
        moving_blocks.retain(|at| !content.heading_folds.is_hidden(at.block_index));
        if moving_blocks.len() < 2 {
            moving_blocks.clear();
            moving_blocks.push(target.clone());
        }
        let anchor = &moving_blocks[0];
        let (parent, slot) = anchor
            .path
            .split_last()
            .map_or((None, anchor.block_index), |(&slot, path)| {
                (Some(address(anchor.block_index, path.to_vec())), slot)
            });
        let blocks = slot..slot + moving_blocks.len();
        let Some(bounds) = block_region(&self.mounted, &self.nested, anchor) else {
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
            document.rich_subtree_node(anchor)?
        };
        if matches!(
            kind(node),
            "annotationStore" | "documentPresentation" | "nativeError"
        ) {
            return None;
        }
        let empty = blocks.len() == 1 && kind(node) == "paragraph" && children(node).is_empty();
        let rect = visual_handle_rect(&self.visual_anchors, anchor, bounds, viewport, node, empty, content);
        if rect.w < 16.0 || rect.h < 16.0 {
            return None;
        }
        self.handle_area = Some(rect);
        let handle_index = anchor.path.is_empty().then_some(anchor.block_index);
        if self.handle_index != handle_index {
            self.handle_index = handle_index;
            ui.request_repaint();
        }
        let over_handle = pointer.is_some_and(|(x, y)| rect.contains(x, y));
        if (over_handle || self.menu) && !editor.selecting_text() && !empty {
            range_feedback(
                ui,
                block_regions(&self.mounted, &self.nested, &moving_blocks),
                &(0..moving_blocks.len()),
                viewport,
                palette,
                false,
            );
        }
        let mut action = None;
        let menu_was_open = self.menu;
        ui.key(("block-control", anchor.block_index, &anchor.path), |ui| {
            ui.overlay(Place::At(rect.x, rect.y)).scroll_through().children(|ui| {
                let response = view::handle(
                    ui, rect, node, empty, blocks.len() > 1, editor.selecting_text(), palette,
                );
                if !empty
                    && !editor.selecting_text()
                    && pressed
                    && response.pressed()
                    && self.drag.is_none()
                    && let Some(origin) = pointer
                    && let Some(plan) = document.prepare_rich_block_move(
                        &moving_blocks,
                        editor.selection().cloned(),
                        |index| content.heading_folds.section(index),
                    )
                {
                    self.drag = Some(Drag {
                        label: if moving_blocks.len() > 1 {
                            format!("{} 个内容块", moving_blocks.len())
                        } else {
                            view::block_label(kind(node)).to_owned()
                        },
                        blocks: moving_blocks.clone(),
                        plan,
                        origin,
                        moving: false,
                    });
                }
                if down && self.drag.is_some() {
                    ui.set_drag_cursor(CursorIcon::Grabbing);
                } else if response.hovered() && !empty && !editor.selecting_text() {
                    ui.set_cursor(CursorIcon::Grab);
                }
                let menu_width = (if empty { 260.0_f32 } else { 228.0 })
                    .min((ui.window_size().0 - 24.0).max(1.0));
                self.menu = ui
                    .dropdown_menu(&response)
                    .side(Side::Left)
                    .hover_open(!editor.selecting_text())
                    .metrics(menu_width, 7.0, 10.0, 34.0)
                    .children(|ui| {
                        if let Some(selection) = selection.filter(|_| moving_blocks.len() > 1) {
                            action = multi_block_menu(
                                ui, document, &moving_blocks, selection, content, &editor.bindings,
                            );
                            return;
                        }
                        action = menu(
                            ui,
                            document,
                            anchor,
                            parent.as_ref(),
                            node,
                            empty,
                            &blocks,
                            selection,
                            content,
                            &editor.bindings,
                        );
                        if action.is_some() {
                            ui.accept_menu_choice();
                        }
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

#[derive(Clone)]
enum ContextTarget {
    Block,
    Text(Selection),
    Code(Range<usize>),
}

impl super::Draw<'_, '_> {
    pub(super) fn bookmark_context_menu(&mut self, ui: &mut Ui<'_>, surface: &cpui::Response) {
        if self.content.bookmarks.is_none()
            || self.block.node.as_ref().is_some_and(|node| {
                matches!(kind(node), "nativeError" | "annotationStore" | "documentPresentation")
            })
        {
            return;
        }
        let menu = ui.context_menu(surface).include_children().children(|ui| {
            // Keep the original hit while the pointer moves over menu items.
            let opening = ui.input().secondary;
            let pointer = ui.input().pointer;
            let target = ui.local_mut("bookmark-context", || ContextTarget::Block, |target| {
                if opening {
                    *target = if let Some(range) = &self.editor.code_context {
                        ContextTarget::Code(range.clone())
                    } else if let Some(selection) = pointer.and_then(|p| self.editor.selection_at(self.index, p)) {
                        ContextTarget::Text(selection.clone())
                    } else {
                        ContextTarget::Block
                    };
                }
                target.clone()
            });
            match target {
                ContextTarget::Text(selection) => {
                    selection_actions(ui, self.content, &selection, false)
                }
                ContextTarget::Code(range) => selection_bookmark(ui, self.content, Some(range)),
                ContextTarget::Block => block_bookmark(ui, self.content, self.index),
            }
        });
        self.editor.context_menu_open |= menu.is_some();
        if let Some(action) = menu.flatten() {
            *self.action = Some(action);
        }
    }
}

pub(super) fn block_bookmark(
    ui: &mut Ui<'_>,
    content: Content<'_>,
    index: usize,
) -> Option<RichAction> {
    let bookmarks = content.bookmarks?;
    let block = content.document.block_slice().get(index)?;
    let label = super::navigation::bookmark_kind(block);
    let marked = bookmarks.get(&index).is_some_and(|markers| {
        markers.iter().any(|marker| marker.range.is_none())
    });
    let label = if marked { format!("移除{label}书签") } else { format!("给{label}添加书签") };
    ui.menu_item(&label).icon(IconName::Bookmark).clicked()
        .then(|| RichAction::BookmarkBlock(SemanticAnchor::block(index)))
}

fn selection_bookmark(
    ui: &mut Ui<'_>,
    content: Content<'_>,
    range: Option<Range<usize>>,
) -> Option<RichAction> {
    let bookmarks = content.bookmarks?;
    let range = range.filter(|range| {
        content.document.source().get(range.clone()).is_some_and(|text| !text.trim().is_empty())
    });
    let marked = range.as_ref().is_some_and(|range| {
        bookmarks.values().flatten().any(|marker| marker.range.as_ref() == Some(range))
    });
    let label = if marked { "移除选中文字的书签" } else { "给选中文字添加书签" };
    ui.menu_item(label)
        .icon(IconName::Bookmark)
        .disabled(range.is_none())
        .clicked()
        .then_some(range)
        .flatten()
        .map(RichAction::ToggleSelectionBookmark)
}

fn text_bookmark(ui: &mut Ui<'_>, content: Content<'_>, selection: &Selection) -> Option<RichAction> {
    let range = content.document
        .source_byte_at(&selection.0)
        .zip(content.document.source_byte_at(&selection.1))
        .map(|(a, b)| a.min(b)..a.max(b));
    selection_bookmark(ui, content, range)
}

fn visual_handle_rect(
    anchors: &[(SemanticAnchor, view::Anchor)],
    address: &SemanticAnchor,
    row: Rect,
    viewport: Rect,
    node: &Value,
    empty: bool,
    content: Content<'_>,
) -> Rect {
    let mut visual = anchors.iter()
        .find(|(at, _)| at == address)
        .map_or_else(|| view::Anchor::block(row), |(_, visual)| *visual);
    let list_item = matches!(kind(node), "listItem" | "taskItem");
    if list_item && visual.first_line_height.is_none() {
        visual.first_line_height = Some(content.presentation.size * content.presentation.line_height);
    }
    if kind(node) == "heading" && visual.left <= row.x + 8.0 {
        visual.left -= super::heading_fold::BUTTON_WIDTH;
    }
    view::handle_rect(visual, row, viewport, empty, list_item)
}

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
    bindings: &crate::preferences::Bindings,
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
    let text = document.rich_subtree_text_range(anchor);
    let section = (parent.is_none())
        .then(|| content.heading_folds.section(index))
        .flatten()
        .and_then(|range| {
            let last = range.rev().find(|&at| document.rich_subtree_node(&address(at, Vec::new())).is_some())?;
            (last > index).then_some(index..last + 1)
        });
    let edit_section = |operation| {
        section.as_ref().map_or_else(
            || change(operation),
            |range| block_edit(None, range.clone(), operation, selection.cloned()),
        )
    };
    let section_text = section.as_ref().and_then(|range| {
        let (first, _) = text.as_ref()?;
        let (_, last) = range.clone().rev().find_map(|index| document.rich_block_text_range(index))?;
        Some((first.clone(), last))
    });
    let in_block =
        |at: &SemanticAnchor| at.block_index == index && at.path.starts_with(&anchor.path);
    let current = selection.filter(|(a, b)| in_block(a) && in_block(b));
    if empty {
        let target = (anchor.clone(), anchor.clone());
        return super::commands::catalog::empty_block_menu(ui)
            .map(|command| command.action(target));
    }

    let name = kind(node);
    if let Some(block) = document.block_slice().get(index) {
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
        if matches!(name, "image" | "imageCollection" | "table") {
            let has_caption = node["attrs"]["captionContent"]
                .as_array()
                .is_some_and(|runs| !runs.is_empty())
                || !attr(node, "caption").is_empty();
            let label = match (name, has_caption) {
                ("image" | "imageCollection", true) => "编辑图注",
                ("image" | "imageCollection", false) => "添加图注",
                (_, true) => "编辑表注",
                (_, false) => "添加表注",
            };
            if ui.menu_item(label).icon(IconName::MessageSquare).clicked() {
                return Some(RichAction::BeginCaption(anchor.clone()));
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
        let section_target = section_text.as_ref().unwrap_or(target);
        let numbering_target = if let Some(selected) = current {
            selected.clone()
        } else if matches!(name, "listItem" | "taskItem") {
            (target.0.clone(), target.0.clone())
        } else {
            section_target.clone()
        };
        let palette = content.palette;
        use super::toolbar::{FILLS, INKS, style_swatches, toolbar_button, toolbar_icon, rich_dropdown};
        if let Some(action) = ui.row().gap(3).h(32).items_center().children(|ui| {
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
                return Some(Command::Bullet.action(section_target.clone()));
            }
            if let Some(action) =
                super::numbering::numbering_control(ui, document, Some(numbering_target.clone()), palette, content.numbering_preview, cpui::Side::Right)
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
                return Some(Command::Task.action(section_target.clone()));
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
                return Some(edit_section(BlockEdit::ToggleQuote));
            }
            if content.presentation.native_controls && document.can_wrap_block_in_callout(anchor)
                && toolbar_icon(ui, palette, IconName::Callout, "设为提示块", false, false).clicked()
            {
                return Some(RichAction::WrapBlockInCallout(anchor.clone()));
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
        if let Some(action) = super::numbering::quick_continue(ui, document, &numbering_target, palette) {
            return Some(action);
        }
        ui.menu_separator();
        if content.presentation.native_controls
            && let Some(action) = ui.row().items_center().gap(2).children(|ui| {
            let current = document.rich_alignment_at(&target.0).unwrap_or("left");
            let trigger = match current {
                "center" => Glyph::AlignCenter,
                "right" => Glyph::AlignRight,
                "justify" => Glyph::AlignJustify,
                _ => Glyph::AlignLeft,
            };
            let align = rich_dropdown(ui, palette, trigger, "", "段落对齐", false, false);
            let choice = ui.dropdown_menu(&align).metrics(156., 4., 7., 30.).hover_open(true).side(Side::Right).children(|ui| {
                [
                    ("左对齐", Glyph::AlignLeft, TextAlignment::Left),
                    ("居中", Glyph::AlignCenter, TextAlignment::Center),
                    ("右对齐", Glyph::AlignRight, TextAlignment::Right),
                    ("两端对齐", Glyph::AlignJustify, TextAlignment::Justify),
                ]
                .into_iter()
                .find_map(|(label, icon, value)| {
                    let checked = value.as_attr() == current;
                    let ink = if checked { palette.accent } else { palette.ink };
                    ui.menu_item(label).icon(&icon.bitmap(ink)).choice(checked).clicked().then_some(value)
                })
            });
            if let Some(value) = choice.flatten() {
                return Some(Command::Format(RichFormat::Alignment(value)).action(target.clone()));
            }
            let color = |field| u32::from_str_radix(attr(node, field).trim_start_matches('#'), 16).ok();
            let ink = color("blockTextColor");
            let fill = color("blockBackground");
            let colors = rich_dropdown(ui, palette, Glyph::Palette, "", "块颜色", ink.is_some() || fill.is_some(), false);
            let picked = ui.dropdown_menu(&colors)
                .metrics(234., 10., 8., 28.)
                .hover_open(true)
                .side(Side::Right)
                .children(|ui| {
                    ui.column().w_fill().gap(9).children(|ui| {
                        let text = style_swatches(ui, palette, "文字颜色", "默认文字颜色", &INKS, true, ink);
                        let background = style_swatches(ui, palette, "块背景", "透明", &FILLS, false, fill);
                        text.map(|rgb| BlockEdit::Color { background: false, rgb })
                            .or_else(|| background.map(|rgb| BlockEdit::Color { background: true, rgb }))
                    })
                });
            picked.flatten().map(change)
        }) {
            return Some(action);
        }
        ui.menu_separator();
    }
    if prose || matches!(name, "disclosure" | "githubAlert" | "table") {
        if ui
            .menu_item("清除文字样式")
            .icon(&Glyph::RemoveFormatting.bitmap(content.palette.ink))
            .shortcuts(bindings.first("markdown.clearStyles").as_slice())
            .clicked()
        {
            return Some(current.map_or_else(
                || edit_section(BlockEdit::ClearText),
                |selection| Command::Format(RichFormat::ClearText).action(selection.clone()),
            ));
        }
    }
    if prose || matches!(name, "codeBlock" | "disclosure" | "githubAlert") {
        if ui.menu_item("还原为正文").icon(IconName::Type)
            .shortcuts(bindings.first("markdown.heading0").as_slice()).clicked() {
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
    let bookmark = match current {
        Some(text) => text_bookmark(ui, content, text),
        None => block_bookmark(ui, content, index),
    };
    if let Some(action) = bookmark {
        return Some(action);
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
                None => section.as_ref().map_or_else(
                    || document.rich_block_copy(index),
                    |range| document.rich_blocks_copy(range.clone()),
                ),
            };
            return match copied
                .map_err(|error| error.to_string())
                .and_then(|(text, nodes)| {
                    selection::clipboard::write(ui, text, &nodes, content.path)
                }) {
                Ok(()) => cut.then(|| edit_section(BlockEdit::Delete)),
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
        return Some(edit_section(BlockEdit::Delete));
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
            let end = section.as_ref().map_or_else(|| anchor.clone(), |range| address(range.end - 1, Vec::new()));
            RichAction::InsertBelow(end)
        });
    }
    None
}

fn multi_block_menu(
    ui: &mut Ui<'_>,
    document: &Document,
    blocks: &[SemanticAnchor],
    selection: &Selection,
    content: Content<'_>,
    bindings: &crate::preferences::Bindings,
) -> Option<RichAction> {
    let nodes: Vec<_> = blocks
        .iter()
        .map(|at| document.rich_subtree_node(at))
        .collect::<Option<_>>()?;
    let restorable = |name| {
        matches!(
            name,
            "paragraph" | "heading" | "blockquote" | "orderedList" | "bulletList"
                | "taskList" | "listItem" | "taskItem" | "githubAlert" | "disclosure"
        )
    };
    let ordered = document.ordered_block_selection(blocks);
    if let Some(all_ordered) = ordered
        && let Some(action) = super::numbering::selection_control(
            ui,
            document,
            selection.clone(),
            content.palette,
            content.numbering_preview,
            blocks,
            all_ordered,
        )
    {
        ui.accept_menu_choice();
        return Some(action);
    }

    let can_clear = nodes.iter().any(|node| {
        restorable(kind(node)) || kind(node) == "table" || has_caption_styles(node)
            || node["attrs"]["concealed"].as_bool() == Some(true)
    });
    let can_restore = nodes.iter().any(|node| restorable(kind(node)));
    for (id, label, icon, format, enabled) in [
        (
            "markdown.clearStyles",
            "清除文字样式",
            IconName::Eraser,
            RichFormat::ClearText,
            can_clear,
        ),
        (
            "markdown.heading0",
            "还原为正文",
            IconName::Type,
            RichFormat::Paragraph,
            can_restore,
        ),
    ] {
        let item = ui.menu_item(label).icon(icon).disabled(!enabled);
        let item = match bindings.first(id) {
            Some(shortcut) => item.shortcut(shortcut),
            None => item,
        };
        if item.clicked() {
            if ordered == Some(true) && format == RichFormat::Paragraph {
                return Some(RichAction::ToggleOrderedBlocks {
                    blocks: blocks.to_vec(),
                    selection: selection.clone(),
                });
            }
            return Some(Command::Format(format).action(selection.clone()));
        }
    }
    ui.menu_separator();
    selection_actions(ui, content, selection, true)
}

fn selection_actions(
    ui: &mut Ui<'_>,
    content: Content<'_>,
    selection: &Selection,
    allow_delete: bool,
) -> Option<RichAction> {
    if let Some(action) = text_bookmark(ui, content, selection) {
        return Some(action);
    }
    for (label, icon, cut) in [
        ("剪切", IconName::Scissors, true),
        ("复制", IconName::Copy, false),
    ] {
        if ui.menu_item(label).icon(icon).clicked() {
            return match selection::clipboard::copy(
                ui, content.document, &selection.0, &selection.1, content.path,
            ) {
                Ok(true) if cut => Some(delete_selection(selection)),
                Ok(_) => None,
                Err(error) => Some(RichAction::Rejected(error)),
            };
        }
    }
    if !allow_delete {
        return None;
    }
    ui.menu_item("删除所选内容")
        .icon(IconName::Trash)
        .danger_on_hover()
        .clicked()
        .then(|| delete_selection(selection))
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

fn block_region(
    top: &[(usize, Rect)],
    nested: &[(SemanticAnchor, Rect)],
    at: &SemanticAnchor,
) -> Option<Rect> {
    if at.path.is_empty() {
        top.iter().find(|(index, _)| *index == at.block_index).map(|(_, rect)| *rect)
    } else {
        nested.iter().find(|(anchor, _)| anchor == at).map(|(_, rect)| *rect)
    }
}

fn block_regions<'a>(
    top: &'a [(usize, Rect)],
    nested: &'a [(SemanticAnchor, Rect)],
    addresses: &'a [SemanticAnchor],
) -> impl Iterator<Item = (usize, Rect)> + 'a {
    let locate = |block_index: usize, path: &[usize]| {
        addresses.binary_search_by(|at| {
            (at.block_index, at.path.as_slice()).cmp(&(block_index, path))
        }).ok()
    };
    let mut visible: Vec<_> = top.iter().filter_map(|&(index, rect)| {
        Some((locate(index, &[])?, rect))
    }).chain(nested.iter().filter_map(|(at, rect)| {
        Some((locate(at.block_index, &at.path)?, *rect))
    })).collect();
    visible.sort_unstable_by_key(|(index, _)| *index);
    visible.into_iter()
}

fn delete_selection((from, to): &Selection) -> RichAction {
    RichAction::ReplaceSelection {
        from: from.clone(),
        to: to.clone(),
        text: String::new(),
    }
}

fn drop_target(
    document: &Document,
    plan: &RichBlockMove,
    top: &[(usize, Rect)],
    nested: &[(SemanticAnchor, Rect)],
    viewport: Rect,
    (x, y): (f32, f32),
) -> Option<(SemanticAnchor, bool, Rect)> {
    if viewport.h < 2.0 || !viewport.contains(x, y) {
        return None;
    }
    let mut entries: Vec<_> = top.iter()
        .map(|&(index, rect)| (address(index, Vec::new()), rect))
        .chain(nested.iter().cloned())
        .filter_map(|(at, rect)| {
            let name = kind(document.rich_subtree_node(&at)?);
            if !plan.target_in_scope(document, &at)
                || matches!(name, "bulletList" | "orderedList" | "taskList")
            {
                return None;
            }
            Some((at, rect, matches!(name, "listItem" | "taskItem")))
        })
        .collect();
    entries.sort_by(|(a, left, _), (b, right, _)| {
        left.y.total_cmp(&right.y).then_with(|| a.path.len().cmp(&b.path.len()))
    });
    let lane = if let Some(scope) = plan.scope() {
        let mut body = nested.iter().filter_map(|(at, rect)| {
            (at.block_index == scope.block_index && at.path.len() == scope.path.len() + 1
                && at.path.starts_with(&scope.path)).then_some(*rect)
        });
        let first = body.next()?;
        let (top, bottom) = body.fold((first.y, first.bottom()), |(top, bottom), rect| {
            (top.min(rect.y), bottom.max(rect.bottom()))
        });
        if y < top || y > bottom {
            return None;
        }
        first
    } else {
        viewport
    };
    entries.retain(|(_, rect, _)| viewport.intersect(*rect).h > 0.0);
    let midpoint = |index: usize| {
        let (at, rect, _) = &entries[index];
        let bottom = entries.get(index + 1)
            .filter(|(next, _, _)| next.block_index == at.block_index && next.path.starts_with(&at.path))
            .map_or(rect.y + rect.h, |(_, next, _)| (rect.y + rect.h).min(next.y));
        (rect.y + bottom) * 0.5
    };
    let next = (0..entries.len()).find(|&index| y < midpoint(index));
    let (index, after) = match next {
        Some(index) if index > 0 && entries[index - 1].2 && y < entries[index].1.y
            && (entries[index].0.block_index != entries[index - 1].0.block_index
                || !entries[index].0.path.starts_with(&entries[index - 1].0.path)) => (index - 1, true),
        Some(index) => (index, false),
        None => (entries.len().checked_sub(1)?, true),
    };
    let (at, bounds, _) = &entries[index];
    let edge = (bounds.y + if after { bounds.h } else { 0.0 }).clamp(viewport.y, viewport.y + viewport.h - 2.0);
    Some((at.clone(), after, Rect::new(lane.x, edge, lane.w, 2.0)))
}

fn range_feedback(
    ui: &mut Ui<'_>,
    mounted: impl Iterator<Item = (usize, Rect)>,
    source: &Range<usize>,
    viewport: Rect,
    palette: Palette,
    dragging: bool,
) {
    view::range_feedback(
        ui,
        mounted.filter(|(index, _)| source.contains(index)).map(|(_, rect)| rect),
        viewport,
        palette,
        dragging,
    );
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
    fn bookmark_context_uses_the_highlight_only_when_right_clicked_inside_it() {
        let source = "一段文字，后面还有字";
        for inside in [true, false] {
            let document = Document::open(Format::Markdown, source);
            let (start, mut end) = document.rich_block_text_range(0).unwrap();
            end.byte_in_value = "一段文字".len();
            let mut view = RichView::new();
            view.restore_selection(document.revision(), (end, start));
            let mut app = Panel { view, document, action: None };
            let mut context = Context::new(ThemeName::ChenGuang.theme());
            let mut target = Offscreen::new(750., 410., 1.).unwrap();
            for _ in 0..4 {
                context.frame(&mut target, &mut app);
            }
            let row = bounds(&context, "正文段落")[0];
            let x = if inside { 8. } else { row.w * 0.8 };
            context.input.pointer = Some((row.x + x, row.y + row.h * 0.5));
            context.input.secondary = true;
            for _ in 0..3 {
                context.frame(&mut target, &mut app);
            }
            let label = if inside { "给选中文字添加书签" } else { "给段落添加书签" };
            let item = bounds(&context, label)[0];
            if inside {
                assert_eq!(bounds(&context, "复制").len(), 1);
                assert_eq!(bounds(&context, "剪切").len(), 1);
            }
            context.input.pointer = Some((item.x + item.w * 0.5, item.y + item.h * 0.5));
            context.input.down = true;
            context.input.pressed = true;
            context.frame(&mut target, &mut app);
            context.input.down = false;
            context.input.released = true;
            context.frame(&mut target, &mut app);
            match app.action {
                Some(RichAction::ToggleSelectionBookmark(range)) if inside => {
                    assert_eq!(&source[range], "一段文字");
                }
                Some(RichAction::BookmarkBlock(at)) if !inside => {
                    assert_eq!(at, SemanticAnchor::block(0));
                }
                _ => panic!("unexpected context action for {label}"),
            }
        }
    }

    #[test]
    fn bookmark_context_reaches_inner_canvases_and_keeps_the_photo_menu() {
        for (source, target_label, item) in [
            ("| First | Second |\n| --- | --- |\n| Value | Other |", "正文段落", "给表格添加书签"),
            ("```rust\nlet x = 1;\n```", "代码内容", "给代码块添加书签"),
            ("![测试图片](missing-fixture.png)", "测试图片", "给图片添加书签"),
        ] {
            let document = Document::open(Format::Markdown, source);
            let mut app = Panel { view: RichView::new(), document, action: None };
            let mut context = Context::new(ThemeName::ChenGuang.theme());
            let mut target = Offscreen::new(750., 410., 1.).unwrap();
            for _ in 0..4 {
                context.frame(&mut target, &mut app);
            }
            let area = bounds(&context, target_label)[0];
            context.input.pointer = Some((area.x + area.w * 0.5, area.y + area.h.min(100.) * 0.5));
            context.input.secondary = true;
            for _ in 0..3 {
                context.frame(&mut target, &mut app);
            }
            assert_eq!(bounds(&context, item).len(), 1, "{source}");
            if target_label == "测试图片" {
                assert_eq!(bounds(&context, "编辑图片来源").len(), 1);
            }
        }
    }

    #[test]
    fn multi_block_menu_orders_actions_and_keeps_the_reversed_selection_for_numbering() {
        let document = Document::open(Format::Markdown, "1. 第一项\n2. 第二项\n\n第三段");
        let (start, _) = document.rich_block_text_range(0).unwrap();
        let (end, _) = document.rich_block_text_range(1).unwrap();
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        view.configure(Presentation::new(&settings));
        view.restore_selection(document.revision(), (end.clone(), start.clone()));
        let mut app = Panel { view, document, action: None };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut app);
        }
        let first = bounds(&context, "正文段落").into_iter().min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        context.input.pointer = Some((first.x + 6.0, first.y + first.h * 0.5));
        for _ in 0..3 {
            context.frame(&mut target, &mut app);
        }
        let click = |context: &mut Context, target: &mut Offscreen, app: &mut Panel, rect: Rect| {
            context.input.pointer = Some((rect.x + rect.w * 0.5, rect.y + rect.h * 0.5));
            context.input.down = true;
            context.input.pressed = true;
            context.frame(target, app);
            context.input.down = false;
            context.input.released = true;
            context.frame(target, app);
            context.frame(target, app);
        };
        let handle = bounds(&context, "编辑列表项")[0];
        click(&mut context, &mut target, &mut app, handle);
        let mut previous_y = f32::NEG_INFINITY;
        for label in ["取消有序列表", "清除文字样式", "还原为正文", "给选中文字添加书签", "剪切", "复制", "删除所选内容"] {
            let y = bounds(&context, label).first().unwrap_or_else(|| panic!("missing {label}")).y;
            assert!(previous_y < y, "{label} is out of order");
            previous_y = y;
        }
        let number = bounds(&context, "取消有序列表")[0];
        click(&mut context, &mut target, &mut app, number);
        let Some(RichAction::ToggleOrderedBlocks { blocks, selection }) = app.action else {
            panic!("multi-block numbering must dispatch the logical blocks and the original selection");
        };
        assert_eq!(blocks, [address(0, vec![0]), address(0, vec![1])]);
        assert_eq!(selection, (end, start));
    }

    #[test]
    fn block_colors_hover_opens_an_aligned_palette_and_keeps_the_parent() {
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        let mut presentation = Presentation::new(&settings);
        presentation.native_controls = true;
        view.configure(presentation);
        let mut document = Document::empty(Format::NoteBoard);
        document.set_source("第一段\n\n第二段").unwrap();
        let mut app = Panel { view, document, action: None };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(820., 540., 1.).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut app); }
        let mut now = Instant::now();
        for label in ["正文段落", "内容块操作", "块颜色", "浅绿"] {
            let area = *bounds(&context, label).first().unwrap_or_else(|| panic!("missing {label}"));
            context.input.pointer = Some((area.x + area.w.min(20.) * 0.5, area.y + area.h * 0.5));
            for _ in 0..18 {
                now += std::time::Duration::from_millis(16);
                context.input.time = Some(now);
                context.frame(&mut target, &mut app);
            }
        }
        let x = |label| bounds(&context, label)[0].x;
        assert!((x("默认文字颜色") - x("透明")).abs() < 1.);
        assert!((x("浅紫") - x("紫色")).abs() < 1.);
        assert_eq!(bounds(&context, "删除内容块").len(), 1);
        if let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") {
            let shot = target.snapshot();
            let data = shot.pixels.iter().flat_map(|p| {
                let [a, r, g, b] = p.to_be_bytes();
                [r, g, b, a]
            }).collect();
            image::RgbaImage::from_raw(shot.width, shot.height, data).unwrap()
                .save(std::path::PathBuf::from(dir).join("block-colors.png")).unwrap();
        }
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut app);
        context.input.released = true;
        context.input.down = false;
        context.frame(&mut target, &mut app);
        assert!(app.action.is_some());
    }

    #[test]
    fn a_filled_paragraph_keeps_its_handle_outside_the_fill() {
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        view.configure(Presentation::new(&settings));
        let filled = serde_json::json!({"type":"paragraph","attrs":{"blockBackground":"#dbeafe"},
            "content":[{"type":"text","text":"带底色的段落"}]});
        let source = format!("普通段落\n\n{}", noteboard_document::authored_block(&filled));
        let mut app = Panel { view, document: Document::open(Format::Markdown, &source), action: None };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..3 { context.frame(&mut target, &mut app); }
        let mut rows = bounds(&context, "正文段落");
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(rows.len(), 2);
        let mut handle = |row: Rect| {
            context.input.pointer = Some((row.x + 5.0, row.y + row.h * 0.5));
            for _ in 0..3 { context.frame(&mut target, &mut app); }
            bounds(&context, "内容块操作")[0]
        };
        let plain = handle(rows[0]);
        let filled = handle(rows[1]);
        // The fill starts where unfilled text does, so both handles line up.
        assert!((plain.x - filled.x).abs() < 0.5, "{plain:?} {filled:?}");
        assert!(filled.x + filled.w < rows[1].x - 8.0, "{filled:?} {:?}", rows[1]);
    }

    #[test]
    fn a_one_line_fill_hugs_its_text_and_a_wrapped_one_spans_the_column() {
        let filled = |text: &str| {
            noteboard_document::authored_block(&serde_json::json!({"type":"paragraph",
                "attrs":{"blockBackground":"#dbeafe"},"content":[{"type":"text","text":text}]}))
        };
        let source = format!("{}\n\n{}", filled("短句"), filled(&"很长的一段文字".repeat(30)));
        let mut app = Panel {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut app); }
        let mut rows = bounds(&context, "正文段落");
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        let snapshot = target.snapshot();
        let at = |x: f32, y: f32| snapshot.pixels[y as usize * snapshot.width as usize + x as usize];
        let [short, long] = rows[..] else { panic!("{rows:?}") };
        // Inside the top padding, left of the text, where the fill always is.
        let fill = at(long.x - 4., long.y + 3.);
        assert_eq!(at(short.x - 4., short.y + 3.), fill);
        assert_ne!(at(short.x + 120., short.y + 3.), fill, "a short line's fill ends after its text");
        assert_eq!(at(long.x + long.w - 4., long.y + 3.), fill, "a wrapped paragraph fills the column");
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
        // A captured drag can leave the editing viewport and re-enter before release.
        context.input.pointer = None;
        context.frame(&mut target, &mut app);
        let last = rows[2];
        context.input.pointer = Some((last.x + 10.0, last.y + last.h * 0.8));
        context.frame(&mut target, &mut app);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut app);
        let Some(RichAction::MoveBlocks { plan, target, after }) = app.action.take()
        else {
            panic!("the gutter drag must dispatch a block move");
        };
        assert_eq!((target.clone(), after), (address(2, vec![]), true));
        app.document.move_rich_blocks(plan, &target, after).unwrap();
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
        let mut target = Offscreen::new(1100.0, 500.0, 1.0).unwrap();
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
        let choices = ["100%", "75%", "50%", "25%"]
            .map(|width| bounds(&context, &format!("整组宽度 {width}"))[0]);
        assert!(choices.iter().all(|r| (r.w - choices[0].w).abs() <= 1. && r.h >= 29.));
        assert!((choices[3].right() - choices[0].x - (menu_width as f32 - 16.)).abs() <= 2.);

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
        let Some(RichAction::MoveBlocks { plan, target, after }) = app.action.take()
        else {
            panic!("the list item gutter must dispatch a sibling move");
        };
        let source = app.document.source().to_owned();
        app.document.move_rich_blocks(plan, &target, after).unwrap();
        let list = app.document.rich_subtree_node(&address(0, vec![])).unwrap();
        assert_eq!(children(list)[0]["attrs"]["checked"].as_bool(), Some(false));
        assert_eq!(children(list)[1]["attrs"]["checked"].as_bool(), Some(true));
        assert!(app.document.undo());
        assert_eq!(app.document.source(), source);
    }

    #[test]
    fn reversed_list_selection_drags_at_another_lists_item_boundary() {
        use crate::{format::{FileFormat, FileKind}, rich::handle_rich_action, tab::Tab};

        let source = "- [x] 已经完成\n- [ ] 接着完成\n\n中间内容\n\n5. 五\n6. 六";
        let document = Document::open(Format::Markdown, source);
        let (start, end) = document.rich_block_text_range(0).unwrap();
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.enable_block_handle = true;
        let mut view = RichView::new();
        view.configure(Presentation::new(&settings));
        view.restore_selection(document.revision(), (end, start));
        let mut app = Panel { view, document, action: None };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut surface = Offscreen::new(750.0, 410.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut surface, &mut app);
        }
        let mut rows = bounds(&context, "正文段落");
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(rows.len(), 5);
        let first = rows[0];
        context.input.pointer = Some((first.x + 6.0, first.y + first.h * 0.5));
        for _ in 0..3 {
            context.frame(&mut surface, &mut app);
        }
        let handle = bounds(&context, "编辑列表项")[0];
        context.input.pointer = Some((handle.x + handle.w * 0.5, handle.y + handle.h * 0.5));
        context.input.down = true;
        context.input.pressed = true;
        context.frame(&mut surface, &mut app);
        let sixth = rows[4];
        context.input.pointer = Some((sixth.x + 8.0, sixth.y + sixth.h * 0.25));
        context.frame(&mut surface, &mut app);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut surface, &mut app);
        let Some(RichAction::MoveBlocks { plan, target, after }) = app.action.take() else {
            panic!("the dragged selection must resolve a boundary in the other list");
        };
        assert_eq!((target.clone(), after), (address(2, vec![1]), false));
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::NoteBoard));
        let loaded = tab.ready_mut().unwrap();
        loaded.source.replace(0..0, source);
        loaded.sync_note().unwrap();
        loaded.note.as_mut().unwrap().document = app.document;
        handle_rich_action(loaded, RichAction::MoveBlocks { plan, target, after }).unwrap();
        let document = &loaded.note.as_ref().unwrap().document;
        let tasks = document.rich_subtree_node(&address(2, vec![])).unwrap();
        assert_eq!(kind(tasks), "taskList");
        assert_eq!(children(tasks)[0]["attrs"]["checked"], true);
        assert_eq!(children(tasks)[1]["attrs"]["checked"], false);
        let (start, end) = document.rich_block_text_range(2).unwrap();
        assert_eq!(loaded.source.selection(), document.source_byte_at(&start).unwrap()..document.source_byte_at(&end).unwrap());
        let moved = loaded.source.text();
        handle_rich_action(loaded, RichAction::History { redo: false }).unwrap();
        assert_eq!(loaded.source.text(), source);
        handle_rich_action(loaded, RichAction::History { redo: true }).unwrap();
        assert_eq!(loaded.source.text(), moved);
    }

    #[test]
    fn a_nested_disclosure_blocks_the_outer_handle_on_its_title_and_body() {
        use noteboard_document::authored_block;
        use serde_json::json;

        let paragraph = |text| json!({"type": "paragraph", "content": [{"type": "text", "text": text}]});
        let source = authored_block(&json!({
            "type": "disclosure",
            "attrs": {"title": "外层"},
            "content": [
                paragraph("外层正文"),
                {"type": "disclosure", "attrs": {"title": "内层"}, "content": [paragraph("内层正文")]}
            ]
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
        let mut surface = Offscreen::new(900.0, 410.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut surface, &mut app);
        }
        let mut buttons = bounds(&context, "收起内容");
        let mut rows = bounds(&context, "正文段落");
        buttons.sort_by(|a, b| a.y.total_cmp(&b.y));
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert_eq!(buttons.len(), 2);
        assert_eq!(rows.len(), 2);
        for (rect, expected) in [(buttons[0], 1), (buttons[1], 0), (rows[1], 0), (rows[0], 1)] {
            context.input.pointer = Some((rect.x + 5.0, rect.y + rect.h * 0.5));
            for _ in 0..3 {
                context.frame(&mut surface, &mut app);
            }
            assert_eq!(bounds(&context, "内容块操作").len(), expected);
        }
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
                ..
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
