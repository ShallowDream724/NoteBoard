use crate::{
    Block, Document, EditError, SemanticAnchor, children, markdown, native, node_at, node_at_mut,
    set_children, ty, visible,
};
use serde_json::Value;
use std::ops::Range;

#[path = "rich_annotation.rs"]
mod rich_annotation;
#[path = "rich_block.rs"]
mod rich_block;
pub use rich_block::BlockEdit;
#[path = "rich_block_move.rs"]
mod rich_block_move;
pub use rich_block_move::{RichBlockMove, RichBlockMoveResult};
#[path = "rich_format.rs"]
mod rich_format;
pub use rich_format::{RichFormat, TextAlignment, TextMark};
#[path = "rich_restore.rs"]
mod rich_restore;
#[path = "rich_list.rs"]
mod rich_list;
#[path = "rich_place.rs"]
mod rich_place;
pub use rich_place::{Arrange, OnFilled, PlaceSource, PlaceTarget};

#[path = "rich_copy.rs"]
pub(crate) mod rich_copy;

#[path = "rich_boundary.rs"]
mod rich_boundary;

#[path = "rich_range.rs"]
mod rich_range;

#[path = "writing_input.rs"]
mod writing_input;
pub use writing_input::{WritingFocus, WritingOutcome, WritingText};

impl Document {
    /// Rewrite a previously selected block and its authored extensions as one edit.
    pub fn rewrite_rich_block(
        &mut self,
        range: Range<usize>,
        expected: &Value,
        replacement: Option<Value>,
    ) -> Result<(), EditError> {
        let block = self
            .block_slice()
            .iter()
            .find(|block| block.range == range && block.node.as_ref() == Some(expected))
            .ok_or_else(selection_error)?;
        project_change(self, block.edit_range(), replacement.as_slice())?.commit(self)
    }

    /// Replace a visual selection with plain text. Newlines create paragraphs.
    /// Code blocks receive the literal text, including newlines.
    pub fn replace_rich_selection(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        text: &str,
    ) -> Result<SemanticAnchor, EditError> {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let fragments = normalized
            .split('\n')
            .map(|line| {
                let content = (!line.is_empty()).then(|| markdown::text(line));
                markdown::node("paragraph", content.into_iter().collect())
            })
            .collect::<Vec<_>>();
        self.replace_selection(start, end, &fragments, Some(&normalized), &[], false)
    }

    /// Replace a visual selection with structural clipboard blocks. Paragraphs
    /// join the selection edges, while headings, lists and other blocks remain distinct.
    pub fn replace_rich_selection_with_nodes(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        nodes: &[Value],
    ) -> Result<SemanticAnchor, EditError> {
        if nodes.iter().any(|node| {
            !native::has_shape(node)
                || matches!(
                    ty(node),
                    "text"
                        | "hardBreak"
                        | "mathInline"
                        | "doc"
                        | "annotationBody"
                        | "documentPresentation"
                )
        }) {
            return Err(EditError("剪贴板中包含无效的富文本块。".into()));
        }
        let (content, bodies) = rich_copy::prepare(self, nodes);
        if content.is_empty() && !nodes.is_empty() {
            return Err(EditError("剪贴板中没有可粘贴的正文。".into()));
        }
        self.replace_selection(start, end, &content, None, &bodies, false)
    }

    /// Insert an authored block at the command selection and return its own address.
    pub fn insert_rich_command_block(
        &mut self, start: &SemanticAnchor, end: &SemanticAnchor, block: Value,
    ) -> Result<SemanticAnchor, EditError> {
        if !matches!(ty(&block), "mathBlock" | "table") || !native::has_shape(&block) {
            return Err(selection_error());
        }
        self.replace_selection(start, end, &[block], None, &[], true)
    }


