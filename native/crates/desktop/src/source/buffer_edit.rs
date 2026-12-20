use std::{
    borrow::Cow,
    collections::{BTreeSet, VecDeque},
    ops::Range,
};

use super::{Buffer, Edit, Selection};

struct Planned<'a> {
    range: Range<usize>,
    text: Cow<'a, str>,
    primary: bool,
}

type SelectionState = (Selection, Vec<Selection>);

#[derive(Default)]
pub(super) struct SelectionHistory {
    undo: VecDeque<SelectionState>,
    redo: Vec<SelectionState>,
}

impl Buffer {
    pub fn extra_selections(&self) -> &[Selection] {
        &self.current.extra_selections
    }

    pub fn has_extra_selections(&self) -> bool {
        !self.extra_selections().is_empty()
    }

    pub fn add_cursor(&mut self, position: usize) -> bool {
        let at = self.clamp_boundary(position);
        let touches = |selection: Selection| {
            let range = selection.range();
            range.start <= at && at <= range.end
        };
        if self.extra_selections().len() == 255 || self.selections().any(touches) {
            return false;
        }
        self.remember_selection();
        let primary = std::mem::replace(
            &mut self.current.selection,
            Selection {
                anchor: at,
                head: at,
            },
        );
        self.current.extra_selections.push(primary);
        self.auto_pairs.clear();
        self.group = None;
        true
    }

    pub fn clear_extra_selections(&mut self) {
        if self.has_extra_selections() {
            self.remember_selection();
            self.current.extra_selections.clear();
        }
    }

    pub(super) fn remember_selection(&mut self) {
        let history = &mut self.selection_history;
        if history.undo.len() == 128 {
            history.undo.pop_front();
        }
        history.undo.push_back((
            self.current.selection,
            self.current.extra_selections.clone(),
        ));
        history.redo.clear();
    }

    pub fn replay_selection(&mut self, redo: bool) -> bool {
        let previous = (
            self.current.selection,
            self.current.extra_selections.clone(),
        );
        let history = &mut self.selection_history;
        let state = if redo {
            history
                .redo
                .pop()
                .inspect(|_| history.undo.push_back(previous))
        } else {
            history
                .undo
                .pop_back()
                .inspect(|_| history.redo.push(previous))
        };
        let Some((primary, extra)) = state else {
            return false;
        };
        self.current.selection = primary;
        self.current.extra_selections = extra;
        self.group = None;
        self.auto_pairs.clear();
        true
    }

    pub(super) fn normalize_selections(&mut self) {
        let old = std::mem::take(&mut self.current.extra_selections);
        let primary = self.current.selection;
        self.current.selection = self.clamped(primary);
        for selection in old {
            let selection = self.clamped(selection);
            let range = selection.range();
            let touches = |known: Selection| {
                let other = known.range();
                other.start <= range.end && range.start <= other.end
            };
            if !self.selections().any(touches) {
                self.current.extra_selections.push(selection);
            }
        }
    }

    fn clamped(&self, selection: Selection) -> Selection {
        Selection {
            anchor: self.clamp_boundary(selection.anchor),
            head: self.clamp_boundary(selection.head),
        }
    }

