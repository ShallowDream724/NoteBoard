use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
};

use serde_json::Value;

use super::{Point, empty_document, inline_len, ordered, slice, text_block};
use crate::{
    Document, EditError, SemanticAnchor, annotations::valid_id, attr, children, markdown, node_at,
    set_children, ty,
};

impl Document {
    pub fn rich_selection_uses_plain_text(
        &self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
    ) -> bool {
        if anchor.block_index != head.block_index {
            return false;
        }
        let (Ok(start), Ok(end)) = (Point::read(self, anchor), Point::read(self, head)) else {
            return false;
        };
        start.path == end.path
            && self.block_slice()[anchor.block_index]
                .node
                .as_ref()
                .and_then(|node| node_at(node, &start.path))
                .is_some_and(|node| ty(node) == "codeBlock")
    }

    /// Capture the selected inline runs and surrounding block structure. Referenced
    /// note bodies travel with the fragment rather than with the entire source document.
    pub fn rich_selection_slice(
        &self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
    ) -> Result<Vec<Value>, EditError> {
        let (start, end) = ordered(anchor, head);
        if start == end
            || (self.block_slice().is_empty() && empty_document(start) && empty_document(end))
        {
            return Ok(vec![]);
        }
        let begin = Point::read(self, start)?;
        let finish = Point::read(self, end)?;
        let blocks = self.block_slice();
        let mut selected = vec![];
        if start.block_index == end.block_index {
            let root = blocks[start.block_index].node.as_ref().unwrap();
            let common = begin
                .path
                .iter()
                .zip(&finish.path)
                .take_while(|(a, b)| a == b)
                .count();
            let shared = &begin.path[..common];
            let parent = node_at(root, shared).unwrap();
            let mut path = shared.to_vec();
            if text_block(parent) {
                if let Some(mut node) = clip(parent, &mut path, Some(&begin), Some(&finish)) {
                    if ty(&node) == "heading"
                        && (begin.offset > 0 || finish.offset < inline_len(parent))
                    {
                        node["type"] = "paragraph".into();
                        if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
                            attrs.remove("level");
                        }
                    }
                    selected.push(node);
                }
            } else if matches!(
                ty(parent),
                "tableCell" | "tableHeader" | "listItem" | "taskItem"
            ) {
                selected.extend(clip_children(
                    parent,
                    &mut path,
                    Some(&begin),
                    Some(&finish),
                ));
            } else if let Some(node) = clip(root, &mut vec![], Some(&begin), Some(&finish)) {
                selected.push(node);
            }
        } else {
            for (index, block) in blocks
                .iter()
                .enumerate()
                .take(end.block_index + 1)
                .skip(start.block_index)
            {
                if let Some(root) = &block.node
                    && let Some(node) = clip(
                        root,
                        &mut vec![],
                        (index == start.block_index).then_some(&begin),
                        (index == end.block_index).then_some(&finish),
                    )
                {
                    selected.push(node);
                }
            }
        }

        Ok(self.with_rich_annotation_bodies(selected))
    }

    pub(crate) fn with_rich_annotation_bodies(&self, mut selected: Vec<Value>) -> Vec<Value> {
        let mut ids = BTreeSet::new();
        for node in &selected {
            collect_references(node, &mut ids);
        }
        let bodies: Vec<_> = self
            .annotation_bodies()
            .filter(|body| ids.remove(attr(body, "id")))
            .cloned()
            .collect();
        if !bodies.is_empty() {
            selected.push(markdown::node("annotationStore", bodies));
        }
        selected
    }

    fn annotation_bodies(&self) -> impl Iterator<Item = &Value> {
        self.block_slice()
            .iter()
            .filter_map(|block| block.node.as_ref())
            .filter(|node| ty(node) == "annotationStore")
            .flat_map(children)
    }
}

