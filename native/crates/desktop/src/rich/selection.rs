use super::{assets, attr, children, inline::Style, kind, theme};
use crate::palette::Palette;
use cpui::{Color, CursorIcon, Font, Key, Painter, Rect, Shortcut, Sizing, Ui};
use noteboard_document::{Document, RichFormat, SemanticAnchor, TextMark};
use serde_json::{Value, json};
use std::{borrow::Cow, cmp::Ordering, path::Path, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    RichAction,
    callout_completion::{Completion, KeyAction},
    commands::{Slash, SlashOutcome},
};

#[path = "selection_writing.rs"]
pub(super) mod writing;
#[path = "selection_style_tip.rs"]
mod style_tip;

type Selection = (SemanticAnchor, SemanticAnchor);

#[path = "selection_boundary.rs"]
mod boundary;

#[path = "selection_pointer.rs"]
mod pointer;
#[path = "selection_wrap.rs"]
mod wrapping;

#[cfg(test)]
#[path = "selection_pointer_tests.rs"]
mod pointer_tests;

#[path = "selection_clipboard.rs"]
pub(super) mod clipboard;
pub(crate) use clipboard::PreparedPaste;

#[path = "selection_formula.rs"]
mod formula_source;
pub(super) use formula_source::FormulaEditor;

#[derive(Clone, Copy)]
enum InlineOverlay<'a> {
    Slash(&'a str),
    Math(&'a formula_source::InlineSource, &'a crate::source::embedded::Decorations),
}

#[derive(Default)]
pub(super) struct Editor {
    caret_motion: crate::caret::Motion,
    pub(super) readers: super::annotations::Readers,
    pub(super) markers: super::markers::Decorations,
    pub(super) bindings: crate::preferences::Bindings,
    selection: Option<(SemanticAnchor, SemanticAnchor)>,
    pub(super) find_hit: Option<Selection>,
    pub(super) mask_search_context: bool,
    restore: Option<(u64, Selection)>,
    selection_changed: bool,
    focus: bool,
    pane_passive: bool,
    pub(super) restoring_focus: bool,
    keyboard_block: Option<usize>,
    selection_canvas: Option<cpui::Id>,
    band: usize,
    dragging: Option<pointer::Drag>,
    regions: Vec<Region>,
    input: Option<Input>,
    ime_composing: bool,
    pub(super) writing: writing::Session,
    slash: Option<Slash>,
    callout_completion: Completion,
    pending_marks: Option<Vec<Value>>,
    style_tip: style_tip::Tip,
    dismiss_selection_toolbar: bool,
    pub(super) context_menu_open: bool,
    pub(super) code_context: Option<std::ops::Range<usize>>,
    annotation_body: bool,
    pub(super) caption_label: Option<&'static str>,
    pub(super) pending_paste: Option<clipboard::PendingPaste>,
    completed_formula: Option<SemanticAnchor>,
    boundary: Option<(SemanticAnchor, bool)>,
    boundary_node: Option<BoundaryNode>,
    pub(super) suppress_delete_repeat: bool,
    pending_boundary: Option<(SemanticAnchor, bool)>,
    boundaries: Vec<(SemanticAnchor, bool)>,
    hovered_boundary: Option<(SemanticAnchor, bool)>,
    boundary_button: Option<Rect>,
}

struct BoundaryNode {
    at: SemanticAnchor,
    // When reached from a text caret, that paragraph keeps keyboard focus.
    confirmation: Option<Key>,
    highlight_rect: Option<Rect>,
}

#[derive(Clone, Copy)]
pub(super) struct TextStyle<'a> {
    pub base: Style<'a>,
    pub alignment: &'a str,
    pub line_spacing: f32,
    pub render_math: bool,
    pub font_revision: u64,
}

pub(super) enum InlineClick {
    EditFormula(usize),
    FinishFormula { close: bool, remove: bool },
    FormulaHistory,
    EditLink(usize),
    FollowLink(String),
}

impl TextStyle<'_> {
    fn line_height(self) -> f32 {
        self.base.size * self.line_spacing
    }
}

#[derive(Default)]
struct Input {
    text: String,
    composing: bool,
    committing: bool,
    paste: bool,
    insert_below: bool,
    shortcuts: Vec<Shortcut>,
    keys: Vec<Key>,
    shift: bool,
}

impl Input {
    // Windows can deliver "/" and the next characters in one frame. Pasting a
    // path or committing multiline text must still use normal document input.
    fn slash_query(&self) -> Option<&str> {
        if self.paste || self.composing || self.text.contains(['\r', '\n']) {
            return None;
        }
        self.text.strip_prefix('/').filter(|q| Slash::accepts(q))
    }
}

#[derive(Clone)]
struct Region {
    block: usize,
    band: usize,
    path: Vec<usize>,
    rect: Rect,
    layout: Arc<Layout>,
}

#[derive(Default)]
struct Layout {
    dotted: Vec<usize>,
    lines: Vec<Line>,
    line_height: f32,
}

#[derive(Default)]
struct Line {
    width: f32,
    origin: f32,
    wrapped: bool,
    fragments: Vec<Fragment>,
    stops: Vec<Stop>,
}

#[derive(Clone, Copy)]
struct Stop {
    // The containing paragraph is the anchor when there are no inline children.
    child: Option<usize>,
    byte: usize,
    x: f32,
}

struct Fragment {
    child: usize,
    start: usize,
    end: usize,
    stops: std::ops::RangeInclusive<usize>,
}

#[derive(Clone, PartialEq)]
struct LayoutKey {
    gaps: Vec<super::markers::Gap>,
    document: u64,
    width: u32,
    size: u32,
    colors: [Color; 3],
    line_height: u32,
    font_revision: u64,
    formulas: Vec<(usize, u32, u32)>,
    formula_source: Option<(usize, String)>,
}

struct Formula {
    child: usize,
    bitmap: Arc<assets::Rendition>,
}

impl Editor {

    pub(super) fn open_slash(&mut self, at: &SemanticAnchor, query: &str) {
        self.slash = Some(Slash::new((at.clone(), at.clone()), !self.annotation_body, query));
    }

    pub(super) fn selecting_text(&self) -> bool {
        self.dragging.is_some()
    }

    pub(super) fn selection_at(&self, block: usize, (x, y): (f32, f32)) -> Option<&Selection> {
        let selection @ (a, b) = self.selection.as_ref().filter(|(a, b)| a != b)?;
        let region = self.regions.iter().rev().find(|region| {
            region.block == block && region.rect.contains(x, y)
        })?;
        let row = ((y - region.rect.y) / region.layout.line_height) as usize;
        let line = region.layout.lines.get(row)?;
        let (start, end, _) = region.selected_stops(line, ordered(a, b))?;
        let offset = x - region.rect.x - line.origin;
        (line.stops[start].x..line.stops[end].x).contains(&offset).then_some(selection)
    }

    pub(super) fn transfer_blocked(&self) -> bool {
        self.pending_paste.is_some() || self.input.as_ref().is_some_and(|input| input.composing)
    }

    pub(super) fn set_annotation_body(&mut self) {
        self.annotation_body = true;
    }

    pub(super) fn defer_focus(&mut self) {
        self.focus = false;
        self.restoring_focus = false;
    }

    pub(super) fn leave_block_formula(&mut self, block_index: usize, path: Vec<usize>) {
        self.completed_formula = Some(SemanticAnchor {
            block_index,
            path,
            byte_in_value: 0,
        });
    }

    pub(super) fn formula_history_pressed(&self, ui: &Ui<'_>) -> bool {
        self.bindings.pressed(ui, "edit.undo") || self.bindings.pressed(ui, "edit.redo")
    }

    pub(super) fn caret_rect(&self, anchor: &SemanticAnchor) -> Option<Rect> {
        let (region, row, slot) = self.locate(anchor)?;
        let region = &self.regions[region];
        let line = &region.layout.lines[row];
        let height = region.layout.line_height;
        Some(Rect::new(
            region.rect.x + line.origin + line.stops[slot].x,
            region.rect.y + row as f32 * height,
            1.0,
            height,
        ))
    }

    pub(super) fn mode_position(&self, document: &Document, viewport: Rect) -> Option<crate::source::ModePosition> {
        use crate::source::ModePosition;
        if let Some((_, head)) = self.selection()
            && let Some(rect) = self.caret_rect(head)
            && let y = rect.y + rect.h * 0.5
            && (viewport.y..viewport.bottom()).contains(&y)
            && let Some(byte) = document.source_byte_at(head)
        {
            return Some(ModePosition { byte, screen_y: y, reading: false });
        }
        // Only mounted text is needed, even in a very long document.
        self.regions.iter().filter_map(|region| {
            let height = region.layout.line_height;
            let row = ((viewport.y - region.rect.y) / height).ceil().max(0.) as usize;
            let screen_y = region.rect.y + (row as f32 + 0.5) * height;
            if screen_y >= viewport.bottom() { return None; }
            let anchor = region.edge(region.layout.lines.get(row)?, false)?;
            Some(ModePosition { byte: document.source_byte_at(&anchor)?, screen_y, reading: true })
        }).min_by(|a, b| a.screen_y.total_cmp(&b.screen_y))
    }

    pub(super) fn last_first_line(&self, block: usize, path: &[usize]) -> Option<Rect> {
        let region = self.regions.last()?;
        if region.block != block || region.path != path {
            return None;
        }
        let line = region.layout.lines.first()?;
        Some(Rect::new(
            region.rect.x + line.origin,
            region.rect.y,
            line.width,
            region.layout.line_height,
        ))
    }

    /// The line of the block just drawn, when its text fits on one.
    pub(super) fn last_single_line(&self, block: usize, path: &[usize]) -> Option<Rect> {
        let region = self.regions.last()?;
        (region.layout.lines.len() == 1).then(|| self.last_first_line(block, path)).flatten()
    }

    pub(super) fn selection_rect(&self, body: Rect) -> Option<Rect> {
        if self.dragging.is_some() || self.slash.is_some() || self.dismiss_selection_toolbar || self.context_menu_open {
            return None;
        }
        let (start, end) = self.selection.as_ref()?;
        if start == end {
            return None;
        }
        let first = self.caret_rect(start)?;
        let last = self.caret_rect(end)?;
        let x = first.x.min(last.x);
        let y = first.y.min(last.y);
        let width = (first.x + first.w).max(last.x + last.w) - x;
        let height = (first.y + first.h).max(last.y + last.h) - y;
        let visible = body.intersect(Rect::new(x, y, width, height));
        (visible.h > 0.0 && visible.w > 0.0).then_some(visible)
    }

    pub(super) fn begin(
        &mut self,
        changed: bool,
        document: &Document,
        version: u64,
        source_head: usize,
        source_anchor: usize,
        replay: bool,
    ) {
        if changed {
            self.boundary = None;
            self.boundary_node = None;
            if replay {
                self.pending_boundary = None;
                self.completed_formula = None;
                self.selection_changed = false;
            }
            if let Some((_, selection)) =
                self.restore.take().filter(|(target, _)| *target == version)
            {
                self.selection = Some(selection);
                self.focus = true;
                self.selection_changed = true;
            } else if replay || self.selection.is_some() {
                self.pending_marks = None;
                self.slash = None;
                self.selection =
                    anchor_at(document, source_anchor).zip(anchor_at(document, source_head));
                self.focus = self.selection.is_some();
            }
            if let Some(boundary) = self.pending_boundary.take() { self.select_boundary(boundary); }
            self.dragging = None;
        }
        self.regions.clear();
        if let Some(node) = &mut self.boundary_node {
            node.highlight_rect = None;
        }
        self.context_menu_open = false;
        self.code_context = None;
        self.boundaries.clear();
        self.boundary_button = None;
        self.input = None;
        self.keyboard_block = None;
    }

    pub(super) fn set_caret(&mut self, caret: SemanticAnchor) {
        self.boundary = None;
        self.boundary_node = None;
        self.selection = Some((caret.clone(), caret));
        self.focus = true;
        self.selection_changed = true;
    }

    pub(super) fn restore_selection(&mut self, version: u64, selection: Selection) {
        self.boundary_node = None;
        self.restore = Some((version, selection.clone()));
        self.selection = Some(selection);
        self.focus = true;
        self.selection_changed = true;
        self.dismiss_selection_toolbar = false;
    }

    pub(super) fn focus_at_source(&mut self, document: &Document, byte: usize) {
        if self.selection.is_none() {
            if let Some(caret) = anchor_at(document, byte) {
                self.set_caret(caret);
            }
        } else {
            self.focus = true;
        }
    }

    /// Ctrl+V reached the note this frame.
    pub(in crate::rich) fn pasting(&self) -> bool {
        self.input.as_ref().is_some_and(|input| input.paste && !input.composing)
    }

    /// Another target took this frame's paste.
    pub(in crate::rich) fn cancel_paste(&mut self) {
        if self.pasting() {
            self.input = None;
        }
    }

    pub(super) fn selection(&self) -> Option<&(SemanticAnchor, SemanticAnchor)> {
        self.selection.as_ref()
    }

