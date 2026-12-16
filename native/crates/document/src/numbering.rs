use crate::{
    Block, Document, EditError, SemanticAnchor, attr, children, markdown, node_at, node_at_mut,
    rich_edit::project_changes, set_children, ty, visible,
};
use serde_json::Value;
use std::collections::BTreeMap;

/// TipTap requires a paragraph before a heading in a list item. CommonMark's
/// "1. ## Heading" uses the same representation. Its empty prefix is structural.
pub fn list_item_body_start(item: &Value) -> usize {
    usize::from(
        matches!(ty(item), "listItem" | "taskItem")
            && matches!(children(item), [first, second, ..]
            if ty(first) == "paragraph" && children(first).is_empty()
            && first.get("attrs").is_none() && ty(second) == "heading"),
    )
}

pub(crate) fn item_with_body(kind: &str, mut body: Vec<Value>) -> Value {
    if body.first().is_none_or(|node| ty(node) != "paragraph") {
        body.insert(0, markdown::node("paragraph", vec![]));
    }
    let mut row = markdown::node("listItem", body);
    adapt_list_item(&mut row, kind);
    row
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum NumberingStyle {
    #[default]
    Decimal,
    Circle,
    Box,
    Chinese,
    Paren,
    UpperRoman,
    LowerRoman,
    UpperAlpha,
    LowerAlpha,
}

impl NumberingStyle {
    /// Resolve explicit or inherited markers at the current ordered-list depth.
    pub fn for_level(value: &str, level: usize) -> Self {
        match value {
            "" if level >= 3 => Self::LowerRoman,
            "" if level == 2 => Self::UpperAlpha,
            value => Self::from_attr(value),
        }
    }

    pub fn from_attr(value: &str) -> Self {
        match value {
            "circle" => Self::Circle,
            "box" => Self::Box,
            "chinese" => Self::Chinese,
            "paren" => Self::Paren,
            "upper-roman" => Self::UpperRoman,
            "lower-roman" => Self::LowerRoman,
            "upper-alpha" => Self::UpperAlpha,
            "lower-alpha" => Self::LowerAlpha,
            _ => Self::Decimal,
        }
    }

    pub fn as_attr(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::Circle => "circle",
            Self::Box => "box",
            Self::Chinese => "chinese",
            Self::Paren => "paren",
            Self::UpperRoman => "upper-roman",
            Self::LowerRoman => "lower-roman",
            Self::UpperAlpha => "upper-alpha",
            Self::LowerAlpha => "lower-alpha",
        }
    }

    pub fn format(self, value: u64) -> String {
        match self {
            Self::Circle | Self::Box => value.to_string(),
            Self::Paren => format!("({value})"),
            Self::Chinese => format!("{}、", chinese(value)),
            Self::UpperRoman | Self::LowerRoman if (1..4000).contains(&value) => {
                let text = roman(value);
                format!(
                    "{}.",
                    if self == Self::UpperRoman {
                        text.to_ascii_uppercase()
                    } else {
                        text
                    }
                )
            }
            Self::UpperAlpha | Self::LowerAlpha if value > 0 => {
                let mut remaining = value;
                let mut digits = Vec::new();
                let base = if self == Self::UpperAlpha { b'A' } else { b'a' };
                while remaining > 0 {
                    remaining -= 1;
                    digits.push(char::from(base + (remaining % 26) as u8));
                    remaining /= 26;
                }
                digits.reverse();
                digits.push('.');
                digits.into_iter().collect()
            }
            _ => format!("{value}."),
        }
    }
}

fn roman(mut value: u64) -> String {
    let mut result = String::new();
    for (amount, symbol) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ] {
        while value >= amount {
            value -= amount;
            result.push_str(symbol);
        }
    }
    result
}

