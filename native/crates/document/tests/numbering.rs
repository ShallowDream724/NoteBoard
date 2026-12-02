use noteboard_document::{Document, Format, NumberingEdit, NumberingStyle, SemanticAnchor};
use serde_json::Value;

fn point(block_index: usize, item: usize, byte_in_value: usize) -> SemanticAnchor {
    SemanticAnchor {
        block_index,
        path: vec![item, 0, 0],
        byte_in_value,
    }
}

fn node(document: &Document, block: usize) -> &Value {
    document.block_slice()[block].node.as_ref().unwrap()
}

#[test]
fn restart_and_continue_split_items_and_update_only_linked_siblings() {
    let original = "2. one\n3. two\n4. three\n\nkeep _this_ exactly\n\n7. four\n\n<!-- noteboard-list-boundary -->\n\n10. independent";
    let mut doc = Document::open(Format::Markdown, original);
    assert_eq!(doc.block_slice().len(), 4);
    let selected = point(2, 0, 1);
    let next = doc.numbering_context(&selected).unwrap();
    assert_eq!(next.start, 7);
    assert_eq!(next.next, Some(5));
    assert_eq!(next.previous_text, "three");
    assert_eq!(next.current_text, "four");
    let selected = doc
        .edit_numbering(&selected, &selected, NumberingEdit::Continue)
        .unwrap();
    assert_eq!(node(&doc, 2)["attrs"]["start"], 5);
    assert_eq!(node(&doc, 2)["attrs"]["numbering"], "continue");
    assert_eq!(doc.numbering_context(&selected).unwrap().start, 5);
    let selected = point(0, 1, 2);
    let caret = doc
        .edit_numbering(&selected, &selected, NumberingEdit::Restart(8))
        .unwrap();
    assert_eq!(caret, point(1, 0, 2));
    assert_eq!(node(&doc, 1)["attrs"]["numbering"], "restart");
    assert_eq!(node(&doc, 1)["attrs"]["start"], 8);
    assert_eq!(node(&doc, 3)["attrs"]["start"], 10);
    assert_eq!(node(&doc, 4)["attrs"]["start"], 10);
    assert!(doc.source().contains("keep _this_ exactly"));
    assert!(doc.undo());
    assert_eq!(node(&doc, 2)["attrs"]["start"], 5);
    assert!(doc.undo());
    assert_eq!(doc.source(), original);
}

#[test]
fn style_uses_selection_overlap_or_the_whole_continuation_group() {
    let mut doc = Document::empty(Format::NoteBoard);
    doc.sync_source("1. one\n2. two\n3. three\n\nparagraph\n\n1. four")
        .unwrap();
    let last = point(2, 0, 0);
    doc.edit_numbering(&last, &last, NumberingEdit::Continue)
        .unwrap();
    let from = point(0, 1, 0);
    let to = point(0, 2, 0);
    let caret = doc
        .edit_numbering(&from, &to, NumberingEdit::Style(NumberingStyle::Circle))
        .unwrap();
    assert_eq!(caret, point(1, 0, 0));
    assert_eq!(node(&doc, 1)["attrs"]["numberStyle"], "circle");
    assert!(node(&doc, 0)["attrs"]["numberStyle"].is_null());
    assert!(node(&doc, 2)["attrs"]["numberStyle"].is_null());
    assert!(node(&doc, 4)["attrs"]["numberStyle"].is_null());
    doc.edit_numbering(
        &caret,
        &caret,
        NumberingEdit::Style(NumberingStyle::Chinese),
    )
    .unwrap();
    for block in [0, 1, 2, 4] {
        assert_eq!(node(&doc, block)["attrs"]["numberStyle"], "chinese");
    }
    let serialized = doc.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &serialized);
    assert_eq!(node(&reopened, 1)["attrs"]["numberStyle"], "chinese");
    assert_eq!(NumberingStyle::Chinese.format(1012), "一千零一十二、");
    assert_eq!(NumberingStyle::UpperAlpha.format(52), "AZ.");
    assert_eq!(NumberingStyle::LowerRoman.format(39), "xxxix.");
}

#[test]
fn toggle_uses_target_items_and_keeps_the_deleted_group_start() {
    let original =
        "1. earlier\n\n<!-- noteboard-list-boundary -->\n\n20. head\n\nparagraph\n\n3. next";
    let mut doc = Document::open(Format::Markdown, original);
    let selected = point(3, 0, 0);
    doc.edit_numbering(&selected, &selected, NumberingEdit::Continue)
        .unwrap();
    let head = point(1, 0, 2);
    let caret = doc
        .edit_numbering(&head, &head, NumberingEdit::Toggle)
        .unwrap();
    assert_eq!(caret.path, [0]);
    assert_eq!(node(&doc, 1)["type"], "paragraph");
    assert_eq!(node(&doc, 3)["attrs"]["start"], 20);
    assert!(node(&doc, 3)["attrs"]["numbering"].is_null());
    let revision = doc.revision();
    let now = point(3, 0, 0);
    assert!(
        doc.edit_numbering(&now, &now, NumberingEdit::Restart(1_000_000_000))
            .is_err()
    );
    assert_eq!(revision, doc.revision());
    doc.edit_numbering(&caret, &caret, NumberingEdit::Toggle)
        .unwrap();
    assert_eq!(node(&doc, 1)["type"], "orderedList");
}
