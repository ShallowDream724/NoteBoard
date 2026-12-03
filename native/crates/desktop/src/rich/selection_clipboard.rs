use std::{
    path::Path,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use cpui::Ui;
use noteboard_clipboard::{DecodedPaste, Snapshot};
use noteboard_document::{Document, SemanticAnchor};

use super::RichAction;

pub(in crate::rich) fn copy(
    ui: &mut Ui<'_>,
    document: &Document,
    from: &SemanticAnchor,
    to: &SemanticAnchor,
    document_path: Option<&Path>,
) -> Result<bool, String> {
    let nodes = document
        .rich_selection_slice(from, to)
        .map_err(|error| error.to_string())?;
    if nodes.is_empty() {
        return Ok(false);
    }
    let plain = document
        .rich_selection_text(from, to)
        .map_err(|error| error.to_string())?;
    write(ui, plain, &nodes, document_path)?;
    Ok(true)
}

pub(in crate::rich) fn write(
    ui: &mut Ui<'_>,
    plain: String,
    nodes: &[serde_json::Value],
    document_path: Option<&Path>,
) -> Result<(), String> {
    #[cfg(windows)]
    if let Some(owner) = crate::platform::window_handle() {
        noteboard_clipboard::write_document_slice(owner as usize, &plain, nodes, document_path)
            .map_err(|error| format!("复制失败：{error}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    let _ = (document_path, nodes);
    ui.copy_text(plain);
    Ok(())
}

pub(super) struct PendingPaste {
    revision: u64,
    receiver: Receiver<Result<Option<PreparedPaste>, String>>,
}

pub(crate) struct PreparedPaste {
    pub revision: u64,
    pub document: Document,
    pub selection: Option<(usize, usize)>,
    pub caret: SemanticAnchor,
}

pub(super) fn paste(
    pending: &mut Option<PendingPaste>,
    ui: &Ui<'_>,
    document: &Document,
    from: SemanticAnchor,
    to: SemanticAnchor,
    plain: String,
    document_path: Option<&Path>,
) -> Option<RichAction> {
    if pending.is_some() {
        return Some(RichAction::Rejected("正在处理上一次粘贴。".into()));
    }
    if document.rich_selection_uses_plain_text(&from, &to) {
        return (!plain.is_empty()).then_some(RichAction::ReplaceSelection {
            from,
            to,
            text: plain,
        });
    }
    let snapshot = match Snapshot::capture(plain) {
        Ok(snapshot) => snapshot,
        Err(error) => return Some(RichAction::Rejected(format!("无法读取剪贴板：{error}"))),
    };
    if !snapshot.is_large() {
        return apply(from, to, snapshot.decode(document_path));
    }
    let destination = document_path.map(Path::to_path_buf);
    let source = document.source().to_owned();
    let revision = document.revision();
    let waker = ui.waker();
    let (send, receiver) = channel();
    let task = std::thread::Builder::new()
        .name("noteboard-paste".into())
        .spawn(move || {
            let action = prepare(
                source,
                revision,
                from,
                to,
                snapshot.decode(destination.as_deref()),
            );
            if send.send(action).is_ok() {
                waker.wake();
            }
        });
    if let Err(error) = task {
        return Some(RichAction::Rejected(format!("无法启动剪贴板处理：{error}")));
    }
    *pending = Some(PendingPaste { revision, receiver });
    None
}

pub(super) fn complete(
    pending: &mut Option<PendingPaste>,
    document: &Document,
) -> Option<RichAction> {
    let request = pending.as_mut()?;
    let result = match request.receiver.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("剪贴板处理已中断。".into()),
    };
    let request = pending.take().expect("pending clipboard request");
    if request.revision != document.revision() {
        return Some(RichAction::Rejected(
            "文档已变化，请在目标位置重新粘贴。".into(),
        ));
    }
    match result {
        Ok(paste) => paste.map(|paste| RichAction::PreparedPaste(Box::new(paste))),
        Err(error) => Some(RichAction::Rejected(error)),
    }
}

fn prepare(
    source: String,
    revision: u64,
    from: SemanticAnchor,
    to: SemanticAnchor,
    decoded: std::io::Result<DecodedPaste>,
) -> Result<Option<PreparedPaste>, String> {
    let Some(action) = apply(from.clone(), to.clone(), decoded) else {
        return Ok(None);
    };
    let mut document = Document::from_markdown_source(source);
    let selection = document
        .source_byte_at(&from)
        .zip(document.source_byte_at(&to));
    let caret = match action {
        RichAction::PasteSelection {
            nodes, fallback, ..
        } => super::super::transactions::paste_nodes(&mut document, &from, &to, &nodes, &fallback),
        RichAction::ReplaceSelection { text, .. } => {
            document.replace_rich_selection(&from, &to, &text)
        }
        RichAction::Rejected(error) => return Err(error),
        _ => unreachable!("clipboard decoding yields only paste actions"),
    }
    .map_err(|error| error.to_string())?;
    Ok(Some(PreparedPaste {
        revision,
        document,
        selection,
        caret,
    }))
}

fn apply(
    from: SemanticAnchor,
    to: SemanticAnchor,
    result: std::io::Result<DecodedPaste>,
) -> Option<RichAction> {
    match result {
        Ok(DecodedPaste {
            plain,
            nodes: Some(nodes),
            structured,
        }) => Some(RichAction::PasteSelection {
            from,
            to,
            nodes,
            fallback: if structured { String::new() } else { plain },
        }),
        Ok(DecodedPaste {
            plain, nodes: None, ..
        }) if !plain.is_empty() => Some(RichAction::ReplaceSelection {
            from,
            to,
            text: plain,
        }),
        Ok(_) => None,
        Err(error) => Some(RichAction::Rejected(format!("无法粘贴：{error}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        format::{FileFormat, FileKind},
        rich::handle_rich_action,
        tab::Tab,
    };

    #[test]
    fn deferred_paste_uses_captured_range_and_rejects_later_edits() {
        let source = "开头\n\n正文";
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::NoteBoard));
        let loaded = tab.ready_mut().unwrap();
        loaded.source.replace(0..0, source);
        loaded.sync_note().unwrap();
        let from = SemanticAnchor {
            block_index: 0,
            path: vec![0],
            byte_in_value: 0,
        };
        let to = SemanticAnchor {
            block_index: 1,
            path: vec![0],
            byte_in_value: "正".len(),
        };
        let request = |revision| {
            let (send, receiver) = channel();
            let paste = prepare(
                source.into(),
                revision,
                from.clone(),
                to.clone(),
                Ok(DecodedPaste {
                    plain: "替换".into(),
                    nodes: None,
                    structured: false,
                }),
            );
            send.send(paste).map_err(|_| ()).unwrap();
            Some(PendingPaste { revision, receiver })
        };
        let document = &loaded.note.as_ref().unwrap().document;
        let version = document.revision();
        let action = complete(&mut request(version), document).unwrap();
        handle_rich_action(loaded, action).unwrap();
        assert_eq!(loaded.source.text(), "替换文");
        let document = &loaded.note.as_ref().unwrap().document;
        assert!(matches!(
            complete(&mut request(version), document),
            Some(RichAction::Rejected(_))
        ));
        assert!(loaded.source.undo());
        assert_eq!(loaded.source.selection(), 0.."开头\n\n正".len());
        assert_eq!(loaded.source.text(), source);
        assert!(loaded.source.redo());
        assert_eq!(loaded.source.text(), "替换文");
    }

    #[test]
    fn structured_web_content_is_preserved_when_destination_rejects_its_shape() {
        let source = "| 左 | 右 |\n| --- | --- |\n| 甲 | 乙 |";
        let document = Document::from_markdown_source(source.into());
        let anchor = |value: char| {
            document
                .semantic_anchor_at(source.find(value).unwrap())
                .unwrap()
        };
        let attempt = |structured| {
            prepare(
                source.into(),
                document.revision(),
                anchor('甲'),
                anchor('乙'),
                Ok(DecodedPaste {
                    plain: "网页标题".into(),
                    nodes: Some(vec![serde_json::json!({
                        "type": "heading",
                        "attrs": { "level": 2 },
                        "content": [{ "type": "text", "text": "网页标题" }]
                    })]),
                    structured,
                }),
            )
        };
        assert!(attempt(true).is_err());
        assert!(attempt(false).unwrap().is_some());
        assert_eq!(document.source(), source);
    }
}
