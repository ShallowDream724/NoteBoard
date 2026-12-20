use super::*;
use cpui::{Context, Offscreen};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

#[path = "shell/home_tests.rs"]
mod home_tests;
#[path = "shell/file_drop_tests.rs"]
mod file_drop_tests;
#[path = "shell/explorer_tests.rs"]
mod explorer_tests;
#[path = "shell/navigation/document_tests.rs"]
mod document_navigation_tests;
#[path = "rich/history_tests.rs"]
mod rich_history_tests;
#[path = "ui_capture_tests.rs"]
mod ui_capture_tests;
#[path = "caret_workflow_tests.rs"]
mod caret_workflow_tests;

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
        self.context.input.push_shortcut(Shortcut::command(key));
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

    fn click_label(&mut self, label: &str) {
        let bounds = self
            .context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing button {label}"));
        self.click(
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        );
    }

    fn menu_entry(&mut self, label: &str) -> (f32, f32) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.frame();
            if let Some(rect) = self.context.accessibility().nodes.iter().find_map(|(_, node)| {
                (node.role() == cpui::accesskit::Role::MenuItem && node.label() == Some(label))
                    .then(|| node.bounds()).flatten()
            }) {
                return (((rect.x0 + rect.x1) / 2.) as f32, ((rect.y0 + rect.y1) / 2.) as f32);
            }
            if Instant::now() >= deadline {
                self.snapshot("footer-missing.png");
                panic!("missing menu entry {label} at {:?}", self.context.input.pointer);
            }
            thread::sleep(Duration::from_millis(4));
        }
    }

    fn click_tab(&mut self, label: &str) {
        let bounds = self
            .context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == cpui::accesskit::Role::Tab && node.label() == Some(label)
            })
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing document tab {label}"));
        self.click(
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        );
    }

    fn click_tree_row(&mut self, index: usize) {
        let row = &self.app.tree.rows[index];
        let path = row.path.clone();
        let bounds = self.context.accessibility().nodes.iter()
            .find(|(_, node)| {
                node.role() == cpui::accesskit::Role::TreeItem && node.label() == Some(&row.name)
            })
            .and_then(|(_, node)| node.bounds())
            .expect("visible workspace row");
        self.click(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        assert_eq!(self.app.files.selected.as_deref(), Some(path.as_path()));
        assert!(self.app.files.focused);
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

fn close_fixture(count: usize) -> (tempfile::TempDir, Vec<PathBuf>, Harness) {
    let temp = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..count)
        .map(|index| {
            let path = temp.path().join(format!("文档-{index}.txt"));
            fs::write(&path, "original").unwrap();
            path
        })
        .collect();
    let mut harness = Harness {
        app: Desktop::new(paths.clone(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    for index in 0..count - 1 {
        harness.click_tab(&format!("文档-{index}.txt"));
        harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    }
    for tab in harness.app.tabs.iter_mut().take(2) {
        tab.ready_mut().unwrap().source.replace(0..0, "changed ");
    }
    (temp, paths, harness)
}

#[test]
fn release_page_preserves_documents_and_returns_to_the_previous_selection() {
    let (_temp, paths, mut harness) = close_fixture(2);
    let previous = harness.app.active;
    harness.app.open_release();
    harness.frame();
    harness.frame();
    harness.snapshot("release-page.png");
    let tab = harness.app.active_tab().unwrap();
    assert_eq!(tab.title, "NoteBoard 1.1.0");
    assert!(tab.saved_tab().is_none() && !tab.dirty() && tab.ready().is_none());
    assert_eq!(harness.app.session_active_tab().unwrap().path.as_ref(), Some(&paths[0]));
    harness.context.input.push_shortcut(Shortcut::command('s'));
    assert!(harness.frame().file_dialog.is_none());
    harness.click(560., 260.);
    harness.snapshot("release-page-zoom.png");
    harness.context.input.pointer = Some((570., 350.));
    harness.context.input.scroll = 10_000.;
    harness.frame();
    harness.frame();
    harness.snapshot("release-page-bottom.png");
    harness.shortcut('w');
    assert_eq!(harness.app.active, previous);
    assert_eq!(harness.app.tabs.len(), 2);
    assert!(harness.app.tabs.iter().all(Tab::dirty));
    harness.app.show_home();
    harness.app.open_release();
    harness.frame();
    harness.shortcut('w');
    assert!(harness.app.active.is_none());
    assert_eq!(harness.app.tabs.len(), 2);
}

#[test]
fn arrows_follow_each_stop_while_the_insertion_position_updates_immediately() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("笔记.md");
    fs::write(&path, "远处有一座小桥，桥下的溪流蜿蜒经过山谷。").unwrap();
    let mut h = Harness {
        app: Desktop::new(vec![path], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(860., 400., 2.).unwrap(),
    };
    h.app.preferences = crate::preferences::Preferences::with_values(noteboard_settings::Settings::default());
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    h.app.sidebar_hidden = true;
    for _ in 0..4 { h.frame(); }
    let line = h.context.accessibility().nodes.iter()
        .find(|(_, n)| n.label() == Some("正文段落")).unwrap().1.bounds().unwrap();
    h.click(line.x0 as f32 + 64., line.y0 as f32 + 12.);
    let now = Instant::now();
    let frame = |h: &mut Harness, ms: u64| {
        h.context.input.time = Some(now + Duration::from_millis(ms));
        let caret = h.frame().ime_area.unwrap();
        let snapshot = h.target.snapshot();
        let y = ((caret.y + caret.h / 2.) * 2.) as usize;
        let row = snapshot.pixels.chunks(snapshot.width as usize).nth(y).unwrap();
        let painted = row.iter().position(|pixel| pixel & 0xffffff == 0x1464e8).unwrap() as f32 * 0.5;
        (caret.x, painted)
    };
    let (first, _) = frame(&mut h, 0);
    let mut last = first;
    for n in 0..8 {
        let ms = 10 + n * 33;
        h.context.input.keys.push(Key::Right);
        let (target, moving) = frame(&mut h, ms);
        assert!(target > last && moving > last && moving < target, "key {n}: {last} → {moving} → {target}");
        let (same, mid) = frame(&mut h, ms + 16);
        assert_eq!(target, same);
        assert!(moving < mid && mid <= target);
        let (_, near) = frame(&mut h, ms + 32);
        assert!(near >= mid && (target - near).abs() <= 1.5);
        last = target;
    }
    assert_eq!(frame(&mut h, 310), (last, last));
    h.context.input.keys.push(Key::Left);
    let (target, moving) = frame(&mut h, 330);
    assert!(target < moving && moving < last);
    h.context.input.text.push('中');
    let (target, actual) = frame(&mut h, 340);
    assert_eq!(target, actual, "typing must cancel motion immediately");
    h.context.input.keys.push(Key::Home);
    let (target, actual) = frame(&mut h, 360);
    assert_eq!(target, actual);
    // The marker is centered on the insertion line even when its left half
    // extends beyond the canvas. Moving again must invalidate that overhang.
    let edge = (line.x0 * 2.).round() as usize;
    let left_pixels = |h: &mut Harness| {
        let image = h.target.snapshot();
        image.pixels.chunks_exact(image.width as usize)
            .take((line.y1 * 2.) as usize).skip((line.y0 * 2.) as usize)
            .flat_map(|row| &row[edge.saturating_sub(10)..edge])
            .filter(|&&px| px & 0xffffff == 0x1464e8).count()
    };
    assert!(left_pixels(&mut h) > 4);
    h.snapshot("caret-line-start.png");
    h.context.input.keys.push(Key::Right);
    frame(&mut h, 380);
    frame(&mut h, 480);
    assert_eq!(left_pixels(&mut h), 0);
}

#[test]
fn locate_caret_keeps_the_insertion_point_in_visual_and_source_editors() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("山间札记.md");
    fs::write(&path, "雨后天晴，风从白桦林间吹来。\n\n清晨的雾气渐渐散开，远处传来几声鸟鸣。\n\n沿着溪流，山谷里有一座小桥。").unwrap();
    for (theme, scale, id) in [
        (ThemeName::ChenGuang, 2., "chen-guang"),
        (ThemeName::MoYe, 1.25, "mo-ye"),
        (ThemeName::HuPo, 1., "hu-po"),
    ] {
        let mut h = Harness {
            app: Desktop::new(vec![path.clone()], false),
            context: Context::new(theme.theme()),
            target: Offscreen::new(820., 420., scale).unwrap(),
        };
        let mut settings = noteboard_settings::Settings::default();
        settings.appearance.theme_mode = id.into();
        h.app.preferences = crate::preferences::Preferences::with_values(settings);
        h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
        h.app.sidebar_hidden = true;
        let start = Instant::now();
        for (mode, label) in [("visual", "正文段落"), ("source", "源码编辑器")] {
            if mode == "source" {
                h.app.set_view(View::Source);
            }
            for _ in 0..3 { h.frame(); }
            assert_eq!(h.app.theme, theme);
            let row = h.context.accessibility().nodes.iter()
                .filter(|(_, node)| node.label() == Some(label))
                .nth(usize::from(mode == "visual")).unwrap().1.bounds().unwrap();
            h.click(row.x0 as f32 + 145., row.y0 as f32 + 14.);
            let rect = h.frame().ime_area.expect("focused editor");
            assert!(rect.h > 10. && rect.w <= 3.);
            let name = format!("caret-{mode}-{theme:?}");
            h.snapshot(&format!("{name}.png"));
            let start = start + Duration::from_secs(u64::from(mode == "source"));
            for (ms, ctrl) in [(20, true), (80, false), (140, true), (210, false), (250, false)] {
                h.context.input.time = Some(start + Duration::from_millis(ms));
                h.context.input.command = ctrl;
                assert_eq!(h.frame().ime_area, Some(rect));
            }
            h.snapshot(&format!("{name}-locate.png"));
            h.context.input.time = Some(start + Duration::from_millis(840));
            assert_eq!(h.frame().ime_area, Some(rect));
            h.snapshot(&format!("{name}-rest.png"));
            assert!(!h.app.active_tab().unwrap().dirty());
        }
    }
}

#[test]
fn collapsed_format_bar_reappears_at_the_editor_top_without_blocking_text() {
    let dir = tempfile::tempdir().unwrap();
    let bounds = |h: &Harness, label: &str| {
        h.context.accessibility().nodes.iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
    };
    let native = "#!noteboard 1\n@block {\"type\":\"paragraph\",\"content\":[{\"type\":\"text\",\"text\":\"Body\"}]}\n";
    for (name, text) in [("note.nb", native), ("note.md", "First line\nSecond line\n")] {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        let mut h = Harness {
            app: Desktop::new(vec![path], false),
            context: Context::new(ThemeName::ChenGuang.theme()),
            target: Offscreen::new(1100., 720., 1.).unwrap(),
        };
        h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
        let mut theme = *h.context.theme();
        theme.motion = 0.;
        h.context.set_theme(theme);
        h.frame();
        let sidebar = if h.app.sidebar_hidden { "展开左侧栏" } else { "收起左侧栏" };
        let top = bounds(&h, sidebar).unwrap().y1 as f32;
        h.click_label("收起操作栏");
        h.click_label(sidebar);
        assert!(bounds(&h, "收起操作栏").is_none());
        h.context.input.pointer = Some((640., top + 15.));
        h.frame();
        h.click_label("展开操作栏");
        assert!(bounds(&h, "收起操作栏").is_some());
        if name == "note.md" {
            h.click_label("Markdown (可视化)");
            let expanded = bounds(&h, "源码编辑器").unwrap();
            h.click_label("收起操作栏");
            let editor = bounds(&h, "源码编辑器").unwrap();
            assert_eq!(expanded.y0 - editor.y0, 36.);
            let x = editor.x0 as f32 + 150.;
            let y = editor.y0 as f32;
            h.context.input.pointer = Some((x, y + 37.));
            h.frame();
            assert!(bounds(&h, "展开操作栏").is_none());
            h.context.input.pointer = Some((x, y + 35.));
            assert!(h.context.hover_changed(), "entering within the same canvas");
            h.frame();
            let handle = bounds(&h, "展开操作栏").unwrap();
            assert!(((handle.x0 + handle.x1 - editor.x0 - editor.x1) / 2.).abs() <= 2.);
            h.context.input.pointer = Some((x, y + 18.));
            assert!(!h.context.hover_changed(), "no redraw within the hot zone");
            h.click(x, y + 18.);
            assert!(h.app.active_tab().unwrap().ready().unwrap().source.caret() > 0);
            h.context.input.pointer = Some((x, y + 37.));
            assert!(h.context.hover_changed(), "leaving within the same canvas");
            h.frame();
            assert!(bounds(&h, "展开操作栏").is_none());
            h.context.input.pointer = Some((x, y + 18.));
            h.frame();
            h.click_label("展开操作栏");
            assert_eq!(bounds(&h, "源码编辑器").unwrap().y0, expanded.y0);
        }
        assert!(!h.app.active_tab().unwrap().dirty());
    }
}

#[cfg(windows)]
#[test]
fn tab_close_tooltip_reaches_the_embedded_pane_until_hover_ends() {
    struct Probe {
        desktop: Desktop,
        panels: Vec<Rect>,
    }
    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.desktop.ui(ui);
        }

        fn sync_native_overlays(
            &mut self,
            _: Window,
            _: f32,
            panels: &mut dyn Iterator<Item = (Rect, f32)>,
        ) {
            self.panels.clear();
            self.panels.extend(panels.map(|(rect, _)| rect));
        }
    }
    let (_temp, _, mut h) = close_fixture(1);
    h.app.sidebar_hidden = true;
    h.frame();
    let bounds = h.context.accessibility().nodes.iter()
        .find(|(_, n)| n.label() == Some("关闭标签")).unwrap().1.bounds().unwrap();
    let x = (bounds.x0 + bounds.x1) as f32 * 0.5;
    let mut probe = Probe { desktop: h.app, panels: vec![] };
    let now = Instant::now();
    for step in 0..24 {
        h.context.input.time = Some(now + Duration::from_millis(step * 30));
        h.context.input.pointer = (step < 12).then_some((x, 18.));
        h.context.frame(&mut h.target, &mut probe);
        if step == 11 {
            assert!(probe.panels.iter().any(|r| r.contains(x, HEADER + 5.)), "{:?}", probe.panels);
        }
    }
    assert!(probe.panels.is_empty(), "{:?}", probe.panels);
}

#[test]
fn titlebar_home_keeps_open_tabs_and_document_close_targets_the_clicked_tab() {
    let (_temp, _, mut harness) = close_fixture(2);
    harness.click_label("回到主界面");
    assert!(harness.app.active.is_none());
    assert_eq!(harness.app.tabs.len(), 2);
    let nodes = harness.context.accessibility().nodes;
    assert!(
        !nodes
            .iter()
            .any(|(_, node)| node.label() == Some("保存当前文档"))
    );
    let close = nodes
        .iter()
        .filter(|(_, node)| node.label() == Some("关闭标签"))
        .filter_map(|(_, node)| node.bounds())
        .min_by(|left, right| left.x0.total_cmp(&right.x0))
        .expect("close control in each document tab");
    harness.click(
        ((close.x0 + close.x1) * 0.5) as f32,
        ((close.y0 + close.y1) * 0.5) as f32,
    );
    assert_eq!(
        harness.app.pending_close.as_ref().unwrap().documents[0].id,
        harness.app.tabs[0].id
    );
    harness.click_label("取消");
    harness.click_tab("文档-1.txt");
    assert_eq!(harness.app.active, Some(harness.app.tabs[1].id));
}

#[test]
fn window_discard_requires_new_confirmation_when_dirty_documents_change() {
    let (_temp, paths, mut harness) = close_fixture(3);
    harness.shortcut('q');
    assert_eq!(
        harness.app.pending_close.as_ref().unwrap().documents.len(),
        2
    );
    let shown: Vec<_> = harness.app.pending_close.as_ref().unwrap().documents.iter()
        .map(|doc| harness.app.tab(doc.id).unwrap().title.as_str()).collect();
    assert_eq!(shown, ["文档-0.txt", "文档-1.txt"]);
    harness.app.tabs[2]
        .ready_mut()
        .unwrap()
        .source
        .replace(0..0, "new ");
    harness.click_label("不保存");
    let review = harness.app.pending_close.as_ref().unwrap();
    assert!(review.updated);
    assert_eq!(review.documents.len(), 3);
    assert!(!harness.app.quitting);
    harness.frame();
    harness.click_label("不保存");
    assert!(harness.app.quitting);
    assert!(
        paths
            .iter()
            .all(|path| fs::read_to_string(path).unwrap() == "original")
    );
}

#[test]
fn window_save_failure_leaves_all_tabs_open_and_the_failed_edit_dirty() {
    let (_temp, paths, mut harness) = close_fixture(2);
    fs::write(&paths[1], "external file").unwrap();
    harness.shortcut('q');
    harness.click_label("保存");
    harness.wait_until(|app| {
        app.saving.is_empty() && app.status.as_ref().is_some_and(|(_, error)| *error)
    });
    assert!(!harness.app.quitting);
    assert_eq!(harness.app.tabs.len(), 2);
    assert!(!harness.app.tabs[0].dirty());
    assert!(harness.app.tabs[1].dirty());
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "changed original");
    assert_eq!(fs::read_to_string(&paths[1]).unwrap(), "external file");
}

