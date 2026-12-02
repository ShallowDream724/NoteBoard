use noteboard_document::{Document, Format, SemanticAnchor, TableEdit};
use serde_json::{Value, json};

fn anchor(block_index: usize, path: &[usize], byte_in_value: usize) -> SemanticAnchor {
    SemanticAnchor {
        block_index,
        path: path.to_vec(),
        byte_in_value,
    }
}

fn node(document: &Document, i: usize) -> &Value {
    document.block_slice()[i].node.as_ref().unwrap()
}

#[test]
fn cross_block_edit_keeps_marks_and_undoes_as_one_patch() {
    let original = "**开头**右\r\n\r\n- 中间\r\n\r\n左 [末尾](https://example.test)\r\n\r\n后文";
    let mut document = Document::open(Format::Markdown, original);
    let left = anchor(0, &[0], "开头".len());
    let right = anchor(2, &[1], 0);
    assert_eq!(
        document.rich_selection_text(&right, &left).unwrap(),
        "右\n中间\n左 "
    );
    let caret = document
        .replace_rich_selection(&right, &left, "新\r\n一行")
        .unwrap();
    assert_eq!(
        document
            .block_slice()
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>(),
        ["开头新", "一行末尾", "后文"]
    );
    assert_eq!(node(&document, 0)["content"][0]["marks"][0]["type"], "bold");
    assert_eq!(node(&document, 1)["content"][1]["marks"][0]["type"], "link");
    assert_eq!(
        document.source_byte_at(&caret),
        document.source().find("一行").map(|i| i + "一行".len())
    );
    assert!(document.source().contains("\r\n\r\n后文"));
    let changed = document.source().to_owned();
    assert!(document.undo());
    assert_eq!(document.source(), original);
    assert!(!document.undo());
    assert!(document.redo());
    assert_eq!(document.source(), changed);
}

#[test]
fn rich_paste_preserves_clipboard_blocks_and_links_in_markdown() {
    let mut document = Document::empty(Format::Markdown);
    let source = "# Heading\n\n1. List item\n\n[Reference](https://example.test) and $x^2$\n\n| H |\n|---|\n| body |";
    let paste = Document::open(Format::Markdown, source);
    let nodes = paste
        .blocks()
        .into_iter()
        .map(|b| b.node.unwrap())
        .collect::<Vec<_>>();
    let start = anchor(0, &[], 0);
    let caret = document
        .replace_rich_selection_with_nodes(&start, &start, &nodes)
        .unwrap();
    assert_eq!(document.block_slice().len(), 5);
    assert_eq!(node(&document, 0)["type"], "heading");
    assert_eq!(node(&document, 1)["type"], "orderedList");
    assert_eq!(
        node(&document, 2)["content"][0]["marks"][0]["attrs"]["href"],
        "https://example.test"
    );
    assert_eq!(node(&document, 2)["content"][2]["type"], "mathInline");
    assert_eq!(node(&document, 3)["type"], "table");
    assert_eq!(caret, anchor(4, &[], 0));
    let disk = document.try_serialize().unwrap();
    assert!(disk.contains("[Reference](https://example.test)"));
    assert!(disk.contains("| body |"));
    assert!(document.undo());
    assert_eq!(document.source(), "");
}

#[test]
fn edits_keep_annotation_bodies_when_projecting_an_authored_note() {
    let original =
        "\\note{锚点}{**说明**}和正文\n\n::: explain\n段落说明\n:::\n\n\\note{另一锚点}{另一说明}";
    let mut document = Document::open(Format::Markdown, original);
    let index = document.source().find("正文").unwrap();
    let start = document.semantic_anchor_at(index + "正".len()).unwrap();
    document
        .replace_rich_selection(&start, &start, "文档")
        .unwrap();
    let store = node(&document, 0);
    assert_eq!(store["type"], "annotationStore");
    assert_eq!(
        store["content"][0]["content"][0]["content"][0]["text"],
        "说明"
    );
    assert_eq!(
        store["content"][1]["content"][0]["content"][0]["text"],
        "段落说明"
    );
    assert_eq!(
        store["content"][2]["content"][0]["content"][0]["text"],
        "另一说明"
    );
    assert_eq!(node(&document, 1)["attrs"]["annotationId"], "note-2");
    assert_eq!(
        node(&document, 1)["content"][0]["marks"][0]["attrs"]["id"],
        "note-1"
    );
    assert_eq!(
        node(&document, 2)["content"][0]["marks"][0]["attrs"]["id"],
        "note-3"
    );
    assert!(document.undo());
    assert_eq!(document.source(), original);
}

