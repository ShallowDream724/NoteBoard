use super::{
    Point, empty_document, inline_len, ordered, part_len, project_changes, selection_error, slice,
};
use crate::{
    Document, EditError, SemanticAnchor, children, markdown, node_at, node_at_mut, set_children, ty,
};
use serde_json::{Value, json};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMark {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
}

impl TextMark {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bold => "bold",
            Self::Italic => "italic",
            Self::Underline => "underline",
            Self::Strike => "strike",
            Self::Code => "code",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RichFormat {
    Paragraph,
    Heading(u8),
    Mark(TextMark),
    BulletList,
    TaskList,
}

impl Document {
    pub fn insert_rich_paragraph_after(
        &mut self,
        anchor: &SemanticAnchor,
    ) -> Result<SemanticAnchor, EditError> {
        if self.block_slice().is_empty() && empty_document(anchor) {
            return Ok(anchor.clone());
        }
        let block = self
            .block_slice()
            .get(anchor.block_index)
            .ok_or_else(selection_error)?;
        let paragraph = markdown::node("paragraph", Vec::new());
        if let Ok(point) = Point::read(self, anchor)
            && let Some((&index, parent_path)) = point.path.split_last()
        {
            let mut root = block.node.clone().ok_or_else(selection_error)?;
            let parent = node_at_mut(&mut root, parent_path).ok_or_else(selection_error)?;
            let mut content = children(parent).to_vec();
            content.insert(index + 1, paragraph);
            set_children(parent, content);
            let nodes = [root];
            let edit =
                project_changes(self, &[(block.range.start..block.edit_range().end, &nodes)])?;
            let mut path = parent_path.to_vec();
            path.push(index + 1);
            let block_index = edit.indices[0];
            edit.commit(self)?;
            return Ok(SemanticAnchor {
                block_index,
                path,
                byte_in_value: 0,
            });
        }
        let edge = block.edit_range().end;
        let eol = if self.source().contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let text = markdown::reserve(&paragraph).replace('\n', eol);
        let separator = if self.source()[..edge].ends_with('\n') {
            eol.to_owned()
        } else {
            eol.repeat(2)
        };
        let start = edge + separator.len();
        let mut candidate = self.source().to_owned();
        let suffix = if edge < candidate.len() {
            eol.repeat(2)
        } else {
            String::new()
        };
        candidate.insert_str(edge, &format!("{separator}{text}{suffix}"));
        let blocks = markdown::parse(&candidate);
        let block_index = blocks
            .iter()
            .position(|block| {
                block.range.start == start
                    && block
                        .node
                        .as_ref()
                        .is_some_and(|node| ty(node) == "paragraph")
            })
            .ok_or_else(selection_error)?;
        self.set_source(&candidate)?;
        let _ = self.view.set(blocks);
        Ok(SemanticAnchor {
            block_index,
            path: Vec::new(),
            byte_in_value: 0,
        })
    }

    pub fn format_rich_selection(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        format: RichFormat,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        if matches!(format, RichFormat::BulletList | RichFormat::TaskList) {
            return self.rich_list(anchor, head, format == RichFormat::TaskList);
        }
        let (start, end) = ordered(anchor, head);
        if let RichFormat::Heading(level) = format
            && !(1..=6).contains(&level)
        {
            return Err(EditError("标题级别应在 1 至 6 之间。".into()));
        }
        if self.block_slice().is_empty() && empty_document(start) && empty_document(end) {
            if let RichFormat::Heading(level) = format {
                let node = json!({"type":"heading","attrs":{"level":level}});
                let caret = self.replace_rich_selection_with_nodes(start, end, &[node])?;
                return Ok((caret.clone(), caret));
            }
            return Ok((anchor.clone(), head.clone()));
        }
        if start == end && matches!(format, RichFormat::Mark(_)) {
            return Ok((anchor.clone(), head.clone()));
        }
        let left = Point::read(self, start)?;
        let right = Point::read(self, end)?;
        let blocks = self.block_slice();
        let scope = |index| Scope {
            begin: (index == start.block_index).then_some(&left),
            end: (index == end.block_index).then_some(&right),
        };
        let selected = start.block_index..=end.block_index;
        let remove = if let RichFormat::Mark(mark) = format {
            selected.clone().all(|index| {
                blocks[index]
                    .node
                    .as_ref()
                    .is_none_or(|node| marked(node, &scope(index), &mut Vec::new(), mark))
            })
        } else {
            false
        };
        let mut changes = Vec::new();
        for index in selected {
            let block = &blocks[index];
            let Some(mut node) = block.node.clone() else {
                continue;
            };
            if update(&mut node, &scope(index), &mut Vec::new(), format, remove) {
                changes.push((index, block.range.start..block.edit_range().end, [node]));
            }
        }
        if changes.is_empty() {
            return Ok((anchor.clone(), head.clone()));
        }
        let edits: Vec<_> = changes
            .iter()
            .map(|(_, range, nodes)| (range.clone(), nodes.as_slice()))
            .collect();
        let result = project_changes(self, &edits)?;
        let remap = |old: &SemanticAnchor, point: &Point| {
            let index = changes
                .iter()
                .position(|(index, _, _)| *index == old.block_index);
            let block = index
                .map(|index| result.indices[index])
                .or_else(|| {
                    let original = &blocks[old.block_index];
                    let mut delta = 0_isize;
                    for (change, (index, range, _)) in changes.iter().enumerate() {
                        if *index >= old.block_index {
                            break;
                        }
                        let reparse = &result.blocks[result.indices[change]];
                        delta = reparse.edit_range().end as isize - range.end as isize;
                    }
                    let at = original.range.start.checked_add_signed(delta)?;
                    result
                        .blocks
                        .iter()
                        .position(|block| block.range.start == at && block.kind == original.kind)
                })
                .ok_or_else(selection_error)?;
            let target = result.blocks[block]
                .node
                .as_ref()
                .and_then(|node| node_at(node, &point.path))
                .ok_or_else(selection_error)?;
            anchor_at(block, &point.path, point.offset, target).ok_or_else(selection_error)
        };
        let a = remap(start, &left)?;
        let b = remap(end, &right)?;
        result.commit(self)?;
        Ok(if anchor == start { (a, b) } else { (b, a) })
    }

