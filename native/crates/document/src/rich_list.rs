//! Keyboard edits that change list structure. Clipboard newlines are handled
//! separately so a paste never triggers a split or an input rule.
use super::{
    Point, inline_len, ordered, project_change, rich_format::anchor_at, selection_error, slice,
};
use crate::{
    Document, EditError, NumberingStyle, SemanticAnchor, children, list_item_body_start, markdown,
    node_at, node_at_mut, numbering::item_with_body, set_children, ty,
};
use serde_json::Value;

#[derive(Clone, Copy)]
enum Marker {
    Bullet,
    Task(bool),
    Number(u64, NumberingStyle),
}

impl Marker {
    fn parse(text: &str) -> Option<Self> {
        let prefix = text.strip_suffix([' ', '　'])?;
        match prefix {
            "-" | "*" | "+" => return Some(Self::Bullet),
            "[]" | "[ ]" | "- [ ]" | "* [ ]" | "+ [ ]" => return Some(Self::Task(false)),
            "[x]" | "[X]" | "- [x]" | "- [X]" | "* [x]" | "* [X]" | "+ [x]" | "+ [X]" => {
                return Some(Self::Task(true));
            }
            _ => {}
        }
        let (digits, style) = if let Some(number) = prefix.strip_suffix(['.', '．', '、']) {
            (number, NumberingStyle::Decimal)
        } else {
            let number = prefix.strip_suffix([')', '）'])?;
            (
                number.strip_prefix(['(', '（']).unwrap_or(number),
                NumberingStyle::Paren,
            )
        };
        if digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number = digits.parse().ok()?;
        (number > 0).then_some(Self::Number(number, style))
    }
}

impl Document {
    /// Examine only the short unformatted prefix before the caret. Pasting
    /// text and replacing selections do not invoke the keyboard input rule.
    pub fn recognizes_list_input(&self, at: &SemanticAnchor, input: &str) -> bool {
        self.list_input(at, input).is_some()
    }

    fn list_input(&self, at: &SemanticAnchor, input: &str) -> Option<Marker> {
        if !input.is_empty() && !input.ends_with([' ', '　']) || input.len() > 32 {
            return None;
        }
        if self.block_slice().is_empty() && super::empty_document(at) {
            return Marker::parse(input);
        }
        let point = Point::read(self, at).ok()?;
        if point.offset + input.len() > 32 {
            return None;
        }
        let root = self.block_slice()[at.block_index].node.as_ref()?;
        let paragraph = node_at(root, &point.path)?;
        if !matches!(ty(paragraph), "paragraph" | "heading") {
            return None;
        }
        let mut text = String::new();
        for leaf in children(paragraph) {
            if text.len() == point.offset {
                break;
            }
            if ty(leaf) != "text" || leaf["marks"].as_array().is_some_and(|m| !m.is_empty()) {
                return None;
            }
            let value = leaf["text"].as_str()?;
            text.push_str(&value[..value.len().min(point.offset - text.len())]);
        }
        text.push_str(input);
        let marker = Marker::parse(&text)?;
        if let Some(row) = Row::at(root, &point) {
            // The first space of "- [ ] " has already created a bullet.
            return (ty(row.list) == "bulletList"
                && matches!(marker, Marker::Task(_))
                && row.paragraph == list_item_body_start(&children(row.list)[row.index]))
            .then_some(marker);
        }
        Some(marker)
    }

    /// Convert the already typed literal in a separate edit, allowing one
    /// Undo to keep the author's characters and cancel only the conversion.
    pub fn complete_rich_list_marker(
        &mut self,
        at: &SemanticAnchor,
    ) -> Result<SemanticAnchor, EditError> {
        let marker = self.list_input(at, "").ok_or_else(selection_error)?;
        let point = Point::read(self, at)?;
        let root = self.block_slice()[at.block_index]
            .node
            .as_ref()
            .ok_or_else(selection_error)?;
        let original = node_at(root, &point.path).ok_or_else(selection_error)?;
        let mut body = original.clone();
        set_children(
            &mut body,
            slice(original, point.offset..inline_len(original)),
        );
        let mut path = point.path.clone();
        let kind = match marker {
            Marker::Bullet => "bulletList",
            Marker::Task(_) => "taskList",
            Marker::Number(..) => "orderedList",
        };
        let (mut row, row_index) = if let Some(row) = Row::at(root, &point) {
            let mut item = children(row.list)[row.index].clone();
            item["content"][row.paragraph] = body;
            crate::numbering::adapt_list_item(&mut item, kind);
            path = row.path.to_vec();
            (item, Some(row.index))
        } else {
            (item_with_body(kind, vec![body]), None)
        };
        if let Marker::Task(checked) = marker {
            row["attrs"]["checked"] = checked.into();
        }
        let first = list_item_body_start(&row);
        let mut caret_path = vec![0, first];
        if !children(&children(&row)[first]).is_empty() {
            caret_path.push(0);
        }
        let mut list = markdown::node(kind, vec![row]);
        if let Marker::Number(start, style) = marker {
            if start > 1 {
                list["attrs"]["start"] = start.into();
            }
            if style != NumberingStyle::Decimal {
                list["attrs"]["numberStyle"] = style.as_attr().into();
            }
        }
        self.insert_typed_list(at, &path, row_index, list, caret_path)
    }
}