    pub(super) fn clear_selection(&mut self) {
        self.writing.clear();
        self.boundary = None;
        self.boundary_node = None;
        self.selection = None;
        self.selection_canvas = None;
        self.restore = None;
        self.dragging = None;
        self.pending_marks = None;
        self.slash = None;
        self.focus = false;
        self.selection_changed = false;
    }

    pub(super) fn mark_active(
        &self,
        document: &Document,
        head: &SemanticAnchor,
        mark: TextMark,
    ) -> bool {
        self.marks(document, head)
            .iter()
            .any(|value| kind(value) == mark.name())
    }

    pub(super) fn annotation_at<'a>(
        &self,
        document: &'a Document,
        anchor: &SemanticAnchor,
    ) -> Option<&'a str> {
        node_at(document, anchor)?["marks"]
            .as_array()?
            .iter()
            .find(|mark| kind(mark) == "annotationReference")
            .map(|mark| attr(mark, "id"))
    }

    pub(super) fn apply_style(
        &mut self,
        document: &Document,
        head: &SemanticAnchor,
        format: &RichFormat,
    ) {
        let mut marks = self.marks(document, head).to_vec();
        let remove =
            matches!(format, RichFormat::Mark(mark) if self.mark_active(document, head, *mark));
        format.apply_text_marks(&mut marks, remove);
        self.style_tip.arm(!remove && marks.iter().any(RichFormat::is_text_style_mark));
        self.selection = Some((head.clone(), head.clone()));
        self.pending_marks = Some(marks);
        self.focus = true;
    }

    pub(super) fn marks<'a>(&'a self, document: &'a Document, head: &SemanticAnchor) -> &'a [Value] {
        if let Some(marks) = &self.pending_marks {
            return marks;
        }
        if self.writing.plain_after_inline(document, head) {
            return &[];
        }
        node_at(document, head)
            .and_then(|node| node["marks"].as_array())
            .map_or(&[], Vec::as_slice)
    }

    // A visual stop at the end of a style run, without inserting a spacer or
    // making a history entry. Keep styles that continue into the next leaf.
    fn leave_style_at_edge(&mut self, document: &Document, head: &SemanticAnchor) -> bool {
        let marks = self.marks(document, head);
        if !marks.iter().any(RichFormat::is_text_style_mark) {
            return false;
        }
        let next = if let Some((&index, path)) = head.path.split_last() {
            let Some(parent) = node_at_path(document, head.block_index, path) else { return false };
            let nodes = children(parent);
            if nodes.get(index).and_then(|node| node["text"].as_str())
                .is_none_or(|text| head.byte_in_value != text.len())
            {
                return false;
            }
            nodes.get(index + 1).and_then(|node| node["marks"].as_array())
        } else {
            None
        };
        let mut remaining = marks.to_vec();
        remaining.retain(|mark| !RichFormat::is_text_style_mark(mark)
            || next.is_some_and(|other| other.contains(mark)));
        if remaining.len() == marks.len() { return false; }
        self.writing.clear();
        self.pending_marks = Some(remaining);
        true
    }

    pub(super) fn focus_block(&self) -> Option<usize> {
        if self.focus && !self.pane_passive {
            self.selected_boundary_path().or_else(|| self.selection.as_ref().map(|(_, head)| head))
                .map(|at| at.block_index)
        } else {
            None
        }
    }

    pub(super) fn keyboard_block(&self) -> Option<usize> {
        self.keyboard_block
    }

    pub(super) fn set_pane_passive(&mut self, passive: bool) {
        if passive {
            self.dragging = None;
        }
        self.pane_passive = passive;
    }

    pub(super) fn set_band(&mut self, band: usize) {
        self.band = band;
    }

    pub(super) fn drag_scroll_distance(&self, ui: &Ui<'_>, viewport: Rect) -> f32 {
        let input = ui.input();
        let Some((_, y)) = input.pointer.filter(|point| {
            self.dragging.as_ref().is_some_and(|drag| drag.moved(*point))
                && input.down
                && viewport.h > 0.0
        }) else {
            return 0.0;
        };
        let margin = 30.0_f32.min(viewport.h * 0.25);
        let inner_top = viewport.y + margin;
        let inner_bottom = viewport.y + viewport.h - margin;
        y - y.clamp(inner_top, inner_bottom)
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        document_version: u64,
        block: usize,
        path: &[usize],
        nodes: &[Value],
        dpi: u16,
        style: TextStyle<'_>,
        palette: Palette,
    ) -> Option<InlineClick> {
        self.draw_with_source(
            ui,
            document_version,
            block,
            path,
            nodes,
            dpi,
            style,
            palette,
            None,
        )
    }

    pub(super) fn draw_with_source(
        &mut self,
        ui: &mut Ui<'_>,
        document_version: u64,
        block: usize,
        path: &[usize],
        nodes: &[Value],
        dpi: u16,
        mut style: TextStyle<'_>,
        palette: Palette,
        mut draft: Option<(&mut super::rendered_blocks::Draft, Rect)>,
    ) -> Option<InlineClick> {
        style.base.concealed |= self.mask_search_context;
        let mut displayed = Cow::Borrowed(nodes);
        let source = draft.as_mut().and_then(|(draft, _)| {
            let child = *draft.path.last()?;
            let node = nodes.get(child).filter(|node| kind(node) == "mathInline")?;
            let (source, replacement) = formula_source::InlineSource::new(child, node, &draft.text);
            displayed.to_mut()[child] = replacement;
            Some(source)
        });
        let nodes = displayed.as_ref();
        let formulas = nodes
            .iter()
            .enumerate()
            .filter_map(|(child, node)| {
                if !style.render_math || kind(node) != "mathInline" {
                    return None;
                }
                let key = assets::Key::Math(
                    attr(node, "latex").into(),
                    false,
                    theme(palette),
                    dpi,
                );
                match assets::request(ui, key, true) {
                    assets::Preview::Ready(bitmap) => Some(Formula { child, bitmap }),
                    _ => None,
                }
            })
            .collect::<Vec<_>>();
        let layout = Layout::for_canvas(
            ui, document_version, nodes, style, palette, &formulas,
            self.markers.gaps(block, path),
            source.as_ref().map(|source| (source.child, source.text.clone())),
        );
        let height = layout.lines.len() as f32 * layout.line_height;
        let (pointer, pressed, down, shift, command) = {
            let input = ui.input();
            (
                input.pointer,
                input.pressed,
                input.down,
                input.shift,
                input.command,
            )
        };
        let presses = ui.press_count();
        let mut click = None;
        let mut owns_input = false;
        if !self.pane_passive {
            self.caret_motion.begin(ui);
        }
        layout.draw_formulas(ui, &formulas, nodes);
        let canvas = ui.canvas(Sizing::FILL, height);
        let canvas = if self.pane_passive {
            // The press that activates this pane uses the previous frame's hit target.
            canvas
        } else {
            canvas.ime()
                .shared_history()
                .keys(&[Key::Escape])
                .aria_role(cpui::accesskit::Role::MultilineTextInput)
                .aria_label(if let Some(label) = self.caption_label {
                    label
                } else if source.is_some() {
                    "行内公式源码"
                } else {
                    "正文段落"
                })
        };
        let canvas = if let Some((draft, _)) = &draft {
            canvas.aria_value(&draft.text)
        } else {
            canvas
        };
        let response = canvas.paint(|p| {
            let rect = p.response().rect();
            if rect.w <= 0.0 {
                return;
            }
            let region = Region {
                block,
                band: self.band,
                path: path.to_owned(),
                rect,
                layout,
            };
            if self.pane_passive {
                // Marker anchors still need the painted line boxes in a passive pane.
                region.paint(
                    p, nodes, style, palette, &formulas, None, None, false, false, None,
                    &mut self.caret_motion,
                );
                self.regions.push(region);
                return;
            }
            if let Some((source, (draft, _))) = source.as_ref().zip(draft.as_mut()) {
                let edit = draft.inline.as_mut().unwrap();
                if let Some((x, y)) = pointer.filter(|_| p.response().hovered() || down) {
                    let inside =
                        p.response().hovered() && region.child_at(x, y) == Some(source.child);
                    if pressed && p.response().hovered() {
                        edit.blur_to = (!inside).then(|| region.hit(x, y));
                    }
                    if !(pressed && !inside) {
                        edit.point(
                            source.hit(&region, x, y, draft.text.len()),
                            pressed,
                            shift,
                            down,
                        );
                    }
                }
                let selected = edit.selection(source, &region);
                let colors = edit.highlights(&draft.text, palette);
                region.paint(p, nodes, style, palette, &formulas, Some(&selected), pointer, false, self.focus, Some(InlineOverlay::Math(source, colors)), &mut self.caret_motion);
                self.regions.push(region);
                return;
            }
            if pressed
                && p.response().hovered()
                && let Some((x, y)) = pointer
                // Ctrl can still be down after undo. CPUI already focuses the
                // pressed canvas, so its text selection must follow the press.
                && !(command && region.child_at(x, y).is_some_and(|child| {
                    style.base.with_marks(&nodes[child], palette).link.is_some()
                }))
            {
                self.press_text(&region, nodes, (x, y), presses, shift);
            }
            if p.response().focused() {
                let id = p.response().id();
                owns_input = self.selection.as_ref().is_some_and(|(anchor, head)| {
                    // A range can end in another canvas, e.g. after Ctrl+A.
                    (anchor != head && self.selection_canvas == Some(id)) || region.locate(head).is_some()
                });
                // Tab and accessibility can focus a paragraph without a text press.
                // Adopt that focus after pending moves and pointer selection settle.
                if !owns_input && !self.focus && !pressed && !down && self.dragging.is_none()
                    && let Some(caret) = region.edge(&region.layout.lines[0], false)
                {
                    self.move_to(caret, false);
                    self.focus = false;
                    owns_input = true;
                }
                if owns_input {
                    self.selection_canvas = Some(id);
                }
            }
            if pressed && p.response().hovered() {
                self.find_hit = None;
            }
            let found = self.find_hit.as_ref().filter(|(at, _)| in_paragraph(at, block, path));
            let selection = self.selection.as_ref().filter(|_| !self.awaiting_boundary_delete());
            region.paint(p, nodes, style, palette, &formulas, found.or(selection), pointer, found.is_some(), self.focus || self.selection_changed, self.slash.as_ref().map(Slash::query).map(InlineOverlay::Slash), &mut self.caret_motion);
            self.regions.push(region);
        });
        if self.pane_passive {
            return None;
        }
        if response.focused() {
            self.caret_motion.finish(ui);
        }
        if let Some((source, (draft, viewport))) = source.as_ref().zip(draft) {
            if response.hovered() {
                ui.set_cursor(CursorIcon::Text);
            }
            let composing = !ui.input().preedit.is_empty();
            if !draft.was_focused {
                ui.focus(&response);
                ui.request_repaint();
            } else if !response.focused() && !composing {
                return Some(InlineClick::FinishFormula {
                    close: true,
                    remove: false,
                });
            }
            draft.was_focused |= response.focused();
            if response.focused() && self.formula_history_pressed(ui) {
                return Some(InlineClick::FormulaHistory);
            }
            if let Some(region) = self
                .regions
                .last()
                .filter(|region| region.rect == response.rect())
            {
                let old = draft.text.clone();
                use formula_source::Outcome;
                let result = if response.focused() {
                    draft
                        .inline
                        .as_mut()
                        .unwrap()
                        .input(ui, &mut draft.text, source, region)
                } else {
                    Outcome::Continue
                };
                match result {
                    Outcome::Continue => {}
                    Outcome::Finish | Outcome::ExitLeft | Outcome::Remove => {
                        let byte = if matches!(result, Outcome::Remove | Outcome::ExitLeft) {
                            0
                        } else {
                            draft.text.len().max(1)
                        };
                        let mut caret = source.anchor(region, 0);
                        caret.byte_in_value = byte;
                        self.set_caret(caret);
                        return Some(InlineClick::FinishFormula {
                            close: true,
                            remove: matches!(result, Outcome::Remove),
                        });
                    }
                }
                if !composing && let Some(caret) = draft.inline.as_mut().unwrap().blur_to.take() {
                    self.set_caret(caret);
                    return Some(InlineClick::FinishFormula { close: true, remove: false });
                }
                formula_source::preview(
                    ui,
                    source,
                    region,
                    viewport,
                    &draft.text,
                    style,
                    palette,
                    dpi,
                );
                if draft.text != old {
                    return Some(InlineClick::FinishFormula {
                        close: false,
                        remove: false,
                    });
                }
            }
            return None;
        }
        if self.focus
            && self
                .selection
                .as_ref()
                .is_some_and(|(_, head)| in_paragraph(head, block, path))
        {
            if std::mem::take(&mut self.restoring_focus) {
                ui.focus_without_scroll(&response);
            } else {
                ui.focus(&response);
            }
            self.focus = false;
            ui.request_repaint();
        }
        if response.hovered() {
            let hit = self
                .regions
                .last()
                .filter(|region| region.rect == response.rect())
                .zip(pointer)
                .and_then(|(region, (x, y))| region.span_at(x, y));
            // Links, math, annotation marks and ordinary text share a single canvas.
            // Refresh at span boundaries, not on every pixel of a mouse move.
            if nodes.len() > 1 || nodes.first().is_some_and(|node| {
                kind(node) == "mathInline" || node["marks"].is_array()
            }) {
                ui.hover_region(&response, hit.map_or_else(Rect::default, |(_, rect)| rect));
            }
            let child = hit.map(|(index, _)| index);
            if let Some(child) =
                child.filter(|&child| kind(&nodes[child]) == "mathInline" && !command)
            {
                ui.set_cursor(CursorIcon::Pointer);
                if response.clicked()
                    && !shift
                    && self.selection.as_ref().is_none_or(|(a, b)| a == b)
                {
                    click = Some(InlineClick::EditFormula(child));
                    self.dragging = None;
                }
            } else if let Some((child, link)) = child.and_then(|child| {
                style
                    .base
                    .with_marks(&nodes[child], palette)
                    .link
                    .map(|link| (child, link))
            }) {
                ui.set_cursor(CursorIcon::Pointer);
                ui.tooltip(&response, link);
                if response.clicked() && !shift {
                    if command {
                        click = Some(InlineClick::FollowLink(link.into()));
                    } else if self
                        .selection
                        .as_ref()
                        .is_none_or(|(anchor, head)| anchor == head)
                    {
                        click = Some(InlineClick::EditLink(child));
                        self.dragging = None;
                    }
                }
            } else if let Some((child, id)) = child.and_then(|child| {
                super::annotations::reference(&nodes[child]).map(|id| (child, id))
            }) {
                ui.set_cursor(CursorIcon::Help);
                if !down && !shift && let Some(region) = self.regions.last()
                    && let Some((_, y)) = pointer
                {
                    let height = region.layout.line_height;
                    let row = ((y - region.rect.y) / height).max(0.) as usize;
                    let line = &region.layout.lines[row];
                    if let Some(fragment) = line.fragments.iter().find(|f| f.child == child) {
                        let x = region.rect.x + line.origin + line.stops[*fragment.stops.start()].x;
                        let rect = Rect::new(x, region.rect.y + row as f32 * height, 1., height);
                        let clicked = response.clicked() && self.selection.as_ref().is_none_or(|(a, b)| a == b);
                        self.readers.trigger(id, response, rect, clicked, false);
                    }
                }
            } else {
                ui.set_cursor(CursorIcon::Text);
            }
        }
        if owns_input && let Some(ime) = ui.ime_on(&response) {
            self.keyboard_block = Some(block);
            let input = ui.input();
            let composing = !ime.preedit().is_empty();
            let committing = self.ime_composing && !ime.text().is_empty();
            self.ime_composing = composing;
            self.input = Some(Input {
                text: ime.text().to_owned(),
                composing,
                committing,
                paste: input.shortcuts.contains(&Shortcut::command('v')),
                insert_below: input.shortcuts.contains(&Shortcut::command(Key::Enter)),
                shortcuts: input.shortcuts.clone(),
                keys: input.keys.clone(),
                shift: input.shift,
            });
        }
        click
    }

    pub(super) fn finish(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        palette: Palette,
        document_path: Option<&Path>,
        viewport: Rect,
    ) -> Option<RichAction> {
        self.show_style_tip(ui, document, viewport, palette);
        if let Some(formula) = self.completed_formula.take() {
            if !formula.path.is_empty() && let Some(gap) = self.adjacent_gap(&formula, true) {
                self.select_boundary(gap);
                ui.request_repaint();
                return None;
            }
            let next = self.regions.iter().find_map(|region| {
                ((region.block, &region.path) > (formula.block_index, &formula.path))
                    .then(|| region.edge(region.layout.lines.first()?, false))
                    .flatten()
            });
            if let Some(caret) = next {
                self.set_caret(caret);
                ui.request_repaint();
            } else if formula.path.is_empty()
                && document
                    .block_slice()
                    .get(formula.block_index + 1..)
                    .is_some_and(|blocks| {
                        blocks.iter().all(|block| {
                            block.node.as_ref().is_some_and(|node| {
                                matches!(kind(node), "annotationStore" | "documentPresentation")
                            })
                        })
                    })
            {
                return Some(RichAction::InsertBelow(formula));
            }
            return None;
        }
        if let Some(button) = self.boundary_button.filter(|button| viewport.contains(button.x + 15.0, button.y + 15.0))
            && let Some((at, after)) = &self.hovered_boundary {
            let clicked = ui.overlay(cpui::Place::At(button.x, button.y)).scroll_through().w(30.).h(30.).children(|ui| {
                ui.button("在块之间插入段落").icon(cpui::IconName::Plus).icon_only().outline()
                    .tooltip("插入段落").w(30.).metrics(30., 0., 6., 12., 18.).clicked()
            });
            if clicked {
                return Some(RichAction::WriteAtBoundary { at: at.clone(), after: *after, text: String::new(), slash: false });
            }
        } else {
            self.hovered_boundary = None;
        }
        if let Some(drag) = &self.dragging {
            if ui.input().down
                && !ui.input().cancel
                && ui.input().pointer.is_some_and(|p| drag.moved(p))
            {
                ui.set_drag_cursor(CursorIcon::Text);
            }
            let (cancel, down, released, pressed, pointer) = {
                let input = ui.input();
                (
                    input.cancel,
                    input.down,
                    input.released,
                    input.pressed,
                    input.pointer,
                )
            };
            if cancel {
                self.dragging = None;
            } else if (down || released) && !pressed {
                if let Some((x, y)) = pointer
                    && let Some(region) = self
                        .regions
                        .iter()
                        .filter(|region| {
                            viewport.h <= 0.0 || region.rect.intersect(viewport).h > 0.0
                        })
                        .min_by(|a, b| {
                            rect_distance(a.rect, x, y).total_cmp(&rect_distance(b.rect, x, y))
                        })
                    && let Some((anchor, head)) =
                        drag.extend(document, region, x, y, self.selection.as_ref())
                {
                    self.set_caret(anchor);
                    self.move_to(head, true);
                    ui.request_repaint();
                }
                if released {
                    self.dragging = None;
                }
            } else if !down {
                self.dragging = None;
            }
        }
        if self.awaiting_boundary_delete()
            && (self.input.is_none() || ui.input().pressed || ui.input().secondary
                || self.pending_boundary_rect(viewport).is_none())
        {
            self.boundary_node = None;
            ui.request_repaint();
        }
        let in_completion = self.callout_completion.under_pointer(ui.input().pointer);
        let marker_caret = self.selection.as_ref().and_then(|(from, to)| {
            (from == to
                && !self.awaiting_boundary_delete()
                && !self.annotation_body
                && self.caption_label.is_none()
                && self.slash.is_none()
                && self.dragging.is_none()
                && (self.keyboard_block.is_some() || in_completion)
                && self.input.as_ref().is_none_or(|input| !input.composing))
                .then_some(to)
        });
        self.callout_completion.sync(document, marker_caret);
        let action = self
            .keyboard(ui, document, document_path)
            .or_else(|| clipboard::complete(&mut self.pending_paste, document));
        if action.is_some() {
            self.selection_changed = false;
            return action;
        }
        if let Some(rect) = self.pending_boundary_rect(viewport) {
            Self::paint_boundary_rect(ui, rect, palette, true);
        }
        if let Some(rect) = self.selection.as_ref().and_then(|(_, head)| self.caret_rect(head))
            && (viewport.h <= 0.0 || rect.intersect(viewport).h > 0.0)
        {
            let action = if let Some(slash) = &mut self.slash {
                let chosen = slash.show(ui, rect, palette);
                if chosen.is_none() && ui.input().released {
                    self.focus = true;
                    ui.request_repaint();
                }
                chosen
            } else {
                self.callout_completion.show(ui, rect, palette, &mut self.focus)
            };
            if let Some(action) = action {
                self.slash = None;
                self.selection_changed = false;
                return Some(action);
            }
        }
        if std::mem::take(&mut self.selection_changed) {
            if let Some((at, after)) = &self.boundary {
                let block = document.block_slice().get(at.block_index)?;
                let edge = if at.path.is_empty() { if *after { block.range.end } else { block.range.start } }
                    else { document.rich_subtree_text_range(at)
                        .and_then(|(first, last)| document.source_byte_at(if *after { &last } else { &first }))
                        .or_else(|| document.source_byte_at(at)).unwrap_or(block.range.start) };
                return Some(RichAction::MoveSelection(edge..edge));
            }
            if let Some(at) = self.selected_boundary_node().filter(|_| !self.awaiting_boundary_delete()) {
                let edge = document.source_byte_at(at)
                    .unwrap_or(document.block_slice().get(at.block_index)?.range.start);
                return Some(RichAction::MoveSelection(edge..edge));
            }
            let (anchor, head) = self.selection.as_ref()?;
            let from = document.source_byte_at(anchor)?;
            let to = document.source_byte_at(head)?;
            return Some(RichAction::MoveSelection(from..to));
        }
        None
    }

    fn keyboard(
        &mut self,
        ui: &mut Ui<'_>,
        document: &Document,
        document_path: Option<&Path>,
    ) -> Option<RichAction> {
        let mut input = self.input.take()?;
        if self.suppress_delete_repeat {
            input.keys.retain(|&key| !matches!(key, Key::Backspace | Key::Delete)
                || ui.input().has_fresh_key_press(key));
            if !input.keys.is_empty() || !input.text.is_empty() || ui.input().pressed {
                self.suppress_delete_repeat = false;
            }
        }
        if let Some(node) = &self.boundary_node {
            let Some(key) = node.confirmation else {
                return self.boundary_node_input(ui, document, input, node.at.clone());
            };
            if input.keys.contains(&Key::Escape) {
                self.boundary_node = None;
                ui.take_key(Key::Escape);
                ui.request_repaint();
                return None;
            }
            if input.text.is_empty() && !input.paste && !input.composing
                && input.keys.iter().all(|pressed| *pressed == key)
            {
                if ui.input().has_fresh_key_press(key) {
                    let from = self.selection.as_ref()?.1.clone();
                    let at = self.boundary_node.take()?.at;
                    return Some(RichAction::DeleteBoundaryNode { at, from: Some(from) });
                }
                return None;
            }
            self.boundary_node = None;
            ui.request_repaint();
        }
        if let Some((at, after)) = self.boundary.clone() {
            return self.boundary_input(ui, document, input, at, after, document_path);
        }
        let (anchor, head) = self.selection.clone()?;
        let (from, to) = ordered(&anchor, &head);
        if ui.input().pressed || ui.input().secondary || input.paste || from != to {
            self.writing.clear();
        }
        let text = if self.slash.is_none() && self.caption_label.is_none() && from == to
            && let Some(query) = input.slash_query() && slash_boundary(document, from)
        {
            self.open_slash(from, query);
            ""
        } else {
            input.text.as_str()
        };
        if let Some(slash) = &mut self.slash {
            if input.composing || (input.text.is_empty() && input.keys.is_empty()) {
                return None;
            }
            let outcome = slash.update(text, &input.keys);
            ui.request_repaint();
            return match outcome {
                SlashOutcome::Active => None,
                SlashOutcome::Cancel => {
                    self.slash = None;
                    None
                }
                SlashOutcome::Apply(action) => {
                    self.slash = None;
                    Some(action)
                }
            };
        }
        if !input.composing
            && let Some(action) = super::toolbar::shortcut(
                |id| {
                    self.bindings
                        .matches_keys(&input.shortcuts, &input.keys, id)
                },
                anchor.clone(),
                head.clone(),
            )
        {
            return Some(action);
        }
        if input.keys.contains(&Key::Copy) || input.keys.contains(&Key::Cut) {
            if from != to {
                match clipboard::copy(ui, document, from, to, document_path) {
                    Ok(true) if input.keys.contains(&Key::Cut) && !input.composing => {
                        return Some(replace(from, to, ""));
                    }
                    Ok(_) => {}
                    Err(error) => return Some(RichAction::Rejected(error)),
                }
            }
            return None;
        }
        if input.paste && self.caption_label.is_none() {
            return if input.composing {
                None
            } else {
                clipboard::paste(
                    &mut self.pending_paste,
                    ui,
                    document,
                    from.clone(),
                    to.clone(),
                    input.text,
                    document_path,
                )
            };
        }
        if !input.composing && !input.committing && !input.paste && !input.shift
            && input.keys.is_empty()
            && let [shortcut] = input.shortcuts.as_slice()
            && let Some(slot) = crate::source::completion_slot(&input.text, Some(*shortcut))
            && let Some(action) = self.callout_completion.choose_number(slot)
        {
            ui.request_repaint();
            return Some(action);
        }
        if !input.text.is_empty() {
            let marks = self.marks(document, from);
            if from == to && !input.composing && self.caption_label.is_none()
                && self.pending_marks.is_none() && marks.is_empty()
                && document.recognizes_list_input(from, &input.text)
            {
                return Some(RichAction::TypeListMarker { at: head, text: input.text });
            }
            let same_run = from.block_index == to.block_index && from.path == to.path;
            if (from == to && self.pending_marks.is_some()) || (same_run && !marks.is_empty()) {
                let nodes = input
                    .text
                    .split('\n')
                    .map(|text| {
                        let mut leaf = json!({"type":"text","text":text});
                        if !marks.is_empty() {
                            leaf["marks"] = json!(marks);
                        }
                        json!({"type":"paragraph","content":[leaf]})
                    })
                    .collect();
                return Some(RichAction::PasteSelection {
                    from: from.clone(),
                    to: to.clone(),
                    nodes,
                    fallback: input.text,
                });
            }
            if !input.composing && !input.paste && self.caption_label.is_none() && !self.annotation_body {
                let continuing = from == to && self.writing.continues(document, from);
                if let Some(pair) = self.writing.pair(document, from)
                    && input.text == pair.right
                {
                    let end = pair.end.clone();
                    if pair.symmetric {
                        // Extending a delimiter run must remain possible, especially a code fence.
                        return Some(RichAction::WriteText { from: end.clone(), to: end, text: input.text, continuing: false });
                    }
                    self.move_to(end, false);
                    ui.request_repaint();
                    return None;
                }
                return Some(RichAction::WriteText { from: from.clone(), to: to.clone(), text: input.text, continuing });
            }
            return Some(replace(from, to, &input.text));
        }
        if input.composing {
            return None;
        }
        if input.insert_below {
            return Some(RichAction::InsertBelow(head));
        }
        // Repeated arrow events can arrive together when a large frame is busy.
        // All adjacent steps share this layout and publish one final selection.
        let arrows_only = input.keys.iter().all(|key| matches!(key, Key::Left | Key::Right));
        for key in input.keys {
            let (anchor, head) = self.selection.clone()?;
            let (from, to) = ordered(&anchor, &head);
            if !input.shift && from == to && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) {
                if key == Key::Right && self.leave_style_at_edge(document, &head) {
                    ui.request_repaint();
                    continue;
                }
                let after = matches!(key, Key::Right | Key::Down);
                if let Some(boundary) = self.boundary_from_text(document, &head, after) {
                    self.select_boundary(boundary);
                    ui.request_repaint();
                    return None;
                }
            }
            if !input.shift && let Some(action) = self.callout_completion.key(key) {
                ui.request_repaint();
                return match action {
                    KeyAction::Continue => None,
                    KeyAction::Choose(action) => {
                        if key == Key::Tab {
                            ui.take_key(key);
                        }
                        Some(action)
                    }
                };
            }
            let next = match key {
                Key::Escape => {
                    self.writing.clear();
                    self.dismiss_selection_toolbar = true;
                    ui.request_repaint();
                    continue;
                }
                Key::SelectAll => {
                    if let Some((start, end)) = self.select_all(&head, document) {
                        self.selection = Some((start, end));
                        self.selection_changed = true;
                        self.dismiss_selection_toolbar = false;
                        ui.request_repaint();
                    }
                    continue;
                }
                Key::Backspace | Key::Delete => {
                    if from != to {
                        return Some(replace(from, to, ""));
                    }
                    if key == Key::Backspace && let Some(pair) = self.writing.pair(document, &head) {
                        return Some(replace(&pair.start, &pair.end, ""));
                    }
                    if key == Key::Backspace && self.caption_label.is_none()
                        && let Some(at) = document.empty_rich_container(&head)
                    {
                        if !ui.input().has_fresh_key_press(key) {
                            return None;
                        }
                        if document.confirm_empty_container_removal(&at) {
                            self.boundary_node = Some(BoundaryNode { at, confirmation: Some(key), highlight_rect: None });
                            ui.request_repaint();
                            return None;
                        }
                        return Some(RichAction::DeleteBoundaryNode { at, from: Some(head) });
                    }
                    if key == Key::Backspace && document.at_rich_list_item_start(&head) {
                        return Some(RichAction::FormatSelection {
                            from: anchor,
                            to: head,
                            format: RichFormat::LiftListItem,
                        });
                    }
                    if key == Key::Backspace && self.caption_label.is_none() && document.can_join_previous_list(&head) {
                        return Some(RichAction::JoinPreviousList(head));
                    }
                    if self.caption_label.is_none()
                        && let Some(at) = document.rich_adjacent_structure(&head, key == Key::Delete)
                    {
                        if document.rich_subtree_node(&at).is_some_and(|node| kind(node) == "horizontalRule") {
                            return Some(RichAction::DeleteBoundaryNode { at, from: Some(head) });
                        }
                        if ui.input().has_fresh_key_press(key) {
                            self.boundary_node = Some(BoundaryNode { at, confirmation: Some(key), highlight_rect: None });
                            ui.request_repaint();
                        }
                        return None;
                    }
                    if key == Key::Backspace && document.empty_rich_boundary_paragraph(&head) {
                        return Some(RichAction::RemoveBoundaryParagraph(head.clone()));
                    }
                    let forward = key == Key::Delete;
                    if let Some(next) = document.rich_adjacent_cell_paragraph(&head, forward)
                        .or_else(|| self.step(&head, forward, true))
                    {
                        if head.block_index.abs_diff(next.block_index) > 1 {
                            continue;
                        }
                        let (start, end) = ordered(&head, &next);
                        return Some(replace(start, end, ""));
                    }
                    continue;
                }
                Key::Enter if self.annotation_body && !input.shift => {
                    return Some(RichAction::SubmitAnnotation);
                }
                Key::Enter if self.caption_label.is_none() => {
                    if !input.shift && from == to && let Some(kind) = document.completed_callout_marker(&head) {
                        return Some(RichAction::CompleteCallout { anchor: head.clone(), kind });
                    }
                    if !input.shift && from == to {
                        return Some(RichAction::WritingEnter(head));
                    }
                    return Some(RichAction::BreakSelection {
                        from: anchor, to: head, soft: input.shift,
                    });
                }
                Key::Enter => return Some(replace(from, to, "\n")),
                Key::Left => {
                    if from != to && !input.shift {
                        Some(from.clone())
                    } else {
                        self.step(&head, false, false)
                    }
                }
                Key::Right => {
                    if from != to && !input.shift {
                        Some(to.clone())
                    } else {
                        self.step(&head, true, false)
                    }
                }
                Key::Up => self.move_line(&head, -1),
                Key::Down => self.move_line(&head, 1),
                Key::Home => self.line_boundary(&head, false),
                Key::End => self.line_boundary(&head, true),
                _ => None,
            };
            if let Some(caret) = next {
                if from == to && !input.shift && matches!(key, Key::Left | Key::Right) {
                    self.caret_motion.arrow(key == Key::Right);
                }
                self.move_to(caret, input.shift);
                ui.request_repaint();
                if !arrows_only { break; }
            }
        }
        None
    }

    fn move_to(&mut self, caret: SemanticAnchor, extend: bool) {
        self.writing.clear();
        self.boundary_node = None;
        self.dismiss_selection_toolbar = false;
        if self
            .selection
            .as_ref()
            .is_none_or(|(_, head)| *head != caret)
        {
            self.pending_marks = None;
        }
        if extend && let Some((_, head)) = &mut self.selection {
            *head = caret;
            self.focus = true;
            self.selection_changed = true;
        } else {
            self.set_caret(caret);
        }
    }

    fn locate(&self, anchor: &SemanticAnchor) -> Option<(usize, usize, usize)> {
        self.regions
            .iter()
            .enumerate()
            .find_map(|(i, region)| region.locate(anchor).map(|(line, stop)| (i, line, stop)))
    }

    fn step(&self, anchor: &SemanticAnchor, forward: bool, deleting: bool) -> Option<SemanticAnchor> {
        let (i, row, slot) = self.locate(anchor)?;
        let region = &self.regions[i];
        let line = &region.layout.lines[row];
        let x = line.stops[slot].x;
        let stop = if forward {
            line.stops.iter().skip(slot + 1).find(|stop| {
                stop.x > x && (stop.child != line.stops[slot].child || stop.byte != line.stops[slot].byte)
            })
        } else {
            line.stops[..slot].iter().rev().find(|stop| {
                stop.x < x && (stop.child != line.stops[slot].child || stop.byte != line.stops[slot].byte)
            })
        };
        if let Some(stop) = stop {
            return Some(region.anchor(*stop));
        }
        if let Some(line) = row
            .checked_add_signed(if forward { 1 } else { -1 })
            .and_then(|row| region.layout.lines.get(row))
        {
            let next = |stop: &Stop| {
                let next = region.anchor(*stop);
                (next != *anchor).then_some(next)
            };
            return if forward {
                line.stops.iter().find_map(next)
            } else {
                line.stops.iter().rev().find_map(next)
            };
        }
        let target = self
            .regions
            .get(i.checked_add_signed(if forward { 1 } else { -1 })?)?;
        // Deletion at a cell or list boundary must not consume another container.
        if region.band != target.band || deleting && !same_text_scope(region, target) {
            return None;
        }
        let line = if forward {
            target.layout.lines.first()?
        } else {
            target.layout.lines.last()?
        };
        target.edge(line, !forward)
    }

    fn move_line(&self, anchor: &SemanticAnchor, direction: isize) -> Option<SemanticAnchor> {
        let (i, row, slot) = self.locate(anchor)?;
        let region = &self.regions[i];
        let previous = &region.layout.lines[row];
        let x = region.rect.x + previous.origin + previous.stops[slot].x;
        if let Some(line) = row
            .checked_add_signed(direction)
            .and_then(|row| region.layout.lines.get(row))
        {
            return Some(region.nearest(line, x));
        }
        let target = self.regions.iter().filter(|other| {
            other.band == region.band && if direction < 0 {
                other.rect.y + other.rect.h <= region.rect.y + 0.5
            } else {
                other.rect.y >= region.rect.y + region.rect.h - 0.5
            }
        }).min_by(|a, b| {
            let distance = |other: &Region| {
                let dy = if direction < 0 { region.rect.y - other.rect.y - other.rect.h }
                    else { other.rect.y - region.rect.y - region.rect.h };
                let dx = (other.rect.x - x).max(x - other.rect.x - other.rect.w).max(0.0);
                (dy.max(0.0), dx)
            };
            let (ay, ax) = distance(a);
            let (by, bx) = distance(b);
            ay.total_cmp(&by).then_with(|| ax.total_cmp(&bx))
        })?;
        let line = if direction < 0 {
            target.layout.lines.last()?
        } else {
            target.layout.lines.first()?
        };
        Some(target.nearest(line, x))
    }

    fn line_boundary(&self, anchor: &SemanticAnchor, end: bool) -> Option<SemanticAnchor> {
        let (i, row, _) = self.locate(anchor)?;
        let region = &self.regions[i];
        region.edge(&region.layout.lines[row], end)
    }

    fn select_all(
        &self,
        head: &SemanticAnchor,
        document: &Document,
    ) -> Option<(SemanticAnchor, SemanticAnchor)> {
        let (i, _, _) = self.locate(head)?;
        let region = &self.regions[i];
        if region.path.is_empty() {
            // The first or last editable paragraph can be inside a list or quote,
            // including one that hasn't been mounted by the virtual view yet.
            let mut ranges = (0..document.block_slice().len())
                .filter_map(|i| document.rich_block_text_range(i));
            if let Some((start, end)) = ranges.next() {
                return Some((start, ranges.next_back().map_or(end, |(_, end)| end)));
            }
        }
        let mut group = self
            .regions
            .iter()
            .filter(|other| same_text_scope(region, other));
        let first = group.next()?;
        let last = group.next_back().unwrap_or(first);
        Some((
            first.edge(first.layout.lines.first()?, false)?,
            last.edge(last.layout.lines.last()?, true)?,
        ))
    }
}

