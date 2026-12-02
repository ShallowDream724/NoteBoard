use noteboard_document::{Document, Format, LinkedMergeReason};

#[test]
fn merges_disjoint_edits_without_rewriting_unmodified_frames() {
    let diagram = "@block { \"type\": \"mermaidBlock\", \"attrs\": {\"code\":\"graph TD; A-->B\",\"displayMode\":\"full\"} }\r\n";
    let unknown = "@block { \"type\": \"futureNode\", \"attrs\": {\"keep\":true} }\n";
    let original = format!(
        "#!noteboard 1\r\n@block {{\"type\":\"paragraph\",\"attrs\":{{\"textAlign\":\"right\"}},\"content\":[{{\"type\":\"text\",\"text\":\"alpha middle omega\",\"marks\":[{{\"type\":\"bold\"}}]}}]}}\n{diagram}{unknown}"
    );
    let base = Document::open(Format::NoteBoard, &original);
    let mut local = Document::open(Format::NoteBoard, &original);
    local
        .set_source(&base.source().replace("alpha", "ALPHA"))
        .unwrap();
    let portable = base.portable_markdown(None).unwrap();
    let projection = Document::open(Format::Markdown, &portable);
    let external = Document::open(Format::Markdown, &portable.replace("omega", "OMEGA"));
    let result = local
        .merge_linked_markdown(&base, &projection, &external, &[])
        .unwrap();
    assert_eq!(result.changed_blocks, 1);
    assert_eq!(local.block_slice()[0].text, "ALPHA middle OMEGA");
    let styled = local.block_slice()[0].node.as_ref().unwrap();
    assert_eq!(styled["attrs"]["textAlign"], "right");
    assert_eq!(styled["content"][0]["marks"][0]["type"], "bold");
    let disk = local.try_serialize().unwrap();
    assert!(disk.contains(diagram));
    assert!(disk.contains(unknown));
    assert!(local.undo());
    assert_eq!(local.block_slice()[0].text, "ALPHA middle omega");
    assert!(local.redo());
    let external = Document::open(Format::Markdown, &portable.replace("omega", "新的文字😀"));
    local
        .merge_linked_markdown(&base, &projection, &external, &result.patches)
        .unwrap();
    assert_eq!(local.block_slice()[0].text, "ALPHA middle 新的文字😀");
}

#[test]
fn refuses_overlap_ambiguous_styles_and_moved_paragraphs_without_touching_source() {
    let before = "a😀z";
    let base = Document::open(Format::Markdown, before);
    let mut local = Document::open(Format::Markdown, "a😁z");
    let remote = Document::open(Format::Markdown, "a😄z");
    let result = local
        .merge_linked_markdown(&base, &base, &remote, &[])
        .unwrap_err();
    assert_eq!(result.reason, LinkedMergeReason::Overlap);
    assert_eq!(local.source(), "a😁z");
    assert!(!local.undo());

    let base = Document::open(Format::Markdown, "**abc**def");
    let projection = Document::open(Format::Markdown, "abcdef");
    let mut local = Document::open(Format::Markdown, base.source());
    let remote = Document::open(Format::Markdown, "a NEW f");
    let result = local
        .merge_linked_markdown(&base, &projection, &remote, &[])
        .unwrap_err();
    assert_eq!(result.reason, LinkedMergeReason::AmbiguousStyle);
    assert_eq!(local.source(), base.source());

    let base = Document::open(Format::Markdown, "first\n\nsecond");
    let mut local = Document::open(Format::Markdown, base.source());
    let remote = Document::open(Format::Markdown, "second\n\nfirst");
    let result = local
        .merge_linked_markdown(&base, &base, &remote, &[])
        .unwrap_err();
    assert_eq!(result.reason, LinkedMergeReason::Structure);
    assert_eq!(local.source(), base.source());
}
