use std::ops::Range;

use serde_json::Value;

use super::{
    Point, empty_document, inline_len, ordered, project_changes, rich_format::anchor_at,
    selection_error, text_block,
};
use crate::{
    Document, EditError, SemanticAnchor, children,
    containers::restore_body_parts,
    node_at,
    numbering::{adapt_list_item, retained_list_segment},
    set_children, ty,
};

impl Document {
    /// Only the first text block owns the marker, including when it is empty.
    pub fn at_rich_list_item_start(&self, at: &SemanticAnchor) -> bool {
        self.list_item_start(at).is_some()
    }

    fn list_item_start(&self, at: &SemanticAnchor) -> Option<Vec<usize>> {
        if at.byte_in_value != 0 {
            return None;
        }
        let mut point = Point::read(self, at).ok()?;
        let child = point.path.pop()?;
        if point.offset != 0 {
            return None;
        }
        let root = self.block_slice().get(at.block_index)?.node.as_ref()?;
        let item = node_at(root, &point.path)?;
        (matches!(ty(item), "listItem" | "taskItem") && child == crate::list_item_body_start(item))
            .then_some(point.path)
    }

    pub(super) fn lift_rich_list_item(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        if anchor != head {
            return Err(selection_error());
        }
        let path = self.list_item_start(head).ok_or_else(selection_error)?;
        let block = &self.block_slice()[head.block_index];
        let original = block.node.as_ref().ok_or_else(selection_error)?;
        let (item, list_path) = path.split_last().ok_or_else(selection_error)?;
        let outer_list = list_path.split_last().and_then(|(nested, parent_path)| {
            let (parent, outer) = parent_path.split_last()?;
            let list = node_at(original, outer)?;
            matches!(ty(list), "orderedList" | "bulletList" | "taskList")
                .then_some((outer, parent, nested, list))
        });
        let Some((outer, parent, nested, outer_list)) = outer_list else {
            let kind = ty(node_at(original, list_path).ok_or_else(selection_error)?).to_owned();
            return self.toggle_rich_list_rows(anchor, head, &kind);
        };

        // Preserve reading order: earlier siblings stay under the parent, later
        // siblings become a sublist of the lifted row, ahead of any trailing blocks.
        let mut list = outer_list.clone();
        let rows = list["content"].as_array_mut().ok_or_else(selection_error)?;
        let body = rows[*parent]["content"]
            .as_array_mut()
            .ok_or_else(selection_error)?;
        let trailing = body.split_off(nested + 1);
        let mut inner = body.pop().ok_or_else(selection_error)?;
        let siblings = inner["content"]
            .as_array_mut()
            .ok_or_else(selection_error)?;
        let after = siblings.split_off(item + 1);
        let mut lifted = siblings.pop().ok_or_else(selection_error)?;
        let mut paragraph = crate::list_item_body_start(&lifted);
        let content = lifted["content"]
            .as_array_mut()
            .ok_or_else(selection_error)?;
        if *item == 0 && after.is_empty() {
            let count = content.len();
            let restored = restore_body_parts(&inner, std::mem::take(content), true);
            paragraph += restored.len() - count;
            *content = restored;
        } else if !after.is_empty() {
            content.push(retained_list_segment(&inner, *item, after));
        }
        content.extend(trailing);
        if *item > 0 {
            body.push(inner);
        }
        adapt_list_item(&mut lifted, ty(outer_list));
        rows.insert(parent + 1, lifted);
        let mut target = vec![parent + 1, paragraph];
        target.extend_from_slice(&head.path[path.len() + 1..]);
        let caret = self.replace_rich_list(head, outer, list, target)?;
        Ok((caret.clone(), caret))
    }

