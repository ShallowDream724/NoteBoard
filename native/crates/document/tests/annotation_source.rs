use noteboard_document::{Document, Format, SemanticAnchor};

fn native(source: &str) -> Document {
    let mut document = Document::empty(Format::NoteBoard);
    document.sync_source(source).unwrap();
    document
}

fn reopen(document: &Document) -> Document {
    let disk = document.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &disk);
    assert_eq!(reopened.source(), document.source());
    assert!(
        document
            .block_slice()
            .iter()
            .map(|b| &b.node)
            .eq(reopened.block_slice().iter().map(|b| &b.node))
    );
    reopened
}

#[test]
fn legacy_alert_and_code_explanations_project_as_references() {
    let disk = include_str!("../../../../examples/rich-document.nb");
    let mut doc = Document::open(Format::NoteBoard, disk);
    for id in ["showcase-welcome", "showcase-code"] {
        assert!(
            doc.source().contains(&format!("::: explain ref={id}\n:::")),
            "{id}"
        );
        assert!(doc.rich_annotation(id).is_some());
        assert!(doc.block_slice().iter().any(|b| {
            b.node
                .as_ref()
                .is_some_and(|n| n["attrs"]["annotationId"] == id)
        }));
    }
    assert_eq!(doc.try_serialize().unwrap(), disk);
    doc.update_rich_annotation("showcase-code", "说明已更新")
        .unwrap();
    let reopened = reopen(&doc);
    assert!(reopened.source().contains("说明已更新"));
}

#[test]
fn shared_definition_can_precede_follow_or_separate_owners() {
    let definition = "::: annotation id=\"term\"\n旧说明\n:::";
    let word = r"关于 \note[ref=term]{词语}。";
    let block = "整段\n\n::: explain ref=term\n:::";
    for parts in [
        [definition, word, block],
        [word, definition, block],
        [word, block, definition],
    ] {
        let original = parts.join("\n\n");
        let mut doc = reopen(&native(&original));
        doc.update_rich_annotation("term", "新说明").unwrap();
        let at = doc
            .semantic_anchor_at(doc.source().find("整段").unwrap())
            .unwrap();
        doc.replace_rich_selection(&at, &at, "前缀").unwrap();
        assert_eq!(
            doc.source(),
            original
                .replace("整段", "前缀整段")
                .replace("旧说明", "新说明")
        );
        let doc = reopen(&doc);
        let pos = doc.source().find("新说明").unwrap();
        let owner = doc.semantic_anchor_at(pos).unwrap();
        assert_eq!(owner.block_index, 0);
        assert_eq!(doc.source_byte_at(&owner), Some(pos));
        assert_eq!(
            doc.block_slice()[1].node.as_ref().unwrap()["content"][1]["marks"][0]["attrs"]["id"],
            "term"
        );
        assert_eq!(
            doc.block_slice()[2].node.as_ref().unwrap()["attrs"]["annotationId"],
            "term"
        );
    }
}

#[test]
fn editing_local_bodies_preserves_anchors_fences_line_endings_and_neighbors() {
    let original = "说明 \\note{**词**}{旧词义} 和 \\note{邻居}{相邻说明}。\r\n\r\n:::: explain\r\n段落说明\r\n::::";
    let mut doc = reopen(&native(original));
    doc.update_rich_annotation("note-1", "新词义").unwrap();
    doc.update_rich_annotation("note-3", "第一段\n第二段")
        .unwrap();
    assert_eq!(
        doc.source(),
        original
            .replace("旧词义", "新词义")
            .replace("段落说明", "第一段\r\n\r\n第二段")
    );
    let mut doc = reopen(&doc);
    let start = doc.semantic_anchor_at(0).unwrap();
    doc.replace_rich_selection(&start, &start, "新").unwrap();
    assert!(!doc.source().contains("::: native"), "{}", doc.source());
    let doc = reopen(&doc);
    for (id, text) in [
        ("note-1", "新词义"),
        ("note-2", "相邻说明"),
        ("note-3", "第二段"),
    ] {
        assert!(doc.rich_annotation(id).unwrap().to_string().contains(text));
    }
}

#[test]
fn removing_explanation_in_source_does_not_resurrect_an_old_disk_reference() {
    let mut doc = reopen(&native("段落\n\n::: explain\n原说明\n:::\n\n结尾"));
    doc.set_source("段落\n\n结尾").unwrap();
    let doc = reopen(&doc);
    assert!(doc.block_slice()[0].node.as_ref().unwrap()["attrs"]["annotationId"].is_null());
}

#[test]
fn new_whole_block_annotation_survives_edit_and_removal() {
    let mut doc = native("## 标题");
    let at = SemanticAnchor {
        block_index: 0,
        path: vec![],
        byte_in_value: 0,
    };
    doc.create_rich_annotation(&at, &at, "补充说明").unwrap();
    assert!(doc.source().contains("::: explain ref=nb-note-1"));
    assert!(!doc.source().contains("::: native"));
    let mut doc = reopen(&doc);
    doc.remove_rich_annotation("nb-note-1").unwrap();
    assert_eq!(reopen(&doc).source().trim(), "## 标题");
}

#[test]
fn dangling_disk_reference_and_ambiguous_source_remain_lossless() {
    let disk = "#!noteboard 1\n@block {\"type\":\"paragraph\",\"attrs\":{\"annotationId\":\"missing\"},\"content\":[{\"type\":\"text\",\"text\":\"原文\"}]}\n";
    let mut doc = Document::open(Format::NoteBoard, disk);
    assert!(doc.source().starts_with("::: preserved id="));
    doc.set_source(&format!("{}\n\n新段", doc.source()))
        .unwrap();
    assert_eq!(
        reopen(&doc).block_slice()[0].node.as_ref().unwrap()["attrs"]["annotationId"],
        "missing"
    );
    let source = "::: annotation term\n甲\n:::\n\n正文\n\n::: explain ref=term\n:::\n\n::: annotation term\n乙\n:::";
    let doc = reopen(&native(source));
    assert!(doc.rich_annotation("term").is_none());
    assert!(
        doc.block_slice()
            .iter()
            .any(|b| b.text.contains("explain ref=term"))
    );
}
