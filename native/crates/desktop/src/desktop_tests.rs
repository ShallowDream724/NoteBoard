use super::*;
use cpui::{Context, Offscreen};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

struct Harness {
    app: Desktop,
    context: Context,
    target: Offscreen,
}

impl Harness {
    fn frame(&mut self) -> cpui::FrameOutput {
        self.context.frame(&mut self.target, &mut self.app)
    }

    fn wait_until(&mut self, predicate: impl Fn(&Desktop) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while !predicate(&self.app) {
            assert!(Instant::now() < deadline, "desktop state did not update");
            self.frame();
            thread::sleep(Duration::from_millis(3));
        }
    }

    fn shortcut(&mut self, key: impl Into<cpui::KeyCode>) {
        self.context.input.shortcuts.push(Shortcut::command(key));
        self.frame();
        self.frame();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.context.input.pointer = Some((x, y));
        self.context.input.pressed = true;
        self.context.input.down = true;
        self.frame();
        self.context.input.down = false;
        self.context.input.released = true;
        self.frame();
        self.frame();
    }

    fn key(&mut self, key: Key) {
        self.context.input.keys.push(key);
        self.frame();
        self.frame();
    }

    fn click_tree_row(&mut self, index: usize) {
        self.click(90.0, HEADER + 39.0 + 34.0 + TREE_ROW * (index as f32 + 0.5));
    }

    fn save_dialog(&mut self) -> cpui::Id {
        self.context.input.shortcuts.push(Shortcut::command('s'));
        self.frame().file_dialog.expect("save target picker").0
    }

    fn snapshot(&self, name: &str) {
        let Some(dir) = std::env::var_os("NOTEBOARD_TEST_SNAPSHOT_DIR") else {
            return;
        };
        let snapshot = self.target.snapshot();
        let rgba = snapshot
            .pixels
            .iter()
            .flat_map(|pixel| {
                let [alpha, red, green, blue] = pixel.to_be_bytes();
                [red, green, blue, alpha]
            })
            .collect();
        let image = image::RgbaImage::from_raw(snapshot.width, snapshot.height, rgba).unwrap();
        image
            .save(std::path::PathBuf::from(dir).join(name))
            .unwrap();
    }
}

#[test]
fn svg_toggles_between_preview_and_read_only_source_with_the_view_shortcut() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sample.svg");
    let image = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#;
    fs::write(&path, image).unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![path.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.preview.is_some()));
    harness.shortcut('/');
    let preview = harness.app.active_tab().unwrap().preview.as_ref().unwrap();
    assert_eq!(preview.svg_source_mode(), Some(true));
    assert!(!preview.can_edit_image());
    harness.shortcut('/');
    assert_eq!(
        harness
            .app
            .active_tab()
            .unwrap()
            .preview
            .as_ref()
            .unwrap()
            .svg_source_mode(),
        Some(false),
    );
    assert_eq!(fs::read_to_string(path).unwrap(), image);
}

#[cfg(windows)]
#[test]
fn image_canvas_is_requested_only_when_edit_button_is_clicked() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("photo.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([30, 100, 170]))
        .save(&source)
        .unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![source.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| {
        app.active_tab()
            .and_then(|tab| tab.preview.as_ref())
            .is_some_and(|preview| preview.can_edit_image())
    });
    assert_eq!(harness.app.tabs.len(), 1);
    assert!(harness.app.specialties.images.is_empty());
    harness.frame();
    let bounds = harness
        .context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("编辑图片"))
        .and_then(|(_, node)| node.bounds())
        .unwrap();
    harness.click(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    assert_eq!(harness.app.tabs.len(), 2);
    let canvas = harness.app.active.unwrap();
    assert_eq!(
        harness.app.specialties.images.get(&canvas),
        Some(&noteboard_workspace::file_key(&source).unwrap())
    );
}

