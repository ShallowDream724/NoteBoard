use super::{
    Point, inline_len, ordered, project_change, project_changes_with_annotation_policy,
    project_changes_with_annotations, selection_error, slice,
};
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
        self.create_rich_annotation_with_nodes(anchor, head, &plain_body(body))
    }

    pub fn create_rich_annotation_with_nodes(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        body: &[Value],
    ) -> Result<SemanticAnchor, EditError> {
        let (start, end) = ordered(anchor, head);
        let whole_block = start == end
            && start.byte_in_value == 0
            && (start.path.is_empty()
                || self.rich_subtree_node(start).is_some_and(|node| {
                    matches!(
                        ty(node),
                        "paragraph"
                            | "heading"
                            | "listItem"
                            | "taskItem"
                            | "blockquote"
                            | "githubAlert"
                            | "disclosure"
                            | "table"
                            | "imageCollection"
                            | "mathBlock"
                    )
                }));
        let (left, right) = if whole_block {
            self.block_slice()
                .get(start.block_index)
                .and_then(|block| block.node.as_ref())
                .filter(|node| {
                    !matches!(
                        ty(node),
                        "annotationStore" | "documentPresentation" | "nativeError" | "authoringRaw"
                    )
                })
                .ok_or_else(selection_error)?;
            (
                Point {
                    path: start.path.clone(),
                    offset: 0,
                },
                Point {
                    path: start.path.clone(),
                    offset: 0,
                },
            )
        } else {
            (Point::read(self, start)?, Point::read(self, end)?)
        };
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
        let index = projected.indices[0];
        let at = projected.blocks[index].range.start;
        projected.commit(self)?;
        Ok(self.semantic_anchor_at(at).unwrap_or(SemanticAnchor {
            block_index: index,
            path: vec![],
            byte_in_value: 0,
        }))
    }

    pub fn update_rich_annotation(&mut self, id: &str, body: &str) -> Result<(), EditError> {
        self.update_rich_annotation_with_nodes(id, &plain_body(body))
    }

    pub fn update_rich_annotation_with_nodes(
        &mut self,
        id: &str,
        body: &[Value],
    ) -> Result<(), EditError> {
        let replacement = annotation(id, body)?;
        let (block, root) = annotation_store(self).ok_or_else(selection_error)?;
        let index = children(root)
            .iter()
            .position(|note| attr(note, "id") == id)
            .ok_or_else(selection_error)?;
        let (range, text) = if let Some((_, range)) =
            block.annotation_ranges.iter().find(|(i, _)| *i == index)
        {
            let old = self
                .source()
                .get(range.clone())
                .ok_or_else(selection_error)?;
            if self.native.is_some()
                && let Some((source, blocks)) =
                    update_authored_body(self, range.clone(), index, &replacement)
            {
                self.set_source(&source)?;
                let _ = self.view.set(blocks);
                return Ok(());
            }
            if old.trim_start().starts_with("\\note{")
                || (self.native.is_some() && crate::inline::local_note_body(old).is_some())
            {
                let block = self
                    .block_slice()
                    .iter()
                    .find(|candidate| {
                        candidate.range.start <= range.start
                            && range.end <= candidate.range.end
                            && candidate
                                .node
                                .as_ref()
                                .is_some_and(|node| ty(node) != "annotationStore")
                    })
                    .ok_or_else(selection_error)?;
                let nodes = std::slice::from_ref(block.node.as_ref().expect("annotation owner"));
                let edits = [(block.range.start..block.edit_range().end, nodes)];
                return project_changes_with_annotation_policy(
                    self,
                    &edits,
                    &[replacement],
                    Some(id),
                )?
                .commit(self);
            }
            let definition =
                self.project_block(&markdown::node("annotationStore", vec![replacement]));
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
                self.project_block(&markdown::node("annotationStore", content)),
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
        let blocks = self.parse_source(&candidate);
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

    pub fn annotation_draft(&self, id: Option<&str>) -> Result<Self, EditError> {
        let mut draft = Document::empty(crate::Format::Markdown);
        if let Some(id) = id {
            let note = self.rich_annotation(id).ok_or_else(selection_error)?;
            let edit = project_change(&draft, 0..0, children(note))?;
            edit.commit(&mut draft)?;
            draft.undo.clear();
            draft.redo.clear();
            draft.mark_saved();
        }
        Ok(draft)
    }

    pub fn remove_rich_annotation(&mut self, id: &str) -> Result<(), EditError> {
        let (store, root) = annotation_store(self).ok_or_else(selection_error)?;
        let index = children(root)
            .iter()
            .position(|note| attr(note, "id") == id)
            .ok_or_else(selection_error)?;
        let definition = store
            .annotation_ranges
            .iter()
            .find(|(i, _)| *i == index)
            .map(|(_, range)| range.clone())
            .unwrap_or_else(|| store.range.clone());
        let mut changes = Vec::new();
        for block in self.block_slice() {
            let Some(node) = &block.node else { continue };
            if ty(node) == "annotationStore" {
                continue;
            }
            if has_reference(node, id) {
                let mut node = node.clone();
                strip_references(&mut node, Some(id));
                changes.push((block.range.start..block.edit_range().end, vec![node]));
            }
        }
        if !definition.is_empty()
            && !changes
                .iter()
                .any(|(range, _)| range.start <= definition.start && definition.end <= range.end)
        {
            changes.push((definition, Vec::new()));
        }
        changes.sort_by_key(|(range, _)| range.start);
        if changes.is_empty()
            || changes
                .windows(2)
                .any(|change| change[0].0.end > change[1].0.start)
        {
            return Err(selection_error());
        }
        let edits: Vec<_> = changes
            .iter()
            .map(|(range, nodes)| (range.clone(), nodes.as_slice()))
            .collect();
        let edit = project_changes_with_annotation_policy(self, &edits, &[], Some(id))?;
        if edit
            .blocks
            .iter()
            .filter_map(|block| block.node.as_ref())
            .any(|node| {
                ty(node) == "annotationStore"
                    && children(node).iter().any(|note| attr(note, "id") == id)
            })
        {
            return Err(selection_error());
        }
        edit.commit(self)
    }
}

// Keep a hand-written header, anchor and definition position when only the
// explanation changes. A multiline inline note may need a named definition.
fn update_authored_body(
    document: &Document,
    range: std::ops::Range<usize>,
    index: usize,
    replacement: &Value,
) -> Option<(String, Vec<crate::Block>)> {
    let old = document.source().get(range.clone())?;
    let content = children(replacement);
    let eol = if document.source().contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let (span, text) = if let Some(span) = crate::inline::local_note_body(old) {
        let [paragraph] = content else { return None };
        if ty(paragraph) != "paragraph" {
            return None;
        }
        (span, document.project_block(paragraph))
    } else {
        let first = old.find('\n')? + 1;
        let last = old.rfind('\n')? + 1;
        let body = content
            .iter()
            .map(|node| document.project_block(node))
            .collect::<Vec<_>>()
            .join("\n\n");
        (first..last, format!("{body}\n"))
    };
    let mut source = document.source().to_owned();
    source.replace_range(
        range.start + span.start..range.start + span.end,
        &text.replace('\n', eol),
    );
    let parsed = document.parse_source(&source);
    let original = document.block_slice();
    if parsed.len() != original.len() {
        return None;
    }
    for (before, after) in original.iter().zip(&parsed) {
        if let Some(node) = &before.node
            && ty(node) == "annotationStore"
        {
            let mut store = node.clone();
            *store.get_mut("content")?.get_mut(index)? = replacement.clone();
            if !crate::native::equivalent(&store, after.node.as_ref()?) {
                return None;
            }
        } else if before.node != after.node {
            return None;
        }
    }
    Some((source, parsed))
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

fn plain_body(body: &str) -> Vec<Value> {
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .split('\n')
        .map(|line| {
            let text = (!line.is_empty()).then(|| markdown::text(line));
            markdown::node("paragraph", text.into_iter().collect())
        })
        .collect()
}

fn annotation(id: &str, body: &[Value]) -> Result<Value, EditError> {
    let mut content: Vec<_> = body
        .iter()
        .filter(|node| {
            !matches!(
                ty(node),
                "annotationStore" | "annotationBody" | "documentPresentation"
            )
        })
        .cloned()
        .collect();
    if content
        .iter()
        .all(|node| ty(node) == "paragraph" && children(node).is_empty())
    {
        return Err(EditError("请填写说明正文。".into()));
    }
    for node in &mut content {
        strip_references(node, None);
    }
    Ok(json!({"type":"annotationBody","attrs":{"id":id},"content":content}))
}

fn strip_references(node: &mut Value, excluded: Option<&str>) {
    if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut)
        && attrs
            .get("annotationId")
            .and_then(Value::as_str)
            .is_some_and(|id| excluded.is_none_or(|expected| expected == id))
    {
        attrs.remove("annotationId");
    }
    if let Some(marks) = node.get_mut("marks").and_then(Value::as_array_mut) {
        marks.retain(|mark| {
            ty(mark) != "annotationReference" || excluded.is_some_and(|id| attr(mark, "id") != id)
        });
        if marks.is_empty() {
            node.as_object_mut().unwrap().remove("marks");
        }
    }
    for child in node
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        strip_references(child, excluded);
    }
    for child in node
        .get_mut("attrs")
        .and_then(|attrs| attrs.get_mut("captionContent"))
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        strip_references(child, excluded);
    }
}

