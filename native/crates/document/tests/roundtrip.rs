use noteboard_document::{BlockKind, Document, Format};
use serde_json::{Value, json};

fn paragraph(text: &str) -> Value {
    json!({"type":"paragraph","content":[{"type":"text","text":text}]})
}

#[test]
fn markdown_keeps_bytes_and_rejects_split_unicode() {
    let src = "\u{feff}# 标题\r\n\r\n**强调** and $x$\r\n";
    let mut d = Document::open(Format::Markdown, src);
    assert_eq!(d.serialize(), src);
    let start = src.find('强').unwrap();
    assert!(d.replace(start + 1..start + 2, "a").is_err());
    d.replace(start..start + "强".len(), "重").unwrap();
    assert_eq!(d.serialize(), src.replace('强', "重"));
    assert!(d.undo());
    assert_eq!(d.source(), src);
    assert!(!d.is_dirty());
    assert!(d.redo());
    d.mark_saved();
    assert!(!d.is_dirty());
    d.replace(start..start, "新").unwrap();
    assert!(d.undo() && !d.is_dirty());
}

#[test]
fn rich_md_nodes_and_utf8_ranges() {
    let source = "# 标题\n\n- [x] **完成**\n- [ ] 阅读\n\n| 项目 | 值 |\n| :--- | ---: |\n| Ａ | 2 |\n\n$$\nx^2\n$$\n\n\x60\x60\x60mermaid\ngraph LR\nA-->B\n\x60\x60\x60\n\n![图](foo.png)";
    let doc = Document::open(Format::Markdown, source);
    let blocks = doc.blocks();
    assert_eq!(
        blocks.iter().map(|b| &b.kind).collect::<Vec<_>>(),
        [
            &BlockKind::Heading(1),
            &BlockKind::List,
            &BlockKind::Table,
            &BlockKind::Math,
            &BlockKind::Diagram("mermaid".into()),
            &BlockKind::Image
        ]
    );
    assert_eq!(
        blocks[1].node.as_ref().unwrap()["content"][0]["attrs"]["checked"],
        true
    );
    assert_eq!(
        blocks[1].node.as_ref().unwrap()["content"][0]["content"][0]["content"][0]["marks"][0]["type"],
        "bold"
    );
    assert_eq!(
        blocks[2].node.as_ref().unwrap()["content"][0]["content"][1]["attrs"]["align"],
        "right"
    );
    assert_eq!(&source[blocks[3].range.clone()], "$$\nx^2\n$$");
    assert_eq!(blocks[4].text, "graph LR\nA-->B");
    assert_eq!(
        doc.block_at(source.find('图').unwrap())
            .unwrap()
            .node
            .unwrap()["attrs"]["src"],
        "foo.png"
    );
}

#[test]
fn bad_and_unknown_records_survive_neighbor_edit_including_raw_bytes() {
    let invalid = "@block {broken";
    let unknown = "@block {\"type\":\"future\",\"payload\":1}";
    let row = "@child {bad row";
    let known =
        "@block  { \"type\": \"paragraph\", \"content\":[{\"type\":\"text\",\"text\":\"keep\"}] }";
    let src = format!(
        "\u{feff}#!noteboard 1\r\n@meta {{\"future\":{{\"id\":1}}}}\r\n{known}\r\n{unknown}\r\n{invalid}\r\n@block {{\"type\":\"table\"}}\r\n{row}\r\n@block {}\r\n",
        paragraph("edit here")
    );
    let mut d = Document::open(Format::NoteBoard, &src);
    assert_eq!(d.serialize(), src);
    assert_eq!(
        d.blocks()
            .iter()
            .filter(|b| b.kind == BlockKind::Error)
            .count(),
        2
    );
    let at = d.source().find("edit here").unwrap();
    d.replace(at..at + 4, "changed").unwrap();
    let saved = d.try_serialize().unwrap();
    assert!(saved.contains(&format!("{known}\r\n{unknown}\r\n{invalid}\r\n")));
    assert!(saved.contains(&format!("{row}\r\n")));
    assert!(saved.starts_with("\u{feff}#!noteboard 1\r\n@meta {\"future\":{\"id\":1}}"));
    assert!(
        Document::open(Format::NoteBoard, &saved)
            .blocks()
            .iter()
            .any(|b| b.text == "changed here")
    );
    assert!(d.undo());
    assert_eq!(d.serialize(), src);
}

#[test]
fn authoring_validated_against_frames_and_duplicate_blocks_stay_in_place() {
    let left =
        "@block { \"type\": \"paragraph\", \"content\":[{\"type\":\"text\",\"text\":\"同\"}]}";
    let right =
        "@block {\"content\":[{\"text\":\"同\",\"type\":\"text\"}], \"type\":\"paragraph\"}";
    let meta = json!({"app":{"v":2},"authoring":{"version":1,"source":"同\n\n同","custom":true}});
    let src = format!("#!noteboard 1\n@meta {meta}\n{left}\n{right}\n");
    let mut doc = Document::open(Format::NoteBoard, &src);
    doc.set_source("新\n\n同").unwrap();
    let saved = doc.serialize();
    assert!(saved.contains(right) && !saved.contains(left));
    let line = saved.lines().nth(1).unwrap();
    let m: Value = serde_json::from_str(&line[6..]).unwrap();
    assert_eq!(m["authoring"]["source"], "新\n\n同");
    assert_eq!(m["app"]["v"], 2);
    assert_eq!(m["authoring"]["custom"], true);
    let stale = src.replace("\"source\":\"同\\n\\n同\"", "\"source\":\"错误\"");
    assert_eq!(
        Document::open(Format::NoteBoard, &stale).source(),
        "同\n\n同"
    );
}

