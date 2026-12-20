//! Replace a range whose endpoints belong to different writing scopes.
//! Only the two open edges need trimming. Whole siblings between them disappear.
use super::{Paste, Point, inline_len, project_changes_with_annotations, rich_block, rich_copy};
use crate::{
    Document, EditError, SemanticAnchor, children, list_item_body_start, markdown, node_at,
    set_children, ty,
};
use serde_json::Value;
use std::ops::Range;

impl Document {
    /// The other side of a paragraph break within a single table cell.
    pub fn rich_adjacent_cell_paragraph(
        &self,
        caret: &SemanticAnchor,
        forward: bool,
    ) -> Option<SemanticAnchor> {
        if caret.path.len() < 3 {
            return None;
        }
        let point = Point::read(self, caret).ok()?;
        let root = self.block_slice().get(caret.block_index)?.node.as_ref()?;
        let (slot, parent) = point.path.split_last()?;
        let cell = node_at(root, parent)?;
        if !matches!(ty(cell), "tableCell" | "tableHeader") {
            return None;
        }
        let paragraphs = children(cell);
        let paragraph = paragraphs.get(*slot)?;
        let edge = if forward { inline_len(paragraph) } else { 0 };
        if !matches!(ty(paragraph), "paragraph" | "heading") || point.offset != edge {
            return None;
        }
        let neighbor = slot.checked_add_signed(if forward { 1 } else { -1 })?;
        if !matches!(ty(paragraphs.get(neighbor)?), "paragraph" | "heading") {
            return None;
        }
        let mut address = SemanticAnchor { path: point.path, byte_in_value: 0, ..caret.clone() };
        *address.path.last_mut()? = neighbor;
        let (first, last) = self.rich_subtree_text_range(&address)?;
        Some(if forward { first } else { last })
    }
}

/// Block paste uses the starting paragraph's parent. A cell's content cannot
/// become a structural replacement for a selection extending outside that cell.
pub(super) fn leaves_cell(root: &Value, from: &[usize], to: Option<&[usize]>) -> bool {
    let mut node = root;
    for (depth, &child) in from.iter().enumerate() {
        if matches!(ty(node), "tableCell" | "tableHeader" | "imageSlot")
            && !to.is_some_and(|p| p.starts_with(&from[..depth]))
        {
            return true;
        }
        node = &children(node)[child];
    }
    false
}

pub(super) struct Plan {
    paste: Paste,
    path: Vec<usize>,
    // If the start paragraph disappeared, the path points at its former gap.
    gap: bool,
}

pub(super) fn rewrite(
    first: &Value,
    from: &[usize],
    last: &Value,
    to: &[usize],
    same_root: bool,
    mut paste: Paste,
    tail: Option<Value>,
) -> Plan {
    let gap = paste.nodes.is_empty();
    let mut cut = Cut {
        head: std::mem::take(&mut paste.nodes),
        tail,
        route: Vec::new(),
        gap,
    };
    paste.nodes = cut.trim(first, Some(from), same_root.then_some(to));
    if !same_root {
        paste.nodes.extend(cut.trim(last, None, Some(to)));
    }
    cut.route.reverse();
    if let Some(slot) = cut.route.last_mut() {
        *slot += paste.index;
        paste.index = 0;
    }
    Plan {
        paste,
        path: cut.route,
        gap,
    }
}

struct Cut {
    head: Vec<Value>,
    tail: Option<Value>,
    gap: bool,
    // Built from the inside out. A pruned wrapper moves the gap up a level.
    route: Vec<usize>,
}

