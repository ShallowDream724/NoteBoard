use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};
use ropey::Rope;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use super::format::{Indentation, LineEnding};

#[path = "buffer_edit.rs"]
mod buffer_edit;

const HISTORY_LIMIT: usize = 500;
const TYPE_INTERVAL: Duration = Duration::from_millis(650);
const POSITION_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

#[derive(Clone)]
struct Snapshot {
    text: Rope,
    selection: Selection,
    extra_selections: Vec<Selection>,
    id: u64,
    eol: LineEnding,
    output_eol: Option<LineEnding>,
    link: Option<crate::linked_save::LinkState>,
    reference_origin: Option<std::sync::Arc<std::path::PathBuf>>,
}

struct HistoryEntry {
    snapshot: Snapshot,
    first_line: usize,
    order: u64,
    edits: Option<Vec<PositionEdit>>,
}

/// A replacement in the buffer coordinates immediately before it ran.
#[derive(Clone, Copy)]
struct PositionEdit {
    start: usize,
    removed: usize,
    inserted: usize,
}

impl PositionEdit {
    fn new(range: &Range<usize>, inserted: usize) -> Self {
        Self { start: range.start, removed: range.len(), inserted }
    }

    fn inverse(self) -> Self {
        Self { start: self.start, removed: self.inserted, inserted: self.removed }
    }

    fn map(self, byte: usize) -> (usize, bool) {
        if byte < self.start {
            (byte, true)
        } else if byte >= self.start + self.removed {
            (byte - self.removed + self.inserted, true)
        } else {
            (self.start + self.inserted, byte == self.start)
        }
    }
}

struct PositionChange {
    revision: u64,
    edits: Option<Vec<PositionEdit>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edit {
    Typing,
    Backspace,
    Delete,
    Separate,
}

struct Group {
    kind: Edit,
    end: usize,
    at: Instant,
}

struct AutoPair {
    open: usize,
    close: usize,
    closing: char,
}

pub(super) struct Buffer {
    current: Snapshot,
    selection_history: buffer_edit::SelectionHistory,
    undo: VecDeque<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    position_changes: VecDeque<PositionChange>,
    group: Option<Group>,
    saved_id: Option<u64>,
    revision: u64,
    last_edit_order: Option<u64>,
    dirty_from: Option<usize>,
    pub indentation: Indentation,
    auto_pairs: Vec<AutoPair>,
    reference_target: Option<std::sync::Arc<std::path::PathBuf>>,
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self::from_rope(Rope::from_str(text), LineEnding::detect(text))
    }

