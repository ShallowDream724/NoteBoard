use std::{collections::BTreeMap, ops::Range};

use serde_json::Value;

use crate::rich_edit::{ProjectedEdit, ordered, project_block_move, selection_error};
use crate::{
    BlockKind, Document, EditError, SemanticAnchor, attr, children, node_at, node_at_mut,
    set_children, ty,
};

type Selection = (SemanticAnchor, SemanticAnchor);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Location {
    parent: Option<SemanticAnchor>,
    slot: usize,
}

impl Location {
    fn at(address: &SemanticAnchor) -> Self {
        let (parent, slot) = address
            .path
            .split_last()
            .map_or((None, address.block_index), |(&slot, path)| {
                (Some(address_for(address.block_index, path.to_vec())), slot)
            });
        Self { parent, slot }
    }

    fn address(&self) -> SemanticAnchor {
        match &self.parent {
            Some(parent) => child(parent, self.slot),
            None => address_for(self.slot, Vec::new()),
        }
    }

    fn next(&self) -> Self {
        Self {
            slot: self.slot + 1,
            parent: self.parent.clone(),
        }
    }

    fn within(&self, from: &Self, to: &Self) -> bool {
        let at = self.address();
        let from = from.address();
        let to = to.address();
        key(&from) <= key(&at) && key(&at) <= key(&to)
    }
}

#[derive(Clone, Debug)]
struct Run {
    first: Location,
    end: usize,
    list: bool,
    whole_list: bool,
}

impl Run {
    fn removal(&self) -> (Location, usize) {
        if self.whole_list {
            let at = Location::at(self.first.parent.as_ref().unwrap());
            let end = at.slot + 1;
            (at, end)
        } else {
            (self.first.clone(), self.end)
        }
    }
}

/// Structural addresses for a block or multi-block drag in one document revision.
#[derive(Clone, Debug)]
pub struct RichBlockMove {
    revision: u64,
    scope: Option<SemanticAnchor>,
    runs: Vec<Run>,
    first: Location,
    last: Location,
    single: bool,
    hidden_tail: usize,
    selection: Option<Selection>,
}

pub struct RichBlockMoveResult {
    pub selection: Selection,
    pub headings: Vec<(usize, usize)>,
}

impl Document {
    pub fn rich_block_move_target(&self, address: &SemanticAnchor) -> bool {
        move_scope(self, &Location::at(address)).is_some()
    }

    /// Resolve the logical blocks touched by a text selection. A nested list row
    /// participates only if the selection overlaps its own body.
    pub fn rich_move_selection(
        &self,
        a: &SemanticAnchor,
        b: &SemanticAnchor,
    ) -> Vec<SemanticAnchor> {
        let (from, to) = ordered(a, b);
        if from == to {
            return Vec::new();
        }
        let (Some(start_scope), Some(end_scope)) =
            (scope_of(self, from, true), scope_of(self, to, true))
        else {
            return Vec::new();
        };
        let scope = (start_scope == end_scope).then_some(start_scope).flatten();
        let mut result = Vec::new();
        if let Some(scope) = scope {
            visit_children(self, &scope, from, to, &mut result);
        } else {
            for index in from.block_index..=to.block_index {
                let address = address_for(index, Vec::new());
                visit_selected(self, &address, from, to, &mut result);
            }
        }
        if result.len() < 2 {
            result.clear();
        }
        result
    }

    pub fn prepare_rich_block_move(
        &self,
        blocks: &[SemanticAnchor],
        selection: Option<Selection>,
        folded_section: impl Fn(usize) -> Option<Range<usize>>,
    ) -> Option<RichBlockMove> {
        let mut expanded = Vec::new();
        let mut visible = 0;
        let mut hidden_to = 0;
        let mut hidden_tail = 0;
        for at in blocks {
            if at.block_index < hidden_to {
                continue;
            }
            visible += 1;
            hidden_tail = 0;
            expanded.push(at.clone());
            if at.path.is_empty()
                && let Some(section) = folded_section(at.block_index)
            {
                hidden_to = section.end.min(self.block_slice().len());
                for index in at.block_index + 1..hidden_to {
                    let hidden = address_for(index, Vec::new());
                    if self.rich_subtree_node(&hidden).is_some() {
                        expanded.push(hidden);
                        hidden_tail += 1;
                    }
                }
            }
        }
        let first = Location::at(expanded.first()?);
        let last = Location::at(expanded.last()?).next();
        let scope = move_scope(self, &first)?;
        let mut runs: Vec<Run> = Vec::new();
        let mut previous_end = None;
        for address in &expanded {
            let at = Location::at(address);
            if move_scope(self, &at)? != scope
                || previous_end
                    .as_ref()
                    .is_some_and(|end| key(address) < key(end))
            {
                return None;
            }
            previous_end = Some(at.next().address());
            let list = is_item(self.rich_subtree_node(address)?);
            let end = at.slot + 1;
            if let Some(run) = runs.last_mut().filter(|run| {
                list && run.list && run.first.parent == at.parent && run.end == at.slot
            }) {
                run.end = end;
            } else {
                runs.push(Run {
                    first: at,
                    end,
                    list,
                    whole_list: false,
                });
            }
        }
        for run in &mut runs {
            run.whole_list = run.list
                && run.first.slot == 0
                && run.first.parent.as_ref().is_some_and(|parent| {
                    self.rich_subtree_node(parent)
                        .is_some_and(|list| children(list).len() == run.end)
                });
        }
        Some(RichBlockMove {
            revision: self.revision(),
            scope,
            runs,
            first,
            last,
            single: visible == 1,
            hidden_tail,
            selection,
        })
    }

