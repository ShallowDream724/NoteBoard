use std::{
    path::Path,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use cpui::Ui;
use noteboard_clipboard::{DecodedPaste, Snapshot};
use noteboard_document::{Document, SemanticAnchor};
use noteboard_document::{TableArea, TableEdit, TableScope};
use serde_json::{Value, json};

use super::RichAction;

#[cfg(test)]
thread_local! {pub(in crate::rich) static FORBID_HOST_CLIPBOARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };}

// Offscreen CPUI writes stay in the frame. Snapshot::capture would instead
// read the user's Windows clipboard, including rich formats from other apps.
#[cfg(test)]
thread_local! {
    pub(crate) static OFFSCREEN_PASTE: std::cell::Cell<Option<DecodedPaste>> = const { std::cell::Cell::new(None) };
}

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
    write_scope(ui, plain, nodes, document_path, None)
}

pub(in crate::rich) fn write_scope(
    ui: &mut Ui<'_>,
    plain: String,
    nodes: &[Value],
    document_path: Option<&Path>,
    scope: Option<TableScope>,
) -> Result<(), String> {
    #[cfg(test)]
    FORBID_HOST_CLIPBOARD.with(|flag| assert!(!flag.get(), "unexpected system clipboard write"));
    #[cfg(windows)]
    if let Some(owner) = crate::platform::window_handle() {
        noteboard_clipboard::write_slice(owner as usize, &plain, nodes, document_path, scope)
            .map_err(|error| format!("复制失败：{error}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    let _ = (document_path, nodes, scope);
    ui.copy_text(plain);
    Ok(())
}

pub(in crate::rich) struct PendingPaste {
    revision: u64,
    receiver: Receiver<Result<Option<PreparedPaste>, String>>,
}

pub(in crate::rich) struct TableTarget {
    pub index: usize,
    pub path: Vec<usize>,
    pub area: TableArea,
    pub explicit: bool,
}

pub(crate) struct PreparedPaste {
    pub media_count: usize,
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
    if document.rich_selection_uses_plain_text(&from, &to) {
        return (!plain.is_empty()).then_some(RichAction::ReplaceSelection {
            from,
            to,
            text: plain,
        });
    }
    let table = (from == to)
        .then(|| document.table_cell_at(&from))
        .flatten()
        .map(|(path, area)| TableTarget {
            index: from.block_index,
            path,
            area,
            explicit: false,
        });
    paste_at(pending, ui, document, from, to, plain, document_path, table)
}

pub(in crate::rich) fn paste_at(
    pending: &mut Option<PendingPaste>,
    ui: &Ui<'_>,
    document: &Document,
    from: SemanticAnchor,
    to: SemanticAnchor,
    plain: String,
    document_path: Option<&Path>,
    table: Option<TableTarget>,
) -> Option<RichAction> {
    capture(
        pending,
        ui,
        document,
        from,
        to,
        plain,
        document_path,
        Destination::Selection(table),
    )
}

pub(super) fn paste_boundary(
    pending: &mut Option<PendingPaste>,
    ui: &Ui<'_>,
    document: &Document,
    at: SemanticAnchor,
    after: bool,
    plain: String,
    document_path: Option<&Path>,
) -> Option<RichAction> {
    capture(
        pending,
        ui,
        document,
        at.clone(),
        at,
        plain,
        document_path,
        Destination::Boundary(after),
    )
}

enum Destination {
    Selection(Option<TableTarget>),
    Boundary(bool),
}

impl Destination {
    fn action(
        self,
        from: SemanticAnchor,
        to: SemanticAnchor,
        decoded: std::io::Result<DecodedPaste>,
        scope: Option<TableScope>,
    ) -> Option<RichAction> {
        match self {
            Self::Selection(target) => table_or_text(from, to, decoded, target, scope),
            Self::Boundary(after) => match decoded {
                Ok(DecodedPaste {
                    nodes: Some(nodes),
                    plain,
                    structured,
                }) => Some(RichAction::PasteAtBoundary {
                    at: from,
                    after,
                    nodes,
                    fallback: if structured { String::new() } else { plain },
                }),
                Ok(DecodedPaste { plain, .. }) if !plain.is_empty() => {
                    Some(RichAction::WriteAtBoundary {
                        at: from,
                        after,
                        text: plain,
                        slash: false,
                    })
                }
                Ok(_) => None,
                Err(e) => Some(RichAction::Rejected(format!("无法粘贴：{e}"))),
            },
        }
    }
}

fn capture(
    pending: &mut Option<PendingPaste>,
    ui: &Ui<'_>,
    document: &Document,
    from: SemanticAnchor,
    to: SemanticAnchor,
    plain: String,
    document_path: Option<&Path>,
    target: Destination,
) -> Option<RichAction> {
    if pending.is_some() {
        return Some(RichAction::Rejected("正在处理上一次粘贴。".into()));
    }
    #[cfg(test)]
    FORBID_HOST_CLIPBOARD.with(|flag| assert!(!flag.get(), "unexpected system clipboard read"));
    #[cfg(test)]
    if let Some(decoded) = OFFSCREEN_PASTE.take() {
        return target.action(from, to, Ok(decoded), None);
    }
    let snapshot = match Snapshot::capture(plain) {
        Ok(snapshot) => snapshot,
        Err(error) => return Some(RichAction::Rejected(format!("无法读取剪贴板：{error}"))),
    };
    if !snapshot.is_large() {
        let (decoded, scope) = snapshot.decode_table(document_path);
        return target.action(from, to, decoded, scope);
    }
    let destination = document_path.map(Path::to_path_buf);
    let staged = document.fork_for_edit(document.source().to_owned());
    let revision = document.revision();
    let waker = ui.waker();
    let (send, receiver) = channel();
    let task = std::thread::Builder::new()
        .name("noteboard-paste".into())
        .spawn(move || {
            let (decoded, scope) = snapshot.decode_table(destination.as_deref());
            let action = prepare_at(staged, revision, from, to, decoded, target, scope);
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

#[cfg(test)]
fn prepare(
    source: String,
    revision: u64,
    from: SemanticAnchor,
    to: SemanticAnchor,
    decoded: std::io::Result<DecodedPaste>,
) -> Result<Option<PreparedPaste>, String> {
    prepare_at(
        Document::from_markdown_source(source),
        revision,
        from,
        to,
        decoded,
        Destination::Selection(None),
        None,
    )
}

fn prepare_at(
    mut document: Document,
    revision: u64,
    from: SemanticAnchor,
    to: SemanticAnchor,
    decoded: std::io::Result<DecodedPaste>,
    target: Destination,
    scope: Option<TableScope>,
) -> Result<Option<PreparedPaste>, String> {
    let Some(action) = target.action(from.clone(), to.clone(), decoded, scope) else {
        return Ok(None);
    };
    let media_count = super::super::placement::media_count(&action);
    let selection = document
        .source_byte_at(&from)
        .zip(document.source_byte_at(&to));
    let caret = match action {
        RichAction::PasteAtBoundary {
            at,
            after,
            nodes,
            fallback,
        } => document.paste_at_rich_boundary(&at, after, &nodes, &fallback),
        RichAction::WriteAtBoundary {
            at, after, text, ..
        } => document.write_at_rich_boundary(&at, after, &text),
        RichAction::PasteSelection {
            nodes, fallback, ..
        } => super::super::transactions::paste_nodes(&mut document, &from, &to, &nodes, &fallback),
        RichAction::ReplaceSelection { text, .. } => {
            document.replace_rich_selection(&from, &to, &text)
        }
        RichAction::Table {
            index,
            path,
            operation,
        } => document
            .edit_table(index, &path, operation)
            .map(|_| from.clone()),
        RichAction::Rejected(error) => return Err(error),
        _ => unreachable!("clipboard decoding yields only paste actions"),
    }
    .map_err(|error| error.to_string())?;
    Ok(Some(PreparedPaste {
        media_count,
        revision,
        document,
        selection,
        caret,
    }))
}

fn table_or_text(
    from: SemanticAnchor,
    to: SemanticAnchor,
    decoded: std::io::Result<DecodedPaste>,
    target: Option<TableTarget>,
    scope: Option<TableScope>,
) -> Option<RichAction> {
    if let (Some(target), Ok(data)) = (target, &decoded) {
        let table = data.nodes.as_ref().filter(|nodes| {
            nodes
                .iter()
                .filter(|n| n["type"] != "annotationStore")
                .count()
                == 1
                && nodes.iter().any(|n| n["type"] == "table")
        });
        let nodes = table.cloned().or_else(|| {
            if !target.explicit
                && (data.structured
                    || !data
                        .plain
                        .trim_end_matches(['\n', '\r'])
                        .contains(['\t', '\n', '\r', ',']))
            {
                return None;
            }
            matrix_table(&data.plain, target.explicit).map(|table| vec![table])
        });
        if let Some(nodes) = nodes {
            return Some(RichAction::Table {
                index: target.index,
                path: target.path,
                operation: TableEdit::Paste {
                    area: target.area,
                    scope: scope.unwrap_or(TableScope::Cells),
                    nodes,
                },
            });
        }
        if target.explicit {
            return None;
        }
    }
    apply(from, to, decoded)
}

fn matrix_table(plain: &str, explicit: bool) -> Option<Value> {
    use noteboard_office::{DelimitedTable, Delimiter};
    let text = plain.trim_end_matches(['\n', '\r']);
    let delimiter = if text.contains('\t') {
        Delimiter::Tab
    } else {
        Delimiter::Comma
    };
    let table = DelimitedTable::open(text.to_owned(), delimiter).ok()?;
    let summary = table.summary();
    if summary.rows == 0 || summary.rows.checked_mul(summary.columns)? > 1_000_000 {
        return None;
    }
    if !explicit
        && summary.rows == 1
        && (summary.columns == 1 || !text.contains(['\t', '\n', '\r']))
    {
        return None;
    }
    let mut rows = Vec::with_capacity(summary.rows);
    for r in 0..summary.rows {
        let cells: Vec<_> = table
            .row_values(r)?
            .map(|text| {
                let content = if text.is_empty() {
                    vec![]
                } else {
                    vec![json!({"type":"text","text":text})]
                };
                json!({"type":"tableCell","content":[{"type":"paragraph","content":content}]})
            })
            .collect();
        rows.push(json!({"type":"tableRow","content":cells}));
    }
    Some(json!({"type":"table","content":rows}))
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
    #[test]
    fn table_matrix_retains_long_fields_and_embedded_newlines() {
        let long = "字".repeat(600);
        let table = matrix_table(&format!("\"a\nb\",{long}\nc"), false).unwrap();
        assert_eq!(
            table["content"][0]["content"][0]["content"][0]["content"][0]["text"],
            "a\nb"
        );
        assert_eq!(
            table["content"][0]["content"][1]["content"][0]["content"][0]["text"],
            long
        );
        assert_eq!(
            table["content"][1]["content"][0]["content"][0]["content"][0]["text"],
            "c"
        );
    }

    #[test]
    fn captured_table_pasted_at_a_boundary_stays_an_undoable_block() {
        let source = "| A |\n| --- |\n| 1 |";
        let document = Document::open(noteboard_document::Format::Markdown, source);
        let at = SemanticAnchor {
            block_index: 0,
            path: vec![],
            byte_in_value: 0,
        };
        let (_, nodes) = document
            .table_clipboard_slice(
                0,
                &[],
                &TableArea {
                    rows: 0..2,
                    columns: 0..1,
                },
            )
            .unwrap();
        let data = Ok(DecodedPaste {
            plain: "A\n1".into(),
            nodes: Some(nodes),
            structured: true,
        });
        let pasted = prepare_at(
            document.fork_for_edit(source.into()),
            document.revision(),
            at.clone(),
            at,
            data,
            Destination::Boundary(true),
            Some(TableScope::Column),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            pasted
                .document
                .blocks()
                .iter()
                .filter(|block| block
                    .node
                    .as_ref()
                    .is_some_and(|node| node["type"] == "table"))
                .count(),
            2
        );
    }
    #[test]
    fn quoted_delimiters_paste_inline_between_existing_cell_text() {
        let source = "| A | B |\n| --- | --- |\n| prefixsuffix | adjacent |";
        for (plain, inline) in [
            ("\"a,b\"", true),
            ("\"a\tb\"", true),
            ("a,b", true),
            ("a,b", false),
        ] {
            let mut document = Document::open(noteboard_document::Format::Markdown, source);
            let anchor = document
                .semantic_anchor_at(source.find("suffix").unwrap())
                .unwrap();
            let (path, area) = document.table_cell_at(&anchor).unwrap();
            let target = TableTarget {
                index: 0,
                path,
                area,
                explicit: !inline,
            };
            let data = Ok(DecodedPaste {
                plain: plain.into(),
                nodes: noteboard_clipboard::import_flavors(plain, None).unwrap(),
                structured: false,
            });
            match table_or_text(anchor.clone(), anchor, data, Some(target), None).unwrap() {
                RichAction::ReplaceSelection { from, to, text } if inline => {
                    document.replace_rich_selection(&from, &to, &text).unwrap();
                }
                RichAction::PasteSelection {
                    from,
                    to,
                    nodes,
                    fallback,
                } if inline => {
                    super::super::super::transactions::paste_nodes(
                        &mut document,
                        &from,
                        &to,
                        &nodes,
                        &fallback,
                    )
                    .unwrap();
                }
                RichAction::Table {
                    index,
                    path,
                    operation,
                } if !inline => {
                    document.edit_table(index, &path, operation).unwrap();
                }
                _ => panic!("wrong paste scope for {plain:?}"),
            }
            let blocks = document.blocks();
            let cells = &blocks[0].node.as_ref().unwrap()["content"][1]["content"];
            let text = |column: usize| {
                cells[column]["content"][0]["content"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|n| n["text"].as_str().unwrap())
                    .collect::<String>()
            };
            if inline {
                assert_eq!(text(0), format!("prefix{plain}suffix"));
                assert_eq!(text(1), "adjacent");
            } else {
                assert_eq!(text(0), "a");
                assert_eq!(text(1), "b");
            }
            assert!(document.undo());
            assert_eq!(document.source(), source);
        }
    }
    #[test]
    fn table_paste_at_a_caret_expands_a_tsv_matrix_but_preserves_single_inline_input() {
        let mut document = Document::open(
            noteboard_document::Format::Markdown,
            "| A | B |\n| --- | --- |\n| a | b |",
        );
        let anchor = document
            .semantic_anchor_at(document.source().rfind('b').unwrap())
            .unwrap();
        let target = || {
            let (path, area) = document.table_cell_at(&anchor).unwrap();
            Some(TableTarget {
                index: 0,
                path,
                area,
                explicit: false,
            })
        };
        let data = |text: &str| {
            Ok(DecodedPaste {
                plain: text.into(),
                nodes: None,
                structured: false,
            })
        };
        assert!(matches!(
            table_or_text(anchor.clone(), anchor.clone(), data("内联"), target(), None),
            Some(RichAction::ReplaceSelection { .. })
        ));
        let Some(RichAction::Table {
            index,
            path,
            operation,
        }) = table_or_text(
            anchor.clone(),
            anchor.clone(),
            data("x\t\"y,z\"\n1\t2"),
            target(),
            None,
        )
        else {
            panic!("矩阵粘贴应进入表格事务")
        };
        document.edit_table(index, &path, operation).unwrap();
        let blocks = document.blocks();
        let rows = &blocks[0].node.as_ref().unwrap()["content"];
        assert_eq!(
            rows[1]["content"][2]["content"][0]["content"][0]["text"],
            "y,z"
        );
        assert_eq!(
            rows[2]["content"][1]["content"][0]["content"][0]["text"],
            "1"
        );
        assert!(document.undo());
    }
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
