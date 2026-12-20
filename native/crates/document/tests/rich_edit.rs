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
fn nested_structural_boundaries_roundtrip_and_undo_inside_their_own_scope() {
    let math = json!({"type":"mathBlock","attrs":{"latex":"a+b"}});
    let table = node(&Document::open(Format::Markdown, "| H |\n|---|\n| B |"), 0).clone();
    let children = json!([math, table]);
    let quote = json!({"type":"blockquote","content":children});
    let cases = [
        (json!({"type":"disclosure","attrs":{"title":"一节"},"content":[quote]}), vec![0,0]),
        (json!({"type":"githubAlert","attrs":{"kind":"note"},"content":children}), vec![0]),
        (json!({"type":"orderedList","attrs":{"start":3},"content":[
            {"type":"listItem","content":[{"type":"paragraph"},math,table]}]}), vec![0,1]),
        (json!({"type":"taskList","content":[{"type":"taskItem","attrs":{"checked":true},
            "content":[{"type":"paragraph"},math,table]}]}), vec![0,1]),
    ];
    for format in [Format::Markdown, Format::NoteBoard] {
        for (tree, path) in &cases {
            let mut doc = Document::empty(format);
            doc.sync_source(&format!("{}\n\n外部", noteboard_document::authored_block(tree))).unwrap();
            let before = doc.source().to_owned();
            let at = anchor(0, path, 0);
            let caret = doc.write_at_rich_boundary(&at, true, "甲\n乙").unwrap();
            let mut second = path.clone();
            *second.last_mut().unwrap() += 2;
            second.push(0);
            assert_eq!(caret, anchor(0, &second, "乙".len()));
            assert_eq!(doc.block_slice().len(), 2);
            let disk = doc.try_serialize().unwrap();
            let reopened = Document::open(format, &disk);
            assert_eq!(node(&reopened, 0), node(&doc, 0));
            assert!(doc.undo());
            assert_eq!(doc.source(), before);
            doc.paste_at_rich_boundary(&at, true, std::slice::from_ref(&table), "H\nB").unwrap();
            let pasted = at.sibling(1).unwrap();
            assert_eq!(doc.rich_subtree_node(&pasted).unwrap()["type"], "table");
            assert!(doc.undo());
            assert_eq!(doc.source(), before);
            let empty = doc.write_at_rich_boundary(&at, true, "").unwrap();
            assert!(doc.empty_rich_boundary_paragraph(&empty));
            let inserted = doc.insert_rich_command_block(&empty, &empty, table.clone()).unwrap();
            assert_eq!(inserted, empty);
            let first = doc.rich_subtree_text_range(&inserted).unwrap().0;
            assert!(first.path.starts_with(&empty.path));
            assert_eq!(doc.rich_subtree_node(&first).unwrap()["text"], "H");
            assert!(doc.undo());
            assert!(doc.empty_rich_boundary_paragraph(&empty));
            assert_eq!(doc.remove_nested_boundary_child(&empty).unwrap(), (at, true));
            assert_eq!(node(&doc, 0), node(&Document::open(Format::Markdown, &before), 0));
            assert!(!doc.empty_rich_boundary_paragraph(&anchor(0, &[0,0], 0)));
        }
    }
}

#[test]
fn markdown_empty_paragraphs_remain_editable_after_save_and_reopen() {
    for eol in ["\n", "\r\n"] {
        let initial = format!("前文{eol}## 标题{eol}");
        let mut doc = Document::open(Format::Markdown, &initial);
        let end = doc.rich_block_text_range(0).unwrap().1;
        let blank = doc.insert_rich_paragraph_after(&end).unwrap();
        assert_eq!(doc.source(), format!("前文{}## 标题{eol}", eol.repeat(4)));
        let mut reopened = Document::open(Format::Markdown, &doc.try_serialize().unwrap());
        let byte = reopened.source_byte_at(&blank).unwrap();
        assert_eq!(reopened.semantic_anchor_at(byte), Some(blank.clone()));
        reopened.replace_rich_selection(&blank, &blank, "新").unwrap();
        assert_eq!(reopened.source(), format!("前文{eol}{eol}新{eol}{eol}## 标题{eol}"));
        assert!(doc.undo());
        assert_eq!(doc.source(), initial);
    }
}