fn chinese(value: u64) -> String {
    if !(1..=9999).contains(&value) {
        return value.to_string();
    }
    const DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let mut result = String::new();
    let mut zero = false;
    for (divisor, suffix) in [(1000, "千"), (100, "百"), (10, "十"), (1, "")] {
        let digit = (value / divisor % 10) as usize;
        if digit == 0 {
            zero |= !result.is_empty();
            continue;
        }
        if zero {
            result.push(DIGITS[0]);
        }
        if digit != 1 || divisor != 10 || !result.is_empty() {
            result.push(DIGITS[digit]);
        }
        result.push_str(suffix);
        zero = false;
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberingEdit {
    Toggle,
    Continue,
    Restart(u64),
    Style(NumberingStyle),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberingContext {
    pub start: u64,
    pub next: Option<u64>,
    pub style: NumberingStyle,
    pub previous_style: NumberingStyle,
    pub previous_text: String,
    pub current_text: String,
}

/// Number labels affected by a pending restart. A restart touches one sibling
/// scope, and only the continuing ordered lists after that item.
pub struct NumberingPreview {
    parent: Option<(usize, Vec<usize>)>,
    runs: Vec<(usize, usize, u64)>,
}

impl NumberingPreview {
    pub fn run(&self, block: usize, path: &[usize]) -> Option<(usize, u64)> {
        let slot = match &self.parent {
            None if path.is_empty() => block,
            Some((owner, parent)) if block == *owner => {
                let (&last, rest) = path.split_last()?;
                if rest != parent {
                    return None;
                }
                last
            }
            _ => return None,
        };
        let index = self
            .runs
            .binary_search_by_key(&slot, |entry| entry.0)
            .ok()?;
        let (_, first, number) = self.runs[index];
        Some((first, number))
    }
}

fn numbering_error() -> EditError {
    EditError("此选区无法进行编号操作。".into())
}

struct Target {
    block: usize,
    path: Vec<usize>,
    item: usize,
    level: usize,
}

impl Target {
    fn read(document: &Document, anchor: &SemanticAnchor, only_ordered: bool) -> Option<Self> {
        let root = document
            .block_slice()
            .get(anchor.block_index)?
            .node
            .as_ref()?;
        let mut result = None;
        let mut level = 0;
        for depth in 0..=anchor.path.len() {
            let path = &anchor.path[..depth];
            let n = node_at(root, path)?;
            if ty(n) == "orderedList" {
                level += 1;
            }
            if !children(n).is_empty() && matches!(ty(n), "orderedList" | "bulletList" | "taskList")
            {
                if only_ordered && !ordered(n) {
                    result = None;
                    continue;
                }
                let item = anchor.path.get(depth).copied().unwrap_or(0);
                if item < children(n).len() {
                    result = Some(Self {
                        block: anchor.block_index,
                        path: path.to_vec(),
                        item,
                        level,
                    });
                }
            }
        }
        result
    }
}

struct Scope<'a> {
    document: &'a Document,
    block: usize,
    parent: Vec<usize>,
    nested: Option<&'a [Value]>,
    slot: usize,
}

impl<'a> Scope<'a> {
    fn new(document: &'a Document, block: usize, path: &[usize]) -> Option<Self> {
        if let Some((&slot, parent)) = path.split_last() {
            let root = document.block_slice().get(block)?.node.as_ref()?;
            let nested = Some(children(node_at(root, parent)?));
            return Some(Self {
                document,
                block,
                nested,
                parent: parent.to_vec(),
                slot,
            });
        }
        Some(Self {
            document,
            block,
            nested: None,
            parent: vec![],
            slot: block,
        })
    }

    fn len(&self) -> usize {
        self.nested
            .map_or_else(|| self.document.block_slice().len(), <[Value]>::len)
    }

    fn at(&self, index: usize) -> Option<&'a Value> {
        if let Some(nested) = self.nested {
            nested.get(index)
        } else {
            self.document.block_slice().get(index)?.node.as_ref()
        }
    }

    fn previous(&self, index: usize) -> Option<(usize, &'a Value)> {
        (0..index)
            .rev()
            .find_map(|index| self.at(index).filter(|n| ordered(n)).map(|n| (index, n)))
    }

    fn continue_adjacent(&self, list: &mut Value) {
        if let Some(previous) = self
            .slot
            .checked_sub(1)
            .and_then(|i| self.at(i))
            .filter(|n| ordered(n))
        {
            set_start(list, end_of(previous));
            set_mode(list, "continue");
            if let Some(style) = previous["attrs"]["numberStyle"].as_str() {
                list["attrs"]["numberStyle"] = style.into();
            }
        }
    }

    fn next(&self, index: usize) -> impl Iterator<Item = (usize, &'a Value)> + '_ {
        (index + 1..self.len())
            .filter_map(|index| self.at(index).filter(|n| ordered(n)).map(|n| (index, n)))
    }
}

type Changes = BTreeMap<usize, Vec<Value>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListSelection {
    Text,
    SelectedRows,
    WholeBlocks,
}

impl Document {
    pub fn ordered_block_selection(&self, blocks: &[SemanticAnchor]) -> Option<bool> {
        self.list_block_selection(blocks, "orderedList")
    }

    fn list_block_selection(&self, blocks: &[SemanticAnchor], list_kind: &str) -> Option<bool> {
        if blocks.is_empty() {
            return None;
        }
        blocks.iter().try_fold(true, |all_ordered, at| {
            let node = self.rich_subtree_node(at)?;
            let numbered = match ty(node) {
                "listItem" | "taskItem" => {
                    ty(self.rich_subtree_node(&parent_of(at)?)?) == list_kind
                }
                "orderedList" | "bulletList" | "taskList" => ty(node) == list_kind,
                "paragraph" | "heading" => false,
                "blockquote" if list_kind == "orderedList" && numberable_quote(node) => false,
                _ => return None,
            };
            Some(all_ordered && numbered)
        })
    }

    /// Use the menu's logical blocks for structure and its original text
    /// anchors for the caret, including when the user selected backwards.
    pub fn toggle_ordered_blocks(
        &mut self,
        blocks: &[SemanticAnchor],
        selection: &(SemanticAnchor, SemanticAnchor),
    ) -> Result<Option<(SemanticAnchor, SemanticAnchor)>, EditError> {
        self.toggle_list_blocks(blocks, selection, "orderedList", ListSelection::WholeBlocks)
    }

    pub(crate) fn toggle_mixed_list_rows(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        list_kind: &str,
    ) -> Result<Option<(SemanticAnchor, SemanticAnchor)>, EditError> {
        if anchor == head {
            return Ok(None);
        }
        if let (Some(a), Some(b)) = (
            Target::read(self, anchor, false),
            Target::read(self, head, false),
        ) && a.block == b.block
            && a.path == b.path
        {
            return Ok(None);
        }
        let blocks = self.rich_move_selection(anchor, head);
        if blocks.is_empty()
            || !blocks.iter().any(|at| {
                self.rich_subtree_node(at).is_some_and(|node| {
                    matches!(
                        ty(node),
                        "listItem" | "taskItem" | "orderedList" | "bulletList" | "taskList"
                    )
                })
            })
        {
            return Ok(None);
        }
        self.toggle_list_blocks(
            &blocks,
            &(anchor.clone(), head.clone()),
            list_kind,
            ListSelection::SelectedRows,
        )
    }

    fn toggle_list_blocks(
        &mut self,
        blocks: &[SemanticAnchor],
        selection: &(SemanticAnchor, SemanticAnchor),
        list_kind: &str,
        mode: ListSelection,
    ) -> Result<Option<(SemanticAnchor, SemanticAnchor)>, EditError> {
        let remove = self
            .list_block_selection(blocks, list_kind)
            .ok_or_else(numbering_error)?;
        let first = document_leaf(self.block_slice(), &selection.0).ok_or_else(numbering_error)?;
        let last = document_leaf(self.block_slice(), &selection.1).ok_or_else(numbering_error)?;
        let mut runs: Vec<NumberingRun> = Vec::new();
        for at in blocks {
            let node = self.rich_subtree_node(at).ok_or_else(numbering_error)?;
            let (kind, from, to) = match ty(node) {
                "orderedList" | "bulletList" | "taskList" => {
                    if (ty(node) == list_kind) != remove || children(node).is_empty() {
                        continue;
                    }
                    let child = |slot| {
                        let mut at = at.clone();
                        at.path.push(slot);
                        at
                    };
                    (RunKind::Rows, child(0), child(children(node).len() - 1))
                }
                "listItem" | "taskItem" => {
                    let parent = parent_of(at).ok_or_else(numbering_error)?;
                    if self
                        .rich_subtree_node(&parent)
                        .is_some_and(|n| ty(n) == list_kind)
                        != remove
                    {
                        continue;
                    }
                    (RunKind::Rows, at.clone(), at.clone())
                }
                "blockquote" => (RunKind::Quote, at.clone(), at.clone()),
                _ => (RunKind::Text, at.clone(), at.clone()),
            };
            if let Some(run) = runs.last_mut().filter(|run| {
                kind == run.kind && kind != RunKind::Quote && adjacent(&run.to, &from)
            }) {
                run.to = to;
            } else {
                runs.push(NumberingRun { kind, from, to });
            }
        }
        // Map by visible leaves when earlier runs change block counts. Number
        // converted runs in reading order so each inherits the preceding run.
        let mut staged = Document::from_markdown_source(self.source().to_owned());
        if mode == ListSelection::WholeBlocks {
            runs.reverse();
        }
        for run in runs {
            if run.kind == RunKind::Quote {
                staged.wrap_numbered_quote(&run.from)?;
                continue;
            }
            let resolve = |at: &SemanticAnchor| {
                if mode == ListSelection::WholeBlocks {
                    return Some(staged.rich_subtree_text_range(at)?.0);
                }
                let point = self.rich_subtree_text_range(at)?.0;
                let index = document_leaf(self.block_slice(), &point)?;
                document_anchor(staged.block_slice(), index, point.byte_in_value)
            };
            let from = resolve(&run.from).ok_or_else(numbering_error)?;
            let to = resolve(&run.to).ok_or_else(numbering_error)?;
            if run.kind == RunKind::Text {
                staged.wrap_list_paragraphs(&from, &to, list_kind, mode)?;
            } else {
                let target = Target::read(&staged, &from, false).ok_or_else(numbering_error)?;
                staged
                    .plan_list_toggle(&from, &to, &target, list_kind, mode)?
                    .commit(&mut staged)?;
            }
        }
        if staged.source() == self.source() {
            return Ok(None);
        }
        let from = document_anchor(staged.block_slice(), first, selection.0.byte_in_value)
            .ok_or_else(numbering_error)?;
        let to = document_anchor(staged.block_slice(), last, selection.1.byte_in_value)
            .ok_or_else(numbering_error)?;
        if staged.source_byte_at(&from).is_none() || staged.source_byte_at(&to).is_none() {
            return Err(numbering_error());
        }
        self.adopt_projected_edit(self.revision(), staged)?;
        Ok(Some((from, to)))
    }

    pub fn numbering_selection_context(
        &self,
        from: &SemanticAnchor,
        to: &SemanticAnchor,
    ) -> Option<NumberingContext> {
        self.numbering_context(ordered_selection(from, to).0)
    }

    pub fn preview_numbering_restart(
        &self,
        from: &SemanticAnchor,
        to: &SemanticAnchor,
        first: u64,
    ) -> Option<NumberingPreview> {
        if !(1..=999_999_999).contains(&first) {
            return None;
        }
        let target = Target::read(self, ordered_selection(from, to).0, true)?;
        let scope = Scope::new(self, target.block, &target.path)?;
        let mut runs = vec![(scope.slot, target.item, first)];
        let mut next = first + (children(scope.at(scope.slot)?).len() - target.item) as u64;
        for (slot, list) in scope
            .next(scope.slot)
            .take_while(|(_, list)| continues(list))
        {
            runs.push((slot, 0, next));
            next = next.saturating_add(children(list).len() as u64);
        }
        Some(NumberingPreview {
            parent: scope.nested.map(|_| (scope.block, scope.parent)),
            runs,
        })
    }

    pub fn numbering_context(&self, anchor: &SemanticAnchor) -> Option<NumberingContext> {
        let target = Target::read(self, anchor, true)?;
        let scope = Scope::new(self, target.block, &target.path)?;
        let list = scope.at(scope.slot)?;
        let style = displayed_style(list, target.level);
        let item = target.item;
        let previous = scope.previous(scope.slot);
        let (next, previous_style, previous_text) = if item > 0 {
            (
                Some(start_of(list).saturating_add(item as u64)),
                style,
                summary(children(list).get(item - 1)),
            )
        } else if let Some((_, prior)) = previous {
            (
                Some(end_of(prior)),
                displayed_style(prior, target.level),
                summary(children(prior).last()),
            )
        } else {
            (None, style, String::new())
        };
        Some(NumberingContext {
            start: start_of(list).saturating_add(item as u64),
            next,
            style,
            previous_style,
            previous_text,
            current_text: summary(children(list).get(item)),
        })
    }

    /// Numbering only changes wrappers. Keep the visible selection and its
    /// direction so subsequent toolbar commands affect the same rows.
    pub fn edit_numbering_selection(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
        operation: NumberingEdit,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        if anchor == head {
            let at = self.edit_numbering(anchor, head, operation)?;
            return Ok((at.clone(), at));
        }
        let first = document_leaf(self.block_slice(), anchor).ok_or_else(numbering_error)?;
        let last = document_leaf(self.block_slice(), head).ok_or_else(numbering_error)?;
        let at = self.edit_numbering(anchor, head, operation)?;
        let from = document_anchor(self.block_slice(), first, anchor.byte_in_value)
            .unwrap_or_else(|| at.clone());
        let to = document_anchor(self.block_slice(), last, head.byte_in_value).unwrap_or(at);
        Ok((from, to))
    }

    /// Apply a numbering command to the current semantic selection in one edit.
    pub fn edit_numbering(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        operation: NumberingEdit,
    ) -> Result<SemanticAnchor, EditError> {
        let (start, end) = ordered_selection(start, end);
        if let NumberingEdit::Style(style) = operation
            && start != end
        {
            return self.style_numbered_selection(start, end, style);
        }
        let toggle = operation == NumberingEdit::Toggle;
        if toggle && let Some((from, _)) = self.toggle_mixed_list_rows(start, end, "orderedList")? {
            return Ok(from);
        }
        let Some(target) = Target::read(self, start, !toggle) else {
            return if toggle {
                self.wrap_list_paragraphs(start, end, "orderedList", ListSelection::Text)
            } else {
                Err(numbering_error())
            };
        };
        if toggle {
            return self
                .plan_list_toggle(start, end, &target, "orderedList", ListSelection::Text)?
                .commit(self);
        }
        let scope = Scope::new(self, target.block, &target.path).ok_or_else(numbering_error)?;
        let original = scope.at(scope.slot).ok_or_else(numbering_error)?;
        let mut edits = Changes::new();
        let rest_offset = (target.path.len() + 1).min(start.path.len());
        let rest = &start.path[rest_offset..];
        let mut cursor = Cursor {
            slot: scope.slot,
            segment: 0,
            path: vec![],
            byte: start.byte_in_value,
        };

        if let NumberingEdit::Style(style) = operation {
            style_group(&scope, style, &mut edits);
            cursor.path.push(target.item);
            cursor.path.extend_from_slice(rest);
        } else {
            let mut fragments = Vec::new();
            if target.item > 0 {
                fragments.push(segment(original, 0, target.item));
            }
            cursor.segment = fragments.len();
            let mut suffix = segment(original, target.item, children(original).len());
            let (number, mode) = match operation {
                NumberingEdit::Continue => (
                    self.numbering_context(start)
                        .and_then(|c| c.next)
                        .ok_or_else(numbering_error)?,
                    "continue",
                ),
                NumberingEdit::Restart(value) if (1..=999_999_999).contains(&value) => {
                    (value, "restart")
                }
                _ => return Err(numbering_error()),
            };
            set_start(&mut suffix, number);
            set_mode(&mut suffix, mode);
            fragments.push(suffix);
            cursor.path.push(0);
            cursor.path.extend_from_slice(rest);
            keep_first_paragraph(&scope, &mut fragments, &mut cursor);
            renumber_following(&scope, original, &fragments, &mut edits);
            edits.insert(scope.slot, fragments);
        }
        let plan = plan_scope(&scope, edits, cursor, start)?;
        plan.commit(self)
    }

    pub(crate) fn insert_typed_list(
        &mut self,
        at: &SemanticAnchor,
        path: &[usize],
        row_index: Option<usize>,
        mut list: Value,
        caret_path: Vec<usize>,
    ) -> Result<SemanticAnchor, EditError> {
        let scope = Scope::new(self, at.block_index, path).ok_or_else(numbering_error)?;
        let original = scope.at(scope.slot).ok_or_else(numbering_error)?;
        let mut edits = Changes::new();
        let mut pieces = Vec::new();
        if ordered(&list) {
            if let Some(previous) = scope.slot.checked_sub(1).and_then(|slot| scope.at(slot))
                && ordered(previous)
                && end_of(previous) == start_of(&list)
                && (attr(&list, "numberStyle").is_empty()
                    || attr(&list, "numberStyle") == attr(previous, "numberStyle"))
            {
                scope.continue_adjacent(&mut list);
            }
            renumber_following(&scope, original, std::slice::from_ref(&list), &mut edits);
        }
        if let Some(index) = row_index {
            if index > 0 {
                pieces.push(segment(original, 0, index));
            }
            let mut converted = convert_list(original, index, index + 1, "taskList");
            set_children(&mut converted, children(&list).to_vec());
            list = converted;
        }
        let cursor = Cursor {
            slot: scope.slot,
            segment: pieces.len(),
            path: caret_path,
            byte: 0,
        };
        pieces.push(list);
        if let Some(index) = row_index
            && index + 1 < children(original).len()
        {
            let mut suffix = segment(original, index + 1, children(original).len());
            if index == 0
                && let Some(id) = original["attrs"]["annotationId"].as_str()
            {
                suffix["attrs"]["annotationId"] = id.into();
            }
            pieces.push(suffix);
        }
        edits.insert(scope.slot, pieces);
        plan_scope(&scope, edits, cursor, at)?.commit(self)
    }

    /// A nested lift or split can add a row to a list with later continuations.
    pub(crate) fn replace_rich_list(
        &mut self,
        at: &SemanticAnchor,
        list_path: &[usize],
        replacement: Value,
        caret_path: Vec<usize>,
    ) -> Result<SemanticAnchor, EditError> {
        let scope = Scope::new(self, at.block_index, list_path).ok_or_else(numbering_error)?;
        let original = scope.at(scope.slot).ok_or_else(numbering_error)?;
        let mut edits = Changes::new();
        if ordered(original) {
            renumber_following(
                &scope,
                original,
                std::slice::from_ref(&replacement),
                &mut edits,
            );
        }
        edits.insert(scope.slot, vec![replacement]);
        let cursor = Cursor {
            slot: scope.slot,
            segment: 0,
            path: caret_path,
            byte: at.byte_in_value,
        };
        plan_scope(&scope, edits, cursor, at)?.commit(self)
    }

    pub(crate) fn toggle_rich_list_rows(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        kind: &str,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        let target = Target::read(self, start, false).ok_or_else(numbering_error)?;
        let plan = self.plan_list_toggle(start, end, &target, kind, ListSelection::Text)?;
        if start == end {
            let caret = plan.commit(self)?;
            return Ok((caret.clone(), caret));
        }
        // List wrappers change, but the selected leaves and their byte offsets stay in order.
        let root = self.block_slice()[target.block]
            .node
            .as_ref()
            .ok_or_else(numbering_error)?;
        let mut tail =
            leaf_ordinal(root, &end.path, &mut 0, &mut vec![]).ok_or_else(numbering_error)?;
        let mut mapped = None;
        let fragments = plan
            .changes
            .get(&target.block)
            .ok_or_else(numbering_error)?;
        for (index, fragment) in fragments.iter().enumerate() {
            if let Some(path) = leaf_path(fragment, &mut tail, &mut vec![]) {
                mapped = Some((index, path));
                break;
            }
        }
        let (index, path) = mapped.ok_or_else(numbering_error)?;
        let edit = plan.project(self)?;
        let mut first = plan.anchor;
        first.block_index = edit.indices[plan.index];
        let last = SemanticAnchor {
            block_index: edit.indices[index],
            path,
            byte_in_value: end.byte_in_value,
        };
        edit.commit(self)?;
        Ok((first, last))
    }

    fn plan_list_toggle(
        &self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        target: &Target,
        kind: &str,
        selection: ListSelection,
    ) -> Result<Plan, EditError> {
        let scope = Scope::new(self, target.block, &target.path).ok_or_else(numbering_error)?;
        let original = scope.at(scope.slot).ok_or_else(numbering_error)?;
        let finish = Target::read(self, end, false)
            .filter(|last| last.block == target.block && last.path == target.path)
            .ok_or_else(numbering_error)?;
        let last_rest = end.path.get(target.path.len() + 1..).unwrap_or_default();
        let excludes_last = selection == ListSelection::Text
            && finish.item > target.item
            && end.byte_in_value == 0
            && last_rest.first().copied().unwrap_or_default()
                == list_item_body_start(&children(original)[finish.item])
            && last_rest.iter().skip(1).all(|&index| index == 0);
        let limit = finish.item + usize::from(!excludes_last);
        let rest = start.path.get(target.path.len() + 1..).unwrap_or_default();
        let mut fragments = Vec::new();
        if target.item > 0 {
            fragments.push(segment(original, 0, target.item));
        }
        let mut cursor = Cursor {
            slot: scope.slot,
            segment: fragments.len(),
            path: vec![],
            byte: start.byte_in_value,
        };
        if ty(original) == kind {
            cursor.segment += rest
                .first()
                .copied()
                .unwrap_or(0)
                .saturating_sub(list_item_body_start(&children(original)[target.item]));
            cursor.path.extend_from_slice(rest.get(1..).unwrap_or(&[]));
            for item in &children(original)[target.item..limit] {
                let mut content = children(item)[list_item_body_start(item)..].to_vec();
                carry_numbering_note(item, &mut content)?;
                fragments.extend(content);
            }
            if target.item == 0 && limit == children(original).len() {
                carry_numbering_note(original, &mut fragments)?;
            }
        } else {
            let mut list = convert_list(original, target.item, limit, kind);
            if selection != ListSelection::WholeBlocks && target.item == 0 && ordered(&list) {
                scope.continue_adjacent(&mut list);
            }
            fragments.push(list);
            cursor.path.push(0);
            cursor.path.extend_from_slice(rest);
        }
        if limit < children(original).len() {
            let mut suffix = segment(original, limit, children(original).len());
            if ordered(original) {
                set_start(
                    &mut suffix,
                    start_of(original).saturating_add(target.item as u64),
                );
                if target.item == 0 {
                    set_mode(&mut suffix, attr(original, "numbering"));
                }
            }
            if target.item == 0
                && let Some(id) = original["attrs"]["annotationId"].as_str()
            {
                suffix["attrs"]["annotationId"] = id.into();
            }
            fragments.push(suffix);
        }
        keep_first_paragraph(&scope, &mut fragments, &mut cursor);
        let mut edits = Changes::new();
        if ordered(original) || kind == "orderedList" {
            renumber_following(&scope, original, &fragments, &mut edits);
        }
        edits.insert(scope.slot, fragments);
        plan_scope(&scope, edits, cursor, start)
    }

    fn wrap_list_paragraphs(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        kind: &str,
        selection: ListSelection,
    ) -> Result<SemanticAnchor, EditError> {
        if self.block_slice().is_empty() && start.block_index == 0 && start.path.is_empty() {
            let node = make_ordered(vec![markdown::node(
                "listItem",
                vec![markdown::node("paragraph", vec![])],
            )]);
            let at = self.source().len();
            let edit = project_changes(self, &[(at..at, &[node])])?;
            let anchor = SemanticAnchor {
                block_index: edit.indices[0],
                path: vec![0, 0],
                byte_in_value: 0,
            };
            edit.commit(self)?;
            return Ok(anchor);
        }
        let path = paragraph_path(self, start).ok_or_else(numbering_error)?;
        let end_path = paragraph_path(self, end).ok_or_else(numbering_error)?;
        let scope = Scope::new(self, start.block_index, path).ok_or_else(numbering_error)?;
        let last = Scope::new(self, end.block_index, end_path).ok_or_else(numbering_error)?;
        if scope.nested.is_some() != last.nested.is_some()
            || (scope.nested.is_some()
                && (scope.block != last.block || scope.parent != last.parent))
        {
            return Err(numbering_error());
        }
        let mut items = Vec::new();
        let last_slot = if selection == ListSelection::Text
            && last.slot > scope.slot
            && end.byte_in_value == 0
            && end.path[end_path.len()..].iter().all(|&index| index == 0)
        {
            last.slot - 1
        } else {
            last.slot
        };
        for slot in scope.slot..=last_slot {
            let n = scope
                .at(slot)
                .filter(|n| matches!(ty(n), "paragraph" | "heading"))
                .ok_or_else(numbering_error)?;
            items.push(item_with_body(kind, vec![n.clone()]));
        }
        let mut edits = Changes::new();
        let mut list = markdown::node(kind, items);
        if kind == "orderedList" && selection != ListSelection::WholeBlocks {
            scope.continue_adjacent(&mut list);
            renumber_following(
                &scope,
                scope.at(scope.slot).unwrap(),
                std::slice::from_ref(&list),
                &mut edits,
            );
        }
        edits.insert(scope.slot, vec![list]);
        for slot in scope.slot + 1..=last_slot {
            edits.insert(slot, vec![]);
        }
        let mut route = vec![
            0,
            usize::from(ty(scope.at(scope.slot).unwrap()) == "heading"),
        ];
        route.extend_from_slice(&start.path[path.len()..]);
        let cursor = Cursor {
            slot: scope.slot,
            segment: 0,
            path: route,
            byte: start.byte_in_value,
        };
        let plan = plan_scope(&scope, edits, cursor, start)?;
        plan.commit(self)
    }

    fn wrap_numbered_quote(&mut self, at: &SemanticAnchor) -> Result<(), EditError> {
        let quote = self.rich_subtree_node(at).ok_or_else(numbering_error)?;
        let node = number_quote(quote)?;
        let block = &self.block_slice()[at.block_index];
        let mut root = block.node.clone().ok_or_else(numbering_error)?;
        *node_at_mut(&mut root, &at.path).ok_or_else(numbering_error)? = node;
        project_changes(self, &[(block.edit_range(), &[root])])?.commit(self)
    }

    fn style_numbered_selection(
        &mut self,
        start: &SemanticAnchor,
        end: &SemanticAnchor,
        style: NumberingStyle,
    ) -> Result<SemanticAnchor, EditError> {
        let blocks = self.block_slice();
        let roots = blocks
            .get(start.block_index..=end.block_index)
            .ok_or_else(numbering_error)?;
        let mut changes = Changes::new();
        let mut mapped = start.clone();
        let mut first_segment = None;
        for (offset, block) in roots.iter().enumerate() {
            let index = start.block_index + offset;
            let Some(root) = &block.node else { continue };
            if ty(root) == "annotationStore" {
                continue;
            }
            let parts = style_selection(root, index, &mut vec![], start, end, style);
            if offset == 0 {
                let target = leaf_ordinal(root, &start.path, &mut 0, &mut vec![]);
                if let Some(mut target) = target {
                    for (segment, part) in parts.iter().enumerate() {
                        if let Some(path) = leaf_path(part, &mut target, &mut vec![]) {
                            mapped.path = path;
                            first_segment = Some(segment);
                            break;
                        }
                    }
                }
            }
            if parts.len() != 1 || parts[0] != *root {
                changes.insert(index, parts);
            }
        }
        if changes.is_empty() {
            return Ok(start.clone());
        }
        if let Some(segment) = first_segment.filter(|_| changes.contains_key(&start.block_index)) {
            return Plan {
                changes,
                index: segment,
                anchor: mapped,
            }
            .commit(self);
        }
        let changes: Vec<_> = changes
            .iter()
            .map(|(block, nodes)| (blocks[*block].edit_range(), nodes.as_slice()))
            .collect();
        project_changes(self, &changes)?.commit(self)?;
        Ok(start.clone())
    }
}

fn ordered(n: &Value) -> bool {
    ty(n) == "orderedList"
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunKind {
    Text,
    Rows,
    Quote,
}

struct NumberingRun {
    kind: RunKind,
    from: SemanticAnchor,
    to: SemanticAnchor,
}

fn parent_of(at: &SemanticAnchor) -> Option<SemanticAnchor> {
    let (_, path) = at.path.split_last()?;
    Some(SemanticAnchor {
        block_index: at.block_index,
        path: path.to_vec(),
        byte_in_value: 0,
    })
}

fn adjacent(left: &SemanticAnchor, right: &SemanticAnchor) -> bool {
    match (left.path.split_last(), right.path.split_last()) {
        (None, None) => left.block_index + 1 == right.block_index,
        (Some((&a, parent_a)), Some((&b, parent_b))) => {
            left.block_index == right.block_index && parent_a == parent_b && a + 1 == b
        }
        _ => false,
    }
}

fn numbered_paragraph(node: &Value) -> Value {
    item_with_body("orderedList", vec![node.clone()])
}

pub(crate) fn remove_attrs(node: &mut Value, names: &[&str]) {
    if let Some(attrs) = node.get_mut("attrs").and_then(Value::as_object_mut) {
        for name in names {
            attrs.remove(*name);
        }
        if attrs.is_empty() {
            node.as_object_mut().unwrap().remove("attrs");
        }
    }
}

fn convert_list(list: &Value, from: usize, to: usize, kind: &str) -> Value {
    let mut result = segment(list, from, to);
    result["type"] = kind.into();
    remove_attrs(&mut result, &["start", "numbering", "numberStyle"]);
    if from > 0 || to < children(list).len() {
        remove_attrs(&mut result, &["annotationId"]);
    }
    for item in result["content"].as_array_mut().unwrap() {
        adapt_list_item(item, kind);
    }
    result
}

pub(crate) fn adapt_list_item(item: &mut Value, kind: &str) {
    if kind == "taskList" {
        item["type"] = "taskItem".into();
        if !item["attrs"]["checked"].is_boolean() {
            item["attrs"]["checked"] = false.into();
        }
    } else {
        item["type"] = "listItem".into();
        remove_attrs(item, &["checked"]);
    }
}

fn carry_numbering_note(from: &Value, into: &mut [Value]) -> Result<(), EditError> {
    if let Some(id) = from["attrs"]["annotationId"].as_str() {
        let node = into
            .iter_mut()
            .find(|node| {
                matches!(ty(node), "paragraph" | "heading")
                    && node["attrs"]["annotationId"].is_null()
            })
            .ok_or_else(numbering_error)?;
        node["attrs"]["annotationId"] = id.into();
    }
    Ok(())
}

fn numberable_quote(quote: &Value) -> bool {
    children(quote).iter().all(|node| match ty(node) {
        "paragraph" | "heading" | "orderedList" | "bulletList" | "taskList" => true,
        "blockquote" => numberable_quote(node),
        _ => false,
    })
}

fn number_quote(quote: &Value) -> Result<Value, EditError> {
    let mut output = Vec::new();
    let text = |node: &Value| matches!(ty(node), "paragraph" | "heading");
    for group in children(quote).chunk_by(|a, b| text(a) == text(b)) {
        if text(&group[0]) {
            output.push(make_ordered(group.iter().map(numbered_paragraph).collect()));
            continue;
        }
        for node in group {
            output.push(match ty(node) {
                "blockquote" => number_quote(node)?,
                "bulletList" | "taskList" => {
                    convert_list(node, 0, children(node).len(), "orderedList")
                }
                "orderedList" => node.clone(),
                _ => return Err(numbering_error()),
            });
        }
    }
    let mut result = quote.clone();
    set_children(&mut result, output);
    Ok(result)
}

fn document_leaf(blocks: &[Block], at: &SemanticAnchor) -> Option<usize> {
    let mut ordinal = 0;
    for (index, block) in blocks.iter().enumerate().take(at.block_index + 1) {
        let Some(node) = block
            .node
            .as_ref()
            .filter(|node| !matches!(ty(node), "annotationStore" | "documentPresentation"))
        else {
            continue;
        };
        let target = if index == at.block_index {
            at.path.as_slice()
        } else {
            &[usize::MAX]
        };
        if let Some(found) = leaf_ordinal(node, target, &mut ordinal, &mut Vec::new()) {
            return Some(found);
        }
    }
    None
}

fn document_anchor(blocks: &[Block], mut ordinal: usize, byte: usize) -> Option<SemanticAnchor> {
    for (index, block) in blocks.iter().enumerate() {
        let Some(node) = block
            .node
            .as_ref()
            .filter(|node| !matches!(ty(node), "annotationStore" | "documentPresentation"))
        else {
            continue;
        };
        if let Some(path) = leaf_path(node, &mut ordinal, &mut Vec::new()) {
            return Some(SemanticAnchor {
                block_index: index,
                path,
                byte_in_value: byte,
            });
        }
    }
    None
}
fn continues(n: &Value) -> bool {
    attr(n, "numbering") == "continue"
}
fn start_of(n: &Value) -> u64 {
    n["attrs"]["start"].as_u64().filter(|&v| v > 0).unwrap_or(1)
}
fn end_of(n: &Value) -> u64 {
    start_of(n).saturating_add(children(n).len() as u64)
}

fn displayed_style(n: &Value, level: usize) -> NumberingStyle {
    NumberingStyle::for_level(attr(n, "numberStyle"), level)
}

fn summary(n: Option<&Value>) -> String {
    let Some(n) = n else { return String::new() };
    let mut text = String::new();
    visible(
        children(n).get(list_item_body_start(n)).unwrap_or(n),
        &mut text,
    );
    text.chars().take(180).collect()
}

fn ordered_selection<'a>(
    a: &'a SemanticAnchor,
    b: &'a SemanticAnchor,
) -> (&'a SemanticAnchor, &'a SemanticAnchor) {
    if anchor_key(a) <= anchor_key(b) {
        (a, b)
    } else {
        (b, a)
    }
}

fn anchor_key(a: &SemanticAnchor) -> (usize, &[usize], usize) {
    (a.block_index, &a.path, a.byte_in_value)
}

fn set_start(list: &mut Value, start: u64) {
    if start != 1 || list["attrs"].get("start").is_some() {
        list["attrs"]["start"] = start.into();
    }
}

fn set_mode(list: &mut Value, mode: &str) {
    if !mode.is_empty() {
        list["attrs"]["numbering"] = mode.into();
    } else if let Some(attrs) = list.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("numbering");
    }
}

fn segment(list: &Value, from: usize, to: usize) -> Value {
    retained_list_segment(list, from, children(list)[from..to].to_vec())
}

pub(crate) fn retained_list_segment(list: &Value, preceding: usize, items: Vec<Value>) -> Value {
    let mut copy = Value::Object(
        list.as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| *key != "content")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    set_children(&mut copy, items);
    if preceding > 0 && ordered(list) {
        set_start(&mut copy, start_of(list).saturating_add(preceding as u64));
        set_mode(&mut copy, "continue");
    }
    if preceding > 0
        && let Some(attrs) = copy.get_mut("attrs").and_then(Value::as_object_mut)
    {
        attrs.remove("annotationId");
    }
    copy
}

fn make_ordered(items: Vec<Value>) -> Value {
    markdown::node("orderedList", items)
}

fn paragraph_path<'a>(document: &Document, anchor: &'a SemanticAnchor) -> Option<&'a [usize]> {
    let root = document
        .block_slice()
        .get(anchor.block_index)?
        .node
        .as_ref()?;
    (0..=anchor.path.len())
        .rev()
        .map(|depth| &anchor.path[..depth])
        .find(|path| {
            node_at(root, path).is_some_and(|node| matches!(ty(node), "paragraph" | "heading"))
        })
}

