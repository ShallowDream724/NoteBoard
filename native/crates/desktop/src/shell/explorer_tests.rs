use super::*;

fn fixture(paths: Vec<PathBuf>) -> Harness {
    let mut harness = Harness {
        app: Desktop::new(paths, false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1100.0, 720.0, 1.0).unwrap(),
    };
    harness.frame();
    harness.frame();
    harness
}

#[test]
fn explorer_breadcrumb_navigation_inline_creation_and_keyboard_follow_visible_rows() {
    let temp = tempfile::tempdir().unwrap();
    let parent = noteboard_workspace::file_key(temp.path()).unwrap();
    let root = parent.join("讲义");
    let folder = root.join("第一章");
    let file = folder.join("课程.md");
    fs::create_dir_all(&folder).unwrap();
    fs::write(&file, "一级目录内的文件").unwrap();
    let mut harness = fixture(vec![root.clone()]);
    harness.wait_until(|app| app.tree.rows.iter().any(|row| row.path == folder));
    harness.frame();
    harness.click_tree_row(0);
    harness.wait_until(|app| app.tree.rows.iter().any(|row| row.path == file));
    harness.key(Key::Right);
    assert_eq!(harness.app.files.selected.as_deref(), Some(file.as_path()));
    harness.key(Key::Left);
    assert_eq!(
        harness.app.files.selected.as_deref(),
        Some(folder.as_path())
    );
    harness.click(100.0, HEADER + 200.0);
    assert_eq!(harness.app.files.selected.as_deref(), Some(root.as_path()));
    assert!(harness.app.files.focused);

    harness.click_label("新建文件夹");
    assert!(harness.app.files.rename.is_some());
    harness.context.input.text = "附录".into();
    harness.frame();
    harness.key(Key::Enter);
    let created = root.join("附录");
    harness.wait_until(|app| app.tree.rows.iter().any(|row| row.path == created));

    harness.context.input.pointer = Some((125.0, HEADER + 40.0));
    harness.context.input.scroll = -1200.0;
    harness.frame();
    harness.frame();
    let drive_label = display_path(parent.ancestors().last().unwrap());
    let drive_left = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(drive_label.as_str()))
        .and_then(|(_, node)| node.bounds())
        .expect("drive breadcrumb")
        .x0;
    assert_eq!(drive_left, 6.0);
    harness.context.input.scroll = 1200.0;
    harness.frame();
    harness.frame();
    let parent_label = display_path(&parent);
    let parent_bounds = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(parent_label.as_str()))
        .and_then(|(_, node)| node.bounds())
        .expect("parent directory breadcrumb");
    let parent_x = ((parent_bounds.x0 + parent_bounds.x1) / 2.0) as f32;
    assert!((0.0..harness.app.sidebar_width).contains(&parent_x));
    harness.click(parent_x, HEADER + 42.0);
    assert_eq!(harness.app.tree.root.as_deref(), Some(parent.as_path()));
}

#[test]
fn empty_explorer_uses_the_legacy_width_and_the_divider_grabs_inside_the_panel() {
    let mut harness = fixture(Vec::new());
    assert_eq!(harness.app.sidebar_width, 260.0);
    let tree_header = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("刷新目录"));
    assert!(!tree_header);
    let divider = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.role() == cpui::accesskit::Role::Splitter)
        .and_then(|(_, node)| node.bounds())
        .expect("sidebar resize handle");
    assert_eq!(divider.x1 - divider.x0, 10.0);
    let from = (258.0, HEADER + 200.0);
    harness.context.input.pointer = Some(from);
    harness.context.input.pressed = true;
    harness.context.input.down = true;
    harness.frame();
    harness.context.input.pointer = Some((from.0 + 50.0, from.1));
    harness.frame();
    harness.context.input.down = false;
    harness.context.input.released = true;
    harness.frame();
    assert_eq!(harness.app.sidebar_width, 310.0);
}

#[test]
fn explorer_control_wheel_updates_persisted_row_size_without_moving_the_header() {
    const ISOLATED: &str = "NOTEBOARD_ISOLATED_EXPLORER_ZOOM_TEST";
    if std::env::var_os(ISOLATED).is_none() {
        let settings = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "explorer_control_wheel_updates_persisted_row_size",
                "--nocapture",
            ])
            .env(ISOLATED, "1")
            .env("APPDATA", settings.path())
            .env("LOCALAPPDATA", settings.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&[result.stdout, result.stderr].concat())
        );
        return;
    }

    let root = tempfile::tempdir().unwrap();
    for index in 0..40 {
        fs::write(root.path().join(format!("{index:02}.txt")), "").unwrap();
    }
    let mut harness = fixture(vec![root.path().to_owned()]);
    harness.wait_until(|app| app.tree.rows.len() == 40);
    harness.frame();
    let bounds = |harness: &Harness, text: &str| {
        harness
            .context
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
            .and_then(|(_, node)| node.bounds())
            .expect(text)
    };
    let title = bounds(&harness, "资源管理器");
    let toolbar = bounds(&harness, "刷新目录");
    let row = bounds(&harness, "00.txt");
    assert_eq!(row.y1 - row.y0, 24.0);

    harness.context.input.pointer = Some((100.0, HEADER + 115.0));
    let wheel = |harness: &mut Harness, command, delta| {
        harness.context.input.command = command;
        harness.context.input.scroll = delta;
        harness.frame();
        harness.frame();
    };
    wheel(&mut harness, true, -60.0);
    let values = &harness.app.preferences.values().typography;
    assert_eq!(
        (values.explorer_font_size, values.explorer_line_height),
        (14, 25)
    );
    assert_eq!(bounds(&harness, "资源管理器"), title);
    assert_eq!(bounds(&harness, "刷新目录"), toolbar);
    let row = bounds(&harness, "00.txt");
    assert_eq!(row.y1 - row.y0, 25.0);

    for _ in 0..10 {
        wheel(&mut harness, true, -60.0);
    }
    let saved: serde_json::Value = serde_json::from_slice(
        &fs::read(noteboard_settings::app_data_dir().join("settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["typography"]["explorerFontSize"], 22);
    assert_eq!(saved["typography"]["explorerLineHeight"], 40);
    assert_eq!(harness.app.tree.scroll, 0.0);
    wheel(&mut harness, false, 60.0);
    assert_eq!(harness.app.tree.scroll, 60.0);
}
