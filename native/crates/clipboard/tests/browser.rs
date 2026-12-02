use noteboard_clipboard::import_html;
use serde_json::{Value, json};

#[test]
fn markdown_copy_button_and_source_editor_wrappers_use_the_document_grammar() {
    use noteboard_clipboard::import_flavors;
    let source = "## 研究\n\n[论文](https://example.org) 与 **结论**";
    let colorized =
        "<pre><span>## 研究</span>\n\n<span>[论文](https://example.org) 与 **结论**</span></pre>";
    for flavor in [None, Some(colorized.as_bytes())] {
        let blocks = import_flavors(source, flavor).unwrap().unwrap();
        assert_eq!(blocks[0]["type"], "heading");
        assert_eq!(blocks[1]["content"][0]["marks"][0]["type"], "link");
    }
    let python = "<pre><code class='language-python'>## 研究</code></pre>";
    assert_eq!(
        import_flavors("## 研究", Some(python.as_bytes()))
            .unwrap()
            .unwrap()[0]["type"],
        "codeBlock"
    );
}

fn parse(html: &str) -> Vec<Value> {
    import_html(html.as_bytes()).unwrap()
}
#[test]
fn browser_select_all_keeps_headings_table_links_katex_and_code() {
    let html = format!(
        "{}<article><h2>交付</h2><p>原文 <a href='https://example.org/study'><strong>来源</strong></a></p><ol start=4><li>一</li><li>二</li></ol><table><tr><th>城市</th><th>温度</th></tr><tr><td>洛杉矶</td><td>27</td></tr></table><p>解<span class=katex><math><semantics><mi>x</mi><annotation encoding='application/x-tex'>x_2</annotation></semantics></math><span>x重复</span></span></p><pre><code class='language-python'>a + b\n</code></pre></article>{}",
        "<div><span>".repeat(100),
        "</span></div>".repeat(100)
    );
    let b = parse(&html);
    assert_eq!(
        b.iter()
            .map(|v| v["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "heading",
            "paragraph",
            "orderedList",
            "table",
            "paragraph",
            "codeBlock"
        ]
    );
    assert_eq!(
        b[1]["content"][1]["marks"],
        json!([{"type":"link","attrs":{"href":"https://example.org/study"}},{"type":"bold"}])
    );
    assert_eq!(b[2]["attrs"]["start"], 4);
    assert_eq!(
        b[3]["content"][1]["content"][0]["content"][0]["content"][0]["text"],
        "洛杉矶"
    );
    assert_eq!(b[4]["content"][1]["attrs"]["latex"], "x_2");
    assert_eq!(b[4]["content"].as_array().unwrap().len(), 2);
    assert_eq!(b[5]["content"][0]["text"], "a + b\n");
}

#[test]
fn cf_html_preserves_selected_ancestor_marks_and_resolves_against_source_url() {
    let html = "Version:1.0\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:-1\r\nEndFragment:-1\r\nSourceURL:https://example.org/reports/a.html\r\n<html><body><p>不要复制</p><table><tr><td><a href='../研究'><b><!--StartFragment-->选择的内容<!--EndFragment--></b></a></td></tr></table>不要复制</body></html>\0";
    let b = parse(html);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0]["type"], "table");
    let text = &b[0]["content"][0]["content"][0]["content"][0]["content"][0];
    assert_eq!(text["text"], "选择的内容");
    assert_eq!(
        text["marks"][0]["attrs"]["href"],
        "https://example.org/%E7%A0%94%E7%A9%B6"
    );
    assert_eq!(text["marks"][1]["type"], "bold");
}

#[test]
fn cf_html_transport_counts_bytes_and_only_imports_selected_content() {
    let html = "<p>前言</p><h3>正文</h3><p>后</p>";
    let header = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    let indexes = [
        header.len(),
        header.len() + html.len(),
        header.len() + html.find("<h3>").unwrap(),
        header.len() + html.find("</h3>").unwrap() + 5,
    ];
    let mut cf = header.to_string();
    for n in indexes {
        cf = cf.replacen("0000000000", &format!("{n:010}"), 1);
    }
    let blocks = parse(&(cf + html));
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["type"], "heading");
    assert_eq!(blocks[0]["content"][0]["text"], "正文");
}

#[test]
fn transcript_keeps_each_of_three_thousand_paragraphs_and_excludes_controls() {
    let mut html =
        String::from("<button>复制</button><script>ignore()</script><div hidden>不可见</div>");
    for i in 0..3000 {
        html.push_str(&format!("<div><p>消息 {i}</p></div>"));
    }
    let blocks = parse(&html);
    assert_eq!(blocks.len(), 3000);
    assert_eq!(blocks.last().unwrap()["content"][0]["text"], "消息 2999");
}