fn style_group(scope: &Scope<'_>, style: NumberingStyle, edits: &mut Changes) {
    let mut first = scope.slot;
    while scope.at(first).is_some_and(continues) {
        let Some((index, _)) = scope.previous(first) else {
            break;
        };
        first = index;
    }
    for (index, node) in scope
        .at(first)
        .into_iter()
        .map(|n| (first, n))
        .chain(scope.next(first).take_while(|(_, n)| continues(n)))
    {
        if attr(node, "numberStyle") != style.as_attr() {
            let mut node = node.clone();
            node["attrs"]["numberStyle"] = style.as_attr().into();
            edits.insert(index, vec![node]);
        }
    }
}

fn renumber_following(
    scope: &Scope<'_>,
    original: &Value,
    fragments: &[Value],
    edits: &mut Changes,
) {
    let mut expected = fragments
        .iter()
        .rev()
        .find(|node| ordered(node))
        .map(end_of);
    let removed_head = expected.is_none() && ordered(original) && !continues(original);
    if expected.is_none() {
        expected = scope.previous(scope.slot).map(|(_, n)| end_of(n));
    }
    for (index, node) in scope.next(scope.slot).take_while(|(_, n)| continues(n)) {
        let mut replacement = node.clone();
        if removed_head && edits.is_empty() {
            set_mode(&mut replacement, attr(original, "numbering"));
            set_start(&mut replacement, start_of(original));
        } else if let Some(value) = expected {
            set_start(&mut replacement, value);
        }
        expected = Some(end_of(&replacement));
        if &replacement != node {
            edits.insert(index, vec![replacement]);
        }
    }
}

