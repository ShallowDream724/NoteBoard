//! Positional three-way text merge for a lossy Markdown projection.
//! Markdown is a sidecar. It never replaces authoritative NB structures.
use crate::{
    Document, changed_ranges, children, markdown, native, node_at_mut, rich_edit::project_changes,
    set_children, ty,
};
use serde_json::Value;
use std::{collections::HashMap, fmt, ops::Range};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkedMergeReason {
    Structure,
    Overlap,
    AmbiguousStyle,
    Projection,
    InvalidNative,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedMergeConflict {
    pub reason: LinkedMergeReason,
    pub path: Vec<usize>,
    pub message: &'static str,
}

impl fmt::Display for LinkedMergeConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for LinkedMergeConflict {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedTextPatch {
    native_path: Vec<usize>,
    projection_path: Vec<usize>,
    edit: TextEdit,
}

#[derive(Debug)]
pub struct LinkedMerge {
    pub patches: Vec<LinkedTextPatch>,
    pub changed_blocks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TextEdit {
    range: Range<usize>,
    text: String,
}

impl Document {
    /// Replay accepted external edits over the saved baseline, match by tree
    /// position, and apply independent text edits in a single undo step.
    pub fn merge_linked_markdown(
        &mut self,
        baseline: &Document,
        baseline_projection: &Document,
        external: &Document,
        accepted: &[LinkedTextPatch],
    ) -> Result<LinkedMerge, LinkedMergeConflict> {
        let original = tree(baseline)?;
        let local = tree(self)?;
        let projection = tree(baseline_projection)?;
        let remote = tree(external)?;
        let base = replay(&original, accepted, false)?;
        let projected = replay(&projection, accepted, true)?;
        let mut merge = Merge {
            patches: Vec::new(),
            changed_blocks: 0,
        };
        let nodes = Four {
            base: &base,
            local: &local,
            projected: &projected,
            remote: &remote,
            old_projection: &projection,
        };
        let merged = merge.visit(nodes, &mut vec![], &mut vec![])?;
        let response = LinkedMerge {
            patches: merge.patches,
            changed_blocks: merge.changed_blocks,
        };
        if response.changed_blocks > 0 {
            let changes: Vec<_> = self
                .block_slice()
                .iter()
                .zip(children(&local))
                .zip(children(&merged))
                .filter(|((_, old), new)| old != new)
                .map(|((block, _), new)| (block.edit_range(), std::slice::from_ref(new)))
                .collect();
            let edit = project_changes(self, &changes).map_err(|_| {
                issue(
                    LinkedMergeReason::InvalidNative,
                    &[],
                    "无法保留已编辑块的原生结构。",
                )
            })?;
            edit.commit(self).map_err(|_| {
                issue(
                    LinkedMergeReason::InvalidNative,
                    &[],
                    "无法应用关联 Markdown 的修改。",
                )
            })?;
        }
        Ok(response)
    }
}

fn issue(reason: LinkedMergeReason, path: &[usize], message: &'static str) -> LinkedMergeConflict {
    LinkedMergeConflict {
        reason,
        path: path.to_vec(),
        message,
    }
}

fn tree(document: &Document) -> Result<Value, LinkedMergeConflict> {
    let nodes: Option<Vec<_>> = document
        .block_slice()
        .iter()
        .map(|block| block.node.clone())
        .collect();
    nodes
        .map(|nodes| markdown::node("doc", nodes))
        .ok_or_else(|| {
            issue(
                LinkedMergeReason::InvalidNative,
                &[],
                "文档包含尚未修复的原生块。",
            )
        })
}

fn replay(
    tree: &Value,
    patches: &[LinkedTextPatch],
    projection: bool,
) -> Result<Value, LinkedMergeConflict> {
    let mut restored = tree.clone();
    for patch in patches {
        let path = if projection {
            &patch.projection_path
        } else {
            &patch.native_path
        };
        let block = node_at_mut(&mut restored, path)
            .filter(|block| text_block(block))
            .ok_or_else(|| {
                issue(
                    LinkedMergeReason::Projection,
                    path,
                    "之前接收的关联修改无法回放。",
                )
            })?;
        *block = patch_text(block, &patch.edit, path)?;
    }
    Ok(restored)
}

fn shell_equal(a: &Value, b: &Value, omit: &[&str]) -> bool {
    let (Some(left), Some(right)) = (a.as_object(), b.as_object()) else {
        return false;
    };
    let same = |a: &serde_json::Map<String, Value>, b: &serde_json::Map<String, Value>| {
        a.iter()
            .all(|(key, value)| omit.contains(&key.as_str()) || b.get(key) == Some(value))
    };
    same(left, right) && same(right, left)
}

fn text_block(node: &Value) -> bool {
    matches!(ty(node), "paragraph" | "heading" | "codeBlock")
        && children(node)
            .iter()
            .all(|child| ty(child) == "text" && child["text"].is_string())
}

fn text(node: &Value) -> String {
    children(node)
        .iter()
        .filter_map(|child| child["text"].as_str())
        .collect()
}

fn text_edit(before: &str, after: &str) -> Option<TextEdit> {
    if before == after {
        return None;
    }
    let (range, replacement) = changed_ranges(before, after);
    Some(TextEdit {
        range,
        text: after[replacement].to_owned(),
    })
}

fn mark_runs(node: &Value) -> Vec<(usize, &[Value])> {
    let mut ranges: Vec<(usize, &[Value])> = Vec::new();
    let mut end = 0;
    for child in children(node) {
        end += child["text"].as_str().unwrap_or_default().len();
        let marks = child["marks"]
            .as_array()
            .map_or(&[] as &[Value], Vec::as_slice);
        if let Some(last) = ranges.last_mut().filter(|entry| entry.1 == marks) {
            last.0 = end;
        } else {
            ranges.push((end, marks));
        }
    }
    ranges
}

fn patch_text(node: &Value, edit: &TextEdit, path: &[usize]) -> Result<Value, LinkedMergeConflict> {
    let range = &edit.range;
    if text(node).get(range.clone()).is_none() {
        return Err(issue(
            LinkedMergeReason::Projection,
            path,
            "关联文字的位置已变化。",
        ));
    }
    let mut template: Option<&Value> = None;
    let mut start = 0;
    for child in children(node) {
        let len = child["text"].as_str().unwrap_or_default().len();
        let end = start + len;
        let touched = if range.is_empty() {
            start <= range.start && range.start <= end
        } else {
            start < range.end && range.start < end
        };
        if touched {
            if !edit.text.is_empty()
                && template.is_some_and(|first| !shell_equal(first, child, &["text"]))
            {
                return Err(issue(
                    LinkedMergeReason::AmbiguousStyle,
                    path,
                    "外部文字修改跨越不同样式，无法确定新文字的格式。",
                ));
            }
            template.get_or_insert(child);
        }
        start = end;
    }
    let mut output = Vec::new();
    let mut start = 0;
    let mut inserted = false;
    let insert = |output: &mut Vec<Value>, inserted: &mut bool| {
        if !*inserted && !edit.text.is_empty() {
            let mut child = template.cloned().unwrap_or_else(|| markdown::text(""));
            child["text"] = edit.text.clone().into();
            output.push(child);
        }
        *inserted = true;
    };
    for child in children(node) {
        let string = child["text"].as_str().unwrap_or_default();
        let end = start + string.len();
        if end <= range.start {
            output.push(child.clone());
        } else if start >= range.end {
            insert(&mut output, &mut inserted);
            output.push(child.clone());
        } else {
            if start < range.start {
                let mut prefix = child.clone();
                prefix["text"] = string[..range.start - start].into();
                output.push(prefix);
            }
            insert(&mut output, &mut inserted);
            if range.end < end {
                let mut suffix = child.clone();
                suffix["text"] = string[range.end - start..].into();
                output.push(suffix);
            }
        }
        start = end;
    }
    insert(&mut output, &mut inserted);
    let mut result = node.clone();
    set_children(&mut result, output);
    Ok(result)
}

fn indexed_children(node: &Value) -> Vec<(usize, &Value)> {
    children(node)
        .iter()
        .enumerate()
        .filter(|(_, child)| {
            ty(node) != "doc" || !matches!(ty(child), "annotationStore" | "documentPresentation")
        })
        .collect()
}

struct Four<'a> {
    base: &'a Value,
    local: &'a Value,
    projected: &'a Value,
    remote: &'a Value,
    old_projection: &'a Value,
}

struct Merge {
    patches: Vec<LinkedTextPatch>,
    changed_blocks: usize,
}

impl Merge {
    fn visit(
        &mut self,
        nodes: Four<'_>,
        path: &mut Vec<usize>,
        projection_path: &mut Vec<usize>,
    ) -> Result<Value, LinkedMergeConflict> {
        let Four {
            base,
            local,
            projected,
            remote,
            old_projection,
        } = nodes;
        let structure = |message| issue(LinkedMergeReason::Structure, path, message);
        if !shell_equal(projected, remote, &["content", "text"]) {
            return Err(structure("关联 Markdown 的结构或语义格式已变化。"));
        }
        if ty(base) != ty(projected) || ty(local) != ty(base) {
            return if native::equivalent(projected, remote) {
                Ok(local.clone())
            } else {
                Err(issue(
                    LinkedMergeReason::Projection,
                    path,
                    "此处的 Markdown 与原生结构无法逐块对应。",
                ))
            };
        }
        if [base, local, projected, remote, old_projection]
            .into_iter()
            .all(text_block)
        {
            return self.merge_text(
                base,
                local,
                projected,
                remote,
                old_projection,
                path,
                projection_path,
            );
        }
        let base_children = indexed_children(base);
        let local_children = indexed_children(local);
        let projected_children = indexed_children(projected);
        let remote_children = indexed_children(remote);
        let old_children = indexed_children(old_projection);
        if projected_children.is_empty() && remote_children.is_empty() {
            return if native::equivalent(projected, remote) {
                Ok(local.clone())
            } else {
                Err(structure("外部修改涉及不能安全还原的内容。"))
            };
        }
        let count = projected_children.len();
        if [
            base_children.len(),
            local_children.len(),
            remote_children.len(),
            old_children.len(),
        ]
        .into_iter()
        .any(|len| len != count)
        {
            return Err(structure("段落、列表或表格结构已变化，无法逐块对应。"));
        }
        let mut positions: HashMap<String, (usize, bool)> = HashMap::new();
        for (i, (_, child)) in projected_children
            .iter()
            .enumerate()
            .filter(|(_, (_, child))| text_block(child))
        {
            positions
                .entry(text(child))
                .and_modify(|entry| entry.1 = true)
                .or_insert((i, false));
        }
        for (i, (_, child)) in remote_children.iter().enumerate() {
            let old = projected_children[i].1;
            if text_block(child) && text_block(old) {
                let value = text(child);
                if value != text(old)
                    && positions
                        .get(&value)
                        .is_some_and(|&(pos, repeated)| repeated || pos != i)
                {
                    return Err(structure("外部段落可能被移动，无法确定原有样式的归属。"));
                }
            }
        }
        let mut updated = children(local).to_vec();
        for i in 0..count {
            let (base_index, base) = base_children[i];
            let (local_index, local) = local_children[i];
            let (projection_index, projected) = projected_children[i];
            let child = Four {
                base,
                local,
                projected,
                remote: remote_children[i].1,
                old_projection: old_children[i].1,
            };
            path.push(base_index);
            projection_path.push(projection_index);
            updated[local_index] = self.visit(child, path, projection_path)?;
            path.pop();
            projection_path.pop();
        }
        let mut result = local.clone();
        set_children(&mut result, updated);
        Ok(result)
    }

    fn merge_text(
        &mut self,
        base: &Value,
        local: &Value,
        projected: &Value,
        remote: &Value,
        old: &Value,
        path: &[usize],
        projection_path: &[usize],
    ) -> Result<Value, LinkedMergeConflict> {
        let before = text(base);
        let current = text(local);
        let expected = text(projected);
        let latest = text(remote);
        if let Some(edit) = text_edit(&text(old), &latest) {
            self.patches.push(LinkedTextPatch {
                native_path: path.to_vec(),
                projection_path: projection_path.to_vec(),
                edit,
            });
        }
        let edited = text_edit(&expected, &latest);
        let predicted = edited
            .as_ref()
            .map(|edit| patch_text(projected, edit, path))
            .transpose()
            .map_err(|_| {
                issue(
                    LinkedMergeReason::Structure,
                    path,
                    "外部 Markdown 改变了文字格式。",
                )
            })?;
        if mark_runs(predicted.as_ref().unwrap_or(projected)) != mark_runs(remote) {
            return Err(issue(
                LinkedMergeReason::Structure,
                path,
                "外部 Markdown 改变了文字格式。",
            ));
        }
        let Some(mut edit) = edited else {
            return Ok(local.clone());
        };
        if before != expected {
            return Err(issue(
                LinkedMergeReason::Projection,
                path,
                "该段落的投影与原文不同，无法映射外部修改。",
            ));
        }
        if current == latest {
            return Ok(local.clone());
        }
        if let Some(local_edit) = text_edit(&before, &current) {
            let disjoint = |a: &Range<usize>, b: &Range<usize>| {
                a.end < b.start || (a.end == b.start && !a.is_empty() && !b.is_empty())
            };
            if disjoint(&local_edit.range, &edit.range) {
                let translate = |at| at - local_edit.range.len() + local_edit.text.len();
                edit.range = translate(edit.range.start)..translate(edit.range.end);
            } else if !disjoint(&edit.range, &local_edit.range) {
                return Err(issue(
                    LinkedMergeReason::Overlap,
                    path,
                    "当前文档与外部 Markdown 修改了同一段文字。",
                ));
            }
        }
        let result = patch_text(local, &edit, path)?;
        self.changed_blocks += 1;
        Ok(result)
    }
}
