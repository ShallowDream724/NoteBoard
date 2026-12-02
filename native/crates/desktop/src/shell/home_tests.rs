use super::*;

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
    harness.click_label("切换文件树");
    harness.click_label("回到主界面");
    assert!(harness.app.active_tab().is_none());
    assert_eq!(harness.app.home.workspaces[0].tabs.len(), 1);
    harness.click_label("继续工作区");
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
    if !harness
        .context
        .accessibility()
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("移除 项目工作区 的记录"))
    {
        harness.click_label("继续工作区");
    }
    harness.click_label("移除 项目工作区 的记录");
    harness.click_label("移除 项目原稿.txt 的记录");
    assert!(harness.app.home.workspaces.is_empty());
    assert!(harness.app.navigation.recent.is_empty());
    assert_eq!(fs::read_to_string(first).unwrap(), "磁盘原稿");
    assert!(harness.app.tab(id).unwrap().dirty());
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
