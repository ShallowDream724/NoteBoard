//! Input rules run against committed visual text, with the authored literal
//! already in history. The same parsers validate typed and loaded Markdown.
use super::{inline_len, project_change, rich_format::anchor_at, selection_error, slice};
use crate::{
    Document, EditError, SemanticAnchor, children, directives, inline, markdown, node_at,
    node_at_mut, positions, set_children, ty,
};
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde_json::{Value, json};
use std::ops::Range;

const LOCAL_BYTES: usize = 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum WritingFocus {
    Text,
    AfterInline,
    InlineMath(char),
    BlockMath,
    Code,
    Boundary,
}

pub struct WritingOutcome {
    pub caret: SemanticAnchor,
    pub focus: WritingFocus,
}

pub struct WritingText<'a> {
    pub text: String,
    pub cursor: usize,
    caret: &'a SemanticAnchor,
    parent: &'a Value,
    first: usize,
    first_byte: usize,
    whole_paragraph: bool,
}

impl WritingText<'_> {
    pub fn starts_paragraph(&self) -> bool {
        ty(self.parent) == "paragraph" && self.first == 0 && self.first_byte == 0
    }

    pub fn anchor(&self, mut byte: usize) -> SemanticAnchor {
        let mut at = self.caret.clone();
        let mut first_byte = self.first_byte;
        let path = at.path.last_mut().unwrap();
        for (index, leaf) in children(self.parent).iter().enumerate().skip(self.first) {
            let value = plain_leaf(leaf).expect("writing text contains only plain leaves");
            let len = value.len() - first_byte;
            if byte <= len {
                *path = index;
                at.byte_in_value = byte + first_byte;
                return at;
            }
            byte -= len;
            first_byte = 0;
        }
        unreachable!("offset belongs to the writing text")
    }
}

impl Document {
    pub fn writing_input_line(&self, at: &SemanticAnchor) -> Option<String> {
        let run = self.writing_text(at, LOCAL_BYTES, LOCAL_BYTES)?;
        (ty(run.parent) == "paragraph" && run.whole_paragraph && run.text.len() <= LOCAL_BYTES)
            .then_some(run.text)
    }