    /// Plain text in reading order, separated by line breaks at block boundaries.
    pub fn rich_selection_text(
        &self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
    ) -> Result<String, EditError> {
        let (start, end) = ordered(start, end);
        let blocks = self.block_slice();
        if blocks.is_empty() && empty_document(start) && empty_document(end) {
            return Ok(String::new());
        }
        let left = Point::read(self, start)?;
        let right = Point::read(self, end)?;
        let mut output = Vec::new();
        for (index, block) in blocks
            .iter()
            .enumerate()
            .take(end.block_index + 1)
            .skip(start.block_index)
        {
            let Some(node) = &block.node else { continue };
            let begin = (index == start.block_index).then_some(&left);
            let finish = (index == end.block_index).then_some(&right);
            copy_text(node, &mut vec![], begin, finish, &mut output);
        }
        Ok(output.join("\n"))
    }

    fn replace_selection(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        nodes: &[Value],
        plain: Option<&str>,
        annotation_bodies: &[Value],
        command: bool,
    ) -> Result<SemanticAnchor, EditError> {
        let mut route = Vec::new();
        let (start, end) = ordered(start, end);
        if self.block_slice().is_empty() && empty_document(start) && empty_document(end) {
            if nodes.is_empty() || plain == Some("") {
                return Ok(start.clone());
            }
            let paste = if command { Paste { nodes: nodes.to_vec(), index: 0, offset: 0 } } else { join_edges(
                &markdown::node("paragraph", vec![]),
                &markdown::node("paragraph", vec![]),
                vec![],
                vec![],
                nodes,
            ) };
            return self.commit_selection(
                self.source().len()..self.source().len(),
                paste,
                &[],
                annotation_bodies,
            );
        }
        let left = Point::read(self, start)?;
        let right = Point::read(self, end)?;
        let left_root = self.block_slice()[start.block_index].node.as_ref().unwrap();
        let right_root = self.block_slice()[end.block_index].node.as_ref().unwrap();
        let left_node = node_at(left_root, &left.path).unwrap();
        let right_node = node_at(right_root, &right.path).unwrap();
        let left_parts = slice(left_node, 0..left.offset);
        let mut right_parts = slice(right_node, right.offset..inline_len(right_node));
        let same_root = start.block_index == end.block_index;
        let shared = same_root && left.path == right.path;
        let siblings = match (left.path.split_last(), right.path.split_last()) {
            (None, None) => true,
            (Some((_, a)), Some((_, b))) => same_root && a == b,
            _ => false,
        };
        if !siblings && nodes.iter().any(|n| ty(n) != "paragraph")
            && rich_range::leaves_cell(left_root, &left.path, same_root.then_some(right.path.as_slice()))
        {
            return Err(EditError("跨单元格或图注的选区只能用文字替换。".into()));
        }
        let deleting = plain == Some("") || nodes.is_empty();
        // Only siblings can share an inline seam. Across containers the suffix
        // still belongs to its own list item, quote, cell, or other parent.
        let structural = !siblings || !shared && (deleting && left.offset == 0
            || ty(left_node) == "codeBlock" || ty(right_node) == "codeBlock");
        let suffix = structural.then(|| std::mem::take(&mut right_parts));
        // A document selection can start at a code preview (e.g. Ctrl+A).
        // Replacing that entire block must keep subsequent typing on the canvas.
        let replacement = (!shared && left.offset == 0 && ty(left_node) == "codeBlock")
            .then(|| markdown::node("paragraph", vec![]));
        let left_node = replacement.as_ref().unwrap_or(left_node);
        let mut paste = if ty(left_node) == "codeBlock" && (shared || plain.is_some()) {
            let inserted = plain.ok_or_else(|| EditError("代码块支持粘贴纯文本。".into()))?;
            let mut text = String::new();
            for n in left_parts {
                visible(&n, &mut text);
            }
            text.push_str(inserted);
            let offset = text.len();
            for n in right_parts {
                visible(&n, &mut text);
            }
            let mut block = left_node.clone();
            let contents = (!text.is_empty()).then(|| markdown::text(&text));
            set_children(&mut block, contents.into_iter().collect());
            Paste {
                nodes: vec![block],
                index: 0,
                offset,
            }
        } else if command {
            let mut blocks = Vec::new();
            if !left_parts.is_empty() {
                let mut before = left_node.clone();
                set_children(&mut before, left_parts);
                blocks.push(before);
            }
            let index = blocks.len();
            blocks.extend_from_slice(nodes);
            if !right_parts.is_empty() {
                let mut after = right_node.clone();
                set_children(&mut after, right_parts);
                blocks.push(after);
            }
            Paste { nodes: blocks, index, offset: 0 }
        } else {
            join_edges(left_node, right_node, left_parts, right_parts, nodes)
        };

        let range = self.block_slice()[start.block_index].edit_range().start
            ..self.block_slice()[end.block_index].edit_range().end;
        if let Some(suffix) = suffix {
            if deleting && left.offset == 0 {
                paste.nodes.clear();
            }
            let tail = (!suffix.is_empty() || right.offset == 0).then(|| {
                let mut tail = right_node.clone();
                set_children(&mut tail, suffix);
                tail
            });
            let plan = rich_range::rewrite(
                left_root, &left.path, right_root, &right.path, same_root, paste, tail,
            );
            return plan.commit(self, range, annotation_bodies);
        }
        if let (Some((&start_child, parent)), Some((&end_child, end_parent))) =
            (left.path.split_last(), right.path.split_last())
            && start.block_index == end.block_index
            && parent == end_parent
        {
            let mut root = left_root.clone();
            let parent_node = node_at_mut(&mut root, parent).unwrap();
            let mut content = children(parent_node).to_vec();
            // Item content starts with a paragraph for legacy TipTap readers.
            if start_child == 0
                && matches!(ty(parent_node), "listItem" | "taskItem")
                && ty(&paste.nodes[0]) != "paragraph"
            {
                paste.nodes.insert(0, markdown::node("paragraph", vec![]));
                paste.index += 1;
            }
            content.splice(start_child..=end_child, paste.nodes);
            set_children(parent_node, content);
            route.extend_from_slice(parent);
            route.push(start_child + paste.index);
            paste.nodes = vec![root];
            paste.index = 0;
        }
        self.commit_selection(range, paste, &route, annotation_bodies)
    }

