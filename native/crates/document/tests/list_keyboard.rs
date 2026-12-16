use noteboard_document::{
    Document, Format, NumberingEdit, NumberingStyle, RichFormat, SemanticAnchor,
    list_item_body_start,
};
use serde_json::Value;

#[test]
fn a_folded_body_or_empty_first_line_followed_by_content_is_not_an_empty_container() {
    let source = "前文\n\n::: fold \"折叠\"\n::: blank\n:::\n\n隐藏的正文\n:::\n\n后文";
    let doc = document(Format::NoteBoard, source);
    let fold = node(&doc, 1);
    assert_eq!(fold["type"], "disclosure");
    assert_eq!(fold["content"].as_array().unwrap().len(), 2);
    let first = doc.rich_block_text_range(1).unwrap().0;
    assert!(doc.empty_rich_container(&first).is_none());
    assert!(
        doc.empty_rich_container(&doc.rich_block_text_range(2).unwrap().0)
            .is_none()
    );
}

fn document(format: Format, text: &str) -> Document {
    let mut doc = Document::empty(format);
    doc.sync_source(text).unwrap();
    doc
}
fn node(doc: &Document, i: usize) -> &Value {
    doc.block_slice()[i].node.as_ref().unwrap()
}
fn point(doc: &Document, text: &str, offset: usize) -> SemanticAnchor {
    doc.semantic_anchor_at(doc.source().find(text).unwrap() + offset)
        .unwrap()
}
fn undo_redo(doc: &mut Document, original: &str) {
    let edited = doc.source().to_owned();
    assert!(doc.undo());
    assert_eq!(doc.source(), original);
    assert!(doc.redo());
    assert_eq!(doc.source(), edited);
}
fn mapped(doc: &Document, at: &SemanticAnchor) {
    let source = doc
        .source_byte_at(at)
        .unwrap_or_else(|| panic!("missing caret {at:?} in {}", doc.source()));
    assert_eq!(
        doc.semantic_anchor_at(source).as_ref(),
        Some(at),
        "{}",
        doc.source()
    );
}

#[test]
fn enter_renumbers_linked_fragments_and_empty_item_exits_in_one_undo_step() {
    for format in [Format::Markdown, Format::NoteBoard] {
        let mut doc = document(format, "9. 初始\n10. 第二\n\n正文\n\n1. 接续");
        let linked = point(&doc, "接续", 0);
        doc.edit_numbering(&linked, &linked, NumberingEdit::Continue)
            .unwrap();
        let at = point(&doc, "初始", "初始".len());
        let before = doc.source().to_owned();
        let empty = doc.break_rich_selection(&at, &at, false).unwrap();
        assert_eq!(doc.numbering_context(&empty).unwrap().start, 10);
        assert_eq!(node(&doc, 2)["attrs"]["start"], 12);
        assert_eq!(empty.path, [1, 0]);
        mapped(&doc, &empty);
        undo_redo(&mut doc, &before);
        let before = doc.source().to_owned();
        let caret = doc.break_rich_selection(&empty, &empty, false).unwrap();
        assert_eq!(node(&doc, caret.block_index)["type"], "paragraph");
        assert_eq!(node(&doc, 2)["attrs"]["start"], 10);
        assert_eq!(node(&doc, 4)["attrs"]["start"], 11);
        undo_redo(&mut doc, &before);
        let saved = doc.try_serialize().unwrap();
        let reopened = Document::open(format, &saved);
        assert_eq!(node(&reopened, 4)["attrs"]["start"], 11);
    }
}

