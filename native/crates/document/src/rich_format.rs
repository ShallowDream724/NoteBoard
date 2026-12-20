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
    Conceal,
}

impl TextMark {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bold => "bold",
            Self::Italic => "italic",
            Self::Underline => "underline",
            Self::Strike => "strike",
            Self::Code => "code",
            Self::Conceal => "conceal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RichFormat {
    Paragraph,
    Heading(u8),
    Mark(TextMark),
    BulletList,
    TaskList,
    LiftListItem,
    Alignment(TextAlignment),
    Indent(i8),
    TextColor(Option<u32>),
    Highlight(Option<u32>),
    TextStyle {
        color: Option<u32>,
        highlight: Option<u32>,
    },
    Link(Option<String>),
    ClearText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
    Justify,
}

impl TextAlignment {
    pub fn as_attr(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::Justify => "justify",
        }
    }
}

impl RichFormat {
    pub fn is_text_style_mark(mark: &Value) -> bool {
        matches!(
            ty(mark),
            "bold"
                | "italic"
                | "underline"
                | "strike"
                | "code"
                | "highlight"
                | "textColor"
                | "subscript"
                | "superscript"
                | "conceal"
                | "textStyle"
                | "fontSize"
        )
    }

    pub fn is_typing_style(&self) -> bool {
        matches!(
            self,
            Self::Mark(_)
                | Self::TextColor(_)
                | Self::Highlight(_)
                | Self::TextStyle { .. }
                | Self::ClearText
        )
    }

