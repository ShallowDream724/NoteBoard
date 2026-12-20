use noteboard_document::{Document, Format, TableArea, TableEdit};
use serde_json::{Value, json};

fn authored(source: &str) -> Document {
    let mut doc = Document::empty(Format::NoteBoard);
    doc.sync_source(source).unwrap();
    doc
}

fn disk_table(table: &Value) -> String {
    let mut root = table.clone();
    let rows = root.as_object_mut().unwrap().remove("content").unwrap();
    let mut disk = format!("#!noteboard 1\n@block {root}\n");
    for row in rows.as_array().unwrap() {
        disk.push_str(&format!("@child {row}\n"));
    }
    disk
}

#[test]
fn welcome_tables_project_as_rows_and_keep_their_column_widths_after_an_edit() {
    let disk = include_str!("../../../../src/features/welcome/showcase.nb");
    let mut doc = Document::open(Format::NoteBoard, disk);
    assert!(
        doc.source()
            .contains("::: table center widths=[72,64,62,55,53,53,60,62,55,53,53,60] layout=grid head-rows=3 cell-align=center")
    );
    assert!(doc.source().contains("::: table right widths=[220,180]"));
    assert!(doc.source().contains("| Ctrl+S | 保存 |"));
    assert_eq!(doc.serialize(), disk);
    let start = doc.source().find("**39**").unwrap();
    doc.replace(start..start + 6, "**41**").unwrap();
    let reopened = Document::open(Format::NoteBoard, &doc.serialize());
    assert!(reopened.source().contains("{bg=#dceee1} **41**"));
    assert!(reopened.source().contains("::: document table-style=three-line-fill"));
    let blocks = reopened.blocks();
    let tables = blocks
        .iter()
        .filter_map(|b| b.node.as_ref())
        .filter(|n| n["type"] == "table")
        .collect::<Vec<_>>();
    assert_eq!(tables.len(), 2);
    for block in blocks
        .iter()
        .filter(|b| b.node.as_ref().is_some_and(|n| n["type"] == "table"))
    {
        let projected =
            Document::open(Format::NoteBoard, &disk_table(block.node.as_ref().unwrap()));
        assert_eq!(projected.source(), &reopened.source()[block.range.clone()]);
    }
    assert!(tables[0]["attrs"]["caption"].as_str().unwrap().contains("模拟数据"));
    assert_eq!(tables[0]["content"][0]["content"][0]["attrs"]["rowspan"], 3);
    assert_eq!(tables[0]["content"][0]["content"][2]["attrs"]["colspan"], 5);
    assert_eq!(tables[1]["attrs"]["tableAlign"], "right");
    assert_eq!(
        tables[1]["content"][0]["content"][0]["attrs"]["colwidth"][0].as_f64(),
        Some(220.0)
    );
}

