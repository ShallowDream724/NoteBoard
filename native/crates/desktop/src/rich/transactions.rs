use super::{AnnotationTarget, RichAction, placement::Options};
use crate::tab::{LoadedTab, Note};
use noteboard_document::{Document, EditError, PlaceTarget, SemanticAnchor, WritingFocus, WritingOutcome};
use serde_json::Value;
use std::ops::Range;

#[cfg(test)]
#[path = "list_keyboard_tests.rs"]
mod list_keyboard_tests;

impl LoadedTab {
    pub(crate) fn replay_editor_history(&mut self, redo: bool) {
        let source = self.block.as_mut().map_or(&mut self.source, |block| &mut block.source);
        let changed = if redo { source.redo() } else { source.undo() };
        if changed && self.block.is_none() && let Some(note) = &mut self.note {
            // The rich document may be synchronized on the next frame. Tie the
            // focus request to this snapshot, never to a later edit or click.
            note.view.history_revision = Some(self.source.revision());
        }
    }

    pub(crate) fn pending_source_edit(&self) -> bool {
        self.note.as_ref().is_some_and(|note| {
            note.view.source_draft.as_ref().is_some_and(|draft| draft.changed(&note.document))
        })
    }

    pub(crate) fn finish_block_edit(&mut self) -> Result<(), String> {
        finish_source(self).map(|_| ())
    }
}

// Source panels can change the block count. Resolve the clicked block by its shifted
// source position before reusing its child path, even when several blocks look alike.
pub(crate) fn switch_block(loaded: &mut LoadedTab, at: &mut SemanticAnchor) -> Result<(), String> {
    let stale = "所选块已变化";
    let document = &loaded.note.as_ref().ok_or(stale)?.document;
    let mut start = document.block_slice().get(at.block_index).ok_or(stale)?.range.start;
    let kind = super::kind(document.rich_subtree_node(at).ok_or(stale)?).to_owned();
    if let Some((edited, len)) = finish_source(loaded)? {
        if edited.end <= start {
            start = start - edited.len() + len;
        }
        let document = &loaded.note.as_ref().ok_or(stale)?.document;
        at.block_index = document.block_slice().binary_search_by_key(&start, |b| b.range.start)
            .map_err(|_| stale)?;
        if !document.rich_subtree_node(at).is_some_and(|node| super::kind(node) == kind) {
            return Err(stale.into());
        }
    }
    Ok(())
}

fn finish_source(loaded: &mut LoadedTab) -> Result<Option<(Range<usize>, usize)>, String> {
    if let Some(note) = &mut loaded.note {
        note.view.leaving_source = false;
    }
    let selection = loaded.source.selection();
    let backwards = loaded.source.caret() == selection.start;
    let (range, len) = if let Some(change) = loaded.apply_block() {
        loaded.sync_note()?;
        change
    } else {
        let Some(note) = &mut loaded.note else { return Ok(None) };
        let Some(draft) = &note.view.source_draft else { return Ok(None) };
        let Some(action) = draft.commit(&note.document)? else {
            note.view.source_draft = None;
            return Ok(None);
        };
        let range = note.document.block_slice()[draft.block].range.clone();
        let outside = note.document.source().len() - range.len();
        // Keep the original draft mounted until the document accepts the rewrite.
        write_semantic_edit(loaded, action)?;
        let note = loaded.note.as_mut().unwrap();
        note.view.source_draft = None;
        (range, note.document.source().len().saturating_sub(outside))
    };
    let shift = |byte: usize| {
        if byte >= range.end { byte - range.len() + len } else { byte }
    };
    if selection.end <= range.start || selection.start >= range.end {
        let (start, end) = (shift(selection.start), shift(selection.end));
        loaded.source.select_range(if backwards { end..start } else { start..end });
    }
    Ok(Some((range, len)))
}

