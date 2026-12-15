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
        _ => None,
    };
    let caret = match action {
        RichAction::DeleteBoundaryNode(at) | RichAction::RemoveBoundaryParagraph(at) if !at.path.is_empty() => {
            note.document.remove_nested_boundary_child(&at).map(|(near, after)| {
                for (address, end) in [(Some(near.clone()), after), (near.sibling(if after { 1 } else { -1 }), !after)] {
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
        RichAction::DeleteBoundaryNode(at) => {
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
                for (near, end) in left.map(|near| (near, true)).into_iter().chain(right.map(|near| (near, false))) {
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
        RichAction::DetachImage { at, after } => note
            .document
            .detach_rich_image(&at, after)
            .map(|()| None),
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