fn node_at<'a>(document: &'a Document, anchor: &SemanticAnchor) -> Option<&'a Value> {
    node_at_path(document, anchor.block_index, &anchor.path)
}

fn node_at_path<'a>(document: &'a Document, block: usize, path: &[usize]) -> Option<&'a Value> {
    let mut node = document.block_slice().get(block)?.node.as_ref()?;
    for &index in path {
        node = children(node).get(index)?;
    }
    Some(node)
}

fn slash_boundary(document: &Document, anchor: &SemanticAnchor) -> bool {
    let Some(node) = node_at(document, anchor) else {
        return anchor.byte_in_value == 0;
    };
    let Some(text) = node["text"].as_str() else {
        return anchor.byte_in_value == 0;
    };
    text.get(..anchor.byte_in_value)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(char::is_whitespace)
}

pub(super) fn paragraph_edge(block: usize, nodes: &[Value], end: bool) -> SemanticAnchor {
    let index = if end {
        nodes.len().saturating_sub(1)
    } else {
        0
    };
    let byte = if end {
        nodes.get(index).map_or(0, |node| match kind(node) {
            "hardBreak" => 1,
            "mathInline" => attr(node, "latex").len().max(1),
            _ => node["text"].as_str().map_or(0, str::len),
        })
    } else {
        0
    };
    SemanticAnchor {
        block_index: block,
        path: (!nodes.is_empty()).then_some(index).into_iter().collect(),
        byte_in_value: byte,
    }
}

