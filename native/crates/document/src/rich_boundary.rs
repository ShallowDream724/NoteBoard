use super::{project_change, project_edits, rich_block::document_metadata, selection_error};
use crate::{
    Block, Document, EditError, SemanticAnchor, children, markdown, node_at, node_at_mut,
    set_children, ty,
};
use serde_json::Value;
use std::ops::Range;

impl Block {
    /// Document-level structural nodes can be entered from an adjacent writing gap.
    pub fn is_structural_block(&self) -> bool {
        self.node.as_ref().is_some_and(Self::is_structural_node)
    }

    pub fn is_structural_node(node: &Value) -> bool {
        !matches!(
            ty(node),
            "paragraph" | "heading" | "annotationStore" | "documentPresentation" | "nativeError"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockEdit;

    #[test]
    fn adjacent_annotated_block_can_be_deleted_without_removing_other_notes() {
        let mut doc = Document::from_markdown_source("正文\n\n$$\nx^2\n$$\n\n下文".to_owned());
        let formula = SemanticAnchor::block(1);
        doc.create_rich_annotation(&formula, &formula, "公式说明").unwrap();
        let text = doc.semantic_anchor_at(doc.source().find("下文").unwrap()).unwrap();
        let (first, last) = doc.rich_block_text_range(text.block_index).unwrap();
        doc.create_rich_annotation(&first, &last, "下文说明").unwrap();

        let text = doc.semantic_anchor_at(doc.source().find("下文").unwrap()).unwrap();
        let first = doc.rich_block_text_range(text.block_index).unwrap().0;
        let selected = doc.rich_adjacent_structure(&first, false).unwrap();
        assert_eq!(ty(doc.rich_subtree_node(&selected).unwrap()), "mathBlock");
        doc.edit_rich_blocks(selected.block_index..selected.block_index + 1, BlockEdit::Delete)
            .unwrap();
        assert!(!doc.source().contains("x^2"));
        assert!(doc.source().contains("下文说明"));
    }
}

impl SemanticAnchor {
    pub fn block(index: usize) -> Self {
        Self {
            block_index: index,
            path: vec![],
            byte_in_value: 0,
        }
    }

    /// Adjacent block in the same document or container.
    pub fn sibling(&self, direction: isize) -> Option<Self> {
        let mut next = self.clone();
        let slot = next.path.last_mut().unwrap_or(&mut next.block_index);
        *slot = slot.checked_add_signed(direction)?;
        next.byte_in_value = 0;
        Some(next)
    }
}

impl Document {
    /// Paste with the same clipboard semantics as a normal paragraph. The temporary writing
    /// position and imported content become one authored edit, including annotation bodies.
    pub fn paste_at_rich_boundary(
        &mut self,
        at: &SemanticAnchor,
        after: bool,
        nodes: &[Value],
        fallback: &str,
    ) -> Result<SemanticAnchor, EditError> {
        if nodes.is_empty() {
            return self.write_at_rich_boundary(at, after, fallback);
        }
        let mut staged = self.fork_for_edit(self.source().to_owned());
        let empty = staged.write_at_rich_boundary(at, after, "")?;
        let caret = staged
            .replace_rich_selection_with_nodes(&empty, &empty, nodes)
            .or_else(|err| {
                if fallback.is_empty() {
                    Err(err)
                } else {
                    staged.replace_rich_selection(&empty, &empty, fallback)
                }
            })?;
        self.adopt_projected_edit(self.revision(), staged)?;
        Ok(caret)
    }

    /// Whether deleting this empty paragraph would expose a structural gap.
    pub fn empty_boundary_paragraph(&self, index: usize) -> bool {
        self.neighbor_of_empty_paragraph(index).is_some()
    }

    fn nested_child_parent(&self, at: &SemanticAnchor) -> Option<(&Value, usize)> {
        let (&index, path) = at.path.split_last()?;
        let root = self.block_slice().get(at.block_index)?.node.as_ref()?;
        let parent = node_at(root, path)?;
        (index < children(parent).len()).then_some((parent, index))
    }

    fn nested_boundary_parent(&self, at: &SemanticAnchor) -> Option<(&Value, usize)> {
        let (parent, index) = self.nested_child_parent(at)?;
        matches!(
            ty(parent),
            "disclosure"
                | "blockquote"
                | "githubAlert"
                | "listItem"
                | "taskItem"
                | "annotationBody"
        )
        .then_some((parent, index))
    }

    /// The innermost wrapper containing just the current empty input. For a
    /// table only the very first cell can stand for the entire grid.
    pub fn empty_rich_container(&self, at: &SemanticAnchor) -> Option<SemanticAnchor> {
        if at.byte_in_value != 0 || at.path.last() != Some(&0) {
            return None;
        }
        let empty_body = |node: &Value| matches!(children(node), [child]
            if ty(child) == "paragraph" && children(child).is_empty());
        let mut parent = at.clone();
        parent.path.pop();
        let node = self.rich_subtree_node(&parent)?;
        if !empty_body(node) {
            return None;
        }
        match ty(node) {
            "blockquote" | "githubAlert" | "disclosure" => {}
            "listItem" | "taskItem" if parent.path.pop()? == 0 => {
                let list = self.rich_subtree_node(&parent)?;
                if !matches!(ty(list), "orderedList" | "bulletList" | "taskList")
                    || children(list).len() != 1 {
                    return None;
                }
            }
            "tableCell" | "tableHeader" if parent.path.ends_with(&[0, 0]) => {
                parent.path.truncate(parent.path.len() - 2);
                let table = self.rich_subtree_node(&parent)?;
                if ty(table) != "table" || !children(table).iter().flat_map(children).all(empty_body) {
                    return None;
                }
            }
            _ => return None,
        }
        Some(parent)
    }

    /// A table's layout, a caption or an authored title can carry information
    /// even after the last character in its input has been erased.
    pub fn confirm_empty_container_removal(&self, at: &SemanticAnchor) -> bool {
        let Some(node) = self.rich_subtree_node(at) else { return true };
        let mut owner = node;
        loop {
            if owner["attrs"]["annotationId"].is_string() || owner["attrs"]["checked"] == true {
                return true;
            }
            let [child] = children(owner) else { break };
            owner = child;
        }
        let default = match ty(node) {
            "table" => return true,
            "githubAlert" => crate::CalloutKind::from_name(crate::attr(node, "kind"))
                .unwrap_or(crate::CalloutKind::Note).title(),
            "disclosure" => "更多内容",
            _ => "",
        };
        let title = crate::attr(node, "title").trim();
        !title.is_empty() && title != default
    }

    /// The structural block immediately beyond a paragraph edge in the same writing scope.
    pub fn rich_adjacent_structure(&self, caret: &SemanticAnchor, forward: bool) -> Option<SemanticAnchor> {
        let mut paragraph = caret.clone();
        paragraph.byte_in_value = 0;
        while !matches!(ty(self.rich_subtree_node(&paragraph)?), "paragraph" | "heading") {
            paragraph.path.pop()?;
        }
        let (first, last) = self.rich_subtree_text_range(&paragraph)?;
        if *caret != if forward { last } else { first } {
            return None;
        }
        let direction = if forward { 1 } else { -1 };
        let mut neighbor = paragraph.sibling(direction)?;
        while neighbor.path.is_empty()
            && self.block_slice().get(neighbor.block_index)?.node.as_ref().is_some_and(document_metadata)
        {
            neighbor = neighbor.sibling(direction)?;
        }
        if !neighbor.path.is_empty() {
            self.nested_boundary_parent(&neighbor)?;
        }
        Block::is_structural_node(self.rich_subtree_node(&neighbor)?).then_some(neighbor)
    }

    pub fn empty_rich_boundary_paragraph(&self, at: &SemanticAnchor) -> bool {
        if at.path.is_empty() {
            return self.empty_boundary_paragraph(at.block_index);
        }
        let Some((parent, i)) = self.nested_boundary_parent(at) else {
            return false;
        };
        let nodes = children(parent);
        ty(&nodes[i]) == "paragraph"
            && children(&nodes[i]).is_empty()
            && nodes.len() > 1
            && !(i == 0 && matches!(ty(parent), "listItem" | "taskItem"))
            && (i == 0 || Block::is_structural_node(&nodes[i - 1]))
            && nodes.get(i + 1).is_none_or(Block::is_structural_node)
    }

    /// Replace children of one writing scope and preserve the rest of the authored tree.
    fn splice_boundary_children(
        &mut self,
        at: &SemanticAnchor,
        range: Range<usize>,
        replacement: Vec<Value>,
    ) -> Result<usize, EditError> {
        let block = self
            .block_slice()
            .get(at.block_index)
            .ok_or_else(selection_error)?;
        let mut root = block.node.clone().ok_or_else(selection_error)?;
        let (_, path) = at.path.split_last().ok_or_else(selection_error)?;
        let parent = node_at_mut(&mut root, path).ok_or_else(selection_error)?;
        let mut nodes = children(parent).to_vec();
        nodes.splice(range, replacement);
        if nodes.is_empty() {
            nodes.push(markdown::node("paragraph", vec![]));
        }
        set_children(parent, nodes);
        let edit = project_change(self, block.edit_range(), &[root])?;
        let block_index = edit.indices[0];
        edit.commit(self)?;
        Ok(block_index)
    }

    pub(super) fn insert_paragraph_before_heading(
        &mut self,
        mut heading: SemanticAnchor,
    ) -> Result<SemanticAnchor, EditError> {
        if let Some(&slot) = heading.path.last() {
            let blank = markdown::node("paragraph", vec![]);
            heading.block_index = self.splice_boundary_children(&heading, slot..slot, vec![blank])?;
            Ok(heading)
        } else {
            let edge = self.block_slice()[heading.block_index].range.start;
            // Insert at the boundary so the heading's source and fold anchor follow intact.
            self.insert_block_paragraphs(edge, "")
        }
    }

    pub fn write_at_rich_boundary(
        &mut self,
        at: &SemanticAnchor,
        after: bool,
        text: &str,
    ) -> Result<SemanticAnchor, EditError> {
        if at.path.is_empty() {
            return self.write_at_block_boundary(at.block_index, after, text);
        }
        let (parent, i) = self
            .nested_boundary_parent(at)
            .ok_or_else(selection_error)?;
        let nodes = children(parent);
        let slot = i + usize::from(after);
        if !Block::is_structural_node(&nodes[i])
            || slot
                .checked_sub(1)
                .and_then(|i| nodes.get(i))
                .is_some_and(|n| !Block::is_structural_node(n))
            || nodes
                .get(slot)
                .is_some_and(|n| !Block::is_structural_node(n))
        {
            return Err(selection_error());
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let paragraphs: Vec<_> = text
            .split('\n')
            .map(|line| {
                markdown::node(
                    "paragraph",
                    (!line.is_empty())
                        .then(|| markdown::text(line))
                        .into_iter()
                        .collect(),
                )
            })
            .collect();
        let last = slot + paragraphs.len() - 1;
        let block_index = self.splice_boundary_children(at, slot..slot, paragraphs)?;
        let mut caret = at.clone();
        caret.block_index = block_index;
        *caret.path.last_mut().unwrap() = last;
        caret.byte_in_value = text.rsplit('\n').next().unwrap().len();
        if caret.byte_in_value > 0 {
            caret.path.push(0);
        }
        Ok(caret)
    }

    /// Delete one child, returning the surviving neighbor and the edge facing the removed node.
    pub fn remove_nested_boundary_child(
        &mut self,
        at: &SemanticAnchor,
    ) -> Result<(SemanticAnchor, bool), EditError> {
        let (parent, i) = self.nested_child_parent(at).ok_or_else(selection_error)?;
        let nodes = children(parent);
        let in_cell = matches!(ty(parent), "tableCell" | "tableHeader");
        if !in_cell && self.nested_boundary_parent(at).is_none() {
            return Err(selection_error());
        }
        if !Block::is_structural_node(&nodes[i])
            && !self.empty_rich_boundary_paragraph(at)
        {
            return Err(selection_error());
        }
        let mut near = at.clone();
        // Cells have no structural gap UI. Keep a local text target if neither
        // adjacent block can accept typing through the rich-text editor.
        if in_cell
            && i.checked_sub(1).and_then(|prev| nodes.get(prev)).is_none_or(Block::is_structural_node)
            && nodes.get(i + 1).is_none_or(Block::is_structural_node)
        {
            let blank = markdown::node("paragraph", vec![]);
            near.block_index = self.splice_boundary_children(at, i..i + 1, vec![blank])?;
            return Ok((near, false));
        }
        near.block_index = self.splice_boundary_children(at, i..i + 1, vec![])?;
        *near.path.last_mut().unwrap() = i.saturating_sub(1);
        Ok((near, i > 0))
    }

    fn neighbor_of_empty_paragraph(&self, index: usize) -> Option<(usize, bool)> {
        let blocks = self.block_slice();
        let paragraph = blocks.get(index)?.node.as_ref()?;
        if ty(paragraph) != "paragraph" || !children(paragraph).is_empty() {
            return None;
        }
        let visible = |(_i, b): &(usize, &Block)| {
            !b.node
                .as_ref()
                .is_some_and(document_metadata)
        };
        let left = blocks[..index].iter().enumerate().rev().find(visible);
        let right = blocks.iter().enumerate().skip(index + 1).find(visible);
        if left
            .into_iter()
            .chain(right)
            .any(|(_, block)| !block.is_structural_block())
        {
            return None;
        }
        left.map(|(i, _)| (i, true))
            .or_else(|| right.map(|(i, _)| (i, false)))
    }

    pub fn remove_empty_boundary_paragraph(
        &mut self,
        index: usize,
    ) -> Result<(usize, bool), EditError> {
        let (near, after) = self
            .neighbor_of_empty_paragraph(index)
            .ok_or_else(selection_error)?;
        let blocks = self.block_slice();
        let edit = project_change(self, blocks[index].edit_range(), &[])?;
        let start = edit.unchanged_byte(blocks[near].range.start);
        let index = edit
            .blocks
            .iter()
            .position(|b| b.range.start == start && b.node == blocks[near].node)
            .ok_or_else(selection_error)?;
        edit.commit(self)?;
        Ok((index, after))
    }

    /// Insert the first committed text or an empty paragraph at a structural boundary.
    pub fn write_at_block_boundary(
        &mut self,
        index: usize,
        after: bool,
        text: &str,
    ) -> Result<SemanticAnchor, EditError> {
        let block = self.block_slice().get(index).ok_or_else(selection_error)?;
        if !block.is_structural_block() {
            return Err(selection_error());
        }
        let edge = if after {
            block.edit_range().end
        } else {
            block.range.start
        };
        self.insert_block_paragraphs(edge, text)
    }

    pub(super) fn insert_block_paragraphs(
        &mut self,
        edge: usize,
        text: &str,
    ) -> Result<SemanticAnchor, EditError> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let nodes: Vec<_> = text
            .split('\n')
            .map(|line| {
                markdown::node(
                    "paragraph",
                    (!line.is_empty())
                        .then(|| markdown::text(line))
                        .into_iter()
                        .collect(),
                )
            })
            .collect();
        // A standalone insertion needs separators on both sides of the source range.
        let edit = project_edits(self, &[(edge..edge, &nodes)], &[], None, Some(&[]))?;
        let block_index = *edit.indices.last().ok_or_else(selection_error)?;
        let last_len = text.rsplit('\n').next().unwrap_or_default().len();
        edit.commit(self)?;
        Ok(SemanticAnchor {
            block_index,
            path: if last_len == 0 { vec![] } else { vec![0] },
            byte_in_value: last_len,
        })
    }
}
