use super::*;
use crate::navigation::Mode;

fn harness_with(paths: Vec<std::path::PathBuf>) -> Harness {
    let mut harness = Harness {
        app: Desktop::new(paths, false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    harness
}

fn document_query(harness: &mut Harness, query: &str) {
    harness
        .context
        .input
        .shortcuts
        .push(Shortcut::command('p').alt());
    harness.frame();
    harness.frame();
    assert!(harness.app.navigation.mode == Some(Mode::Files));
    harness.context.input.text.push('@');
    harness.context.input.text.push_str(query);
    harness.frame();
    harness.frame();
    assert!(harness.app.navigation.mode == Some(Mode::Document));
    assert_eq!(harness.app.navigation.query, query);
}

fn contains_label(harness: &Harness, label: &str) -> bool {
    harness
        .context
        .accessibility()
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some(label))
}

fn wait_for_label(harness: &mut Harness, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !contains_label(harness, label) {
        assert!(
            Instant::now() < deadline,
            "quick access did not show {label}"
        );
        harness.frame();
        thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn quick_access_fits_long_paths_and_reveals_keyboard_selection() {
    use cpui::accesskit::Role;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("original.txt");
    fs::write(&file, "").unwrap();
    let mut harness = harness_with(vec![file]);
    harness.target = Offscreen::new(760., 520., 1.).unwrap();
    let long_folder = dir.path().join("项目文件夹".repeat(28));
    for index in (0..40).rev() {
        harness.app.navigation.remember(&long_folder.join(format!("result-{index:02}.txt")));
    }
    harness.context.input.shortcuts.push(Shortcut::command('p').alt());
    for _ in 0..4 {
        harness.frame();
    }
    harness.snapshot("quick-access-long-paths.png");
    let tree = harness.context.accessibility();
    let dialog = tree.nodes.iter().find(|(_, node)| node.role() == Role::Dialog)
        .unwrap().1.bounds().unwrap();
    let input = tree.nodes.iter().find(|(_, node)| node.label() == Some("输入文件名或路径"))
        .unwrap().1.bounds().unwrap();
    // CPUI exposes the editable area inside the search icon and its frame.
    assert!(input.x0 >= dialog.x0 + 18. && input.x1 <= dialog.x1 - 18., "input {input:?}, dialog {dialog:?}");
    let results = tree.nodes.iter().filter_map(|(_, node)| {
        node.label().filter(|label| label.starts_with("result-"))?;
        node.bounds()
    }).collect::<Vec<_>>();
    assert!((8..20).contains(&results.len()), "{results:?}");
    assert!(results.iter().all(|rect| rect.x0 >= dialog.x0 + 18. && rect.x1 <= dialog.x1 - 18.));
    assert!(!contains_label(&harness, "下一组结果"));

    harness.key(Key::PageDown);
    harness.key(Key::PageDown);
    assert_eq!(harness.app.navigation.selection, 16);
    assert!(!contains_label(&harness, "result-00.txt"));
    let tree = harness.context.accessibility();
    let selected = tree.nodes.iter().find(|(_, node)| node.label() == Some("result-15.txt"))
        .unwrap().1.bounds().unwrap();
    assert!(selected.y0 > input.y1 && selected.y1 <= dialog.y1);
    harness.context.input.text.push_str(">打开设置");
    harness.frame();
    harness.frame();
    assert!(harness.app.navigation.mode == Some(Mode::Commands));
    assert_eq!(harness.app.navigation.query, "打开设置");
    assert!(contains_label(&harness, "打开设置"));
}

#[test]
fn quick_access_jumps_to_a_matching_code_symbol_and_restores_reverse_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("program.py");
    let source = "# 起点\nclass Example:\n    pass\n\nasync def prepare_report():\n    pass\n";
    fs::write(&path, source).unwrap();
    let mut harness = harness_with(vec![path]);
    let id = harness.app.active.unwrap();
    harness
        .app
        .tab_mut(id)
        .unwrap()
        .ready_mut()
        .unwrap()
        .source
        .select_range(8..2);
    document_query(&mut harness, "prepare");
    wait_for_label(&mut harness, "prepare_report");
    harness.key(Key::Enter);
    assert!(harness.app.navigation.mode.is_none());
    let editor = &harness.app.active_tab().unwrap().ready().unwrap().source;
    assert_eq!(editor.caret(), source.find("prepare_report").unwrap());
    assert!(editor.selection().is_empty());

    document_query(&mut harness, "返回");
    wait_for_label(&mut harness, "返回跳转前的位置");
    harness.key(Key::Enter);
    let editor = &harness.app.active_tab().unwrap().ready().unwrap().source;
    assert_eq!(editor.caret(), 2);
    assert!(!editor.selection().is_empty());
}

#[test]
fn floating_outline_yields_to_overlapping_toolbar_menus_and_restores_its_tab() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("menus.md");
    fs::write(&path, "# Roadmap\n\n## First\n\n## Second\n\nBody.").unwrap();
    insert_grid_with_outline(path);
    let path = dir.path().join("native-menus.nb");
    let body = r#"@block {"type":"paragraph","content":[{"type":"text","text":"Body."}]}"#;
    fs::write(&path, format!("#!noteboard 1\n{body}\n")).unwrap();
    insert_grid_with_outline(path);
}

fn insert_grid_with_outline(path: std::path::PathBuf) {
    let mut harness = harness_with(vec![path]);
    harness.target = Offscreen::new(1100., 720., 1.).unwrap();
    harness.frame();
    harness.frame();
    if contains_label(&harness, "展开导航面板") {
        harness.click_label("展开导航面板");
    }
    harness.click_label("书签");
    harness.click_label("标题等级");
    assert!(contains_label(&harness, "添加书签"));
    harness.key(Key::Escape);
    harness.click_label("图片");
    assert!(contains_label(&harness, "四宫格"));
    assert!(!contains_label(&harness, "收起导航面板"));
    harness.click_label("四宫格");
    assert!(!contains_label(&harness, "四宫格"));
    assert!(contains_label(&harness, "添加书签"));
    let loaded = harness.app.active_tab().unwrap().ready().unwrap();
    let document = &loaded.note.as_ref().unwrap().document;
    assert_eq!(loaded.source.text(), document.source());
    assert!(
        document
            .block_slice()
            .iter()
            .any(|block| block
                .node
                .as_ref()
                .is_some_and(|n| n["type"] == "imageCollection"
                    && n["content"]
                        .as_array()
                        .is_some_and(|slots| slots.len() == 4))),
        "{:?}, source: {:?}",
        harness.app.status,
        document.source()
    );
}

#[test]
fn quick_access_for_markdown_navigates_headings_and_bookmarks_on_the_active_tab() {
    let dir = tempfile::tempdir().unwrap();
    let md = dir.path().join("outline.md");
    let py = dir.path().join("other.py");
    let source = "# Roadmap\n\nbookmark origin line\n\n## Delivery milestones\n\nBody.\n";
    fs::write(&md, source).unwrap();
    fs::write(&py, "def only_in_python(): pass\n").unwrap();
    let mut harness = harness_with(vec![py, md]);
    let id = harness.app.active.unwrap();
    assert_eq!(
        harness.app.active_tab().unwrap().view,
        crate::session::View::Note
    );
    // Keep bookmarks in this view rather than writing to the real profile.
    harness.app.tab_mut(id).unwrap().path = None;
    let saved = source.find("bookmark origin").unwrap();
    let marked = saved..saved + "bookmark origin".len();
    {
        let loaded = harness.app.tab_mut(id).unwrap().ready_mut().unwrap();
        let revision = loaded.source.revision();
        loaded.source.select_range(marked.clone());
        let note = loaded.note.as_mut().unwrap();
        let start = note.document.semantic_anchor_at(marked.start).unwrap();
        let end = note.document.semantic_anchor_at(marked.end).unwrap();
        note.view.restore_selection(revision, (start, end));
    }
    harness.frame();
    harness.click_label("书签");
    harness.click_label("添加书签");
    {
        let loaded = harness.app.tab_mut(id).unwrap().ready_mut().unwrap();
        let note = loaded.note.as_mut().unwrap();
        let hits = note
            .view
            .quick_destinations(&note.document, loaded.source.revision());
        let bookmarks = hits
            .iter()
            .filter_map(|hit| {
                matches!(hit.kind, crate::navigation::DestinationKind::Bookmark)
                    .then_some(hit.label.as_str())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            bookmarks,
            vec!["bookmark origin"],
            "selection {:?}",
            loaded.source.selection()
        );
    }
    document_query(&mut harness, "milestones");
    wait_for_label(&mut harness, "Delivery milestones");
    harness.key(Key::Enter);
    {
        let loaded = harness.app.active_tab().unwrap().ready().unwrap();
        assert!(
            loaded
                .note
                .as_ref()
                .unwrap()
                .view
                .quick_return_available(loaded.source.revision())
        );
    }

    document_query(&mut harness, "返回");
    wait_for_label(&mut harness, "返回跳转前的位置");
    harness.key(Key::Enter);
    document_query(&mut harness, "bookmark origin");
    wait_for_label(&mut harness, "bookmark origin");
    assert!(!contains_label(&harness, "only_in_python"));
    harness.key(Key::Enter);
    assert!(harness.app.navigation.mode.is_none());
}
