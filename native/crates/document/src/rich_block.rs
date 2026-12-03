use std::ops::Range;

use serde_json::{Value, json};

use super::{Point, ordered, part_len, project_change, project_changes, selection_error};
use crate::{
    Block, Document, EditError, SemanticAnchor, attr, children, markdown, set_children, ty,
};

#[derive(Clone, Copy, Debug)]
pub enum BlockEdit {
    Delete,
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
        let node = content_block(self, index).ok()?.node.as_ref()?;
        Some((
            text_edge(index, node, false)?,
            text_edge(index, node, true)?,
        ))
    }

    /// The trailing edge is exclusive when the selection ends at the next block's first caret.
    pub fn rich_block_span(&self, a: &SemanticAnchor, b: &SemanticAnchor) -> Range<usize> {
        let (start, end) = ordered(a, b);
        let end_exclusive = end.block_index > start.block_index
            && self
                .rich_block_text_range(end.block_index)
                .is_some_and(|(first, _)| {
                    Point::read(self, end)
                        .ok()
                        .zip(Point::read(self, &first).ok())
                        .is_some_and(|(end, first)| {
                            end.path == first.path && end.offset == first.offset
                        })
                });
        start.block_index..end.block_index + usize::from(!end_exclusive)
    }

    pub fn rich_block_copy(&self, index: usize) -> Result<(String, Vec<Value>), EditError> {
        let block = content_block(self, index)?;
        let node = block.node.as_ref().ok_or_else(selection_error)?;
        let text = self
            .rich_block_text_range(index)
            .and_then(|(from, to)| self.rich_selection_text(&from, &to).ok())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| self.source()[block.range.clone()].to_owned());
        Ok((text, self.with_rich_annotation_bodies(vec![node.clone()])))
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
            project_change(self, source, &[])?.commit(self)?;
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
        if range.len() != 1 {
            return Err(selection_error());
        }
        let mut node = first.node.clone().ok_or_else(selection_error)?;
        let replacement = match operation {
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
        };
        if replacement.as_slice() == first.node.as_slice() {
            return Ok(None);
        }
        let edit = project_change(self, source, &replacement)?;
        let index = edit.indices.first().copied();
        edit.commit(self)?;
        Ok(index.and_then(|index| self.rich_block_text_range(index).map(|(start, _)| start)))
    }
}

fn content_block(document: &Document, index: usize) -> Result<&Block, EditError> {
    document
        .block_slice()
        .get(index)
        .filter(|block| {
            block.node.as_ref().is_some_and(|node| {
                !matches!(
                    ty(node),
                    "annotationStore" | "documentPresentation" | "nativeError"
                )
            })
        })
        .ok_or_else(selection_error)
}

fn text_edge(index: usize, node: &Value, end: bool) -> Option<SemanticAnchor> {
    fn visit(node: &Value, path: &mut Vec<usize>, end: bool) -> Option<usize> {
        if super::text_block(node) {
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
            path.push(i);
            if let Some(byte) = visit(&content[i], path, end) {
                return Some(byte);
            }
            path.pop();
        }
        None
    }
    let mut path = Vec::new();
    let byte_in_value = visit(node, &mut path, end)?;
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
}
