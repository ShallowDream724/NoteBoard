use super::*;

#[test]
fn home_keeps_recent_files_reachable_with_or_without_the_sidebar() {
    for (width, sidebar, theme, image) in [
        (1200., false, ThemeName::ChenGuang, "home.png"),
        (1050., true, ThemeName::MoYe, "home-dark.png"),
        (740., true, ThemeName::HuPo, "home-narrow.png"),
    ] {
        let mut harness = Harness {
            app: Desktop::new(Vec::new(), false),
            context: Context::new(theme.theme()),
            target: Offscreen::new(width, 800., 1.).unwrap(),
        };
        harness.app.sidebar_hidden = !sidebar;
        let mut settings = noteboard_settings::Settings::default();
        settings.appearance.theme_mode = match theme {
            ThemeName::ChenGuang => "chen-guang",
            ThemeName::MoYe => "mo-ye",
            ThemeName::HuPo => "hu-po",
        }
        .into();
        harness.app.preferences = crate::preferences::Preferences::with_values(settings);
        harness.frame();
        harness.frame();
        assert_eq!(harness.app.theme, theme);
        if !sidebar {
            harness.snapshot("home-empty.png");
        }
        harness.app.navigation.recent = [
            "设计/交互与排版.nb",
            "项目/README.md",
            "研究/参考文献.pdf",
            "设计/日落时分.png",
            "研究/统计分析.py",
            "日记/读书笔记.md",
        ]
        .into_iter()
        .map(|file| PathBuf::from("D:/文档").join(file))
        .collect();
        if !sidebar {
            harness.app.home.workspaces = ["设计", "项目", "研究"]
                .map(|folder| crate::session::Session {
                    root: Some(PathBuf::from("D:/文档").join(folder)),
                    ..Default::default()
                })
                .into();
        }
        harness.frame();
        harness.frame();
        harness.snapshot(image);
        let tree = harness.context.accessibility();
        for label in [
            "打开文件或文件夹",
            "打开文件夹",
            "更多格式新建",
            "交互与排版.nb",
            "README.md",
        ] {
            let rect = tree
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("missing control {label}"));
            assert!(
                rect.x0 >= 0. && rect.x1 <= f64::from(width) && rect.y1 < 780.,
                "{label} at {rect:?} outside {width}×800"
            );
        }
        if !sidebar {
            let shown = |app: &Harness, name: &str| {
                app.context
                    .accessibility()
                    .nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(name))
            };
            assert!(shown(&harness, "设计") && shown(&harness, "项目"));
            assert!(!shown(&harness, "研究") && !shown(&harness, "读书笔记.md"));
            harness.click_label("查看全部最近工作区");
            assert!(shown(&harness, "研究"));
            harness.click_label("显示更少最近工作区");
            assert!(!shown(&harness, "研究"));
            harness.click_label("最近工作区");
            assert!(!shown(&harness, "设计"));
            harness.click_label("查看全部最近文件");
            assert!(shown(&harness, "读书笔记.md"));
        }
    }
}

fn scroll_home_to_bottom(harness: &mut Harness) {
    harness.context.input.pointer = Some((920.0, 700.0));
    harness.context.input.scroll = 10_000.0;
    harness.frame();
    harness.frame();
}