    pub fn from_rope(text: Rope, eol: LineEnding) -> Self {
        Self {
            current: Snapshot {
                text,
                selection: Selection::default(),
                extra_selections: Vec::new(),
                id: 0,
                eol,
                output_eol: None,
                link: None,
                reference_origin: None,
            },
            selection_history: buffer_edit::SelectionHistory::default(),
            undo: Default::default(),
            redo: Vec::new(),
            position_changes: VecDeque::new(),
            group: None,
            saved_id: Some(0),
            revision: 0,
            last_edit_order: None,
            dirty_from: None,
            indentation: Indentation::default(),
            auto_pairs: Vec::new(),
            reference_target: None,
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.current.text
    }

    pub fn selection(&self) -> Selection {
        self.current.selection
    }

    pub(super) fn pane_selections(&self) -> Vec<Selection> {
        std::iter::once(self.current.selection).chain(self.current.extra_selections.iter().copied()).collect()
    }

    pub(super) fn set_pane_selections(&mut self, mut selections: Vec<Selection>) {
        self.current.selection = selections.remove(0);
        self.current.extra_selections = selections;
    }

    pub fn caret(&self) -> usize {
        self.current.selection.head
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn advance_revision_after(&mut self, previous: u64) {
        self.revision = previous + 1;
    }

    pub(super) fn map_pane_byte(&self, since: u64, mut byte: usize) -> Option<(usize, bool)> {
        let mut exact = true;
        if since == self.revision {
            return Some((byte, exact));
        }
        let count = usize::try_from(self.revision.checked_sub(since)?).ok()?;
        let start = self.position_changes.len().checked_sub(count)?;
        if self.position_changes.get(start)?.revision != since + 1
            || self.position_changes.back()?.revision != self.revision
        {
            return None;
        }
        for change in self.position_changes.iter().skip(start) {
            for edit in change.edits.as_ref()? {
                let (mapped, known) = edit.map(byte);
                byte = mapped;
                exact &= known;
            }
        }
        Some((byte, exact))
    }

    pub fn last_edit_order(&self) -> Option<u64> {
        self.last_edit_order
    }

    pub fn history_order(&self, redo: bool) -> Option<u64> {
        if redo {
            self.redo.last()
        } else {
            self.undo.back()
        }
        .map(|entry| entry.order)
    }

    pub fn is_saved(&self) -> bool {
        self.saved_id == Some(self.current.id)
    }

    pub fn line_ending(&self) -> LineEnding {
        self.current.eol
    }

    pub fn output_line_ending(&self) -> Option<LineEnding> {
        self.current.output_eol
    }

    pub fn convert_line_ending(&mut self, ending: LineEnding) -> bool {
        let text = self.rope().to_string();
        let converted = ending.normalize(&text);
        if self.current.eol == ending && text == converted {
            return false;
        }
        let selection = self.selection();
        let logical = |at| {
            let line = self.line(at);
            (line, at - self.line_start(line))
        };
        let anchor = logical(selection.anchor);
        let head = logical(selection.head);
        self.record_edit(0, false);
        if text != converted {
            self.current.text = Rope::from_str(&converted);
        }
        self.current.eol = ending;
        self.current.output_eol = Some(ending);
        self.mark_authored_change(0, (text == converted).then(Vec::new));
        self.current.id = self.revision;
        self.auto_pairs.clear();
        self.select(
            self.line_start(anchor.0) + anchor.1,
            self.line_start(head.0) + head.1,
        );
        true
    }

    pub fn mark_saved(&mut self) {
        self.saved_id = Some(self.current.id);
        self.group = None;
    }

    pub fn invalidate_saved_snapshot(&mut self) {
        self.saved_id = None;
        self.group = None;
    }

    pub fn link_state(&self) -> Option<&crate::linked_save::LinkState> {
        self.current.link.as_ref()
    }

    pub fn set_link_state(&mut self, state: crate::linked_save::LinkState, with_text: bool) {
        if self.current.link.as_ref() == Some(&state) {
            return;
        }
        if !with_text {
            self.record_edit(0, false);
            self.mark_authored_change(0, Some(Vec::new()));
            self.current.id = self.revision;
            self.group = None;
        }
        self.current.link = Some(state);
    }

    pub fn adopt_rebased_source(&mut self, value: crate::linked_save::RebasedSource) {
        let from = std::sync::Arc::new(value.from);
        let to = std::sync::Arc::new(value.to);
        for entry in self.undo.iter_mut().chain(&mut self.redo) {
            entry.snapshot.reference_origin.get_or_insert_with(|| from.clone());
        }
        self.current.reference_origin = Some(to.clone());
        self.reference_target = Some(to);
        self.adopt_projected_text(&value.authored);
    }

    pub fn adopt_saved_images(&mut self, references: &crate::app::document_images::References) {
        if references.is_empty() {
            return;
        }
        let input = self.current.text.to_string();
        let result = noteboard_document::image_assets::rewrite(noteboard_document::Format::Markdown, &input, |source| {
            Ok::<_, std::convert::Infallible>(references.get(source).cloned())
        });
        if let Ok(Some(updated)) = result {
            self.adopt_projected_text(&updated);
        }
    }

    fn adopt_projected_text(&mut self, text: &str) {
        self.current.text = Rope::from_str(text);
        let selection = self.current.selection;
        self.select(selection.anchor, selection.head);
        self.mark_changed(0, None);
        self.group = None;
        self.auto_pairs.clear();
    }

    fn rebase_history_snapshot(&self, snapshot: &mut Snapshot) -> Option<bool> {
        let (Some(from), Some(to)) = (&snapshot.reference_origin, &self.reference_target) else {
            return Some(false);
        };
        if from == to {
            return Some(false);
        }
        let text = snapshot.text.to_string();
        let mut document = noteboard_document::Document::open(noteboard_document::Format::Markdown, &text);
        let changed = document.rebase_file_references(from, to).ok()?;
        if changed {
            snapshot.text = Rope::from_str(document.source());
        }
        snapshot.reference_origin = Some(to.clone());
        Some(changed)
    }

    pub fn select(&mut self, anchor: usize, head: usize) {
        let selected = Selection {
            anchor: self.clamp_boundary(anchor),
            head: self.clamp_boundary(head),
        };
        if self.current.selection != selected || self.has_extra_selections() {
            self.remember_selection();
        }
        self.current.extra_selections.clear();
        self.current.selection = selected;
        let chosen = self.selection().range();
        self.auto_pairs
            .retain(|pair| pair.open < chosen.start && pair.close >= chosen.end);
        self.group = None;
    }

    pub fn move_to(&mut self, head: usize, extend: bool) {
        self.select(
            if extend {
                self.selection().anchor
            } else {
                head
            },
            head,
        );
    }

    pub fn len(&self) -> usize {
        self.rope().len_bytes()
    }

    pub fn line_count(&self) -> usize {
        self.rope().len_lines()
    }

    pub fn line(&self, byte: usize) -> usize {
        self.rope().byte_to_line(byte)
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope().line_to_byte(line)
    }

    pub fn line_end(&self, line: usize) -> usize {
        let slice = self.rope().line(line);
        let mut tail = slice.chars_at(slice.len_chars());
        let eol = match tail.prev() {
            Some('\n') if tail.prev() == Some('\r') => 2,
            Some('\n' | '\r' | '\u{b}' | '\u{c}') => 1,
            Some(c @ ('\u{85}' | '\u{2028}' | '\u{2029}')) => c.len_utf8(),
            _ => 0,
        };
        self.line_start(line) + slice.len_bytes() - eol
    }

    pub fn position(&self) -> (usize, usize) {
        let line = self.line(self.caret());
        let start = self.line_start(line);
        let column = self.rope().byte_to_char(self.caret()) - self.rope().byte_to_char(start);
        (line + 1, column + 1)
    }

    pub fn selected_text(&self) -> ropey::RopeSlice<'_> {
        self.rope().byte_slice(self.selection().range())
    }

    pub fn take_dirty_line(&mut self) -> Option<usize> {
        self.dirty_from.take()
    }

    fn mark_changed(&mut self, line: usize, edits: Option<Vec<PositionEdit>>) {
        self.selection_history = Default::default();
        self.dirty_from = Some(self.dirty_from.map_or(line, |prior| prior.min(line)));
        self.revision += 1;
        if self.position_changes.len() == POSITION_LIMIT {
            self.position_changes.pop_front();
        }
        self.position_changes.push_back(PositionChange { revision: self.revision, edits });
    }

    fn mark_authored_change(&mut self, line: usize, edits: Option<Vec<PositionEdit>>) {
        if let Some(entry) = self.undo.back_mut() {
            match (entry.edits.as_mut(), edits.as_ref()) {
                (Some(group), Some(edits)) => group.extend(edits),
                _ => entry.edits = None,
            }
        }
        self.mark_changed(line, edits);
    }

    fn record_edit(&mut self, first_line: usize, joining: bool) {
        let order = crate::history::next_order();
        self.last_edit_order = Some(order);
        if joining {
            if let Some(entry) = self.undo.back_mut() {
                entry.first_line = entry.first_line.min(first_line);
                entry.order = order;
            }
        } else {
            if self.undo.len() == HISTORY_LIMIT {
                self.undo.pop_front();
            }
            self.undo.push_back(HistoryEntry {
                snapshot: self.current.clone(),
                first_line,
                order,
                edits: Some(Vec::new()),
            });
        }
        self.redo.clear();
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str, kind: Edit) -> bool {
        if range.start > range.end
            || range.end > self.len()
            || self.clamp_boundary(range.start) != range.start
            || self.clamp_boundary(range.end) != range.end
        {
            return false;
        }
        if self.rope().byte_slice(range.clone()) == text {
            self.move_to(range.end, false);
            return false;
        }
        let now = Instant::now();
        let adjoining = match kind {
            Edit::Typing | Edit::Delete => range.start,
            Edit::Backspace => range.end,
            Edit::Separate => usize::MAX,
        };
        let joining = kind != Edit::Separate
            && self.group.as_ref().is_some_and(|group| {
                group.kind == kind
                    && group.end == adjoining
                    && now.duration_since(group.at) < TYPE_INTERVAL
            });
        // A newline can join the CR on the previous row, changing that row's boundary.
        let first_line = self.line(range.start).saturating_sub(1);
        self.record_edit(first_line, joining);
        let start = self.rope().byte_to_char(range.start);
        let end = self.rope().byte_to_char(range.end);
        self.current.text.remove(start..end);
        self.current.text.insert(start, text);
        self.move_auto_pairs(&range, text.len());
        self.mark_authored_change(first_line, Some(vec![PositionEdit::new(&range, text.len())]));
        self.current.id = self.revision;
        let head = self.clamp_boundary(range.start + text.len());
        self.current.selection = Selection { anchor: head, head };
        self.current.extra_selections.clear();
        self.group = (kind != Edit::Separate).then_some(Group {
            kind,
            end: head,
            at: now,
        });
        true
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut entry) = self.undo.pop_back() else {
            return false;
        };
        let Some(rebased) = self.rebase_history_snapshot(&mut entry.snapshot) else {
            self.undo.push_back(entry);
            return false;
        };
        if rebased {
            entry.edits = None;
        }
        let edits = entry.edits.as_ref().map(|edits| edits.iter().rev().map(|edit| edit.inverse()).collect());
        self.redo.push(HistoryEntry {
            snapshot: std::mem::replace(&mut self.current, entry.snapshot),
            first_line: entry.first_line,
            order: crate::history::next_order(),
            edits: entry.edits,
        });
        self.auto_pairs.clear();
        self.group = None;
        self.normalize_selections();
        self.mark_changed(if rebased { 0 } else { entry.first_line }, edits);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut entry) = self.redo.pop() else {
            return false;
        };
        let Some(rebased) = self.rebase_history_snapshot(&mut entry.snapshot) else {
            self.redo.push(entry);
            return false;
        };
        if rebased {
            entry.edits = None;
        }
        let edits = entry.edits.clone();
        self.undo.push_back(HistoryEntry {
            snapshot: std::mem::replace(&mut self.current, entry.snapshot),
            first_line: entry.first_line,
            order: crate::history::next_order(),
            edits: entry.edits,
        });
        self.auto_pairs.clear();
        self.group = None;
        self.normalize_selections();
        self.mark_changed(if rebased { 0 } else { entry.first_line }, edits);
        true
    }

    pub fn insert(&mut self, text: &str, group: bool) -> bool {
        let selection = self.selection().range();
        let normalized = if text.contains(['\r', '\n']) {
            Cow::Owned(self.current.eol.normalize(text))
        } else {
            Cow::Borrowed(text)
        };
        if self.has_extra_selections() {
            return self.replace_selections(&normalized);
        }
        let kind = if group && selection.is_empty() && !text.contains(['\r', '\n']) {
            Edit::Typing
        } else {
            Edit::Separate
        };
        self.replace(selection, &normalized, kind)
    }

    fn move_auto_pairs(&mut self, range: &Range<usize>, inserted: usize) {
        let translate = |at| {
            if at < range.start {
                Some(at)
            } else if at >= range.end {
                Some(at - (range.end - range.start) + inserted)
            } else {
                None
            }
        };
        self.auto_pairs.retain_mut(|pair| {
            if let (Some(open), Some(close)) = (translate(pair.open), translate(pair.close)) {
                pair.open = open;
                pair.close = close;
                true
            } else {
                false
            }
        });
    }

    pub fn insert_pair(&mut self, open: u8, close: u8) -> bool {
        let selection = self.selection();
        let range = selection.range();
        if range.is_empty()
            && let Some(next) = self.rope().get_char(self.rope().byte_to_char(range.end))
            && !next.is_whitespace()
            && !")]}:;>".contains(next)
        {
            return false;
        }
        let mut text = String::with_capacity(range.len() + 2);
        text.push(char::from(open));
        for chunk in self.selected_text().chunks() {
            text.push_str(chunk);
        }
        text.push(char::from(close));
        if !self.replace(range.clone(), &text, Edit::Separate) {
            return false;
        }
        self.select(selection.anchor + 1, selection.head + 1);
        self.auto_pairs.push(AutoPair {
            open: range.start,
            close: range.end + 1,
            closing: char::from(close),
        });
        true
    }

    /// A manually typed pair now surrounds the caret. Both delimiters occupy
    /// one character of the same UTF-8 width, including full-width brackets.
    pub(super) fn track_typed_pair(&mut self, closing: char) {
        let close = self.caret();
        self.auto_pairs.push(AutoPair {
            open: close - closing.len_utf8(),
            close,
            closing,
        });
    }

    pub fn skip_closer(&mut self, closing: char) -> bool {
        let at = self.caret();
        if self.selection().range().is_empty()
            && self
                .auto_pairs
                .iter()
                .any(|pair| pair.close == at && pair.closing == closing)
        {
            self.move_to(at + closing.len_utf8(), false);
            true
        } else {
            false
        }
    }

    pub fn delete_pair(&mut self) -> bool {
        let at = self.caret();
        let Some(pair) = self.auto_pairs.iter().find(|pair| {
            pair.close == at && pair.open + pair.closing.len_utf8() == at
        }) else { return false };
        self.selection().range().is_empty()
            && self.replace(pair.open..at + pair.closing.len_utf8(), "", Edit::Separate)
    }

    pub fn enter(&mut self) -> bool {
        let start = self.selection().range().start;
        let line = self.line(start);
        let indent: String = self
            .rope()
            .byte_slice(self.line_start(line)..start)
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .collect();
        let text = format!("{}{indent}", self.current.eol.separator());
        self.replace(self.selection().range(), &text, Edit::Separate)
    }

    pub fn insert_template(
        &mut self,
        range: Range<usize>,
        template: &str,
        selection: Range<usize>,
    ) -> bool {
        let separator = self.current.eol.separator();
        let line_break_width = separator.len() - 1;
        let map = |offset| {
            range.start
                + offset
                + template.as_bytes()[..offset]
                    .iter()
                    .filter(|&&byte| byte == b'\n')
                    .count()
                    * line_break_width
        };
        let anchor = map(selection.start);
        let head = map(selection.end);
        let text = template.replace('\n', separator);
        if self.replace(range, &text, Edit::Separate) {
            self.select(anchor, head);
            true
        } else {
            false
        }
    }

    pub fn indent(&mut self, reverse: bool) -> bool {
        let selection = self.selection();
        let range = selection.range();
        let indentation = self.indentation;
        if range.is_empty() && !reverse {
            let line = self.line(range.start);
            let prefix = self.rope().byte_slice(self.line_start(line)..range.start);
            let column =
                indentation.column(prefix.chars().map(|c| if c == '\t' { b'\t' } else { b' ' }));
            let text = if indentation.spaces {
                indentation.prefix(indentation.width - column % indentation.width)
            } else {
                "\t".to_owned()
            };
            return self.insert(&text, false);
        }
        let first = self.line(range.start);
        let last = self.line(if range.is_empty() {
            range.end
        } else {
            range.end - 1
        });
        let start = self.line_start(first);
        let end = self.line_start(last + 1);
        let mut text = String::with_capacity(end - start);
        let mut anchor = selection.anchor;
        let mut head = selection.head;
        for line in first..=last {
            let from = self.line_start(line);
            let to = self.line_start(line + 1);
            let source = self.rope().byte_slice(from..to);
            let (removed, inserted) = if reverse {
                let mut remove = 0;
                let mut column = 0;
                for byte in source
                    .bytes()
                    .take_while(|&byte| matches!(byte, b' ' | b'\t'))
                {
                    if column >= indentation.width {
                        break;
                    }
                    remove += 1;
                    column = indentation.advance(column, byte);
                }
                (remove, 0)
            } else {
                let prefix = indentation.prefix(indentation.width);
                text.push_str(&prefix);
                (0, prefix.len())
            };
            for (byte, shifted) in [(selection.anchor, &mut anchor), (selection.head, &mut head)] {
                if byte >= from {
                    *shifted += inserted;
                    *shifted -= removed.min(byte - from);
                }
            }
            for chunk in source.byte_slice(removed..).chunks() {
                text.push_str(chunk);
            }
        }
        if self.replace(start..end, &text, Edit::Separate) {
            self.select(anchor, head);
            true
        } else {
            // An outdent on an unindented line keeps its caret or selection.
            self.select(selection.anchor, selection.head);
            false
        }
    }

    pub fn offset_char(&self, byte: usize, forward: bool) -> usize {
        let mut cursor = GraphemeCursor::new(byte, self.len(), true);
        let lookup = if forward {
            byte
        } else {
            byte.saturating_sub(1)
        };
        let (mut chunk, mut start, _, _) = self.rope().chunk_at_byte(lookup);
        loop {
            let result = if forward {
                cursor.next_boundary(chunk, start)
            } else {
                cursor.prev_boundary(chunk, start)
            };
            let lookup = match result {
                Ok(next) => return next.unwrap_or(byte),
                Err(GraphemeIncomplete::NextChunk) => cursor.cur_cursor(),
                Err(GraphemeIncomplete::PrevChunk) => start.saturating_sub(1),
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (text, offset, _, _) = self.rope().chunk_at_byte(end - 1);
                    cursor.provide_context(&text[..end - offset], offset);
                    continue;
                }
                Err(GraphemeIncomplete::InvalidOffset) => return byte,
            };
            (chunk, start, _, _) = self.rope().chunk_at_byte(lookup);
        }
    }

    pub(super) fn clamp_boundary(&self, byte: usize) -> usize {
        let byte = byte.min(self.len());
        let rope = self.rope();
        let boundary = rope.char_to_byte(rope.byte_to_char(byte));
        if boundary > 0
            && boundary < self.len()
            && rope.byte(boundary - 1) == b'\r'
            && rope.byte(boundary) == b'\n'
        {
            boundary - 1
        } else {
            boundary
        }
    }

    pub fn offset_word(&self, byte: usize, forward: bool) -> usize {
        let rope = self.rope();
        let at = rope.byte_to_char(byte);
        let mut cursor = rope.chars_at(at);
        let mut count = 0;
        let mut kind = None;
        while let Some(c) = if forward {
            cursor.next()
        } else {
            cursor.prev()
        } {
            let next_kind = if c.is_whitespace() {
                0
            } else if word_char(c) {
                1
            } else {
                2
            };
            match kind {
                Some(0) | None => kind = Some(next_kind),
                Some(prior) if prior != next_kind => break,
                _ => {}
            }
            count += 1;
        }
        let index = if forward { at + count } else { at - count };
        let byte = rope.char_to_byte(index);
        self.clamp_boundary(byte)
    }

    pub fn word_at(&self, byte: usize) -> Range<usize> {
        let rope = self.rope();
        let line = self.line(byte);
        let first = rope.byte_to_char(self.line_start(line));
        let last = rope.byte_to_char(self.line_end(line));
        if first == last {
            return byte..byte;
        }
        let index = rope.byte_to_char(byte).min(last - 1);
        let is_word = word_char(rope.char(index));
        let is_space = rope.char(index).is_whitespace();
        let same = |c: char| word_char(c) == is_word && c.is_whitespace() == is_space;
        let mut left = rope.chars_at(index);
        let start = index
            - (first..index)
                .take_while(|_| left.prev().is_some_and(same))
                .count();
        let mut right = rope.chars_at(index + 1);
        let end = index
            + 1
            + (index + 1..last)
                .take_while(|_| right.next().is_some_and(same))
                .count();
        rope.char_to_byte(start)..rope.char_to_byte(end)
    }

    pub fn find(&self, query: &str, backwards: bool) -> Option<Range<usize>> {
        if query.is_empty() {
            return None;
        }
        let literal = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
            .ok()?;
        let selection = self.selection().range();
        let pivot = if backwards {
            selection.start
        } else {
            selection.end
        };
        let first = if backwards {
            0..pivot
        } else {
            pivot..self.len()
        };
        for range in [first, 0..self.len()] {
            if let Some(found) = self.find_in(
                &literal,
                range,
                backwards,
                query.contains([
                    '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
                ]),
            ) {
                let end = self.clamp_boundary(found.end);
                let end = if end != found.end {
                    self.offset_char(end, true)
                } else {
                    end
                };
                return Some(self.clamp_boundary(found.start)..end);
            }
        }
        None
    }

    fn find_in(
        &self,
        query: &Regex,
        range: Range<usize>,
        backwards: bool,
        multiline: bool,
    ) -> Option<Range<usize>> {
        if range.is_empty() {
            return None;
        }
        let search = |start, end| {
            let row = self.rope().byte_slice(start..end);
            let text = Cow::from(row);
            let mut matches = query.find_iter(&text);
            let found = if backwards {
                matches.last()?
            } else {
                matches.next()?
            };
            Some(start + found.start()..start + found.end())
        };
        if multiline {
            return search(range.start, range.end);
        }
        let start = self.line(range.start);
        let end = self.line(range.end);
        for step in 0..=end - start {
            let line = if backwards { end - step } else { start + step };
            let from = self.line_start(line).max(range.start);
            let to = self.line_end(line).min(range.end);
            if from < to
                && let Some(found) = search(from, to)
            {
                return Some(found);
            }
        }
        None
    }
}