struct Cursor {
    slot: usize,
    segment: usize,
    path: Vec<usize>,
    byte: usize,
}

fn keep_first_paragraph(scope: &Scope<'_>, pieces: &mut Vec<Value>, cursor: &mut Cursor) {
    let parent = scope
        .document
        .block_slice()
        .get(scope.block)
        .and_then(|b| b.node.as_ref())
        .and_then(|node| node_at(node, &scope.parent));
    if scope.slot == 0
        && scope.nested.is_some()
        && parent.is_some_and(|p| matches!(ty(p), "taskItem" | "listItem"))
        && pieces.first().is_some_and(|n| ty(n) != "paragraph")
    {
        pieces.insert(0, markdown::node("paragraph", vec![]));
        cursor.segment += 1;
    }
}

struct Plan {
    changes: Changes,
    index: usize,
    anchor: SemanticAnchor,
}

fn plan_scope(
    scope: &Scope<'_>,
    mut changes: Changes,
    cursor: Cursor,
    original: &SemanticAnchor,
) -> Result<Plan, EditError> {
    changes.retain(|slot, fragments| fragments.len() != 1 || scope.at(*slot) != fragments.first());
    if changes.is_empty() {
        return Ok(Plan {
            changes,
            index: 0,
            anchor: original.clone(),
        });
    }
    if let Some(siblings) = scope.nested {
        let mut output = Vec::new();
        let mut route = scope.parent.clone();
        for (index, n) in siblings.iter().enumerate() {
            if index == cursor.slot {
                route.push(output.len() + cursor.segment);
                route.extend_from_slice(&cursor.path);
            }
            if let Some(fragment) = changes.remove(&index) {
                output.extend(fragment);
            } else {
                output.push(n.clone());
            }
        }
        let mut root = scope.document.block_slice()[scope.block]
            .node
            .clone()
            .unwrap();
        set_children(
            node_at_mut(&mut root, &scope.parent).ok_or_else(numbering_error)?,
            output,
        );
        return Ok(Plan {
            changes: BTreeMap::from([(scope.block, vec![root])]),
            index: 0,
            anchor: SemanticAnchor {
                block_index: scope.block,
                path: route,
                byte_in_value: cursor.byte,
            },
        });
    }
    if !changes.contains_key(&cursor.slot) {
        let original = scope.at(cursor.slot).ok_or_else(numbering_error)?;
        changes.insert(cursor.slot, vec![original.clone()]);
    }
    let index = changes
        .range(..cursor.slot)
        .map(|(_, n)| n.len())
        .sum::<usize>()
        + cursor.segment;
    Ok(Plan {
        changes,
        index,
        anchor: SemanticAnchor {
            block_index: scope.block,
            path: cursor.path,
            byte_in_value: cursor.byte,
        },
    })
}