pub(crate) fn handle_rich_action(loaded: &mut LoadedTab, action: RichAction) -> Result<(), String> {
    let (mut range, replacement) = match action {
        RichAction::BeginSource(mut at) => {
            switch_block(loaded, &mut at)?;
            let note = loaded.note.as_mut().unwrap();
            let draft = super::rendered_blocks::Draft::open(&note.document, &at)
                .ok_or("所选块已变化")?;
            note.view.editor.clear_selection();
            note.view.caption_draft = None;
            note.view.source_draft = Some(draft);
            return Ok(());
        }
        RichAction::BeginCaption(mut at) => {
            switch_block(loaded, &mut at)?;
            let note = loaded.note.as_mut().unwrap();
            note.view.open_caption(&note.document, at);
            return Ok(());
        }
        RichAction::FinishSource => return loaded.finish_block_edit(),
        RichAction::History { redo } => {
            loaded.replay_editor_history(redo);
            return loaded.sync_note();
        }
        RichAction::Rearrange(target) => return rearrange(loaded, target),
        RichAction::Edit(range) => (range, None),
        RichAction::Replace { range, replacement } => (range, Some(replacement)),
        RichAction::MoveSelection(range) => {
            loaded.source.select_range(range);
            if let Some(note) = &mut loaded.note {
                note.view.leaving_source = loaded.block.is_some() || note.view.source_draft.is_some();
            }
            return Ok(());
        }
        RichAction::Rejected(error) => return Err(error),
        // The app reads and stages the files first, then sends `Place`.
        RichAction::PlaceItems { .. } => return Err("图片尚未读取。".into()),
        RichAction::FollowLink(_) => return Ok(()),
        #[cfg(windows)]
        RichAction::EditImage(_) => return Ok(()),
        RichAction::Navigate(command) => {
            let selection = loaded.source.selection();
            if let Some(note) = &mut loaded.note {
                let selection = if matches!(command, super::navigation::NavigationAction::Bookmark) {
                    note.view.bookmark_selection(&note.document).unwrap_or(selection)
                } else {
                    selection
                };
                note.view.navigate(command, selection, &note.document);
            }
            return Ok(());
        }
        RichAction::BookmarkBlock(at) => {
            if let Some(note) = &mut loaded.note {
                note.view.navigation.toggle_block_bookmark(&note.document, at.block_index);
            }
            return Ok(());
        }
        RichAction::ToggleSelectionBookmark(range) => {
            if let Some(note) = &mut loaded.note {
                note.view.navigation.toggle_range_bookmark(&note.document, range);
            }
            return Ok(());
        }
        RichAction::BeginInsert { from, to, kind } => {
            if let Some(note) = &mut loaded.note {
                note.view.queue_insert(&note.document, from, to, kind);
            }
            return Ok(());
        }
        RichAction::OpenAnnotation(target) => {
            return if let Some(note) = &mut loaded.note {
                note.view.open_annotation(&note.document, target)
            } else {
                Ok(())
            };
        }
        action @ (RichAction::SaveAnnotation { .. } | RichAction::RemoveAnnotation(_)) => {
            let result = apply_semantic_edit(loaded, action);
            if let Some(note) = &mut loaded.note {
                note.view.complete_annotation(&result);
            }
            return result;
        }
        action => return apply_semantic_edit(loaded, action),
    };
    if replacement.is_none()
        && let Some(draft) = &mut loaded.block
        && draft.range == range
    {
        draft.focus = true;
        return Ok(());
    }
    if let Some((edited, new_len)) = finish_source(loaded)? {
        if edited.end <= range.start {
            range = (range.start - edited.len() + new_len)..(range.end - edited.len() + new_len);
        } else if edited.start < range.end {
            return Err("所选块已变化".into());
        }
    }
    if let Some(replacement) = replacement {
        loaded.source.replace(range, &replacement);
    } else if let Some(text) = loaded
        .note
        .as_ref()
        .and_then(|note| note.document.source().get(range.clone()))
        .map(str::to_owned)
    {
        loaded.open_block(range, &text, "markdown");
    }
    Ok(())
}

fn apply_semantic_edit(loaded: &mut LoadedTab, mut action: RichAction) -> Result<(), String> {
    // Controls such as task checkboxes can edit a block without first moving the
    // caret. Commit deferred diagram text before another rewrite can invalidate it.
    let diagram = loaded.note.as_ref().and_then(|note| note.view.source_draft.as_ref())
        .is_some_and(super::rendered_blocks::Draft::is_diagram);
    if (diagram || loaded.block.is_some()) && let RichAction::RewriteBlock { range, .. } = &mut action {
        if let Some((edited, len)) = finish_source(loaded)? && edited.end <= range.start {
            *range = (range.start - edited.len() + len)..(range.end - edited.len() + len);
        }
    } else if diagram {
        finish_source(loaded)?;
    } else if loaded.block.is_some()
        && let RichAction::ReplaceSelection { from, to, .. }
            | RichAction::WriteText { from, to, .. }
            | RichAction::BreakSelection { from, to, .. }
            | RichAction::PasteSelection { from, to, .. } = &mut action
        && from.block_index == to.block_index
    {
        switch_block(loaded, from)?;
        to.block_index = from.block_index;
    } else if loaded.block.is_some() && let RichAction::WritingEnter(at) = &mut action {
        switch_block(loaded, at)?;
    } else if loaded.apply_block().is_some() {
        loaded.sync_note()?;
        return Err("块源码修改已应用。请重新选择正文编辑位置。".into());
    }
    write_semantic_edit(loaded, action)
}

