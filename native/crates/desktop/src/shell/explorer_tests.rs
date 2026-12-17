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

fn context_menu(h: &mut Harness, entry: Option<&str>) {
    use cpui::accesskit::Role;
    h.frame();
    let (role, label) = entry.map_or((Role::Tree, "文件列表"), |name| (Role::TreeItem, name));
    let bounds = h
        .context
        .accessibility()
        .nodes
        .iter()
        .find_map(|(_, node)| {
            (node.role() == role && node.label() == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
        .expect("visible explorer target");
    let y = if entry.is_some() {
        (bounds.y0 + bounds.y1) / 2.
    } else {
        bounds.y1 - 12.
    };
    h.context.input.pointer = Some((bounds.x0 as f32 + 80., y as f32));
    h.context.input.secondary = true;
    h.frame();
    h.frame();
}

fn choose(h: &mut Harness, label: &str) -> Option<String> {
    h.context.input.pointer = Some(h.menu_entry(label));
    h.context.input.pressed = true;
    h.context.input.down = true;
    h.frame();
    h.context.input.down = false;
    h.context.input.released = true;
    let clipboard = h.frame().clipboard;
    h.frame();
    clipboard
}

#[test]
fn explorer_menu_copies_the_clicked_entry_and_replaces_file_clipboard() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    let folder = root.join("第 1 章");
    let file = folder.join("示例.v1.md");
    fs::create_dir(&folder).unwrap();
    fs::write(&file, "正文").unwrap();
    let mut h = fixture(vec![root.clone()]);
    h.target = Offscreen::new(740., 520., 1.).unwrap();
    h.wait_until(|app| app.tree.rows.len() == 1);
    h.frame();
    h.click_tree_row(0);
    h.wait_until(|app| app.tree.rows.len() == 2);
    #[cfg(windows)]
    assert!(crate::platform::window_handle().is_none());
    context_menu(&mut h, Some("示例.v1.md"));
    assert_eq!(h.app.files.selected.as_ref(), Some(&file));
    let (_, last) = h.menu_entry("重做文件操作");
    assert!(last < 520.);
    h.snapshot("explorer-file-menu.png");
    choose(&mut h, "复制");
    assert!(h.app.can_paste_files());
    for (target, label, expected) in [
        (
            Some("示例.v1.md"),
            "复制相对路径",
            "第 1 章/示例.v1.md".to_owned(),
        ),
        (Some("示例.v1.md"), "复制绝对路径", display_path(&file)),
        (Some("示例.v1.md"), "复制所在目录", display_path(&folder)),
        (Some("示例.v1.md"), "复制文件名", "示例.v1.md".to_owned()),
        (Some("第 1 章"), "复制文件夹名", "第 1 章".to_owned()),
        (None, "复制绝对路径", display_path(&root)),
    ] {
        context_menu(&mut h, target);
        assert_eq!(choose(&mut h, label), Some(expected), "{label}");
    }
    context_menu(&mut h, None);
    assert_eq!(h.app.files.selected.as_ref(), Some(&root));
    assert!(!h.context.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == cpui::accesskit::Role::MenuItem
            && matches!(
                node.label(),
                Some("复制相对路径" | "剪切" | "重命名…" | "移动到…")
            )
    }));
    assert!(!h.app.can_paste_files());
    assert!(h.context.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == cpui::accesskit::Role::MenuItem
            && node.label() == Some("粘贴")
            && node.is_disabled()
    }));
    h.context.input.keys.push(cpui::Key::Escape);
    h.frame();
    context_menu(&mut h, Some("示例.v1.md"));
    choose(&mut h, "打开");
    assert_eq!(h.app.active_tab().unwrap().path.as_ref(), Some(&file));
}

#[test]
fn explorer_menu_scrolls_with_large_text_in_the_smallest_window() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("第 1 章")).unwrap();
    let mut h = fixture(vec![temp.path().to_owned()]);
    h.target = Offscreen::new(740., 520., 1.).unwrap();
    let mut settings = noteboard_settings::Settings::default();
    settings.typography.ui_font_size = 18;
    h.app.preferences = crate::preferences::Preferences::with_values(settings);
    h.wait_until(|app| app.tree.rows.len() == 1);
    context_menu(&mut h, Some("第 1 章"));
    let (x, y) = h.menu_entry("复制绝对路径");
    h.snapshot("explorer-folder-menu-large.png");
    h.context.input.pointer = Some((x, y));
    h.context.input.scroll = 200.;
    h.frame();
    h.frame();
    let (_, bottom) = h.menu_entry("重做文件操作");
    assert!(bottom < 520., "menu bottom {bottom}");
    assert_eq!(h.app.tree.scroll, 0.);
    h.snapshot("explorer-folder-menu-large-scrolled.png");
    choose(&mut h, "重命名…");
    assert_eq!(h.app.files.rename.as_ref().unwrap().name, "第 1 章");
}

#[test]
fn explorer_menu_creates_and_reveals_entries_inside_collapsed_directories() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    let folder = root.join("讲义");
    fs::create_dir(&folder).unwrap();
    let mut h = fixture(vec![root]);
    h.wait_until(|app| app.tree.rows.len() == 1);
    for (target, label, name, expected) in [
        ("讲义", "新建文件夹", "附录", folder.join("附录")),
        (
            "附录",
            "新建文件",
            "材料.md",
            folder.join("附录").join("材料.md"),
        ),
    ] {
        context_menu(&mut h, Some(target));
        choose(&mut h, label);
        h.context.input.text = name.into();
        h.frame();
        h.key(Key::Enter);
        h.wait_until(|app| app.tree.rows.iter().any(|row| row.path == expected));
        assert_eq!(h.app.files.selected.as_ref(), Some(&expected));
        assert!(h.app.tree.is_expanded(expected.parent().unwrap()));
    }
    assert_eq!(h.app.active_tab().unwrap().title, "材料.md");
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