#[test]
fn desktop_save_updates_and_reloads_the_linked_markdown_tab() {
    let temp = tempfile::tempdir().unwrap();
    let native = temp.path().join("linked.nb");
    let markdown = temp.path().join("linked.md");
    fs::write(&markdown, "old").unwrap();
    let baseline = noteboard_workspace::native_bundle::hash_text("old");
    fs::write(
        &native,
        format!(
            "#!noteboard 1\n@meta {{\"markdown\":{{\"path\":\"linked.md\",\"baselineHash\":\"{baseline}\",\"projectionVersion\":1}}}}\n@block {{\"type\":\"paragraph\",\"content\":[{{\"type\":\"text\",\"text\":\"old\"}}]}}\n"
        ),
    )
    .unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![markdown.clone(), native.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| {
        app.tabs.len() == 2 && app.active_tab().is_some_and(|tab| tab.ready().is_some())
    });
    harness.shortcut(Key::PageUp);
    harness.wait_until(|app| app.tabs.iter().all(|tab| tab.ready().is_some()));
    let native_id = harness
        .app
        .tabs
        .iter()
        .find(|tab| tab.title == "linked.nb")
        .unwrap()
        .id;
    let markdown_id = harness
        .app
        .tabs
        .iter()
        .find(|tab| tab.title == "linked.md")
        .unwrap()
        .id;
    harness.shortcut(Key::PageDown);
    assert_eq!(harness.app.active, Some(native_id));
    harness
        .app
        .tab_mut(native_id)
        .unwrap()
        .ready_mut()
        .unwrap()
        .source
        .replace(0..3, "# paired edit");
    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    assert_eq!(
        fs::read_to_string(&markdown).unwrap(),
        "# paired edit",
        "save status: {:?}",
        harness.app.status
    );
    harness.wait_until(|app| {
        app.saving.is_empty()
            && app
                .tab(markdown_id)
                .and_then(|tab| tab.ready())
                .is_some_and(|loaded| loaded.source.text() == "# paired edit")
    });
    assert!(!harness.app.tab(native_id).unwrap().dirty());
    let previous_native = fs::read_to_string(&native).unwrap();
    harness
        .app
        .tab_mut(markdown_id)
        .unwrap()
        .ready_mut()
        .unwrap()
        .source
        .replace(0..0, "local ");
    harness
        .app
        .tab_mut(native_id)
        .unwrap()
        .ready_mut()
        .unwrap()
        .source
        .replace(0..0, "new ");
    harness.shortcut('s');
    assert!(
        harness
            .app
            .status
            .as_ref()
            .is_some_and(|(message, error)| *error && message.contains("关联 Markdown"))
    );
    assert_eq!(fs::read_to_string(&native).unwrap(), previous_native);
    assert_eq!(fs::read_to_string(&markdown).unwrap(), "# paired edit");
    assert!(harness.app.tab(native_id).unwrap().dirty());
    assert!(harness.app.tab(markdown_id).unwrap().dirty());
}

#[test]
fn tree_rename_preserves_open_editor_and_interleaves_file_and_text_history() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("原稿.txt");
    let renamed = temp.path().join("重命名.txt");
    fs::write(&path, "正文").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![path.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| {
        app.active_tab().is_some_and(|tab| tab.ready().is_some()) && !app.tree.rows.is_empty()
    });
    let id = harness.app.active.unwrap();
    harness.click_tree_row(0);
    harness.key(Key::F2);
    assert!(harness.app.files.rename.is_some());
    harness.key(Key::SelectAll);
    harness.context.input.text.push_str("重命名.txt");
    harness.frame();
    harness.key(Key::Enter);
    harness.wait_until(|app| !app.files.busy && renamed.exists());
    assert_eq!(harness.app.active, Some(id));
    assert!(
        harness
            .app
            .active_tab()
            .unwrap()
            .path
            .as_ref()
            .unwrap()
            .ends_with("重命名.txt")
    );
    assert!(!path.exists());

    harness.click(340.0, 138.0);
    harness.context.input.text.push_str("修改 ");
    harness.frame();
    assert!(harness.app.active_tab().unwrap().dirty());
    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    let saved = fs::read_to_string(&renamed).unwrap();
    assert!(saved.contains("修改"));
    harness.shortcut('z');
    let body = || {
        harness
            .app
            .active_tab()
            .unwrap()
            .ready()
            .unwrap()
            .source
            .text()
    };
    assert_eq!(body(), "正文");
    assert!(renamed.exists());
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && path.exists());
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert!(harness.app.active_tab().unwrap().dirty());
    harness.shortcut('y');
    harness.wait_until(|app| !app.files.busy && renamed.exists());
    harness.shortcut('y');
    assert_eq!(
        harness
            .app
            .active_tab()
            .unwrap()
            .ready()
            .unwrap()
            .source
            .text(),
        saved
    );
    assert!(!harness.app.active_tab().unwrap().dirty());
}