impl Cut {
    fn trim(&mut self, node: &Value, from: Option<&[usize]>, to: Option<&[usize]>) -> Vec<Value> {
        if from == Some(&[]) {
            return std::mem::take(&mut self.head);
        }
        if to == Some(&[]) {
            return self.tail.take().into_iter().collect();
        }
        let first = from.map(|p| p[0]);
        let last = to.map(|p| p[0]);
        let mut content = Vec::new();
        let mut seam = 0;
        for (i, child) in children(node)
            .iter()
            .enumerate()
            .skip(list_item_body_start(node))
        {
            if first.is_some_and(|a| i < a) || last.is_some_and(|b| i > b) {
                content.push(child.clone());
                continue;
            }
            let left = from.filter(|_| first == Some(i)).map(|p| &p[1..]);
            let right = to.filter(|_| last == Some(i)).map(|p| &p[1..]);
            if left.is_some() {
                seam = content.len();
            }
            let before = content.len();
            if left.is_some() || right.is_some() {
                content.extend(self.trim(child, left, right));
            }
            // A partially edited grid keeps its topology, including merged cells.
            if before == content.len() {
                match ty(node) {
                    "table" | "tableRow" => content.push(rich_copy::blank_cell(child)),
                    "imageCollection" => content.push(markdown::node("imageSlot", vec![])),
                    _ => {}
                }
            }
        }
        if content.is_empty() && (from.is_none() || to.is_none()) {
            if from.is_some() {
                self.route.clear();
            }
            return Vec::new();
        }
        // Never jump over a rule or code preview to find somewhere to type.
        // Fixed grids already supply their own placeholder cells above.
        if self.gap
            && from.is_some()
            && self.route.is_empty()
            && !matches!(ty(node), "table" | "tableRow" | "imageCollection")
            && adjacent_text(0, &content, seam).is_none()
        {
            let blank = markdown::node("paragraph", vec![]);
            content.insert(
                seam,
                match ty(node) {
                    "orderedList" | "bulletList" | "taskList" => {
                        crate::numbering::item_with_body(ty(node), vec![blank])
                    }
                    _ => blank,
                },
            );
        }
        if matches!(ty(node), "listItem" | "taskItem") && ty(&content[0]) != "paragraph" {
            content.insert(0, markdown::node("paragraph", vec![]));
            seam += 1;
        }
        if from.is_some() {
            self.route.push(seam);
        }
        let mut kept = rich_copy::shell(node);
        set_children(&mut kept, content);
        vec![kept]
    }
}

impl Plan {
    pub(super) fn commit(
        self,
        document: &mut Document,
        mut range: Range<usize>,
        bodies: &[Value],
    ) -> Result<SemanticAnchor, EditError> {
        if !self.gap {
            return document.commit_selection(range, self.paste, &self.path, bodies);
        }
        let original = range.clone();
        if self.paste.nodes.is_empty() {
            range = rich_block::deletion_range(document.source(), range);
        }
        let start = range.start;
        let edit =
            project_changes_with_annotations(document, &[(range, &self.paste.nodes)], bodies)?;
        let slot = edit
            .indices
            .first()
            .copied()
            .unwrap_or_else(|| edit.blocks.partition_point(|b| b.range.start < start));
        let visible = |&i: &usize| {
            edit.blocks[i]
                .node
                .as_ref()
                .is_some_and(|node| !matches!(ty(node), "annotationStore" | "documentPresentation"))
        };
        let edge = |i: usize, end| {
            let node = edit.blocks.get(i)?.node.as_ref()?;
            typing_edge(i, node, end)
        };
        let caret = edit
            .indices
            .first()
            .and_then(|&i| near_gap(i, edit.blocks[i].node.as_ref()?, &self.path))
            .or_else(|| edge((slot..edit.blocks.len()).find(visible)?, false))
            .or_else(|| edge((0..slot).rev().find(visible)?, true));
        let caret = match caret {
            Some(caret) => caret,
            None if edit.blocks.is_empty() => SemanticAnchor::block(0),
            None => {
                // Neither neighbor accepts typing on the document canvas.
                let mut nodes = self.paste.nodes;
                nodes.insert(0, markdown::node("paragraph", vec![]));
                return document.commit_selection(
                    original,
                    Paste {
                        nodes,
                        index: 0,
                        offset: 0,
                    },
                    &[],
                    bodies,
                );
            }
        };
        edit.commit(document)?;
        Ok(caret)
    }
}

// Code has selectable text but its editor opens separately from the canvas.
fn typing_edge(index: usize, node: &Value, end: bool) -> Option<SemanticAnchor> {
    rich_block::text_edge(index, node, end, |n| {
        matches!(ty(n), "paragraph" | "heading")
    })
}

/// Prefer the first surviving text after the cut, then the preceding text.
fn adjacent_text(index: usize, children: &[Value], slot: usize) -> Option<SemanticAnchor> {
    let adjacent = |i: usize, end| {
        let mut caret = typing_edge(index, children.get(i)?, end)?;
        caret.path.insert(0, i);
        Some(caret)
    };
    adjacent(slot, false).or_else(|| adjacent(slot.checked_sub(1)?, true))
}

fn near_gap(index: usize, root: &Value, path: &[usize]) -> Option<SemanticAnchor> {
    let (&slot, parent) = path.split_last()?;
    let mut caret = adjacent_text(index, children(node_at(root, parent)?), slot)?;
    caret.path.splice(0..0, parent.iter().copied());
    Some(caret)
}