#[test]
fn close_dialog_stages_each_latest_edit_before_exiting_without_touching_originals() {
    let (temp, paths, mut harness) = close_fixture(2);
    harness.app.recovery = crate::recovery::Recovery::for_close_test(temp.path(), &harness.app.tabs);
    for tab in &mut harness.app.tabs {
        tab.ready_mut().unwrap().source.replace(0..0, "latest ");
    }
    harness.shortcut('q');
    harness.click_label("暂存");
    harness.wait_until(|app| app.quitting);
    for (tab, path) in harness.app.tabs.iter().zip(paths) {
        let saved = harness.app.recovery.retained_for_close_test(tab.id);
        assert!(saved.body.starts_with(temp.path()));
        let body = fs::read_to_string(saved.body).unwrap();
        assert_eq!(body.trim_start_matches('\u{feff}'), "latest changed original");
        assert_eq!(fs::read_to_string(path).unwrap(), "original");
    }
}

#[test]
fn close_dialog_keeps_all_actions_visible_in_each_theme_and_at_narrow_widths() {
    use cpui::accesskit::Role;
    struct Preview(ThemeName, Vec<Tab>, usize);
    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            close_dialog::preview(ui, self.0.palette(), &self.1[..self.2]);
        }
    }
    let (_temp, _, mut harness) = close_fixture(2);
    harness.app.tabs[0].title = "未命名.nb".into();
    let mut preview = Preview(ThemeName::ChenGuang, std::mem::take(&mut harness.app.tabs), 1);
    for theme in [ThemeName::ChenGuang, ThemeName::HuPo, ThemeName::MoYe] {
        for (width, height, count) in [(1100., 720., 1), (340., 310., 2)] {
            let mut colors = theme.theme().with_font_size(13.);
            colors.motion = 0.;
            harness.context = Context::new(colors);
            harness.target = Offscreen::new(width, height, 1.).unwrap();
            preview.0 = theme;
            preview.2 = count;
            for _ in 0..3 {
                harness.context.frame(&mut harness.target, &mut preview);
            }
            let tree = harness.context.accessibility();
            let dialog = tree.nodes.iter().find(|(_, node)| node.role() == Role::Dialog)
                .unwrap().1.bounds().unwrap();
            let buttons: Vec<_> = tree.nodes.iter().filter(|(_, node)| node.role() == Role::Button)
                .map(|(_, node)| (node.label().unwrap(), node.bounds().unwrap())).collect();
            assert_eq!(buttons.iter().map(|item| item.0).collect::<Vec<_>>(),
                ["取消", "不保存", "暂存", "保存"]);
            for (label, bounds) in buttons {
                assert!(bounds.x0 >= dialog.x0 && bounds.x1 <= dialog.x1
                    && bounds.y0 >= dialog.y0 && bounds.y1 <= dialog.y1
                    && bounds.width() > 40. && bounds.height() > 25.,
                    "{theme:?} {label}: {bounds:?}, dialog {dialog:?}");
            }
            harness.snapshot(&format!("close-{theme:?}-{count}.png"));
        }
    }
}