fn word_char(value: char) -> bool {
    static WORD: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"^\w$").expect("Unicode word regex"));
    if value.is_ascii() {
        value.is_ascii_alphanumeric() || value == '_'
    } else {
        WORD.is_match(value.encode_utf8(&mut [0; 4]))
    }
}

#[cfg(test)]
mod tests {
    use super::{Buffer, Edit};

    #[test]
    fn editing_crlf_and_unicode_preserves_surrounding_document() {
        let mut buffer = Buffer::new("第一行\r\n\t中e\u{301}🧑‍💻\r\n末行");
        let at = buffer.line_start(1);
        assert_eq!(buffer.offset_char(at, false), at - 2);
        assert_eq!(buffer.offset_char(at - 2, true), at);
        assert!(!buffer.replace(at - 1..at, "", Edit::Separate));
        let end = buffer.line_end(1);
        let emoji = buffer.offset_char(end, false);
        assert_eq!(buffer.rope().byte_slice(emoji..end), "🧑‍💻");
        assert_eq!(
            buffer
                .rope()
                .byte_slice(buffer.offset_char(emoji, false)..emoji),
            "e\u{301}"
        );
        buffer.move_to(end, false);
        assert!(buffer.enter());
        assert_eq!(buffer.rope(), "第一行\r\n\t中e\u{301}🧑‍💻\r\n\t\r\n末行");
        assert_eq!(buffer.position(), (3, 2));
    }

