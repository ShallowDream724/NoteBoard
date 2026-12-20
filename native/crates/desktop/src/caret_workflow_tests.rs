use super::*;

fn fixture(source: &str) -> (tempfile::TempDir, Harness) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("正文.md");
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
    (dir, h)
}

#[test]
fn switching_back_keeps_the_reading_line_until_double_ctrl() {
    let temp = tempfile::tempdir().unwrap();
    let note = temp.path().join("长文.md");
    let other = temp.path().join("短文.md");
    fs::write(&note, "一行可编辑的段落。\n\n".repeat(180)).unwrap();
    fs::write(&other, "另一篇笔记").unwrap();
    let mut h = Harness {
        app: Desktop::new(vec![other, note], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1100., 740., 1.).unwrap(),
    };
    h.app.sidebar_hidden = true;
    h.wait_until(|a| a.active_tab().and_then(Tab::ready).is_some());
    h.click_tab("长文.md");
    h.wait_until(|a| a.active_tab().and_then(Tab::ready).is_some());
    for _ in 0..6 { h.frame(); }
    let paragraph = h.context.accessibility().nodes.iter()
        .filter(|(_, node)| node.label() == Some("正文段落"))
        .filter_map(|(_, node)| node.bounds()).find(|r| r.y0 > 180. && r.y1 < 410.).unwrap();
    h.click(paragraph.x0 as f32 + 37., paragraph.y0 as f32 + 9.);
    let offset = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap().view.reading_offset();
    h.context.input.pointer = Some((560., 330.));
    h.context.input.scroll = 1800.;
    for _ in 0..8 { h.frame(); }
    let read = offset(&h);
    assert!(read > 1200.);
    h.click_tab("短文.md");
    h.wait_until(|a| a.active_tab().and_then(Tab::ready).is_some());
    h.click_tab("长文.md");
    for _ in 0..8 { h.frame(); }
    assert!((offset(&h) - read).abs() < 2., "read {read}, returned to {}", offset(&h));
    let now = Instant::now();
    for ms in [0, 180] {
        h.context.input.control_released_alone = true;
        for frame in 0..6 {
            h.context.input.time = Some(now + Duration::from_millis(ms + frame * 16));
            h.frame();
        }
        if ms == 0 { assert!((offset(&h) - read).abs() < 2.); }
    }
    let caret = h.frame().ime_area;
    assert!(offset(&h) < 250. && caret.is_some(), "offset {}, caret {caret:?}", offset(&h));
    assert!(!h.app.active_tab().unwrap().dirty());
}

#[test]
fn mode_switch_keeps_a_visible_line_and_respects_reading_away_from_the_caret() {
    let text = (0..180).map(|i| format!("第 {i} 段有**格式**和文字。\n\n")).collect::<String>();
    let (_dir, mut h) = fixture(&text);
    h.context.input.pointer = Some((500., 350.));
    h.context.input.scroll = 1290.;
    for _ in 0..10 { h.frame(); }
    let body = h.context.accessibility().nodes.iter()
        .filter(|(_, node)| node.label() == Some("正文段落"))
        .filter_map(|(_, node)| node.bounds()).find(|r| r.y0 > 440. && r.y1 < 610.).unwrap();
    h.click(body.x0 as f32 + 36., body.y0 as f32 + 10.);
    let caret = |h: &mut Harness| {
        let rect = h.frame().ime_area.expect("insertion point after switching modes");
        rect.y + rect.h * 0.5
    };
    let initial = caret(&mut h);
    let byte = h.app.active_tab().unwrap().ready().unwrap().source.caret();
    for _ in 0..2 {
        h.app.toggle_view();
        for _ in 0..8 { h.frame(); }
        let y = caret(&mut h);
        assert!((initial - y).abs() < 18., "line at {initial}, now {y}");
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.caret(), byte);
    }
    h.context.input.scroll = 1700.;
    for _ in 0..10 { h.frame(); }
    let offset = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap().view.reading_offset();
    let before = offset(&h);
    for _ in 0..2 {
        h.app.toggle_view();
        for _ in 0..8 { h.frame(); }
        assert_eq!(h.app.active_tab().unwrap().ready().unwrap().source.caret(), byte);
    }
    assert!((offset(&h) - before).abs() < 100., "reading at {before}, now {}", offset(&h));
    assert!(!h.app.active_tab().unwrap().dirty());
}