#[test]
fn home_continues_workspace_without_replacing_an_open_edit_and_removes_history_only() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("项目工作区");
    fs::create_dir(&root).unwrap();
    let first = root.join("项目原稿.txt");
    fs::write(&first, "磁盘原稿").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![root, first.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1200.0, 790.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    let id = harness.app.active.unwrap();
    let tab = harness.app.tab_mut(id).and_then(Tab::ready_mut).unwrap();
    assert!(tab.source.replace(0..0, "未保存 "));
    harness.click_label("收起左侧栏");
    harness.click_label("回到主界面");
    assert!(harness.app.active_tab().is_none());
    assert_eq!(harness.app.home.workspaces[0].tabs.len(), 1);
    scroll_home_to_bottom(&mut harness);
    let history = harness.app.recent_history();
    assert!(history.workspaces[0].open && history.files[0].open);
    harness.click_label("最近工作区");
    scroll_home_to_bottom(&mut harness);
    harness.click_label("项目工作区");
    assert_eq!(harness.app.active, Some(id));
    assert_eq!(
        harness
            .app
            .active_tab()
            .and_then(Tab::ready)
            .unwrap()
            .source
            .text(),
        "未保存 磁盘原稿"
    );
    harness.click_label("回到主界面");
    scroll_home_to_bottom(&mut harness);
    if !harness
        .context
        .accessibility()
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("移除 项目工作区 的记录"))
    {
        harness.click_label("最近工作区");
        scroll_home_to_bottom(&mut harness);
    }
    harness.click_label("移除 项目工作区 的记录");
    harness.click_label("最近文件");
    harness.click_label("移除 项目原稿.txt 的记录");
    assert!(harness.app.home.workspaces.is_empty());
    assert!(harness.app.navigation.recent.is_empty());
    assert_eq!(fs::read_to_string(first).unwrap(), "磁盘原稿");
    assert!(harness.app.tab(id).unwrap().dirty());
}

#[test]
fn home_keeps_open_visible_and_exposes_more_formats_by_keyboard() {
    use cpui::accesskit::Role;

    let mut harness = Harness {
        app: Desktop::new(Vec::new(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(740.0, 520.0, 1.0).unwrap(),
    };
    harness.frame();
    harness.frame();
    let tree = harness.context.accessibility();
    let label = "更多格式新建";
    let buttons: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Button)
        .collect();
    let card = |label| {
        buttons
            .iter()
            .position(|(_, node)| node.label() == Some(label))
            .unwrap()
    };
    assert!(card("新建 NoteBoard 文档 (.nb)") < card("新建 Markdown 笔记 (.md)"));
    assert!(card("新建文本文档 (.txt)") < card("文本对比"));
    assert!(card(label) < card("文本对比"));
    assert!(card("打开文件或文件夹") < card("新建 Markdown 笔记 (.md)"));
    assert!(card("打开收藏夹") < card("打开暂存区"));

    let first_open = buttons[card("打开文件或文件夹")].1.bounds().unwrap();
    assert!(first_open.y0 > 0. && first_open.y1 < 200.);
    let more_id = buttons[card(label)].0;
    for _ in 0..buttons.len() {
        harness.key(Key::Tab);
        if harness.context.accessibility().focus == more_id {
            break;
        }
    }
    let tree = harness.context.accessibility();
    assert_eq!(tree.focus, more_id);
    let bounds = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == more_id)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    assert!(bounds.y1 < 520.0);
    harness.key(Key::Space);
    harness.snapshot("home-more-formats.png");
    assert!(
        harness
            .context
            .accessibility()
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Button
                && node.label() == Some("JSON 配置文件 (.json)"))
    );
    harness.key(Key::Enter);
    assert!(
        harness
            .context
            .accessibility()
            .nodes
            .iter()
            .all(|(_, node)| node.label() != Some("JSON 配置文件 (.json)"))
    );
}

#[test]
fn home_open_path_accepts_paste_and_browses_the_workspace_without_switching_on_cancel() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("粘贴 路径.txt");
    fs::write(&path, "本地文档").unwrap();
    let mut harness = Harness {
        app: Desktop::new(Vec::new(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1200.0, 790.0, 1.0).unwrap(),
    };
    harness.frame();
    harness.frame();
    harness.shortcut('o');
    let tree = harness.context.accessibility();
    let (_, input) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    assert_eq!(input.label(), Some("文件或文件夹路径"));
    harness
        .context
        .input
        .text
        .push_str(&format!("\"{}\"", path.display()));
    harness.frame();
    harness.key(Key::Enter);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    assert_eq!(
        harness.app.active_tab().unwrap().path.as_deref(),
        Some(path.as_path())
    );

    harness.shortcut('o');
    harness.key(Key::Enter);
    harness.wait_until(|app| {
        app.home
            .picker
            .as_ref()
            .is_some_and(|p| p.browser.is_some())
    });
    harness.frame();
    let browser = harness
        .app
        .home
        .picker
        .as_ref()
        .unwrap()
        .browser
        .as_ref()
        .unwrap();
    assert_eq!(browser.directory, directory.path());
    harness.key(Key::Escape);
    assert!(harness.app.home.picker.is_none());
    assert_eq!(harness.app.tabs.len(), 1);
    assert_eq!(harness.app.tree.root.as_deref(), Some(directory.path()));
    harness
        .context
        .input
        .push_shortcut(Shortcut::command('o').shift());
    let (id, dialog) = harness.frame().file_dialog.expect("workspace picker");
    assert_eq!(dialog.kind, cpui::FileDialogKind::OpenFolder);
    assert_eq!(dialog.directory.as_deref(), Some(directory.path()));
    harness.context.input.file_dialog = Some((id, Vec::new()));
    harness.frame();
    assert_eq!(harness.app.tree.root.as_deref(), Some(directory.path()));
    assert_eq!(harness.app.active_tab().unwrap().path.as_ref(), Some(&path));
}