fn has_reference(node: &Value, id: &str) -> bool {
    attr(node, "annotationId") == id
        || node["marks"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|mark| ty(mark) == "annotationReference" && attr(mark, "id") == id)
        || children(node)
            .iter()
            .chain(
                node["attrs"]["captionContent"]
                    .as_array()
                    .into_iter()
                    .flatten(),
            )
            .any(|child| has_reference(child, id))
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

    #[test]
    fn editing_inline_note_keeps_other_notes_in_the_same_paragraph() {
        let original = r"甲 \note{词一}{原说明} 与 \note{词二}{邻居说明}。";
        let mut document = Document::open(Format::Markdown, original);
        document
            .update_rich_annotation("note-1", "更新\n\n完整正文")
            .unwrap();
        assert!(
            document
                .rich_annotation("note-1")
                .unwrap()
                .to_string()
                .contains("完整正文")
        );
        assert!(
            document
                .rich_annotation("note-2")
                .unwrap()
                .to_string()
                .contains("邻居说明")
        );
        assert!(document.source().contains("词一") && document.source().contains("词二"));
        assert!(document.undo());
        assert_eq!(document.source(), original);
    }

    #[test]
    fn rich_body_and_deletion_round_trip_with_shared_references() {
        let original = "甲乙\n\n丙丁";
        let mut document = Document::open(Format::Markdown, original);
        let from = document.semantic_anchor_at("甲".len()).unwrap();
        let to = document.semantic_anchor_at("甲乙\n\n丙".len()).unwrap();
        let content = [json!({"type":"paragraph","content":[
            {"type":"text","text":"加粗","marks":[{"type":"bold"}]},
            {"type":"mathInline","attrs":{"latex":"x+1","delimiter":"\\("}},
        ]})];
        document
            .create_rich_annotation_with_nodes(&from, &to, &content)
            .unwrap();
        let draft = document.annotation_draft(Some("nb-note-1")).unwrap();
        assert!(draft.is_dirty() == false);
        assert!(
            draft.block_slice()[0]
                .node
                .as_ref()
                .unwrap()
                .to_string()
                .contains("bold")
        );
        assert!(
            draft.block_slice()[0]
                .node
                .as_ref()
                .unwrap()
                .to_string()
                .contains("mathInline")
        );
        document.remove_rich_annotation("nb-note-1").unwrap();
        assert!(document.rich_annotation("nb-note-1").is_none());
        assert!(
            document
                .block_slice()
                .iter()
                .filter_map(|block| block.node.as_ref())
                .all(|node| !node.to_string().contains("annotationReference"))
        );
        assert!(document.undo());
        assert!(document.rich_annotation("nb-note-1").is_some());
    }
}
