use super::{AnnotationTarget, RichAction};
use crate::tab::LoadedTab;
use noteboard_document::{Document, EditError, SemanticAnchor};
use serde_json::Value;

pub(crate) fn handle_rich_action(loaded: &mut LoadedTab, action: RichAction) -> Result<(), String> {
    let (mut range, replacement) = match action {
        RichAction::History { redo } => {
            let source = loaded
                .block
                .as_mut()
                .map_or(&mut loaded.source, |block| &mut block.source);
            if redo {
                source.redo();
            } else {
                source.undo();
            }
            return loaded.sync_note();
        }
        RichAction::Edit(range) => (range, None),
        RichAction::Replace { range, replacement } => (range, Some(replacement)),
        RichAction::MoveSelection(range) => {
            loaded.source.select_range(range);
            return Ok(());
        }
        RichAction::Rejected(error) => return Err(error),
        RichAction::FollowLink(_) => return Ok(()),
        #[cfg(windows)]
        RichAction::EditImage(_) => return Ok(()),
        RichAction::Navigate(command) => {
            let selection = loaded.source.selection();
            if let Some(note) = &mut loaded.note {
                note.view.navigate(command, selection, &note.document);
            }
            return Ok(());
        }
        RichAction::BookmarkBlock(at) => {
            if let Some(note) = &mut loaded.note
                && let Some(block) = note.document.block_slice().get(at.block_index)
            {
                let command = super::navigation::NavigationAction::Bookmark;
                let range = note.document.rich_subtree_text_range(&at)
                    .and_then(|(a, b)| note.document.source_byte_at(&a).zip(note.document.source_byte_at(&b)))
                    .map_or_else(|| block.range.clone(), |(a, b)| a..b);
                note.view.navigate(command, range, &note.document);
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
    if let Some((edited, new_len)) = loaded.apply_block() {
        if edited.end <= range.start {
            range = (range.start - edited.len() + new_len)..(range.end - edited.len() + new_len);
        } else if edited.start < range.end {
            return loaded.sync_note();
        }
        loaded.sync_note()?;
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

fn apply_semantic_edit(loaded: &mut LoadedTab, action: RichAction) -> Result<(), String> {
    if loaded.apply_block().is_some() {
        loaded.sync_note()?;
        return Err("块源码修改已应用。请重新选择正文编辑位置。".into());
    }
    let Some(note) = &mut loaded.note else {
        return Ok(());
    };
    let revision = note.document.revision();
    let collapse = |caret: SemanticAnchor| Some((caret.clone(), caret));
    let selected = match &action {
        RichAction::PreparedPaste(paste) => paste.selection,
        RichAction::MoveBlocks { plan, .. } => plan.before_selection().and_then(|(from, to)| {
            note.document.source_byte_at(from).zip(note.document.source_byte_at(to))
        }),
        RichAction::NestedBlockEdit { selection: Some((from, to)), .. }
        | RichAction::ToggleOrderedBlocks { selection: (from, to), .. } => note.document.source_byte_at(from).zip(note.document.source_byte_at(to)),
        RichAction::ReplaceSelection { from, to, .. }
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
        _ => None,
    };
    let caret = match action {
        RichAction::InsertBelow(anchor) => note
            .document
            .insert_rich_paragraph_after(&anchor)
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
        RichAction::RewriteBlock {
            range,
            expected,
            replacement,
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
            .edit_numbering(&from, &to, operation)
            .map(collapse),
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
    if let Some((range, text)) = note.document.take_latest_edit(revision) {
        if let Some((from, to)) = selected {
            loaded.source.select_range(from..to);
        }
        loaded.source.replace(range, &text);
    }
    if let Some((anchor, head)) = caret {
        if let Some((anchor, head)) = note
            .document
            .source_byte_at(&anchor)
            .zip(note.document.source_byte_at(&head))
        {
            loaded.source.select_range(anchor..head);
        }
        note.view
            .restore_selection(loaded.source.revision(), (anchor, head));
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