    pub fn rich_paragraph_level(&self, anchor: &SemanticAnchor) -> Option<u8> {
        let point = Point::read(self, anchor).ok()?;
        let node = node_at(
            self.block_slice().get(anchor.block_index)?.node.as_ref()?,
            &point.path,
        )?;
        match ty(node) {
            "paragraph" => Some(0),
            "heading" => Some(node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as u8),
            _ => None,
        }
    }

    fn rich_list(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        task: bool,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        let list_kind = if task { "taskList" } else { "bulletList" };
        let paragraph = |mut node: Value| {
            set_paragraph_type(&mut node, 0);
            let mut item = markdown::node(if task { "taskItem" } else { "listItem" }, vec![node]);
            if task {
                item["attrs"]["checked"] = false.into();
            }
            item
        };
        let make_list = |nodes: Vec<Value>| {
            markdown::node(list_kind, nodes.into_iter().map(paragraph).collect())
        };
        if self.block_slice().is_empty() && empty_document(anchor) && empty_document(head) {
            let nodes = [make_list(vec![markdown::node("paragraph", vec![])])];
            let edit =
                project_changes(self, &[(self.source().len()..self.source().len(), &nodes)])?;
            let block_index = edit.indices[0];
            edit.commit(self)?;
            let target = SemanticAnchor {
                block_index,
                path: vec![0, 0],
                byte_in_value: 0,
            };
            return Ok((target.clone(), target));
        }

        let (start, end) = ordered(anchor, head);
        let left = Point::read(self, start)?;
        let right = Point::read(self, end)?;
        let blocks = self.block_slice();
        if start.block_index == end.block_index
            && left.path == right.path
            && let Some((&index, parent_path)) = left.path.split_last()
        {
            let block = &blocks[start.block_index];
            let mut root = block.node.clone().ok_or_else(selection_error)?;
            let mut new_path = left.path.clone();
            if ty(&root) == list_kind && left.path.len() == 2 && index == 0 {
                let item = left.path[0];
                let items = children(&root);
                let mut replacement = Vec::new();
                if item > 0 {
                    let mut prefix = root.clone();
                    set_children(&mut prefix, items[..item].to_vec());
                    replacement.push(prefix);
                }
                let target = replacement.len();
                replacement.extend_from_slice(children(&items[item]));
                if item + 1 < items.len() {
                    let mut suffix = root.clone();
                    set_children(&mut suffix, items[item + 1..].to_vec());
                    replacement.push(suffix);
                }
                let edit = project_changes(
                    self,
                    &[(block.range.start..block.edit_range().end, &replacement)],
                )?;
                return self.commit_list_selection(
                    edit,
                    target,
                    &[],
                    left.offset,
                    &[],
                    right.offset,
                    anchor == start,
                );
            }
            if matches!(ty(&root), "orderedList" | "bulletList" | "taskList")
                && left.path.len() == 2
            {
                root["type"] = list_kind.into();
                if let Some(attrs) = root.get_mut("attrs").and_then(Value::as_object_mut) {
                    for owned in ["start", "numberStyle", "numbering"] {
                        attrs.remove(owned);
                    }
                }
                if let Some(items) = root.get_mut("content").and_then(Value::as_array_mut) {
                    for item in items {
                        item["type"] = if task { "taskItem" } else { "listItem" }.into();
                        if task && item["attrs"]["checked"].is_null() {
                            item["attrs"]["checked"] = false.into();
                        } else if !task
                            && let Some(attrs) =
                                item.get_mut("attrs").and_then(Value::as_object_mut)
                        {
                            attrs.remove("checked");
                        }
                    }
                }
            } else {
                let parent = node_at_mut(&mut root, parent_path).ok_or_else(selection_error)?;
                if !matches!(
                    ty(parent),
                    "blockquote" | "githubAlert" | "disclosure" | "tableCell" | "tableHeader"
                ) {
                    return Err(EditError("当前位置需要保留原来的列表或表格结构。".into()));
                }
                let mut content = children(parent).to_vec();
                let node = content
                    .get(index)
                    .filter(|node| matches!(ty(node), "paragraph" | "heading"))
                    .ok_or_else(selection_error)?;
                content[index] = make_list(vec![node.clone()]);
                set_children(parent, content);
                new_path.extend([0, 0]);
            }
            let edited = [root];
            let edit = project_changes(
                self,
                &[(block.range.start..block.edit_range().end, &edited)],
            )?;
            return self.commit_list_selection(
                edit,
                0,
                &new_path,
                left.offset,
                &new_path,
                right.offset,
                anchor == start,
            );
        }
        if !left.path.is_empty() || !right.path.is_empty() {
            return Err(EditError("请在相同的容器中选择需要转换的段落。".into()));
        }
        let last = if end.block_index > start.block_index && right.offset == 0 {
            end.block_index - 1
        } else {
            end.block_index
        };
        let mut items = Vec::new();
        for block in &blocks[start.block_index..=last] {
            let node = block
                .node
                .as_ref()
                .filter(|node| matches!(ty(node), "paragraph" | "heading"))
                .ok_or_else(|| EditError("仅正文和标题支持批量转换为列表。".into()))?;
            items.push(node.clone());
        }
        let end_offset = if last < end.block_index {
            inline_len(items.last().unwrap())
        } else {
            right.offset
        };
        let count = items.len();
        let edited = [make_list(items)];
        let range = blocks[start.block_index].range.start..blocks[last].edit_range().end;
        let edit = project_changes(self, &[(range, &edited)])?;
        self.commit_list_selection(
            edit,
            0,
            &[0, 0],
            left.offset,
            &[count - 1, 0],
            end_offset,
            anchor == start,
        )
    }