    pub fn move_rich_blocks(
        &mut self,
        plan: RichBlockMove,
        target: &SemanticAnchor,
        after: bool,
    ) -> Result<Option<RichBlockMoveResult>, EditError> {
        if !plan.can_drop(self, target, after) {
            return Ok(None);
        }
        let target = Location::at(target);
        let mut boundary = if after { target.next() } else { target.clone() };
        let raw_items = plan.merges_into(self, &target);
        let target_list = target
            .parent
            .as_ref()
            .filter(|parent| self.rich_subtree_node(parent).is_some_and(is_list));
        let target_ordered = target_list.is_some_and(|list| {
            self.rich_subtree_node(list)
                .is_some_and(|node| ty(node) == "orderedList")
        });
        let placement = target_list.map_or_else(|| boundary.clone(), Location::at);
        let mut previous_group = previous_ordered(self, &placement, |candidate| {
            !plan.runs.iter().any(|run| {
                let (from, end) = run.removal();
                candidate.parent == from.parent && (from.slot..end).contains(&candidate.slot)
            })
        })
        .map(|at| ordered_group(self, at));
        let mut moved = Vec::new();
        let mut headings = Vec::new();
        for run in &plan.runs {
            if run.list {
                let list = self
                    .rich_subtree_node(run.first.parent.as_ref().unwrap())
                    .ok_or_else(selection_error)?;
                let items = children(list)[run.first.slot..run.end].to_vec();
                if raw_items {
                    moved.extend(items);
                } else {
                    let mut wrapper = list.clone();
                    set_children(&mut wrapper, items);
                    set_start(
                        &mut wrapper,
                        start_of(list).saturating_add(run.first.slot as u64),
                    );
                    if !run.whole_list {
                        clear_annotation(&mut wrapper);
                    }
                    if ty(list) == "orderedList" {
                        let origin =
                            ordered_group(self, Location::at(run.first.parent.as_ref().unwrap()));
                        if !target_ordered
                            && attr(list, "numbering") == "continue"
                            && previous_group.as_ref() != Some(&origin)
                            && let Some(head) = self.rich_subtree_node(&origin.address())
                        {
                            set_mode(&mut wrapper, "");
                            set_start(&mut wrapper, start_of(head));
                        }
                        previous_group = Some(origin);
                    }
                    moved.push(wrapper);
                }
            } else {
                let node = self
                    .rich_subtree_node(&run.first.address())
                    .ok_or_else(selection_error)?;
                if run.first.parent.is_none() && ty(node) == "heading" {
                    headings.push((run.first.slot, moved.len()));
                }
                if ty(node) == "orderedList" {
                    previous_group = Some(ordered_group(self, run.first.clone()));
                }
                moved.push(node.clone());
            }
        }
        let mut edit = Roots::new(self);
        for run in plan.runs.iter().rev() {
            let (from, end) = run.removal();
            let source_list = run.first.parent.as_ref().filter(|parent| {
                run.list && !(raw_items && Some(*parent) == target.parent.as_ref())
            });
            let ordered = source_list.and_then(|parent| {
                let list = edit.current(parent)?;
                (ty(list) == "orderedList").then(|| {
                    (
                        Location::at(parent),
                        start_of(list),
                        attr(list, "numbering").to_owned(),
                    )
                })
            });
            edit.splice(&from, end, Vec::new())?;
            map_boundary(&mut boundary, &from, end);
            if let Some((wrapper, start, mode)) = ordered {
                let kept = !run.whole_list;
                let expected = kept
                    .then(|| edit.current(&wrapper.address()).map(end_of))
                    .flatten();
                edit.renumber_after(&wrapper, usize::from(kept), expected, start, &mode)?;
            }
        }
        let count = moved.len();
        let (root, start, path) = edit.insert(&boundary, &target, raw_items, moved)?;
        if path.is_none() {
            for (_, offset) in &mut headings {
                *offset += start;
            }
        } else {
            headings.clear();
        }
        let (projected, (first, last), headings) =
            edit.project_positions(root, start, path, count - plan.hidden_tail, headings)?;
        projected.commit(self)?;
        let caret = |at: &SemanticAnchor, end| {
            self.rich_subtree_text_range(at)
                .map(|(first, last)| if end { last } else { first })
                .unwrap_or_else(|| at.clone())
        };
        let first = caret(&first, false);
        let last = if plan.single {
            first.clone()
        } else {
            caret(&last, true)
        };
        let selection = if plan
            .selection
            .as_ref()
            .is_some_and(|(a, b)| key(a) > key(b))
        {
            (last, first)
        } else {
            (first, last)
        };
        Ok(Some(RichBlockMoveResult {
            selection,
            headings,
        }))
    }
}

