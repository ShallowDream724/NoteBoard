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
fn tree_selection_respects_ctrl_shift_context_targets_and_select_all() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(root.join(name), name).unwrap();
    }
    let mut h = fixture(vec![root.clone()]);
    h.wait_until(|app| app.tree.rows.len() == 4);
    h.frame();
    h.context.input.command = true;
    h.click_tree_row(2);
    h.click_tree_row(0);
    assert_eq!(h.app.files.selection_count(), 2);
    h.context.input.command = false;
    context_menu(&mut h, Some("c.txt"));
    assert_eq!(h.app.files.selection_count(), 2);
    assert!(
        !h.context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("重命名…"))
    );
    h.snapshot("multi-file-menu.png");
    assert_eq!(
        choose(&mut h, "复制相对路径").as_deref(),
        Some("a.txt\nc.txt")
    );
    h.context.input.shift = true;
    h.click_tree_row(3);
    assert_eq!(h.app.files.selection_count(), 4);
    h.click_tree_row(1);
    h.context.input.shift = false;
    assert_eq!(h.app.files.selection_count(), 2);
    assert!(h.app.files.contains(&root.join("a.txt")));
    h.context.input.command = true;
    h.click_label("a.txt");
    h.context.input.command = false;
    assert_eq!(h.app.files.selection_count(), 1);
    assert!(h.app.files.contains(&root.join("b.txt")));
    assert!(h.app.tabs.is_empty());
    h.shortcut('a');
    assert_eq!(h.app.files.selection_count(), 4);
    context_menu(&mut h, Some("c.txt"));
    assert_eq!(
        choose(&mut h, "复制名称").as_deref(),
        Some("a.txt\nb.txt\nc.txt\nd.txt")
    );
    h.context.input.command = true;
    h.click_label("a.txt");
    h.context.input.command = false;
    context_menu(&mut h, Some("a.txt"));
    assert_eq!(h.app.files.selection_count(), 1);
    assert_eq!(choose(&mut h, "复制文件名").as_deref(), Some("a.txt"));
}

#[test]
fn multi_open_and_shift_navigation_keep_the_workspace_and_skip_directories() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    fs::create_dir(root.join("子目录")).unwrap();
    for name in ["a.md", "b.md"] {
        fs::write(root.join(name), name).unwrap();
    }
    let mut h = fixture(vec![root.clone()]);
    h.wait_until(|app| app.tree.rows.len() == 3);
    h.frame();
    h.context.input.command = true;
    h.click_tree_row(0);
    h.context.input.command = false;
    h.context.input.shift = true;
    h.key(Key::Down);
    h.key(Key::Down);
    assert_eq!(h.app.files.selection_count(), 3);
    h.key(Key::Up);
    assert_eq!(h.app.files.selection_count(), 2);
    h.context.input.shift = false;
    assert!(h.app.tabs.is_empty());
    h.shortcut('a');
    context_menu(&mut h, Some("子目录"));
    choose(&mut h, "打开选中的文件");
    assert_eq!(h.app.tree.root.as_ref(), Some(&root));
    assert_eq!(h.app.tabs.len(), 2);
    assert!(
        h.app
            .tabs
            .iter()
            .all(|t| t.path.as_ref().unwrap().is_file())
    );
}

#[test]
fn tree_batch_cut_paste_undo_and_redo_use_one_file_history_entry() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    let folder = root.join("资料");
    fs::create_dir(&folder).unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(root.join(name), name).unwrap();
    }
    let mut h = fixture(vec![root.clone()]);
    h.wait_until(|app| app.tree.rows.len() == 3);
    h.frame();
    #[cfg(windows)]
    assert!(crate::platform::window_handle().is_none());
    h.context.input.command = true;
    h.click_tree_row(1);
    h.click_tree_row(2);
    h.context.input.command = false;
    h.shortcut('x');
    assert!(h.app.can_paste_files());
    context_menu(&mut h, Some("资料"));
    choose(&mut h, "粘贴");
    h.wait_until(|app| !app.files.busy);
    assert!(!h.app.can_paste_files());
    for (key, expected) in [('z', &root), ('y', &folder)] {
        h.shortcut(key);
        h.wait_until(|app| !app.files.busy);
        for name in ["a.txt", "b.txt"] {
            assert_eq!(fs::read_to_string(expected.join(name)).unwrap(), name);
        }
    }
}