fn clip(
    node: &Value,
    path: &mut Vec<usize>,
    begin: Option<&Point>,
    end: Option<&Point>,
) -> Option<Value> {
    if matches!(
        ty(node),
        "annotationStore" | "annotationBody" | "documentPresentation"
    ) || begin.is_some_and(|p| path.as_slice() < p.path.as_slice() && !p.path.starts_with(path))
        || end.is_some_and(|p| path.as_slice() > p.path.as_slice())
    {
        return None;
    }
    let begin = begin.filter(|point| point.path.starts_with(path));
    let end = end.filter(|point| point.path.starts_with(path));
    if begin.is_none() && end.is_none() {
        return Some(node.clone());
    }
    if text_block(node) {
        let range =
            begin.map_or(0, |p| p.offset)..end.map_or_else(|| inline_len(node), |p| p.offset);
        if range.is_empty()
            && children(node)
                .iter()
                .any(|child| super::part_len(child) > 0)
        {
            return None;
        }
        let mut output = shell(node);
        set_children(&mut output, slice(node, range));
        return Some(output);
    }
    let mut output = shell(node);
    let mut content = clip_children(node, path, begin, end);
    if content.is_empty() && !matches!(ty(node), "tableRow" | "tableCell" | "tableHeader") {
        return None;
    }
    if content.is_empty() && matches!(ty(node), "tableCell" | "tableHeader") {
        content.push(markdown::node("paragraph", vec![]));
    }
    if matches!(ty(node), "listItem" | "taskItem") && ty(&content[0]) != "paragraph" {
        content.insert(0, markdown::node("paragraph", vec![]));
    }
    if ty(node) == "table"
        && let Some(attrs) = output.get_mut("attrs").and_then(Value::as_object_mut)
    {
        attrs.remove("caption");
        attrs.remove("captionContent");
    }
    set_children(&mut output, content);
    Some(output)
}

fn clip_children(
    node: &Value,
    path: &mut Vec<usize>,
    begin: Option<&Point>,
    end: Option<&Point>,
) -> Vec<Value> {
    children(node)
        .iter()
        .enumerate()
        .filter_map(|(index, child)| {
            path.push(index);
            let selected = clip(child, path, begin, end);
            path.pop();
            // Retain the grid geometry of a partially selected table, including
            // merged cells whose spans cross the textual selection boundary.
            selected.or_else(|| matches!(ty(node), "table" | "tableRow").then(|| blank_cell(child)))
        })
        .collect()
}

pub(super) fn shell(node: &Value) -> Value {
    Value::Object(
        node.as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| *key != "content")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    )
}

pub(super) fn blank_cell(node: &Value) -> Value {
    let mut output = shell(node);
    if let Some(attrs) = output.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("annotationId");
    }
    let content = if ty(node) == "tableRow" {
        children(node).iter().map(blank_cell).collect()
    } else {
        vec![markdown::node("paragraph", vec![])]
    };
    set_children(&mut output, content);
    output
}

fn collect_references<'a>(node: &'a Value, ids: &mut BTreeSet<&'a str>) {
    let reference = attr(node, "annotationId");
    if valid_id(reference) {
        ids.insert(reference);
    }
    for mark in node["marks"].as_array().into_iter().flatten() {
        if ty(mark) == "annotationReference" && valid_id(attr(mark, "id")) {
            ids.insert(attr(mark, "id"));
        }
    }
    for child in children(node) {
        collect_references(child, ids);
    }
}

/// Split off the hidden store before the pasted text is joined to its edges.
pub(crate) fn prepare<'a>(
    document: &Document,
    nodes: &'a [Value],
) -> (Cow<'a, [Value]>, Vec<Value>) {
    if !nodes.iter().any(|node| ty(node) == "annotationStore") {
        return (Cow::Borrowed(nodes), vec![]);
    }
    let mut content = nodes
        .iter()
        .filter(|node| ty(node) != "annotationStore")
        .cloned()
        .collect::<Vec<_>>();
    let mut refs = BTreeSet::new();
    for node in &content {
        collect_references(node, &mut refs);
    }
    let mut occupied: HashSet<String> = document
        .annotation_bodies()
        .map(|body| attr(body, "id").to_owned())
        .collect();
    let mut existing = BTreeSet::new();
    for block in document.block_slice() {
        if let Some(root) = &block.node {
            collect_references(root, &mut existing);
        }
    }
    occupied.extend(existing.into_iter().map(str::to_owned));
    let mut next = 1;
    let mut mapping = HashMap::new();
    let mut bodies = vec![];
    for body in nodes
        .iter()
        .filter(|node| ty(node) == "annotationStore")
        .flat_map(children)
    {
        let old = attr(body, "id");
        if ty(body) != "annotationBody" || !refs.remove(old) {
            continue;
        }
        let id = loop {
            let id = format!("clip-note-{next}");
            next += 1;
            if occupied.insert(id.clone()) {
                break id;
            }
        };
        let mut copied = body.clone();
        rewrite_references(&mut copied, &HashMap::new());
        copied["attrs"]["id"] = id.clone().into();
        mapping.insert(old, id);
        bodies.push(copied);
    }
    for node in &mut content {
        rewrite_references(node, &mapping);
    }
    (Cow::Owned(content), bodies)
}