#[test]
fn close_dialog_single_file_names_the_dirty_tab_even_on_window_exit() {
    let (_temp, paths, mut harness) = close_fixture(1);
    harness.shortcut('q');
    let tree = harness.context.accessibility();
    assert!(tree.nodes.iter().any(|(_, node)| {
        node.role() == cpui::accesskit::Role::Dialog
            && node.label() == Some("\"文档-0.txt\" 未保存")
    }));
    assert!(!tree.nodes.iter().any(|(_, node)| node.label() == Some("暂存")));
    harness.key(Key::Escape);
    assert!(harness.app.pending_close.is_none());
    assert!(harness.app.tabs[0].dirty());
    assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "original");
}

#[test]
fn cancelling_window_close_keeps_both_unsaved_buffers() {
    let (_temp, paths, mut harness) = close_fixture(2);
    harness.shortcut('q');
    harness.click_label("取消");
    assert!(harness.app.pending_close.is_none());
    assert!(!harness.app.quitting);
    assert!(harness.app.tabs.iter().all(|tab| tab.dirty()));
    assert!(
        paths
            .iter()
            .all(|path| fs::read_to_string(path).unwrap() == "original")
    );
}

#[test]
fn quick_access_searches_a_bounded_workspace_and_runs_commands() {
    use crate::navigation::Mode;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Workspace");
    fs::create_dir(&root).unwrap();
    for index in 0..280 {
        let directory = root.join(format!("Folder-{index}"));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("entry.txt"), "").unwrap();
    }
    let first = root.join("index.txt");
    let target = root.join("target-search.txt");
    fs::write(&first, "index").unwrap();
    fs::write(&target, "found by searching").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![root, first], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    harness
        .context
        .input
        .shortcuts
        .push(Shortcut::command('p').alt());
    harness.frame();
    harness.frame();
    assert!(harness.app.navigation.mode == Some(Mode::Files));
    assert!(harness.app.navigation.index().is_none());
    harness.context.input.text.push_str("target search");
    harness.frame();
    harness.wait_until(|app| matches!(app.navigation.index(), Some(Ok(result)) if result.limited));
    harness.frame();
    harness.key(Key::Enter);
    harness.wait_until(|app| {
        app.active_tab()
            .is_some_and(|tab| tab.title == "target-search.txt" && tab.ready().is_some())
    });

    harness
        .context
        .input
        .shortcuts
        .push(Shortcut::command('p').shift());
    harness.frame();
    harness.frame();
    assert!(harness.app.navigation.mode == Some(Mode::Commands));
    harness.context.input.text.push_str("回到主界面");
    harness.frame();
    harness.frame();
    harness.key(Key::Enter);
    assert!(harness.app.active.is_none());
    assert_eq!(harness.app.tabs.len(), 2);
}

