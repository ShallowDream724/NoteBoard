use super::{Point, inline_len, ordered, project_changes_with_annotations, selection_error, slice};
use crate::{
    Document, EditError, SemanticAnchor, attr, children, markdown, node_at_mut, set_children, ty,
};
use serde_json::{Value, json};

impl Document {
    pub fn rich_annotation(&self, id: &str) -> Option<&Value> {
        children(annotation_store(self)?.1)
            .iter()
            .find(|note| attr(note, "id") == id)
    }

    pub fn create_rich_annotation(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        body: &str,
    ) -> Result<SemanticAnchor, EditError> {
        let (start, end) = ordered(anchor, head);
        let left = Point::read(self, start)?;
        let right = Point::read(self, end)?;
        let id = (1..)
            .map(|i| format!("nb-note-{i}"))
            .find(|id| self.rich_annotation(id).is_none())
            .unwrap();
        let body = annotation(&id, body)?;
        let mut changes = Vec::new();
        for index in start.block_index..=end.block_index {
            let block = &self.block_slice()[index];
            let Some(mut node) = block.node.clone() else {
                continue;
            };
            let changed = if start == end {
                let target = node_at_mut(&mut node, &left.path).ok_or_else(selection_error)?;
                if !target["attrs"]["annotationId"].is_null() {
                    return Err(EditError("这个正文块已有说明。".into()));
                }
                target["attrs"]["annotationId"] = id.clone().into();
                true
            } else {
                mark_selection(
                    &mut node,
                    &mut Vec::new(),
                    (index == start.block_index).then_some(&left),
                    (index == end.block_index).then_some(&right),
                    &id,
                )?
            };
            if changed {
                changes.push((block.range.start..block.edit_range().end, [node]));
            }
        }
        if changes.is_empty() {
            return Err(EditError("此选区没有可附加说明的文字。".into()));
        }
        let edits: Vec<_> = changes
            .iter()
            .map(|(range, nodes)| (range.clone(), nodes.as_slice()))
            .collect();
        let projected = project_changes_with_annotations(self, &edits, &[body])?;
        let at = projected.blocks[projected.indices[0]].range.start;
        projected.commit(self)?;
        self.semantic_anchor_at(at).ok_or_else(selection_error)
    }

    pub fn update_rich_annotation(&mut self, id: &str, body: &str) -> Result<(), EditError> {
        let replacement = annotation(id, body)?;
        let (block, root) = annotation_store(self).ok_or_else(selection_error)?;
        let index = children(root)
            .iter()
            .position(|note| attr(note, "id") == id)
            .ok_or_else(selection_error)?;
        let (range, text) =
            if let Some((_, range)) = block.annotation_ranges.iter().find(|(i, _)| *i == index) {
                let old = self
                    .source()
                    .get(range.clone())
                    .ok_or_else(selection_error)?;
                let definition =
                    markdown::project(&markdown::node("annotationStore", vec![replacement]));
                let text = if old.trim_start().starts_with("::: explain")
                    && !old.lines().next().unwrap_or_default().contains("ref=")
                {
                    format!("::: explain ref={id}\n\n:::\n\n{definition}")
                } else {
                    definition
                };
                (range.clone(), text)
            } else if !block.range.is_empty() {
                let content = children(root)
                    .iter()
                    .enumerate()
                    .filter_map(|(i, note)| {
                        if i == index {
                            Some(replacement.clone())
                        } else if !block.annotation_ranges.iter().any(|(p, _)| *p == i) {
                            Some(note.clone())
                        } else {
                            None
                        }
                    })
                    .collect();
                (
                    block.range.clone(),
                    markdown::project(&markdown::node("annotationStore", content)),
                )
            } else {
                return Err(selection_error());
            };
        let mut candidate = self.source().to_owned();
        let text = if candidate.contains("\r\n") {
            text.replace('\n', "\r\n")
        } else {
            text
        };
        candidate.replace_range(range, &text);
        let blocks = markdown::parse(&candidate);
        if !blocks.iter().any(|b| {
            b.node.as_ref().is_some_and(|n| {
                ty(n) == "annotationStore" && children(n).iter().any(|body| attr(body, "id") == id)
            })
        }) {
            return Err(selection_error());
        }
        self.set_source(&candidate)?;
        let _ = self.view.set(blocks);
        Ok(())
    }
}

fn annotation_store(document: &Document) -> Option<(&crate::Block, &Value)> {
    document.block_slice().iter().find_map(|block| {
        block
            .node
            .as_ref()
            .filter(|node| ty(node) == "annotationStore")
            .map(|node| (block, node))
    })
}

fn annotation(id: &str, body: &str) -> Result<Value, EditError> {
    if body.trim().is_empty() {
        return Err(EditError("请填写说明正文。".into()));
    }
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    let content: Vec<_> = normalized
        .split('\n')
        .map(|line| {
            let text = (!line.is_empty()).then(|| markdown::text(line));
            markdown::node("paragraph", text.into_iter().collect())
        })
        .collect();
    Ok(json!({"type":"annotationBody","attrs":{"id":id},"content":content}))
}

fn mark_selection(
    node: &mut Value,
    path: &mut Vec<usize>,
    begin: Option<&Point>,
    end: Option<&Point>,
    id: &str,
) -> Result<bool, EditError> {
    if ty(node) == "annotationStore"
        || begin.is_some_and(|point| {
            path.as_slice() < point.path.as_slice() && !point.path.starts_with(path)
        })
        || end.is_some_and(|point| path.as_slice() > point.path.as_slice())
    {
        return Ok(false);
    }
    if matches!(ty(node), "paragraph" | "heading") {
        let length = inline_len(node);
        let range = begin
            .filter(|point| point.path == *path)
            .map_or(0, |point| point.offset)
            ..end
                .filter(|point| point.path == *path)
                .map_or(length, |point| point.offset);
        let mut middle = slice(node, range.clone());
        let mut changed = false;
        for leaf in middle.iter_mut().filter(|leaf| ty(leaf) == "text") {
            let mut marks = leaf["marks"].as_array().cloned().unwrap_or_default();
            if marks.iter().any(|mark| ty(mark) == "annotationReference") {
                return Err(EditError("选区中已有补充说明。".into()));
            }
            marks.push(json!({"type":"annotationReference","attrs":{"id":id}}));
            leaf["marks"] = marks.into();
            changed = true;
        }
        if changed {
            let mut content = slice(node, 0..range.start);
            content.extend(middle);
            content.extend(slice(node, range.end..length));
            set_children(node, content);
        }
        return Ok(changed);
    }
    let mut changed = false;
    for (index, child) in node
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .enumerate()
    {
        path.push(index);
        changed |= mark_selection(child, path, begin, end, id)?;
        path.pop();
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn annotation_references_and_body_share_one_undo_transaction() {
        let src = "甲乙\n\n丙丁";
        let mut document = Document::open(Format::Markdown, src);
        let from = document.semantic_anchor_at("甲".len()).unwrap();
        let to = document.semantic_anchor_at("甲乙\n\n丙".len()).unwrap();
        document
            .create_rich_annotation(&from, &to, "跨段说明")
            .unwrap();
        assert!(document.rich_annotation("nb-note-1").is_some());
        assert!(document.source().contains("跨段说明"));
        assert!(document.undo());
        assert_eq!(document.source(), src);
        assert!(document.redo());
        document
            .update_rich_annotation("nb-note-1", "更新说明")
            .unwrap();
        assert!(document.source().contains("更新说明"));
        assert!(document.undo());
        assert!(document.source().contains("跨段说明"));
    }
}
