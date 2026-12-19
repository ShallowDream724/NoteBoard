use super::*;

#[test]
fn rich_caret_survives_color_menu_over_a_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("正文.md");
    let source = "The body paragraph.\n\n| A | B |\n|---|---|\n| C | D |\n\nThe final paragraph.\n";
    fs::write(&path, source).unwrap();
    let mut h = Harness {
        app: Desktop::new(vec![path], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1100., 740., 1.).unwrap(),
    };
    h.app.preferences =
        crate::preferences::Preferences::with_values(noteboard_settings::Settings::default());
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    h.app.sidebar_hidden = true;
    for _ in 0..4 {
        h.frame();
    }
    let body = h.context.accessibility().nodes.iter()
        .filter(|(_, node)| node.label() == Some("正文段落"))
        .filter_map(|(_, node)| node.bounds())
        .min_by(|left, right| left.y0.total_cmp(&right.y0)).unwrap();
    h.click(body.x0 as f32 + 38., body.y0 as f32 + 10.);
    let caret = h.frame().ime_area.expect("visible body insertion point");

    h.click_label("选择文字颜色与高亮");
    h.click_label("浅蓝");
    assert_eq!(h.frame().ime_area, Some(caret));
    h.context.input.text.push('X');
    h.frame();
    let text = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().source.text();
    assert!(text(&h).contains(r"\bg[#bfdbfe]{X}"), "{}", text(&h));

    h.context.input.keys.push(Key::Undo);
    h.shortcut('z');
    assert_eq!(text(&h), source);
    assert_eq!(h.frame().ime_area, Some(caret));
}