#[test]
fn breadcrumb_drills_through_folders_with_the_sidebar_hidden() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("项目");
    let folder = root.join("归档");
    let nested = folder.join("正文");
    fs::create_dir_all(&nested).unwrap();
    let first = root.join("目录.txt");
    let target = nested.join("第二份.txt");
    fs::write(&first, "index").unwrap();
    fs::write(&target, "opened from breadcrumb").unwrap();
    for name in ["2026年汇报.md", "图表.png", "整理数据.py", "准备幻灯片.mjs", "公式.tex"] {
        fs::write(root.join(name), "").unwrap();
    }
    fs::write(folder.join("第一份.md"), "").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![root.clone(), first], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    harness.click_label("收起左侧栏");
    assert!(harness.app.sidebar_hidden);
    harness.click_label("项目");
    let parent = harness.menu_entry("归档");
    harness.context.input.pointer = Some(parent);
    let child = harness.menu_entry("正文");
    assert!(child.0 > parent.0);
    assert_eq!(harness.menu_entry("归档"), parent);
    harness.click(child.0, child.1);
    let file = harness.menu_entry("第二份.txt");
    assert!(file.0 > child.0);
    assert_eq!(harness.menu_entry("目录.txt").0, parent.0);
    thread::sleep(Duration::from_millis(180));
    harness.frame();
    harness.snapshot("footer-menu.png");
    harness.click(file.0, file.1);
    harness.wait_until(|app| {
        app.active_tab()
            .is_some_and(|tab| tab.title == "第二份.txt" && tab.ready().is_some())
    });
    assert!(harness.app.sidebar_hidden);
    assert_eq!(harness.app.tree.root.as_deref(), Some(root.as_path()));
    assert_eq!(harness.app.tabs.len(), 2);
    harness.frame();
    harness.click_label("归档");
    harness.menu_entry("正文");
    assert!(harness.context.accessibility().nodes.iter().any(|(_, n)|
        n.label() == Some("正文") && n.is_selected() == Some(true)));
    harness.key(Key::Right);
    harness.menu_entry("第二份.txt");
    harness.key(Key::Left);
    harness.menu_entry("第一份.md");
    harness.key(Key::Enter);
    harness.menu_entry("第二份.txt");
    harness.key(Key::Enter);
    assert_eq!(harness.app.tabs.len(), 2);
    assert!(harness.app.sidebar_hidden);
}