    #[test]
    fn undo_restores_saved_identity_and_does_not_join_across_saved_edits() {
        let mut buffer = Buffer::new("abc");
        assert_eq!(buffer.history_order(false), None);
        assert_eq!(buffer.last_edit_order(), None);
        buffer.move_to(3, false);
        assert!(buffer.insert("d", true));
        let order = buffer.history_order(false).unwrap();
        assert!(buffer.insert("e", true));
        let typed = buffer.revision();
        assert_eq!(buffer.map_pane_byte(0, 3), Some((5, true)));
        assert!(buffer.history_order(false).unwrap() > order);
        buffer.mark_saved();
        assert!(buffer.insert("f", true));
        let latest_edit = buffer.last_edit_order().unwrap();
        assert_eq!(buffer.history_order(false), Some(latest_edit));
        assert!(!buffer.is_saved());
        assert!(buffer.undo());
        assert!(buffer.history_order(true).unwrap() > latest_edit);
        assert_eq!(buffer.last_edit_order(), Some(latest_edit));
        assert!(buffer.is_saved());
        assert_eq!(buffer.rope(), "abcde");
        assert!(buffer.undo());
        assert_eq!(buffer.rope(), "abc");
        let undone = buffer.revision();
        assert_eq!(buffer.map_pane_byte(typed, 5), Some((3, true)));
        assert!(buffer.redo());
        assert_eq!(buffer.map_pane_byte(undone, 3), Some((5, true)));
        assert!(buffer.history_order(false).unwrap() > latest_edit);
        assert_eq!(buffer.last_edit_order(), Some(latest_edit));
        assert!(buffer.is_saved());
        assert!(buffer.insert("g", true));
        assert!(!buffer.redo());
        assert!(!buffer.is_saved());
    }

    #[test]
    fn finds_distant_unicode_and_multiline_matches_with_byte_ranges() {
        let text = format!("{}中É then\nnext 中é", "开头\n".repeat(60_000));
        let mut buffer = Buffer::new(&text);
        let first = buffer.find("中é", false).unwrap();
        assert_eq!(&text[first.clone()], "中É");
        buffer.select(first.start, first.end);
        let last = buffer.find("中é", false).unwrap();
        assert_eq!(&text[last.clone()], "中é");
        buffer.select(last.start, last.end);
        assert_eq!(buffer.find("中é", true), Some(first));
        let spanning = buffer.find("THEN\nnext", false).unwrap();
        assert_eq!(&text[spanning], "then\nnext");
    }
}