impl Region {
    fn selected_stops(
        &self,
        line: &Line,
        (from, to): (&SemanticAnchor, &SemanticAnchor),
    ) -> Option<(usize, usize, bool)> {
        let start = line.stops.iter().position(|stop| self.compare(*stop, from) != Ordering::Less)?;
        let end = line.stops.iter().rposition(|stop| self.compare(*stop, to) != Ordering::Greater)?;
        let extends = self.compare(*line.stops.last()?, to) == Ordering::Less;
        (start <= end).then_some((start, end, extends))
    }

    fn anchor(&self, stop: Stop) -> SemanticAnchor {
        let mut path = self.path.clone();
        path.extend(stop.child);
        SemanticAnchor {
            block_index: self.block,
            path,
            byte_in_value: stop.byte,
        }
    }

    fn compare(&self, stop: Stop, anchor: &SemanticAnchor) -> Ordering {
        self.block
            .cmp(&anchor.block_index)
            .then_with(|| {
                self.path
                    .iter()
                    .copied()
                    .chain(stop.child)
                    .cmp(anchor.path.iter().copied())
            })
            .then_with(|| stop.byte.cmp(&anchor.byte_in_value))
    }

    fn hit(&self, x: f32, y: f32) -> SemanticAnchor {
        let line = ((y - self.rect.y) / self.layout.line_height).max(0.0) as usize;
        self.nearest(&self.layout.lines[line.min(self.layout.lines.len() - 1)], x)
    }