    fn selections(&self) -> impl Iterator<Item = Selection> + '_ {
        std::iter::once(self.current.selection).chain(self.extra_selections().iter().copied())
    }

    pub fn copy_selections(&self) -> Option<String> {
        let mut ranges: Vec<_> = self
            .selections()
            .map(Selection::range)
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_by_key(|range| range.start);
        if ranges.is_empty() {
            return None;
        }
        let mut text = String::new();
        for (index, range) in ranges.into_iter().enumerate() {
            if index > 0 {
                text.push_str(self.line_ending().separator());
            }
            for chunk in self.rope().byte_slice(range).chunks() {
                text.push_str(chunk);
            }
        }
        Some(text)
    }

    pub fn replace_selections(&mut self, text: &str) -> bool {
        self.edit_selections(|_, selection| (selection.range(), Cow::Borrowed(text)))
    }

    pub fn delete_at_selections(&mut self, forward: bool, word: bool) -> bool {
        self.edit_selections(|buffer, selection| {
            let mut range = selection.range();
            if range.is_empty() {
                let at = range.start;
                let other = if word {
                    buffer.offset_word(at, forward)
                } else {
                    buffer.offset_char(at, forward)
                };
                range = at.min(other)..at.max(other);
            }
            (range, Cow::Borrowed(""))
        })
    }

    pub fn enter_at_selections(&mut self) -> bool {
        self.edit_selections(|buffer, selection| {
            let range = selection.range();
            let indent: String = buffer
                .rope()
                .byte_slice(buffer.line_start(buffer.line(range.start))..range.start)
                .chars()
                .take_while(|character| matches!(character, ' ' | '\t'))
                .collect();
            let text = format!("{}{indent}", buffer.line_ending().separator());
            (range, Cow::Owned(text))
        })
    }

    pub fn indent_at_selections(&mut self, reverse: bool) -> bool {
        let indent = self.indentation;
        if !reverse
            && self
                .selections()
                .all(|selection| selection.range().is_empty())
        {
            return self.edit_selections(|buffer, selection| {
                let range = selection.range();
                let first = buffer.line_start(buffer.line(range.start));
                let column = indent.column(
                    buffer
                        .rope()
                        .byte_slice(first..range.start)
                        .chars()
                        .map(|c| if c == '\t' { b'\t' } else { b' ' }),
                );
                let text = if indent.spaces {
                    indent.prefix(indent.width - column % indent.width)
                } else {
                    "\t".to_owned()
                };
                (range, Cow::Owned(text))
            });
        }
        let lines: BTreeSet<_> = self
            .selections()
            .flat_map(|selection| self.lines_for_range(selection.range()))
            .collect();
        let edits = lines
            .into_iter()
            .filter_map(|line| {
                let from = self.line_start(line);
                if !reverse {
                    return Some((from, 0, indent.prefix(indent.width)));
                }
                let mut column = 0;
                let count = self
                    .rope()
                    .byte_slice(from..self.line_end(line))
                    .bytes()
                    .take_while(|&byte| {
                        if column >= indent.width || !matches!(byte, b' ' | b'\t') {
                            return false;
                        }
                        column = indent.advance(column, byte);
                        true
                    })
                    .count();
                (count > 0).then(|| (from, count, String::new()))
            })
            .collect();
        self.replace_prefixes(edits)
    }

    fn edit_selections<'a>(
        &mut self,
        mut edit: impl FnMut(&Self, Selection) -> (Range<usize>, Cow<'a, str>),
    ) -> bool {
        let mut edits: Vec<_> = self
            .selections()
            .enumerate()
            .map(|(index, selection)| {
                let (range, text) = edit(self, selection);
                Planned {
                    range,
                    text,
                    primary: index == 0,
                }
            })
            .collect();
        edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
        let mut plan: Vec<Planned<'_>> = Vec::with_capacity(edits.len());
        for edit in edits {
            if let Some(previous) = plan.last_mut()
                && (previous.range.end > edit.range.start || previous.range == edit.range)
            {
                previous.range.end = previous.range.end.max(edit.range.end);
                if edit.primary {
                    previous.primary = true;
                    previous.text = edit.text;
                }
            } else {
                plan.push(edit);
            }
        }
        let mut changed = plan
            .iter()
            .filter(|edit| self.rope().byte_slice(edit.range.clone()) != edit.text.as_ref());
        let Some(first) = changed.next() else {
            return false;
        };
        let dirty = self.line(first.range.start).saturating_sub(1);
        let changes = std::iter::once(first).chain(changed).rev()
            .map(|edit| super::PositionEdit::new(&edit.range, edit.text.len())).collect();
        self.record_edit(dirty, false);
        for edit in plan.iter().rev() {
            let start = self.rope().byte_to_char(edit.range.start);
            let end = self.rope().byte_to_char(edit.range.end);
            self.current.text.remove(start..end);
            self.current.text.insert(start, &edit.text);
        }
        self.current.extra_selections.clear();
        let (mut previous, mut mapped) = (0, 0);
        for edit in plan {
            mapped += edit.range.start - previous + edit.text.len();
            previous = edit.range.end;
            let selection = Selection {
                anchor: mapped,
                head: mapped,
            };
            if edit.primary {
                self.current.selection = selection;
            } else {
                self.current.extra_selections.push(selection);
            }
        }
        self.normalize_selections();
        self.auto_pairs.clear();
        self.group = None;
        self.mark_authored_change(dirty, Some(changes));
        self.current.id = self.revision;
        true
    }

    pub fn selected_lines(&self) -> Range<usize> {
        self.lines_for_range(self.selection().range())
    }

    fn lines_for_range(&self, range: Range<usize>) -> Range<usize> {
        let first = self.line(range.start);
        let last = self.line(if range.is_empty() {
            range.end
        } else {
            range.end - 1
        });
        first..last + 1
    }

    pub fn select_lines(&mut self) {
        let lines = self.selected_lines();
        self.select(self.line_start(lines.start), self.line_start(lines.end));
    }

    pub fn toggle_comments(&mut self, prefix: &str) -> bool {
        let mut lines = Vec::new();
        let mut all_commented = true;
        for line in self.selected_lines() {
            let start = self.line_start(line);
            let row = Cow::from(self.rope().byte_slice(start..self.line_end(line)));
            let content = row.trim_start_matches([' ', '\t']);
            if content.is_empty() {
                continue;
            }
            let comment = content.strip_prefix(prefix);
            all_commented &= comment.is_some();
            let remove = comment.map_or(0, |after| {
                prefix.len() + usize::from(after.starts_with(' '))
            });
            lines.push((start + row.len() - content.len(), remove));
        }
        let edits = lines
            .into_iter()
            .map(|(start, remove)| {
                if all_commented {
                    (start, remove, String::new())
                } else {
                    (start, 0, format!("{prefix} "))
                }
            })
            .collect();
        self.replace_prefixes(edits)
    }

    pub fn replace_prefixes(&mut self, edits: Vec<(usize, usize, String)>) -> bool {
        let Some(&(from, _, _)) = edits.first() else {
            return false;
        };
        let &(last, amount, _) = edits.last().unwrap();
        let end = last + amount;
        let before: Vec<_> = self.selections().collect();
        let mut mapped = before.clone();
        let mut output = String::with_capacity(end - from);
        let mut previous = from;
        for (start, amount, replacement) in edits {
            for chunk in self.rope().byte_slice(previous..start).chunks() {
                output.push_str(chunk);
            }
            for (original, current) in before.iter().zip(&mut mapped) {
                for (old, position) in [
                    (original.anchor, &mut current.anchor),
                    (original.head, &mut current.head),
                ] {
                    if old >= start + amount {
                        *position = *position - amount + replacement.len();
                    } else if old >= start {
                        *position = from + output.len() + (old - start).min(replacement.len());
                    }
                }
            }
            output.push_str(&replacement);
            previous = start + amount;
        }
        if !self.replace(from..end, &output, Edit::Separate) {
            return false;
        }
        self.current.selection = mapped[0];
        self.current.extra_selections = mapped[1..].to_vec();
        self.normalize_selections();
        true
    }

    pub fn delete_lines(&mut self) -> bool {
        let lines = self.selected_lines();
        let from = if lines.end == self.line_count() && lines.start > 0 {
            self.line_end(lines.start - 1)
        } else {
            self.line_start(lines.start)
        };
        self.replace(from..self.line_start(lines.end), "", Edit::Separate)
    }

    pub fn move_lines(&mut self, up: bool) -> bool {
        let lines = self.selected_lines();
        if (up && lines.start == 0) || (!up && lines.end == self.line_count()) {
            return false;
        }
        let affected = if up {
            lines.start - 1..lines.end
        } else {
            lines.start..lines.end + 1
        };
        let mut order: Vec<_> = affected.clone().collect();
        if up {
            order.rotate_left(1);
        } else {
            order.rotate_right(1);
        }
        let start = self.line_start(affected.start);
        let end = self.line_start(affected.end);
        let mut replaced = String::with_capacity(end - start);
        let mut destinations = Vec::with_capacity(order.len());
        let mut ends = Vec::with_capacity(order.len());
        for (slot, source) in affected.clone().zip(order) {
            destinations.push((source, start + replaced.len()));
            for chunk in self
                .rope()
                .byte_slice(self.line_start(source)..self.line_end(source))
                .chunks()
            {
                replaced.push_str(chunk);
            }
            for chunk in self
                .rope()
                .byte_slice(self.line_end(slot)..self.line_start(slot + 1))
                .chunks()
            {
                replaced.push_str(chunk);
            }
            ends.push((source, start + replaced.len()));
        }
        let before = self.selection();
        let offset = |byte| {
            if byte == self.line_start(lines.end)
                && byte > self.line_end(lines.end - 1)
                && before.anchor != before.head
            {
                return ends
                    .iter()
                    .find(|(line, _)| *line == lines.end - 1)
                    .unwrap()
                    .1;
            }
            let line = self.line(byte);
            let dest = destinations
                .iter()
                .find(|(source, _)| *source == line)
                .unwrap()
                .1;
            dest + byte - self.line_start(line)
        };
        let selection = (offset(before.anchor), offset(before.head));
        let changed = self.replace(start..end, &replaced, Edit::Separate);
        self.select(selection.0, selection.1);
        changed
    }

    pub fn copy_lines(&mut self, up: bool) -> bool {
        let lines = self.selected_lines();
        let start = self.line_start(lines.start);
        let end = self.line_start(lines.end);
        let unfinished = end == self.line_end(lines.end - 1);
        let separator = self.line_ending().separator();
        let insert = if up { start } else { end };
        let before = self.selection();
        let mut text = String::with_capacity(end - start + separator.len());
        if unfinished && !up {
            text.push_str(separator);
        }
        for chunk in self.rope().byte_slice(start..end).chunks() {
            text.push_str(chunk);
        }
        if unfinished && up {
            text.push_str(separator);
        }
        let offset = if up {
            0
        } else {
            end - start + if unfinished { separator.len() } else { 0 }
        };
        let changed = self.replace(insert..insert, &text, Edit::Separate);
        if changed {
            self.select(before.anchor + offset, before.head + offset);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_selected_final_text_keeps_the_selection_off_the_line_ending() {
        let mut buffer = Buffer::new("one\r\n二");
        let start = "one\r\n".len();
        buffer.select(start, buffer.len());
        assert!(buffer.move_lines(true));
        assert_eq!(buffer.rope().to_string(), "二\r\none");
        assert_eq!(buffer.selection().range(), 0.."二".len());
    }

    #[test]
    fn indenting_multiple_selections_preserves_the_selected_text() {
        let mut buffer = Buffer::new("alpha\r\nbeta");
        buffer.select(0, 5);
        assert!(buffer.add_cursor("alpha\r\nb".len()));
        assert!(buffer.indent_at_selections(false));
        assert_eq!(buffer.rope().to_string(), "  alpha\r\n  beta");
        assert_eq!(buffer.extra_selections()[0].range(), 2..7);
        assert!(buffer.undo());
        assert_eq!(buffer.rope().to_string(), "alpha\r\nbeta");
        assert_eq!(buffer.extra_selections()[0].range(), 0..5);
    }
}