#[test]
fn breadcrumb_follows_the_explorer_root_and_exposes_each_external_ancestor() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("liver");
    let folder = root.join("汇报").join("素材");
    let other = temp.path().join("其他项目");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&other).unwrap();
    let path = folder.join("讲稿.md");
    fs::write(&path, "报告").unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![root.clone(), path], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1820., 540., 1.).unwrap(),
    };
    harness.app.sidebar_hidden = true;
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    let labels = |h: &mut Harness| {
        h.frame();
        h.frame();
        h.context.accessibility().nodes.iter().filter_map(|(_, node)| {
            if node.role() != cpui::accesskit::Role::Button || node.bounds()?.y0 < 510. { return None; }
            node.label().map(str::to_owned)
        }).collect::<Vec<_>>()
    };
    assert!(labels(&mut harness).starts_with(&["liver".into(), "汇报".into(), "素材".into(), "讲稿.md".into()]));
    harness.app.tree.reset(root.join("汇报"));
    assert!(labels(&mut harness).starts_with(&["汇报".into(), "素材".into(), "讲稿.md".into()]));
    harness.app.tree.reset(other);
    assert!(labels(&mut harness).windows(4).any(|w| w == ["liver", "汇报", "素材", "讲稿.md"]));
    harness.click_label("素材");
    harness.menu_entry("讲稿.md");
    harness.key(Key::Escape);
}

#[test]
fn breadcrumb_reaches_the_current_file_beyond_the_first_page_and_moves_with_the_keyboard() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("liver");
    let folder = root.join("素材");
    fs::create_dir_all(&folder).unwrap();
    for i in 1..=335 {
        fs::write(folder.join(format!("图片{i}.md")), "body").unwrap();
    }
    let mut h = Harness {
        app: Desktop::new(vec![root, folder.join("图片326.md")], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1150., 530., 1.).unwrap(),
    };
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    h.app.sidebar_hidden = true;
    h.frame();
    h.frame();
    h.click_label("素材");
    let (_, y) = h.menu_entry("图片326.md");
    assert!(y > 0. && y < 506.);
    h.frame();
    h.key(Key::End);
    h.menu_entry("图片335.md");
    h.key(Key::Up);
    h.key(Key::Enter);
    h.wait_until(|app| app.active_tab().is_some_and(|t| t.title == "图片334.md"));
    assert!(h.app.sidebar_hidden);
    h.wait_until(|app| app.active_tab().is_some_and(|t| t.ready().is_some()));
    h.click_label("素材");
    h.menu_entry("图片334.md");
    h.context.input.text.push_str("图片100.");
    h.frame();
    h.frame();
    h.menu_entry("图片100.md");
    h.key(Key::Enter);
    h.wait_until(|app| app.active_tab().is_some_and(|t| t.title == "图片100.md"));
    assert!(!h.app.tabs.iter().any(|tab| tab.dirty()));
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
fn refreshes_clean_linked_markdown_and_protects_both_versions_of_a_dirty_note() {
    use noteboard_document::{Document, Format};
    use noteboard_workspace::native_bundle::hash_text;

    let temp = tempfile::tempdir().unwrap();
    let native = temp.path().join("merge.nb");
    let markdown = temp.path().join("merge.md");
    let diagram = "@block { \"type\":\"mermaidBlock\", \"attrs\":{\"code\":\"graph TD; A-->B\",\"width\":\"50%\"} }\r\n";
    let original = format!(
        "#!noteboard 1\r\n@block {{\"type\":\"paragraph\",\"attrs\":{{\"textAlign\":\"right\"}},\"content\":[{{\"type\":\"text\",\"text\":\"alpha middle omega\"}}]}}\n{diagram}"
    );
    let base = Document::open(Format::NoteBoard, &original)
        .portable_markdown(None)
        .unwrap()
        .replace("```", "````");
    let native_disk = original.replacen("#!noteboard 1\r\n", &format!(
        "#!noteboard 1\r\n@meta {{\"markdown\":{{\"path\":\"merge.md\",\"baselineHash\":\"{}\",\"projectionVersion\":1}}}}\r\n",
        hash_text(&base),
    ), 1);
    fs::write(&native, &native_disk).unwrap();
    fs::write(&markdown, base.replace("omega", "OMEGA")).unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![native.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| {
        app.active_tab()
            .and_then(|tab| tab.ready())
            .is_some_and(|loaded| loaded.source.text().contains("OMEGA"))
    });
    assert_eq!(fs::read_to_string(&native).unwrap(), native_disk);
    assert!(!harness.app.active_tab().unwrap().dirty());
    let id = harness.app.active.unwrap();
    fs::write(&markdown, base.replace("omega", "末尾")).unwrap();
    harness.wait_until(|app| external_source(app).contains("末尾"));
    assert!(!harness.app.tab(id).unwrap().dirty());
    assert_eq!(fs::read_to_string(&native).unwrap(), native_disk);

    replace_text(&mut harness, id, "alpha", "本地");
    let external = base.replace("alpha", "外部");
    fs::write(&markdown, &external).unwrap();
    harness.shortcut('s');
    wait_for_external_choice(&mut harness, "查看变化");
    assert_eq!(fs::read_to_string(&native).unwrap(), native_disk);
    assert_eq!(fs::read_to_string(&markdown).unwrap(), external);
    harness.click_label("查看变化");
    wait_for_external_choice(&mut harness, "用当前 NB 内容覆盖关联 Markdown");
    let newer = external.replace("middle", "NEWER");
    fs::write(&markdown, &newer).unwrap();
    wait_for_external_choice(&mut harness, "重新查看变化");
    assert_eq!(fs::read_to_string(&native).unwrap(), native_disk);
    assert_eq!(fs::read_to_string(&markdown).unwrap(), newer);
    harness.click_label("重新查看变化");
    wait_for_external_choice(&mut harness, "用当前 NB 内容覆盖关联 Markdown");
    harness.click_label("用当前 NB 内容覆盖关联 Markdown");
    harness.wait_until(|app| !app.tab(id).unwrap().dirty());
    assert!(
        fs::read_to_string(&markdown)
            .unwrap()
            .contains("本地 middle 末尾")
    );
    assert!(fs::read_to_string(&native).unwrap().contains(diagram));
}

fn replace_text(harness: &mut Harness, id: crate::tab::TabId, old: &str, new: &str) {
    let loaded = harness.app.tab_mut(id).unwrap().ready_mut().unwrap();
    let start = loaded.source.text().find(old).unwrap();
    assert!(loaded.source.replace(start..start + old.len(), new));
}

#[test]
fn native_save_as_rebases_assets_in_disk_and_editor_history() {
    verify_save_as_rebases_assets(false, false);
}