    fn commit_selection(
        &mut self,
        range: Range<usize>,
        paste: Paste,
        path: &[usize],
        annotation_bodies: &[Value],
    ) -> Result<SemanticAnchor, EditError> {
        let edit =
            project_changes_with_annotations(self, &[(range, &paste.nodes)], annotation_bodies)?;
        let block_index = edit.indices[paste.index];
        let block = &edit.blocks[block_index];
        let target = node_at(block.node.as_ref().unwrap(), path).ok_or_else(selection_error)?;
        let mut anchor = SemanticAnchor {
            block_index,
            path: path.to_vec(),
            byte_in_value: 0,
        };
        let mut offset = paste.offset;
        for (index, child) in children(target).iter().enumerate().filter(|_| text_block(target)) {
            let length = part_len(child);
            if offset <= length {
                anchor.path.push(index);
                anchor.byte_in_value = offset;
                break;
            }
            offset -= length;
        }
        edit.commit(self)?;
        Ok(anchor)
    }
}

fn selection_error() -> EditError {
    EditError("富文本选区已变化或无法映射到正文。".into())
}

fn empty_document(anchor: &SemanticAnchor) -> bool {
    anchor.block_index == 0 && anchor.path.is_empty() && anchor.byte_in_value == 0
}

fn ordered<'a>(
    a: &'a SemanticAnchor,
    b: &'a SemanticAnchor,
) -> (&'a SemanticAnchor, &'a SemanticAnchor) {
    if (a.block_index, &a.path, a.byte_in_value) <= (b.block_index, &b.path, b.byte_in_value) {
        (a, b)
    } else {
        (b, a)
    }
}

struct Point {
    path: Vec<usize>,
    offset: usize,
}