#[test]
fn heading_lists_keep_real_headings_marks_and_normal_size_for_a_new_row() {
    for format in [Format::Markdown, Format::NoteBoard] {
        let mut doc = document(format, "## **章节**\n\n正文");
        let at = point(&doc, "章节", "章节".len());
        let end = point(&doc, "正文", "正文".len());
        let caret = doc
            .edit_numbering(&at, &end, NumberingEdit::Toggle)
            .unwrap();
        let item = &node(&doc, 0)["content"][0];
        assert_eq!(list_item_body_start(item), 1);
        assert_eq!(item["content"][1]["attrs"]["level"], 2);
        assert_eq!(item["content"][1]["content"][0]["marks"][0]["type"], "bold");
        assert_eq!(doc.rich_block_text_range(0).unwrap().0.path, [0, 1, 0]);
        assert_eq!(doc.numbering_context(&caret).unwrap().current_text, "章节");
        assert_eq!(caret.path, [0, 1, 0]);
        let saved = doc.try_serialize().unwrap();
        let mut doc = Document::open(format, &saved);
        let empty = doc.break_rich_selection(&caret, &caret, false).unwrap();
        assert_eq!(empty.path, [1, 0]);
        assert_eq!(
            node(&doc, 0)["content"][1]["content"][0]["type"],
            "paragraph"
        );
        assert_eq!(doc.numbering_context(&empty).unwrap().start, 2);
        mapped(&doc, &empty);
        let start = doc.rich_block_text_range(0).unwrap().0;
        assert!(doc.at_rich_list_item_start(&start));
        let (start, _) = doc
            .format_rich_selection(&start, &start, RichFormat::LiftListItem)
            .unwrap();
        assert_eq!(start.path, [0]);
        assert_eq!(node(&doc, 0)["type"], "heading");
        assert_eq!(doc.rich_paragraph_level(&start), Some(2));
    }
}

#[test]
fn task_split_preserves_marks_nested_content_and_checks_only_the_original_task() {
    let source = "- [x] **头尾**\n  - 子项\n- [ ] 最后";
    let mut doc = document(Format::Markdown, source);
    let at = point(&doc, "头尾", "头".len());
    let caret = doc.break_rich_selection(&at, &at, false).unwrap();
    let rows = &node(&doc, 0)["content"];
    assert_eq!(rows[0]["attrs"]["checked"], true);
    assert_eq!(rows[1]["attrs"]["checked"], false);
    assert_eq!(rows[1]["content"][1]["type"], "bulletList");
    assert_eq!(
        rows[1]["content"][0]["content"][0]["marks"][0]["type"],
        "bold"
    );
    assert_eq!(caret.path, [1, 0, 0]);
    mapped(&doc, &caret);
    undo_redo(&mut doc, source);
    let before = doc.source().to_owned();
    let soft = doc.break_rich_selection(&caret, &caret, true).unwrap();
    assert_eq!(node(&doc, 0)["content"].as_array().unwrap().len(), 3);
    assert_eq!(
        node(&doc, 0)["content"][1]["content"][0]["content"][0]["type"],
        "hardBreak"
    );
    assert_eq!(soft.byte_in_value, 1);
    mapped(&doc, &soft);
    undo_redo(&mut doc, &before);
}

#[test]
fn backspace_lifts_then_joins_without_consuming_text_or_later_items() {
    for source in [
        "5. 甲\n6. **乙**\n7. 丙",
        "- [x] 甲\n- [ ] **乙**\n- [ ] 丙",
        "- 甲\n- **乙**\n- 丙",
    ] {
        let mut doc = document(Format::Markdown, source);
        let at = point(&doc, "乙", 0);
        let (at, _) = doc
            .format_rich_selection(&at, &at, RichFormat::LiftListItem)
            .unwrap();
        let before = doc.source().to_owned();
        assert_eq!(doc.block_slice()[1].text, "乙");
        assert!(doc.can_join_previous_list(&at));
        let caret = doc.join_previous_list(&at).unwrap();
        assert_eq!(doc.block_slice()[0].text, "甲乙");
        assert_eq!(doc.block_slice()[1].text, "丙");
        assert_eq!(caret.byte_in_value, "甲".len());
        assert_eq!(
            node(&doc, 0)["content"][0]["content"][0]["content"][1]["marks"][0]["type"],
            "bold"
        );
        undo_redo(&mut doc, &before);
        assert!(doc.undo() && doc.undo());
        assert_eq!(doc.source(), source);
    }
}

#[test]
fn marker_rule_respects_explicit_starts_and_undo_restores_the_literal() {
    for format in [Format::Markdown, Format::NoteBoard] {
        for (marker, kind, number) in [
            ("9. ", "orderedList", 9),
            ("(18) ", "orderedList", 18),
            ("- ", "bulletList", 0),
            ("[x] ", "taskList", 0),
        ] {
            let mut doc = Document::empty(format);
            let start = SemanticAnchor::block(0);
            assert!(doc.recognizes_list_input(&start, marker));
            let literal = doc.replace_rich_selection(&start, &start, marker).unwrap();
            let before = doc.source().to_owned();
            let caret = doc.complete_rich_list_marker(&literal).unwrap();
            assert_eq!(node(&doc, 0)["type"], kind);
            mapped(&doc, &caret);
            if number != 0 {
                let context = doc.numbering_context(&caret).unwrap();
                assert_eq!(context.start, number);
                if marker.starts_with('(') {
                    assert_eq!(context.style, NumberingStyle::Paren);
                }
            }
            undo_redo(&mut doc, &before);
            assert!(doc.undo());
            assert_eq!(doc.block_slice()[0].text, marker);
        }
    }
    let doc = Document::empty(Format::Markdown);
    for input in [
        "A. ",
        "IV. ",
        "0. ",
        "1000000000. ",
        "2.3 ",
        "3.",
        "正文 3. ",
    ] {
        assert!(!doc.recognizes_list_input(&SemanticAnchor::block(0), input));
    }
}