#[test]
fn right_exits_typing_style_at_its_edge_without_editing_the_line() {
    let (_dir, mut h) = fixture("沿河观测");
    let body = h.context.accessibility().nodes.iter()
        .find(|(_, node)| node.label() == Some("正文段落")).unwrap().1.bounds().unwrap();
    h.click(body.x0 as f32 + 15., body.y0 as f32 + 10.);
    h.key(Key::End);
    h.shortcut('b');
    let now = Instant::now();
    for ms in [450, 700, 1000] {
        h.context.input.time = Some(now + Duration::from_millis(ms));
        h.frame();
    }
    h.snapshot("style-tip.png");
    for text in ["Bold", " ", "words"] {
        h.context.input.text.push_str(text);
        h.frame();
    }
    let text = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().source.text();
    let formatted = text(&h);
    h.snapshot("style-tip-dismissed.png");
    let caret = h.frame().ime_area.unwrap();
    h.key(Key::Right);
    assert_eq!(h.frame().ime_area, Some(caret));
    assert_eq!(text(&h), formatted);
    h.context.input.text.push('!');
    h.frame();
    let doc = &h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap().document;
    let nodes = doc.block_slice()[0].node.as_ref().unwrap()["content"].as_array().unwrap();
    let mut bold = String::new();
    for node in nodes {
        if node["marks"][0]["type"] == "bold" { bold.push_str(node["text"].as_str().unwrap()); }
    }
    assert_eq!(bold, "Bold words");
    assert_eq!(nodes.last().unwrap()["text"], "!");
    h.shortcut('b');
    h.shortcut('\\');
    h.context.input.text.push_str("正文");
    h.frame();
    assert!(text(&h).contains("正文"), "{}", text(&h));
    let doc = &h.app.active_tab().unwrap().ready().unwrap().note.as_ref().unwrap().document;
    let last = doc.block_slice()[0].node.as_ref().unwrap()["content"].as_array().unwrap().last().unwrap();
    assert!(last["text"].as_str().unwrap().ends_with("正文") && last["marks"].as_array().is_none_or(Vec::is_empty), "{last}");
}

#[test]
fn typing_into_an_empty_highlight_keeps_markdown_clean_in_source_mode() {
    let (_dir, mut h) = fixture("记录");
    let body = h.context.accessibility().nodes.iter()
        .find(|(_, node)| node.label() == Some("正文段落")).unwrap().1.bounds().unwrap();
    h.click(body.x0 as f32 + 15., body.y0 as f32 + 10.);
    h.key(Key::End);
    for ch in "====1222222".chars() {
        h.context.input.text.push(ch);
        h.frame();
    }
    h.app.toggle_view();
    h.frame();
    let text = h.app.active_tab().unwrap().ready().unwrap().source.text();
    assert_eq!(text.trim_end(), "记录==1222222==");
}

#[test]
fn choosing_a_declaration_color_is_one_edit_and_returns_to_the_braces() {
    let (_dir, mut h) = fixture("记录");
    h.click_label("正文段落");
    h.key(Key::End);
    h.context.input.text.push_str(r" \b");
    h.frame();
    h.frame();
    h.snapshot("inline-numbered-choices.png");
    h.context.input.push_shortcut(Shortcut::new('3'));
    h.context.input.text.push('3');
    for _ in 0..4 { h.frame(); }
    let text = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().source.text();
    let initial = text(&h);
    assert!(initial.contains("#fef08a") && initial.ends_with("{}"), "{initial}");
    let open = |h: &mut Harness| {
        let swatch = h.context.accessibility().nodes.iter()
            .find(|(_, n)| n.role() == cpui::accesskit::Role::ComboBox && n.value() == Some("#FEF08AFF"))
            .and_then(|(_, n)| n.bounds()).expect("color preview at the active declaration");
        h.click(((swatch.x0 + swatch.x1) * 0.5) as f32, ((swatch.y0 + swatch.y1) * 0.5) as f32);
        for _ in 0..4 { h.frame(); }
    };
    h.snapshot("inline-color-preview.png");
    open(&mut h);
    h.click_label("#FECACAFF");
    h.key(Key::Escape);
    assert_eq!(text(&h), initial);
    open(&mut h);
    h.click_label("#BBF7D0FF");
    h.snapshot("inline-color-palette.png");
    assert_eq!(text(&h), initial);
    h.click_label("应用颜色");
    assert_eq!(text(&h), initial.replace("#fef08a", "#bbf7d0"));
    assert!(h.frame().ime_area.is_some());
    let byte = h.app.active_tab().unwrap().ready().unwrap().source.caret();
    assert_eq!(byte, text(&h).find('}').unwrap());
    h.context.input.keys.push(Key::Undo);
    h.shortcut('z');
    assert_eq!(text(&h), initial);
}

