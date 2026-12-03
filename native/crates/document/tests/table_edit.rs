use noteboard_document::{Document, Format, TableArea, TableEdit, TextAlignment};

const TABLE: &str = "| 首列 | 次列 |\n| --- | --- |\n| 上一 | 上二 |\n| 下一 | 下二 |";

#[test]
fn table_style_preserves_authored_text_and_is_undoable() {
    let source = format!("第一段\r\n\r\n{}", TABLE.replace('\n', "\r\n"));
    let mut document = Document::open(Format::Markdown, &source);
    document
        .edit_table(1, &[], TableEdit::SetDocumentStyle { three_line: true })
        .unwrap();
    assert_eq!(
        document.blocks()[0].node.as_ref().unwrap()["attrs"]["tableStyle"],
        "three-line"
    );
    assert!(document.source().ends_with(&source));
    let styled = document.source().to_owned();
    document
        .edit_table(2, &[], TableEdit::SetDocumentStyle { three_line: false })
        .unwrap();
    assert_eq!(document.source(), source);
    assert!(document.undo());
    assert_eq!(document.source(), styled);
    assert!(document.undo());
    assert_eq!(document.source(), source);
}

#[test]
fn cell_presentation_and_size_reset_preserve_table_structure() {
    let mut document = Document::open(Format::Markdown, TABLE);
    let area = TableArea {
        rows: 0..2,
        columns: 1..2,
    };
    document
        .edit_table(
            0,
            &[],
            TableEdit::SetFill {
                area: area.clone(),
                color: Some(0xdbeafe),
            },
        )
        .unwrap();
    document
        .edit_table(
            0,
            &[],
            TableEdit::SetAlignment {
                area,
                alignment: TextAlignment::Right,
            },
        )
        .unwrap();
    document
        .edit_table(0, &[], TableEdit::ResizeColumns(vec![120, 170]))
        .unwrap();
    document
        .edit_table(
            0,
            &[],
            TableEdit::ResizeRows {
                rows: 0..2,
                height: 75,
            },
        )
        .unwrap();
    let before_reset = document.source().to_owned();
    document
        .edit_table(0, &[], TableEdit::ResetDimensions)
        .unwrap();
    let blocks = document.blocks();
    let table = blocks[0].node.as_ref().unwrap();
    assert!(table["content"][0]["content"][1]["attrs"]["background"].is_null());
    let row = &table["content"][1];
    assert!(row["attrs"]["height"].is_null());
    let cell = &row["content"][1];
    assert!(cell["attrs"]["colwidth"].is_null());
    assert_eq!(cell["attrs"]["background"], "#dbeafe");
    assert_eq!(cell["attrs"]["align"], "right");
    assert_eq!(cell["content"][0]["content"][0]["text"], "上二");
    assert!(document.undo());
    assert_eq!(document.source(), before_reset);
}

#[test]
fn deleting_a_selection_through_a_span_keeps_remaining_cells() {
    let mut document = Document::open(Format::Markdown, TABLE);
    document
        .edit_table(
            0,
            &[],
            TableEdit::Merge {
                rows: 1..3,
                columns: 0..1,
            },
        )
        .unwrap();
    let merged = document.source().to_owned();
    document
        .edit_table(0, &[], TableEdit::DeleteRows(0..2))
        .unwrap();
    let blocks = document.blocks();
    let table = blocks[0].node.as_ref().unwrap();
    let row = &table["content"][0];
    assert_eq!(row["content"][0]["attrs"]["rowspan"], 1);
    assert_eq!(
        row["content"][0]["content"][0]["content"][0]["text"],
        "上一"
    );
    assert_eq!(
        row["content"][1]["content"][0]["content"][0]["text"],
        "下二"
    );
    assert!(document.undo());
    assert_eq!(document.source(), merged);
}
