use noteboard_document::{BlockKind, Document, Format, SemanticAnchor, authored_block};
use serde_json::Value;

const GUIDE: &str = include_str!("../../../../skills/noteboard-authoring/SKILL.md");

fn node_at<'a>(node: &'a Value, path: &[usize]) -> &'a Value {
    path.iter().fold(node, |n, &i| &n["content"][i])
}
fn mark_types(n: &Value) -> Vec<&str> {
    n["marks"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| m["type"].as_str().unwrap())
        .collect()
}

#[test]
fn nested_commands_respect_markdown_code_math_escapes_and_duplicate_anchors() {
    let s = r#"同 **同** \b{粗 \color[rgba(255,0,0,.5)]{红\}字}} \blur{\u{隐藏}} \bg[blue]{底} \i{a} \s{b} \(\alpha\) \b{公式 $x_{a}$ 和 `}`} `\blur{code}` \\b{字面}"#;
    let d = Document::open(Format::Markdown, s);
    let b = &d.block_slice()[0];
    let n = b.node.as_ref().unwrap();
    assert!(b.text.contains("红}字") && b.text.contains(r"\blur{code}"));
    for (probe, names) in [
        ("粗 ", vec!["bold"]),
        ("隐藏", vec!["conceal", "underline"]),
        ("底", vec!["highlight"]),
    ] {
        let offset = s.find(probe).unwrap();
        let a = d.semantic_anchor_at(offset).unwrap();
        let target = node_at(n, &a.path);
        assert_eq!(target["type"], "text");
        assert_eq!(mark_types(target), names, "{target}");
        assert_eq!(d.source_byte_at(&a), Some(offset));
    }
    let p = s.find("红").unwrap();
    let a = d.semantic_anchor_at(p + 3).unwrap();
    let target = node_at(n, &a.path);
    assert_eq!(target["marks"][1]["attrs"]["color"], "#ff000080");
    let second = s.find("**同").unwrap() + 2;
    let a = d.semantic_anchor_at(second).unwrap();
    assert_eq!(mark_types(node_at(n, &a.path)), vec!["bold"]);
    assert_eq!(d.source_byte_at(&a), Some(second));
    let p = s.find("alpha").unwrap();
    let a = d.semantic_anchor_at(p).unwrap();
    assert_eq!(node_at(n, &a.path)["type"], "mathInline");
    assert_eq!(d.source_byte_at(&a), Some(p));
}