    /// Read adjacent plain leaves with an explicit byte budget on each side.
    /// Escaped punctuation may have a separate source span and text leaf.
    pub fn writing_text<'a>(
        &'a self,
        at: &'a SemanticAnchor,
        before: usize,
        after: usize,
    ) -> Option<WritingText<'a>> {
        let (value, parent, index) = text_leaf(self, at)?;
        let leaves = children(parent);
        let mut first = index;
        let mut first_byte = at.byte_in_value;
        let mut available = value;
        let mut remaining = before;
        while first_byte < remaining
            && first > 0
            && let Some(previous) = plain_leaf(&leaves[first - 1])
        {
            remaining -= first_byte;
            available = previous;
            first_byte = previous.len();
            first -= 1;
        }
        first_byte = available.ceil_char_boundary(first_byte.saturating_sub(remaining));
        let mut last = index;
        let mut last_byte = at.byte_in_value;
        let mut available = value;
        let mut remaining = after;
        while available.len() - last_byte < remaining
            && last + 1 < leaves.len()
            && let Some(next) = plain_leaf(&leaves[last + 1])
        {
            remaining -= available.len() - last_byte;
            available = next;
            last_byte = 0;
            last += 1;
        }
        last_byte = available.floor_char_boundary((last_byte + remaining).min(available.len()));
        let mut text = String::new();
        let mut cursor = 0;
        for i in first..=last {
            let value = plain_leaf(&leaves[i])?;
            let start = if i == first { first_byte } else { 0 };
            let end = if i == last { last_byte } else { value.len() };
            if i == index {
                cursor = text.len() + at.byte_in_value - start;
            }
            text.push_str(&value[start..end]);
        }
        let whole_paragraph = first == 0
            && first_byte == 0
            && last + 1 == leaves.len()
            && last_byte == available.len();
        Some(WritingText {
            text,
            cursor,
            caret: at,
            parent,
            first,
            first_byte,
            whole_paragraph,
        })
    }

    /// Only a committed edit that overlaps the recognized syntax may complete it.
    pub fn complete_writing_text(
        &mut self,
        at: &SemanticAnchor,
        input: &str,
    ) -> Result<Option<WritingOutcome>, EditError> {
        if input.is_empty() || input.len() > LOCAL_BYTES || input.contains(['\r', '\n']) {
            return Ok(None);
        }
        let Some(run) = self.writing_text(at, LOCAL_BYTES, LOCAL_BYTES) else {
            return Ok(None);
        };
        let parent = run.parent;
        let text = run.text.as_str();
        let end = run.cursor;
        let Some(start) = end.checked_sub(input.len()) else {
            return Ok(None);
        };
        if text.get(start..end) != Some(input) {
            return Ok(None);
        }
        let block_path = &at.path[..at.path.len() - 1];
        if ty(parent) == "paragraph"
            && run.first == 0
            && run.first_byte == 0
            && end <= 8
            && let Some(marker) = text.get(..end).and_then(space_marker)
        {
            let mut body = parent.clone();
            set_children(&mut body, slice(parent, end..inline_len(parent)));
            let node = match marker {
                Marker::Heading(level) => {
                    body["type"] = "heading".into();
                    body["attrs"]["level"] = level.into();
                    body
                }
                Marker::Quote => markdown::node("blockquote", vec![body]),
            };
            return self
                .write_input_block(at, block_path, node, WritingFocus::Text)
                .map(Some);
        }
        let typed = start..end;
        let Some(piece) = inline_piece(text, typed.clone()) else {
            return Ok(None);
        };
        if run.first_byte > 0 && piece.range.start == 0 {
            return Ok(None);
        }
        let mut nodes = piece.nodes;
        if let [image] = nodes.as_slice()
            && ty(image) == "image"
        {
            if piece.range != (0..text.len()) || !run.whole_paragraph || ty(parent) != "paragraph" {
                return Ok(None);
            }
            return self
                .write_input_block(at, block_path, image.clone(), WritingFocus::Boundary)
                .map(Some);
        }
        let from = run.anchor(piece.range.start);
        let to = run.anchor(piece.range.end.max(typed.end));
        let editing_between = piece.range.end > typed.end;
        let math = nodes.len() == 1 && ty(&nodes[0]) == "mathInline";
        let focus = if piece.range.end < typed.end {
            nodes.push(markdown::text(&text[piece.range.end..typed.end]));
            WritingFocus::Text
        } else if math && editing_between {
            WritingFocus::InlineMath(text[piece.range.clone()].chars().next().unwrap_or('$'))
        } else if editing_between {
            WritingFocus::Text
        } else {
            WritingFocus::AfterInline
        };
        // Do not carry source spans from the scratch parse into the document.
        nodes.iter_mut().for_each(positions::untrack);
        let caret = self.replace_selection(
            &from,
            &to,
            &[markdown::node("paragraph", nodes)],
            None,
            &[],
            false,
        )?;
        Ok(Some(WritingOutcome { caret, focus }))
    }

    /// Enter confirms an independently typed block opener. An empty math pair
    /// may still have its caret between the two visible symbols.
    pub fn complete_writing_block(
        &mut self,
        at: &SemanticAnchor,
    ) -> Result<Option<WritingOutcome>, EditError> {
        let Some(run) = self
            .writing_text(at, LOCAL_BYTES, LOCAL_BYTES)
            .filter(|run| {
                ty(run.parent) == "paragraph"
                    && run.whole_paragraph
                    && run.text.len() <= LOCAL_BYTES
            })
        else {
            return Ok(None);
        };
        let line = run.text.trim_end();
        let math = match line {
            "$$" | "￥￥" | "¥¥" => Some("$$"),
            "\\[" => Some("\\["),
            _ => None,
        };
        if math.is_none() && run.cursor < line.len() {
            return Ok(None);
        }
        let (node, focus) = if let Some(delimiter) = math {
            (
                json!({"type":"mathBlock","attrs":{"latex":"","delimiter":delimiter}}),
                WritingFocus::BlockMath,
            )
        } else if let Some(language) = fence_language(line) {
            let mut code = markdown::node("codeBlock", vec![]);
            if !language.is_empty() {
                code["attrs"]["language"] = language.into();
            }
            (code, WritingFocus::Code)
        } else if crate::is_markdown_rule(line) {
            // The normal structural paste path supplies a trailing paragraph
            // and its text anchor, in the same undo step as the rule.
            let caret = self.replace_selection(
                &run.anchor(0), &run.anchor(run.text.len()),
                &[markdown::node("horizontalRule", vec![])], None, &[], false,
            )?;
            return Ok(Some(WritingOutcome { caret, focus: WritingFocus::Text }));
        } else if let Some(label) = line
            .strip_prefix(":::")
            .or_else(|| line.strip_prefix("：：："))
            && let Some(node) = directives::parse(label.trim(), "", |name| {
                Some(
                    if matches!(name, "left" | "center" | "right" | "bg" | "blur") {
                        vec![markdown::node("paragraph", vec![])]
                    } else {
                        vec![]
                    },
                )
            })
            && !ty(&node).starts_with('_')
        {
            (node, WritingFocus::Text)
        } else {
            return Ok(None);
        };
        self.write_input_block(at, &at.path[..at.path.len() - 1], node, focus)
            .map(Some)
    }

    fn write_input_block(
        &mut self,
        at: &SemanticAnchor,
        path: &[usize],
        replacement: Value,
        focus: WritingFocus,
    ) -> Result<WritingOutcome, EditError> {
        let block = &self.block_slice()[at.block_index];
        let mut root = block.node.clone().ok_or_else(selection_error)?;
        *node_at_mut(&mut root, path).ok_or_else(selection_error)? = replacement;
        let edit = project_change(self, block.edit_range(), &[root])?;
        let block_index = *edit.indices.first().ok_or_else(selection_error)?;
        let root = edit.blocks[block_index]
            .node
            .as_ref()
            .ok_or_else(selection_error)?;
        let caret = if focus == WritingFocus::Text {
            let mut path = path.to_vec();
            let node = node_at(root, &path).ok_or_else(selection_error)?;
            first_text(block_index, &mut path, node).ok_or_else(selection_error)?
        } else {
            SemanticAnchor {
                block_index,
                path: path.to_vec(),
                byte_in_value: 0,
            }
        };
        edit.commit(self)?;
        Ok(WritingOutcome { caret, focus })
    }
}