impl RichBlockMove {
    pub fn is_current(&self, document: &Document) -> bool {
        self.revision == document.revision()
    }

    pub fn before_selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    pub fn scope(&self) -> Option<&SemanticAnchor> {
        self.scope.as_ref()
    }

    pub fn target_in_scope(&self, document: &Document, target: &SemanticAnchor) -> bool {
        move_scope(document, &Location::at(target)).is_some_and(|scope| scope == self.scope)
    }

    pub fn over_source(&self, target: &SemanticAnchor, after: bool) -> bool {
        let target = Location::at(target);
        if self.single {
            let target = target.address();
            return key(&self.first.address()) <= key(&target)
                && key(&target) < key(&self.last.address());
        }
        let boundary = if after { target.next() } else { target };
        boundary.within(&self.first, &self.last)
    }

    pub fn can_drop(&self, document: &Document, target: &SemanticAnchor, after: bool) -> bool {
        if !self.is_current(document) || !self.target_in_scope(document, target) {
            return false;
        }
        let target = Location::at(target);
        let boundary = if after { target.next() } else { target.clone() };
        if boundary.within(&self.first, &self.last) {
            return false;
        }
        if self.runs.iter().any(|run| {
            let (from, end) = run.removal();
            boundary.within(
                &from,
                &Location {
                    slot: end,
                    parent: from.parent.clone(),
                },
            )
        }) {
            return false;
        }
        if let Some(parent) = &target.parent
            && document.rich_subtree_node(parent).is_some_and(is_list)
            && !self.merges_into(document, &target)
        {
            return Location::at(parent)
                .parent
                .as_ref()
                .is_none_or(|container| {
                    document
                        .rich_subtree_node(container)
                        .is_some_and(|node| ty(node) == "disclosure" || is_item(node))
                });
        }
        true
    }

    fn merges_into(&self, document: &Document, target: &Location) -> bool {
        let [run] = self.runs.as_slice() else {
            return false;
        };
        if !run.list {
            return false;
        }
        if run.first.parent == target.parent {
            return true;
        }
        let Some(from) = run
            .first
            .parent
            .as_ref()
            .and_then(|at| document.rich_subtree_node(at))
        else {
            return false;
        };
        let Some(to) = target
            .parent
            .as_ref()
            .and_then(|at| document.rich_subtree_node(at))
        else {
            return false;
        };
        self.single
            && is_list(to)
            && (ty(from) == "taskList") == (ty(to) == "taskList")
            && !(run.whole_list && !attr(from, "annotationId").is_empty())
    }
}

pub(super) struct Roots<'a> {
    document: &'a Document,
    changes: BTreeMap<usize, Vec<Value>>,
    insertion: Option<(usize, Vec<Value>)>,
}

impl<'a> Roots<'a> {
    pub(super) fn new(document: &'a Document) -> Self {
        Self { document, changes: BTreeMap::new(), insertion: None }
    }

    fn current(&self, at: &SemanticAnchor) -> Option<&Value> {
        let root = match self.changes.get(&at.block_index) {
            Some(nodes) => nodes.first()?,
            None => self
                .document
                .block_slice()
                .get(at.block_index)?
                .node
                .as_ref()?,
        };
        node_at(root, &at.path)
    }

    fn root(&mut self, index: usize) -> Result<&mut Vec<Value>, EditError> {
        if !self.changes.contains_key(&index) {
            let node = self
                .document
                .rich_subtree_node(&address_for(index, Vec::new()))
                .ok_or_else(selection_error)?;
            self.changes.insert(index, vec![node.clone()]);
        }
        Ok(self.changes.get_mut(&index).unwrap())
    }

    pub(super) fn node(&mut self, at: &SemanticAnchor) -> Result<&mut Value, EditError> {
        let root = self
            .root(at.block_index)?
            .first_mut()
            .ok_or_else(selection_error)?;
        node_at_mut(root, &at.path).ok_or_else(selection_error)
    }

    /// Top-level keys stay in original coordinates until projection. Only
    /// paths inside a modified root need to follow a removed sibling.
    pub(super) fn remove(
        &mut self,
        at: &SemanticAnchor,
        target: &mut SemanticAnchor,
    ) -> Result<(), EditError> {
        let from = Location::at(at);
        let mut destination = Location::at(target);
        self.splice(&from, from.slot + 1, Vec::new())?;
        map_boundary(&mut destination, &from, from.slot + 1);
        *target = destination.address();
        Ok(())
    }

    pub(super) fn insert_blocks(
        &mut self,
        at: &SemanticAnchor,
        after: bool,
        nodes: Vec<Value>,
    ) -> Result<(ProjectedEdit, SemanticAnchor), EditError> {
        let target = Location::at(at);
        let boundary = if after { target.next() } else { target.clone() };
        let (root, slot, parent) = self.insert(&boundary, &target, false, nodes)?;
        let (edit, offset) = self.project(root)?;
        let address = match parent {
            Some(path) => child(&address_for(edit.indices[offset], path), slot),
            None => address_for(edit.indices[offset + slot], Vec::new()),
        };
        Ok((edit, address))
    }