#[test]
fn linked_save_as_rebases_assets_in_both_files_and_editor_history() {
    verify_save_as_rebases_assets(true, false);
}

#[test]
fn recovered_note_save_as_uses_its_original_directory_for_images_and_markdown() {
    verify_save_as_rebases_assets(true, true);
}

fn verify_save_as_rebases_assets(linked: bool, recovered: bool) {
    use noteboard_document::{Document, Format};
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("origin");
    let destination = temp.path().join("destination");
    fs::create_dir_all(origin.join("assets")).unwrap();
    fs::create_dir(&destination).unwrap();
    let image = origin.join("assets").join("example.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([200, 40, 30])).save(&image).unwrap();
    let image_bytes = fs::read(&image).unwrap();
    let native = origin.join("note.nb");
    let relocated = destination.join("copy.nb");
    let original = concat!(
        "#!noteboard 1\n",
        "@block {\"type\":\"paragraph\",\"content\":[{\"type\":\"text\",\"text\":\"draft text\"}]}\n",
        "@block {\"type\":\"image\",\"attrs\":{\"src\":\"./assets/example.png\",\"alt\":\"photo\"}}\n",
    );
    let markdown = origin.join("note.md");
    let original = if linked {
        let rendered = Document::open(Format::NoteBoard, original).portable_markdown(None).unwrap();
        fs::write(&markdown, &rendered).unwrap();
        original.replacen("#!noteboard 1\n", &format!(
            "#!noteboard 1\n@meta {{\"markdown\":{{\"path\":\"note.md\",\"baselineHash\":\"{}\",\"projectionVersion\":1}}}}\n",
            noteboard_workspace::native_bundle::hash_text(&rendered),
        ), 1)
    } else { original.to_owned() };
    fs::write(&native, &original).unwrap();
    let mut harness = Harness {
        app: Desktop::new(vec![native.clone()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    let id = harness.app.active.unwrap();
    if recovered {
        let tab = harness.app.tab_mut(id).unwrap();
        let staged_body = temp.path().join("staged-body");
        let seed = temp.path().join("staged-native");
        let mut staged = Document::open(Format::NoteBoard, &original);
        staged.sync_source(&staged.source().replace("draft text", "draft text recovered")).unwrap();
        fs::write(&staged_body, staged.source()).unwrap();
        fs::write(&seed, &original).unwrap();
        let snapshot = crate::recovery::Reopen { body: staged_body.clone(), native: Some(seed), ending: None, annotation: None };
        let opened = crate::tab::OpenedTab::read_recovery(&snapshot, tab.format.kind, 1 << 20, 1 << 20).unwrap();
        tab.restored_draft = Some(crate::tab::RestoredDraft {
            identity: std::path::PathBuf::from("draft-id").join("note.nb"),
            source: staged_body,
            original: tab.path.take(),
        });
        tab.install(opened);
        assert!(tab.path.is_none() && tab.dirty());
    }
    replace_text(&mut harness, id, "draft", "edited");
    harness.context.input.shortcuts.push(Shortcut::command('s').shift());
    let save = harness.frame().file_dialog.expect("save as picker").0;
    harness.context.input.file_dialog = Some((save, vec![relocated.clone()]));
    harness.frame();
    harness.wait_until(|app| app.saving.is_empty());
    let exact_image = noteboard_workspace::file_key(&image).unwrap();
    let verify = |text: &str, format| {
        let document = Document::open(format, text);
        let image = document.block_slice().iter().find(|block| block.kind == noteboard_document::BlockKind::Image)
            .and_then(|block| block.node.as_ref()).unwrap();
        let resolved = reqwest::Url::parse(image["attrs"]["src"].as_str().unwrap())
            .unwrap().to_file_path().unwrap();
        assert_eq!(noteboard_workspace::file_key(&resolved).unwrap(), exact_image);
        assert_eq!(fs::read(&resolved).unwrap(), image_bytes);
    };
    assert_eq!(harness.app.active_tab().unwrap().path.as_ref(), Some(&relocated));
    let current = |harness: &Harness| harness.app.active_tab().unwrap().ready().unwrap().source.text();
    verify(&current(&harness), Format::Markdown);
    verify(&fs::read_to_string(&relocated).unwrap(), Format::NoteBoard);
    if linked {
        verify(&fs::read_to_string(&markdown).unwrap(), Format::Markdown);
    }
    harness.shortcut('z');
    assert!(current(&harness).contains("draft text"));
    verify(&current(&harness), Format::Markdown);
    harness.shortcut('y');
    assert!(current(&harness).contains("edited text"));
    verify(&current(&harness), Format::Markdown);
    replace_text(&mut harness, id, "edited", "saved again");
    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    verify(&fs::read_to_string(&relocated).unwrap(), Format::NoteBoard);
    harness.shortcut('z');
    verify(&current(&harness), Format::Markdown);
    assert!(current(&harness).contains("edited text"));
    harness.shortcut('y');
    verify(&current(&harness), Format::Markdown);
    assert!(current(&harness).contains("saved again text"));
    if linked {
        verify(&fs::read_to_string(&markdown).unwrap(), Format::Markdown);
        let disk = fs::read_to_string(&relocated).unwrap();
        let link = noteboard_workspace::native_bundle::resolve_markdown_link(&relocated, &disk).unwrap().unwrap();
        assert_eq!(noteboard_workspace::file_key(&link.path).unwrap(), noteboard_workspace::file_key(&markdown).unwrap());
    }
    assert_eq!(fs::read_to_string(native).unwrap(), original);
    assert_eq!(fs::read(image).unwrap(), image_bytes);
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
    harness.context.input.shortcuts.push(Shortcut::new(Key::F2));
    harness.frame();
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
    assert!(
        harness.app.status.as_ref().is_some_and(|(_, error)| *error),
        "an externally modified copy must report why undo was refused: {:?}",
        harness.app.status
    );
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
            encoding: None,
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

fn open_external_fixture(path: &std::path::Path) -> Harness {
    let mut harness = Harness {
        app: Desktop::new(vec![path.into()], false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    harness
}

fn external_source(app: &Desktop) -> String {
    app.active_tab().unwrap().ready().unwrap().source.text()
}

fn wait_for_external_choice(harness: &mut Harness, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while !harness.context.accessibility().nodes.iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some(label) && !node.is_disabled()
    }) {
        assert!(Instant::now() < deadline, "missing external change action {label}");
        harness.frame();
        thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn conflict_review_shows_rendered_changes_and_preserves_both_inputs_on_cancel() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("路线.md");
    let original = "## 行程\n\n周六出发\n\n- 检查车票\n- 收拾行李\n";
    fs::write(&path, original).unwrap();
    let mut h = open_external_fixture(&path);
    h.app.sidebar_hidden = true;
    let id = h.app.active.unwrap();
    replace_text(&mut h, id, "周六", "**下周一**");
    let updated = original.replace("周六", "**周五**");
    fs::write(&path, &updated).unwrap();
    wait_for_external_choice(&mut h, "查看变化");
    h.click_label("查看变化");
    wait_for_external_choice(&mut h, "查看源码");
    wait_for_external_choice(&mut h, "外部更新后的内容");
    for _ in 0..4 { h.frame(); }
    h.snapshot("compare-notes.png");
    h.click_label("查看源码");
    wait_for_external_choice(&mut h, "查看排版");
    h.click_label("查看排版");
    h.shortcut('w');
    assert_eq!(external_source(&h.app), original.replace("周六", "**下周一**"));
    assert!(h.app.active_tab().unwrap().dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), updated);
}

#[test]
fn watches_source_file_and_requires_an_explicit_resolution_for_dirty_edits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("外部更新.rs");
    fs::write(&path, "const N: u8 = 1;\n").unwrap();
    let mut harness = open_external_fixture(&path);
    let id = harness.app.active.unwrap();

    fs::write(&path, "const N: u8 = 2;\n").unwrap();
    harness.wait_until(|app| external_source(app).contains("2;"));
    assert!(!harness.app.active_tab().unwrap().dirty());

    replace_text(&mut harness, id, "2;", "3;");
    fs::write(&path, "const N: u8 = 4;\n").unwrap();
    wait_for_external_choice(&mut harness, "查看变化");
    assert!(external_source(&harness.app).contains("3;"));
    harness.shortcut('s');
    assert_eq!(fs::read_to_string(&path).unwrap(), "const N: u8 = 4;\n");
    wait_for_external_choice(&mut harness, "用当前编辑内容覆盖文件");
    harness.click_label("用当前编辑内容覆盖文件");
    harness.wait_until(|app| app.active == Some(id) && !app.active_tab().unwrap().dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "const N: u8 = 3;\n");

    replace_text(&mut harness, id, "3;", "5;");
    fs::write(&path, "const N: u8 = 6;\n").unwrap();
    wait_for_external_choice(&mut harness, "查看变化");
    assert!(external_source(&harness.app).contains("5;"));
    harness.click_label("查看变化");
    wait_for_external_choice(&mut harness, "采用外部更新");
    harness.click_label("采用外部更新");
    harness.wait_until(|app| app.active == Some(id) && external_source(app).contains("6;"));
    assert!(!harness.app.active_tab().unwrap().dirty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "const N: u8 = 6;\n");
}

#[test]
fn a_deleted_markdown_can_be_saved_as_without_replacing_a_recreated_original() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("原文件.md");
    let copy = temp.path().join("另存.md");
    fs::write(&path, "# 保留这些内容\n").unwrap();
    let mut harness = open_external_fixture(&path);
    fs::remove_file(&path).unwrap();
    wait_for_external_choice(&mut harness, "另存为");
    assert!(!harness.app.active_tab().unwrap().dirty());

    let dialog = harness.save_dialog();
    fs::write(&path, "# 另一个程序重新创建的文件\n").unwrap();
    harness.context.input.file_dialog = Some((dialog, vec![path.clone()]));
    harness.frame();
    harness.wait_until(|app| app.saving.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "# 另一个程序重新创建的文件\n");
    assert_eq!(external_source(&harness.app), "# 保留这些内容\n");

    harness.context.input.shortcuts.push(Shortcut::command('s').shift());
    let dialog = harness.frame().file_dialog.expect("save as picker").0;
    harness.context.input.file_dialog = Some((dialog, vec![copy.clone()]));
    harness.frame();
    // The deleted document was already clean before Save As started.
    harness.wait_until(|app| app.saving.is_empty()
        && app.active_tab().is_some_and(|tab| tab.path.as_deref() == Some(copy.as_path()) && !tab.dirty()));
    assert_eq!(fs::read_to_string(copy).unwrap(), "# 保留这些内容\n");
    assert_eq!(fs::read_to_string(path).unwrap(), "# 另一个程序重新创建的文件\n");
}

#[test]
fn primary_linked_nb_external_overwrite_keeps_the_pair_in_sync() {
    let temp = tempfile::tempdir().unwrap();
    let native = temp.path().join("linked.nb");
    let markdown = temp.path().join("linked.md");
    let original = "#!noteboard 1\n@block {\"type\":\"paragraph\",\"content\":[{\"type\":\"text\",\"text\":\"opened text\"}]}\n";
    let projected = noteboard_document::Document::open(noteboard_document::Format::NoteBoard, original)
        .portable_markdown(None).unwrap();
    let original = original.replacen("#!noteboard 1\n", &format!(
        "#!noteboard 1\n@meta {{\"markdown\":{{\"path\":\"linked.md\",\"baselineHash\":\"{}\",\"projectionVersion\":1}}}}\n",
        noteboard_workspace::native_bundle::hash_text(&projected),
    ), 1);
    fs::write(&native, &original).unwrap();
    fs::write(&markdown, &projected).unwrap();
    let mut harness = open_external_fixture(&native);
    let id = harness.app.active.unwrap();
    replace_text(&mut harness, id, "opened", "local");

    fs::write(&native, original.replace("opened", "external")).unwrap();
    wait_for_external_choice(&mut harness, "查看变化");
    assert!(external_source(&harness.app).contains("local text"));
    assert_eq!(fs::read_to_string(&markdown).unwrap(), projected);
    harness.click_label("查看变化");
    wait_for_external_choice(&mut harness, "用当前编辑内容覆盖文件");
    harness.click_label("用当前编辑内容覆盖文件");
    harness.wait_until(|app| app.active == Some(id) && !app.active_tab().unwrap().dirty());
    assert!(fs::read_to_string(&native).unwrap().contains("local text"));
    assert!(fs::read_to_string(&markdown).unwrap().contains("local text"));
}

fn test_image_png() -> Vec<u8> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&[128, 72, 35, 192], 1, 1, ExtendedColorType::Rgba8)
        .unwrap();
    png
}

#[test]
fn image_archive_retry_leaves_markdown_readable_with_a_styled_caption() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("截图笔记.md");
    let assets = temp.path().join("img");
    let original = "# 上下文\r\n";
    let png = test_image_png();
    let staged = noteboard_workspace::image_assets::stage_bytes(&temp.path().join("drafts"), "png", &png).unwrap();
    let name = std::path::Path::new(&staged).file_name().unwrap().to_str().unwrap();
    fs::write(&path, original).unwrap();
    fs::write(&assets, "占用图片目录的文件").unwrap();
    let mut harness = open_external_fixture(&path);
    let id = harness.app.active.unwrap();
    let addition = format!("\r\n::: pic align=center width=70%\r\n![截图](<{staged}>)\r\n\r\n**图注**：[出处](https://example.test)\r\n:::\r\n\r\n![再次使用](<{staged}>)\r\n");
    assert!(harness.app.tab_mut(id).unwrap().ready_mut().unwrap().source.replace(original.len()..original.len(), &addition));
    harness.shortcut('s');
    harness.wait_until(|app| app.saving.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read_to_string(&assets).unwrap(), "占用图片目录的文件");
    assert!(external_source(&harness.app).contains(&staged));

    fs::remove_file(&assets).unwrap();
    harness.shortcut('s');
    harness.wait_until(|app| !app.active_tab().unwrap().dirty());
    let published = format!("./img/{name}");
    let markdown = fs::read_to_string(&path).unwrap();
    assert!(markdown.starts_with(original));
    assert!(markdown.contains(&format!("![截图](<{published}>)")));
    assert!(markdown.contains("**图注**：[出处](https://example.test)\r\n"));
    assert_eq!(markdown.matches(&published).count(), 2);
    assert_eq!(external_source(&harness.app), markdown);
    assert_eq!(fs::read_dir(&assets).unwrap().count(), 1);
    assert_eq!(fs::read(assets.join(name)).unwrap(), png);
    assert_eq!(fs::read(&staged).unwrap(), png);
    harness.shortcut('z');
    assert_eq!(external_source(&harness.app), original);
    harness.shortcut('y');
    assert_eq!(external_source(&harness.app), markdown);
}