#[test]
fn tree_delete_respects_the_editor_and_refuses_to_park_dirty_tabs() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("草稿.txt");
    fs::write(&file, "保存的原文").unwrap();
    let mut h = fixture(vec![file.clone()]);
    h.wait_until(|app| {
        !app.tree.rows.is_empty() && app.active_tab().and_then(Tab::ready).is_some()
    });
    h.frame();
    h.click(350., 125.);
    h.context.input.text = "待保存的内容".into();
    h.frame();
    assert!(h.app.active_tab().unwrap().dirty());
    h.key(Key::Delete);
    assert!(h.app.files.trash_review.is_none());
    context_menu(&mut h, Some("草稿.txt"));
    choose(&mut h, "移到回收站");
    h.frame();
    assert!(h.app.files.trash_review.is_none());
    assert!(!h.app.files.busy);
    assert!(!h.app.active_tab().unwrap().parked);
    assert!(h.app.active_tab().unwrap().dirty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "保存的原文");
    assert!(
        h.app
            .status
            .as_ref()
            .is_some_and(|(s, error)| *error && s.contains("先保存"))
    );
}

#[test]
#[cfg(windows)]
#[ignore = "uses the Windows recycle bin for two isolated temporary documents"]
fn tree_delete_confirms_and_round_trips_open_files_as_a_batch() {
    let temp = tempfile::tempdir().unwrap();
    let root = noteboard_workspace::file_key(temp.path()).unwrap();
    let first = root.join("回收测试甲.txt");
    let second = root.join("回收测试乙.txt");
    fs::write(&first, "甲").unwrap();
    fs::write(&second, "乙").unwrap();
    let mut h = fixture(vec![first.clone()]);
    h.wait_until(|app| app.tree.rows.len() == 2 && app.active_tab().and_then(Tab::ready).is_some());
    h.frame();
    h.click_tree_row(
        h.app
            .tree
            .rows
            .iter()
            .position(|row| row.path == first)
            .unwrap(),
    );
    h.shortcut('a');
    assert_eq!(h.app.files.selection_count(), 2);
    assert!(h.app.files.focused);
    h.key(Key::Delete);
    assert_eq!(h.app.files.trash_review.as_ref().unwrap().len(), 2);
    h.click_label("取消");
    assert!(h.app.files.trash_review.is_none() && first.exists() && second.exists());
    context_menu(&mut h, Some("回收测试乙.txt"));
    choose(&mut h, "移到回收站");
    h.frame();
    assert_eq!(h.app.files.trash_review.as_ref().unwrap().len(), 2);
    h.snapshot("trash-review.png");
    h.click_label("移到回收站");
    h.wait_until(|app| !app.files.busy);
    for key in ['z', 'y', 'z'] {
        let deleted = key == 'z';
        assert_eq!(
            h.app.active_tab().unwrap().parked,
            deleted,
            "{:?}",
            h.app.status
        );
        assert_eq!(first.exists(), !deleted);
        assert_eq!(second.exists(), !deleted);
        h.shortcut(key);
        h.wait_until(|app| !app.files.busy);
    }
    assert_eq!(fs::read_to_string(&first).unwrap(), "甲");
    assert_eq!(fs::read_to_string(&second).unwrap(), "乙");
    assert!(!h.app.active_tab().unwrap().parked);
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

fn isolated_explorer_settings(test: &str) -> bool {
    const ISOLATED: &str = "NOTEBOARD_ISOLATED_EXPLORER_ZOOM_TEST";
    if std::env::var_os(ISOLATED).is_none() {
        let settings = tempfile::tempdir().unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([test, "--nocapture"])
            .env(ISOLATED, "1")
            .env("APPDATA", settings.path())
            .env("LOCALAPPDATA", settings.path())
            .env("XDG_CONFIG_HOME", settings.path())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&[result.stdout, result.stderr].concat())
        );
        return false;
    }
    true
}