// A menu or a block handle can edit an entirely different part of the note
// from the current selection. Resolve its scope before rewriting the tree.
fn structural_target(document: &Document, action: &RichAction) -> Option<SemanticAnchor> {
    match action {
        RichAction::RewriteBlock { range, path, .. } => {
            let index = document.anchor_at(range.start)?.block_index;
            Some(SemanticAnchor { block_index: index, path: path.clone(), byte_in_value: 0 })
        }
        RichAction::BlockEdit { range, .. } => Some(SemanticAnchor::block(range.start)),
        RichAction::NestedBlockEdit { parent, range, .. } => {
            let mut at = parent.clone();
            at.path.push(range.start);
            Some(at)
        }
        RichAction::Container { index, path, .. } | RichAction::Table { index, path, .. } => {
            let mut at = SemanticAnchor { block_index: *index, path: path.clone(), byte_in_value: 0 };
            if let RichAction::Table { operation, .. } = action
                && let Some(cell) = super::table::edit_cell(document.rich_subtree_node(&at)?, operation)
            {
                at.path.extend(cell);
            }
            Some(at)
        }
        RichAction::InsertBelow(at) | RichAction::WrapBlockInCallout(at)
        | RichAction::InsertContainer { anchor: at, .. }
        | RichAction::CompleteCallout { anchor: at, .. }
        | RichAction::DeleteBoundaryNode { at, .. } | RichAction::RemoveBoundaryParagraph(at) => Some(at.clone()),
        _ => None,
    }
}

fn local_selection(note: &Note, target: &SemanticAnchor) -> Option<(SemanticAnchor, SemanticAnchor)> {
    let doc = &note.document;
    let block = doc.block_slice().get(target.block_index)?;
    let node = doc.rich_subtree_node(target)?;
    let folded = super::kind(node) == "disclosure"
        && !note.view.scroll.disclosures.get(block.range.start, &target.path).expanded
            .unwrap_or_else(|| node["attrs"]["open"].as_bool().unwrap_or(true));
    let inside = |at: &SemanticAnchor| at.block_index == target.block_index
        && at.path.starts_with(&target.path) && doc.source_byte_at(at).is_some();
    if !folded && let Some((a, b)) = note.view.editor.selection() && inside(a) && inside(b) {
        return Some((a.clone(), b.clone()));
    }
    let first = doc.rich_subtree_text_range(target).map(|(at, _)| at);
    let caret = if folded || first.is_none() {
        // Keep a closed container closed when it has an adjacent writing
        // position. With no such neighbor, reveal its own body on replay.
        [-1, 1].into_iter().find_map(|step| {
            let near = target.sibling(step)?;
            if noteboard_document::Block::is_structural_node(doc.rich_subtree_node(&near)?) {
                return None;
            }
            let (start, end) = doc.rich_subtree_text_range(&near)?;
            Some(if step < 0 { end } else { start })
        }).or(first)
    } else {
        first
    }.or_else(|| doc.source_byte_at(target).map(|_| target.clone()))?;
    Some((caret.clone(), caret))
}

/// Only the source editor owns the undo entry. Re-resolve the original
/// addresses in its previous snapshot, then replace the redo branch in one edit.
fn rearrange(loaded: &mut LoadedTab, target: PlaceTarget) -> Result<(), String> {
    let Some(last) = loaded.note.as_mut().and_then(|note| note.view.placement.options.take()) else {
        return Ok(());
    };
    if loaded.source.revision() != last.revision
        || loaded.source.history_order(false) != Some(last.order)
        || loaded.block.is_some()
        || loaded.pending_source_edit()
        || !last.offers(&target)
    {
        return Ok(());
    }
    if !loaded.source.undo() {
        return Ok(());
    }
    let before = loaded.source.revision();
    let result = loaded.sync_note().and_then(|()| {
        write_semantic_edit(loaded, RichAction::Place {
            source: last.source, target, anchor: Some(last.anchor),
        })
    });
    // A rejected or stationary placement left the previous edit on the redo stack.
    if loaded.source.revision() == before {
        loaded.source.redo();
        loaded.sync_note()?;
    }
    result
}