#[test]
fn image_archive_publishes_an_unnamed_draft_on_the_first_save() {
    let temp = tempfile::tempdir().unwrap();
    let result = temp.path().join("新文档.md");
    let png = test_image_png();
    let stage = noteboard_workspace::image_assets::stage_bytes(temp.path(), "png", &png).unwrap();
    let mut harness = Harness {
        app: Desktop::new(Vec::new(), false),
        context: Context::new(ThemeName::ChenGuang.theme()),
        target: Offscreen::new(1000.0, 720.0, 1.0).unwrap(),
    };
    harness.frame();
    harness.shortcut('n');
    let id = harness.app.active.unwrap();
    assert!(harness.app.active_tab().unwrap().path.is_none());
    let body = format!("![草稿图片](<{stage}>)\n");
    assert!(harness.app.tab_mut(id).unwrap().ready_mut().unwrap().source.replace(0..0, &body));
    let dialog = harness.save_dialog();
    harness.context.input.file_dialog = Some((dialog, vec![result.clone()]));
    harness.frame();
    harness.wait_until(|app| app.active_tab().is_some_and(|tab| tab.path.is_some() && !tab.dirty()));
    let disk = fs::read_to_string(result).unwrap();
    assert!(disk.contains("![草稿图片](<./img/"));
    assert_eq!(disk, external_source(&harness.app));
    assert_eq!(fs::read(stage).unwrap(), png);
}