impl Point {
    fn read(document: &Document, anchor: &SemanticAnchor) -> Result<Self, EditError> {
        let root = document
            .block_slice()
            .get(anchor.block_index)
            .and_then(|b| b.node.as_ref())
            .ok_or_else(selection_error)?;
        if ty(root) == "annotationStore" {
            return Err(selection_error());
        }
        if let Some(n) = node_at(root, &anchor.path)
            && text_block(n)
            && children(n).is_empty()
            && anchor.byte_in_value == 0
        {
            return Ok(Self {
                path: anchor.path.clone(),
                offset: 0,
            });
        }
        let (&index, path) = anchor.path.split_last().ok_or_else(selection_error)?;
        let parent = node_at(root, path)
            .filter(|n| text_block(n))
            .ok_or_else(selection_error)?;
        let leaf = children(parent).get(index).ok_or_else(selection_error)?;
        let byte = anchor.byte_in_value;
        let valid = if ty(leaf) == "text" {
            leaf["text"]
                .as_str()
                .is_some_and(|s| s.is_char_boundary(byte))
        } else {
            byte == 0 || byte == part_len(leaf)
        };
        if !valid {
            return Err(selection_error());
        }
        let offset = byte
            + children(parent)[..index]
                .iter()
                .map(part_len)
                .sum::<usize>();
        Ok(Self {
            path: path.to_vec(),
            offset,
        })
    }
}

fn text_block(n: &Value) -> bool {
    matches!(ty(n), "paragraph" | "heading" | "codeBlock")
}

fn part_len(n: &Value) -> usize {
    match ty(n) {
        "text" => n["text"].as_str().map_or(0, str::len),
        "mathInline" => crate::attr(n, "latex").len().max(1),
        "image" => crate::attr(n, "alt").len().max(1),
        _ => 1,
    }
}

fn inline_len(n: &Value) -> usize {
    children(n).iter().map(part_len).sum()
}

fn slice(n: &Value, range: Range<usize>) -> Vec<Value> {
    let mut cursor = 0;
    let mut parts = Vec::new();
    for c in children(n) {
        let length = part_len(c);
        let start = range.start.saturating_sub(cursor).min(length);
        let end = range.end.saturating_sub(cursor).min(length);
        cursor += length;
        if start == end {
            continue;
        }
        let mut piece = c.clone();
        if ty(c) == "text" {
            piece["text"] = c["text"].as_str().unwrap()[start..end].into();
        }
        parts.push(piece);
    }
    parts
}

fn copy_text(
    node: &Value,
    path: &mut Vec<usize>,
    begin: Option<&Point>,
    end: Option<&Point>,
    out: &mut Vec<String>,
) {
    if ty(node) == "annotationStore"
        || begin.is_some_and(|p| path.as_slice() < p.path.as_slice() && !p.path.starts_with(path))
        || end.is_some_and(|p| path.as_slice() > p.path.as_slice())
    {
        return;
    }
    if text_block(node) {
        let range = begin.filter(|p| p.path == *path).map_or(0, |p| p.offset)
            ..end
                .filter(|p| p.path == *path)
                .map_or_else(|| inline_len(node), |p| p.offset);
        let mut content = String::new();
        for n in slice(node, range) {
            visible(&n, &mut content);
        }
        out.push(content);
    } else if children(node).is_empty() {
        let mut content = String::new();
        visible(node, &mut content);
        if !content.is_empty() {
            out.push(content);
        }
    } else {
        for (index, child) in children(node).iter().enumerate().skip(crate::list_item_body_start(node)) {
            path.push(index);
            copy_text(child, path, begin, end, out);
            path.pop();
        }
    }
}

struct Paste {
    nodes: Vec<Value>,
    index: usize,
    offset: usize,
}