fn write_semantic_edit(loaded: &mut LoadedTab, action: RichAction) -> Result<(), String> {
    let Some(note) = &mut loaded.note else {
        return Ok(());
    };
    let mut revision = note.document.revision();
    let collapse = |caret: SemanticAnchor| Some((caret.clone(), caret));
    let deletes_block = matches!(action, RichAction::DeleteBoundaryNode { .. });
    let prefer_right = matches!(&action, RichAction::DeleteBoundaryNode { at, from: Some(from) }
        if from.block_index > at.block_index
            || from.block_index == at.block_index && !from.path.starts_with(&at.path) && from.path > at.path);
    let target = structural_target(&note.document, &action);
    let table_cells = matches!(&action, RichAction::Table { path, .. }
        if target.as_ref().is_some_and(|at| at.path.len() > path.len()));
    let rewrite = matches!(action, RichAction::RewriteBlock { replacement: Some(_), .. });
    let rebind = table_cells || rewrite || matches!(action, RichAction::Container { .. });
    let mut selected = match &action {
        RichAction::PreparedPaste(paste) => paste.selection,
        RichAction::MoveBlocks { plan, .. } => plan.before_selection().and_then(|(from, to)| {
            note.document.source_byte_at(from).zip(note.document.source_byte_at(to))
        }),
        RichAction::NestedBlockEdit { selection: Some((from, to)), .. }
        | RichAction::ToggleOrderedBlocks { selection: (from, to), .. } => note.document.source_byte_at(from).zip(note.document.source_byte_at(to)),
        RichAction::ReplaceSelection { from, to, .. }
        | RichAction::WriteText { from, to, .. }
        | RichAction::BreakSelection { from, to, .. }
        | RichAction::InsertCommandBlock { from, to, .. }
        | RichAction::PasteSelection { from, to, .. }
        | RichAction::Numbering { from, to, .. }
        | RichAction::FormatSelection { from, to, .. }
        | RichAction::SaveAnnotation {
            target: AnnotationTarget::Selection(from, to),
            ..
        } => note
            .document
            .source_byte_at(from)
            .zip(note.document.source_byte_at(to)),
        RichAction::JoinPreviousList(at) | RichAction::WritingEnter(at) => {
            note.document.source_byte_at(at).map(|byte| (byte, byte))
        }
        RichAction::DeleteBoundaryNode { from: Some(from), .. } => {
            note.document.source_byte_at(from).map(|byte| (byte, byte))
        }
        _ => target.as_ref().and_then(|at| local_selection(note, at))
            .and_then(|(a, b)| note.document.source_byte_at(&a).zip(note.document.source_byte_at(&b))),
    };
    // A file can finish downloading after the reader has moved on. Keep
    // their current selection through the edit instead of following the drop.
    let media_count = super::placement::media_count(&action);
    let paste_origin = if media_count > 0 { note.view.placement.paste_origin.take() } else { None };
    let background_drop = matches!(&action, RichAction::Place { anchor: Some(anchor), .. }
        if !note.view.placement.still_at_drop(*anchor))
        || paste_origin.is_some_and(|at| !note.view.placement.still_at_drop(at));
    let placement = match &action {
        RichAction::Place { source, target, anchor: Some(anchor) }
            if !background_drop && Options::available(&note.document, source, target) =>
        {
            Some((source.clone(), target.clone(), *anchor))
        }
        _ => None,
    };
    let mut dropped = None;
    let mut focus = WritingFocus::Text;
    let mut caret = match action {
        RichAction::DeleteBoundaryNode { at, .. } | RichAction::RemoveBoundaryParagraph(at) if !at.path.is_empty() => {
            note.document.remove_nested_boundary_child(&at).map(|(near, after)| {
                let mut neighbors = [(Some(near.clone()), after), (near.sibling(if after { 1 } else { -1 }), !after)];
                if prefer_right && after {
                    neighbors.reverse();
                }
                for (address, end) in neighbors {
                    if let Some(address) = address && let Some(node) = note.document.rich_subtree_node(&address)
                        && !noteboard_document::Block::is_structural_node(node)
                        && let Some((first, last)) = note.document.rich_subtree_text_range(&address) {
                        return collapse(if end { last } else { first });
                    }
                }
                note.view.editor.restore_boundary((near, after));
                None
            })
        }
        RichAction::DeleteBoundaryNode { at, .. } => {
            let index = at.block_index;
            let start = note.document.block_slice().get(index)
                .ok_or_else(|| "所选块已变化".to_owned())?.range.start;
            note.document.edit_rich_blocks(index..index + 1, noteboard_document::BlockEdit::Delete).map(|empty| {
                if let Some(at) = empty { return collapse(at); }
                let blocks = note.document.block_slice();
                let split = blocks.partition_point(|block| block.range.start < start);
                let visible = |(_, b): &(usize, &noteboard_document::Block)| b.node.as_ref().is_some_and(|n|
                    !matches!(super::kind(n), "documentPresentation" | "annotationStore"));
                let left = blocks[..split].iter().enumerate().rev().find(visible);
                let right = blocks.iter().enumerate().skip(split).find(visible);
                let mut neighbors = [left.map(|near| (near, true)), right.map(|near| (near, false))];
                if prefer_right {
                    neighbors.reverse();
                }
                for (near, end) in neighbors.into_iter().flatten() {
                    if !near.1.is_structural_block()
                        && let Some((first, last)) = note.document.rich_block_text_range(near.0) {
                        return collapse(if end { last } else { first });
                    }
                }
                if let Some(gap) = left.map(|(i, _)| (i, true)).or_else(|| right.map(|(i, _)| (i, false))) {
                    note.view.editor.restore_boundary((SemanticAnchor::block(gap.0), gap.1));
                }
                None
            })
        }
        RichAction::RemoveBoundaryParagraph(at) => {
            note.document.remove_empty_boundary_paragraph(at.block_index).map(|(index, after)| {
                note.view.editor.restore_boundary((SemanticAnchor::block(index), after));
                None
            })
        }
        RichAction::PasteAtBoundary { at, after, nodes, fallback } => {
            note.document.paste_at_rich_boundary(&at, after, &nodes, &fallback).map(collapse)
        }
        RichAction::WriteAtBoundary { at, after, text, slash } => {
            note.document.write_at_rich_boundary(&at, after, if slash { "" } else { &text }).map(|at| {
                if slash { note.view.editor.open_slash(&at, &text); }
                collapse(at)
            })
        }
        RichAction::InsertCommandBlock { from, to, node } => {
            let inline = super::kind(&node) == "paragraph";
            let math = inline || super::kind(&node) == "mathBlock";
            let inserted = if inline {
                note.document.replace_rich_selection_with_nodes(&from, &to, &[node])
            } else {
                note.document.insert_rich_command_block(&from, &to, node)
            };
            inserted.map(|at| {
                if math {
                    let start = note.document.block_slice()[at.block_index].range.start;
                    let mut draft = super::rendered_blocks::Draft::inserted_math(&at, start);
                    if inline { draft.inline = Some(super::selection::FormulaEditor::new("")); }
                    note.view.source_draft = Some(draft);
                    collapse(at)
                } else {
                    note.document.rich_subtree_text_range(&at).and_then(|(first, _)| collapse(first))
                }
            })
        }
        RichAction::InsertBelow(anchor) => note
            .document
            .insert_rich_paragraph_after(&anchor)
            .map(collapse),
        RichAction::JoinPreviousList(at) => note.document.join_previous_list(&at).map(collapse),
        RichAction::TypeListMarker { at, text } => {
            // Keep the literal in source history so Ctrl+Z cancels just the input rule.
            if let Some(byte) = note.document.source_byte_at(&at) {
                loaded.source.select_range(byte..byte);
            }
            let typed = note.document.replace_rich_selection(&at, &at, &text)
                .map_err(|error| error.to_string())?;
            if let Some((range, replacement)) = note.document.take_latest_edit(revision) {
                loaded.source.replace(range, &replacement);
            }
            revision = note.document.revision();
            selected = note.document.source_byte_at(&typed).map(|byte| (byte, byte));
            note.document.complete_rich_list_marker(&typed).map(collapse)
        }
        RichAction::WriteText { from, to, text, continuing } => {
            let typed = note.document.replace_rich_selection(&from, &to, &text)
                .map_err(|error| error.to_string())?;
            if let Some((range, replacement)) = note.document.take_latest_edit(revision) {
                if let Some((from, to)) = selected {
                    loaded.source.select_range(from..to);
                }
                loaded.source.replace(range, &replacement);
            }
            revision = note.document.revision();
            selected = note.document.source_byte_at(&typed).map(|byte| (byte, byte));
            if let Ok(Some(WritingOutcome { caret, focus: target })) = note.document.complete_writing_text(&typed, &text) {
                note.view.editor.writing.clear();
                if target == WritingFocus::Text {
                    note.view.editor.offer_style_tip(&note.document, &caret);
                }
                focus = target;
                Ok(collapse(caret))
            } else {
                let caret = note.view.editor.writing.record(&note.document, typed, &text, continuing);
                Ok(collapse(caret))
            }
        }
        RichAction::WritingEnter(at) => {
            note.view.editor.writing.clear();
            if let Ok(Some(WritingOutcome { caret, focus: target })) = note.document.complete_writing_block(&at) {
                focus = target;
                Ok(collapse(caret))
            } else {
                note.document.break_rich_selection(&at, &at, false).map(collapse)
            }
        }
        RichAction::BreakSelection { from, to, soft } => note
            .document
            .break_rich_selection(&from, &to, soft)
            .map(collapse),
        RichAction::BlockEdit { range, operation } => note
            .document
            .edit_rich_blocks(range, operation)
            .map(|caret| caret.and_then(collapse)),
        RichAction::NestedBlockEdit { parent, range, operation, selection } => note.document
            .edit_rich_children(&parent, range, operation, selection.as_ref()),
        RichAction::MoveBlocks { plan, target, after } => {
            note.document.move_rich_blocks(plan, &target, after).map(|moved| {
                moved.map(|moved| {
                    note.view.rebase_heading_move(&note.document, &moved.headings);
                    moved.selection
                })
            })
        }
        RichAction::Place { source, target, anchor } => note.document.place_rich_media(source, target)
            .map(|image| {
                dropped = anchor.map(|anchor| (anchor, image));
                None
            }),
        RichAction::ConfirmPlace { source, target, .. } => {
            let anchor = note.view.media_target_anchor(&target);
            note.document.place_rich_media(source, target).map(|image| {
                dropped = anchor.map(|anchor| (anchor, image));
                None
            })
        }
        RichAction::RewriteBlock {
            range,
            expected,
            replacement,
            ..
        } => note
            .document
            .rewrite_rich_block(range, &expected, replacement)
            .map(|()| None),
        RichAction::ReplaceSelection { from, to, text } => note
            .document
            .replace_rich_selection(&from, &to, &text)
            .map(collapse),
        RichAction::PasteSelection {
            from,
            to,
            nodes,
            fallback,
        } => paste_nodes(&mut note.document, &from, &to, &nodes, &fallback).map(collapse),
        RichAction::PreparedPaste(paste) => {
            let caret = paste.caret;
            note.document
                .adopt_projected_edit(paste.revision, paste.document)
                .map(|()| collapse(caret))
        }
        RichAction::Table {
            index,
            path,
            operation,
        } => note
            .document
            .edit_table(index, &path, operation)
            .map(|()| None),
        RichAction::InsertContainer { anchor, kind } => note
            .document
            .insert_rich_container(&anchor, kind)
            .map(collapse),
        RichAction::WrapBlockInCallout(anchor) => note
            .document
            .wrap_block_in_callout(&anchor)
            .map(collapse),
        RichAction::CompleteCallout { anchor, kind } => note
            .document
            .complete_callout_marker(&anchor, kind)
            .map(collapse),
        RichAction::Container {
            index,
            path,
            expected,
            operation,
        } => note
            .document
            .edit_container(index, &path, expected, operation)
            .map(|caret| caret.and_then(collapse)),
        RichAction::Numbering {
            from,
            to,
            operation,
        } => note
            .document
            .edit_numbering_selection(&from, &to, operation)
            .map(Some),
        RichAction::ToggleOrderedBlocks { blocks, selection } => note
            .document
            .toggle_ordered_blocks(&blocks, &selection),
        RichAction::FormatSelection { from, to, format }
            if from == to && format.is_typing_style() =>
        {
            note.view.apply_pending_style(&note.document, &to, &format);
            Ok(None)
        }
        RichAction::FormatSelection { from, to, format } => note
            .document
            .format_rich_selection(&from, &to, format)
            .map(Some),
        RichAction::SaveAnnotation {
            target: AnnotationTarget::Selection(from, to),
            content,
        } => note
            .document
            .create_rich_annotation_with_nodes(&from, &to, &content)
            .map(collapse),
        RichAction::SaveAnnotation {
            target: AnnotationTarget::Existing(id),
            content,
        } => note
            .document
            .update_rich_annotation_with_nodes(&id, &content)
            .map(|()| None),
        RichAction::RemoveAnnotation(id) => {
            note.document.remove_rich_annotation(&id).map(|()| None)
        }
        _ => unreachable!("only semantic operations are routed here"),
    }
    .map_err(|error| error.to_string())?;
    if let Some(origin) = paste_origin && let Some((_, head)) = &caret
        && let Some(image) = super::placement::pasted_image(&note.document, head, media_count) {
        dropped = Some((origin, image));
    }
    if background_drop {
        selected = None;
        caret = None;
    }
    if let Some((range, text)) = note.document.take_latest_edit(revision) {
        if let Some((from, to)) = selected {
            loaded.source.select_range(from..to);
        }
        let previous = background_drop.then(|| (loaded.source.selection(), loaded.source.caret()));
        if loaded.source.replace(range, &text) {
            note.view.editor.suppress_delete_repeat = deletes_block;
            if let Some((previous, head)) = previous {
                let anchor = if previous.start == head { previous.end } else { previous.start };
                let rebase = |byte| note.document.rebase_source_byte(revision, byte);
                if let Some((a, b)) = rebase(anchor).zip(rebase(head)) {
                    loaded.source.select_range(a..b);
                    note.view.revealed_focus = note.document.semantic_anchor_at(b).map(|at| at.block_index);
                } else {
                    note.view.editor.clear_selection();
                }
            } else if let Some((anchor, image)) = dropped {
                note.view.finish_drop(anchor, image, loaded.source.revision());
            }
            note.view.placement.options = placement.and_then(|(source, target, anchor)| {
                let order = loaded.source.history_order(false)?;
                Some(Options::new(source, target, anchor, loaded.source.revision(), order))
            });
        }
        if rebind && caret.is_none() && let Some(target) = &target {
            caret = local_selection(note, target);
        }
    }
    if let Some((anchor, head)) = caret {
        if let Some((anchor, head)) = note
            .document
            .source_byte_at(&anchor)
            .zip(note.document.source_byte_at(&head))
        {
            loaded.source.select_range(anchor..head);
        }
        match focus {
            WritingFocus::Code => {
                note.view.editor.clear_selection();
                note.view.editor.writing.code_focus = Some(head);
                return Ok(());
            }
            WritingFocus::Boundary => {
                note.view.editor.restore_boundary((head, true));
                return Ok(());
            }
            WritingFocus::BlockMath | WritingFocus::InlineMath(_) => {
                let mut draft = super::rendered_blocks::Draft::open(&note.document, &head);
                if focus == WritingFocus::BlockMath && let Some(draft) = &mut draft {
                    draft.input_handoff = true;
                    note.view.editor.clear_selection();
                }
                if let WritingFocus::InlineMath(delimiter) = focus
                    && let Some(editor) = draft.as_mut().and_then(|draft| draft.inline.as_mut())
                {
                    editor.close_on(delimiter);
                }
                note.view.leaving_source = false;
                note.view.source_draft = draft;
                if focus == WritingFocus::BlockMath {
                    return Ok(());
                }
            }
            WritingFocus::AfterInline => note.view.editor.writing.leave_inline(&note.document, &head),
            WritingFocus::Text => {}
        }
        // A live formula, caption or code editor owns its own keyboard focus.
        // Keep the document history local without taking focus from that editor.
        if !rewrite && (!table_cells || note.view.editor.selection().is_some()) {
            note.view.restore_selection(loaded.source.revision(), (anchor, head));
        }
    }
    Ok(())
}

pub(super) fn paste_nodes(
    document: &mut Document,
    from: &SemanticAnchor,
    to: &SemanticAnchor,
    nodes: &[Value],
    fallback: &str,
) -> Result<SemanticAnchor, EditError> {
    document
        .replace_rich_selection_with_nodes(from, to, nodes)
        .or_else(|error| {
            if fallback.is_empty() {
                Err(error)
            } else {
                document.replace_rich_selection(from, to, fallback)
            }
        })
}