#[test]
fn cut_and_copy_paste_replay_disk_operations_and_preserve_modified_copies() {
    let temp = tempfile::tempdir().unwrap();
    let destination = temp.path().join("归档");
    fs::create_dir(&destination).unwrap();
    let source = temp.path().join("data.txt");
    let target = destination.join("data.txt");
    fs::write(&source, "source").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![temp.path().to_path_buf()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.tree.rows.len() == 2);
    harness.click_tree_row(1);
    harness.shortcut('x');
    harness.click_tree_row(0);
    harness.shortcut('v');
    harness.wait_until(|app| !app.files.busy && target.exists());
    assert!(!source.exists());
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && source.exists() && app.tree.rows.len() == 2);
    assert!(!target.exists());
    harness.shortcut('y');
    harness.wait_until(|app| !app.files.busy && target.exists());
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && source.exists() && app.tree.rows.len() == 2);

    harness.click_tree_row(1);
    harness.shortcut('c');
    harness.click_tree_row(0);
    harness.shortcut('v');
    harness.wait_until(|app| !app.files.busy && target.exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "source");
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy && !target.exists());
    assert_eq!(fs::read_to_string(&source).unwrap(), "source");
    fs::write(&source, "source changed").unwrap();
    harness.shortcut('y');
    harness.wait_until(|app| !app.files.busy && target.exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "source");
    fs::write(&target, "copy changed outside NoteBoard").unwrap();
    harness.shortcut('z');
    harness.wait_until(|app| !app.files.busy);
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "copy changed outside NoteBoard"
    );
    assert!(harness.app.status.as_ref().is_some_and(|(_, error)| *error));
}

#[test]
fn recovered_draft_requires_a_new_path_and_leaves_the_staging_file_intact() {
    use crate::{session::SavedTab, tab::Tab};
    let temp = tempfile::tempdir().unwrap();
    let stage = temp.path().join("stage.md");
    let result = temp.path().join("恢复稿.md");
    let original = "甲😀乙\r\n";
    fs::write(&stage, original).unwrap();

    let mut app = Desktop::new(Vec::new(), false);
    app.tabs.push(Tab::named(
        71,
        SavedTab {
            path: temp.path().join("未命名.md"),
            view: View::Source,
            caret: 0,
            restored_draft: Some(stage.clone()),
            legacy_utf16: Some(3),
        },
    ));
    app.active = Some(71);
    let mut harness = Harness {
        app,
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(980.0, 690.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    let tab = harness.app.active_tab().unwrap();
    assert!(tab.path.is_none());
    assert!(tab.dirty());
    assert_eq!(tab.ready().unwrap().source.caret(), "甲😀".len());

    let dialog = harness.save_dialog();
    harness.context.input.file_dialog = Some((dialog, vec![stage.clone()]));
    harness.frame();
    assert_eq!(fs::read_to_string(&stage).unwrap(), original);
    assert!(harness.app.active_tab().unwrap().dirty());
    assert!(harness.app.status.as_ref().is_some_and(|(_, error)| *error));

    let dialog = harness.save_dialog();
    harness.context.input.file_dialog = Some((dialog, vec![result.clone()]));
    harness.frame();
    harness.wait_until(|app| {
        app.active_tab()
            .is_some_and(|tab| tab.path.is_some() && !tab.dirty())
    });
    assert_eq!(fs::read_to_string(result).unwrap(), original);
    assert_eq!(fs::read_to_string(stage).unwrap(), original);
}

#[test]
fn desktop_saves_a_source_edit_and_refuses_to_overwrite_an_external_change() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("笔记.md");
    let original = "# 原文\r\n\r\n第二段\r\n";
    fs::write(&path, original).unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![path.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    harness.frame();
    harness.snapshot("note.png");
    assert_eq!(harness.app.active_tab().unwrap().view, View::Note);
    harness.shortcut('/');
    assert_eq!(harness.app.active_tab().unwrap().view, View::Source);
    harness.key(Key::Home);
    harness.context.input.text.push_str("新增 ");
    harness.frame();
    harness.snapshot("source.png");
    let tab = harness.app.active_tab().unwrap();
    assert!(tab.dirty());
    assert_eq!(
        tab.ready().unwrap().source.text(),
        format!("新增 {original}")
    );

    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("新增 {original}")
    );
    assert!(!harness.app.active_tab().unwrap().dirty());

    harness.shortcut('z');
    assert_eq!(
        harness
            .app
            .active_tab()
            .unwrap()
            .ready()
            .unwrap()
            .source
            .text(),
        original
    );
    fs::write(&path, "磁盘上的另一份修改\r\n").unwrap();
    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "磁盘上的另一份修改\r\n");
    assert!(harness.app.active_tab().unwrap().dirty());
    assert!(harness.app.status.as_ref().is_some_and(|(_, error)| *error));
}
