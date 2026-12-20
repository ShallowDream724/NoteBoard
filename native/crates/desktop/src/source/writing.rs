//! Small, committed-input rules for source editing. All offsets are UTF-8 byte
//! positions. Pasted text, multi-cursor edits and code literals bypass these rules.
use super::{SourceEditor, structure, syntax};
use std::borrow::Cow;

impl SourceEditor {
    pub(super) fn markdown_symbol(&mut self, text: &str) -> bool {
        if self.syntax.notes.is_none()
            || !self.selection().is_empty()
            || self.buffer.has_extra_selections()
            || text.len() > 1024
            || !text.ends_with([
                '：', '·', '￥', '¥', '$', '】', '）', '》', '」', '”', '’', '*', '_', '~', '=', '`',
            ])
        {
            return false;
        }
        let caret = self.caret();
        let line = self.buffer.line(caret);
        let start = self.buffer.line_start(line);
        if let Some(symbol) = text.chars().next().filter(|c| c.len_utf8() == text.len())
            && symbol != '`'
            && self.buffer.skip_closer(match symbol {
                '￥' | '¥' => '$',
                _ => symbol,
            })
        {
            return true;
        }
        if caret - start > 1024 || !self.syntax.prose(line) {
            return false;
        }
        let prefix = Cow::from(self.buffer.rope().byte_slice(start..caret));
        let candidate = format!("{prefix}{text}");
        let body = candidate.trim_start_matches(' ');
        if candidate.len() - body.len() <= 3 {
            let normalized = match body {
                "：：：" => Some(":::"),
                "···" => Some("```"),
                _ => None,
            };
            if let Some(fence) = normalized {
                return self.buffer.insert_template(
                    start..caret,
                    &format!("{}{fence}", &candidate[..candidate.len() - body.len()]),
                    candidate.len() - body.len() + 3..candidate.len() - body.len() + 3,
                );
            }
        }
        // Consecutive ticks at the start remain available for the code fence.
        if text == "`"
            && prefix.trim_start() == "`"
            && self.buffer.rope().get_byte(caret) == Some(b'`')
        {
            return self.buffer.insert_template(caret..caret + 1, "``", 2..2);
        }
        if text == "`" && self.buffer.skip_closer('`') {
            return true;
        }
        for (pair, closer) in [
            ("$$", "$"),
            ("￥￥", "￥"),
            ("¥¥", "¥"),
            ("****", "**"),
            ("====", "=="),
            ("____", "__"),
            ("~~~~", "~~"),
            ("``", "`"),
            ("【】", "】"),
            ("（）", "）"),
            ("《》", "》"),
            ("「」", "」"),
            ("“”", "”"),
            ("‘’", "’"),
        ] {
            let Some(before) = candidate.strip_suffix(pair) else {
                continue;
            };
            if before.ends_with(closer)
                || structure::in_inline_literal(before)
                || before.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
            {
                return false;
            }
            let (replacement, right) = match pair {
                "￥￥" | "¥¥" => ("$$", 1),
                _ => (pair, closer.len()),
            };
            let offset = before.len().min(caret - start);
            let normalized = format!("{}{replacement}", &before[offset..]);
            let at = normalized.len() - right;
            let inserted = self
                .buffer
                .insert_template(start + offset..caret, &normalized, at..at);
            if inserted
                && let Some(c) = replacement.chars().last()
                && c.len_utf8() == right
            {
                self.buffer.track_typed_pair(c);
            }
            return inserted;
        }
        for sign in ['￥', '¥'] {
            if let Some((head, value)) = candidate
                .strip_suffix(sign)
                .and_then(|s| s.rsplit_once(sign))
                && !value.is_empty()
                && !value.starts_with(char::is_whitespace)
                && !value.ends_with(char::is_whitespace)
                && !head.ends_with('\\')
                && !structure::in_inline_literal(head)
                && value
                    .chars()
                    .any(|c| c.is_alphabetic() || "+-=^\\_".contains(c))
            {
                let offset = head.len().min(caret - start);
                let converted = format!("{}${value}$", &head[offset..]);
                let end = converted.len();
                return self
                    .buffer
                    .insert_template(start + offset..caret, &converted, end..end);
            }
        }
        false
    }