    fn splice(&mut self, at: &Location, end: usize, nodes: Vec<Value>) -> Result<(), EditError> {
        if let Some(parent) = &at.parent {
            let parent = self.node(parent)?;
            let mut content = children(parent).to_vec();
            content.splice(at.slot..end, nodes);
            set_children(parent, content);
        } else {
            debug_assert_eq!(end, at.slot + 1);
            self.changes.insert(at.slot, nodes);
        }
        Ok(())
    }

    fn insert(
        &mut self,
        boundary: &Location,
        original_target: &Location,
        raw_items: bool,
        moved: Vec<Value>,
    ) -> Result<(usize, usize, Option<Vec<usize>>), EditError> {
        if let Some(parent) = &boundary.parent {
            let container = self.node(parent)?;
            let ordered = (ty(container) == "orderedList")
                .then(|| (start_of(container), attr(container, "numbering").to_owned()));
            if is_list(container) && !raw_items {
                let slot = boundary.slot;
                let fragments = split_list(container, slot, moved);
                let prefix = usize::from(slot > 0);
                let wrapper = Location::at(parent);
                let coordinates = match &wrapper.parent {
                    Some(at) => (at.block_index, wrapper.slot + prefix, Some(at.path.clone())),
                    None => (wrapper.slot, prefix, None),
                };
                let expected = fragments
                    .iter()
                    .rev()
                    .find(|node| ty(node) == "orderedList")
                    .map(end_of);
                let count = fragments.len();
                self.splice(&wrapper, wrapper.slot + 1, fragments)?;
                if let Some((start, mode)) = ordered {
                    self.renumber_after(&wrapper, count, expected, start, &mode)?;
                }
                return Ok(coordinates);
            }
            self.splice(boundary, boundary.slot, moved)?;
            if let Some((start, mode)) = ordered {
                let expected = self.current(parent).map(end_of);
                self.renumber_after(&Location::at(parent), 1, expected, start, &mode)?;
            }
            return Ok((parent.block_index, boundary.slot, Some(parent.path.clone())));
        }
        let index = original_target.slot;
        let offset = boundary.slot - index;
        if let Some(root) = self.changes.get_mut(&index) {
            root.splice(offset..offset, moved);
            return Ok((index, offset, None));
        }
        let range = self.document.block_slice()[index].edit_range();
        self.insertion = Some((if offset == 0 { range.start } else { range.end }, moved));
        Ok((index, 0, None))
    }

    fn renumber_after(
        &mut self,
        wrapper: &Location,
        replacements: usize,
        mut expected: Option<u64>,
        start: u64,
        mode: &str,
    ) -> Result<(), EditError> {
        let sibling = |slot| Location {
            parent: wrapper.parent.clone(),
            slot,
        };
        let (first, last) = match &wrapper.parent {
            Some(parent) => (
                wrapper.slot + replacements,
                children(self.current(parent).ok_or_else(selection_error)?).len(),
            ),
            None => (wrapper.slot + 1, self.document.block_slice().len()),
        };
        let mut reset = expected.is_none() && mode != "continue";
        if expected.is_none() && !reset {
            expected = (0..wrapper.slot)
                .rev()
                .filter_map(|slot| self.current(&sibling(slot).address()))
                .find(|node| ty(node) == "orderedList")
                .map(end_of);
            reset = expected.is_none();
        }
        for slot in first..last {
            let at = sibling(slot);
            let Some(list) = self
                .current(&at.address())
                .filter(|node| ty(node) == "orderedList")
            else {
                continue;
            };
            if attr(list, "numbering") != "continue" {
                break;
            }
            let mut next = list.clone();
            if reset {
                set_mode(&mut next, if mode == "continue" { "" } else { mode });
                set_start(&mut next, start);
                reset = false;
            } else if let Some(value) = expected {
                set_start(&mut next, value);
            }
            expected = Some(end_of(&next));
            if &next != list {
                self.splice(&at, slot + 1, vec![next])?;
            }
        }
        Ok(())
    }

    fn deleted_list_boundaries(&self) -> Vec<usize> {
        let mut boundaries = Vec::new();
        let blocks = self.document.block_slice();
        for (&index, nodes) in &self.changes {
            if !nodes.is_empty()
                || index == 0
                || self.changes.get(&(index - 1)).is_some_and(Vec::is_empty)
            {
                continue;
            }
            let mut right = index + 1;
            while self.changes.get(&right).is_some_and(Vec::is_empty) {
                right += 1;
            }
            let left = index - 1;
            let node = |index: usize| blocks.get(index)?.node.as_ref();
            if node(left).is_some_and(is_list) && node(right).is_some_and(is_list) {
                boundaries.push(blocks[index].edit_range().start);
            }
        }
        boundaries
    }

