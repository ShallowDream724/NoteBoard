use std::{
    path::Path,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use cpui::Ui;
use noteboard_clipboard::{DecodedPaste, Snapshot};
use noteboard_document::{Document, SemanticAnchor};

use super::RichAction;

pub(super) fn copy(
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
    #[cfg(windows)]
    if let Some(owner) = crate::platform::window_handle() {
        noteboard_clipboard::write_document_slice(owner as usize, &plain, &nodes, document_path)
            .map_err(|error| format!("复制失败：{error}"))?;
        return Ok(true);
    }
    #[cfg(not(windows))]
    let _ = document_path;
    ui.copy_text(plain);
    Ok(true)
}

pub(super) struct PendingPaste {
    revision: u64,
    from: SemanticAnchor,
    to: SemanticAnchor,
    receiver: Receiver<std::io::Result<DecodedPaste>>,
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
    let waker = ui.waker();
    let (send, receiver) = channel();
    let task = std::thread::Builder::new()
        .name("noteboard-paste".into())
        .spawn(move || {
            if send.send(snapshot.decode(destination.as_deref())).is_ok() {
                waker.wake();
            }
        });
    if let Err(error) = task {
        return Some(RichAction::Rejected(format!("无法启动剪贴板处理：{error}")));
    }
    *pending = Some(PendingPaste {
        revision: document.revision(),
        from,
        to,
        receiver,
    });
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
        Err(TryRecvError::Disconnected) => Err(std::io::Error::other("剪贴板处理已中断。")),
    };
    let request = pending.take().expect("pending clipboard request");
    if request.revision != document.revision() {
        return Some(RichAction::Rejected(
            "文档已变化，请在目标位置重新粘贴。".into(),
        ));
    }
    apply(request.from, request.to, result)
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
    use noteboard_document::Format;

    #[test]
    fn deferred_paste_uses_captured_range_and_rejects_later_edits() {
        let mut document = Document::open(Format::Markdown, "开头\n\n正文");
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
            send.send(Ok(DecodedPaste {
                plain: "替换".into(),
                nodes: None,
                structured: false,
            }))
            .unwrap();
            Some(PendingPaste {
                revision,
                from: from.clone(),
                to: to.clone(),
                receiver,
            })
        };
        let version = document.revision();
        assert!(
            matches!(complete(&mut request(version), &document), Some(RichAction::ReplaceSelection { from: a, to: b, .. }) if a == from && b == to)
        );
        document.set_source("新版本").unwrap();
        assert!(matches!(
            complete(&mut request(version), &document),
            Some(RichAction::Rejected(_))
        ));
    }
}