fn first_text(block: usize, path: &mut Vec<usize>, node: &Value) -> Option<SemanticAnchor> {
    if matches!(ty(node), "paragraph" | "heading") {
        return anchor_at(block, path, 0, node);
    }
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        let found = first_text(block, path, child);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}

fn text_leaf<'a>(
    document: &'a Document,
    at: &SemanticAnchor,
) -> Option<(&'a str, &'a Value, usize)> {
    let (&index, parent) = at.path.split_last()?;
    let root = document.block_slice().get(at.block_index)?.node.as_ref()?;
    let parent = node_at(root, parent)?;
    if !matches!(ty(parent), "paragraph" | "heading") {
        return None;
    }
    let leaf = children(parent).get(index)?;
    let value = plain_leaf(leaf)?;
    value
        .is_char_boundary(at.byte_in_value)
        .then_some((value, parent, index))
}

fn plain_leaf(leaf: &Value) -> Option<&str> {
    (ty(leaf) == "text" && leaf["marks"].as_array().is_none_or(Vec::is_empty))
        .then(|| leaf["text"].as_str())
        .flatten()
}

enum Marker {
    Heading(u8),
    Quote,
}
fn space_marker(text: &str) -> Option<Marker> {
    let prefix = text.strip_suffix([' ', '　'])?;
    if matches!(prefix, ">" | "＞") {
        return Some(Marker::Quote);
    }
    (matches!(prefix.len(), 1..=6) && prefix.bytes().all(|c| c == b'#'))
        .then_some(Marker::Heading(prefix.len() as u8))
}

