use noteboard_document::{
    Document, Format, RichFormat, TableArea, TableEdit, TableStyle, TextAlignment, authored_block,
};
use serde_json::json;

const TABLE: &str = "| 首列 | 次列 |\n| --- | --- |\n| 上一 | 上二 |\n| 下一 | 下二 |";

#[test]
fn table_style_preserves_authored_text_and_is_undoable() {
    let source = format!("第一段\r\n\r\n{}", TABLE.replace('\n', "\r\n"));
    let mut document = Document::open(Format::Markdown, &source);
    document
        .edit_table(1, &[], TableEdit::SetDocumentStyle(TableStyle::ThreeLine))
        .unwrap();
    assert_eq!(
        document.blocks()[0].node.as_ref().unwrap()["attrs"]["tableStyle"],
        "three-line"
    );
    assert!(document.source().ends_with(&source));
    let styled = document.source().to_owned();
    document
        .edit_table(2, &[], TableEdit::SetDocumentStyle(TableStyle::Standard))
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
    assert_eq!(
        row["content"][0]["attrs"]["rowspan"].as_u64().unwrap_or(1),
        1
    );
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

const LEGACY: &str = r##"<!-- noteboard-document {"version":1,"tableStyle":"three-line"} -->

<!-- noteboard-table {"widths":[90,135,180],"heights":{"1":57},"grid":true,"rowCount":3,"rows":{"1":{"count":2,"cells":{"0":{"colspan":2,"rowspan":2,"header":false,"column":0},"1":{"colspan":1,"rowspan":1,"header":false,"column":2}}},"2":{"count":1,"cells":{"0":{"colspan":1,"rowspan":1,"header":false,"column":2}}}},"blocks":{"1":{"0":{"markdown":"甲\n\n乙","preview":"甲<br><br>乙"}}},"fills":{"1":{"0":"#bfdbfe"}}} -->
| 一 | 二 | 三 |
| --- | --- | --- |
| 甲<br><br>乙 |  | 右 |
|  |  | 尾 |"##;

#[test]
fn partial_span_column_edits_preserve_shared_cells_and_clip_the_copied_grid() {
    let mut doc = Document::open(Format::Markdown, LEGACY);
    let area = TableArea {
        rows: 0..3,
        columns: 1..2,
    };
    doc.edit_table(
        1,
        &[],
        TableEdit::SetAlignment {
            area: area.clone(),
            alignment: TextAlignment::Right,
        },
    )
    .unwrap();
    let table = doc.blocks()[1].node.clone().unwrap();
    assert_eq!(table["content"][0]["content"][1]["attrs"]["align"], "right");
    assert_eq!(table["content"][1]["content"][0]["attrs"]["colspan"], 2);
    assert!(table["content"][1]["content"][0]["attrs"]["align"].is_null());

    let (plain, nodes) = doc.table_clipboard_slice(1, &[], &area).unwrap();
    assert_eq!(plain, "二\n甲 乙\n");
    let clipped = &nodes[0]["content"][1]["content"][0];
    assert_eq!(clipped["attrs"]["rowspan"], 2);
    assert_eq!(clipped["attrs"]["colspan"].as_u64().unwrap_or(1), 1);
    assert_eq!(clipped["attrs"]["colwidth"], json!([135]));

    doc.edit_table(1, &[], TableEdit::DeleteColumns(area.columns))
        .unwrap();
    let table = doc.blocks()[1].node.clone().unwrap();
    let surviving = &table["content"][1]["content"][0];
    assert_eq!(surviving["attrs"]["colwidth"], json!([90]));
    assert_eq!(surviving["attrs"]["rowspan"], 2);
    assert_eq!(surviving["content"], clipped["content"]);
    assert_eq!(table["content"][2]["content"][0]["content"][0]["content"][0]["text"], "尾");
}

#[test]
fn clipboard_rows_and_columns_insert_before_the_destination_and_preserve_merged_bands() {
    use noteboard_document::TableScope;
    let mut doc = Document::open(Format::Markdown, LEGACY);
    let area = TableArea {
        rows: 1..3,
        columns: 0..3,
    };
    let (plain, nodes) = doc.table_clipboard_slice(1, &[], &area).unwrap();
    assert_eq!(plain, "甲 乙\t右\n尾");
    doc.edit_table(
        1,
        &[],
        TableEdit::Paste {
            area: TableArea {
                rows: 2..3,
                columns: 2..3,
            },
            scope: TableScope::Row,
            nodes,
        },
    )
    .unwrap();
    let blocks = doc.blocks();
    let rows = blocks[1].node.as_ref().unwrap()["content"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[1]["attrs"]["height"], 57);
    assert_eq!(rows[1]["content"][0]["attrs"]["rowspan"], 2);
    assert_eq!(rows[1]["content"][0]["attrs"]["background"], "#bfdbfe");
    assert_eq!(rows[3]["content"][0]["attrs"]["rowspan"], 2);
    assert!(doc.undo());
    assert_eq!(doc.source(), LEGACY);
    let (_, nodes) = doc
        .table_clipboard_slice(
            1,
            &[],
            &TableArea {
                rows: 0..3,
                columns: 2..3,
            },
        )
        .unwrap();
    doc.edit_table(
        1,
        &[],
        TableEdit::Paste {
            area: TableArea {
                rows: 0..1,
                columns: 1..2,
            },
            scope: TableScope::Column,
            nodes,
        },
    )
    .unwrap();
    let blocks = doc.blocks();
    let table = blocks[1].node.as_ref().unwrap();
    assert_eq!(
        table["content"][1]["content"][0]["content"][0]["content"][0]["text"],
        "右"
    );
    assert_eq!(
        table["content"][1]["content"][1]["attrs"]["colwidth"],
        json!([90, 135])
    );
    assert!(doc.undo());
    assert_eq!(doc.source(), LEGACY);
}

#[test]
fn moving_a_merged_band_preserves_widths_heights_styles_and_undo() {
    let mut doc = Document::open(Format::Markdown, LEGACY);
    assert!(
        doc.edit_table(
            1,
            &[],
            TableEdit::MoveRows {
                rows: 2..3,
                boundary: 0
            }
        )
        .is_err()
    );
    assert!(
        doc.edit_table(
            1,
            &[],
            TableEdit::MoveColumns {
                columns: 2..3,
                boundary: 1
            }
        )
        .is_err()
    );
    assert_eq!(doc.source(), LEGACY);
    doc.edit_table(
        1,
        &[],
        TableEdit::MoveColumns {
            columns: 0..2,
            boundary: 3,
        },
    )
    .unwrap();
    let moved = doc.source().to_owned();
    doc.edit_table(
        1,
        &[],
        TableEdit::MoveRows {
            rows: 1..3,
            boundary: 0,
        },
    )
    .unwrap();
    let blocks = doc.blocks();
    let table = blocks[1].node.as_ref().unwrap();
    let row = &table["content"][0];
    assert_eq!(row["attrs"]["height"], 57);
    let merged = &row["content"][1];
    assert_eq!(merged["attrs"]["rowspan"], 2);
    assert_eq!(merged["attrs"]["colspan"], 2);
    assert_eq!(merged["attrs"]["background"], "#bfdbfe");
    assert_eq!(merged["attrs"]["colwidth"], json!([90, 135]));
    assert_eq!(row["content"][0]["content"][0]["content"][0]["text"], "右");
    assert!(doc.undo());
    assert_eq!(doc.source(), moved);
    assert!(doc.undo());
    assert_eq!(doc.source(), LEGACY);
}

#[test]
fn moving_column_groups_inside_merged_cells_rotates_widths_and_preserves_ancestors() {
    let source = concat!(
        "| 总标题 | | | | | | |\n",
        "| --- | --- | --- | --- | --- | --- | --- |\n",
        "| 左上 | 时段 | | | | | 右上 |\n",
        "| 左组 | 甲组 | | 乙组 | | | 右组 |\n",
        "| 左下 | 一 | 二 | 三 | 细项 | | 右下 |",
    );
    let mut doc = Document::open(Format::Markdown, source);
    for (row, columns) in [(0, 0..7), (1, 1..6), (2, 1..3), (2, 3..6), (3, 4..6)] {
        doc.edit_table(
            0,
            &[],
            TableEdit::Merge {
                rows: row..row + 1,
                columns,
            },
        )
        .unwrap();
    }
    doc.edit_table(
        0,
        &[],
        TableEdit::ResizeColumns(vec![50, 60, 70, 80, 90, 100, 110]),
    )
    .unwrap();
    let original = doc.source().to_owned();

    for boundary in [5, 7] {
        assert!(
            doc.edit_table(
                0,
                &[],
                TableEdit::MoveColumns {
                    columns: 1..3,
                    boundary
                }
            )
            .is_err()
        );
    }
    assert_eq!(doc.source(), original);
    doc.edit_table(
        0,
        &[],
        TableEdit::MoveColumns {
            columns: 1..3,
            boundary: 6,
        },
    )
    .unwrap();

    let blocks = doc.blocks();
    let rows = &blocks[0].node.as_ref().unwrap()["content"];
    let heading = &rows[0]["content"][0];
    assert_eq!(heading["content"][0]["content"][0]["text"], "总标题");
    assert_eq!(
        heading["attrs"]["colwidth"],
        json!([50, 80, 90, 100, 60, 70, 110])
    );
    let period = &rows[1]["content"][1];
    assert_eq!(period["content"][0]["content"][0]["text"], "时段");
    assert_eq!(period["attrs"]["colspan"], 5);
    assert_eq!(period["attrs"]["colwidth"], json!([80, 90, 100, 60, 70]));
    let groups = &rows[2]["content"];
    assert_eq!(groups[0]["content"][0]["content"][0]["text"], "左组");
    assert_eq!(groups[1]["content"][0]["content"][0]["text"], "乙组");
    assert_eq!(groups[1]["attrs"]["colwidth"], json!([80, 90, 100]));
    assert_eq!(groups[2]["content"][0]["content"][0]["text"], "甲组");
    assert_eq!(groups[2]["attrs"]["colwidth"], json!([60, 70]));
    assert_eq!(groups[3]["content"][0]["content"][0]["text"], "右组");
    let nested = &rows[3]["content"][2];
    assert_eq!(nested["content"][0]["content"][0]["text"], "细项");
    assert_eq!(nested["attrs"]["colwidth"], json!([90, 100]));

    assert!(doc.undo());
    assert_eq!(doc.source(), original);
}

#[test]
fn moving_row_groups_under_a_rowspan_rejects_crossing_the_rotation_split() {
    let source = concat!(
        "| 表头甲 | 表头乙 | 表头丙 |\n",
        "| --- | --- | --- |\n",
        "| 父段 | 原位 | 甲 |\n",
        "| | 短段 | 乙 |\n",
        "| | 长段 | 丙 |\n",
        "| | | 丁 |\n",
        "| 尾甲 | 尾乙 | 尾丙 |",
    );
    let mut doc = Document::open(Format::Markdown, source);
    for (rows, columns) in [(1..5, 0..1), (3..5, 1..2)] {
        doc.edit_table(0, &[], TableEdit::Merge { rows, columns })
            .unwrap();
    }
    doc.edit_table(
        0,
        &[],
        TableEdit::ResizeRows {
            rows: 2..3,
            height: 60,
        },
    )
    .unwrap();
    let original = doc.source().to_owned();

    assert!(
        doc.edit_table(
            0,
            &[],
            TableEdit::MoveRows {
                rows: 1..4,
                boundary: 5
            }
        )
        .is_err()
    );
    assert_eq!(doc.source(), original);
    doc.edit_table(
        0,
        &[],
        TableEdit::MoveRows {
            rows: 3..5,
            boundary: 2,
        },
    )
    .unwrap();

    let blocks = doc.blocks();
    let rows = &blocks[0].node.as_ref().unwrap()["content"];
    let parent = &rows[1]["content"][0];
    assert_eq!(parent["content"][0]["content"][0]["text"], "父段");
    assert_eq!(parent["attrs"]["rowspan"], 4);
    let long = &rows[2]["content"][0];
    assert_eq!(long["content"][0]["content"][0]["text"], "长段");
    assert_eq!(long["attrs"]["rowspan"], 2);
    assert_eq!(
        rows[3]["content"][0]["content"][0]["content"][0]["text"],
        "丁"
    );
    assert_eq!(
        rows[4]["content"][0]["content"][0]["content"][0]["text"],
        "短段"
    );
    assert_eq!(rows[4]["attrs"]["height"], 60);
    assert_eq!(
        rows[5]["content"][0]["content"][0]["content"][0]["text"],
        "尾甲"
    );

    assert!(doc.undo());
    assert_eq!(doc.source(), original);
}

#[test]
fn legacy_markdown_metadata_roundtrips_through_style_span_and_dimension_edits() {
    let mut document = Document::open(Format::Markdown, LEGACY);
    let original = document.blocks();
    assert_eq!(original.len(), 2);
    assert_eq!(
        original[0].node.as_ref().unwrap()["attrs"]["tableStyle"],
        "three-line"
    );
    let table = original[1].node.as_ref().unwrap();
    let merged = &table["content"][1]["content"][0];
    assert_eq!(merged["attrs"]["rowspan"], 2);
    assert_eq!(merged["attrs"]["colspan"], 2);
    assert_eq!(merged["attrs"]["colwidth"], serde_json::json!([90, 135]));
    assert_eq!(merged["attrs"]["background"], "#bfdbfe");
    assert_eq!(merged["content"][1]["content"][0]["text"], "乙");
    let preview = LEGACY.rfind('乙').unwrap();
    let anchor = document.semantic_anchor_at(preview).unwrap();
    assert_eq!(anchor.path, vec![1, 0, 1, 0]);
    assert_eq!(document.source_byte_at(&anchor), Some(preview));
    assert_eq!(table["content"][1]["attrs"]["height"], 57);
    document
        .edit_table(1, &[], TableEdit::SetDocumentStyle(TableStyle::Standard))
        .unwrap();
    assert!(!document.source().contains("noteboard-document"));
    let standard = document.source().to_owned();
    document
        .edit_table(0, &[], TableEdit::Split { row: 1, column: 0 })
        .unwrap();
    assert!(document.source().starts_with("<!-- noteboard-table "));
    let split = document.source().to_owned();
    document
        .edit_table(0, &[], TableEdit::ResizeColumns(vec![100, 135, 180]))
        .unwrap();
    let resized = document.source().to_owned();
    assert!(resized.starts_with("<!-- noteboard-table "));
    let reopened = Document::open(Format::Markdown, &resized);
    let blocks = reopened.blocks();
    let table = blocks[0].node.as_ref().unwrap();
    assert_eq!(
        table["content"][0]["content"][0]["attrs"]["colwidth"],
        serde_json::json!([100])
    );
    let cell = &table["content"][1]["content"][0];
    assert_eq!(cell["attrs"]["background"], "#bfdbfe");
    assert_eq!(cell["content"][1]["content"][0]["text"], "乙");
    assert_eq!(table["content"][1]["attrs"]["height"], 57);
    assert!(document.undo());
    assert_eq!(document.source(), split);
    assert!(document.undo());
    assert_eq!(document.source(), standard);
    assert!(document.undo());
    assert_eq!(document.source(), LEGACY);
    if let Some(output) = std::env::var_os("NOTEBOARD_TABLE_PROBE_OUTPUT") {
        document
            .edit_table(1, &[], TableEdit::ResizeColumns(vec![100, 135, 180]))
            .unwrap();
        std::fs::write(output, document.source()).unwrap();
    }
}

#[test]
fn stale_span_metadata_keeps_newly_authored_gfm_cells() {
    let edited = LEGACY.replace("|  |  | 尾 |", "| 新写入 |  | 尾 |");
    let document = Document::open(Format::Markdown, &edited);
    let blocks = document.blocks();
    let table = blocks[1].node.as_ref().unwrap();
    assert!(table["content"][1]["content"][0]["attrs"]["rowspan"].is_null());
    assert_eq!(
        table["content"][2]["content"][0]["content"][0]["content"][0]["text"],
        "新写入"
    );
    assert_eq!(document.source(), edited);
}

#[test]
fn restoring_a_selected_cell_preserves_its_title_and_inline_marks() {
    let document = Document::open(Format::Markdown, TABLE);
    let mut table = document.blocks()[0].node.clone().unwrap();
    table["content"][1]["content"][0]["content"] = json!([{
        "type":"disclosure", "attrs":{"title":"标题","open":true}, "content":[{
            "type":"heading", "attrs":{"level":2}, "content":[{
                "type":"text", "text":"上一", "marks":[{"type":"bold"}]
            }]
        }]
    }]);
    let source = authored_block(&table);
    let mut document = Document::open(Format::Markdown, &source);
    document
        .edit_table(
            0,
            &[],
            TableEdit::FormatCells {
                area: TableArea {
                    rows: 1..2,
                    columns: 0..1,
                },
                format: RichFormat::Paragraph,
            },
        )
        .unwrap();
    let blocks = document.blocks();
    let row = &blocks[0].node.as_ref().unwrap()["content"][1];
    let body = &row["content"][0]["content"];
    assert_eq!(body[0]["content"][0]["text"], "标题");
    assert_eq!(body[1]["type"], "paragraph");
    assert_eq!(body[1]["content"][0]["marks"][0]["type"], "bold");
    assert_eq!(
        row["content"][1]["content"][0]["content"][0]["text"],
        "上二"
    );
    assert!(document.undo());
    assert_eq!(document.source(), source);
}