    pub(super) fn enter_markdown_block(&mut self) -> bool {
        if self.syntax.notes.is_none() || !self.selection().is_empty() {
            return false;
        }
        let caret = self.caret();
        let line = self.buffer.line(caret);
        let start = self.buffer.line_start(line);
        let end = self.buffer.line_end(line);
        if end - start > 256 {
            return false;
        }
        let row = Cow::from(self.buffer.rope().byte_slice(start..end));
        let marker = row.trim_start_matches(' ');
        let indent = &row[..row.len() - marker.len()];
        if indent.len() > 3 {
            return false;
        }
        let closing = if marker == "$$" && caret >= end - 1 {
            "$$"
        } else if caret == end
            && let Some((_, width, _)) = syntax::fence_delimiter(&row)
        {
            &marker[..width]
        } else {
            return false;
        };
        // Don't insert a second closer on a pre-existing fence. Keep work
        // bounded when syntax indexing has not yet reached the end of a file.
        if self.syntax.indexed_code_fence_partner(line).is_some()
            || !(self.syntax.fence_open(line) || self.syntax.prose(line))
        {
            return false;
        }
        let lines = self.buffer.line_count();
        if lines > line + 1 && !self.syntax.knows(lines - 1) {
            return false;
        }
        let insert = format!("\n{indent}\n{indent}{closing}");
        let at = 1 + indent.len();
        self.buffer.insert_template(end..end, &insert, at..at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::visual_hints;

    #[test]
    fn typed_chinese_fences_start_an_editable_source_line_and_undo_cleanly() {
        for (typed, source) in [("￥￥", "$$\n\n$$"), ("···js", "```js\n\n```")] {
            let mut editor = SourceEditor::new("");
            editor.set_language("markdown");
            for symbol in typed.chars() {
                editor.syntax.invalidate_from(0);
                editor.syntax.advance(editor.buffer.rope(), 1);
                editor.type_text(&symbol.to_string(), false);
            }
            editor.syntax.invalidate_from(0);
            editor.syntax.advance(editor.buffer.rope(), 1);
            assert!(editor.enter_markdown_block(), "{}", editor.text());
            assert_eq!(editor.text(), source);
            assert_eq!(editor.caret(), source.find('\n').unwrap() + 1);
            assert!(editor.buffer.undo());
            assert_eq!(editor.text(), source.lines().next().unwrap());
        }
    }

    #[test]
    fn source_pairs_close_without_an_extra_delimiter_and_keep_surrounding_pairs() {
        let mut editor = SourceEditor::new("");
        for symbol in "【】￥￥x￥】后".chars() {
            editor.syntax.invalidate_from(0);
            editor.syntax.advance(editor.buffer.rope(), 1);
            editor.type_text(&symbol.to_string(), false);
        }
        assert_eq!(editor.text(), "【$x$】后");
        assert_eq!(editor.caret(), editor.text().len());
        editor.type_text("（）", false);
        assert!(editor.buffer.delete_pair());
        assert_eq!(editor.text(), "【$x$】后");
    }

    #[test]
    fn filling_a_highlight_pair_in_source_preserves_markdown_and_history() {
        use noteboard_document::{Document, Format};

        let mut editor = SourceEditor::new("");
        editor.set_language("markdown");
        for _ in 0..4 {
            editor.syntax.invalidate_from(0);
            editor.syntax.advance(editor.buffer.rope(), 1);
            editor.type_text("=", false);
        }
        assert_eq!(editor.text(), "====");
        assert_eq!(editor.caret(), 2);
        editor.type_text("111", false);
        assert_eq!(editor.text(), "==111==");
        assert_eq!(editor.caret(), 5);
        assert!(editor.buffer.undo());
        assert_eq!(editor.text(), "====");
        assert!(editor.buffer.redo());
        assert_eq!(editor.text(), "==111==");

        let document = Document::open(Format::Markdown, &editor.text());
        let text = &document.block_slice()[0].node.as_ref().unwrap()["content"][0];
        assert_eq!(text["text"], "111");
        assert_eq!(text["marks"][0]["attrs"]["color"], "#fef08a");
        assert_eq!(document.try_serialize().unwrap(), "==111==");
    }

    #[test]
    fn visual_completion_uses_the_authoring_catalog_without_pasting_sample_content() {
        let (start, list) = visual_hints("：：： ta", true).unwrap();
        assert_eq!(start, "：：： ".len());
        assert!(list.iter().any(|h| h.text == "table 2*3"));
        let (_, fields) = visual_hints("::: table align=ri", true).unwrap();
        assert_eq!(fields[0].text, "right");
        assert!(visual_hints("::: note", true).is_none());
        assert!(
            visual_hints("路径 \\b", false)
                .unwrap()
                .1
                .iter()
                .any(|h| h.text == "b{}")
        );
    }
}
