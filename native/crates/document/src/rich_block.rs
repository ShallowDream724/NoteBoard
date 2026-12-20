use std::ops::Range;

use serde_json::{Value, json};

use super::{Point, ordered, part_len, project_change, project_changes, selection_error};
use crate::{
    Block, Document, EditError, SemanticAnchor, attr, children, markdown, node_at, node_at_mut,
    set_children, ty,
};

#[derive(Clone, Copy, Debug)]
pub enum BlockEdit {
    Delete,
    InsertBelow,
    Move { target: usize, after: bool },
    ClearText,
    RestoreParagraph,
    ToggleQuote,
    ToggleCode,
    Conceal,
    Color { background: bool, rgb: Option<u32> },
}

impl Document {
    pub fn rich_block_text_range(&self, index: usize) -> Option<(SemanticAnchor, SemanticAnchor)> {
        self.rich_subtree_text_range(&SemanticAnchor {
            block_index: index,
            path: vec![],
            byte_in_value: 0,
        })
    }

    pub fn rich_subtree_node(&self, address: &SemanticAnchor) -> Option<&Value> {
        node_at(
            content_block(self, address.block_index)
                .ok()?
                .node
                .as_ref()?,
            &address.path,
        )
    }

    pub fn rich_subtree_text_range(
        &self,
        address: &SemanticAnchor,
    ) -> Option<(SemanticAnchor, SemanticAnchor)> {
        let node = self.rich_subtree_node(address)?;
        let edge = |end| {
            let mut anchor = text_edge(address.block_index, node, end, super::text_block)?;
            anchor.path.splice(0..0, address.path.iter().copied());
            Some(anchor)
        };
        Some((edge(false)?, edge(true)?))
    }

    pub fn rich_child_span(
        &self,
        parent: &SemanticAnchor,
        a: &SemanticAnchor,
        b: &SemanticAnchor,
    ) -> Option<Range<usize>> {
        let (start, end) = ordered(a, b);
        let lo = child_slot(parent, start)?;
        let hi = child_slot(parent, end)?;
        let exclusive = lo != hi
            && self
                .rich_subtree_text_range(&child_anchor(parent, hi))
                .is_some_and(|(first, _)| same_caret(self, end, &first));
        Some(lo..hi + usize::from(!exclusive))
    }

    /// The trailing edge is exclusive when the selection ends at the next block's first caret.
    pub fn rich_block_span(&self, a: &SemanticAnchor, b: &SemanticAnchor) -> Range<usize> {
        let (start, end) = ordered(a, b);
        let end_exclusive = end.block_index > start.block_index
            && self
                .rich_block_text_range(end.block_index)
                .is_some_and(|(first, _)| same_caret(self, end, &first));
        start.block_index..end.block_index + usize::from(!end_exclusive)
    }

    pub fn rich_block_copy(&self, index: usize) -> Result<(String, Vec<Value>), EditError> {
        self.rich_blocks_copy(index..index + 1)
    }