    pub(super) fn restore_rich_paragraphs(
        &mut self,
        anchor: &SemanticAnchor,
        head: &SemanticAnchor,
    ) -> Result<(SemanticAnchor, SemanticAnchor), EditError> {
        if self.block_slice().is_empty() && empty_document(anchor) && empty_document(head) {
            return Ok((anchor.clone(), head.clone()));
        }
        let (start, end) = ordered(anchor, head);
        let first = Point::read(self, start)?;
        let last = Point::read(self, end)?;
        let selection = [
            Cursor {
                block: start.block_index,
                point: &first,
            },
            Cursor {
                block: end.block_index,
                point: &last,
            },
        ];
        let mut changes = Vec::new();
        let mut routes: [Option<(usize, Vec<usize>)>; 2] = [None, None];
        let mut fragments = 0;
        for index in start.block_index..=end.block_index {
            let block = &self.block_slice()[index];
            let Some(node) = block.node.as_ref() else {
                continue;
            };
            if matches!(
                ty(node),
                "annotationStore" | "documentPresentation" | "nativeError"
            ) {
                continue;
            }
            let scope = Restore { index, selection };
            let pieces = scope.node(node, &mut Vec::new());
            if pieces.len() == 1 && pieces[0].node == *node {
                continue;
            }
            for (offset, piece) in pieces.iter().enumerate() {
                for (index, route) in piece.route.iter().enumerate() {
                    if let Some(route) = route {
                        routes[index] = Some((fragments + offset, route.clone()));
                    }
                }
            }
            fragments += pieces.len();
            let output: Vec<_> = pieces.into_iter().map(|piece| piece.node).collect();
            changes.push((block.edit_range(), output));
        }
        if changes.is_empty() {
            return Ok((anchor.clone(), head.clone()));
        }
        let ranges: Vec<(Range<usize>, &[Value])> = changes
            .iter()
            .map(|(range, nodes)| (range.clone(), nodes.as_slice()))
            .collect();
        let edit = project_changes(self, &ranges)?;
        let resolve = |index: usize| {
            let Cursor { block, point } = selection[index];
            let (block, path) = if let Some((fragment, path)) = &routes[index] {
                (edit.indices[*fragment], path.as_slice())
            } else {
                let original = &self.block_slice()[block];
                let byte = edit.unchanged_byte(original.range.start);
                let block = edit
                    .blocks
                    .iter()
                    .position(|block| block.range.start == byte && block.kind == original.kind)?;
                (block, point.path.as_slice())
            };
            let target = node_at(edit.blocks[block].node.as_ref()?, path)?;
            anchor_at(block, path, point.offset, target)
        };
        let a = resolve(0).ok_or_else(selection_error)?;
        let b = resolve(1).ok_or_else(selection_error)?;
        edit.commit(self)?;
        Ok(if anchor == start { (a, b) } else { (b, a) })
    }
}

#[derive(Clone, Copy)]
struct Cursor<'a> {
    block: usize,
    point: &'a Point,
}

impl<'a> Cursor<'a> {
    fn key(self) -> (usize, &'a [usize], usize) {
        (self.block, &self.point.path, self.point.offset)
    }
}

struct Restore<'a> {
    index: usize,
    selection: [Cursor<'a>; 2],
}

struct Piece {
    node: Value,
    route: [Option<Vec<usize>>; 2],
    selected: bool,
}