impl Plan {
    fn project(&self, document: &Document) -> Result<crate::rich_edit::ProjectedEdit, EditError> {
        let blocks = document.block_slice();
        let changes: Vec<_> = self
            .changes
            .iter()
            .map(|(block, nodes)| (blocks[*block].edit_range(), nodes.as_slice()))
            .collect();
        project_changes(document, &changes)
    }

    fn commit(mut self, document: &mut Document) -> Result<SemanticAnchor, EditError> {
        if self.changes.is_empty() {
            return Ok(self.anchor);
        }
        let edit = self.project(document)?;
        self.anchor.block_index = *edit.indices.get(self.index).ok_or_else(numbering_error)?;
        edit.commit(document)?;
        Ok(self.anchor)
    }
}

fn style_selection(
    node: &Value,
    block: usize,
    path: &mut Vec<usize>,
    start: &SemanticAnchor,
    end: &SemanticAnchor,
    style: NumberingStyle,
) -> Vec<Value> {
    if (block == start.block_index
        && path.as_slice() < start.path.as_slice()
        && !start.path.starts_with(path))
        || (block == end.block_index && path.as_slice() > end.path.as_slice())
        || children(node).is_empty()
    {
        return vec![node.clone()];
    }
    let mut content = Vec::new();
    let mut selected = Vec::new();
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        if ordered(node) {
            selected.push(
                attr(node, "numberStyle") != style.as_attr()
                    && children(child)
                        .iter()
                        .enumerate()
                        .any(|(index, paragraph)| {
                            path.push(index);
                            let overlaps = text_overlap(paragraph, block, path, start, end);
                            path.pop();
                            overlaps
                        }),
            );
        }
        content.extend(style_selection(child, block, path, start, end, style));
        path.pop();
    }
    if !selected.contains(&true) {
        let mut copy = node.clone();
        set_children(&mut copy, content);
        return vec![copy];
    }
    let mut output = Vec::new();
    let mut from = 0;
    for group in selected.chunk_by(|a, b| a == b) {
        let to = from + group.len();
        let mut piece = segment(node, from, to);
        set_children(&mut piece, content[from..to].to_vec());
        if group[0] {
            piece["attrs"]["numberStyle"] = style.as_attr().into();
        }
        output.push(piece);
        from = to;
    }
    output
}