    pub fn rich_blocks_copy(&self, range: Range<usize>) -> Result<(String, Vec<Value>), EditError> {
        let mut nodes = Vec::new();
        let mut text = Vec::new();
        for index in range {
            let block = self.block_slice().get(index).ok_or_else(selection_error)?;
            if block.node.as_ref().is_some_and(document_metadata) {
                continue;
            }
            let node = content_block(self, index)?
                .node
                .as_ref()
                .ok_or_else(selection_error)?;
            nodes.push(node.clone());
            text.push(
                self.rich_block_text_range(index)
                    .and_then(|(from, to)| self.rich_selection_text(&from, &to).ok())
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| self.source()[block.range.clone()].to_owned()),
            );
        }
        if nodes.is_empty() {
            return Err(selection_error());
        }
        Ok((text.join("\n\n"), self.with_rich_annotation_bodies(nodes)))
    }

    pub fn rich_child_copy(
        &self,
        parent: &SemanticAnchor,
        slot: usize,
    ) -> Result<(String, Vec<Value>), EditError> {
        let address = child_anchor(parent, slot);
        let node = self
            .rich_subtree_node(&address)
            .ok_or_else(selection_error)?;
        let container = self.rich_subtree_node(parent).ok_or_else(selection_error)?;
        let mut fragment = node.clone();
        if matches!(ty(node), "listItem" | "taskItem") {
            fragment = markdown::node(ty(container), vec![fragment]);
            if let Some(mut attrs) = container["attrs"].as_object().cloned() {
                attrs.remove("annotationId");
                if ty(container) == "orderedList" {
                    let start = container["attrs"]["start"].as_u64().unwrap_or(1);
                    attrs.insert("start".into(), json!(start.saturating_add(slot as u64)));
                }
                fragment["attrs"] = Value::Object(attrs);
            }
        }
        let text = self
            .rich_subtree_text_range(&address)
            .and_then(|(a, b)| self.rich_selection_text(&a, &b).ok())
            .unwrap_or_else(|| self.project_block(node));
        Ok((text, self.with_rich_annotation_bodies(vec![fragment])))
    }

    pub fn edit_rich_children(
        &mut self,
        parent: &SemanticAnchor,
        range: Range<usize>,
        operation: BlockEdit,
        selection: Option<&(SemanticAnchor, SemanticAnchor)>,
    ) -> Result<Option<(SemanticAnchor, SemanticAnchor)>, EditError> {
        let block = content_block(self, parent.block_index)?;
        let mut root = block.node.clone().ok_or_else(selection_error)?;
        let container = node_at_mut(&mut root, &parent.path).ok_or_else(selection_error)?;
        let name = ty(container).to_owned();
        let can_edit_children = matches!(
            name.as_str(),
            "orderedList" | "bulletList" | "taskList" | "disclosure"
        ) || name == "blockquote" && matches!(operation, BlockEdit::ToggleCode);
        if !can_edit_children || range.is_empty() || range.end > children(container).len()
        {
            return Err(selection_error());
        }
        let mut content = children(container).to_vec();
        let mut moved = None;
        let selected = match operation {
            BlockEdit::Move { target, after } => {
                if target >= content.len() {
                    return Err(selection_error());
                }
                let boundary = target + usize::from(after);
                if (range.start..=range.end).contains(&boundary) {
                    return Ok(None);
                }
                let piece: Vec<_> = content.drain(range.clone()).collect();
                let insert = if boundary > range.end {
                    boundary - piece.len()
                } else {
                    boundary
                };
                content.splice(insert..insert, piece);
                moved = Some(insert);
                insert
            }
            BlockEdit::InsertBelow => {
                content.insert(range.end, empty_child(&name));
                range.end
            }
            BlockEdit::Delete => {
                content.drain(range.clone());
                if content.is_empty() {
                    content.push(empty_child(&name));
                }
                range.start.min(content.len() - 1)
            }
            operation if range.len() == 1 => {
                let node = content[range.start].clone();
                let replacement = if matches!(ty(&node), "listItem" | "taskItem")
                    && matches!(operation, BlockEdit::RestoreParagraph)
                {
                    let mut item = node;
                    let paragraphs = children(&item).iter().cloned().flat_map(restore).collect();
                    set_children(&mut item, paragraphs);
                    vec![item]
                } else {
                    transform_block(node, operation)?
                };
                content.splice(range.clone(), replacement);
                range.start
            }
            _ => return Err(selection_error()),
        };
        if content == children(container) {
            return Ok(None);
        }
        set_children(container, content);
        let edit = project_change(self, block.edit_range(), &[root])?;
        let updated = SemanticAnchor {
            block_index: edit.indices[0],
            ..parent.clone()
        };
        let remap = |old: &SemanticAnchor| {
            let insert = moved?;
            if old.block_index != parent.block_index {
                return None;
            }
            let mut next = old.clone();
            next.block_index = updated.block_index;
            if let Some(slot) = child_slot(parent, old) {
                next.path[parent.path.len()] = if range.contains(&slot) {
                    insert + slot - range.start
                } else {
                    let reduced = slot - if slot >= range.end { range.len() } else { 0 };
                    reduced + if reduced >= insert { range.len() } else { 0 }
                };
            }
            Some(next)
        };
        edit.commit(self)?;
        let retained = selection
            .and_then(|(a, b)| remap(a).zip(remap(b)))
            .filter(|(a, b)| self.source_byte_at(a).is_some() && self.source_byte_at(b).is_some());
        Ok(retained.or_else(|| {
            self.rich_subtree_text_range(&child_anchor(&updated, selected))
                .map(|(first, _)| (first.clone(), first))
        }))
    }

    pub fn edit_rich_blocks(
        &mut self,
        range: Range<usize>,
        operation: BlockEdit,
    ) -> Result<Option<SemanticAnchor>, EditError> {
        let first = content_block(self, range.start)?;
        let last = content_block(self, range.end.checked_sub(1).ok_or_else(selection_error)?)?;
        if range.is_empty() {
            return Err(selection_error());
        }
        let source = first.edit_range().start..last.edit_range().end;
        if let BlockEdit::Delete = operation {
            let changes = self.block_slice()[range.clone()]
                .split(|block| block.node.as_ref().is_some_and(document_metadata))
                .filter_map(|blocks| {
                    Some((
                        deletion_range(self.source(), blocks.first()?.edit_range().start..blocks.last()?.edit_range().end),
                        &[][..],
                    ))
                })
                .collect::<Vec<_>>();
            project_changes(self, &changes)?.commit(self)?;
            return Ok(self.block_slice().is_empty().then_some(SemanticAnchor {
                block_index: 0,
                path: vec![],
                byte_in_value: 0,
            }));
        }
        if let BlockEdit::Move { target, after } = operation {
            let destination = content_block(self, target)?;
            let boundary = target + usize::from(after);
            if (range.start..=range.end).contains(&boundary) {
                return Ok(None);
            }
            let mut nodes = Vec::with_capacity(range.len() + 1);
            for block in &self.block_slice()[range.clone()] {
                let node = block.node.as_ref().ok_or_else(selection_error)?;
                if ty(node) == "annotationStore" {
                    continue;
                }
                if matches!(ty(node), "nativeError" | "documentPresentation") {
                    return Err(selection_error());
                }
                nodes.push(node.clone());
            }
            let destination_node = destination.node.clone().ok_or_else(selection_error)?;
            let selected = if after {
                nodes.insert(0, destination_node);
                1
            } else {
                nodes.push(destination_node);
                0
            };
            let destination = destination.edit_range();
            let mut changes = [(source, &[][..]), (destination, nodes.as_slice())];
            changes.sort_by_key(|(range, _)| range.start);
            let edit = project_changes(self, &changes)?;
            let index = edit.indices[selected];
            edit.commit(self)?;
            return Ok(self.rich_block_text_range(index).map(|(start, _)| start));
        }
        if range.len() == 1 {
            let node = first.node.clone().ok_or_else(selection_error)?;
            let replacement = transform_block(node, operation)?;
            if replacement.as_slice() == first.node.as_slice() {
                return Ok(None);
            }
            let edit = project_change(self, source, &replacement)?;
            let index = edit.indices.first().copied();
            edit.commit(self)?;
            return Ok(
                index.and_then(|index| self.rich_block_text_range(index).map(|(start, _)| start))
            );
        }
        if !matches!(operation, BlockEdit::ClearText | BlockEdit::ToggleQuote) {
            return Err(selection_error());
        }
        let mut sections = Vec::new();
        for blocks in self.block_slice()[range]
            .split(|block| block.node.as_ref().is_some_and(document_metadata))
            .filter(|blocks| !blocks.is_empty())
        {
            let range = blocks[0].edit_range().start..blocks.last().unwrap().edit_range().end;
            let mut nodes: Vec<_> = blocks
                .iter()
                .map(|block| {
                    block
                        .node
                        .clone()
                        .filter(|node| ty(node) != "nativeError")
                        .ok_or_else(selection_error)
                })
                .collect::<Result<_, _>>()?;
            match operation {
                BlockEdit::ToggleQuote => nodes = vec![markdown::node("blockquote", nodes)],
                BlockEdit::ClearText => {
                    for node in &mut nodes {
                        clear_text(node);
                    }
                    if nodes
                        .iter()
                        .zip(blocks)
                        .all(|(node, block)| Some(node) == block.node.as_ref())
                    {
                        continue;
                    }
                }
                _ => unreachable!(),
            }
            sections.push((range, nodes));
        }
        if sections.is_empty() {
            return Ok(None);
        }
        let changes: Vec<_> = sections
            .iter()
            .map(|(range, nodes)| (range.clone(), nodes.as_slice()))
            .collect();
        let edit = project_changes(self, &changes)?;
        let index = edit.indices.first().copied();
        edit.commit(self)?;
        Ok(index.and_then(|index| self.rich_block_text_range(index).map(|(start, _)| start)))
    }
}