impl Restore<'_> {
    fn node(&self, node: &Value, path: &mut Vec<usize>) -> Vec<Piece> {
        let (touches, whole) = self.intersection(path);
        if !touches {
            return vec![self.original(node, path, false)];
        }
        if text_block(node) {
            let selected = self.text_selected(node, path);
            let mut piece = self.original(node, path, selected);
            if selected && ty(node) == "heading" {
                piece.node["type"] = "paragraph".into();
                if let Some(attrs) = piece.node["attrs"].as_object_mut() {
                    attrs.remove("level");
                }
            }
            return vec![piece];
        }
        match ty(node) {
            "orderedList" | "bulletList" | "taskList" => self.list(node, path),
            "blockquote" => self.quote(node, path),
            "githubAlert" | "disclosure" if whole => {
                let contents = self.contents(node, path);
                let mut output = unwrap(node, contents, true);
                output.iter_mut().for_each(|piece| piece.selected = true);
                output
            }
            _ if children(node).is_empty() => vec![self.original(node, path, whole)],
            name => {
                let contents = self.contents(node, path);
                let selected = if matches!(
                    name,
                    "githubAlert"
                        | "disclosure"
                        | "table"
                        | "tableCell"
                        | "tableHeader"
                        | "imageCollection"
                        | "imageSlot"
                        | "annotationBody"
                ) {
                    whole
                } else {
                    contents.iter().any(|piece| piece.selected)
                };
                vec![wrap(node.clone(), contents, selected)]
            }
        }
    }

    fn contents(&self, node: &Value, path: &mut Vec<usize>) -> Vec<Piece> {
        let mut output = Vec::new();
        for (index, child) in children(node).iter().enumerate() {
            path.push(index);
            output.extend(self.node(child, path));
            path.pop();
        }
        output
    }

    fn original(&self, node: &Value, path: &[usize], selected: bool) -> Piece {
        let route = self.selection.map(|cursor| {
            (cursor.block == self.index)
                .then_some(cursor.point.path.as_slice())?
                .strip_prefix(path)
                .map(<[usize]>::to_vec)
        });
        Piece {
            node: node.clone(),
            route,
            selected,
        }
    }

    fn intersection(&self, path: &[usize]) -> (bool, bool) {
        let [from, to] = self.selection.map(Cursor::key);
        let mut after = path.to_vec();
        let end = if let Some(last) = after.last_mut() {
            *last += 1;
            (self.index, after.as_slice(), 0)
        } else {
            (self.index + 1, &[][..], 0)
        };
        let begin = (self.index, path, 0);
        let touches = if from == to {
            begin <= from && from < end
        } else {
            from < end && to > begin
        };
        (touches, from != to && from <= begin && to >= end)
    }

    fn text_selected(&self, node: &Value, path: &[usize]) -> bool {
        let [from, to] = self.selection.map(Cursor::key);
        let start = (self.index, path, 0);
        let end = (self.index, path, inline_len(node));
        if from == to {
            start <= from && from <= end
        } else if start == end {
            from <= start && to > start
        } else {
            from < end && to > start
        }
    }

    fn list(&self, list: &Value, path: &mut Vec<usize>) -> Vec<Piece> {
        let mut kept = Vec::new();
        let mut retained = 0;
        let mut output = Vec::new();
        for (index, item) in children(list).iter().enumerate() {
            path.push(index);
            let selected = children(item).iter().enumerate().any(|(i, node)| {
                path.push(i);
                let selected = text_block(node) && self.text_selected(node, path);
                path.pop();
                selected
            });
            let mut content = self.contents(item, path);
            if selected && crate::list_item_body_start(item) != 0 {
                content.remove(0);
            }
            path.pop();
            if selected {
                flush_list(list, &mut kept, &mut retained, &mut output);
                let lifted = unwrap(item, content, true);
                output.extend(unwrap(list, lifted, false));
            } else {
                kept.push(wrap(item.clone(), content, false));
            }
        }
        flush_list(list, &mut kept, &mut retained, &mut output);
        if retained == 0 && !output.is_empty() {
            return unwrap(list, output, true);
        }
        output
    }

    fn quote(&self, quote: &Value, path: &mut Vec<usize>) -> Vec<Piece> {
        let parts = self.contents(quote, path);
        if parts.iter().all(|piece| piece.selected) {
            return unwrap(quote, parts, true);
        }
        let mut shell = quote.clone();
        set_children(&mut shell, Vec::new());
        let mut pending = Vec::new();
        let mut output = Vec::new();
        for piece in parts {
            if piece.selected {
                flush_quote(&mut shell, &mut pending, &mut output);
                output.extend(unwrap(quote, vec![piece], false));
            } else {
                pending.push(piece);
            }
        }
        flush_quote(&mut shell, &mut pending, &mut output);
        output
    }
}

fn wrap(mut node: Value, body: Vec<Piece>, selected: bool) -> Piece {
    let mut route = [None, None];
    let children = body
        .into_iter()
        .enumerate()
        .map(|(index, piece)| {
            for (out, inner) in route.iter_mut().zip(piece.route) {
                if let Some(mut inner) = inner {
                    inner.insert(0, index);
                    *out = Some(inner);
                }
            }
            piece.node
        })
        .collect();
    set_children(&mut node, children);
    Piece {
        node,
        route,
        selected,
    }
}

fn unwrap(node: &Value, mut body: Vec<Piece>, carry: bool) -> Vec<Piece> {
    let mut restored = restore_body_parts(
        node,
        body.iter().map(|piece| piece.node.clone()).collect(),
        carry,
    );
    // Titles and separate annotation anchors are prepended. Existing body
    // nodes still correspond one-to-one to their original text endpoints.
    let existing = restored.split_off(restored.len() - body.len());
    for (piece, node) in body.iter_mut().zip(existing) {
        piece.node = node;
    }
    restored
        .into_iter()
        .map(|node| Piece {
            node,
            route: [None, None],
            selected: true,
        })
        .chain(body)
        .collect()
}

fn flush_list(list: &Value, kept: &mut Vec<Piece>, retained: &mut usize, output: &mut Vec<Piece>) {
    if !kept.is_empty() {
        let shell = retained_list_segment(list, *retained, Vec::new());
        *retained += kept.len();
        output.push(wrap(shell, std::mem::take(kept), false));
    }
}