#[test]
fn typed_checkbox_can_complete_a_bullet_created_by_the_first_space() {
    let mut doc = document(Format::Markdown, "- 保留\n- [x]");
    let at = doc.rich_block_text_range(0).unwrap().1;
    assert!(doc.recognizes_list_input(&at, " "));
    let typed = doc.replace_rich_selection(&at, &at, " ").unwrap();
    let caret = doc.complete_rich_list_marker(&typed).unwrap();
    assert_eq!(node(&doc, 0)["type"], "bulletList");
    assert_eq!(node(&doc, 1)["content"][0]["attrs"]["checked"], true);
    assert_eq!(caret.path, [0, 0]);
}

#[test]
fn mixed_selection_keeps_direction_heading_and_numbering_across_three_list_types() {
    let source = "7. 原编号\n\n## 标题\n\n- 普通项\n\n<!-- noteboard-list-boundary -->\n\n- [x] 任务\n- [ ] 保留";
    let mut doc = document(Format::Markdown, source);
    let from = point(&doc, "原编号", 0);
    let to = point(&doc, "任务", "任务".len());
    let (to, from) = doc
        .edit_numbering_selection(&to, &from, NumberingEdit::Toggle)
        .unwrap();
    assert_eq!(doc.numbering_context(&to).unwrap().start, 10);
    assert_eq!(doc.numbering_context(&from).unwrap().start, 7);
    assert_eq!(doc.rich_paragraph_level(&point(&doc, "标题", 0)), Some(2));
    assert_eq!(node(&doc, 4)["type"], "taskList");
    undo_redo(&mut doc, source);
    let (to, from) = doc
        .format_rich_selection(&to, &from, RichFormat::TaskList)
        .unwrap();
    for i in 0..4 {
        assert_eq!(node(&doc, i)["type"], "taskList");
        assert_eq!(node(&doc, i)["content"][0]["attrs"]["checked"], false);
    }
    let (to, from) = doc
        .format_rich_selection(&to, &from, RichFormat::BulletList)
        .unwrap();
    assert!(to.block_index > from.block_index);
    for i in 0..4 {
        assert_eq!(node(&doc, i)["type"], "bulletList");
    }
    doc.format_rich_selection(&from, &to, RichFormat::BulletList)
        .unwrap();
    assert_eq!(node(&doc, 1)["type"], "heading");
    assert_eq!(node(&doc, 4)["type"], "taskList");
}

#[test]
fn nested_empty_item_lifts_once_and_explicit_styles_survive_enter_and_reopen() {
    let mut doc = document(Format::NoteBoard, "5. 父\n   - 子\n6. 后");
    let at = point(&doc, "子", "子".len());
    let empty = doc.break_rich_selection(&at, &at, false).unwrap();
    let lifted = doc.break_rich_selection(&empty, &empty, false).unwrap();
    assert_eq!(lifted.path, [1, 0]);
    assert_eq!(doc.numbering_context(&lifted).unwrap().start, 6);
    let at = point(&doc, "后", "后".len());
    let at = doc
        .edit_numbering(&at, &at, NumberingEdit::Restart(57))
        .unwrap();
    for style in [
        NumberingStyle::UpperRoman,
        NumberingStyle::LowerAlpha,
        NumberingStyle::Chinese,
        NumberingStyle::Circle,
        NumberingStyle::Box,
    ] {
        let selected = doc
            .edit_numbering(&at, &at, NumberingEdit::Style(style))
            .unwrap();
        let empty = doc
            .break_rich_selection(&selected, &selected, false)
            .unwrap();
        let saved = doc.try_serialize().unwrap();
        let reopened = Document::open(Format::NoteBoard, &saved);
        let info = reopened.numbering_context(&empty).unwrap();
        assert_eq!((info.start, info.style), (58, style));
        assert!(doc.undo());
    }
}