fn transform_block(mut node: Value, operation: BlockEdit) -> Result<Vec<Value>, EditError> {
    Ok(match operation {
        BlockEdit::ClearText => {
            clear_text(&mut node);
            vec![node]
        }
        BlockEdit::RestoreParagraph => restore(node),
        BlockEdit::ToggleQuote if ty(&node) == "blockquote" => restore(node),
        BlockEdit::ToggleQuote => vec![markdown::node("blockquote", vec![node])],
        BlockEdit::ToggleCode if ty(&node) == "codeBlock" => restore(node),
        BlockEdit::ToggleCode => vec![markdown::node(
            "codeBlock",
            vec![markdown::text(&plain(&node))],
        )],
        BlockEdit::Conceal => {
            let was_concealed = node["attrs"]["concealed"].as_bool() == Some(true);
            if was_concealed {
                node["attrs"].as_object_mut().unwrap().remove("concealed");
            } else {
                node["attrs"]["concealed"] = json!(true);
            }
            vec![node]
        }
        BlockEdit::Color { background, rgb } => {
            let key = if background {
                "blockBackground"
            } else {
                "blockTextColor"
            };
            if let Some(rgb) = rgb {
                node["attrs"][key] = json!(format!("#{:06x}", rgb & 0xffffff));
            } else if let Some(attrs) = node["attrs"].as_object_mut() {
                attrs.remove(key);
            }
            vec![node]
        }
        _ => return Err(selection_error()),
    })
}