fn rewrite_references(node: &mut Value, mapping: &HashMap<&str, String>) {
    if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut)
        && let Some(previous) = attrs.remove("annotationId")
        && let Some(id) = previous.as_str().and_then(|old| mapping.get(old))
    {
        attrs.insert("annotationId".into(), id.clone().into());
    }
    if let Some(marks) = node.get_mut("marks").and_then(Value::as_array_mut) {
        marks.retain_mut(|mark| {
            if ty(mark) != "annotationReference" {
                true
            } else if let Some(id) = mapping.get(attr(mark, "id")) {
                mark["attrs"]["id"] = id.clone().into();
                true
            } else {
                false
            }
        });
    }
    if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        content.retain_mut(|child| {
            if matches!(ty(child), "annotationStore" | "annotationBody") {
                false
            } else {
                rewrite_references(child, mapping);
                true
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn clipboard_slice_and_paste_preserve_marks_images_tables_and_referenced_notes() {
        let source = "::: annotation shared\n**补充正文**\n:::\n\n::: annotation untouched\n不应复制\n:::\n\n前缀 \\note[ref=shared]{**重点**}\n\n| 列 | 名 |\n| --- | --- |\n| 值 | 条目 |\n\n![示例图](sample.png)\n\n末尾";
        let document = Document::open(Format::Markdown, source);
        let blocks = document.block_slice();
        let start = SemanticAnchor {
            block_index: 1,
            path: vec![1],
            byte_in_value: "重".len(),
        };
        let end = SemanticAnchor {
            block_index: blocks.len() - 1,
            path: vec![0],
            byte_in_value: "末".len(),
        };
        let slice = document.rich_selection_slice(&end, &start).unwrap();
        let kinds: Vec<_> = slice.iter().map(ty).collect();
        assert_eq!(
            kinds,
            [
                "paragraph",
                "table",
                "image",
                "paragraph",
                "annotationStore"
            ]
        );
        assert_eq!(slice[0]["content"][0]["text"], "点");
        assert!(
            slice[0]["content"][0]["marks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|mark| ty(mark) == "bold")
        );
        assert_eq!(attr(&slice[2], "src"), "sample.png");
        assert_eq!(slice[3]["content"][0]["text"], "末");
        let store = children(&slice[4]);
        assert_eq!(store.len(), 1);
        assert_eq!(attr(&store[0], "id"), "shared");

        let existing = "::: annotation clip-note-1\n已有补充说明\n:::\n\n已有内容";
        let mut destination = Document::open(Format::Markdown, existing);
        let caret = SemanticAnchor {
            block_index: 1,
            path: vec![0],
            byte_in_value: "已有内容".len(),
        };
        assert!(
            destination
                .replace_rich_selection_with_nodes(&caret, &caret, &slice)
                .is_ok()
        );
        let copied = destination
            .annotation_bodies()
            .find(|body| attr(body, "id") != "clip-note-1")
            .unwrap();
        let fresh_id = attr(copied, "id");
        assert_ne!(fresh_id, "shared");
        assert!(
            destination.source().contains(&format!("ref={fresh_id}"))
                || destination
                    .source()
                    .contains(&format!("\"id\":\"{fresh_id}\""))
        );
        assert!(destination.source().contains("补充正文"));
        assert_eq!(destination.revision(), 1);
        assert!(destination.undo());
        assert_eq!(destination.source(), existing);
    }
}