fn fence_language(line: &str) -> Option<&str> {
    let marker = line.chars().next().filter(|c| matches!(c, '`' | '·'))?;
    let tail = line.trim_start_matches(marker);
    if (line.len() - tail.len()) / marker.len_utf8() < 3 {
        return None;
    }
    let lang = tail.trim();
    lang.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_+-#".contains(&b))
        .then_some(lang)
}

struct Piece {
    range: Range<usize>,
    nodes: Vec<Value>,
}

fn inline_piece(text: &str, typed: Range<usize>) -> Option<Piece> {
    if !text.contains(['*', '_', '~', '`', '$', '￥', '¥', '\\', ']']) && !text.contains("==") {
        return None;
    }
    let options = Options::ENABLE_MATH | Options::ENABLE_STRIKETHROUGH;
    let (masked, commands) = inline::prepare(text, options);
    let mut candidates = commands
        .into_iter()
        .map(|command| command.range)
        .collect::<Vec<_>>();
    let mut verbatim = Vec::new();
    for (event, range) in Parser::new_ext(&masked, options).into_offset_iter() {
        match event {
            Event::Code(_) | Event::InlineMath(_) => {
                verbatim.push(range.clone());
                candidates.push(range);
            }
            Event::Start(Tag::CodeBlock(_)) => verbatim.push(range),
            Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            ) => candidates.push(range),
            _ => {}
        }
    }
    let affected = |span: &Range<usize>| span.start < typed.end && span.end > typed.start;
    let yen = yen_math(text, &verbatim).find(affected);
    candidates.sort_unstable_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    for range in candidates.into_iter().filter(affected) {
        let source = &text[range.clone()];
        // CommonMark treats ~~ as a one- or two-character delimiter. The input
        // rule leaves one literal tilde available before a two-tilde closer.
        if source.starts_with('~') && !(source.starts_with("~~") && source.ends_with("~~")) {
            continue;
        }
        // In **text* the parser can mark *text*, using the second opener.
        // Let the author finish the longer delimiter run first.
        if source.starts_with(['*', '_'])
            && range.start > 0
            && text[..range.start].ends_with(source.chars().next().unwrap())
        {
            continue;
        }
        // Leave Markdown links in the input buffer until their final parenthesis.
        if range.end > typed.end && (source.starts_with('[') || source.starts_with("![")) {
            continue;
        }
        let nodes = if source.starts_with("![") {
            let mut blocks = markdown::parse(source).into_iter();
            let node = blocks.next()?.node?;
            if blocks.next().is_some() || ty(&node) != "image" {
                continue;
            }
            vec![node]
        } else {
            markdown::parse_inline(source, 0..source.len(), 0)?
        };
        if nodes.iter().any(|node| {
            ty(node) != "text" || node["marks"].as_array().is_some_and(|m| !m.is_empty())
        }) {
            return Some(Piece { range, nodes });
        }
    }
    if let Some(range) = yen {
        let token = text[range.clone()].chars().next()?.len_utf8();
        let latex = &text[range.start + token..range.end - token];
        return Some(Piece {
            range,
            nodes: vec![json!({"type":"mathInline","attrs":{"latex":latex}})],
        });
    }
    None
}

