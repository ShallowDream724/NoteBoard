use super::{assets, attr, children, inline::Style, kind, theme};
use crate::palette::Palette;
use cpui::{Bitmap, CursorIcon, Font, Key, Painter, Rect, Shortcut, Sizing, Ui};
use noteboard_document::{Document, SemanticAnchor};
use serde_json::Value;
use std::{cmp::Ordering, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

use super::RichAction;

#[derive(Default)]
pub(super) struct Editor {
    selection: Option<(SemanticAnchor, SemanticAnchor)>,
    restore: Option<(u64, SemanticAnchor)>,
    selection_changed: bool,
    focus: bool,
    dragging: bool,
    regions: Vec<Region>,
    input: Option<Input>,
}

#[derive(Clone, Copy)]
pub(super) struct TextStyle<'a> {
    pub base: Style<'a>,
    pub alignment: &'a str,
}

#[derive(Default)]
struct Input {
    text: String,
    composing: bool,
    paste: bool,
    keys: Vec<Key>,
    shift: bool,
}

#[derive(Clone)]
struct Region {
    block: usize,
    path: Vec<usize>,
    rect: Rect,
    layout: Arc<Layout>,
}

#[derive(Default)]
struct Layout {
    lines: Vec<Line>,
    line_height: f32,
}

#[derive(Default)]
struct Line {
    width: f32,
    origin: f32,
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

type LayoutCache = Option<(u64, u32, Vec<(usize, u32, u32)>, Arc<Layout>)>;

struct Formula {
    child: usize,
    bitmap: Arc<Bitmap>,
}

impl Editor {
    pub(super) fn begin(
        &mut self,
        changed: bool,
        document: &Document,
        version: u64,
        source_head: usize,
        source_anchor: usize,
    ) {
        if changed {
            if let Some((_, caret)) = self.restore.take().filter(|(target, _)| *target == version) {
                self.set_caret(caret);
            } else if self.selection.is_some() {
                self.selection =
                    anchor_at(document, source_anchor).zip(anchor_at(document, source_head));
                self.focus = self.selection.is_some();
            }
            self.dragging = false;
        }
        self.regions.clear();
        self.input = None;
    }

    pub(super) fn set_caret(&mut self, caret: SemanticAnchor) {
        self.selection = Some((caret.clone(), caret));
        self.focus = true;
        self.selection_changed = true;
    }

