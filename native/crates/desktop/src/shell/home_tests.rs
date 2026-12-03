use super::*;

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
    harness.click_label("继续工作区");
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
        harness.click_label("继续工作区");
        scroll_home_to_bottom(&mut harness);
    }
    harness.click_label("移除 项目工作区 的记录");
    harness.click_label("移除 项目原稿.txt 的记录");
    assert!(harness.app.home.workspaces.is_empty());
    assert!(harness.app.navigation.recent.is_empty());
    assert_eq!(fs::read_to_string(first).unwrap(), "磁盘原稿");
    assert!(harness.app.tab(id).unwrap().dirty());
}

#[test]
fn home_welcome_preserves_card_order_and_scrolls_keyboard_focus() {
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
    assert!(card("文本对比") < card(label));
    assert!(card(label) < card("打开文件或文件夹"));
    assert!(card("打开收藏夹") < card("打开暂存区"));

    let first_open = buttons[card("打开文件或文件夹")].1.bounds().unwrap();
    assert!(first_open.y0 >= 520.0);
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
fn home_open_path_accepts_a_pasted_file_and_retains_native_browsing() {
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
    harness.context.input.keys.push(Key::Enter);
    let (_, picker) = harness
        .frame()
        .file_dialog
        .expect("native open file picker");
    assert_eq!(picker.kind, cpui::FileDialogKind::OpenFiles);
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