fn join_edges(
    left: &Value,
    right: &Value,
    mut prefix: Vec<Value>,
    suffix: Vec<Value>,
    nodes: &[Value],
) -> Paste {
    if nodes.is_empty() || (nodes.len() == 1 && ty(&nodes[0]) == "paragraph") {
        let mut block = if prefix.is_empty()
            && suffix.is_empty()
            && ty(left) == "paragraph"
            && left.get("attrs").is_none()
        {
            nodes.first().cloned().unwrap_or_else(|| left.clone())
        } else {
            left.clone()
        };
        if let Some(inserted) = nodes.first() {
            prefix.extend_from_slice(children(inserted));
        }
        let offset = prefix.iter().map(part_len).sum();
        prefix.extend(suffix);
        set_children(&mut block, prefix);
        return Paste {
            nodes: vec![block],
            index: 0,
            offset,
        };
    }
    let mut output = nodes.to_vec();
    if !prefix.is_empty() {
        let mut edge = left.clone();
        if ty(&output[0]) == "paragraph" && ty(left) != "codeBlock" {
            prefix.extend_from_slice(children(&output[0]));
            set_children(&mut edge, prefix);
            output[0] = edge;
        } else {
            set_children(&mut edge, prefix);
            output.insert(0, edge);
        }
    }
    let last = output.last_mut().unwrap();
    let offset = if text_block(last) && (suffix.is_empty() || ty(last) == "paragraph") {
        let offset = inline_len(last);
        if !suffix.is_empty() {
            let mut content = children(last).to_vec();
            content.extend(suffix);
            set_children(last, content);
        }
        offset
    } else {
        let mut trailing = if suffix.is_empty() {
            markdown::node("paragraph", vec![])
        } else {
            right.clone()
        };
        set_children(&mut trailing, suffix);
        output.push(trailing);
        0
    };
    Paste {
        index: output.len() - 1,
        nodes: output,
        offset,
    }
}

/// Serialize against the surrounding document. Adjacent authored list blocks,
/// for example, can otherwise merge when joined with blank lines.
pub(crate) struct ProjectedEdit {
    source: String,
    pub(crate) blocks: Vec<Block>,
    pub(crate) indices: Vec<usize>,
    unchanged: Vec<(usize, usize)>,
}

impl ProjectedEdit {
    fn unchanged_byte(&self, original: usize) -> usize {
        let index = self.unchanged.partition_point(|&(old, _)| old <= original);
        index.checked_sub(1).map_or(original, |index| {
            let (old, new) = self.unchanged[index];
            new + (original - old)
        })
    }

    pub(crate) fn commit(self, document: &mut Document) -> Result<(), EditError> {
        document.set_source(&self.source)?;
        let _ = document.view.set(self.blocks);
        Ok(())
    }
}

pub(crate) fn project_change(
    document: &Document,
    range: Range<usize>,
    nodes: &[Value],
) -> Result<ProjectedEdit, EditError> {
    project_changes(document, &[(range, nodes)])
}

/// Ranges contain whole top-level blocks and are ordered without overlap.
pub(crate) fn project_changes(
    document: &Document,
    changes: &[(Range<usize>, &[Value])],
) -> Result<ProjectedEdit, EditError> {
    project_changes_with_annotations(document, changes, &[])
}

pub(crate) fn project_changes_with_annotations(
    document: &Document,
    changes: &[(Range<usize>, &[Value])],
    annotation_bodies: &[Value],
) -> Result<ProjectedEdit, EditError> {
    project_changes_with_annotation_policy(document, changes, annotation_bodies, None)
}

fn project_changes_with_annotation_policy(
    document: &Document,
    changes: &[(Range<usize>, &[Value])],
    annotation_bodies: &[Value],
    remove_annotation: Option<&str>,
) -> Result<ProjectedEdit, EditError> {
    project_edits(document, changes, annotation_bodies, remove_annotation, None)
}

fn project_block_move(
    document: &Document,
    changes: &[(Range<usize>, &[Value])],
    list_boundaries: &[usize],
) -> Result<ProjectedEdit, EditError> {
    project_edits(document, changes, &[], None, Some(list_boundaries))
}