#[test]
fn table_grid_transactions_preserve_contents_and_widths_across_spans() {
    let markdown = Document::open(
        Format::Markdown,
        "| A | B |\n|---|---|\n| a | b |\n| c | d |",
    );
    let mut table = node(&markdown, 0).clone();
    for row in table["content"].as_array_mut().unwrap() {
        for (cell, width) in row["content"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip([90, 140])
        {
            cell["attrs"]["colwidth"] = json!([width]);
        }
    }
    let mut document = Document::empty(Format::NoteBoard);
    document
        .sync_source(&noteboard_document::authored_block(&table))
        .unwrap();
    let original = document.source().to_owned();
    document
        .edit_table(
            0,
            &[],
            TableEdit::Merge {
                rows: 1..3,
                columns: 0..2,
            },
        )
        .unwrap();
    let table = node(&document, 0);
    let merged = &table["content"][1]["content"][0];
    assert_eq!(merged["attrs"]["colspan"], 2);
    assert_eq!(merged["attrs"]["rowspan"], 2);
    assert_eq!(merged["attrs"]["colwidth"], json!([90, 140]));
    assert_eq!(merged["content"].as_array().unwrap().len(), 4);
    let revision = document.revision();
    assert!(
        document
            .edit_table(
                0,
                &[],
                TableEdit::Merge {
                    rows: 0..2,
                    columns: 0..2
                }
            )
            .is_err()
    );
    assert_eq!(document.revision(), revision);
    document
        .edit_table(0, &[], TableEdit::InsertColumn(1))
        .unwrap();
    assert_eq!(
        node(&document, 0)["content"][1]["content"][0]["attrs"]["colspan"],
        3
    );
    document
        .edit_table(0, &[], TableEdit::InsertRow(2))
        .unwrap();
    assert_eq!(
        node(&document, 0)["content"][1]["content"][0]["attrs"]["rowspan"],
        3
    );
    document
        .edit_table(0, &[], TableEdit::DeleteColumn(1))
        .unwrap();
    document
        .edit_table(0, &[], TableEdit::DeleteRow(1))
        .unwrap();
    assert_eq!(
        node(&document, 0)["content"][1]["content"][0]["attrs"]["rowspan"],
        2
    );
    document
        .edit_table(0, &[], TableEdit::Split { row: 2, column: 1 })
        .unwrap();
    assert_eq!(
        node(&document, 0)["content"][1]["content"][0]["content"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let disk = document.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &disk);
    let row = &node(&reopened, 0)["content"][1]["content"];
    assert_eq!(row[0]["attrs"]["colwidth"], json!([90]));
    assert_eq!(row[1]["attrs"]["colwidth"], json!([140]));
    for _ in 0..6 {
        assert!(document.undo());
    }
    assert_eq!(document.source(), original);
    assert!(!document.undo());
}

#[test]
fn visual_text_selection_between_cells_keeps_the_grid_and_transfers_patch() {
    let mut d = Document::open(Format::Markdown, "| H1 | H2 |\n|----|----|\n| 中文 | xyz |");
    let left = anchor(0, &[1, 0, 0, 0], "中".len());
    let right = anchor(0, &[1, 1, 0, 0], 2);
    let revision = d.revision();
    let caret = d.replace_rich_selection(&left, &right, "!").unwrap();
    assert_eq!(
        d.rich_selection_text(&anchor(0, &[1, 0, 0, 0], 0), &caret)
            .unwrap(),
        "中!"
    );
    let row = &node(&d, 0)["content"][1]["content"];
    assert_eq!(row[1]["content"][0]["content"][0]["text"], "z");
    let mut other = "| H1 | H2 |\n|----|----|\n| 中文 | xyz |".to_owned();
    let (range, replacement) = d.take_latest_edit(revision).unwrap();
    other.replace_range(range, &replacement);
    assert_eq!(d.source(), other);
    assert!(!d.undo());
    assert!(d.take_latest_edit(d.revision()).is_none());
}