    fn child_at(&self, x: f32, y: f32) -> Option<usize> {
        self.span_at(x, y).map(|(index, _)| index)
    }

    fn span_at(&self, x: f32, y: f32) -> Option<(usize, Rect)> {
        let row = ((y - self.rect.y) / self.layout.line_height).max(0.0) as usize;
        let line = self.layout.lines.get(row)?;
        let x = x - self.rect.x - line.origin;
        line.fragments.iter().find_map(|fragment| {
            let start = line.stops[*fragment.stops.start()].x;
            let end = line.stops[*fragment.stops.end()].x;
            (start..end).contains(&x).then(|| {
                let height = self.layout.line_height;
                (fragment.child, Rect::new(self.rect.x + line.origin + start,
                    self.rect.y + row as f32 * height, end - start, height))
            })
        })
    }

    fn edge(&self, line: &Line, end: bool) -> Option<SemanticAnchor> {
        let stop = if end {
            line.stops.last()?
        } else {
            line.stops.first()?
        };
        Some(self.anchor(*stop))
    }

    fn nearest(&self, line: &Line, x: f32) -> SemanticAnchor {
        let x = x - self.rect.x - line.origin;
        let i = line
            .stops
            .partition_point(|stop| stop.x < x)
            .min(line.stops.len() - 1);
        let stop = if i > 0 && (line.stops[i - 1].x - x).abs() <= (line.stops[i].x - x).abs() {
            line.stops[i - 1]
        } else {
            line.stops[i]
        };
        self.anchor(stop)
    }

    fn locate(&self, anchor: &SemanticAnchor) -> Option<(usize, usize)> {
        if !in_paragraph(anchor, self.block, &self.path) {
            return None;
        }
        let child = anchor.path.get(self.path.len()).copied();
        self.layout
            .lines
            .iter()
            .enumerate()
            .find_map(|(row, line)| {
                line.stops
                    .iter()
                    .position(|stop| stop.child == child && stop.byte == anchor.byte_in_value)
                    .map(|slot| (row, slot))
            })
    }

    fn paint(
        &self,
        p: &mut Painter<'_>,
        nodes: &[Value],
        style: TextStyle<'_>,
        palette: Palette,
        formulas: &[Formula],
        selection: Option<&(SemanticAnchor, SemanticAnchor)>,
        pointer: Option<(f32, f32)>,
        finding: bool,
        moved: bool,
        overlay: Option<InlineOverlay<'_>>,
        motion: &mut crate::caret::Motion,
    ) {
        // The legacy Windows WebView blends its text highlight over the content surface.
        let selection_background = if finding {
            palette.search_active
        } else {
            Color::hex(0x0041c5).alpha(0.8)
        };
        let selection_foreground = Color::hex(if finding && !palette.amber { 0 } else { 0xffffff });
        let height = self.layout.line_height;
        let selected = selection
            .filter(|(anchor, head)| anchor != head)
            .map(|(a, b)| ordered(a, b));
        let composition = p.ime().filter(|ime| !ime.preedit().is_empty());
        let caret = selection
            .filter(|_| !finding && p.response().focused())
            .and_then(|(_, head)| {
                let at = self.locate(head)?;
                // Only the focused paragraph receives IME events. Within that
                // paragraph a replacement starts at the earlier selection edge.
                Some(match (composition, selected) {
                    (Some(_), Some((start, _))) => self.locate(start).unwrap_or(at),
                    _ => at,
                })
            });
        let hovered = pointer.filter(|&(x, y)| self.rect.contains(x, y))
            .and_then(|(x, y)| self.child_at(x, y));
        let focused = caret.and_then(|(row, slot)| self.layout.lines[row].stops[slot].child);
        for (row, line) in self.layout.lines.iter().enumerate() {
            let y = row as f32 * height;
            let selected_stops = selected.and_then(|range| self.selected_stops(line, range));
            let fragments = line.fragments.iter().map(|fragment| {
                let node = &nodes[fragment.child];
                (fragment, node, style.base.with_marks(node, palette))
            });
            for (fragment, node, run) in fragments.clone() {
                if kind(node) != "mathInline"
                    && let Some(background) = run.background
                {
                    let start = line.stops[*fragment.stops.start()].x;
                    let end = line.stops[*fragment.stops.end()].x;
                    p.rounded(
                        Rect::new(line.origin + start, y, end - start, height - 1.0),
                        2.0,
                        background,
                    );
                }
            }
            if let Some((start, end, extends)) = selected_stops {
                let start = line.stops[start].x;
                let width = line.stops[end].x - start + if extends { 5.0 } else { 0.0 };
                if width > 0.0 {
                    p.rect(
                        Rect::new(line.origin + start, y, width, height),
                        selection_background,
                    );
                }
            }
            for (fragment, node, run) in fragments {
                let start = *fragment.stops.start();
                let end = *fragment.stops.end();
                let (selected_start, selected_end) = selected_stops
                    .map(|(first, last, _)| (start.max(first), end.min(last)))
                    .filter(|(first, last)| first < last)
                    .unwrap_or((end, end));
                let masked = run.concealed && Some(fragment.child) != hovered && Some(fragment.child) != focused;
                if kind(node) == "mathInline" {
                    if formula(formulas, fragment.child).is_none() {
                        let font = Font::mono(run.size);
                        let top = y + (height - p.font_line_height(font)) * 0.5;
                        p.text(
                            font,
                            (line.origin + line.stops[start].x, top),
                            attr(node, "latex"),
                            if selected_start < selected_end {
                                selection_foreground
                            } else {
                                palette.muted
                            },
                        );
                    }
                    if masked {
                        let left = line.stops[start].x;
                        p.blur(Rect::new(line.origin + left, y, line.stops[end].x - left, height), 4.);
                    }
                    continue;
                }
                let text = &node["text"].as_str().unwrap_or_default()[fragment.start..fragment.end];
                let font = font(run);
                let top = y + (height - p.font_line_height(font)) * 0.5;
                if let Some(InlineOverlay::Math(source, colors)) = overlay
                    && source.child == fragment.child
                {
                    source.paint(p, line, fragment, font, top, colors, palette, selected_start..selected_end, selection_foreground);
                    continue;
                }
                for (first, last, color) in [
                    (start, selected_start, run.color),
                    (selected_start, selected_end, selection_foreground),
                    (selected_end, end, run.color),
                ] {
                    if first == last {
                        continue;
                    }
                    let range = first..last;
                    let first = line.stops[first];
                    let last = line.stops[last];
                    let x = line.origin + first.x;
                    let end_x = line.origin + last.x;
                    if range == (start..end) {
                        p.text(font, (x, top), text, color);
                    } else {
                        // A selection changes ink only. Preserve punctuation
                        // squeezing, ligatures and font fallback at both edges.
                        let origin = line.origin + line.stops[start].x;
                        let left = if range.start == start { 0. } else { x };
                        let right = if range.end == end { p.size().0 } else { end_x };
                        p.text_clipped_x(font, (origin, top), text, color, left..right);
                    }
                    if run.underline {
                        let baseline = top + run.size + 1.0;
                        p.line((x, baseline), (end_x, baseline), 1.0, color);
                    } else if self.layout.dotted.contains(&fragment.child) {
                        let baseline = (y + (height + run.size) * 0.5 + 2.).min(y + height - 1.);
                        let mut dot = x;
                        while dot < end_x {
                            p.rounded(Rect::new(dot, baseline, 1.2, 1.2), 0.6, palette.faint);
                            dot += 3.;
                        }
                    }
                    if run.strike {
                        let strike_y = top + run.size * 0.60;
                        p.line((x, strike_y), (end_x, strike_y), 1.0, color);
                    }
                }
                if masked {
                    let mut mask = |a: usize, b: usize| {
                        if a < b {
                            let left = line.stops[a].x;
                            p.blur(Rect::new(line.origin + left, y, line.stops[b].x - left, height), 4.);
                        }
                    };
                    if finding && selected_start < selected_end {
                        mask(start, selected_start);
                        mask(selected_end, end);
                    } else {
                        mask(start, end);
                    }
                }
            }
            if let Some((_, slot)) = caret.filter(|(line, _)| *line == row) {
                let mut x = line.origin + line.stops[slot].x;
                // Preview the command at the insertion point without adding a
                // document transaction for each letter or shifting anchor bytes.
                if let Some(InlineOverlay::Slash(query)) = overlay {
                    let f = font(style.base);
                    let text = format!("/{query}");
                    let w = p.measure(f, &text);
                    let top = y + (height - p.font_line_height(f)) * 0.5;
                    let start = x.min(self.rect.w - w - 2.);
                    if start < x || slot + 1 < line.stops.len() {
                        p.rect(Rect::new(start, y, w + 1., height), palette.paper);
                    }
                    p.text(f, (start, top), &text, palette.ink);
                    x = start + w;
                }
                let f = line.stops[slot].child.map_or_else(
                    || font(style.base),
                    |child| font(style.base.with_marks(&nodes[child], palette)),
                );
                if let Some(ime) = composition {
                    let preedit = ime.preedit();
                    let font_height = p.font_line_height(f);
                    let top = y + (height - font_height) * 0.5;
                    let w = p.measure(f, preedit);
                    p.rect(Rect::new(x, y, w, height), palette.paper);
                    p.text(f, (x, top), preedit, palette.ink);
                    p.line(
                        (x, top + font_height - 1.0),
                        (x + w, top + font_height - 1.0),
                        1.0,
                        palette.accent,
                    );
                    x += p.measure(f, crate::caret::preedit_prefix(ime));
                }
                let rect = crate::caret::rect(p, f, x, y, height, 0.0..self.rect.w);
                if selected.is_none() || composition.is_some() {
                    motion.draw(p, rect, height, 0.0..self.rect.w, palette, moved);
                }
                p.ime_caret(rect);
            }
        }
    }
}

/// Match the editable canvas's wrapping and baseline before opening a caption.
pub(super) fn caption_preview(
    ui: &mut Ui<'_>,
    version: u64,
    nodes: &[Value],
    label: &str,
    style: TextStyle<'_>,
    palette: Palette,
    interactive: bool,
) -> Option<String> {
    let layout = Layout::for_canvas(ui, version, nodes, style, palette, &[], Vec::new(), None);
    let height = layout.lines.len() as f32 * layout.line_height;
    let pointer = if interactive { ui.input().pointer } else { None };
    let mut span = None;
    let canvas = ui.canvas(Sizing::FILL, height);
    let canvas = if interactive {
        canvas.aria_role(cpui::accesskit::Role::Label).aria_label(label)
    } else {
        canvas
    };
    let response = canvas.paint(|p| {
        let region = Region {
            block: 0,
            band: 0,
            path: Vec::new(),
            rect: p.response().rect(),
            layout,
        };
        if let Some((x, y)) = pointer.filter(|_| p.response().hovered()) {
            span = region.span_at(x, y);
        }
        region.paint(
            p,
            nodes,
            style,
            palette,
            &[],
            None,
            pointer,
            false,
            false,
            None,
            &mut crate::caret::Motion::default(),
        );
    });
    if interactive && response.hovered() {
        ui.hover_region(&response, span.map_or_else(Rect::default, |(_, rect)| rect));
        if let Some(link) =
            span.and_then(|(child, _)| style.base.with_marks(&nodes[child], palette).link)
        {
            ui.tooltip(&response, link);
            if ui.input().command {
                ui.set_cursor(CursorIcon::Pointer);
                if response.clicked() {
                    return Some(link.into());
                }
            }
        }
    }
    None
}