#[test]
fn rich_caret_survives_color_menu_over_a_table() {
    let source = "编辑正文段落。\n\n| A | B |\n|---|---|\n| C | D |\n\nThe final paragraph.\n";
    let (_dir, mut h) = fixture(source);
    let body = h.context.accessibility().nodes.iter()
        .filter(|(_, node)| node.label() == Some("正文段落"))
        .filter_map(|(_, node)| node.bounds())
        .min_by(|left, right| left.y0.total_cmp(&right.y0)).unwrap();
    h.click(body.x0 as f32 + 38., body.y0 as f32 + 10.);
    let caret = h.frame().ime_area.expect("visible body insertion point");

    h.click_label("选择文字颜色与高亮");
    h.click_label("浅黄");
    assert_eq!(h.frame().ime_area, Some(caret));
    h.context.input.text.push('X');
    h.frame();
    let text = |h: &Harness| h.app.active_tab().unwrap().ready().unwrap().source.text();
    assert!(text(&h).contains("==X=="), "{}", text(&h));

    h.context.input.keys.push(Key::Undo);
    h.shortcut('z');
    assert_eq!(text(&h), source);
    assert_eq!(h.frame().ime_area, Some(caret));
}

#[test]
fn rich_caret_and_typing_follow_tab_to_the_next_paragraph() {
    let source = "The first paragraph.\n\nThe second paragraph.\n\n- Last item.\n";
    let (_dir, mut h) = fixture(source);
    let mut paragraphs: Vec<_> = h.context.accessibility().nodes.iter()
        .filter(|(_, node)| node.label() == Some("正文段落"))
        .filter_map(|(_, node)| node.bounds())
        .collect();
    paragraphs.sort_by(|left, right| left.y0.total_cmp(&right.y0));
    let [first, second, ..] = paragraphs[..] else { panic!("expected two paragraphs") };
    let now = Instant::now();
    h.context.input.time = Some(now);
    h.click(first.x0 as f32 + 38., first.y0 as f32 + 10.);
    h.key(Key::SelectAll);
    let selection = h.app.active_tab().unwrap().ready().unwrap().source.selection();
    assert_eq!(selection, 0..source.trim_end().len());

    for ms in [650, 725, 800] {
        h.context.input.time = Some(now + Duration::from_millis(ms));
        h.click(first.x0 as f32 + 38., first.y0 as f32 + 10.);
    }
    let selection = h.app.active_tab().unwrap().ready().unwrap().source.selection();
    assert_eq!(selection, 0.."The first paragraph.".len());

    h.context.input.time = Some(now + Duration::from_millis(850));
    h.key(Key::Tab);
    let caret = h.frame().ime_area.expect("visible insertion point after Tab");
    assert!(
        caret.w <= 6. && caret.y >= second.y0 as f32 && caret.bottom() <= second.y1 as f32,
        "expected an insertion point in the second paragraph, got {caret:?}"
    );
    let caret_pixels = |target: &Offscreen| {
        let x = caret.x as usize;
        let y = (caret.y + 0.5 * caret.h) as usize;
        let image = target.snapshot();
        image.pixels.chunks_exact(image.width as usize)
            .skip(y.saturating_sub(42)).take(84)
            .flat_map(|row| row[x.saturating_sub(42)..x+42].iter().copied())
            .collect::<Vec<_>>()
    };
    let before = caret_pixels(&h.target);
    h.context.input.time = Some(now + Duration::from_millis(875));
    h.context.input.control_released_alone = true;
    assert_eq!(h.frame().ime_area, Some(caret));
    let changes = before.into_iter().zip(caret_pixels(&h.target))
        .filter(|(before, after)| before != after)
        .count();
    assert!(changes > 80, "Ctrl should mark the insertion point");
    h.context.input.text.push('X');
    h.frame();
    assert_eq!(
        h.app.active_tab().unwrap().ready().unwrap().source.text(),
        "The first paragraph.\n\nXThe second paragraph.\n\n- Last item.\n"
    );
}