#[test]
fn linked_nb_save_as_publishes_new_image_to_the_new_document_directory() {
    use noteboard_document::{BlockKind, Document, Format};
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("old");
    let new = temp.path().join("new");
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    let native = old.join("note.nb");
    let sidecar = old.join("note.md");
    let target = new.join("note.nb");
    let initial = "#!noteboard 1\n@block {\"type\":\"paragraph\",\"content\":[{\"type\":\"text\",\"text\":\"text\"}]}\n";
    let markdown = Document::open(Format::NoteBoard, initial).portable_markdown(None).unwrap();
    fs::write(&sidecar, &markdown).unwrap();
    let initial = initial.replacen("#!noteboard 1\n", &format!("#!noteboard 1\n@meta {{\"markdown\":{{\"path\":\"note.md\",\"baselineHash\":\"{}\",\"projectionVersion\":1}}}}\n", noteboard_workspace::native_bundle::hash_text(&markdown)), 1);
    fs::write(&native, &initial).unwrap();
    let png = test_image_png();
    let staged = noteboard_workspace::image_assets::stage_bytes(temp.path(), "png", &png).unwrap();
    let mut harness = open_external_fixture(&native);
    let id = harness.app.active.unwrap();
    let text = external_source(&harness.app);
    let image = format!("\n\n::: pic align=center width=60%\n![照片](<{staged}>)\n\n**图注保留**\n:::\n");
    assert!(harness.app.tab_mut(id).unwrap().ready_mut().unwrap().source.replace(text.len()..text.len(), &image));
    harness.context.input.shortcuts.push(Shortcut::command('s').shift());
    let save = harness.frame().file_dialog.expect("save as picker").0;
    harness.context.input.file_dialog = Some((save, vec![target.clone()]));
    harness.frame();
    harness.wait_until(|app| app.saving.is_empty());
    let disk = fs::read_to_string(&target).unwrap();
    let document = Document::open(Format::NoteBoard, &disk);
    let image = document.block_slice().iter().find(|block| block.kind == BlockKind::Image).unwrap().node.as_ref().unwrap();
    let relative = image["attrs"]["src"].as_str().unwrap();
    let published = new.join(relative);
    assert!(relative.starts_with("./img/"));
    assert_eq!(fs::read(&published).unwrap(), png);
    assert_eq!(image["attrs"]["captionContent"][0]["marks"][0]["type"], "bold");
    let markdown = fs::read_to_string(&sidecar).unwrap();
    let sidecar = Document::open(Format::Markdown, &markdown);
    let image = sidecar.block_slice().iter().find(|block| block.kind == BlockKind::Image).unwrap().node.as_ref().unwrap();
    let sidecar_source = image["attrs"]["src"].as_str().unwrap();
    let file = reqwest::Url::parse(sidecar_source).ok().and_then(|uri| uri.to_file_path().ok())
        .unwrap_or_else(|| std::path::PathBuf::from(sidecar_source));
    assert_eq!(noteboard_workspace::file_key(&file).unwrap(), noteboard_workspace::file_key(&published).unwrap());
    assert!(external_source(&harness.app).contains(relative));
    assert_eq!(fs::read_to_string(native).unwrap(), initial);
    assert_eq!(fs::read(staged).unwrap(), png);
}