fn flush_quote(shell: &mut Value, kept: &mut Vec<Piece>, output: &mut Vec<Piece>) {
    if !kept.is_empty() {
        output.push(wrap(shell.clone(), std::mem::take(kept), false));
        if let Some(attrs) = shell["attrs"].as_object_mut() {
            attrs.remove("annotationId");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, RichFormat};

    fn at(document: &Document, text: &str, byte: usize) -> SemanticAnchor {
        document
            .semantic_anchor_at(document.source().find(text).unwrap() + byte)
            .unwrap()
    }

    #[test]
    fn backspace_lifts_only_the_current_row_and_preserves_text_marks_and_history() {
        for source in [
            "- [ ] 前\n- [x] **中**\n- [ ] 后",
            "- 前\n- **中**\n- 后",
            "5. 前\n6. **中**\n7. 后",
        ] {
            let mut doc = Document::open(Format::Markdown, source);
            let start = at(&doc, "中", 0);
            assert!(doc.at_rich_list_item_start(&start));
            assert!(!doc.at_rich_list_item_start(&at(&doc, "中", "中".len())));
            let (a, b) = doc
                .format_rich_selection(&start, &start, RichFormat::LiftListItem)
                .unwrap();
            assert_eq!(a, b);
            assert_eq!(a, at(&doc, "中", 0));
            assert_eq!(a.path, [0]);
            let blocks = doc.block_slice();
            assert_eq!(blocks.len(), 3, "{}", doc.source());
            assert_eq!(
                blocks[1].node.as_ref().unwrap()["content"][0]["marks"][0]["type"],
                "bold"
            );
            for index in [0, 2] {
                assert_eq!(children(blocks[index].node.as_ref().unwrap()).len(), 1);
            }
            if source.starts_with("5.") {
                assert_eq!(blocks[2].node.as_ref().unwrap()["attrs"]["start"], 6);
            }
            let edited = doc.source().to_owned();
            assert!(doc.undo());
            assert_eq!(doc.source(), source);
            assert!(!doc.undo());
            assert!(doc.redo());
            assert_eq!(doc.source(), edited);
        }
    }

    #[test]
    fn backspace_on_an_empty_row_keeps_an_editable_paragraph() {
        for format in [RichFormat::TaskList, RichFormat::BulletList] {
            let mut doc = Document::empty(Format::Markdown);
            let blank = SemanticAnchor::block(0);
            let (start, _) = doc.format_rich_selection(&blank, &blank, format).unwrap();
            assert!(doc.at_rich_list_item_start(&start));
            let (a, b) = doc
                .format_rich_selection(&start, &start, RichFormat::LiftListItem)
                .unwrap();
            assert_eq!(a, b);
            assert_eq!(a, blank);
            assert!(!doc.at_rich_list_item_start(&a));
            doc.replace_rich_selection(&a, &b, "正文").unwrap();
            assert_eq!(doc.source(), "正文");
        }
    }

    #[test]
    fn backspace_renumbers_a_continued_list_beyond_the_current_block() {
        let continuation = crate::authored_block(&serde_json::json!({
            "type": "orderedList", "attrs": {"start": 7, "numbering": "continue"},
            "content": [{"type": "listItem", "content": [{"type": "paragraph",
                "content": [{"type": "text", "text": "继续"}]}]}]
        }));
        for (rows, next) in [("5. 甲\n6. 乙", 6), ("5. 甲\n   - 乙\n6. 丙", 8)] {
            let source = format!("{rows}\n\n间隔\n\n{continuation}");
            let mut doc = Document::open(Format::Markdown, &source);
            let start = at(&doc, "乙", 0);
            let (caret, _) = doc
                .format_rich_selection(&start, &start, RichFormat::LiftListItem)
                .unwrap();
            assert_eq!(caret, at(&doc, "乙", 0));
            let last = doc.block_slice().last().unwrap().node.as_ref().unwrap();
            assert_eq!(last["attrs"]["start"], next);
            assert!(doc.undo());
            assert_eq!(doc.source(), source);
        }
    }

    #[test]
    fn backspace_keeps_the_outer_task_type_and_checked_state_when_outdenting() {
        for (source, checked) in [("- [ ] 父\n  - [x] 子", true), ("- [ ] 父\n  - 子", false)] {
            let mut doc = Document::open(Format::Markdown, source);
            let start = at(&doc, "子", 0);
            let (caret, _) = doc
                .format_rich_selection(&start, &start, RichFormat::LiftListItem)
                .unwrap();
            assert_eq!(caret.path, [1, 0, 0]);
            let rows = children(doc.block_slice()[0].node.as_ref().unwrap());
            assert_eq!(children(&rows[0]).len(), 1);
            assert_eq!(ty(&rows[1]), "taskItem");
            assert_eq!(rows[1]["attrs"]["checked"], checked);
        }
    }

    #[test]
    fn backspace_outdents_a_nested_item_one_level_in_reading_order() {
        let source = "- 父\n  - 甲\n  - 乙\n  - 丙\n- 尾";
        let mut doc = Document::open(Format::Markdown, source);
        let start = at(&doc, "乙", 0);
        let (a, b) = doc
            .format_rich_selection(&start, &start, RichFormat::LiftListItem)
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.path, [1, 0, 0]);
        assert_eq!(a, at(&doc, "乙", 0));
        assert_eq!(at(&doc, "甲", 0).path, [0, 1, 0, 0, 0]);
        assert_eq!(at(&doc, "丙", 0).path, [1, 1, 0, 0, 0]);
        assert_eq!(at(&doc, "尾", 0).path, [2, 0, 0]);
        let (paragraph, _) = doc
            .format_rich_selection(&a, &b, RichFormat::LiftListItem)
            .unwrap();
        assert_eq!(paragraph.path, [0]);
        assert!(doc.undo());
        assert!(doc.undo());
        assert_eq!(doc.source(), source);
    }

    #[test]
    fn mixed_restore_removes_selected_structures_and_preserves_notes_and_selection() {
        let source = "_前段_\n\n## 标题\n\n> 引用\n\n2. 列表一\n3. 列表二\n\n::: explain\n列表说明\n:::\n\n::: tip title=\"提示标题\"\n提示正文\n:::\n\n::: fold title=\"折叠标题\"\n折叠正文\n:::\n\n_后段_";
        let mut document = Document::open(Format::Markdown, source);
        for name in [
            "heading",
            "blockquote",
            "orderedList",
            "githubAlert",
            "disclosure",
        ] {
            assert!(
                document
                    .block_slice()
                    .iter()
                    .any(|block| block.node.as_ref().is_some_and(|node| ty(node) == name)),
                "{name}"
            );
        }
        let start = at(&document, "标题", 0);
        let end = at(&document, "后段", 0);
        let (end, start) = document
            .format_rich_selection(&end, &start, RichFormat::Paragraph)
            .unwrap();
        let from = document.source_byte_at(&start).unwrap();
        let to = document.source_byte_at(&end).unwrap();
        assert_eq!(&document.source()[from..from + "标题".len()], "标题");
        assert_eq!(&document.source()[to..to + "后段".len()], "后段");
        assert!(to > from);
        assert!(document.source().contains("_前段_"));
        assert!(document.source().contains("_后段_"));
        for name in [
            "标题",
            "引用",
            "列表一",
            "列表二",
            "提示标题",
            "提示正文",
            "折叠标题",
            "折叠正文",
        ] {
            let at = at(&document, name, 0);
            assert_eq!(document.rich_paragraph_level(&at), Some(0), "{name}");
        }
        let list = at(&document, "列表一", 0);
        assert!(
            document.block_slice()[list.block_index]
                .node
                .as_ref()
                .unwrap()["attrs"]["annotationId"]
                .is_string()
        );
        assert!(document.source().contains("列表说明"));
        let restored = document.source().to_owned();
        assert!(document.undo());
        assert_eq!(document.source(), source);
        assert!(!document.undo());
        assert!(document.redo());
        assert_eq!(document.source(), restored);
    }

    #[test]
    fn partial_restore_keeps_unselected_list_items_and_quote_children() {
        let source = "5. 保留列表\n6. 还原列表\n\n> 还原引用\n>\n> 保留引用";
        let mut document = Document::open(Format::Markdown, source);
        let start = at(&document, "还原列表", "还".len());
        let end = at(&document, "还原引用", "还原".len());
        document
            .format_rich_selection(&start, &end, RichFormat::Paragraph)
            .unwrap();
        let blocks = document.block_slice();
        let names: Vec<_> = blocks
            .iter()
            .map(|block| ty(block.node.as_ref().unwrap()))
            .collect();
        assert_eq!(
            names,
            ["orderedList", "paragraph", "paragraph", "blockquote"]
        );
        assert_eq!(blocks[0].node.as_ref().unwrap()["attrs"]["start"], 5);
        assert_eq!(children(blocks[0].node.as_ref().unwrap()).len(), 1);
        assert_eq!(children(blocks[3].node.as_ref().unwrap()).len(), 1);
        assert!(document.undo());
        assert_eq!(document.source(), source);
    }
}
