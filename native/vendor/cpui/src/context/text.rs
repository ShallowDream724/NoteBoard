//! Label text: line wrapping, selection, copying and position mapping.

use cpui_render::{Font, Renderer};

use super::Context;
use super::touch::{EditCommand, End, move_end};
use crate::edit::Cursor;
use crate::element::Content;
use crate::id::Id;
use crate::input::{Key, KeySet};

impl Context {
    /// Wraps text to its laid-out width, or ellipsizes unwrapped overflow, and writes back heights.
    pub(super) fn wrap_texts(&mut self, renderer: &Renderer) {
        self.lines.clear();
        for i in 0..self.elements.len() {
            let Content::Text {
                text, font, wrap, ..
            } = &self.elements[i]
            else {
                continue;
            };
            let (range, face, wrap) = (text.clone(), *font, *wrap);
            let node = &self.tree.nodes[i];
            let width = node.rect.w - node.style.padding.left - node.style.padding.right;
            let s = &self.strings[range.start as usize..range.end as usize];
            let width_of = |t: &str| renderer.font_system().measure(face, t);
            if !wrap {
                if node.content.0 <= width + 0.5 {
                    continue;
                }
                let cut = crate::wrap::truncate(
                    s,
                    width + 0.5 - width_of(crate::wrap::ELLIPSIS),
                    width_of,
                );
                let start = self.lines.len() as u32;
                self.lines.push((range.start, range.start + cut as u32));
                if let Content::Text {
                    lines, ellipsis, ..
                } = &mut self.elements[i]
                {
                    (*lines, *ellipsis) = (start..start + 1, true);
                }
                continue;
            }
            let start = self.lines.len() as u32;
            let lines = &mut self.lines;
            let count = crate::wrap::break_lines(s, width + 0.5, width_of, |r| {
                lines.push((range.start + r.start as u32, range.start + r.end as u32))
            });
            let m = renderer.font_system().metrics(face);
            let line = (m.ascent + m.descent).ceil();
            self.tree.nodes[i].content.1 =
                line + crate::wrap::line_advance(line, face.size) * (count - 1) as f32;
            if let Content::Text { lines, .. } = &mut self.elements[i] {
                *lines = start..self.lines.len() as u32;
            }
        }
    }

    /// Updates label selection and handles copy.
    pub(super) fn select_text(&mut self, renderer: &Renderer) {
        let node_of = |list: &[(Id, u32)], id| list.iter().find(|(i, _)| *i == id).map(|&(_, n)| n);
        let hit = (self.hot)
            .and_then(|id| Some((id, node_of(&self.selectables, id)?)))
            .zip(self.input.pointer);
        // Keep the selection when pressing a handle or the edit menu.
        let on_touch_ui = self.hot.is_some_and(|id| self.touch.contains(id));
        if self.input.pressed && !on_touch_ui {
            self.text_selection = hit.map(|((id, node), at)| {
                let pos = self.text_offset(renderer, node, at);
                let s = self.text_of_node(node);
                let cursor = match self.clicks {
                    2 => {
                        let word = crate::edit::word_at(s, pos);
                        Cursor::span(word.start, word.end)
                    }
                    n if n >= 3 => Cursor::all(s),
                    _ => {
                        let same = self.text_selection.filter(|(i, _)| *i == id);
                        let mut cursor = same.map_or(Cursor::at(pos), |(_, c)| c);
                        cursor.move_to(pos, self.input.shift && same.is_some());
                        cursor
                    }
                };
                (id, cursor)
            });
        }
        // Long press selects the word.
        if let Some(((id, node), at)) =
            hit.filter(|((id, _), _)| self.touch.long_press == Some(*id))
        {
            let pos = self.text_offset(renderer, node, at);
            let word = crate::edit::word_at(self.text_of_node(node), pos);
            let cursor = Cursor::span(word.start, word.end);
            (self.text_selection, self.touch.owner) = (Some((id, cursor)), Some(id));
        }
        let Some((id, mut cursor)) = self.text_selection else {
            return;
        };
        let Some(node) = node_of(&self.selectables, id)
            .filter(|&node| self.layers[node as usize] >= self.modal_floor())
        else {
            self.text_selection = None;
            return;
        };
        if self.active == Some(id)
            && self.dragged()
            && let Some(at) = self.input.pointer
        {
            cursor.move_to(self.text_offset(renderer, node, at), true);
        }
        cursor = cursor.clamp(self.text_of_node(node));
        if self.touch.owner == Some(id) {
            if let Some((end, at)) = self.touch.drag {
                cursor = move_end(cursor, end, self.text_offset(renderer, node, at));
            }
            match self.touch.command.take() {
                Some(EditCommand::Copy) => {
                    let text = &self.text_of_node(node)[cursor.selection()];
                    self.clipboard = Some(text.to_owned());
                    self.touch.owner = None;
                }
                Some(EditCommand::SelectAll) => {
                    cursor = Cursor::all(self.text_of_node(node));
                }
                _ => {}
            }
        }
        if self.input.keys.contains(&Key::Escape) {
            cursor = Cursor::at(cursor.caret);
        }
        let range = cursor.selection();
        if !range.is_empty() {
            self.claim_keys(KeySet::of(&[Key::Escape, Key::Copy]));
        }
        if self.input.keys.contains(&Key::Copy) && self.focus.is_none() && !range.is_empty() {
            self.clipboard = Some(self.text_of_node(node)[range.clone()].to_owned());
        }
        if self.touch.owner == Some(id) && !range.is_empty() {
            let ends = [(range.start, false), (range.end, true)]
                .map(|(pos, end)| Some(self.text_point(renderer, node, pos, end)));
            self.touch.write(false, ends, false);
        }
        self.text_selection = Some((id, cursor));
        if let Content::Text { selection, .. } = &mut self.elements[node as usize] {
            *selection = range.start as u32..range.end as u32;
        }
    }