#[test]
fn home_open_path_browses_filters_and_opens_multiple_files() {
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("项目");
    fs::create_dir(&folder).unwrap();
    for name in ["项目笔记 1.md", "项目笔记 2.md", "其他文档.txt"] {
        fs::write(directory.path().join(name), name).unwrap();
    }
    let mut harness = Harness {
        app: Desktop::new(Vec::new(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1024., 720., 1.).unwrap(),
    };
    harness.frame();
    harness.frame();
    harness.shortcut('o');
    harness.snapshot("path-input.png");
    harness
        .context
        .input
        .text
        .push_str(&directory.path().to_string_lossy());
    harness.frame();
    harness.click_label("浏览");
    harness.wait_until(|app| {
        app.home
            .picker
            .as_ref()
            .is_some_and(|p| p.browser.is_some())
    });
    harness.frame();
    harness.frame();
    harness.snapshot("path-browser.png");
    harness.key(Key::Down);
    harness.key(Key::Right);
    harness.wait_until(|app| {
        app.home
            .picker
            .as_ref()
            .and_then(|p| p.browser.as_ref())
            .is_some_and(|browser| browser.directory == folder)
    });
    harness.frame();
    harness.click_label("上一级文件夹");
    harness.wait_until(|app| {
        app.home
            .picker
            .as_ref()
            .and_then(|p| p.browser.as_ref())
            .is_some_and(|browser| browser.directory == directory.path())
    });
    harness.frame();
    harness.context.input.text.push_str("笔记");
    harness.frame();
    let selection = |h: &Harness| {
        let browser = h
            .app
            .home
            .picker
            .as_ref()
            .unwrap()
            .browser
            .as_ref()
            .unwrap();
        (browser.visible.len(), browser.selected.len())
    };
    assert_eq!(selection(&harness), (2, 0));
    harness.key(Key::Down);
    assert_eq!(selection(&harness), (2, 1));
    harness.context.input.shift = true;
    harness.key(Key::Down);
    harness.context.input.shift = false;
    assert_eq!(selection(&harness), (2, 2));
    harness.key(Key::Enter);
    assert_eq!(harness.app.tabs.len(), 2);
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    assert!(
        harness
            .app
            .tabs
            .iter()
            .all(|t| t.title.starts_with("项目笔记"))
    );
    harness.click_tab("项目笔记 1.md");
    harness.wait_until(|app| app.active_tab().and_then(Tab::ready).is_some());
    assert_eq!(harness.app.active_tab().unwrap().title, "项目笔记 1.md");
}

#[test]
fn titlebar_more_formats_creates_a_json_editor_with_a_json_filename() {
    let mut harness = Harness {
        app: Desktop::new(Vec::new(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1200.0, 790.0, 1.0).unwrap(),
    };
    harness.frame();
    harness.frame();
    harness.click_label("新建或打开");
    harness.click_label("更多新建格式…");
    harness.click_label("JSON 配置文件 (.json)");
    let tab = harness.app.active_tab().expect("JSON editor was opened");
    assert_eq!(tab.title, "未命名.json");
    assert_eq!(tab.format.language, "json");
    assert!(serde_json::from_str::<serde_json::Value>(&tab.ready().unwrap().source.text()).is_ok());
}