#[test]
fn compact_grid_keeps_spans_styles_captions_and_semantic_positions() {
    let source = r#"::: table widths=[80,auto,120] layout=grid
| {rowspan=2} 地区 | {colspan=2} 样本 |
{height=42} | \{甲\|乙} | {bg=#dceee1 align=center valign=middle} **26** |

表注
:::"#;
    let mut doc = authored(source);
    let before = doc.block_slice()[0].node.clone().unwrap();
    assert_eq!(before["type"], "table");
    assert!(doc.block_slice()[0].text.contains("{甲|乙}"));
    let start = source.find("26").unwrap();
    let anchor = doc.semantic_anchor_at(start).unwrap();
    assert_eq!(doc.source_byte_at(&anchor), Some(start));
    doc.replace(start..start + 2, "36").unwrap();
    let disk = doc.serialize();
    if let Some(path) = std::env::var_os("NOTEBOARD_COMPACT_TABLE_PROBE_OUTPUT") {
        std::fs::write(path, &disk).unwrap();
    }
    let reopened = Document::open(Format::NoteBoard, &disk);
    assert!(reopened.block_slice()[0].text.contains("{甲|乙}"));
    assert!(reopened.block_slice()[0].text.contains("36"));
    assert!(doc.undo());
    assert_eq!(doc.source(), source);
    assert_eq!(doc.block_slice()[0].node.as_ref(), Some(&before));
}

#[test]
fn plain_tables_use_gfm_and_preserve_escaped_pipes_and_inline_styles() {
    let input = "| 项目 | 数值 |\n| --- | ---: |\n| 甲\\|乙 | **12** |";
    let table = authored(input).blocks()[0].node.clone().unwrap();
    let doc = Document::open(Format::NoteBoard, &disk_table(&table));
    assert_eq!(doc.source(), input);
}

#[test]
fn spanning_cells_keep_their_own_blocks_and_style_when_rows_are_inserted() {
    let source = "::: table 2*2 widths=[80,120]
::: row
::: cell colspan=2
跨两列
:::
:::
::: row height=48
::: cell bg=#cff right valign=bottom
第一段

第二段

- 甲
- 乙
:::
::: cell
普通
:::
:::

表注
:::";
    let table = authored(source).blocks()[0].node.clone().unwrap();
    assert_eq!(table["type"], "table");
    let mut doc = Document::open(Format::NoteBoard, &disk_table(&table));
    assert!(doc.source().contains("::: cell colspan=2"));
    assert!(doc.source().contains("::: cell bg=#ccffff"));
    assert!(!doc.source().contains("::: native"));
    let point = doc.source().find('乙').unwrap();
    let anchor = doc.semantic_anchor_at(point).unwrap();
    assert_eq!(doc.source_byte_at(&anchor), Some(point));
    doc.edit_table(0, &[], TableEdit::InsertRow(1)).unwrap();
    let reopened = Document::open(Format::NoteBoard, &doc.serialize());
    let blocks = reopened.blocks();
    let rows = &blocks[0].node.as_ref().unwrap()["content"];
    assert_eq!(rows[0]["content"][0]["attrs"]["colspan"], 2);
    assert_eq!(rows[2]["attrs"]["height"], 48);
    let cell = &rows[2]["content"][0];
    assert_eq!(cell["attrs"]["background"], "#ccffff");
    assert_eq!(cell["attrs"]["align"], "right");
    assert_eq!(cell["attrs"]["verticalAlign"], "bottom");
    assert_eq!(cell["content"][2]["type"], "bulletList");
    assert_eq!(cell["content"][2]["content"].as_array().unwrap().len(), 2);
    assert!(!reopened.source().contains("::: native"));
}

#[test]
fn rich_edits_use_table_syntax_and_markdown_keeps_its_legacy_comments() {
    let source = "| A | B |\n| --- | --- |\n| 甲 | 乙 |";
    let mut nb = authored(source);
    let mut md = Document::open(Format::Markdown, source);
    for doc in [&mut nb, &mut md] {
        doc.edit_table(
            0,
            &[],
            TableEdit::SetFill {
                area: TableArea {
                    rows: 1..2,
                    columns: 0..1,
                },
                color: Some(0xabc123),
            },
        )
        .unwrap();
        assert!(doc.source().contains("#abc123"));
    }
    assert!(nb.source().starts_with("::: table"));
    assert!(!nb.source().contains("noteboard-table"));
    assert!(md.source().starts_with("<!-- noteboard-table "));
}

#[test]
fn invalid_spans_and_misplaced_cells_stay_authored_text() {
    for source in [
        "::: table\n::: row\n::: cell rowspan=2\n文字\n:::\n:::\n:::",
        "::: cell\n文字\n:::",
        "::: table\n::: row\n::: cell colspan=0\n文字\n:::\n:::\n:::",
        "::: table layout=grid\n| {rowspan=2} A | B |\n| C | D |\n:::",
        "::: table layout=grid\n| {colspan=0} A |\n:::",
    ] {
        let doc = authored(source);
        assert_eq!(
            doc.blocks()[0].node.as_ref().unwrap()["type"],
            "authoringRaw"
        );
        assert_eq!(
            Document::open(Format::NoteBoard, &doc.serialize()).source(),
            source
        );
    }
}

#[test]
fn conflicting_column_widths_are_not_silently_flattened() {
    let mut table = authored("| A |\n| --- |\n| B |").blocks()[0]
        .node
        .clone()
        .unwrap();
    table["content"][0]["content"][0]["attrs"]["colwidth"] = json!([90]);
    table["content"][1]["content"][0]["attrs"]["colwidth"] = json!([125]);
    let doc = Document::open(Format::NoteBoard, &disk_table(&table));
    assert_eq!(doc.blocks()[0].node.as_ref().unwrap(), &table);
}

#[test]
fn rowspans_use_visual_column_widths_and_preserve_header_overrides() {
    let source = "::: table header=false widths=[90,130]\n::: row\n::: cell rowspan=2 header=true\n甲\n:::\n::: cell\n乙\n:::\n:::\n::: row\n::: cell\n丙\n:::\n:::\n:::";
    let table = authored(source).blocks()[0].node.clone().unwrap();
    let last = &table["content"][1]["content"][0];
    assert_eq!(last["attrs"]["colwidth"][0], 130);
    assert_eq!(table["content"][0]["content"][0]["type"], "tableHeader");
    assert_eq!(table["content"][0]["content"][1]["type"], "tableCell");
    let doc = Document::open(Format::NoteBoard, &disk_table(&table));
    assert!(!doc.source().contains("::: native"));
    assert_eq!(doc.blocks()[0].node.as_ref().unwrap(), &table);
}

#[test]
fn inserting_a_column_between_fixed_widths_leaves_it_automatic() {
    let mut doc = authored("::: table widths=[90,140]\n| A | B |\n| --- | --- |\n| 甲 | 乙 |\n:::");
    doc.edit_table(0, &[], TableEdit::InsertColumn(1)).unwrap();
    assert!(doc.source().contains("widths=[90,auto,140]"));
    let reopened = Document::open(Format::NoteBoard, &doc.serialize());
    let blocks = reopened.blocks();
    let row = &blocks[0].node.as_ref().unwrap()["content"][1]["content"];
    assert!(row[1]["attrs"]["colwidth"].is_null());
    assert_eq!(row[2]["attrs"]["colwidth"][0].as_f64(), Some(140.0));
}
