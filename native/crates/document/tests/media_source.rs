use noteboard_document::{Document, Format};
use serde_json::json;

#[test]
fn old_plain_caption_and_layout_are_editable_without_changing_untouched_records() {
    let image = json!({"type":"image","attrs":{
        "src":"./assets/evening.png","alt":"夕阳下的群山与飞鸟",
        "width":"50%","align":"center","caption":"暮色里的群山，一天的观察在这里收尾。"
    }});
    let disk = format!("#!noteboard 1\r\n@block {image}\r\n");
    let mut doc = Document::open(Format::NoteBoard, &disk);
    assert_eq!(
        doc.source(),
        "::: pic center 50%\n![夕阳下的群山与飞鸟](./assets/evening.png)\n\n暮色里的群山，一天的观察在这里收尾。\n:::"
    );
    assert_eq!(doc.serialize(), disk);
    let source = doc
        .source()
        .replace("center 50%", "r 65%")
        .replace("暮色", "**暮色**");
    doc.set_source(&source).unwrap();
    let reopened = Document::open(Format::NoteBoard, &doc.serialize());
    assert_eq!(reopened.source(), source);
    let blocks = reopened.blocks();
    let attrs = &blocks[0].node.as_ref().unwrap()["attrs"];
    assert_eq!(attrs["width"], "65%");
    assert_eq!(attrs["align"], "right");
    assert_eq!(attrs["caption"], image["attrs"]["caption"]);
    assert_eq!(attrs["captionContent"][0]["marks"][0]["type"], "bold");
}

#[test]
fn rich_figure_escapes_the_destination_alt_and_title() {
    let image = json!({"type":"image","attrs":{
        "src":"./旅程 (1)/a.png","title":"“甲”与\"乙\"","alt":"[海] *山*",
        "captionStyle":"figure","caption":"晨光\n来源","captionContent":[
            {"type":"text","text":"晨光","marks":[{"type":"bold"}]},
            {"type":"hardBreak"},
            {"type":"text","text":"来源","marks":[{"type":"link","attrs":{"href":"https://example.test"}}]}
        ]
    }});
    let disk = format!("#!noteboard 1\n@block {image}\n");
    let doc = Document::open(Format::NoteBoard, &disk);
    assert!(
        doc.source().starts_with("::: pic caption-style=figure\n"),
        "{}",
        doc.source()
    );
    assert!(
        doc.source()
            .contains("**晨光**  \n[来源](https://example.test)")
    );
    let blocks = doc.blocks();
    let attrs = &blocks[0].node.as_ref().unwrap()["attrs"];
    for key in [
        "src",
        "alt",
        "title",
        "captionStyle",
        "caption",
        "captionContent",
    ] {
        assert_eq!(attrs[key], image["attrs"][key]);
    }
}

#[test]
fn collections_preserve_slot_order_empty_positions_and_both_caption_levels() {
    let slot = json!({"type":"imageSlot","content":[
        {"type":"image","attrs":{"src":"./morning.png"}},
        {"type":"paragraph","content":[{"type":"text","text":"第一幕","marks":[{"type":"italic"}]}]}
    ]});
    let second = r#"@child { "type": "imageSlot" }"#;
    for (layout, label) in [("grid", "pic 1*2"), ("carousel", "slide print-cols=2")] {
        let group = json!({"type":"imageCollection","attrs":{"layout":layout,"columns":2,"caption":"旅程"}});
        let disk = format!("#!noteboard 1\n@block {group}\n@child {slot}\n{second}\n");
        let mut doc = Document::open(Format::NoteBoard, &disk);
        assert_eq!(
            doc.source(),
            format!("::: {label}\n- ![](./morning.png)\n  *第一幕*\n-\n\n旅程\n:::")
        );
        assert_eq!(doc.serialize(), disk);
        let edited = doc.source().replace("第一幕", "第二幕");
        doc.set_source(&edited).unwrap();
        assert!(doc.serialize().contains(second));
        let reopened = Document::open(Format::NoteBoard, &doc.serialize());
        assert_eq!(reopened.source(), edited);
        let blocks = reopened.blocks();
        let group = blocks[0].node.as_ref().unwrap();
        assert_eq!(
            group["content"][0]["content"][1]["content"][0]["text"],
            "第二幕"
        );
        assert_eq!(group["content"][1], json!({"type":"imageSlot"}));
        assert_eq!(group["attrs"]["caption"], "旅程");
    }
}

#[test]
fn only_lossless_pictures_get_a_readable_projection() {
    for attrs in [
        json!({"src":"a.png","custom":{"angle":30}}),
        json!({"src":"a.png","caption":"甲","captionContent":[{"type":"text","text":"乙"}]}),
    ] {
        let image = json!({"type":"image","attrs":attrs});
        let disk = format!("#!noteboard 1\n@block {image}\n");
        let doc = Document::open(Format::NoteBoard, &disk);
        assert!(doc.source().starts_with("::: preserved id="));
        assert_eq!(doc.block_slice()[0].node.as_ref(), Some(&image));
        assert_eq!(doc.serialize(), disk);
    }
}