    fn commit_list_selection(
        &mut self,
        edit: super::ProjectedEdit,
        index: usize,
        left: &[usize],
        left_offset: usize,
        right: &[usize],
        right_offset: usize,
        forward: bool,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        let block = edit.indices[index];
        let root = edit.blocks[block]
            .node
            .as_ref()
            .ok_or_else(selection_error)?;
        let a = node_at(root, left)
            .and_then(|node| anchor_at(block, left, left_offset, node))
            .ok_or_else(selection_error)?;
        let b = node_at(root, right)
            .and_then(|node| anchor_at(block, right, right_offset, node))
            .ok_or_else(selection_error)?;
        edit.commit(self)?;
        Ok(if forward { (a, b) } else { (b, a) })
    }
}

struct Scope<'a> {
    begin: Option<&'a Point>,
    end: Option<&'a Point>,
}

impl Scope<'_> {
    fn intersects(&self, path: &[usize]) -> bool {
        self.begin
            .is_none_or(|point| path >= point.path.as_slice() || point.path.starts_with(path))
            && self.end.is_none_or(|point| path <= point.path.as_slice())
    }

    fn inline(&self, path: &[usize], length: usize) -> Range<usize> {
        self.begin
            .filter(|point| point.path == path)
            .map_or(0, |point| point.offset)
            ..self
                .end
                .filter(|point| point.path == path)
                .map_or(length, |point| point.offset)
    }
}

fn marked(node: &Value, scope: &Scope<'_>, path: &mut Vec<usize>, mark: TextMark) -> bool {
    if !scope.intersects(path) {
        return true;
    }
    if matches!(ty(node), "paragraph" | "heading") {
        return slice(node, scope.inline(path, inline_len(node)))
            .iter()
            .all(|child| {
                ty(child) != "text"
                    || child["marks"]
                        .as_array()
                        .is_some_and(|marks| marks.iter().any(|value| ty(value) == mark.name()))
            });
    }
    children(node).iter().enumerate().all(|(index, child)| {
        path.push(index);
        let result = marked(child, scope, path, mark);
        path.pop();
        result
    })
}