/// Compute rows for selectable read-only labels so a change in weight or a
/// link can't strand punctuation.
pub(super) fn text_rows<'a>(
    ui: &mut Ui<'_>,
    nodes: &'a [Value],
    style: TextStyle<'_>,
    palette: Palette,
) -> Vec<Vec<(&'a Value, &'a str)>> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    type Cuts = Arc<Vec<Vec<(usize, std::ops::Range<usize>)>>>;
    let width = ui.available_width().max(1.);
    // A carousel can replace a caption without changing the document revision.
    let mut key = DefaultHasher::new();
    (width.to_bits(), style.font_revision, style.base.size.to_bits()).hash(&mut key);
    for node in nodes {
        let run = style.base.with_marks(node, palette);
        (kind(node), node["text"].as_str(), run.bold, run.mono, run.italic).hash(&mut key);
    }
    let key = key.finish();
    let cached = ui.local_mut(
        "rich-static-lines",
        || None::<(u64, Cuts)>,
        |slot| slot.as_ref().filter(|(id, _)| *id == key).map(|(_, v)| Arc::clone(v)),
    );
    let cuts = cached.unwrap_or_else(|| {
        let layout = Layout::measure(ui, nodes, style, palette, width, &[], &[], false);
        let cuts: Cuts = Arc::new(layout.lines.into_iter().map(|line| {
            line.fragments.into_iter().map(|f| (f.child, f.start..f.end)).collect()
        }).collect());
        ui.local_mut("rich-static-lines", || None, |slot| *slot = Some((key, Arc::clone(&cuts))));
        cuts
    });
    cuts.iter().map(|row| row.iter().map(|(child, range)| {
        let node = &nodes[*child];
        (node, &node["text"].as_str().unwrap_or_default()[range.clone()])
    }).collect()).collect()
}

impl Layout {
    /// Editors and their previews share line breaks, baselines and measured
    /// heights, including the first layout pass after the document changes.
    fn for_canvas(
        ui: &mut Ui<'_>,
        document: u64,
        nodes: &[Value],
        style: TextStyle<'_>,
        palette: Palette,
        formulas: &[Formula],
        gaps: Vec<super::markers::Gap>,
        formula_source: Option<(usize, String)>,
    ) -> Arc<Self> {
        let width = ui.available_width().max(1.0);
        let key = LayoutKey {
            document, gaps, formula_source,
            width: width.to_bits(),
            size: style.base.size.to_bits(),
            colors: [style.base.color, palette.link, palette.inline_code_ink],
            line_height: style.line_height().to_bits(),
            font_revision: style.font_revision,
            formulas: formulas.iter().map(|formula| {
                let (w, h) = formula.bitmap.logical_size;
                (formula.child, w.to_bits(), h.to_bits())
            }).collect(),
        };
        let cached = ui.local_mut(
            "rich-text-layout",
            || None::<(LayoutKey, Arc<Layout>)>,
            |slot| slot.as_ref().filter(|(prior, _)| *prior == key)
                .map(|(_, layout)| Arc::clone(layout)),
        );
        cached.unwrap_or_else(|| {
            let layout = Arc::new(Self::measure(
                ui, nodes, style, palette, width, formulas, &key.gaps, true,
            ));
            ui.local_mut("rich-text-layout", || None, |slot| {
                *slot = Some((key, Arc::clone(&layout)));
            });
            ui.request_repaint();
            layout
        })
    }

    fn measure(
        ui: &Ui<'_>,
        nodes: &[Value],
        style: TextStyle<'_>,
        palette: Palette,
        width: f32,
        formulas: &[Formula],
        gaps: &[super::markers::Gap],
        compact_marks: bool,
    ) -> Self {
        let paragraph = wrapping::paragraph(nodes);
        let mut rows = wrapping::rows(width, &paragraph);
        let mut gaps = gaps;
        // Keep the endpoint and its badges on the same line. The caret stop
        // stays at the end of the text, before the reserved visual space.
        fn take_gap(gaps: &mut &[super::markers::Gap], child: usize, byte: usize) -> f32 {
            let mut width = 0.;
            while let Some((gap, rest)) = gaps.split_first() {
                if (gap.child, gap.byte) > (child, byte) {
                    break;
                }
                if (gap.child, gap.byte) == (child, byte) {
                    width += gap.width;
                }
                *gaps = rest;
            }
            width
        }
        for (child, node) in nodes.iter().enumerate() {
            let leading = take_gap(&mut gaps, child, 0);
            if leading > 0. {
                rows.stop(child, 0, leading);
            }
            if kind(node) == "hardBreak" {
                rows.newline(child, 0, 1);
                rows.stop(child, 1, take_gap(&mut gaps, child, 1));
                continue;
            }
            if kind(node) == "mathInline" {
                let latex = attr(node, "latex");
                let end = latex.len().max(1);
                let gap = take_gap(&mut gaps, child, end);
                let max_height = style.line_height() - 3.0;
                let advance = formula(formulas, child)
                    .map_or_else(
                        || ui.measure_text(Font::mono(style.base.size), latex).max(8.0),
                        |formula| {
                            let (w, h) = formula.bitmap.logical_size;
                            w * (max_height / h.max(1.0)).min(1.0)
                        },
                    )
                    .min((width - gap).max(1.));
                rows.formula(child, end, advance, gap);
                continue;
            }
            let text = node["text"].as_str().unwrap_or_default();
            let run = style.base.with_marks(node, palette);
            let f = font(run);
            rows.prose_em = if compact_marks && !run.mono { run.size } else { f32::INFINITY };
            let advances = ui.grapheme_advances(f, text);
            for ((offset, grapheme), advance) in text.grapheme_indices(true).zip(advances) {
                let end = offset + grapheme.len();
                let gap = take_gap(&mut gaps, child, end);
                if matches!(grapheme, "\n" | "\r\n" | "\r") {
                    rows.newline(child, offset, grapheme.len());
                    if end == text.len() || gap > 0. {
                        rows.stop(child, end, gap);
                    }
                } else {
                    rows.add(grapheme, child, offset, end, advance.max(0.), gap);
                }
            }
            if text.is_empty() {
                rows.stop(child, 0, 0.);
            }
        }
        let mut lines = rows.finish();
        for line in &mut lines {
            line.origin = match style.alignment {
                "center" => (width - line.width).max(0.0) * 0.5,
                "right" => (width - line.width).max(0.0),
                _ => 0.0,
            };
            if style.alignment == "justify" && line.wrapped {
                line.justify(nodes, width);
            }
        }
        Self {
            dotted: super::annotations::short_references(nodes),
            lines,
            line_height: style.line_height(),
        }
    }

    fn draw_formulas(&self, ui: &mut Ui<'_>, formulas: &[Formula], nodes: &[Value]) {
        if formulas.is_empty() {
            return;
        }
        for (row, line) in self.lines.iter().enumerate() {
            for fragment in &line.fragments {
                let Some(formula) = formula(formulas, fragment.child) else {
                    continue;
                };
                let start = line.stops[*fragment.stops.start()].x;
                let end = line.stops[*fragment.stops.end()].x;
                let width = end - start;
                let (w, h) = formula.bitmap.logical_size;
                let height = width * h / w.max(1.0);
                let y = row as f32 * self.line_height + (self.line_height - height) * 0.5;
                // Keep image layout out of the text flow. The transparent canvas
                // above the image owns the text selection and both atom edges.
                ui.key(("inline-formula", formula.child), |ui| {
                    ui.column()
                        .w(0)
                        .h(0)
                        .offset(line.origin + start, y)
                        .children(|ui| {
                            ui.image(&formula.bitmap.bitmap)
                                .size(width, height)
                                .alt(attr(&nodes[formula.child], "latex"));
                        });
                });
            }
        }
    }
}

impl Line {
    fn justify(&mut self, nodes: &[Value], width: f32) {
        let extra = width - self.width;
        if extra <= 0.0 {
            return;
        }
        let mut spaces = Vec::new();
        let mut ideographic_gaps = Vec::new();
        let mut preceding_ideograph = None;
        let mut last_content = 0;
        for fragment in &self.fragments {
            let Some(text) = nodes[fragment.child]["text"].as_str() else {
                last_content = *fragment.stops.end();
                preceding_ideograph = None;
                continue;
            };
            for index in (*fragment.stops.start() + 1)..=*fragment.stops.end() {
                let value = &text[self.stops[index - 1].byte..self.stops[index].byte];
                let ideograph = value
                    .chars()
                    .next()
                    .is_some_and(|ch| matches!(ch as u32, 0x3400..=0x9fff | 0x20000..=0x323af));
                if ideograph && let Some(prior) = preceding_ideograph {
                    ideographic_gaps.push(prior);
                }
                preceding_ideograph = ideograph.then_some(index);
                if value == " " {
                    spaces.push(index);
                } else {
                    last_content = index;
                }
            }
        }
        spaces.retain(|&index| index < last_content);
        if spaces.is_empty() {
            spaces = ideographic_gaps;
        }
        if spaces.is_empty() {
            return;
        }
        let advance = extra / spaces.len() as f32;
        let mut breaks = spaces.iter().copied().peekable();
        let mut offset = 0.0;
        for (index, stop) in self.stops.iter_mut().enumerate() {
            if breaks.peek() == Some(&index) {
                breaks.next();
                offset += advance;
            }
            stop.x += offset;
        }
        let mut breaks = spaces.into_iter().peekable();
        let mut parts = Vec::new();
        for fragment in self.fragments.drain(..) {
            let end = *fragment.stops.end();
            let mut start = *fragment.stops.start();
            while let Some(&index) = breaks.peek().filter(|&&index| index <= end) {
                breaks.next();
                if index > start && index < end {
                    parts.push(Fragment {
                        child: fragment.child,
                        start: self.stops[start].byte,
                        end: self.stops[index].byte,
                        stops: start..=index,
                    });
                    start = index;
                }
            }
            parts.push(Fragment {
                child: fragment.child,
                start: self.stops[start].byte,
                end: fragment.end,
                stops: start..=end,
            });
        }
        self.fragments = parts;
        self.width = width;
    }

    fn append(&mut self, child: usize, start: usize, end: usize, advance: f32) {
        if self.fragments.last().is_none_or(|last| last.child != child)
            || self.stops.last().is_some_and(|stop| stop.x != self.width) {
            let index = self.stops.len();
            self.stops.push(Stop {
                child: Some(child),
                byte: start,
                x: self.width,
            });
            self.fragments.push(Fragment {
                child,
                start,
                end,
                stops: index..=index,
            });
        }
        self.width += advance;
        self.stops.push(Stop {
            child: Some(child),
            byte: end,
            x: self.width,
        });
        let fragment = self.fragments.last_mut().unwrap();
        fragment.end = end;
        fragment.stops = *fragment.stops.start()..=self.stops.len() - 1;
    }
}

pub(super) fn supported(nodes: &[Value]) -> bool {
    nodes.iter().all(|node| {
        matches!(kind(node), "text" | "hardBreak" | "mathInline")
            && (kind(node) != "mathInline" || !node["marks"]
                .as_array()
                .is_some_and(|marks| marks.iter().any(|mark| kind(mark) == "conceal")))
    })
}

fn formula(items: &[Formula], child: usize) -> Option<&Formula> {
    items
        .binary_search_by_key(&child, |formula| formula.child)
        .ok()
        .map(|i| &items[i])
}

pub(super) fn anchor_at(document: &Document, byte: usize) -> Option<SemanticAnchor> {
    // Source byte zero may name an invisible store. Opening a note must put
    // formatting commands and the initial caret on the same visible block.
    if byte == 0 {
        let blocks = document.block_slice();
        let hidden = blocks.iter().take_while(|block| block.node.as_ref().is_some_and(|node|
            matches!(kind(node), "annotationStore" | "documentPresentation")
        )).count();
        if hidden > 0 {
            let block = blocks.get(hidden)?;
            let (path, byte_in_value) = block.semantic_anchor_at(block.range.start)?;
            return Some(SemanticAnchor { block_index: hidden, path, byte_in_value });
        }
    }
    document.semantic_anchor_at(byte).or_else(|| {
        document.block_slice().is_empty().then_some(SemanticAnchor {
            block_index: 0,
            path: Vec::new(),
            byte_in_value: 0,
        })
    })
}

fn same_text_scope(a: &Region, b: &Region) -> bool {
    // Separate nested paragraphs keep their own block structure.
    (a.path.is_empty() && b.path.is_empty()) || (a.block == b.block && a.path == b.path)
}

fn in_paragraph(anchor: &SemanticAnchor, block: usize, path: &[usize]) -> bool {
    anchor.block_index == block
        && anchor.path.starts_with(path)
        && anchor.path.len() <= path.len() + 1
}

fn compare(a: &SemanticAnchor, b: &SemanticAnchor) -> Ordering {
    (a.block_index, &a.path, a.byte_in_value).cmp(&(b.block_index, &b.path, b.byte_in_value))
}

fn ordered<'a>(
    a: &'a SemanticAnchor,
    b: &'a SemanticAnchor,
) -> (&'a SemanticAnchor, &'a SemanticAnchor) {
    if compare(a, b) == Ordering::Greater {
        (b, a)
    } else {
        (a, b)
    }
}

