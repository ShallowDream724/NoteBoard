use super::*;
use cpui::{App, Context, Key, Offscreen, Shortcut};
use std::{
    fs,
    io::Write,
    thread,
    time::{Duration, Instant},
};

struct Harness {
    project: Frame,
    context: Context,
    display: Offscreen,
    started: Instant,
}

enum Action {
    Approve,
    GoTo(usize),
    Save,
}

struct Frame {
    app: Desktop,
    action: Option<Action>,
}

impl App for Frame {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        match self.action.take() {
            Some(Action::Approve) => self.app.approve_large_file(self.app.active.unwrap(), ui),
            Some(Action::GoTo(line)) => self.app.go_to_line(line),
            Some(Action::Save) => assert!(self.app.save(self.app.active.unwrap(), None, ui)),
            None => {}
        }
        self.app.ui(ui);
    }
}

impl Harness {
    fn new(path: PathBuf, explicit_limit: Option<u32>) -> Self {
        let mut app = Desktop::new(vec![path], false);
        if let Some(limit) = explicit_limit {
            app.preferences.set_large_file_threshold_for_test(limit);
        }
        Self {
            project: Frame { app, action: None },
            context: Context::new(ThemeName::ChenGuang.theme()),
            display: Offscreen::new(1100., 690., 1.).unwrap(),
            started: Instant::now(),
        }
    }

    fn frame(&mut self) {
        self.context.frame(&mut self.display, &mut self.project);
    }

    fn wait(&mut self, expect: impl Fn(&Desktop) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(25);
        while !expect(&self.project.app) {
            assert!(
                Instant::now() < deadline,
                "desktop text operation did not complete, status {:?}, saving {:?}",
                self.project.app.status,
                self.project.app.saving,
            );
            self.frame();
            thread::sleep(Duration::from_millis(3));
        }
    }

    fn ready(&mut self) {
        self.wait(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    }

    fn save_edit(&mut self) {
        assert!(self.project.app.active_tab().unwrap().dirty());
        self.context.input.shortcuts.push(Shortcut::command('s'));
        self.frame();
        self.wait(|app| !app.active_tab().unwrap().dirty());
    }

    fn wait_for_label(&mut self, label: &str) -> (f32, f32) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.frame();
            let accessibility = self.context.accessibility();
            if let Some(bounds) = accessibility
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
                .and_then(|(_, node)| node.bounds())
            {
                return (
                    ((bounds.x0 + bounds.x1) * 0.5) as f32,
                    ((bounds.y0 + bounds.y1) * 0.5) as f32,
                );
            }
            assert!(Instant::now() < deadline, "missing footer item {label}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn click_label(&mut self, label: &str) {
        self.context.input.pointer = Some(self.wait_for_label(label));
        self.context.input.pressed = true;
        self.context.input.down = true;
        self.frame();
        self.context.input.down = false;
        self.context.input.released = true;
        self.frame();
        self.frame();
    }
}

#[test]
fn visual_note_footer_counts_prose_and_applies_the_line_ending_menu() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("样本.md");
    fs::write(
        &path,
        "# Hi **中**\r\n\r\nSee [now](https://example.invalid).\r\n",
    )
    .unwrap();
    let mut harness = Harness::new(path.clone(), None);
    harness.ready();
    assert_eq!(harness.project.app.active_tab().unwrap().view, View::Note);
    harness.wait_for_label("10 字符 · 4 字词");
    harness.wait_for_label("已保存");
    harness.click_label("UTF-8");
    harness.wait_for_label("通过编码重新打开…");
    harness.context.input.keys.push(Key::Escape);
    harness.frame();
    harness.click_label("CRLF");
    harness.click_label("LF");
    harness.wait_for_label("未保存");
    harness.project.action = Some(Action::Save);
    harness.wait(|app| !app.active_tab().unwrap().dirty());
    harness.wait_for_label("已保存");
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "# Hi **中**\n\nSee [now](https://example.invalid).\n"
    );
}