#[test]
fn explorer_control_wheel_updates_persisted_row_size_without_moving_the_header() {
    if !isolated_explorer_settings("explorer_control_wheel_updates_persisted_row_size") {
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
        harness.context.input.scroll_notches = true;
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
    wheel(&mut harness, true, 60.);
    assert_eq!(
        harness.app.preferences.values().typography.explorer_size(),
        (13, 24)
    );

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

    // A precision touchpad can report tiny changes in finger spacing with a pan.
    let revision = harness.app.preferences.values().revision;
    harness.context.input.pinch = Some(cpui::Pinch {
        center: (100., HEADER + 115.),
        factor: 0.985,
    });
    harness.context.input.scroll = 13.;
    harness.frame();
    assert_eq!(harness.app.tree.scroll, 73.);
    assert_eq!(harness.app.preferences.values().revision, revision);
}

#[test]
fn explorer_legacy_zoom_recovers_via_pinch_wheel_and_menu() {
    if !isolated_explorer_settings("explorer_legacy_zoom_recovers") {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    for index in 0..80 {
        fs::write(root.path().join(format!("{index:02}.txt")), "").unwrap();
    }
    let dimensions = |h: &Harness| {
        let t = &h.app.preferences.values().typography;
        (t.explorer_font_size, t.explorer_line_height)
    };
    // The default test harness deliberately avoids loading the user's preferences.
    let reopen = || {
        let mut h = fixture(vec![root.path().to_owned()]);
        h.app.preferences =
            crate::preferences::Preferences::with_values(noteboard_settings::load());
        h.frame();
        h
    };
    let at = (100.0, HEADER + 54.0 + 100.0);
    for (size, height, direction) in [(22, 40, -1), (10, 18, 1)] {
        noteboard_settings::patch(serde_json::json!({"typography":{
            "explorerFontSize": size, "explorerLineHeight": height, "contentFontSize": 19
        }}))
        .unwrap();
        let mut h = reopen();
        h.wait_until(|app| app.tree.rows.len() == 80);
        h.app.tree.scroll = 20.0 * height as f32;
        h.frame();
        assert_eq!(dimensions(&h), (size, height));
        let anchor = (h.app.tree.scroll + 100.) / height as f32;
        h.context.input.pointer = None;
        h.context.input.pinch = Some(cpui::Pinch {
            center: (650., at.1),
            factor: 1.4,
        });
        h.frame();
        assert_eq!(dimensions(&h), (size, height));
        let factor = 1.0 + 0.01 * direction as f32;
        let revision = h.app.preferences.values().revision;
        for i in 0..7 {
            h.context.input.pinch = Some(cpui::Pinch { center: at, factor });
            h.frame();
            if i < 4 {
                assert_eq!(h.app.preferences.values().revision, revision);
            }
        }
        h.frame();
        let (after, row) = dimensions(&h);
        assert!(if direction < 0 {
            after < size
        } else {
            after > size
        });
        assert!(((h.app.tree.scroll + 100.) / row as f32 - anchor).abs() < 0.01);
        h.context.input.command = true;
        h.context.input.pointer = Some(at);
        h.context.input.scroll_notches = true;
        h.context.input.scroll = -60. * direction as f32;
        h.frame();
        h.context.input.command = false;
        h.frame();
        assert_eq!(dimensions(&h).0, after.saturating_add_signed(direction));
        let visible = h.app.tree.rows
            [(h.app.tree.scroll / dimensions(&h).1 as f32).ceil() as usize]
            .name
            .clone();
        context_menu(&mut h, Some(&visible));
        choose(&mut h, "恢复文件树默认大小");
        assert_eq!(dimensions(&h), (13, 24));
        drop(h);
        let restored = reopen();
        assert_eq!(dimensions(&restored), (13, 24));
        assert_eq!(
            restored
                .app
                .preferences
                .values()
                .typography
                .content_font_size,
            19
        );
    }
}