fn yen_math(text: &str, verbatim: &[Range<usize>]) -> impl Iterator<Item = Range<usize>> {
    let mut open = None;
    text.char_indices().filter_map(move |(index, symbol)| {
        if symbol == '\n' {
            open = None;
        }
        if !matches!(symbol, '￥' | '¥')
            || inline::escaped(text.as_bytes(), index)
            || verbatim.iter().any(|r| r.contains(&index))
        {
            return None;
        }
        let end = index + symbol.len_utf8();
        if let Some((start, opening)) = open.take()
            && symbol == opening
        {
            let latex = &text[start + symbol.len_utf8()..index];
            if !latex.is_empty()
                && latex.trim() == latex
                && !text[end..].starts_with(|c: char| c.is_ascii_digit())
            {
                return Some(start..end);
            }
        }
        open = Some((index, symbol));
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn literal(doc: &mut Document, value: &str) -> SemanticAnchor {
        let empty = SemanticAnchor::block(0);
        doc.replace_rich_selection(&empty, &empty, value).unwrap()
    }

    #[test]
    fn highlight_uses_plain_markdown_and_protects_literal_equals() {
        let input = "前==重点==后";
        let doc = Document::from_markdown_source(input.into());
        let content = &doc.block_slice()[0].node.as_ref().unwrap()["content"];
        assert_eq!(content[1]["text"], "重点");
        assert_eq!(content[1]["marks"][0]["attrs"]["color"], "#fef08a");
        assert_eq!(doc.try_serialize().unwrap(), input);
        for raw in [r"\==未选==", "===未选===", "a==b==c", "x == y == z", "`==代码==`",
                    "$a==b==c$", "==不跨\n段==", "[地址](https://example.org/?q==a==)"] {
            let doc = Document::from_markdown_source(raw.into());
            assert!(doc.block_slice().iter().all(|block| !block.node.as_ref().unwrap().to_string().contains("\"highlight\"")), "{raw}");
        }
    }

    #[test]
    fn writing_input_local_syntax_projects_in_both_formats() {
        for format in [Format::Markdown, Format::NoteBoard] {
            for (input, mark) in [
                ("**粗体**", "bold"),
                ("*斜体*", "italic"),
                ("~~删除~~", "strike"),
                ("==高亮==", "highlight"),
                ("`符号`", "code"),
                ("[说明](https://example.com)", "link"),
                (r"\b{中文}", "bold"),
            ] {
                let mut doc = Document::empty(format);
                let at = literal(&mut doc, input);
                let result = doc
                    .complete_writing_text(&at, input)
                    .unwrap()
                    .unwrap_or_else(|| {
                        panic!("{format:?} {input:?} at {at:?}: {:?}", doc.block_slice())
                    });
                let node = doc.rich_subtree_node(&result.caret).unwrap();
                assert!(
                    node["marks"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|m| ty(m) == mark),
                    "{input}: {node}"
                );
                assert_eq!(result.focus, WritingFocus::AfterInline);
                if input == "==高亮==" {
                    assert_eq!(doc.source(), input);
                }
                doc.undo();
                assert_eq!(doc.block_slice()[0].text, input);
                doc.redo();
                assert!(doc.rich_subtree_node(&result.caret).is_some());
            }
            for (input, expected) in [("## ", "heading"), ("> ", "blockquote")] {
                let mut doc = Document::empty(format);
                let at = literal(&mut doc, input);
                let outcome = doc.complete_writing_text(&at, input).unwrap().unwrap();
                assert_eq!(ty(doc.block_slice()[0].node.as_ref().unwrap()), expected);
                assert_eq!(outcome.focus, WritingFocus::Text);
            }
        }
    }

    #[test]
    fn filling_consecutive_highlight_pairs_keeps_yellow_delimiters_through_history() {
        for format in [Format::Markdown, Format::NoteBoard] {
            let mut doc = Document::empty(format);
            let mut at = SemanticAnchor::block(0);
            for (digit, expected) in [("1", "==1=="), ("2", "==12=="), ("3", "==123==")] {
                for _ in 0..4 {
                    at = doc.replace_rich_selection(&at, &at, "=").unwrap();
                    assert!(doc.complete_writing_text(&at, "=").unwrap().is_none());
                }
                // The editor puts the caret between the two halves of ====.
                let run = doc.writing_text(&at, 4, 0).unwrap();
                assert_eq!(run.text, "====");
                let middle = run.anchor(2);
                let typed = doc.replace_rich_selection(&middle, &middle, digit).unwrap();
                let literal = doc.source().to_owned();
                assert!(!literal.contains(r"\bg") && !literal.contains(":::"), "{literal}");
                at = doc
                    .complete_writing_text(&typed, digit)
                    .unwrap()
                    .unwrap()
                    .caret;

                assert_eq!(doc.source(), expected, "{format:?}");
                assert_eq!(
                    doc.rich_subtree_node(&at).unwrap()["marks"][0]["attrs"]["color"],
                    inline::YELLOW_HIGHLIGHT
                );
                doc.undo();
                assert_eq!(doc.source(), literal);
                doc.redo();
                assert_eq!(doc.source(), expected);
            }
            // Subsequent visual typing inherits the current run's marks.
            let marks = &doc.rich_subtree_node(&at).unwrap()["marks"];
            let tail = json!({"type":"text","text":"4","marks":marks});
            doc.replace_rich_selection_with_nodes(&at, &at, &[markdown::node("paragraph", vec![tail])])
                .unwrap();
            let reopened = Document::open(format, &doc.try_serialize().unwrap());
            assert_eq!(reopened.source(), "==1234==");
        }
    }

    #[test]
    fn writing_input_math_matches_both_orders_and_protects_literal_money() {
        for (left, right) in [("$", "$"), ("￥", "￥"), ("¥", "¥"), (r"\(", r"\)")] {
            let mut doc = Document::empty(Format::Markdown);
            let at = literal(&mut doc, &format!("{left}x^2{right}"));
            let closed = doc
                .complete_writing_text(&at, right)
                .unwrap()
                .unwrap_or_else(|| panic!("{left:?} {right:?} at {at:?}: {:?}", doc.block_slice()));
            assert_eq!(
                doc.rich_subtree_node(&closed.caret).unwrap()["attrs"]["latex"],
                "x^2"
            );
            let mut doc = Document::empty(Format::Markdown);
            let end = literal(&mut doc, &format!("{left}{right}"));
            let at = doc
                .writing_text(&end, LOCAL_BYTES, 0)
                .unwrap()
                .anchor(left.len());
            let typed = doc.replace_rich_selection(&at, &at, "x^2").unwrap();
            let inner = doc.complete_writing_text(&typed, "x^2").unwrap().unwrap();
            assert!(matches!(inner.focus, WritingFocus::InlineMath(_)));
            assert_eq!(
                doc.rich_subtree_node(&inner.caret).unwrap()["attrs"]["latex"],
                "x^2"
            );
        }
        for input in ["$10 和 $20", "￥100 和 ￥200", r"\$x$", "¥x￥", "**未闭合*"] {
            let at_char = input.chars().last().unwrap();
            let mut doc = Document::empty(Format::Markdown);
            let at = literal(&mut doc, input);
            assert!(
                doc.complete_writing_text(&at, at_char.encode_utf8(&mut [0; 4]))
                    .unwrap()
                    .is_none(),
                "{input}"
            );
        }
    }

    #[test]
    fn writing_input_blocks_keep_literals_in_history() {
        for format in [Format::Markdown, Format::NoteBoard] {
            for (input, expected, focus) in [
                ("---", "horizontalRule", WritingFocus::Text),
                ("***", "horizontalRule", WritingFocus::Text),
                ("___", "horizontalRule", WritingFocus::Text),
                ("···rust", "codeBlock", WritingFocus::Code),
                ("```js", "codeBlock", WritingFocus::Code),
                ("￥￥", "mathBlock", WritingFocus::BlockMath),
                ("$$", "mathBlock", WritingFocus::BlockMath),
                ("：：： note", "githubAlert", WritingFocus::Text),
            ] {
                let mut doc = Document::empty(format);
                let mut at = literal(&mut doc, input);
                if expected == "mathBlock" {
                    at = doc
                        .writing_text(&at, LOCAL_BYTES, 0)
                        .unwrap()
                        .anchor(input.len() / 2);
                }
                let result = doc.complete_writing_block(&at).unwrap().unwrap_or_else(|| {
                    panic!("{format:?} {input:?} at {at:?}: {:?}", doc.block_slice())
                });
                assert_eq!(result.focus, focus);
                if expected == "horizontalRule" {
                    assert_eq!(result.caret, SemanticAnchor::block(1));
                    assert_eq!(ty(doc.rich_subtree_node(&result.caret).unwrap()), "paragraph");
                    if format == Format::Markdown {
                        assert_eq!(doc.source(), "---\n\n");
                    }
                }
                assert_eq!(
                    ty(doc.block_slice()[0].node.as_ref().unwrap()),
                    expected,
                    "{input}"
                );
                doc.undo();
                assert_eq!(doc.block_slice()[0].text, input);
            }
        }
    }
}