    fn text_of_node(&self, node: u32) -> &str {
        match &self.elements[node as usize] {
            Content::Text { text, .. } => &self.strings[text.start as usize..text.end as usize],
            _ => "",
        }
    }

    /// Window x, line top and bottom of a byte position. At a line break, `end` picks the earlier
    /// line.
    fn text_point(&self, renderer: &Renderer, node: u32, pos: usize, end: bool) -> End {
        let Some(rows) = self.text_rows(renderer, node) else {
            return (0.0, 0.0, 0.0);
        };
        let lines = rows.lines();
        let at = rows.start + pos;
        let row = (lines.iter())
            .position(|&(_, b)| {
                if end {
                    at <= b as usize
                } else {
                    at < b as usize
                }
            })
            .unwrap_or(lines.len() - 1);
        let (a, b, dir, start) = rows.row(renderer, row);
        let x = start
            + renderer.font_system().caret_x(
                rows.face,
                &self.strings[a..b],
                dir,
                at.clamp(a, b) - a,
            );
        let y = rows.top + row as f32 * rows.advance;
        (x, y, y + rows.line)
    }

    /// Nearest byte position to a window point.
    fn text_offset(&self, renderer: &Renderer, node: u32, (x, y): (f32, f32)) -> usize {
        let Some(rows) = self.text_rows(renderer, node) else {
            return 0;
        };
        // Negative becomes 0: above the top is the first line.
        let last = rows.lines().len() - 1;
        let row = (((y - rows.top) / rows.advance).floor() as usize).min(last);
        let (a, b, dir, start) = rows.row(renderer, row);
        let pos = renderer.font_system().index_at(rows.face, &self.strings[a..b], dir, x - start);
        a + pos - rows.start
    }

    /// `None` if not a text node.
    fn text_rows<'c>(&'c self, renderer: &Renderer, node: u32) -> Option<TextRows<'c>> {
        let Content::Text {
            text,
            font,
            lines,
            align,
            ..
        } = &self.elements[node as usize]
        else {
            return None;
        };
        let face = *font;
        let n = &self.tree.nodes[node as usize];
        let m = renderer.font_system().metrics(face);
        let line = (m.ascent + m.descent).ceil();
        Some(TextRows {
            strings: &self.strings,
            start: text.start as usize,
            whole: (text.start, text.end),
            lines: &self.lines[lines.start as usize..lines.end as usize],
            face,
            align: *align,
            left: n.rect.x + n.style.padding.left,
            top: n.rect.y + n.style.padding.top,
            inner: n.rect.w - n.style.padding.left - n.style.padding.right,
            line,
            advance: crate::wrap::line_advance(line, face.size),
        })
    }
}

/// Laid-out lines of a text node, for mapping bytes and coordinates.
struct TextRows<'c> {
    strings: &'c str,
    /// Start of the text in `strings`.
    start: usize,
    /// Range of the whole text: the only line when unwrapped.
    whole: (u32, u32),
    /// Line ranges in `strings`, empty when unwrapped.
    lines: &'c [(u32, u32)],
    face: Font,
    align: crate::style::Align,
    /// Content top left and width, in window coordinates.
    left: f32,
    top: f32,
    inner: f32,
    /// Line height and gap.
    line: f32,
    advance: f32,
}

impl TextRows<'_> {
    fn lines(&self) -> &[(u32, u32)] {
        if self.lines.is_empty() {
            std::slice::from_ref(&self.whole)
        } else {
            self.lines
        }
    }

    /// A row's range in `strings`, direction and starting x.
    fn row(&self, renderer: &Renderer, row: usize) -> (usize, usize, cpui_render::Direction, f32) {
        let (a, b) = self.lines()[row];
        let (a, b) = (a as usize, b as usize);
        let whole_end = self.whole.1 as usize;
        let dir = crate::wrap::paragraph_dir(&self.strings[self.start..whole_end], a - self.start);
        let free =
            (self.inner - renderer.font_system().measure(self.face, &self.strings[a..b])).max(0.0);
        (
            a,
            b,
            dir,
            self.left + crate::wrap::align_offset(self.align, free, dir),
        )
    }
}