    pub(super) fn project(&self, root: usize) -> Result<(ProjectedEdit, usize), EditError> {
        let edit = {
            let blocks = self.document.block_slice();
            let mut changes: Vec<_> = self
                .changes
                .iter()
                .map(|(&index, nodes)| (blocks[index].edit_range(), nodes.as_slice()))
                .collect();
            if let Some((byte, nodes)) = &self.insertion {
                let index = changes.partition_point(|(range, _)| range.start < *byte);
                changes.insert(index, (*byte..*byte, nodes));
            }
            project_block_move(self.document, &changes, &self.deleted_list_boundaries())?
        };
        let offset = self
            .changes
            .range(..root)
            .map(|(_, nodes)| nodes.len())
            .sum::<usize>();
        Ok((edit, offset))
    }

    fn project_positions(
        self,
        root: usize,
        start: usize,
        path: Option<Vec<usize>>,
        count: usize,
        mut headings: Vec<(usize, usize)>,
    ) -> Result<(ProjectedEdit, Selection, Vec<(usize, usize)>), EditError> {
        let (edit, offset) = self.project(root)?;
        let address = |slot| match &path {
            Some(path) => child(&address_for(edit.indices[offset], path.clone()), slot),
            None => address_for(edit.indices[offset + slot], Vec::new()),
        };
        let result = (address(start), address(start + count - 1));
        for (_, index) in &mut headings {
            *index = edit.indices[offset + *index];
        }
        let original =
            self.document
                .block_slice()
                .iter()
                .enumerate()
                .filter_map(|(index, block)| {
                    (matches!(block.kind, BlockKind::Heading(_))
                        && !self.changes.contains_key(&index))
                    .then_some(index)
                });
        let mut changed = edit.indices.iter().copied().peekable();
        let updated = edit.blocks.iter().enumerate().filter_map(|(index, block)| {
            let rewritten = changed.next_if_eq(&index).is_some();
            (matches!(block.kind, BlockKind::Heading(_)) && !rewritten).then_some(index)
        });
        headings.extend(original.zip(updated));
        Ok((edit, result, headings))
    }
}

fn map_boundary(boundary: &mut Location, from: &Location, end: usize) {
    let Some(parent) = &from.parent else { return };
    if boundary.parent == from.parent && boundary.slot >= end {
        boundary.slot -= end - from.slot;
    } else if let Some(at) = &mut boundary.parent
        && at.block_index == parent.block_index
        && let Some(slot) = at
            .path
            .strip_prefix(parent.path.as_slice())
            .and_then(|p| p.first())
        && *slot >= end
    {
        at.path[parent.path.len()] -= end - from.slot;
    }
}

fn split_list(list: &Value, slot: usize, mut moved: Vec<Value>) -> Vec<Value> {
    let mut result = Vec::new();
    if slot > 0 {
        let mut prefix = list.clone();
        set_children(&mut prefix, children(list)[..slot].to_vec());
        result.push(prefix);
    }
    let mut inserted = 0;
    if ty(list) == "orderedList" {
        for node in &mut moved {
            if ty(node) == "orderedList" {
                set_start(
                    node,
                    start_of(list).saturating_add((slot + inserted) as u64),
                );
                let mode = if slot + inserted > 0 {
                    "continue"
                } else {
                    attr(list, "numbering")
                };
                set_mode(node, mode);
                inserted += children(node).len();
            }
        }
    }
    result.extend(moved);
    if slot < children(list).len() {
        let mut suffix = list.clone();
        set_children(&mut suffix, children(list)[slot..].to_vec());
        if slot + inserted > 0 {
            if ty(list) == "orderedList" {
                set_start(
                    &mut suffix,
                    start_of(list).saturating_add((slot + inserted) as u64),
                );
                suffix["attrs"]["numbering"] = "continue".into();
            }
            clear_annotation(&mut suffix);
        }
        result.push(suffix);
    }
    result
}

fn start_of(list: &Value) -> u64 {
    list["attrs"]["start"]
        .as_u64()
        .filter(|&start| start > 0)
        .unwrap_or(1)
}

fn end_of(list: &Value) -> u64 {
    start_of(list).saturating_add(children(list).len() as u64)
}

fn set_mode(list: &mut Value, mode: &str) {
    if mode.is_empty() {
        if let Some(attrs) = list.get_mut("attrs").and_then(Value::as_object_mut) {
            attrs.remove("numbering");
        }
    } else {
        list["attrs"]["numbering"] = mode.into();
    }
}

fn set_start(list: &mut Value, start: u64) {
    if ty(list) == "orderedList" && (start != 1 || list["attrs"].get("start").is_some()) {
        list["attrs"]["start"] = start.into();
    }
}

fn clear_annotation(node: &mut Value) {
    if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("annotationId");
    }
}

fn is_list(node: &Value) -> bool {
    matches!(ty(node), "orderedList" | "bulletList" | "taskList")
}

fn is_item(node: &Value) -> bool {
    matches!(ty(node), "listItem" | "taskItem")
}