struct Row<'a> {
    list: &'a Value,
    path: &'a [usize],
    index: usize,
    paragraph: usize,
}

impl<'a> Row<'a> {
    fn at(root: &'a Value, point: &'a Point) -> Option<Self> {
        let (&paragraph, item) = point.path.split_last()?;
        let (&index, path) = item.split_last()?;
        let list = node_at(root, path)?;
        matches!(ty(list), "orderedList" | "bulletList" | "taskList").then_some(Self {
            list,
            path,
            index,
            paragraph,
        })
    }
}

impl Document {
    /// Split the current item (including any unselected trailing children).
    /// A soft break stays inside a single text block and consumes no marker.
    pub fn break_rich_selection(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        soft: bool,
    ) -> Result<SemanticAnchor, EditError> {
        let (start, end) = ordered(start, end);
        if start.block_index == end.block_index && !self.block_slice().is_empty() {
            let left = Point::read(self, start)?;
            let right = Point::read(self, end)?;
            let root = self.block_slice()[start.block_index]
                .node
                .as_ref()
                .ok_or_else(selection_error)?;
            let first = node_at(root, &left.path).ok_or_else(selection_error)?;
            let last = node_at(root, &right.path).ok_or_else(selection_error)?;
            if !soft && start == end && left.offset == 0
                && ty(first) == "heading" && inline_len(first) > 0
            {
                return self.insert_paragraph_before_heading(SemanticAnchor {
                    block_index: start.block_index,
                    path: left.path,
                    byte_in_value: 0,
                });
            }
            if let (Some(a), Some(b)) = (Row::at(root, &left), Row::at(root, &right))
                && a.path == b.path
                && ty(first) != "codeBlock"
                && ty(last) != "codeBlock"
            {
                if soft && left.path == right.path {
                    let line =
                        markdown::node("paragraph", vec![markdown::node("hardBreak", vec![])]);
                    return self.replace_selection(start, end, &[line], None, &[], false);
                }
                let rows = children(a.list);
                let head = &rows[a.index];
                let tail = &rows[b.index];
                if !soft
                    && start == end
                    && children(first).is_empty()
                    && children(head).len() == list_item_body_start(head) + 1
                {
                    return self.lift_rich_list_item(start, end).map(|(caret, _)| caret);
                }
                let mut before = first.clone();
                let mut prefix = slice(first, 0..left.offset);
                let suffix = slice(last, right.offset..inline_len(last));
                let mut list = a.list.clone();
                let items = list["content"].as_array_mut().ok_or_else(selection_error)?;
                let mut kept = children(head)[..a.paragraph].to_vec();
                let trailing = &children(tail)[b.paragraph + 1..];
                let mut caret = start.clone();
                caret.byte_in_value = 0;
                let path = if soft {
                    let split = prefix.len();
                    prefix.push(markdown::node("hardBreak", vec![]));
                    prefix.extend(suffix);
                    set_children(&mut before, prefix);
                    kept.push(before);
                    kept.extend_from_slice(trailing);
                    set_children(&mut items[a.index], kept);
                    items.drain(a.index + 1..=b.index);
                    caret.byte_in_value = 1;
                    vec![a.index, a.paragraph, split]
                } else {
                    // At the start of a row, keep its task state and annotation
                    // with the original text, and insert a fresh row before it.
                    let insert_before = start == end
                        && left.offset == 0
                        && a.paragraph == list_item_body_start(head);
                    if insert_before {
                        items.insert(
                            a.index,
                            item_with_body(ty(a.list), vec![markdown::node("paragraph", vec![])]),
                        );
                    } else {
                        set_children(&mut before, prefix);
                        kept.push(before);
                        set_children(&mut items[a.index], kept);
                        let mut after = last.clone();
                        if suffix.is_empty() && ty(&after) == "heading" {
                            after["type"] = "paragraph".into();
                            crate::numbering::remove_attrs(&mut after, &["level"]);
                        }
                        if a.index == b.index && a.paragraph == b.paragraph {
                            crate::numbering::remove_attrs(&mut after, &["annotationId"]);
                        }
                        set_children(&mut after, suffix);
                        let mut body = vec![after];
                        body.extend_from_slice(trailing);
                        items.splice(a.index + 1..=b.index, [item_with_body(ty(a.list), body)]);
                    }
                    let row = &items[a.index + 1];
                    let body = list_item_body_start(row);
                    let mut route = vec![a.index + 1, body];
                    if !children(&children(row)[body]).is_empty() {
                        route.push(0);
                    }
                    route
                };
                let list_path = a.path.to_vec();
                return self.replace_rich_list(&caret, &list_path, list, path);
            }
        }
        self.replace_rich_selection(start, end, "\n")
    }