fn project_edits(
    document: &Document,
    changes: &[(Range<usize>, &[Value])],
    annotation_bodies: &[Value],
    remove_annotation: Option<&str>,
    list_boundaries: Option<&[usize]>,
) -> Result<ProjectedEdit, EditError> {
    let source = document.source();
    let eol = if source
        .find('\n')
        .is_some_and(|i| source[..i].ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let expected: Vec<_> = changes.iter().flat_map(|(_, nodes)| nodes.iter()).collect();
    let mut projections: Vec<_> = expected.iter().map(|n| document.project_block(n)).collect();
    let annotations: Vec<_> = document
        .block_slice()
        .iter()
        .filter_map(|b| {
            b.node
                .as_ref()
                .filter(|n| ty(n) == "annotationStore")
                .map(|n| (b, n))
        })
        .flat_map(|(block, node)| {
            children(node)
                .iter()
                .enumerate()
                .filter_map(|(index, body)| {
                    if remove_annotation == Some(crate::attr(body, "id")) {
                        return None;
                    }
                    let authored = block
                        .annotation_ranges
                        .iter()
                        .find(|(i, _)| *i == index)
                        .map(|(_, range)| range)
                        .or_else(|| (!block.range.is_empty()).then_some(&block.range))?;
                    Some((authored, body))
                })
        })
        .collect();
    let definitions: Vec<_> = changes
        .iter()
        .enumerate()
        .map(|(index, (range, _))| {
            let mut retained: Vec<_> = annotations
                .iter()
                .filter_map(|(authored, node)| {
                    (range.start <= authored.start && authored.end <= range.end)
                        .then(|| (*node).clone())
                })
                .collect();
            if index == 0 {
                retained.extend_from_slice(annotation_bodies);
            }
            (!retained.is_empty())
                .then(|| document.project_block(&markdown::node("annotationStore", retained)))
        })
        .collect();
    for attempt in 0..3 {
        let mut candidate = String::with_capacity(source.len());
        let mut starts = Vec::with_capacity(expected.len());
        let mut unchanged = Vec::with_capacity(changes.len());
        let mut cursor = 0;
        let mut values = projections.iter();
        for (change, ((range, nodes), definitions)) in changes.iter().zip(&definitions).enumerate() {
            candidate.push_str(&source[cursor..range.start]);
            let boundary = list_boundaries.is_some_and(|b| b.binary_search(&range.start).is_ok());
            if nodes.is_empty() && definitions.is_none() && !boundary {
                // A removal (including the source half of a move) takes one
                // separator with it. Further pairs belong to empty paragraphs.
                let limit = changes.get(change + 1).map_or(source.len(), |(r, _)| r.start);
                let after = &source[range.end..limit];
                cursor = range.end;
                cursor += remove_block_separator(&mut candidate, after);
                unchanged.push((cursor, candidate.len()));
                continue;
            }
            let structural_insert = list_boundaries.is_some() && range.is_empty() && !nodes.is_empty();
            let first = starts.len();
            let blank_at = |i| projections.get(i).is_some_and(String::is_empty);
            let separate = structural_insert || attempt > 0 && !nodes.is_empty();
            if (separate || !nodes.is_empty() && blank_at(first)) && !candidate.is_empty() {
                let missing = missing_breaks(&candidate, prev_line);
                candidate.push_str(&eol.repeat(missing));
            } else if !candidate.is_empty() && !candidate.ends_with('\n') && range.is_empty() {
                candidate.push_str(eol);
            }
            if boundary && nodes.is_empty() {
                candidate.push_str(markdown::LIST_BOUNDARY);
            }
            for (index, (node, block)) in nodes
                .iter()
                .zip(values.by_ref().take(nodes.len()))
                .enumerate()
            {
                if index > 0 {
                    candidate.push_str(eol);
                    candidate.push_str(eol);
                    // Markdown combines adjacent lists that share a marker, even across a blank line.
                    if matches!(
                        (ty(&nodes[index - 1]), ty(node)),
                        ("orderedList", "orderedList")
                            | ("bulletList" | "taskList", "bulletList" | "taskList")
                    ) {
                        candidate.push_str(markdown::LIST_BOUNDARY);
                        candidate.push_str(eol);
                        candidate.push_str(eol);
                    }
                }
                starts.push(candidate.len());
                push_source(&mut candidate, block, eol);
            }
            if let Some(definitions) = definitions {
                if !nodes.is_empty() {
                    candidate.push_str(eol);
                    candidate.push_str(eol);
                }
                push_source(&mut candidate, definitions, eol);
            }
            let suffix = &source[range.end..];
            let ends_blank = !nodes.is_empty() && blank_at(starts.len() - 1) && definitions.is_none();
            if (separate || ends_blank) && !suffix.is_empty() && next_line(suffix) != Some("") {
                candidate.push_str(&eol.repeat(missing_breaks(suffix, next_line)));
            }
            cursor = range.end;
            unchanged.push((cursor, candidate.len()));
        }
        candidate.push_str(&source[cursor..]);
        let mut blocks = document.parse_source(&candidate);
        // An empty file and its sole editable paragraph have the same source.
        if blocks.is_empty() && expected.len() == 1 && projections[0].is_empty()
            && candidate.trim_matches(['\r', '\n']).is_empty()
        {
            let at = starts[0];
            blocks.push(crate::display(at..at, markdown::node("paragraph", vec![])));
        }
        if !annotation_bodies.iter().all(|body| {
            blocks
                .iter()
                .filter_map(|block| block.node.as_ref())
                .filter(|node| ty(node) == "annotationStore")
                .flat_map(children)
                .any(|found| native::equivalent(found, body))
        }) {
            return Err(EditError("无法将剪贴板的补充说明写入正文。".into()));
        }
        let indices: Vec<_> = starts
            .iter()
            .zip(&expected)
            .map(|(&start, expected)| {
                let first = blocks.partition_point(|b| b.range.start < start);
                blocks[first..]
                    .iter()
                    .take_while(|b| b.range.start == start)
                    .position(|b| {
                        b.node
                            .as_ref()
                            .is_some_and(|n| native::equivalent(n, expected))
                    })
                    .map(|index| first + index)
            })
            .collect();
        if indices.iter().all(Option::is_some) {
            return Ok(ProjectedEdit {
                source: candidate,
                blocks,
                indices: indices.into_iter().flatten().collect(),
                unchanged,
            });
        }
        if attempt == 0 {
            // A former heading next to prose can become one CommonMark
            // paragraph. Try a real separator before using a lossless record.
            continue;
        }
        for (index, matched) in indices.iter().enumerate() {
            if matched.is_none() {
                if projections[index].is_empty() {
                    return Err(selection_error());
                }
                projections[index] = document.preserved_block(expected[index]);
            }
        }
    }
    Err(selection_error())
}

fn prev_line(text: &str) -> Option<&str> {
    text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n'))
}

fn next_line(text: &str) -> Option<&str> {
    text.strip_prefix("\r\n").or_else(|| text.strip_prefix('\n'))
}

fn missing_breaks(text: &str, strip: fn(&str) -> Option<&str>) -> usize {
    strip(text).map_or(2, |rest| usize::from(strip(rest).is_none()))
}

/// Remove at most one delimiter, even in a file with mixed line endings.
/// Keep two single newlines when both neighbors survive as separate blocks.
fn remove_block_separator(before: &mut String, after: &str) -> usize {
    if let Some(prefix) = prev_line(before) {
        if let Some(rest) = prev_line(prefix) {
            before.truncate(rest.len());
        } else if after.is_empty() || next_line(after).is_none_or(|s| s.is_empty() || next_line(s).is_some()) {
            before.truncate(prefix.len());
        }
    } else if let Some(suffix) = next_line(after) {
        return after.len() - next_line(suffix).unwrap_or(suffix).len();
    }
    0
}

fn push_source(candidate: &mut String, block: &str, eol: &str) {
    if eol == "\n" {
        candidate.push_str(block);
    } else {
        candidate.push_str(&block.replace('\n', eol));
    }
}