fn update(
    node: &mut Value,
    scope: &Scope<'_>,
    path: &mut Vec<usize>,
    format: RichFormat,
    remove: bool,
) -> bool {
    if !scope.intersects(path) || ty(node) == "annotationStore" {
        return false;
    }
    if matches!(ty(node), "paragraph" | "heading") {
        let length = inline_len(node);
        let selection = scope.inline(path, length);
        if selection.is_empty()
            && scope
                .end
                .is_some_and(|point| point.path.as_slice() == path.as_slice() && point.offset == 0)
            && scope
                .begin
                .is_none_or(|point| point.path.as_slice() != path.as_slice())
        {
            return false;
        }
        return match format {
            RichFormat::Paragraph => set_paragraph_type(node, 0),
            RichFormat::Heading(level) => set_paragraph_type(node, level),
            RichFormat::Mark(mark) if !selection.is_empty() => {
                let mut content = slice(node, 0..selection.start);
                let mut middle = slice(node, selection.clone());
                for leaf in &mut middle {
                    if ty(leaf) == "text" {
                        let mut marks = leaf["marks"].as_array().cloned().unwrap_or_default();
                        marks.retain(|value| ty(value) != mark.name());
                        if !remove {
                            marks.push(json!({"type": mark.name()}));
                        }
                        if marks.is_empty() {
                            leaf.as_object_mut().unwrap().remove("marks");
                        } else {
                            leaf["marks"] = marks.into();
                        }
                    }
                }
                content.extend(middle);
                content.extend(slice(node, selection.end..length));
                if children(node) == content {
                    return false;
                }
                set_children(node, content);
                true
            }
            RichFormat::Mark(_) => false,
            RichFormat::BulletList | RichFormat::TaskList => unreachable!(),
        };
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
        changed |= update(child, scope, path, format, remove);
        path.pop();
    }
    changed
}

fn set_paragraph_type(node: &mut Value, level: u8) -> bool {
    if level == 0 {
        if ty(node) == "paragraph" {
            return false;
        }
        node["type"] = "paragraph".into();
        if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
            attrs.remove("level");
            if attrs.is_empty() {
                node.as_object_mut().unwrap().remove("attrs");
            }
        }
    } else {
        if ty(node) == "heading" && node["attrs"]["level"] == level {
            return false;
        }
        node["type"] = "heading".into();
        node["attrs"]["level"] = level.into();
    }
    true
}

fn anchor_at(
    block_index: usize,
    path: &[usize],
    mut offset: usize,
    target: &Value,
) -> Option<SemanticAnchor> {
    let mut path = path.to_vec();
    if children(target).is_empty() && offset == 0 {
        return Some(SemanticAnchor {
            block_index,
            path,
            byte_in_value: 0,
        });
    }
    for (index, child) in children(target).iter().enumerate() {
        let length = part_len(child);
        if offset <= length {
            path.push(index);
            return Some(SemanticAnchor {
                block_index,
                path,
                byte_in_value: offset,
            });
        }
        offset -= length;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn bullet_conversion_keeps_text_and_insert_below_keeps_peer_source() {
        let text = "甲乙\r\n\r\n丙丁";
        let mut document = Document::open(Format::Markdown, text);
        let a = document.semantic_anchor_at(0).unwrap();
        let b = SemanticAnchor {
            byte_in_value: "甲".len(),
            ..a.clone()
        };
        let (first, last) = document
            .format_rich_selection(&a, &b, RichFormat::BulletList)
            .unwrap();
        assert_eq!(document.rich_selection_text(&first, &last).unwrap(), "甲");
        assert!(document.source().ends_with("\r\n\r\n丙丁"));
        let (restored, _) = document
            .format_rich_selection(&first, &last, RichFormat::BulletList)
            .unwrap();
        let blank = document.insert_rich_paragraph_after(&restored).unwrap();
        document
            .replace_rich_selection(&blank, &blank, "新段落")
            .unwrap();
        assert_eq!(document.block_slice().len(), 3);
        assert!(document.source().ends_with("\r\n\r\n丙丁"));
    }

    #[test]
    fn empty_heading_and_range_mark_preserve_semantic_selection() {
        let mut document = Document::empty(Format::Markdown);
        let blank = SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        let (_, title) = document
            .format_rich_selection(&blank, &blank, RichFormat::Heading(1))
            .unwrap();
        assert_eq!(document.rich_paragraph_level(&title), Some(1));
        document
            .replace_rich_selection(&title, &title, "开始记录")
            .unwrap();
        let start = document
            .semantic_anchor_at(document.source().find("开始记录").unwrap())
            .unwrap();
        let end = SemanticAnchor {
            byte_in_value: "开始".len(),
            ..start.clone()
        };
        let (start, end) = document
            .format_rich_selection(&start, &end, RichFormat::Mark(TextMark::Bold))
            .unwrap();
        assert_eq!(document.rich_selection_text(&start, &end).unwrap(), "开始");
        assert!(document.source().contains("**开始**记录"));
        assert!(document.undo());
        assert_eq!(document.rich_paragraph_level(&start), Some(1));
    }
}