    /// Backspace in a wrapper's sole empty paragraph deletes that wrapper.
    pub fn empty_rich_container(&self, at: &SemanticAnchor) -> Option<SemanticAnchor> {
        let mut parent = at.clone();
        if at.byte_in_value != 0 || parent.path.pop()? != 0 {
            return None;
        }
        let node = self.rich_subtree_node(&parent)?;
        if !matches!(ty(node), "blockquote" | "githubAlert" | "disclosure")
            || node["attrs"]["annotationId"].is_string()
        {
            return None;
        }
        let [child] = children(node) else { return None };
        (ty(child) == "paragraph"
            && children(child).is_empty()
            && !child["attrs"]["annotationId"].is_string())
        .then_some(parent)
    }

    /// After the first Backspace lifted the row, its text is a sibling of
    /// the list. The next Backspace can safely cross this specific boundary.
    pub fn can_join_previous_list(&self, at: &SemanticAnchor) -> bool {
        self.previous_list_tail(at).is_some()
    }

    fn previous_list_tail(&self, at: &SemanticAnchor) -> Option<(SemanticAnchor, Vec<usize>)> {
        if at.byte_in_value != 0 {
            return None;
        }
        let point = Point::read(self, at).ok()?;
        if point.offset != 0 {
            return None;
        }
        let here = SemanticAnchor {
            block_index: at.block_index,
            path: point.path,
            byte_in_value: 0,
        };
        let paragraph = self.rich_subtree_node(&here)?;
        if !matches!(ty(paragraph), "paragraph" | "heading") {
            return None;
        }
        let previous = here.sibling(-1)?;
        let mut node = self.rich_subtree_node(&previous)?;
        if !matches!(ty(node), "orderedList" | "bulletList" | "taskList") {
            return None;
        }
        let mut route = Vec::new();
        while matches!(
            ty(node),
            "orderedList" | "bulletList" | "taskList" | "listItem" | "taskItem"
        ) {
            route.push(children(node).len().checked_sub(1)?);
            node = children(node).last()?;
        }
        (matches!(ty(node), "paragraph" | "heading")
            && !(node["attrs"]["annotationId"].is_string()
                && paragraph["attrs"]["annotationId"].is_string()))
        .then_some((previous, route))
    }

    pub fn join_previous_list(&mut self, at: &SemanticAnchor) -> Result<SemanticAnchor, EditError> {
        let (previous, route) = self.previous_list_tail(at).ok_or_else(selection_error)?;
        let blocks = self.block_slice();
        let mut root = blocks[previous.block_index]
            .node
            .clone()
            .ok_or_else(selection_error)?;
        let right = if let Some((&slot, parent)) = previous.path.split_last() {
            node_at_mut(&mut root, parent).ok_or_else(selection_error)?["content"]
                .as_array_mut()
                .ok_or_else(selection_error)?
                .remove(slot + 1)
        } else {
            blocks[at.block_index]
                .node
                .clone()
                .ok_or_else(selection_error)?
        };
        let mut path = previous.path;
        path.extend(route);
        let left = node_at_mut(&mut root, &path).ok_or_else(selection_error)?;
        let offset = inline_len(left);
        let mut merged = children(left).to_vec();
        merged.extend_from_slice(children(&right));
        if let Some(id) = right["attrs"]["annotationId"].as_str() {
            left["attrs"]["annotationId"] = id.into();
        }
        set_children(left, merged);
        let range =
            blocks[previous.block_index].range.start..blocks[at.block_index].edit_range().end;
        let edit = project_change(self, range, &[root])?;
        let index = edit.indices[0];
        let node = edit.blocks[index]
            .node
            .as_ref()
            .and_then(|n| node_at(n, &path))
            .ok_or_else(selection_error)?;
        let caret = anchor_at(index, &path, offset, node).ok_or_else(selection_error)?;
        edit.commit(self)?;
        Ok(caret)
    }
}