fn previous_ordered(
    document: &Document,
    before: &Location,
    retained: impl Fn(&Location) -> bool,
) -> Option<Location> {
    (0..before.slot)
        .rev()
        .map(|slot| Location {
            parent: before.parent.clone(),
            slot,
        })
        .find(|at| {
            document
                .rich_subtree_node(&at.address())
                .is_some_and(|node| ty(node) == "orderedList")
                && retained(at)
        })
}

fn ordered_group(document: &Document, mut at: Location) -> Location {
    while document
        .rich_subtree_node(&at.address())
        .is_some_and(|node| attr(node, "numbering") == "continue")
        && let Some(previous) = previous_ordered(document, &at, |_| true)
    {
        at = previous;
    }
    at
}

fn move_scope(document: &Document, at: &Location) -> Option<Option<SemanticAnchor>> {
    let node = document.rich_subtree_node(&at.address())?;
    if let Some(parent) = &at.parent {
        let container = document.rich_subtree_node(parent)?;
        if ty(node) == "disclosure"
            || !(ty(container) == "disclosure" || is_list(container) && is_item(node))
        {
            return None;
        }
        scope_of(document, parent, false)
    } else {
        Some(None)
    }
}

fn scope_of(
    document: &Document,
    at: &SemanticAnchor,
    text: bool,
) -> Option<Option<SemanticAnchor>> {
    let mut scope = None;
    let mut address = address_for(at.block_index, Vec::new());
    for depth in 0..=at.path.len() {
        let Some(node) = document.rich_subtree_node(&address) else {
            break;
        };
        if ty(node) == "disclosure" {
            if scope.is_some() {
                return None;
            }
            scope = Some(address.clone());
        } else if !text && !is_list(node) && !is_item(node) {
            return None;
        }
        if let Some(&slot) = at.path.get(depth) {
            address.path.push(slot);
        }
    }
    Some(scope)
}

fn visit_children(
    document: &Document,
    parent: &SemanticAnchor,
    from: &SemanticAnchor,
    to: &SemanticAnchor,
    result: &mut Vec<SemanticAnchor>,
) {
    if let Some(node) = document.rich_subtree_node(parent) {
        for slot in 0..children(node).len() {
            visit_selected(document, &child(parent, slot), from, to, result);
        }
    }
}

fn visit_selected(
    document: &Document,
    at: &SemanticAnchor,
    from: &SemanticAnchor,
    to: &SemanticAnchor,
    result: &mut Vec<SemanticAnchor>,
) {
    let location = Location::at(at);
    if key(to) < key(at)
        || key(from) >= key(&location.next().address())
        || move_scope(document, &location).is_none()
    {
        return;
    }
    let Some(node) = document.rich_subtree_node(at) else {
        return;
    };
    if is_list(node) {
        visit_children(document, at, from, to, result);
    } else if is_item(node) {
        let mut own_body = false;
        for (slot, block) in children(node).iter().enumerate() {
            if !is_list(block) && overlaps(document, &child(at, slot), from, to) {
                own_body = true;
                break;
            }
        }
        if own_body {
            result.push(at.clone());
        } else {
            for (slot, block) in children(node).iter().enumerate() {
                if is_list(block) {
                    visit_children(document, &child(at, slot), from, to, result);
                }
            }
        }
    } else if overlaps(document, at, from, to) {
        result.push(at.clone());
    }
}

fn overlaps(
    document: &Document,
    at: &SemanticAnchor,
    from: &SemanticAnchor,
    to: &SemanticAnchor,
) -> bool {
    if let Some((first, last)) = document.rich_subtree_text_range(at) {
        key(to) > key(&first)
            && if first == last {
                key(from) <= key(&last)
            } else {
                key(from) < key(&last)
            }
    } else {
        key(to) > key(at) && key(from) < key(&Location::at(at).next().address())
    }
}

fn address_for(index: usize, path: Vec<usize>) -> SemanticAnchor {
    SemanticAnchor {
        block_index: index,
        path,
        byte_in_value: 0,
    }
}

fn child(parent: &SemanticAnchor, slot: usize) -> SemanticAnchor {
    let mut at = parent.clone();
    at.path.push(slot);
    at
}