fn empty_child(container: &str) -> Value {
    let paragraph = markdown::node("paragraph", vec![]);
    match container {
        "orderedList" | "bulletList" => markdown::node("listItem", vec![paragraph]),
        "taskList" => json!({"type":"taskItem", "attrs":{"checked":false}, "content":[paragraph]}),
        _ => paragraph,
    }
}

fn same_caret(document: &Document, a: &SemanticAnchor, b: &SemanticAnchor) -> bool {
    Point::read(document, a)
        .ok()
        .zip(Point::read(document, b).ok())
        .is_some_and(|(a, b)| a.path == b.path && a.offset == b.offset)
}

fn child_slot(parent: &SemanticAnchor, at: &SemanticAnchor) -> Option<usize> {
    if parent.block_index != at.block_index {
        return None;
    }
    at.path
        .strip_prefix(parent.path.as_slice())?
        .first()
        .copied()
}

fn child_anchor(parent: &SemanticAnchor, slot: usize) -> SemanticAnchor {
    let mut anchor = parent.clone();
    anchor.path.push(slot);
    anchor
}

fn content_block(document: &Document, index: usize) -> Result<&Block, EditError> {
    document
        .block_slice()
        .get(index)
        .filter(|block| {
            block
                .node
                .as_ref()
                .is_some_and(|node| !document_metadata(node) && ty(node) != "nativeError")
        })
        .ok_or_else(selection_error)
}

pub(super) fn document_metadata(node: &Value) -> bool {
    matches!(ty(node), "annotationStore" | "documentPresentation")
}