    pub(super) fn restore_caret(&mut self, version: u64, caret: SemanticAnchor) {
        self.restore = Some((version, caret.clone()));
        self.set_caret(caret);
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

    pub(super) fn selection(&self) -> Option<&(SemanticAnchor, SemanticAnchor)> {
        self.selection.as_ref()
    }

    pub(super) fn focus_block(&self) -> Option<usize> {
        if self.focus {
            self.selection.as_ref().map(|(_, head)| head.block_index)
        } else {
            None
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui<'_>,
        document_version: u64,
        block: usize,
        path: &[usize],
        nodes: &[Value],
        style: TextStyle<'_>,
        palette: Palette,
    ) {
        let width = ui.available_width().max(1.0);
        let formulas = nodes
            .iter()
            .enumerate()
            .filter_map(|(child, node)| {
                if kind(node) != "mathInline" {
                    return None;
                }
                let key = assets::Key::Diagram(
                    attr(node, "latex").into(),
                    assets::Flavor::Math,
                    false,
                    theme(palette),
                );
                match assets::request(ui, key, true) {
                    assets::Preview::Ready(bitmap) => Some(Formula { child, bitmap }),
                    _ => None,
                }
            })
            .collect::<Vec<_>>();
        let sizes = formulas
            .iter()
            .map(|formula| {
                let (w, h) = formula.bitmap.size();
                (formula.child, w, h)
            })
            .collect::<Vec<_>>();
        let cached: LayoutCache = ui.local("rich-text-layout", || None);
        let cached = cached
            .filter(|(version, previous, atoms, _)| {
                *version == document_version && *previous == width.to_bits() && *atoms == sizes
            })
            .map(|(_, _, _, layout)| layout);
        let height = cached
            .as_ref()
            .map_or(line_height(style.base.size), |layout| {
                layout.lines.len() as f32 * layout.line_height
            });
        let (pointer, pressed, shift, command) = {
            let input = ui.input();
            (input.pointer, input.pressed, input.shift, input.command)
        };
        let mut next_layout = None;
        if let Some(layout) = &cached {
            layout.draw_formulas(ui, &formulas, nodes);
        }
        let response = ui
            .canvas(Sizing::FILL, height)
            .ime()
            .aria_role(cpui::accesskit::Role::MultilineTextInput)
            .aria_label("正文段落")
            .paint(|p| {
                let layout = cached.clone().unwrap_or_else(|| {
                    let layout =
                        Arc::new(Layout::measure(p, nodes, style, palette, width, &formulas));
                    next_layout = Some(Arc::clone(&layout));
                    layout
                });
                let rect = p.response().rect();
                if rect.w <= 0.0 {
                    return;
                }
                let region = Region {
                    block,
                    path: path.to_owned(),
                    rect,
                    layout,
                };
                if pressed
                    && p.response().hovered()
                    && let Some((x, y)) = pointer
                {
                    let caret = region.hit(x, y);
                    self.move_to(caret, shift);
                    self.dragging = true;
                }
                if p.response().double_clicked()
                    && !command
                    && let Some((x, y)) = pointer
                {
                    let caret = region.hit(x, y);
                    if let Some(child) = caret.path.get(path.len()).copied()
                        && let Some(text) = nodes[child]["text"].as_str()
                        && let Some((start, word)) =
                            text.split_word_bound_indices().find(|(start, word)| {
                                (*start..start + word.len()).contains(&caret.byte_in_value)
                                    || caret.byte_in_value == text.len()
                                        && start + word.len() == text.len()
                            })
                    {
                        let mut anchor = caret.clone();
                        let mut head = caret;
                        anchor.byte_in_value = start;
                        head.byte_in_value = start + word.len();
                        self.selection = Some((anchor, head));
                        self.selection_changed = true;
                        self.dragging = false;
                    }
                }
                if p.response().focused()
                    && self.selection.is_none()
                    && let Some(caret) = region.edge(&region.layout.lines[0], false)
                {
                    self.set_caret(caret);
                }
                region.paint(p, nodes, style, palette, &formulas, self.selection.as_ref());
                self.regions.push(region);
            });
        if let Some(layout) = next_layout {
            ui.local_mut(
                "rich-text-layout",
                || None,
                |slot| {
                    *slot = Some((document_version, width.to_bits(), sizes, layout));
                },
            );
            ui.request_repaint();
        }
        if self.focus
            && self
                .selection
                .as_ref()
                .is_some_and(|(_, head)| in_paragraph(head, block, path))
        {
            ui.focus(&response);
            self.focus = false;
            ui.request_repaint();
        }
        if response.hovered() {
            let link = if command {
                self.regions
                    .last()
                    .filter(|region| region.rect == response.rect())
                    .zip(pointer)
                    .and_then(|(region, (x, y))| region.child_at(x, y))
                    .and_then(|child| nodes.get(child))
                    .and_then(|node| style.base.with_marks(node, palette).link)
            } else {
                None
            };
            if let Some(link) = link {
                ui.set_cursor(CursorIcon::Pointer);
                ui.tooltip(&response, link);
                if response.clicked() {
                    super::inline::open_link(link);
                }
            } else {
                ui.set_cursor(CursorIcon::Text);
            }
        }
        if let Some(ime) = ui.ime_on(&response) {
            let input = ui.input();
            self.input = Some(Input {
                text: ime.text().to_owned(),
                composing: !ime.preedit().is_empty(),
                paste: input.shortcuts.contains(&Shortcut::command('v')),
                keys: input.keys.clone(),
                shift: input.shift,
            });
        }
    }

    pub(super) fn finish(&mut self, ui: &mut Ui<'_>, document: &Document) -> Option<RichAction> {
        if self.dragging {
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
                self.dragging = false;
            } else if (down || released) && !pressed {
                if let Some((x, y)) = pointer
                    && let Some(region) = self.regions.iter().min_by(|a, b| {
                        rect_distance(a.rect, x, y).total_cmp(&rect_distance(b.rect, x, y))
                    })
                {
                    let caret = region.hit(x, y);
                    if self
                        .selection
                        .as_ref()
                        .is_some_and(|(_, head)| *head != caret)
                    {
                        self.move_to(caret, true);
                        ui.request_repaint();
                    }
                }
                self.dragging = !released;
            } else if !down {
                self.dragging = false;
            }
        }
        let action = self.keyboard(ui, document);
        if action.is_some() {
            self.selection_changed = false;
            return action;
        }
        if std::mem::take(&mut self.selection_changed) {
            let (anchor, head) = self.selection.as_ref()?;
            let from = document.source_byte_at(anchor)?;
            let to = document.source_byte_at(head)?;
            return Some(RichAction::MoveSelection(from..to));
        }
        None
    }

    fn keyboard(&mut self, ui: &mut Ui<'_>, document: &Document) -> Option<RichAction> {
        let input = self.input.take()?;
        let (anchor, head) = self.selection.clone()?;
        let (from, to) = ordered(&anchor, &head);
        if input.keys.contains(&Key::Copy) || input.keys.contains(&Key::Cut) {
            if from != to {
                match document.rich_selection_text(from, to) {
                    Ok(text) => ui.copy_text(text),
                    Err(error) => return Some(RichAction::Rejected(error.to_string())),
                }
                if input.keys.contains(&Key::Cut) && !input.composing {
                    return Some(replace(from, to, ""));
                }
            }
            return None;
        }
        if input.paste
            && let Ok(Some(nodes)) = noteboard_clipboard::read_for_paste(&input.text)
        {
            return Some(RichAction::PasteSelection {
                from: from.clone(),
                to: to.clone(),
                nodes,
                fallback: input.text,
            });
        }
        if !input.text.is_empty() {
            return Some(replace(from, to, &input.text));
        }
        if input.composing {
            return None;
        }
        for key in input.keys {
            let next = match key {
                Key::SelectAll => {
                    if let Some((start, end)) = self.select_all(&head, document) {
                        self.selection = Some((start, end));
                        self.selection_changed = true;
                        ui.request_repaint();
                    }
                    continue;
                }
                Key::Backspace | Key::Delete => {
                    if from != to {
                        return Some(replace(from, to, ""));
                    }
                    if let Some(next) = self.step(&head, key == Key::Delete) {
                        if head.block_index.abs_diff(next.block_index) > 1 {
                            continue;
                        }
                        let (start, end) = ordered(&head, &next);
                        return Some(replace(start, end, ""));
                    }
                    continue;
                }
                Key::Enter => return Some(replace(from, to, "\n")),
                Key::Left => {
                    if from != to && !input.shift {
                        Some(from.clone())
                    } else {
                        self.step(&head, false)
                    }
                }
                Key::Right => {
                    if from != to && !input.shift {
                        Some(to.clone())
                    } else {
                        self.step(&head, true)
                    }
                }
                Key::Up => self.move_line(&head, -1),
                Key::Down => self.move_line(&head, 1),
                Key::Home => self.line_boundary(&head, false),
                Key::End => self.line_boundary(&head, true),
                _ => None,
            };
            if let Some(caret) = next {
                self.move_to(caret, input.shift);
                ui.request_repaint();
                break;
            }
        }
        None
    }

    fn move_to(&mut self, caret: SemanticAnchor, extend: bool) {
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

    fn step(&self, anchor: &SemanticAnchor, forward: bool) -> Option<SemanticAnchor> {
        let (i, row, slot) = self.locate(anchor)?;
        let region = &self.regions[i];
        let line = &region.layout.lines[row];
        let x = line.stops[slot].x;
        let stop = if forward {
            line.stops.iter().skip(slot + 1).find(|stop| stop.x > x)
        } else {
            line.stops[..slot].iter().rev().find(|stop| stop.x < x)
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
        if !same_text_scope(region, target) {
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
        let target = self.regions.get(i.checked_add_signed(direction)?)?;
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
            let edge = |end| {
                let blocks = document.block_slice();
                let is_text = |block: &noteboard_document::Block| {
                    block.node.as_ref().is_some_and(|node| {
                        matches!(kind(node), "paragraph" | "heading") && supported(children(node))
                    })
                };
                let index = if end {
                    blocks.iter().rposition(is_text)?
                } else {
                    blocks.iter().position(is_text)?
                };
                let nodes = children(blocks[index].node.as_ref()?);
                Some(paragraph_edge(index, nodes, end))
            };
            if let Some(selection) = edge(false).zip(edge(true)) {
                return Some(selection);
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

fn paragraph_edge(block: usize, nodes: &[Value], end: bool) -> SemanticAnchor {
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
        let row = ((y - self.rect.y) / self.layout.line_height).max(0.0) as usize;
        let line = self.layout.lines.get(row)?;
        let x = x - self.rect.x - line.origin;
        line.fragments.iter().find_map(|fragment| {
            let start = line.stops[*fragment.stops.start()].x;
            let end = line.stops[*fragment.stops.end()].x;
            (start..end).contains(&x).then_some(fragment.child)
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
    ) {
        let height = self.layout.line_height;
        let selected = selection
            .filter(|(anchor, head)| anchor != head)
            .map(|(a, b)| ordered(a, b));
        let caret = selection
            .filter(|_| p.response().focused())
            .and_then(|(_, head)| self.locate(head));
        for (row, line) in self.layout.lines.iter().enumerate() {
            let y = row as f32 * height;
            if let Some((from, to)) = selected {
                let start = line
                    .stops
                    .iter()
                    .position(|stop| self.compare(*stop, from) != Ordering::Less);
                let end = line
                    .stops
                    .iter()
                    .rposition(|stop| self.compare(*stop, to) != Ordering::Greater);
                if let (Some(start), Some(end)) = (start, end)
                    && start <= end
                {
                    let start = line.stops[start].x;
                    let extends = self.compare(*line.stops.last().unwrap(), to) == Ordering::Less;
                    let width = line.stops[end].x - start + if extends { 5.0 } else { 0.0 };
                    if width > 0.0 {
                        p.rect(
                            Rect::new(line.origin + start, y, width, height),
                            palette.accent.alpha(0.24),
                        );
                    }
                }
            }
            for fragment in &line.fragments {
                let node = &nodes[fragment.child];
                let text = node["text"].as_str().unwrap_or_default();
                let run = style.base.with_marks(node, palette);
                let x = line.origin + line.stops[*fragment.stops.start()].x;
                let w = line.stops[*fragment.stops.end()].x - line.stops[*fragment.stops.start()].x;
                if kind(node) == "mathInline" {
                    if formula(formulas, fragment.child).is_none() {
                        p.text(
                            Font::mono(run.size),
                            (x, y),
                            attr(node, "latex"),
                            palette.muted,
                        );
                    }
                    continue;
                }
                if let Some(background) = run.background {
                    p.rounded(Rect::new(x, y, w, height - 1.0), 2.0, background);
                }
                p.text(
                    font(run),
                    (x, y),
                    &text[fragment.start..fragment.end],
                    run.color,
                );
                if run.underline {
                    p.line(
                        (x, y + run.size + 1.0),
                        (x + w, y + run.size + 1.0),
                        1.0,
                        run.color,
                    );
                }
                if run.strike {
                    p.line(
                        (x, y + run.size * 0.60),
                        (x + w, y + run.size * 0.60),
                        1.0,
                        run.color,
                    );
                }
            }
            if let Some((_, slot)) = caret.filter(|(line, _)| *line == row) {
                let mut x = line.origin + line.stops[slot].x;
                if let Some(ime) = p.ime().filter(|ime| !ime.preedit().is_empty()) {
                    let f = font(style.base);
                    let preedit = ime.preedit();
                    let w = p.measure(f, preedit);
                    p.rect(Rect::new(x, y, w, height), palette.paper);
                    p.text(f, (x, y), preedit, palette.ink);
                    p.line(
                        (x, y + height - 2.0),
                        (x + w, y + height - 2.0),
                        1.0,
                        palette.accent,
                    );
                    let cursor = ime
                        .preedit_cursor()
                        .map(|range| range.end)
                        .unwrap_or(preedit.len());
                    x += p.measure(f, preedit.get(..cursor).unwrap_or(preedit));
                }
                if selected.is_none() {
                    p.rect(Rect::new(x, y + 1.0, 1.25, height - 2.0), palette.accent);
                }
                p.ime_caret(Rect::new(x, y, 1.0, height));
            }
        }
    }
}

impl Layout {
    fn measure(
        p: &Painter<'_>,
        nodes: &[Value],
        style: TextStyle<'_>,
        palette: Palette,
        width: f32,
        formulas: &[Formula],
    ) -> Self {
        let mut lines = Vec::new();
        let mut line = Line::default();
        for (child, node) in nodes.iter().enumerate() {
            if kind(node) == "hardBreak" {
                line.stops.push(Stop {
                    child: Some(child),
                    byte: 0,
                    x: line.width,
                });
                lines.push(std::mem::take(&mut line));
                line.stops.push(Stop {
                    child: Some(child),
                    byte: 1,
                    x: 0.0,
                });
                continue;
            }
            if kind(node) == "mathInline" {
                let latex = attr(node, "latex");
                let max_height = line_height(style.base.size) - 3.0;
                let advance = formula(formulas, child)
                    .map_or_else(
                        || p.measure(Font::mono(style.base.size), latex).max(8.0),
                        |formula| {
                            let (w, h) = formula.bitmap.size();
                            w as f32 * (max_height / (h as f32).max(1.0)).min(1.0)
                        },
                    )
                    .min(width);
                if line.width > 0.0 && line.width + advance > width {
                    lines.push(std::mem::take(&mut line));
                }
                line.append(child, 0, latex.len().max(1), advance);
                continue;
            }
            let text = node["text"].as_str().unwrap_or_default();
            let f = font(style.base.with_marks(node, palette));
            let mut offset = 0;
            // Word boundaries keep Latin words together; oversized words still wrap at graphemes.
            for word in text.split_word_bounds() {
                let word_width = p.measure(f, word);
                if line.width > 0.0 && line.width + word_width > width && word_width <= width {
                    lines.push(std::mem::take(&mut line));
                }
                for grapheme in word.graphemes(true) {
                    let advance = p.measure(f, grapheme).max(0.0);
                    if line.width > 0.0 && line.width + advance > width {
                        lines.push(std::mem::take(&mut line));
                    }
                    let end = offset + grapheme.len();
                    line.append(child, offset, end, advance);
                    offset = end;
                }
            }
            if text.is_empty() {
                line.stops.push(Stop {
                    child: Some(child),
                    byte: 0,
                    x: line.width,
                });
            }
        }
        if line.stops.is_empty() {
            line.stops.push(Stop {
                child: None,
                byte: 0,
                x: 0.0,
            });
        }
        lines.push(line);
        for line in &mut lines {
            line.origin = match style.alignment {
                "center" => (width - line.width).max(0.0) * 0.5,
                "right" => (width - line.width).max(0.0),
                _ => 0.0,
            };
        }
        Self {
            lines,
            line_height: line_height(style.base.size),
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
                let (w, h) = formula.bitmap.size();
                let height = width * h as f32 / (w as f32).max(1.0);
                let y = row as f32 * self.line_height + (self.line_height - height) * 0.5;
                // Keep image layout out of the text flow. The transparent canvas
                // above the image owns the text selection and both atom edges.
                ui.key(("inline-formula", formula.child), |ui| {
                    ui.column()
                        .w(0)
                        .h(0)
                        .offset(line.origin + start, y)
                        .children(|ui| {
                            ui.image(&formula.bitmap)
                                .size(width, height)
                                .alt(attr(&nodes[formula.child], "latex"));
                        });
                });
            }
        }
    }
}

impl Line {
    fn append(&mut self, child: usize, start: usize, end: usize, advance: f32) {
        if self.fragments.last().is_none_or(|last| last.child != child) {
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
            && !node["marks"]
                .as_array()
                .is_some_and(|marks| marks.iter().any(|mark| kind(mark) == "conceal"))
    })
}

fn formula(items: &[Formula], child: usize) -> Option<&Formula> {
    items
        .binary_search_by_key(&child, |formula| formula.child)
        .ok()
        .map(|i| &items[i])
}

fn anchor_at(document: &Document, byte: usize) -> Option<SemanticAnchor> {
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
        Font::ui(style.size)
    };
    let font = if style.bold { font.bold() } else { font };
    if style.italic { font.italic() } else { font }
}

fn line_height(size: f32) -> f32 {
    (size * 1.42).ceil()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::Format;

    struct Pane {
        view: RichView,
        document: Document,
        action: Option<RichAction>,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let action = self.view.show(
                ui,
                &self.document,
                0,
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
        let Some(RichAction::ReplaceSelection { from, to, text }) = pane.action.take() else {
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
                    lines: vec![line],
                    line_height: 30.0,
                };
                let bitmap = Bitmap::from_rgba(20, 20, [242, 21, 53, 255].repeat(400)).unwrap();
                ui.column().w_fill().children(|ui| {
                    layout.draw_formulas(
                        ui,
                        &[Formula {
                            child: 0,
                            bitmap: Arc::new(bitmap),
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