    pub fn apply_text_marks(&self, marks: &mut Vec<Value>, remove: bool) {
        if let Self::TextStyle { color, highlight } = self {
            Self::TextColor(*color).apply_text_marks(marks, false);
            Self::Highlight(*highlight).apply_text_marks(marks, false);
            return;
        }
        let (name, mark) = match self {
            Self::Mark(mark) => (mark.name(), (!remove).then(|| json!({"type":mark.name()}))),
            Self::TextColor(rgb) | Self::Highlight(rgb) => {
                let name = if matches!(self, Self::TextColor(_)) {
                    "textColor"
                } else {
                    "highlight"
                };
                (name, rgb.map(|rgb| json!({"type":name,"attrs":{"color":format!("#{:06x}", rgb & 0xffffff)}})))
            }
            Self::Link(href) => (
                "link",
                href.as_ref()
                    .map(|href| json!({"type":"link","attrs":{"href":href}})),
            ),
            Self::ClearText => {
                marks.retain(|mark| !Self::is_text_style_mark(mark));
                return;
            }
            _ => return,
        };
        if let Some(index) = marks.iter().position(|mark| ty(mark) == name) {
            if let Some(mark) = mark {
                marks[index] = mark;
            } else {
                marks.remove(index);
            }
        } else if let Some(mark) = mark {
            marks.push(mark);
        }
    }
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
        let text = self.project_block(&paragraph).replace('\n', eol);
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
        let blocks = self.parse_source(&candidate);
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
        if format == RichFormat::Paragraph {
            return self.restore_rich_paragraphs(anchor, head);
        }
        self.format_selection(anchor, head, format, false)
    }

    /// Source authoring applies inline styles to prose around code spans.
    pub fn format_source_selection(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        format: RichFormat,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        let skip_code = !matches!(format, RichFormat::ClearText);
        self.format_selection(anchor, head, format, skip_code)
    }

    fn format_selection(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        format: RichFormat,
        skip_code: bool,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        if format == RichFormat::LiftListItem {
            return self.lift_rich_list_item(anchor, head);
        }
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
            let node = match format {
                RichFormat::Heading(level) => {
                    Some(json!({"type":"heading","attrs":{"level":level}}))
                }
                RichFormat::Alignment(align) if align != TextAlignment::Left => {
                    Some(json!({"type":"paragraph","attrs":{"textAlign":align.as_attr()}}))
                }
                _ => None,
            };
            if let Some(node) = node {
                let caret = self.replace_rich_selection_with_nodes(start, end, &[node])?;
                return Ok((caret.clone(), caret));
            }
            return Ok((anchor.clone(), head.clone()));
        }
        if start == end && format.is_typing_style() {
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
                blocks[index].node.as_ref().is_none_or(|node| {
                    marked(node, &scope(index), &mut Vec::new(), mark, skip_code)
                })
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
            if update(
                &mut node,
                &scope(index),
                &mut Vec::new(),
                &format,
                remove,
                skip_code,
            ) {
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
            let mut path = point.path.clone();
            if matches!(format, RichFormat::Heading(_))
                && let Some((slot, parent)) = path.split_last_mut()
                && *slot == 0
                && let Some(item) = result.blocks[block]
                    .node
                    .as_ref()
                    .and_then(|n| node_at(n, parent))
            {
                *slot = crate::list_item_body_start(item);
            }
            let target = result.blocks[block]
                .node
                .as_ref()
                .and_then(|node| node_at(node, &path))
                .ok_or_else(selection_error)?;
            anchor_at(block, &path, point.offset, target).ok_or_else(selection_error)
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

    pub fn rich_alignment_at(&self, anchor: &SemanticAnchor) -> Option<&str> {
        let point = Point::read(self, anchor).ok()?;
        let node = node_at(
            self.block_slice().get(anchor.block_index)?.node.as_ref()?,
            &point.path,
        )?;
        Some(node["attrs"]["textAlign"].as_str().unwrap_or("left"))
    }

    pub fn rich_link_at(
        &self,
        anchor: &SemanticAnchor,
    ) -> Option<(String, SemanticAnchor, SemanticAnchor)> {
        let (&index, path) = anchor.path.split_last()?;
        let parent = node_at(
            self.block_slice().get(anchor.block_index)?.node.as_ref()?,
            path,
        )?;
        let content = children(parent);
        let href = link_href(content.get(index)?)?;
        let start = (0..index)
            .rev()
            .take_while(|&i| link_href(&content[i]) == Some(href))
            .last()
            .unwrap_or(index);
        let end = (index + 1..content.len())
            .take_while(|&i| link_href(&content[i]) == Some(href))
            .last()
            .unwrap_or(index);
        let at = |i, byte_in_value| SemanticAnchor {
            block_index: anchor.block_index,
            path: path.iter().copied().chain([i]).collect(),
            byte_in_value,
        };
        Some((
            href.to_owned(),
            at(start, 0),
            at(end, content[end]["text"].as_str()?.len()),
        ))
    }

    fn rich_list(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        task: bool,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        let list_kind = if task { "taskList" } else { "bulletList" };
        if let Some(selection) = self.toggle_mixed_list_rows(anchor, head, list_kind)? {
            return Ok(selection);
        }
        let paragraph = |node: Value| crate::numbering::item_with_body(list_kind, vec![node]);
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
            && let Some((_, parent)) = left.path.split_last()
            && let Some(node) = blocks[start.block_index]
                .node
                .as_ref()
                .and_then(|root| node_at(root, parent))
            && matches!(ty(node), "listItem" | "taskItem")
        {
            let (a, b) = self.toggle_rich_list_rows(start, end, list_kind)?;
            return Ok(if anchor == start { (a, b) } else { (b, a) });
        }
        if start.block_index == end.block_index
            && left.path == right.path
            && let Some((&index, parent_path)) = left.path.split_last()
        {
            let block = &blocks[start.block_index];
            let mut root = block.node.clone().ok_or_else(selection_error)?;
            let mut new_path = left.path.clone();
            {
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
                new_path.extend([0, usize::from(ty(node) == "heading")]);
                content[index] = make_list(vec![node.clone()]);
                set_children(parent, content);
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
        let first_body = crate::list_item_body_start(&children(&edited[0])[0]);
        let last_body = crate::list_item_body_start(&children(&edited[0])[count - 1]);
        let range = blocks[start.block_index].range.start..blocks[last].edit_range().end;
        let edit = project_changes(self, &[(range, &edited)])?;
        self.commit_list_selection(
            edit,
            0,
            &[0, first_body],
            left.offset,
            &[count - 1, last_body],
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

fn contains_mark(node: &Value, name: &str) -> bool {
    node["marks"]
        .as_array()
        .is_some_and(|marks| marks.iter().any(|mark| ty(mark) == name))
}

fn marked(
    node: &Value,
    scope: &Scope<'_>,
    path: &mut Vec<usize>,
    mark: TextMark,
    skip_code: bool,
) -> bool {
    if !scope.intersects(path) {
        return true;
    }
    if matches!(ty(node), "paragraph" | "heading") {
        return slice(node, scope.inline(path, inline_len(node)))
            .iter()
            .all(|child| {
                ty(child) != "text"
                    || (skip_code && contains_mark(child, "code"))
                    || contains_mark(child, mark.name())
            });
    }
    children(node).iter().enumerate().all(|(index, child)| {
        path.push(index);
        let result = marked(child, scope, path, mark, skip_code);
        path.pop();
        result
    })
}

fn update(
    node: &mut Value,
    scope: &Scope<'_>,
    path: &mut Vec<usize>,
    format: &RichFormat,
    remove: bool,
    skip_code: bool,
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
            RichFormat::Heading(level) => set_paragraph_type(node, *level),
            RichFormat::Alignment(align) => set_alignment(node, *align),
            RichFormat::Indent(delta) => {
                let previous = node["attrs"]["indent"].as_u64().unwrap_or_default().min(8) as i8;
                let indent = previous.saturating_add(*delta).clamp(0, 8);
                if indent == previous {
                    false
                } else {
                    if indent == 0 {
                        if let Some(attrs) = node["attrs"].as_object_mut() {
                            attrs.remove("indent");
                        }
                    } else {
                        node["attrs"]["indent"] = json!(indent);
                    }
                    true
                }
            }
            RichFormat::Mark(_)
            | RichFormat::TextColor(_)
            | RichFormat::Highlight(_)
            | RichFormat::TextStyle { .. }
            | RichFormat::Link(_)
            | RichFormat::ClearText
                if !selection.is_empty() =>
            {
                let cleared_attrs = matches!(format, RichFormat::ClearText)
                    && selection == (0..length)
                    && super::rich_block::clear_text_attrs(node);
                let mut content = slice(node, 0..selection.start);
                let mut middle = slice(node, selection.clone());
                for leaf in &mut middle {
                    if ty(leaf) == "text" && !(skip_code && contains_mark(leaf, "code")) {
                        let mut marks = leaf["marks"].as_array().cloned().unwrap_or_default();
                        format.apply_text_marks(&mut marks, remove);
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
                    return cleared_attrs;
                }
                set_children(node, content);
                true
            }
            RichFormat::Mark(_)
            | RichFormat::TextColor(_)
            | RichFormat::Highlight(_)
            | RichFormat::TextStyle { .. }
            | RichFormat::Link(_)
            | RichFormat::ClearText => false,
            RichFormat::BulletList | RichFormat::TaskList | RichFormat::LiftListItem => {
                unreachable!()
            }
        };
    }
    let mut changed = false;
    let first = crate::list_item_body_start(node);
    for (index, child) in node
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .enumerate()
        .skip(first)
    {
        path.push(index);
        changed |= update(child, scope, path, format, remove, skip_code);
        path.pop();
    }
    if changed
        && matches!(ty(node), "listItem" | "taskItem")
        && children(node).first().is_some_and(|n| ty(n) == "heading")
    {
        node["content"]
            .as_array_mut()
            .unwrap()
            .insert(0, markdown::node("paragraph", vec![]));
    }
    changed
}

fn set_alignment(node: &mut Value, align: TextAlignment) -> bool {
    let previous = node["attrs"]["textAlign"].as_str().unwrap_or("left");
    if previous == align.as_attr() {
        return false;
    }
    if align == TextAlignment::Left {
        if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
            attrs.remove("textAlign");
            if attrs.is_empty() {
                node.as_object_mut().unwrap().remove("attrs");
            }
        }
    } else {
        node["attrs"]["textAlign"] = align.as_attr().into();
    }
    true
}

fn link_href(node: &Value) -> Option<&str> {
    node["marks"]
        .as_array()?
        .iter()
        .find(|mark| ty(mark) == "link")?["attrs"]["href"]
        .as_str()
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

pub(super) fn anchor_at(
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
    fn task_toggle_only_changes_selected_rows_and_preserves_selection_direction() {
        let source = "- 前\n- 甲\n- 乙\n- 后";
        let mut doc = Document::open(Format::Markdown, source);
        let start = doc.semantic_anchor_at(source.find('甲').unwrap()).unwrap();
        let end = doc.semantic_anchor_at(source.find('后').unwrap()).unwrap();
        let (end, start) = doc
            .format_rich_selection(&end, &start, RichFormat::TaskList)
            .unwrap();
        assert_eq!((start.block_index, end.block_index), (1, 2));
        assert_eq!(doc.block_slice().len(), 3);
        assert!(doc.source().starts_with("- 前") && doc.source().ends_with("- 后"));
        assert!(doc.source().contains("- [ ] 甲\n- [ ] 乙"));
        assert!(doc.undo());
        assert_eq!(doc.source(), source);
    }

    #[test]
    fn nested_toggle_keeps_the_parent_and_sibling_items() {
        let source = "3. 父\n   - 上\n   - 中\n   - 下";
        let mut doc = Document::open(Format::Markdown, source);
        let at = doc.semantic_anchor_at(source.find('中').unwrap()).unwrap();
        let (_, task) = doc
            .format_rich_selection(&at, &at, RichFormat::TaskList)
            .unwrap();
        assert!(doc.numbering_context(&task).is_none());
        let numbered = doc
            .edit_numbering(&task, &task, crate::NumberingEdit::Toggle)
            .unwrap();
        let root = doc.block_slice()[0].node.as_ref().unwrap();
        assert_eq!(root["attrs"]["start"], 3);
        let parent = &children(root)[0];
        assert_eq!(
            children(parent).iter().map(ty).collect::<Vec<_>>(),
            ["paragraph", "bulletList", "orderedList", "bulletList"]
        );
        assert_eq!(doc.rich_subtree_node(&numbered).unwrap()["text"], "中");
        assert_eq!(doc.numbering_context(&numbered).unwrap().start, 1);
    }

    #[test]
    fn adjacent_paragraph_bullet_and_checked_task_continue_numbering() {
        for row in ["中", "- 中", "- [x] 中"] {
            let source = format!("7. 上\n\n{row}\n\n下");
            let mut doc = Document::open(Format::Markdown, &source);
            let at = doc.semantic_anchor_at(source.find('中').unwrap()).unwrap();
            let caret = doc
                .edit_numbering(&at, &at, crate::NumberingEdit::Toggle)
                .unwrap();
            assert_eq!(doc.numbering_context(&caret).unwrap().start, 8);
            assert_eq!(doc.rich_subtree_node(&caret).unwrap()["text"], "中");
            assert!(doc.source().starts_with("7. 上") && doc.source().ends_with("下"));
            assert!(doc.undo());
            assert_eq!(doc.source(), source);
        }
    }

    #[test]
    fn draft_bullet_to_task_preserves_the_caret_and_undo() {
        let mut document = Document::empty(Format::NoteBoard);
        let blank = SemanticAnchor::block(0);
        let (_, bullet) = document
            .format_rich_selection(&blank, &blank, RichFormat::BulletList)
            .unwrap();
        let caret = document
            .replace_rich_selection(&bullet, &bullet, "1")
            .unwrap();
        let before = document.source().to_owned();
        let (a, b) = document
            .format_rich_selection(&caret, &caret, RichFormat::TaskList)
            .unwrap();
        assert_eq!((&a, &b), (&caret, &caret));
        assert_eq!(document.source(), "- [ ] 1");
        let numbered = document
            .edit_numbering(&a, &b, crate::NumberingEdit::Toggle)
            .unwrap();
        assert_eq!(numbered, caret);
        assert_eq!(document.source(), "1. 1");
        let (_, bullet) = document
            .format_rich_selection(&numbered, &numbered, RichFormat::BulletList)
            .unwrap();
        assert_eq!(document.source(), before);
        document
            .replace_rich_selection(&bullet, &bullet, "2")
            .unwrap();
        assert_eq!(document.source(), "- 12");
        for expected in ["- 1", "1. 1", "- [ ] 1", "- 1"] {
            assert!(document.undo());
            assert_eq!(document.source(), expected);
        }
        assert_eq!(document.source(), before);
    }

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

    #[test]
    fn yellow_highlight_inside_ascii_word_preserves_markdown_and_legacy_source() {
        let untouched = "\n\n`==code==`\n\na==b==c\n\n\\bg[blue]{旧色}";
        let mut document = Document::open(Format::Markdown, &format!("a1b{untouched}"));
        let start = document.semantic_anchor_at(1).unwrap();
        let end = document.semantic_anchor_at(2).unwrap();
        let (start, end) = document
            .format_source_selection(&start, &end, RichFormat::Highlight(Some(0xfef08a)))
            .unwrap();
        assert_eq!(document.source(), format!("a==&#49;==b{untouched}"));
        assert_eq!(document.rich_selection_text(&start, &end).unwrap(), "1");
    }

    #[test]
    fn editing_a_legacy_highlight_only_repairs_the_edited_paragraph() {
        let old = r"==1==\bg[#fef08a]{2}==2==";
        let mut doc = Document::open(Format::Markdown, &format!("x=1 {old}\n\n{old}"));
        let (_, end) = doc.rich_block_text_range(0).unwrap();
        doc.replace_rich_selection(&end, &end, "。").unwrap();
        assert_eq!(doc.source(), format!("x=1 ==122==。\n\n{old}"));
    }

    #[test]
    fn markdown_highlight_preserves_literal_inline_content() {
        for (source, expected) in [
            ("`a*b`", "==`a*b`=="),
            ("&amp;amp;", "==&amp;amp;=="),
            (r"C:\\", r"==C:\\=="),
        ] {
            let mut doc = Document::open(Format::Markdown, source);
            let (start, end) = doc.rich_block_text_range(0).unwrap();
            let text = doc.rich_selection_text(&start, &end).unwrap();
            let (start, end) = doc
                .format_rich_selection(&start, &end, RichFormat::Highlight(Some(0xfef08a)))
                .unwrap();
            assert_eq!(doc.source(), expected, "{source}");
            assert_eq!(doc.rich_selection_text(&start, &end).unwrap(), text);
        }
    }

    #[test]
    fn noteboard_highlight_switches_between_yellow_and_a_custom_color() {
        let mut document = Document::empty(Format::NoteBoard);
        document.sync_source("==1==").unwrap();
        let start = document.semantic_anchor_at(2).unwrap();
        let end = document.semantic_anchor_at(3).unwrap();
        let (start, end) = document
            .format_rich_selection(&start, &end, RichFormat::Highlight(Some(0xbfdbfe)))
            .unwrap();
        assert_eq!(document.source(), r"\bg[#bfdbfe]{1}");
        document
            .format_rich_selection(&start, &end, RichFormat::Highlight(Some(0xfef08a)))
            .unwrap();
        assert_eq!(document.source(), "==1==");
    }

    #[test]
    fn toolbar_formats_keep_links_and_the_selected_text_through_roundtrip() {
        let mut document = Document::open(Format::Markdown, "开头 中间 结尾\n\n下一段");
        let mut start = document.semantic_anchor_at("开头 ".len()).unwrap();
        let mut end = SemanticAnchor {
            byte_in_value: "开头 中间".len(),
            ..start.clone()
        };
        let href = "https://example.test/note";
        for format in [
            RichFormat::Mark(TextMark::Bold),
            RichFormat::TextColor(Some(0x2563eb)),
            RichFormat::Highlight(Some(0xfef08a)),
            RichFormat::Link(Some(href.to_owned())),
            RichFormat::Alignment(TextAlignment::Center),
        ] {
            (start, end) = document
                .format_rich_selection(&start, &end, format)
                .unwrap();
            assert_eq!(document.rich_selection_text(&start, &end).unwrap(), "中间");
        }
        let (start, end) = document
            .format_rich_selection(&start, &end, RichFormat::ClearText)
            .unwrap();
        assert_eq!(document.rich_selection_text(&start, &end).unwrap(), "中间");
        let reopened = Document::open(Format::Markdown, document.source());
        assert_eq!(reopened.rich_alignment_at(&end), Some("center"));
        assert_eq!(reopened.rich_link_at(&end).unwrap().0, href);
        let leaf = node_at(reopened.block_slice()[0].node.as_ref().unwrap(), &end.path).unwrap();
        assert_eq!(leaf["marks"].as_array().unwrap().len(), 1);
        assert!(reopened.source().ends_with("\n\n下一段"));
        assert!(document.undo());
        let restored = node_at(document.block_slice()[0].node.as_ref().unwrap(), &end.path).unwrap();
        assert!(restored["marks"].as_array().unwrap().iter().any(|mark| {
            ty(mark) == "highlight" && mark["attrs"]["color"] == "#fef08a"
        }));
    }
}