#[test]
fn opens_and_saves_a_mixed_eol_text_file_after_goto_line_100000() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("十万行.txt");
    let mut out = io::BufWriter::new(fs::File::create(&path).unwrap());
    out.write_all(Encoding::Utf8Bom.bom()).unwrap();
    for line in 1..=100_000 {
        let ending = if line % 2 == 0 { "\r\n" } else { "\n" };
        write!(out, "{line:06} · 状态记录{ending}").unwrap();
    }
    out.flush().unwrap();
    drop(out);
    let original = fs::read(&path).unwrap();
    let mut harness = Harness::new(path.clone(), None);
    harness.ready();
    eprintln!(
        "100000-line open: {} ms (debug, incl. CPUI frames)",
        harness.started.elapsed().as_millis()
    );
    harness.project.action = Some(Action::GoTo(100_000));
    harness.frame();
    harness.context.input.text.push_str("更新 ");
    harness.frame();
    harness.save_edit();
    let inserted_at = original.len() - "100000 · 状态记录\r\n".len();
    let mut expected = original;
    expected.splice(inserted_at..inserted_at, "更新 ".bytes());
    assert_eq!(fs::read(path).unwrap(), expected);
}

#[test]
fn opens_minified_javascript_and_can_edit_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("packed.js");
    let source = "globalThis.x=(globalThis.x||0)+1;".repeat(100_000);
    fs::write(&path, &source).unwrap();
    let mut harness = Harness::new(path.clone(), None);
    harness.ready();
    eprintln!(
        "one-line JS open: {} ms (debug, incl. CPUI frames)",
        harness.started.elapsed().as_millis()
    );
    harness.context.input.keys.push(Key::End);
    harness.context.input.command = true;
    harness.frame();
    let caret = harness
        .project
        .app
        .active_tab()
        .unwrap()
        .ready()
        .unwrap()
        .source
        .caret();
    assert_eq!(caret, source.len());
    harness.context.input.command = false;
    harness.context.input.text.push_str("/*末尾*/");
    harness.frame();
    harness.save_edit();
    assert_eq!(fs::read_to_string(path).unwrap(), source + "/*末尾*/");
}

#[test]
fn large_markdown_approval_only_applies_to_the_observed_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("长笔记.md");
    let mut original = "# 开始\n\n段落。\n".repeat(140_000);
    fs::write(&path, &original).unwrap();
    let mut harness = Harness::new(path.clone(), Some(1));
    harness.wait(|app| {
        matches!(
            app.active_tab().map(|tab| &tab.content),
            Some(TabContent::LargeFile { size, .. }) if *size == original.len() as u64
        )
    });
    original.push_str("\n末尾。");
    fs::write(&path, &original).unwrap();
    harness.project.action = Some(Action::Approve);
    harness.frame();
    harness.wait(|app| {
        matches!(
            app.active_tab().map(|tab| &tab.content),
            Some(TabContent::LargeFile { size, .. }) if *size == original.len() as u64
        )
    });
    harness.project.action = Some(Action::Approve);
    harness.frame();
    harness.ready();
    let tab = harness.project.app.active_tab().unwrap();
    assert_eq!(tab.view, View::Source);
    assert!(tab.ready().unwrap().awaiting_markdown());
    harness.context.input.text.push_str("新增 ");
    harness.frame();
    harness.save_edit();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "新增 ".to_owned() + &original
    );
    assert!(
        harness
            .project
            .app
            .active_tab()
            .unwrap()
            .ready()
            .unwrap()
            .awaiting_markdown()
    );
}

#[test]
fn restored_named_tab_honors_a_bomless_utf16_choice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("无BOM.txt");
    let text = "plain text\r\n中文";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(&path, bytes).unwrap();
    let path = file_key(&path).unwrap();
    let mut harness = Harness::new(path.clone(), None);
    let app = &mut harness.project.app;
    app.startup_paths = Some(Vec::new());
    app.tabs.push(Tab::named(
        23,
        SavedTab {
            path,
            view: View::Source,
            caret: 0,
            encoding: Some(Encoding::Utf16Le),
            restored_draft: None,
            legacy_utf16: None,
        },
    ));
    app.active = Some(23);
    harness.ready();
    let tab = harness.project.app.active_tab().unwrap();
    assert_eq!(tab.ready().unwrap().source.text(), text);
    assert_eq!(tab.saved_tab().unwrap().encoding, Some(Encoding::Utf16Le));
}