#[test]
fn empty_inputs_in_markdown_containers_need_no_native_record() {
    let blank = json!({"type":"paragraph"});
    for block in [
        json!({"type":"blockquote", "content":[blank]}),
        json!({"type":"disclosure","attrs":{"title":"步骤"},"content":[blank]}),
        json!({"type":"githubAlert","attrs":{"kind":"note"},"content":[blank]}),
        json!({"type":"bulletList","content":[{"type":"listItem","content":[
            {"type":"paragraph","content":[{"type":"text","text":"说明"}]}, blank
        ]}]}),
    ] {
        let source = noteboard_document::authored_block(&block);
        assert!(!source.contains("::: native"), "{source}");
        let reopened = Document::open(Format::Markdown, &source);
        assert_eq!(node(&reopened, 0)["type"], block["type"]);
        assert_eq!(node(&reopened, 0)["content"], block["content"]);
        assert_eq!(node(&reopened, 0)["attrs"]["title"], block["attrs"]["title"]);
        if block["type"] == "disclosure" {
            assert_eq!(node(&reopened, 0)["attrs"]["open"], true);
        }
    }
}

#[test]
fn command_blocks_and_boundary_typing_preserve_the_insertion_position() {
    let mut doc = Document::open(Format::Markdown, "左边右边");
    let middle = anchor(0, &[0], "左边".len());
    let formula = json!({"type":"mathBlock","attrs":{"latex":""}});
    let at = doc.insert_rich_command_block(&middle, &middle, formula).unwrap();
    assert_eq!(at, anchor(1, &[], 0));
    assert_eq!(node(&doc, 1)["type"], "mathBlock");
    assert_eq!(doc.block_slice()[2].text, "右边");

    let mut doc = Document::empty(Format::Markdown);
    let start = anchor(0, &[], 0);
    let table = Document::open(Format::Markdown, "| H |\n|---|\n| B |");
    let at = doc.insert_rich_command_block(&start, &start, node(&table, 0).clone()).unwrap();
    assert_eq!(doc.block_slice().len(), 1);
    let (first, _) = doc.rich_subtree_text_range(&at).unwrap();
    assert_eq!(first, anchor(0, &[0, 0, 0, 0], 0));
    let above = doc.write_at_block_boundary(0, false, "首行").unwrap();
    assert_eq!(above, anchor(0, &[0], "首行".len()));
    assert_eq!(node(&doc, 1)["type"], "table");
    let before = doc.source().to_owned();
    assert!(doc.paste_at_rich_boundary(&anchor(1, &[], 0), true, &[json!({"type":"doc"})], "").is_err());
    assert_eq!(doc.source(), before);
    let below = doc.write_at_block_boundary(1, true, "").unwrap();
    assert_eq!(below, anchor(2, &[], 0));
    let boundary = doc.remove_empty_boundary_paragraph(below.block_index).unwrap();
    assert_eq!(boundary, (1, true));
    assert_eq!(doc.block_slice().len(), 2);
    assert!(doc.undo());
    assert!(doc.empty_boundary_paragraph(2));
}