fn replace(from: &SemanticAnchor, to: &SemanticAnchor, text: &str) -> RichAction {
    RichAction::ReplaceSelection {
        from: from.clone(),
        to: to.clone(),
        text: text.to_owned(),
    }
}

fn rect_distance(rect: Rect, x: f32, y: f32) -> f32 {
    let dx = (rect.x - x).max(x - (rect.x + rect.w)).max(0.0);
    let dy = (rect.y - y).max(y - (rect.y + rect.h)).max(0.0);
    dx * dx + dy * dy
}

fn font(style: Style<'_>) -> Font {
    let font = if style.mono {
        Font::mono(style.size)
    } else {
        Font::new(cpui::FontKind::Custom(0), style.size)
    };
    let font = if style.bold { font.bold() } else { font };
    if style.italic { font.italic() } else { font }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    #[test]
    fn number_key_changes_the_visual_inline_command_without_adding_a_group() {
        let mut document = Document::open(Format::Markdown, "前");
        let (_, at) = document.rich_block_text_range(0).unwrap();
        let at = document.replace_rich_selection(&at, &at, r" \blur{} 后").unwrap();
        let run = document.writing_text(&at, 1024, 0).unwrap();
        let caret = run.anchor(r"前 \b".len());
        let expected_from = run.anchor(r"前 \".len());
        let expected_to = run.anchor(r"前 \blur".len());

        let mut pane = Pane { view: RichView::new(), document, action: None };
        pane.view.restore_selection(pane.document.revision(), (caret.clone(), caret));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 420., 1.5).unwrap();
        for _ in 0..4 {
            cx.frame(&mut target, &mut pane);
        }
        cx.input.push_shortcut(Shortcut::new('1'));
        cx.input.text.push('1');
        cx.frame(&mut target, &mut pane);
        let Some(RichAction::WriteText { from, to, text, .. }) = pane.action.take() else {
            panic!("the first numbered completion must apply a command");
        };
        assert_eq!((from.clone(), to.clone(), text.as_str()), (expected_from, expected_to, "b"));
        let caret = pane.document.replace_rich_selection(&from, &to, &text).unwrap();
        assert_eq!(pane.document.writing_input_line(&caret).as_deref(), Some(r"前 \b{} 后"));
    }

    #[test]
    fn backspace_at_list_start_lifts_the_row_but_inside_text_deletes_a_character() {
        let source = "- [ ] 前\n- [x] 任务";
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            action: None,
        };
        let start = source.find("任务").unwrap();
        let inside = pane.document.semantic_anchor_at(start + "任".len()).unwrap();
        pane.view.restore_selection(pane.document.revision(), (inside.clone(), inside));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 420., 1.).unwrap();
        for _ in 0..3 {
            cx.frame(&mut target, &mut pane);
        }
        cx.input.keys.push(Key::Backspace);
        cx.frame(&mut target, &mut pane);
        let Some(RichAction::ReplaceSelection { from, to, text }) = pane.action.take() else {
            panic!("Backspace within an item must delete text");
        };
        assert!(text.is_empty());
        assert_eq!(pane.document.source_byte_at(&from), Some(start));
        assert_eq!(pane.document.source_byte_at(&to), Some(start + "任".len()));
        pane.view.restore_selection(0, (from.clone(), from));
        cx.frame(&mut target, &mut pane);
        cx.input.keys.push(Key::Backspace);
        cx.frame(&mut target, &mut pane);
        let Some(RichAction::FormatSelection { from, to, format }) = pane.action.take() else {
            panic!("Backspace at the start must remove the checkbox");
        };
        assert_eq!(from, to);
        assert_eq!(format, RichFormat::LiftListItem);
        let (caret, _) = pane.document.format_rich_selection(&from, &to, format).unwrap();
        assert_eq!(caret, pane.document.rich_block_text_range(1).unwrap().0);
        assert_eq!(pane.document.source(), "- [ ] 前\n\n任务");
    }

    #[test]
    fn keyboard_selection_and_one_edit_cross_the_former_page_boundary() {
        let source = (0..160)
            .map(|row| format!("第 {row:03} 段 abcdef"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let byte = source.find("055").unwrap() + 1;
        pane.view.scroll_to_source(byte);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(680.0, 420.0, 1.0).unwrap();
        for _ in 0..6 {
            cx.frame(&mut target, &mut pane);
        }
        let (first, _) = pane.view.editor.selection().unwrap();
        assert_eq!(first.block_index, 55);
        cx.input.shift = true;
        cx.input.keys.push(Key::Down);
        cx.frame(&mut target, &mut pane);
        let (first, last) = pane.view.editor.selection().unwrap().clone();
        assert_eq!((first.block_index, last.block_index), (55, 56));
        for _ in 0..3 {
            cx.frame(&mut target, &mut pane);
        }
        cx.input.shift = false;
        let before = pane.view.scroll.offset;
        cx.input.pointer = Some((657.0, 260.0));
        cx.input.scroll = 2_600.0;
        for _ in 0..4 {
            cx.frame(&mut target, &mut pane);
        }
        assert!(pane.view.scroll.offset > before + 1_500.0);
        assert!(pane.view.editor.keyboard_block().is_some());
        cx.input.text.push_str("合并");
        cx.frame(&mut target, &mut pane);
        let Some(RichAction::WriteText { from, to, text, .. }) = pane.action.take() else {
            panic!("selected text across former page must be editable");
        };
        assert_eq!((from.clone(), to.clone()), (first, last));
        pane.document
            .replace_rich_selection(&from, &to, &text)
            .unwrap();
        assert!(pane.document.source().contains("合并"));
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), source);
    }

    #[test]
    fn table_tools_follow_a_caret_inside_the_current_table_without_hover() {
        let source = "Before\n\n| First | Second |\n| --- | --- |\n| Value | Other |\n";
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640.0, 420.0, 2.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let tools_present = |context: &Context| {
            context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("表格样式"))
        };
        assert!(!tools_present(&context));
        let caret = pane
            .document
            .semantic_anchor_at(source.find("Value").unwrap() + 1)
            .unwrap();
        pane.view.restore_selection(0, (caret.clone(), caret));
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        assert!(tools_present(&context));
    }

    #[test]
    fn rich_ime_preedit_keeps_cross_paragraph_selection_until_one_commit() {
        let source = "左甲\n\n乙右";
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            action: None,
        };
        let start = pane.document.semantic_anchor_at("左".len()).unwrap();
        let end = pane.document.semantic_anchor_at("左甲\n\n乙".len()).unwrap();
        pane.view.restore_selection(0, (start.clone(), end.clone()));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640.0, 420.0, 2.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        pane.action = None;
        let original_version = pane.document.revision();
        context.input.preedit = "zhong".into();
        context.input.preedit_cursor = Some((2, 2));
        let composing = context.frame(&mut target, &mut pane);
        assert!(composing.ime);
        assert!(pane.action.is_none());
        assert_eq!(pane.document.revision(), original_version);
        assert_eq!(pane.view.editor.selection(), Some(&(start.clone(), end.clone())));
        context.input.preedit.clear();
        context.input.preedit_cursor = None;
        context.input.text.push_str("中");
        context.frame(&mut target, &mut pane);
        let Some(RichAction::WriteText { from, to, text, .. }) = pane.action.take() else {
            panic!("IME commit must produce one replacement");
        };
        assert_eq!((from.clone(), to.clone()), (start, end));
        pane.document.replace_rich_selection(&from, &to, &text).unwrap();
        assert_eq!(pane.document.source(), "左中右");
        context.frame(&mut target, &mut pane);
        assert!(!matches!(
            pane.action,
            Some(RichAction::WriteText { .. } | RichAction::ReplaceSelection { .. })
        ));
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), source);
    }

    #[test]
    fn switching_from_nested_table_source_centers_the_rich_caret() {
        let source = format!(
            "{}| 指标 | 数值 |\n| --- | --- |\n| 目标内容 | 一 |\n\n{}",
            "上文\n\n".repeat(17),
            "下文\n\n".repeat(18),
        );
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut canvas = Offscreen::new(620.0, 420.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut canvas, &mut pane);
        }
        let offset = source.find("目标内容").unwrap() + "目标".len();
        let anchor = pane.document.semantic_anchor_at(offset).unwrap();
        pane.view.scroll_to_source(offset);
        for _ in 0..5 {
            context.frame(&mut canvas, &mut pane);
        }
        let caret = pane.view.editor.caret_rect(&anchor).unwrap();
        assert!(
            (caret.y + caret.h * 0.5 - 200.0).abs() < 22.0,
            "caret at {caret:?}"
        );
    }

    #[test]
    fn slash_hover_and_keyboard_share_the_active_submenu_and_keep_the_query_local() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::empty(Format::Markdown),
            action: None,
        };
        pane.view.focus_at_source(&pane.document, 0);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(760., 520., 1.).unwrap();
        for _ in 0..3 { cx.frame(&mut target, &mut pane); }
        cx.input.text.push('/');
        for _ in 0..3 { cx.frame(&mut target, &mut pane); }
        let bounds = |cx: &Context, label: &str| {
            cx.accessibility().nodes.iter().find_map(|(_, n)| {
                (n.label() == Some(label)).then(|| n.bounds()).flatten()
            })
        };
        let group = bounds(&cx, "表格数据").unwrap();
        cx.input.pointer = Some(((group.x0 + 20.) as f32, (group.y0 + 12.) as f32));
        for _ in 0..3 { cx.frame(&mut target, &mut pane); }
        let child = bounds(&cx, "表格 (3x3)").unwrap();
        assert!(child.x0 >= group.x1 || child.x1 <= group.x0);
        for key in [Key::Right, Key::Down, Key::Left] {
            cx.input.keys.push(key);
            cx.frame(&mut target, &mut pane);
        }
        assert!(bounds(&cx, "表格 (3x3)").is_none());
        for key in [Key::Right, Key::Down, Key::Enter] {
            cx.input.keys.push(key);
            cx.frame(&mut target, &mut pane);
        }
        let Some(RichAction::InsertCommandBlock { node, .. }) = pane.action.take() else {
            panic!("selection from the submenu should insert a table");
        };
        assert_eq!(node["content"].as_array().unwrap().len(), 2);
        assert_eq!(pane.document.source(), "");
    }

    #[test]
    fn slash_accepts_batched_typing_without_interpreting_pasted_paths() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::empty(Format::Markdown),
            action: None,
        };
        pane.view.focus_at_source(&pane.document, 0);
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(740., 480., 1.).unwrap();
        for _ in 0..3 { cx.frame(&mut target, &mut pane); }
        cx.input.text.push_str("/ta");
        cx.frame(&mut target, &mut pane);
        assert!(pane.action.is_none());
        cx.input.text.push_str("ble4");
        cx.input.keys.push(Key::Enter);
        cx.frame(&mut target, &mut pane);
        let Some(RichAction::InsertCommandBlock { node, .. }) = pane.action.take() else {
            panic!("a batched /table4 followed by Enter must produce a table");
        };
        assert_eq!(node["content"].as_array().unwrap().len(), 4);
        assert!(Input { text: "/tmp/test".into(), paste: true, ..Default::default() }.slash_query().is_none());
    }

    #[test]
    fn slash_keyboard_reaches_heading_command_without_inserting_query() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::empty(Format::Markdown),
            action: None,
        };
        pane.view.focus_at_source(&pane.document, 0);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(620.0, 420.0, 1.0).unwrap();
        assert!(context.frame(&mut target, &mut pane).ime);
        context.input.text.push('/');
        context.frame(&mut target, &mut pane);
        context.input.text.push_str("h1");
        context.frame(&mut target, &mut pane);
        assert!(pane.action.is_none());
        context.input.keys.push(Key::Enter);
        context.frame(&mut target, &mut pane);
        let Some(RichAction::FormatSelection { from, to, format }) = pane.action.take() else {
            panic!("slash command must complete through the rich editor");
        };
        assert_eq!(format, noteboard_document::RichFormat::Heading(1));
        assert_eq!(from, to);
        assert_eq!(pane.document.source(), "");
    }

    #[test]
    fn nested_table_returns_to_the_formula_gap_inside_its_quote() {
        let table = Document::open(Format::Markdown, "| A |\n|---|\n| B |");
        let quote = json!({"type":"blockquote","content":[
            {"type":"mathBlock","attrs":{"latex":"x"}},table.block_slice()[0].node.as_ref().unwrap()
        ]});
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, &noteboard_document::authored_block(&quote)),
            action: None,
        };
        let table_at = SemanticAnchor { block_index: 0, path: vec![1], byte_in_value: 0 };
        let first = pane.document.rich_subtree_text_range(&table_at).unwrap().0;
        pane.view.restore_selection(0, (first.clone(), first));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(710., 540., 1.).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while !cx.accessibility().nodes.iter().any(|(_, node)| node.label() == Some("x")) {
            assert!(std::time::Instant::now() < deadline, "formula bitmap did not settle");
            cx.frame(&mut target, &mut pane);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for _ in 0..5 { cx.frame(&mut target, &mut pane); }
        cx.input.keys.push(Key::Left);
        cx.frame(&mut target, &mut pane);
        let formula = SemanticAnchor { block_index: 0, path: vec![0], byte_in_value: 0 };
        assert_eq!(pane.view.editor.boundary, Some((formula.clone(), true)));
        cx.frame(&mut target, &mut pane);
        cx.input.keys.push(Key::Delete);
        cx.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.selected_boundary_node(), Some(&table_at));
        cx.input.keys.push(Key::Left);
        cx.frame(&mut target, &mut pane);
        cx.frame(&mut target, &mut pane);
        cx.input.keys.push(Key::Right);
        cx.frame(&mut target, &mut pane);
        cx.frame(&mut target, &mut pane);
        assert!(pane.view.editor.boundary.is_none());
        let mut gaps: Vec<_> = cx.accessibility().nodes.iter()
            .filter(|(_, node)| node.label() == Some("容器内块间书写位置"))
            .filter_map(|(_, node)| node.bounds()).collect();
        gaps.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        assert_eq!(gaps.len(), 3);
        let middle = gaps[1];
        // The column handle occupies the strip immediately above the grid.
        cx.input.pointer = Some(((middle.x0 + middle.width() * 0.3) as f32, middle.y0 as f32 + 3.0));
        cx.frame(&mut target, &mut pane);
        cx.input.pressed = true;
        cx.input.down = true;
        cx.frame(&mut target, &mut pane);
        cx.input.down = false;
        cx.input.released = true;
        cx.frame(&mut target, &mut pane);
        cx.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.boundary, Some((formula.clone(), true)), "gap={middle:?} pointer={:?} hover={:?}",cx.input.pointer,pane.view.editor.hovered_boundary);
        cx.input.text = "段内".into();
        cx.frame(&mut target, &mut pane);
        assert!(matches!(pane.action, Some(RichAction::WriteAtBoundary { at, after:true, text, .. }) if at == formula && text == "段内"));
    }

    #[test]
    fn pointer_and_text_cancel_structural_delete_confirmation() {
        let source = "前文\n\n```rust\nx\n```\n\n后文";
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            action: None,
        };
        let caret = pane.document.rich_block_text_range(2).unwrap().0;
        pane.view.restore_selection(0, (caret.clone(), caret.clone()));
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(680.0, 440.0, 1.0).unwrap();
        for _ in 0..3 {
            cx.frame(&mut target, &mut pane);
        }
        let rect = pane.view.editor.caret_rect(&caret).unwrap();
        cx.input.push_key(Key::Backspace);
        cx.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.selected_boundary_node(), Some(&SemanticAnchor::block(1)));
        cx.frame(&mut target, &mut pane);
        let block = pane.view.editor.boundary_node.as_ref().unwrap().highlight_rect.unwrap();
        let lower_half = Rect::new(block.x, block.y + block.h * 0.5, block.w, block.h * 0.5);
        let clipped = pane.view.editor.pending_boundary_rect(lower_half).unwrap();
        assert_eq!(clipped.y, lower_half.y);
        assert!((clipped.h - lower_half.h).abs() < 0.1);
        let below_block = Rect::new(block.x, block.bottom() + 1.0, block.w, 20.0);
        assert!(pane.view.editor.pending_boundary_rect(below_block).is_none());
        cx.input.pointer = Some((rect.x, rect.y + rect.h * 0.5));
        cx.input.pressed = true;
        cx.input.down = true;
        cx.frame(&mut target, &mut pane);
        assert!(pane.view.editor.selected_boundary_node().is_none());
        cx.input.down = false;
        cx.input.released = true;
        cx.frame(&mut target, &mut pane);
        cx.input.push_key(Key::Backspace);
        cx.frame(&mut target, &mut pane);
        assert!(pane.view.editor.awaiting_boundary_delete());
        cx.input.text.push('新');
        cx.frame(&mut target, &mut pane);
        assert!(pane.view.editor.selected_boundary_node().is_none());
        let Some(RichAction::WriteText { from, to, text, .. }) = pane.action.take() else {
            panic!("typing must continue in the original paragraph");
        };
        assert_eq!((from, to, text), (caret.clone(), caret, "新".into()));
    }

    #[test]
    fn click_before_a_leading_table_accepts_text_and_its_first_cell_can_reach_the_gap() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, "| 左 | 右 |\n|---|---|\n| 一 | 二 |"),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(620., 420., 1.).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut pane); }
        let bounds = context.accessibility().nodes.iter()
            .filter(|(_, node)| node.label() == Some("块间书写位置"))
            .filter_map(|(_, node)| node.bounds()).min_by(|a, b| a.y0.total_cmp(&b.y0)).unwrap();
        context.input.pointer = Some((((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32));
        context.frame(&mut target, &mut pane);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut pane);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut pane);
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.boundary, Some((SemanticAnchor::block(0), false)));
        context.input.keys.push(Key::Down);
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.selection().unwrap().1, pane.document.rich_block_text_range(0).unwrap().0);
        context.frame(&mut target, &mut pane);
        context.input.keys.push(Key::Up);
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.view.editor.boundary, Some((SemanticAnchor::block(0), false)));
        context.frame(&mut target, &mut pane);
        context.input.text = "中文".into();
        context.frame(&mut target, &mut pane);
        assert!(matches!(pane.action, Some(RichAction::WriteAtBoundary {at,after:false,text,..}) if at == SemanticAnchor::block(0) && text == "中文"));
    }

    #[test]
    fn right_from_the_last_table_cell_keeps_the_trailing_boundary_focused() {
        let document = Document::open(Format::Markdown, "| H |\n|---|\n| 末格 |");
        let mut last = document.rich_block_text_range(0).unwrap().1;
        last.byte_in_value = 0;
        let mut pane = Pane { view: RichView::new(), document, action: None };
        pane.view.restore_selection(0, (last.clone(), last));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(620., 420., 1.).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut pane); }
        for key in [Key::End, Key::Right] {
            context.input.keys.push(key);
            context.frame(&mut target, &mut pane);
        }
        for _ in 0..2 { context.frame(&mut target, &mut pane); }
        assert_eq!(pane.view.editor.boundary, Some((SemanticAnchor::block(0), true)));
        context.input.text = "表后".into();
        context.frame(&mut target, &mut pane);
        assert!(matches!(pane.action, Some(RichAction::WriteAtBoundary { at, after: true, text, .. })
            if at == SemanticAnchor::block(0) && text == "表后"));
    }

    #[test]
    fn live_typography_and_selection_placement_use_the_same_geometry() {
        let source = "前一段文字\n\n布局设置示例";
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, source),
            action: None,
        };
        let start = pane
            .document
            .semantic_anchor_at(source.find("布局").unwrap())
            .unwrap();
        let end = SemanticAnchor {
            byte_in_value: "布局".len(),
            ..start.clone()
        };
        pane.view.restore_selection(0, (start.clone(), end));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        // Percentage content widths apply above the compact pane breakpoint.
        let mut target = Offscreen::new(1200.0, 440.0, 2.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let before = pane.view.editor.regions[0].clone();
        let mut settings = noteboard_settings::Settings::default();
        settings.typography.content_width = "65%".into();
        settings.typography.content_font_size = 26;
        settings.typography.content_line_height = 2.0;
        settings.editor.selection_toolbar_position = "above".into();
        pane.view
            .configure(super::super::Presentation::new(&settings));
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let region = &pane.view.editor.regions[0];
        assert!(region.rect.w + 100.0 < before.rect.w);
        assert_eq!(region.layout.line_height, 52.0);
        let height = pane.view.editor.caret_rect(&start).unwrap().y;
        let placement = |context: &Context| {
            context
                .accessibility()
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    node.label()
                        .is_some_and(|label| label.starts_with("加粗"))
                        .then(|| node.bounds())
                        .flatten()
                })
                .next()
                .expect("selection toolbar")
        };
        assert!(placement(&context).y1 <= f64::from(height));
        settings.editor.selection_toolbar_position = "below".into();
        pane.view
            .configure(super::super::Presentation::new(&settings));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        assert!(placement(&context).y0 >= f64::from(height + 52.0));
    }

    #[test]
    fn table_column_drag_preserves_total_width_in_adjacent_mode() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, "| 左 | 右 |\n| --- | --- |\n| 一 | 二 |"),
            action: None,
        };
        let mut settings = noteboard_settings::Settings::default();
        settings.editor.table_column_resize_mode =
            noteboard_settings::TableColumnResizeMode::Adjacent;
        pane.view
            .configure(super::super::Presentation::new(&settings));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(680.0, 440.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                (node.label() == Some("拖动调整列宽"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .min_by(|a, b| a.x0.total_cmp(&b.x0))
            .expect("visible column edge");
        let x = ((bounds.x0 + bounds.x1) * 0.5) as f32;
        let y = ((bounds.y0 + bounds.y1) * 0.5) as f32;
        let before = context
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, node)| node.label() == Some("拖动调整行高"))
            .filter_map(|(_, node)| node.bounds())
            .map(|rect| rect.width() as f32 - 1.0)
            .next().expect("table width includes one outer border");
        context.input.pointer = Some((x, y));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut pane);
        context.input.pointer = Some((x + 41.0, y));
        context.frame(&mut target, &mut pane);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut pane);
        let Some(RichAction::Table {
            index,
            path,
            operation: noteboard_document::TableEdit::ResizeColumns(widths),
        }) = pane.action
        else {
            panic!("releasing a resized column must commit a table edit");
        };
        assert!(widths[0] > widths[1] + 70);
        assert!((widths.iter().copied().map(f32::from).sum::<f32>() - before).abs() < 2.0);
        let original = pane.document.source().to_owned();
        pane.document
            .edit_table(
                index,
                &path,
                noteboard_document::TableEdit::ResizeColumns(widths),
            )
            .unwrap();
        assert!(pane.document.source().contains("<!-- noteboard-table "));
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), original);
    }

    pub(super) struct Pane {
        pub(super) view: RichView,
        pub(super) document: Document,
        pub(super) action: Option<RichAction>,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let action = self.view.show(
                ui,
                &self.document,
                self.document.revision(),
                0,
                0,
                ThemeName::ChenGuang.palette(),
                400.0,
                None,
            );
            if action.is_some() {
                self.action = action;
            }
        }
    }

    fn point(region: &Region, offset: usize) -> (f32, f32) {
        let line = &region.layout.lines[0];
        let stop = line.stops.iter().find(|stop| stop.byte == offset).unwrap();
        (
            region.rect.x + line.origin + stop.x,
            region.rect.y + region.layout.line_height * 0.5,
        )
    }

    #[test]
    fn drag_between_paragraphs_copies_and_replaces_the_semantic_range() {
        let mut pane = Pane {
            view: RichView::new(),
            document: Document::open(Format::Markdown, "甲乙\n\n丙丁\n\n末尾"),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(620.0, 420.0, 1.0).unwrap();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let start = point(&pane.view.editor.regions[0], "甲".len());
        let end = point(&pane.view.editor.regions[1], "丙".len());
        context.input.pointer = Some(start);
        context.frame(&mut target, &mut pane);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut pane);
        context.input.pointer = Some((start.0, 410.));
        assert_eq!(context.frame(&mut target, &mut pane).cursor, cpui::CursorIcon::Text);
        context.input.pointer = Some(end);
        context.frame(&mut target, &mut pane);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut pane);

        context.input.keys.push(Key::Copy);
        let output = context.frame(&mut target, &mut pane);
        assert_eq!(output.clipboard.as_deref(), Some("乙\n丙"));
        context.input.text = "一\n二".to_owned();
        context.frame(&mut target, &mut pane);
        let Some(RichAction::WriteText { from, to, text, .. }) = pane.action.take() else {
            panic!("the selection must be replaced in one action");
        };
        assert_eq!((from.block_index, to.block_index), (0, 1));
        assert_eq!((from.byte_in_value, to.byte_in_value), (3, 3));
        assert_eq!(text, "一\n二");
    }

    #[test]
    fn inline_formula_bitmap_paints_beneath_the_selection_canvas() {
        struct FormulaPane;

        impl App for FormulaPane {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let mut line = Line::default();
                line.append(0, 0, 3, 20.0);
                line.origin = 10.0;
                let layout = Layout {
                    dotted: vec![],
                    lines: vec![line],
                    line_height: 30.0,
                };
                let bitmap =
                    cpui::Bitmap::from_rgba(20, 20, [242, 21, 53, 255].repeat(400)).unwrap();
                ui.column().w_fill().children(|ui| {
                    layout.draw_formulas(
                        ui,
                        &[Formula {
                            child: 0,
                            bitmap: Arc::new(assets::Rendition::natural(bitmap)),
                        }],
                        &[serde_json::json!({"type":"mathInline","attrs":{"latex":"x^2"}})],
                    );
                    ui.canvas(Sizing::FILL, 30.0).ime().paint(|_| {});
                });
            }
        }

        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(160.0, 100.0, 1.0).unwrap();
        context.frame(&mut target, &mut FormulaPane);
        assert!(
            target
                .snapshot()
                .pixels
                .iter()
                .filter(|pixel| **pixel & 0xffffff == 0xf21535)
                .count()
                >= 380
        );
    }
}