#[test]
fn declarative_blocks_preserve_structure_and_source_anchors() {
    let source = "::: fold \"说明\" open\n::: tip title=\"一起 观察\"\n中文\n:::\n:::\n\n::: pic 1*2 right 75%\n- ![甲](a.png)\n  图注\n-\n:::\n\n::: table widths=[70, 90]\n| A | B |\n|---|---|\n| 1 | 2 |\n\n表注\n:::";
    let mut d = Document::empty(Format::NoteBoard);
    d.sync_source(source).unwrap();
    let b = d.blocks();
    assert_eq!(b.len(), 3);
    let fold = b[0].node.as_ref().unwrap();
    assert_eq!(fold["type"], "disclosure");
    assert_eq!(fold["content"][0]["type"], "githubAlert");
    assert_eq!(fold["content"][0]["attrs"]["title"], "一起 观察");
    let grid = b[1].node.as_ref().unwrap();
    assert_eq!(grid["attrs"]["columns"], 2);
    assert_eq!(grid["content"][0]["content"][0]["attrs"]["src"], "a.png");
    assert_eq!(
        grid["content"][0]["content"][1]["content"][0]["text"],
        "图注"
    );
    let table = b[2].node.as_ref().unwrap();
    assert_eq!(table["attrs"]["caption"], "表注");
    assert_eq!(
        table["content"][0]["content"][1]["attrs"]["colwidth"][0],
        90.0
    );
    let p = source.find("图注").unwrap();
    assert_eq!(d.resolve_anchor(d.anchor_at(p).unwrap()), Some(p));
    assert_eq!(
        Document::open(Format::NoteBoard, &d.serialize()).source(),
        source
    );
}

#[test]
fn changing_one_child_preserves_the_other_records_byte_for_byte() {
    let row = |s: &str| json!({"type":"tableRow","content":[{"type":"tableCell","content":[paragraph(s)]}]});
    let shell = "@block   { \"type\":\"table\", \"attrs\":{\"caption\":\"C\"} }";
    let retained = format!("@child   {}  ", row("后"));
    let src = format!(
        "#!noteboard 1\n{shell}\n@child {}\n@child broken\n{retained}\n",
        row("前")
    );
    let mut d = Document::open(Format::NoteBoard, &src);
    let at = d.source().find("前").unwrap();
    d.replace(at..at + "前".len(), "修改").unwrap();
    let saved = d.serialize();
    assert!(saved.contains(shell));
    assert!(saved.contains(&format!("@child broken\n{retained}\n")));
    let reopened = Document::open(Format::NoteBoard, &saved);
    assert!(reopened.blocks()[0].text.contains("修改"));
}

#[test]
fn failed_reserved_edit_keeps_buffer_and_missing_header_cannot_be_overwritten() {
    let mut doc = Document::empty(Format::NoteBoard);
    doc.sync_source("::: native version=1\n{\"type\":broken}\n:::")
        .unwrap();
    assert!(doc.try_serialize().is_err());
    assert!(doc.source().contains("broken"));
    let mut broken = Document::open(Format::NoteBoard, "");
    assert_eq!(broken.blocks()[0].kind, BlockKind::Error);
    assert_eq!(broken.serialize(), "");
    broken.sync_source("编辑").unwrap();
    assert!(broken.try_serialize().is_err());
}

#[test]
fn canonical_fixture_edits_reopen_in_native_and_optional_web_codec_probe() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/rich-document.nb");
    let fixture = std::fs::read_to_string(dir).unwrap();
    let mut d = Document::open(Format::NoteBoard, &fixture);
    assert_eq!(d.serialize(), fixture);
    let title = d
        .blocks()
        .into_iter()
        .find(|b| b.kind == BlockKind::Heading(1))
        .unwrap();
    assert_eq!(title.text, "欢迎使用 NoteBoard");
    let at = d.source()[title.range.clone()].find("NoteBoard").unwrap() + title.range.start;
    d.replace(at..at + "NoteBoard".len(), "NoteBoard Native")
        .unwrap();
    let updated = d.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &updated);
    assert!(
        reopened
            .blocks()
            .iter()
            .any(|b| b.text == "欢迎使用 NoteBoard Native")
    );
    assert!(reopened.blocks().iter().any(|b| b.kind == BlockKind::Table));
    assert!(
        reopened
            .blocks()
            .iter()
            .any(|b| matches!(b.kind, BlockKind::Diagram(_)))
    );
    let original: Vec<_> = fixture.lines().collect();
    let written: Vec<_> = updated.lines().collect();
    assert_eq!(original.len(), written.len());
    assert_eq!(
        original
            .iter()
            .zip(&written)
            .filter(|(a, b)| a != b)
            .count(),
        1
    );
    if let Some(path) = std::env::var_os("NOTEBOARD_CODEC_PROBE_OUTPUT") {
        std::fs::write(path, updated).unwrap();
    }
}