#[test]
fn typing_beside_inline_math_preserves_delimiters_and_a_prose_caret() {
    for (source, formula, byte, expected) in [
        (r"前文 \(x^2\) 后文。", 1, 0, r"前文 新\(x^2\) 后文。"),
        (r"前文 \(x^2\) 后文。", 1, 3, r"前文 \(x^2\)新 后文。"),
        (r"\(x\)", 0, 0, r"新\(x\)"),
        (r"\(x\)", 0, 1, r"\(x\)新"),
        (r"\(x\)\(y\)", 1, 0, r"\(x\)新\(y\)"),
        (r"**粗体**\(x\)$y$", 1, 0, r"**粗体**新\(x\)$y$"),
    ] {
        let mut doc = Document::empty(Format::NoteBoard);
        doc.sync_source(source).unwrap();
        let at = anchor(0, &[formula], byte);
        let caret = doc.replace_rich_selection(&at, &at, "新").unwrap();
        assert_eq!(doc.source(), expected);
        let prose = doc.rich_subtree_node(&caret).unwrap();
        assert_eq!(prose["type"], "text");
        assert!(prose.get("marks").is_none());
        assert_eq!(
            doc.source_byte_at(&caret),
            Some(expected.find('新').unwrap() + "新".len())
        );
        doc.replace_rich_selection(&caret, &caret, "字").unwrap();
        assert_eq!(doc.source(), expected.replace('新', "新字"));
        let reopened = Document::open(Format::NoteBoard, &doc.try_serialize().unwrap());
        assert_eq!(reopened.source(), doc.source());
        assert!(doc.undo());
        assert_eq!(doc.source(), expected);
        assert!(doc.undo());
        assert_eq!(doc.source(), source);
    }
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
fn deleting_a_section_removes_its_last_container_and_leaves_the_next_heading_editable() {
    for body in ["- 甲\n- 乙", "1. 甲\n2. 乙", "- [x] 甲\n- [ ] 乙", "> 甲\n>\n> 乙", "::: fold \"组\"\n甲\n\n乙\n:::"] {
        let source = format!("前文\n\n## 标题\n\n{body}\n\n## 后文");
        let mut doc = Document::open(Format::Markdown, &source);
        let start = doc.rich_block_text_range(1).unwrap().0;
        let end = doc.rich_block_text_range(2).unwrap().1;
        let caret = doc.replace_rich_selection(&end, &start, "").unwrap();
        assert_eq!(doc.source(), "前文\n\n## 后文", "{body}");
        assert_eq!(caret, doc.rich_block_text_range(1).unwrap().0);
        doc.replace_rich_selection(&caret, &caret, "新").unwrap();
        assert_eq!(doc.source(), "前文\n\n## 新后文");
    }
}

#[test]
fn replacing_across_nested_scopes_keeps_unselected_siblings_marks_and_task_state() {
    let source = "- 前文\n- **左**删\n  - 子项\n\n---\n\n- [x] 删[右](https://example.test)\n- [ ] 后文";
    for format in [Format::Markdown, Format::NoteBoard] {
        let mut doc = Document::empty(format);
        doc.sync_source(source).unwrap();
        let from = doc.semantic_anchor_at(source.find('删').unwrap()).unwrap();
        let to = doc.semantic_anchor_at(source.find('右').unwrap()).unwrap();
        let caret = doc.replace_rich_selection(&from, &to, "新").unwrap();
        assert_eq!(doc.block_slice().len(), 2, "{}", doc.source());
        let left = &node(&doc, 0)["content"][1]["content"];
        assert_eq!(left.as_array().unwrap().len(), 1);
        assert_eq!(left[0]["content"][0]["marks"][0]["type"], "bold");
        let right = &node(&doc, 1)["content"][0];
        assert_eq!(right["attrs"]["checked"], true);
        assert_eq!(right["content"][0]["content"][0]["marks"][0]["type"], "link");
        assert_eq!(doc.rich_selection_text(&doc.rich_block_text_range(0).unwrap().0, &caret).unwrap(), "前文\n左新");
        let disk = doc.try_serialize().unwrap();
        let reopened = Document::open(format, &disk);
        assert_eq!(reopened.rich_selection_text(&caret, &reopened.rich_block_text_range(1).unwrap().1).unwrap(), "\n右\n后文");
        assert!(doc.undo());
        assert_eq!(doc.source(), source);
        assert!(doc.redo());
        assert_eq!(doc.try_serialize().unwrap(), disk);
    }
}

#[test]
fn deleting_list_rows_inside_a_quote_keeps_the_unselected_sublist_and_next_row() {
    let source = "> - 前\n>   - 子项\n> - 删除甲\n> - 删除乙\n> - 后";
    let mut doc = Document::open(Format::Markdown, source);
    let left = doc.semantic_anchor_at(source.find("删除甲").unwrap()).unwrap();
    let right = doc.semantic_anchor_at(source.find("删除乙").unwrap() + "删除乙".len()).unwrap();
    let caret = doc.replace_rich_selection(&left, &right, "").unwrap();
    assert_eq!(node(&doc, 0)["content"][0]["content"].as_array().unwrap().len(), 2);
    assert_eq!(doc.rich_selection_text(&doc.rich_block_text_range(0).unwrap().0, &caret).unwrap(), "前\n子项\n");
    doc.replace_rich_selection(&caret, &caret, "新").unwrap();
    assert!(doc.source().contains("新后"), "{}", doc.source());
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