/// Remove one surrounding separator with a whole block or section.
pub(super) fn deletion_range(source: &str, mut range: Range<usize>) -> Range<usize> {
    let before = &source[..range.start];
    let suffix = &source[range.end..];
    let rest = suffix.trim_start_matches(['\r', '\n']);
    if rest.is_empty() {
        range.start = before.trim_end_matches(['\r', '\n']).len();
        if range.start == 0 {
            range.end = source.len();
        }
    } else if before.is_empty() || before.ends_with("\n\n") || before.ends_with("\r\n\r\n") {
        range.end += suffix.len() - rest.len();
    }
    range
}

pub(super) fn text_edge(
    index: usize, node: &Value, end: bool, accepts: fn(&Value) -> bool,
) -> Option<SemanticAnchor> {
    fn visit(node: &Value, path: &mut Vec<usize>, end: bool, accepts: fn(&Value) -> bool) -> Option<usize> {
        if accepts(node) {
            let content = children(node);
            if content.is_empty() {
                return Some(0);
            }
            let i = if end { content.len() - 1 } else { 0 };
            path.push(i);
            return Some(if end { part_len(&content[i]) } else { 0 });
        }
        let content = children(node);
        for i in 0..content.len() {
            let i = if end { content.len() - 1 - i } else { i };
            if i == 0 && crate::list_item_body_start(node) != 0 {
                continue;
            }
            path.push(i);
            if let Some(byte) = visit(&content[i], path, end, accepts) {
                return Some(byte);
            }
            path.pop();
        }
        None
    }
    let mut path = Vec::new();
    let byte_in_value = visit(node, &mut path, end, accepts)?;
    Some(SemanticAnchor {
        block_index: index,
        path,
        byte_in_value,
    })
}

fn clear_text(node: &mut Value) {
    match ty(node) {
        "codeBlock" | "mathBlock" | "image" | "imageCollection" | "mermaidBlock" => return,
        "paragraph" | "heading" | "blockquote" | "disclosure" | "orderedList" | "bulletList"
        | "taskList" | "listItem" | "taskItem" => {
            clear_text_attrs(node);
        }
        "githubAlert" => {
            clear_text_attrs(node);
            if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
                for key in ["backgroundColor", "textColor", "borderColor", "icon"] {
                    attrs.remove(key);
                }
            }
        }
        _ => {}
    }
    if let Some(marks) = node.get_mut("marks").and_then(Value::as_array_mut) {
        marks.retain(|mark| matches!(ty(mark), "link" | "annotationReference"));
    }
    if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in content {
            clear_text(child);
        }
    }
}

pub(super) fn clear_text_attrs(node: &mut Value) -> bool {
    let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut changed = false;
    for key in [
        "textAlign",
        "indent",
        "blockTextColor",
        "blockBackground",
        "concealed",
    ] {
        changed |= attrs.remove(key).is_some();
    }
    changed
}

fn restore(mut node: Value) -> Vec<Value> {
    match ty(&node) {
        "heading" | "codeBlock" => {
            node["type"] = json!("paragraph");
            if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
                attrs.remove("level");
                attrs.remove("language");
            }
            vec![node]
        }
        "bulletList" | "orderedList" | "taskList" => {
            let body = children(&node)
                .iter()
                .flat_map(crate::containers::restored_body)
                .collect();
            set_children(&mut node, body);
            crate::containers::restored_body(&node)
        }
        "blockquote" | "disclosure" | "githubAlert" => crate::containers::restored_body(&node),
        _ => vec![node],
    }
}