#[test]
fn note_bodies_and_shared_references_survive_edit_and_legacy_roundtrip() {
    let s = r#"先 \note{首锚}{**正文**}，再 \note[ref=scene]{共享锚}，第三个 \note[ref=scene]{同一说明}。

::: annotation scene
共享的正文
:::

普通段落"#;
    let mut d = Document::empty(Format::NoteBoard);
    d.sync_source(s).unwrap();
    let blocks = d.blocks();
    let store = blocks
        .iter()
        .find(|b| b.kind == BlockKind::Native("annotationStore".into()))
        .unwrap();
    let n = store.node.as_ref().unwrap();
    let ids: Vec<_> = n["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["attrs"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["note-1", "scene"]);
    let body_offset = s.find("正文").unwrap();
    let a = d.semantic_anchor_at(body_offset).unwrap();
    assert_eq!(d.source_byte_at(&a), Some(body_offset));
    assert_eq!(node_at(n, &a.path)["text"], "正文");
    let disk = d.try_serialize().unwrap();
    assert!(!disk.contains("noteboard-source") && !disk.contains("_authorNote"));
    assert_eq!(
        disk.lines()
            .filter(|line| line.starts_with("@child "))
            .count(),
        2
    );
    let mut reopened = Document::open(Format::NoteBoard, &disk);
    assert_eq!(reopened.source(), s);
    reopened
        .set_source(&s.replace("先 ", r"新 \note{前}{前注}，先 "))
        .unwrap();
    let disk = reopened.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &disk);
    let b = reopened.blocks();
    assert_eq!(
        b[0].node.as_ref().unwrap()["content"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let a = reopened
        .semantic_anchor_at(reopened.source().find("首锚").unwrap())
        .unwrap();
    let n = node_at(b[a.block_index].node.as_ref().unwrap(), &a.path);
    assert_eq!(n["marks"][0]["attrs"]["id"], "note-2");
    if let Some(path) = std::env::var_os("NOTEBOARD_ANNOTATION_PROBE_OUTPUT") {
        std::fs::write(path, disk).unwrap();
    }
}

#[test]
fn semantic_positions_follow_native_json_escapes_and_nested_table_paths() {
    let s = r#"::: native version=1
{"type":"paragraph","attrs":{"annotationId":"tag"},"content":[{"type":"text","text":"同\u4e2d\"A\ud83d\ude00"},{"type":"text","text":"同","marks":[{"type":"bold"}]}]}
:::

| 列 | 值 |
| --- | --- |
| 重复 | 重复 |
"#;
    let d = Document::open(Format::Markdown, s);
    let a = SemanticAnchor {
        block_index: 0,
        path: vec![0],
        byte_in_value: "同中".len(),
    };
    assert_eq!(d.source_byte_at(&a), s.find(r#"\"A"#));
    let p = s.find(r#"\ud83d"#).unwrap();
    let a = d.semantic_anchor_at(p).unwrap();
    assert_eq!(a.byte_in_value, "同中\"A".len());
    assert_eq!(d.source_byte_at(&a), Some(p));
    let p = s.rfind("重复").unwrap();
    let a = d.semantic_anchor_at(p).unwrap();
    assert_eq!(a.path, vec![1, 1, 0, 0]);
    assert_eq!(d.source_byte_at(&a), Some(p));
}

#[test]
fn malformed_or_unknown_notes_remain_literal_and_no_body_is_invented() {
    for s in [
        r"\note[ref=missing]{锚}",
        r"\note{外 \note{内}{体}}{说明}",
        r"\future[opt]{内容}",
    ] {
        let d = Document::open(Format::Markdown, s);
        let b = d.blocks();
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].text, s);
    }
    let n = serde_json::json!({"type":"paragraph","content":[{"type":"text","text":"秘密","marks":[{"type":"conceal"}]}]});
    let s = authored_block(&n);
    assert_eq!(s, r"\blur{秘密}");
}

#[test]
fn native_inline_and_incomplete_command_stop_at_real_block_boundaries() {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    let atom = serde_json::json!({"type":"mathInline","attrs":{"latex":"x+y","delimiter":"$"}});
    let encoded = URL_SAFE_NO_PAD.encode(atom.to_string());
    let source = format!("数学 \\native[version=1]{{{encoded}}}\n\n\\b{{未完成\n# 后续");
    let d = Document::open(Format::Markdown, &source);
    let blocks = d.blocks();
    assert_eq!(blocks[0].node.as_ref().unwrap()["content"][1], atom);
    assert_eq!(blocks[1].text, r"\b{未完成");
    assert_eq!(blocks[2].kind, BlockKind::Heading(1));
}

#[test]
fn built_in_guide_body_examples_render_in_the_native_editor() {
    let guide = GUIDE.replace("\r\n", "\n");
    let source = guide
        .split("```noteboard\n")
        .skip(1)
        .map(|example| example.split_once("\n```").unwrap().0)
        .collect::<Vec<_>>()
        .join("\n\n");
    let document = Document::open(Format::Markdown, &source);
    let blocks = document.block_slice();
    let types: Vec<_> = blocks
        .iter()
        .map(|block| block.node.as_ref().unwrap()["type"].as_str().unwrap())
        .collect();
    for kind in [
        "disclosure",
        "table",
        "image",
        "imageCollection",
        "annotationStore",
    ] {
        assert!(types.contains(&kind), "missing {kind} in {types:?}");
    }
    assert!(!types.contains(&"authoringRaw"), "{types:?}");
}

#[test]
fn guide_grid_keeps_the_header_hierarchy_and_skips_covered_cells() {
    let guide = GUIDE.replace("\r\n", "\n");
    let source = guide.split_once("```noteboard-windows\n").unwrap().1.split_once("\n```").unwrap().0;
    for format in [Format::Markdown, Format::NoteBoard] {
        let mut document = Document::empty(format);
        document.sync_source(source).unwrap();
        let disk = document.try_serialize().unwrap();
        let reopened = Document::open(format, &disk);
        let [block] = reopened.block_slice() else { panic!("expected one table") };
        let table = block.node.as_ref().unwrap();
        assert_eq!(table["type"], "table");
        assert_eq!(node_at(table, &[0, 0])["attrs"]["rowspan"], 3);
        assert_eq!(node_at(table, &[1, 1])["attrs"]["colspan"], 2);
        assert_eq!(node_at(table, &[2, 3])["type"], "tableHeader");
        assert_eq!(node_at(table, &[4, 0, 0, 0])["text"], "沙洲");
        assert_eq!(node_at(table, &[5, 0])["attrs"]["colspan"], 2);
    }
}

#[test]
fn built_in_guide_nb_file_opens_and_round_trips_after_editing() {
    let guide = GUIDE.replace("\r\n", "\n");
    let disk = guide
        .split_once("```nb\n")
        .and_then(|(_, example)| example.split_once("\n```"))
        .unwrap()
        .0;
    let mut document = Document::open(Format::NoteBoard, disk);
    let source = document.source().to_owned();
    assert_eq!(document.try_serialize().unwrap(), disk);
    assert_eq!(document.blocks().len(), 3);
    assert_eq!(document.blocks()[0].kind, BlockKind::Heading(1));
    assert!(source.contains("**复测**"));

    document
        .set_source(&source.replace("温度", "湿度"))
        .unwrap();
    let edited = document.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &edited);
    let blocks = reopened.blocks();
    let table = blocks[2].node.as_ref().unwrap();
    assert_eq!(table["type"], "table");
    assert_eq!(table["attrs"]["tableAlign"], "center");
    assert_eq!(node_at(table, &[0, 0])["type"], "tableHeader");
    assert_eq!(node_at(table, &[1, 0, 0, 0])["text"], "湿度");
}