fn text_overlap(
    node: &Value,
    block: usize,
    path: &[usize],
    start: &SemanticAnchor,
    end: &SemanticAnchor,
) -> bool {
    if !matches!(ty(node), "paragraph" | "heading" | "codeBlock") {
        return false;
    }
    if children(node).is_empty() {
        return anchor_key(start) <= (block, path, 0) && (block, path, 0) < anchor_key(end);
    }
    let mut first = path.to_vec();
    first.push(0);
    let mut last = path.to_vec();
    last.push(children(node).len() - 1);
    let mut text = String::new();
    visible(children(node).last().unwrap(), &mut text);
    anchor_key(start) < (block, last.as_slice(), text.len().max(1))
        && (block, first.as_slice(), 0) < anchor_key(end)
}

fn leaf_ordinal(
    node: &Value,
    target: &[usize],
    index: &mut usize,
    path: &mut Vec<usize>,
) -> Option<usize> {
    if children(node).is_empty() {
        let result = (path.as_slice() == target).then_some(*index);
        *index += 1;
        return result;
    }
    for (child_index, child) in children(node)
        .iter()
        .enumerate()
        .skip(list_item_body_start(node))
    {
        path.push(child_index);
        let located = leaf_ordinal(child, target, index, path);
        path.pop();
        if located.is_some() {
            return located;
        }
    }
    None
}

fn leaf_path(node: &Value, index: &mut usize, path: &mut Vec<usize>) -> Option<Vec<usize>> {
    if children(node).is_empty() {
        if *index == 0 {
            return Some(path.clone());
        }
        *index -= 1;
        return None;
    }
    for (child_index, child) in children(node)
        .iter()
        .enumerate()
        .skip(list_item_body_start(node))
    {
        path.push(child_index);
        let located = leaf_path(child, index, path);
        path.pop();
        if located.is_some() {
            return located;
        }
    }
    None
}