fn key(at: &SemanticAnchor) -> (usize, &[usize], usize) {
    (at.block_index, &at.path, at.byte_in_value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn at(index: usize, path: &[usize]) -> SemanticAnchor {
        address_for(index, path.to_vec())
    }

    fn node<'a>(document: &'a Document, index: usize, path: &[usize]) -> &'a Value {
        document.rich_subtree_node(&at(index, path)).unwrap()
    }

    #[test]
    fn moving_a_paragraph_into_a_numbered_list_partitions_its_numbering() {
        let source = "移动\n\n5. 五\n6. 六\n7. 七";
        let mut document = Document::open(Format::Markdown, source);
        let plan = document
            .prepare_rich_block_move(&[at(0, &[])], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(1, &[1]), false)
            .unwrap()
            .unwrap();
        assert_eq!(node(&document, 0, &[])["attrs"]["start"], 5);
        assert_eq!(document.block_slice()[1].text, "移动");
        assert_eq!(node(&document, 2, &[])["attrs"]["start"], 6);
        assert_eq!(node(&document, 2, &[])["attrs"]["numbering"], "continue");
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn moving_an_item_updates_already_continued_numbering_in_its_original_group() {
        let continuation = crate::authored_block(&serde_json::json!({
            "type": "orderedList",
            "attrs": {"start": 6, "numbering": "continue"},
            "content": [{"type": "listItem", "content": [{"type": "paragraph",
                "content": [{"type": "text", "text": "接续"}]}]}]
        }));
        let source = format!("4. 四\n5. 五\n\n间隔\n\n{continuation}\n\n末尾");
        let mut document = Document::open(Format::Markdown, &source);
        let plan = document
            .prepare_rich_block_move(&[at(0, &[0])], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(3, &[]), true)
            .unwrap()
            .unwrap();
        assert_eq!(node(&document, 2, &[])["attrs"]["start"], 5);
        assert_eq!(node(&document, 2, &[])["attrs"]["numbering"], "continue");
        assert_eq!(node(&document, 4, &[])["attrs"]["start"], 4);
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn an_ordered_fragment_leaving_its_group_restarts_at_the_original_group_start() {
        let continuation = crate::authored_block(&serde_json::json!({
            "type": "orderedList",
            "attrs": {"start": 6, "numbering": "continue"},
            "content": [
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "续一"}]}]},
                {"type": "listItem", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "续二"}]}]}
            ]
        }));
        let source =
            format!("4. 四\n5. 五\n\n间隔\n\n{continuation}\n\n第二组\n\n12. 十二\n\n末尾");
        let mut document = Document::open(Format::Markdown, &source);
        let plan = document
            .prepare_rich_block_move(&[at(2, &[0])], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(5, &[]), true)
            .unwrap()
            .unwrap();
        assert_eq!(node(&document, 2, &[])["attrs"]["numbering"], "continue");
        let moved = node(&document, 6, &[]);
        assert_eq!(moved["attrs"]["start"], 4);
        assert!(moved["attrs"]["numbering"].is_null());
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn a_reversed_selection_moves_complete_rows_across_lists() {
        let source = "2. 张三\n3. 李四\n4. 王五\n\n分隔\n\n9. 九\n10. 十";
        let mut document = Document::open(Format::Markdown, source);
        let (mut a, _) = document.rich_subtree_text_range(&at(0, &[1])).unwrap();
        let (_, mut b) = document.rich_subtree_text_range(&at(0, &[2])).unwrap();
        a.byte_in_value = "李".len();
        b.byte_in_value = "王".len();
        let selection = document.rich_move_selection(&b, &a);
        assert_eq!(selection, [at(0, &[1]), at(0, &[2])]);
        let plan = document
            .prepare_rich_block_move(&selection, Some((b, a)), |_| None)
            .unwrap();
        let moved = document
            .move_rich_blocks(plan, &at(2, &[1]), false)
            .unwrap()
            .unwrap();
        assert_eq!(node(&document, 2, &[])["attrs"]["start"], 9);
        assert_eq!(node(&document, 3, &[])["attrs"]["start"], 10);
        assert_eq!(node(&document, 4, &[])["attrs"]["start"], 12);
        assert_eq!(children(node(&document, 3, &[])).len(), 2);
        let (from, to) = moved.selection;
        assert!(key(&from) > key(&to));
        let full = document.rich_block_text_range(3).unwrap();
        assert_eq!((to, from), full);
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn disclosure_moves_are_local_and_preserve_nested_tasks() {
        let source = "外部\n\n::: fold title=\"详情\"\n- [x] 完成\n\n隔开\n\n- [ ] 未完成\n:::\n";
        let mut document = Document::open(Format::Markdown, source);
        let plan = document
            .prepare_rich_block_move(&[at(1, &[0, 0])], None, |_| None)
            .unwrap();
        assert!(!plan.can_drop(&document, &at(0, &[]), false));
        document
            .move_rich_blocks(plan, &at(1, &[2, 0]), true)
            .unwrap()
            .unwrap();
        assert_eq!(ty(node(&document, 1, &[0])), "paragraph");
        let tasks = node(&document, 1, &[1]);
        assert_eq!(children(tasks)[0]["attrs"]["checked"], false);
        assert_eq!(children(tasks)[1]["attrs"]["checked"], true);
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn annotated_single_item_keeps_its_wrapper_when_the_target_list_is_compatible() {
        let source = "- [x] 移动\n\n::: explain\n保留整个列表的说明\n:::\n\n间隔\n\n- [ ] 待办一\n- [x] 待办二";
        let mut document = Document::open(Format::Markdown, source);
        let origin = at(1, &[]);
        let annotation = node(&document, 1, &[])["attrs"]["annotationId"].clone();
        assert!(annotation.is_string());
        let plan = document
            .prepare_rich_block_move(&[child(&origin, 0)], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(3, &[1]), false)
            .unwrap()
            .unwrap();
        let moved = node(&document, 3, &[]);
        assert_eq!(moved["attrs"]["annotationId"], annotation);
        assert_eq!(children(moved)[0]["attrs"]["checked"], true);
        assert_eq!(
            children(document.block_slice()[0].node.as_ref().unwrap()).len(),
            1
        );
        assert_eq!(
            children(node(&document, 2, &[]))[0]["attrs"]["checked"],
            false
        );
        assert_eq!(
            children(node(&document, 4, &[]))[0]["attrs"]["checked"],
            true
        );
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn a_disclosure_inside_a_list_has_its_own_block_move_scope() {
        fn paragraph(text: &str) -> Value {
            crate::markdown::node("paragraph", vec![crate::markdown::text(text)])
        }
        let disclosure = crate::markdown::node(
            "disclosure",
            vec![
                paragraph("甲"),
                crate::markdown::node("disclosure", vec![paragraph("嵌套")]),
                paragraph("乙"),
                paragraph("丙"),
            ],
        );
        let list = crate::markdown::node(
            "bulletList",
            vec![crate::markdown::node(
                "listItem",
                vec![paragraph("列表"), disclosure],
            )],
        );
        let source = crate::authored_block(&list);
        let mut document = Document::open(Format::Markdown, &source);
        let plan = document
            .prepare_rich_block_move(&[at(0, &[0, 1, 0])], None, |_| None)
            .unwrap();
        assert!(!plan.can_drop(&document, &at(0, &[0]), false));
        assert!(!plan.can_drop(&document, &at(0, &[0, 1, 1, 0]), false));
        let from = document
            .rich_subtree_text_range(&at(0, &[0, 1, 0]))
            .unwrap()
            .0;
        let to = document
            .rich_subtree_text_range(&at(0, &[0, 1, 2]))
            .unwrap()
            .1;
        let selected = document.rich_move_selection(&from, &to);
        assert_eq!(selected, [at(0, &[0, 1, 0]), at(0, &[0, 1, 2])]);
        assert!(
            document
                .prepare_rich_block_move(&selected, Some((from, to)), |_| None)
                .is_some()
        );
        assert!(plan.can_drop(&document, &at(0, &[0, 1, 3]), true));
        document
            .move_rich_blocks(plan, &at(0, &[0, 1, 3]), true)
            .unwrap()
            .unwrap();
        assert_eq!(children(node(&document, 0, &[0, 1, 3]))[0]["text"], "甲");
    }

    #[test]
    fn folded_root_moves_with_its_body_and_tracks_both_headings() {
        let source = "# 折叠\n\n隐藏\n\n## 子标题\n\n子标题内容\n\n# 另一个标题\n\n尾段";
        let mut document = Document::open(Format::Markdown, source);
        let plan = document
            .prepare_rich_block_move(&[at(0, &[])], None, |index| (index == 0).then_some(0..4))
            .unwrap();
        assert!(!plan.can_drop(&document, &at(2, &[]), true));
        let moved = document
            .move_rich_blocks(plan, &at(5, &[]), true)
            .unwrap()
            .unwrap();
        let caret = document.rich_block_text_range(2).unwrap().0;
        assert_eq!(moved.selection, (caret.clone(), caret));
        assert_eq!(moved.headings, [(0, 2), (2, 4), (4, 0)]);
        assert_eq!(document.block_slice()[3].text, "隐藏");
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }

    #[test]
    fn moving_between_annotated_blocks_keeps_original_bytes_and_one_history_step() {
        let left = "*保留前段*  \\note{甲}{**前段说明**}\r\n\r\n::: explain\r\n整段说明\r\n:::";
        let right = "_保留后段_  \\note{乙}{*后段说明*}";
        let source = format!("待移动\r\n\r\n{left}\r\n\r\n{right}");
        let mut document = Document::open(Format::Markdown, &source);
        let source_index = document.semantic_anchor_at(0).unwrap().block_index;
        let destination = document
            .semantic_anchor_at(source.find(right).unwrap())
            .unwrap()
            .block_index;
        let plan = document
            .prepare_rich_block_move(&[at(source_index, &[])], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(destination, &[]), false)
            .unwrap()
            .unwrap();
        assert!(
            document
                .source()
                .contains(&format!("{left}\r\n\r\n待移动\r\n\r\n{right}"))
        );
        let updated = document.source().to_owned();
        assert!(document.undo());
        assert_eq!(document.source(), source);
        assert!(!document.undo());
        assert!(document.redo());
        assert_eq!(document.source(), updated);
        assert!(!document.redo());
    }

    #[test]
    fn removing_the_block_between_lists_keeps_both_authored_lists_separate() {
        let left = "-   *左列表*";
        let right = "-   _右列表_";
        let source = format!("{left}\n\n待移动\n\n{right}\n\n目的段");
        let mut document = Document::open(Format::Markdown, &source);
        let plan = document
            .prepare_rich_block_move(&[at(1, &[])], None, |_| None)
            .unwrap();
        document
            .move_rich_blocks(plan, &at(3, &[]), true)
            .unwrap()
            .unwrap();
        assert!(document.source().contains(left) && document.source().contains(right));
        assert_eq!(ty(node(&document, 0, &[])), "bulletList");
        assert_eq!(ty(node(&document, 1, &[])), "bulletList");
        assert_eq!(document.block_slice()[3].text, "待移动");
    }
}