fn plain(node: &Value) -> String {
    children(node)
        .iter()
        .map(|child| match ty(child) {
            "text" => child["text"].as_str().unwrap_or_default(),
            "hardBreak" => "\n",
            "mathInline" => attr(child, "latex"),
            "image" => attr(child, "alt"),
            _ => "",
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn block_moves_keep_source_outside_the_edit_and_undo_in_one_step() {
        let source = "首段\r\n\r\n- **甲**\r\n- 乙\r\n\r\n## 三\r\n\r\n末段\r\n";
        let mut document = Document::open(Format::Markdown, source);
        let list = document.block_slice()[1].node.clone();
        document
            .edit_rich_blocks(
                1..2,
                BlockEdit::Move {
                    target: 2,
                    after: true,
                },
            )
            .unwrap();
        assert_eq!(document.block_slice()[2].node, list);
        assert_eq!(document.block_slice()[1].kind, crate::BlockKind::Heading(2));
        assert!(document.source().starts_with("首段\r\n"));
        assert!(document.source().ends_with("末段\r\n"));
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn a_whole_block_copy_keeps_its_shared_note_and_range_boundary() {
        let mut document = Document::open(Format::Markdown, "首段\n\n**标题**\n");
        let anchor = SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        document
            .create_rich_annotation(&anchor, &anchor, "块说明")
            .unwrap();
        let first = document
            .block_slice()
            .iter()
            .position(|block| block.text == "首段")
            .unwrap();
        let second = document
            .block_slice()
            .iter()
            .position(|block| block.text == "标题")
            .unwrap();
        let (text, copied) = document.rich_block_copy(first).unwrap();
        assert_eq!(text, "首段");
        assert_eq!(ty(&copied[1]), "annotationStore");
        let (start, _) = document.rich_block_text_range(first).unwrap();
        let (next, _) = document.rich_block_text_range(second).unwrap();
        assert_eq!(document.rich_block_span(&next, &start), first..second);
    }

    #[test]
    fn section_edits_include_hidden_blocks_but_skip_document_presentation() {
        let style = crate::authored_block(&json!({
            "type": "documentPresentation",
            "attrs": {"tableStyle": "three-line"}
        }));
        let source = format!("# Section\n\n**Body**\n\n{style}\n\n## Child\n\nLast\n\n# Peer");
        let mut document = Document::open(Format::Markdown, &source);
        let (text, nodes) = document.rich_blocks_copy(0..5).unwrap();
        assert_eq!(text, "Section\n\nBody\n\nChild\n\nLast");
        assert_eq!(
            nodes.iter().map(ty).collect::<Vec<_>>(),
            ["heading", "paragraph", "heading", "paragraph"]
        );

        document
            .edit_rich_blocks(0..5, BlockEdit::ToggleQuote)
            .unwrap();
        let kinds: Vec<_> = document
            .block_slice()
            .iter()
            .map(|block| ty(block.node.as_ref().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [
                "blockquote",
                "documentPresentation",
                "blockquote",
                "heading"
            ]
        );
        assert!(document.undo());
        document.edit_rich_blocks(0..5, BlockEdit::Delete).unwrap();
        assert!(document.source().contains(&style));
        assert!(document.source().contains("# Peer"));
        assert!(!document.source().contains("# Section"));
        assert!(!document.source().contains("Last"));
    }

    #[test]
    fn moving_disclosure_children_preserves_a_backward_selection_and_undo() {
        let disclosure = json!({
            "type": "disclosure",
            "attrs": {"title":"章节"},
            "content": [
                {"type":"paragraph","content":[{"type":"text","marks":[{"type":"bold"}],"text":"甲乙"}]},
                {"type":"paragraph","content":[{"type":"text","text":"丙丁"}]}
            ]
        });
        let source = crate::authored_block(&disclosure);
        let mut document = Document::open(Format::Markdown, &source);
        let parent = SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        let (start, end) = document
            .rich_subtree_text_range(&child_anchor(&parent, 0))
            .unwrap();
        let selection = (end, start);
        let (from, to) = document
            .edit_rich_children(
                &parent,
                0..1,
                BlockEdit::Move {
                    target: 1,
                    after: true,
                },
                Some(&selection),
            )
            .unwrap()
            .unwrap();
        assert_eq!(from.path, vec![1, 0]);
        assert_eq!(from.byte_in_value, "甲乙".len());
        assert_eq!(to.path, vec![1, 0]);
        assert_eq!(to.byte_in_value, 0);
        assert_eq!(
            children(document.rich_subtree_node(&parent).unwrap())[1],
            disclosure["content"][0]
        );
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }
}
