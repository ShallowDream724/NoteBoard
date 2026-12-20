//! Visual capture of the welcome sample, the home page and other surfaces.
//!
//! Ignored by default. Run with `NOTEBOARD_UI_CAPTURE_DIR` set to write PNG files there:
//! `cargo test -p noteboard-desktop ui_capture -- --ignored --test-threads=1`.
//! The same captures before and after a visual change make a side-by-side review.

use super::Harness;
use crate::{app::Desktop, palette::ThemeName, preferences::Preferences};
use cpui::{Context, Offscreen};
use noteboard_document::{Document, Format};
use std::{fs, path::Path, path::PathBuf, thread, time::Duration};

const SHOWCASE: &str = include_str!("../../../../src/features/welcome/showcase.nb");
const ASSETS: [&str; 3] = ["morning.png", "forest.png", "evening.png"];

fn capture_dir() -> Option<PathBuf> {
    std::env::var_os("NOTEBOARD_UI_CAPTURE_DIR").map(PathBuf::from)
}

fn theme_id(theme: ThemeName) -> &'static str {
    match theme {
        ThemeName::ChenGuang => "chen-guang",
        ThemeName::HuPo => "hu-po",
        ThemeName::MoYe => "mo-ye",
    }
}

fn settings(theme: ThemeName, ui_font_size: u32) -> noteboard_settings::Settings {
    let mut values = noteboard_settings::Settings::default();
    values.appearance.theme_mode = theme_id(theme).into();
    values.typography.ui_font_size = ui_font_size;
    values
}

fn harness(paths: Vec<PathBuf>, theme: ThemeName, ui_font_size: u32, size: (f32, f32)) -> Harness {
    let mut app = Desktop::new(paths, false);
    app.preferences = Preferences::with_values(settings(theme, ui_font_size));
    let mut colors = theme.theme().with_font_size(ui_font_size as f32);
    colors.motion = 0.;
    Harness {
        app,
        context: Context::new(colors),
        target: Offscreen::new(size.0, size.1, 2.0).unwrap(),
    }
}

/// Frames until background work (images, diagrams, formulas) has had time to land.
fn settle(harness: &mut Harness, seconds: f32) {
    let frames = (seconds * 60.) as usize;
    for _ in 0..frames {
        harness.frame();
        thread::sleep(Duration::from_millis(16));
    }
}

fn save(harness: &Harness, dir: &Path, name: &str) {
    let snapshot = harness.target.snapshot();
    let rgba = snapshot
        .pixels
        .iter()
        .flat_map(|pixel| {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            [red, green, blue, alpha]
        })
        .collect();
    let image = image::RgbaImage::from_raw(snapshot.width, snapshot.height, rgba).unwrap();
    image.save(dir.join(name)).unwrap();
}

/// Writes the welcome document next to its images, then one file per section: the annotation
/// preamble plus the blocks from each `##` heading, rewritten to the disk format.
fn sections(dir: &Path) -> Vec<(String, PathBuf)> {
    let assets = dir.join("assets");
    fs::create_dir_all(&assets).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/assets");
    for name in ASSETS {
        fs::copy(source.join(name), assets.join(name)).unwrap();
    }
    let mut files = vec![];
    let full = dir.join("00-full.nb");
    fs::write(&full, SHOWCASE).unwrap();
    files.push(("00-full".to_owned(), full));
    let text = Document::open(Format::NoteBoard, SHOWCASE).source().to_owned();
    let start = text.find("# 欢迎使用").unwrap();
    let (preamble, body) = text.split_at(start);
    let mut parts: Vec<String> = Vec::new();
    for line in body.split_inclusive('\n') {
        if line.starts_with("## ") || parts.is_empty() {
            parts.push(String::new());
        }
        parts.last_mut().unwrap().push_str(line);
    }
    for (index, part) in parts.iter().enumerate() {
        let name = format!("{:02}-section", index + 1);
        let path = dir.join(format!("{name}.nb"));
        let mut doc = Document::open(Format::NoteBoard, SHOWCASE);
        let all = doc.source().len();
        doc.replace(0..all, &format!("{preamble}{part}")).unwrap();
        fs::write(&path, doc.try_serialize().unwrap()).unwrap();
        files.push((name, path));
    }
    files
}

#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_welcome_sections() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    let temp = tempfile::tempdir().unwrap();
    // `NOTEBOARD_UI_CAPTURE_ONLY=05,10` limits the run to those captures.
    let only = std::env::var("NOTEBOARD_UI_CAPTURE_ONLY").unwrap_or_default();
    for (name, path) in sections(temp.path()) {
        if !only.is_empty() && !only.split(',').any(|prefix| name.starts_with(prefix.trim())) {
            continue;
        }
        let themes: &[ThemeName] = if name == "00-full" {
            &[ThemeName::ChenGuang, ThemeName::MoYe]
        } else {
            &[ThemeName::ChenGuang]
        };
        for &theme in themes {
            let height = if name == "00-full" { 9000. } else { 1800. };
            let mut h = harness(vec![path.clone()], theme, 13, (1100., height));
            h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
            settle(&mut h, 2.5);
            save(&h, &out, &format!("{name}-{}.png", theme_id(theme)));
            // The fold section starts collapsed; capture it opened as well.
            if name == "05-section" {
                h.click_label("展开内容");
                settle(&mut h, 0.5);
                save(&h, &out, &format!("{name}-open-{}.png", theme_id(theme)));
            }
        }
    }
}

#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_handoff() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("河畔晨声.mp3");
    fs::write(&path, b"ID3").unwrap();
    let mut h = harness(vec![path], ThemeName::ChenGuang, 14, (640., 400.));
    h.app.sidebar_hidden = true;
    settle(&mut h, 0.3);
    save(&h, &out, "audio-handoff.png");
}

#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_home() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    for theme in [ThemeName::ChenGuang, ThemeName::MoYe] {
        for size in [13, 18] {
            let mut h = harness(vec![], theme, size, (1100., 720.));
            settle(&mut h, 1.0);
            save(&h, &out, &format!("home-{}-ui{size}.png", theme_id(theme)));
        }
    }
}

/// The home page with a workspace open, its tree beside it and some history, which is where
/// larger text used to truncate the section titles.
fn workspace_home(temp: &Path, ui_font_size: u32, scale: f32) -> Harness {
    let root = temp.join("课程笔记");
    fs::create_dir_all(&root).unwrap();
    for name in ["第一章 绪论.nb", "第二章 方法.md", "实验记录.txt", "参考文献.md"] {
        fs::write(root.join(name), "# 标题\n").unwrap();
    }
    let other = temp.join("毕业论文");
    fs::create_dir_all(&other).unwrap();
    let mut h = harness(vec![root.clone()], ThemeName::ChenGuang, ui_font_size, (980., 680.));
    h.context.set_system_text_scale(scale);
    for name in ["第一章 绪论.nb", "第二章 方法.md", "实验记录.txt"] {
        h.app.navigation.recent.push_back(root.join(name));
    }
    for path in [&root, &other] {
        h.app.home.workspaces.push(crate::session::Session {
            root: Some(path.clone()),
            ..Default::default()
        });
    }
    h
}

#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_home_workspace() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    for (ui_font_size, scale) in [(13, 1.0), (18, 1.0), (13, 1.25), (18, 1.25)] {
        let temp = tempfile::tempdir().unwrap();
        let mut h = workspace_home(temp.path(), ui_font_size, scale);
        settle(&mut h, 1.0);
        let percent = (scale * 100.) as u32;
        save(&h, &out, &format!("home-ws-ui{ui_font_size}-text{percent}.png"));
    }
}

/// At the largest interface font size and a larger system text size, the history titles and
/// their tools are as wide as their labels, so none is shortened to an ellipsis.
#[test]
fn home_history_labels_fit_at_the_largest_text() {
    let temp = tempfile::tempdir().unwrap();
    let mut h = workspace_home(temp.path(), 18, 1.25);
    for _ in 0..4 {
        h.frame();
    }
    let theme = ThemeName::ChenGuang.theme().with_font_size(18).with_text_scale(1.25);
    let size = crate::ui_size::Sizer::from_theme(theme);
    let width = |label: &str| {
        let tree = h.context.accessibility();
        let bounds = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing {label}"));
        bounds.width() as f32
    };
    // CJK glyphs advance by one em.
    let title = size.font(16.);
    for label in ["最近文件", "最近工作区"] {
        let glyphs = label.chars().count() as f32;
        assert!(width(label) >= glyphs * title + size.icon(14.), "{label}: {}", width(label));
    }
    let tool = size.font(13.);
    for label in ["打开收藏夹", "打开暂存区"] {
        assert!(width(label) >= 3. * tool + size.icon(16.), "{label}: {}", width(label));
    }
}

/// The three Mermaid looks side by side, in a light and the dark theme.
#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_mermaid_looks() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let graph = "flowchart LR\n  A[收集想法] --> B[整理结构]\n  B --> C{需要图示?}\n  C -->|是| D[画出关系]\n  C -->|否| E[导出分享]\n  D --> E\n";
    let mut text = String::new();
    for (title, front) in [
        ("圆角（默认）", ""),
        ("经典", "---\nconfig:\n  look: classic\n---\n"),
        ("手绘", "---\nconfig:\n  look: handDrawn\n---\n"),
    ] {
        text.push_str(&format!("**{title}**\n\n```mermaid\n{front}{graph}```\n\n"));
    }
    let path = temp.path().join("mermaid-looks.md");
    fs::write(&path, text).unwrap();
    for theme in [ThemeName::ChenGuang, ThemeName::MoYe] {
        let mut h = harness(vec![path.clone()], theme, 13, (1100., 1500.));
        h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
        settle(&mut h, 2.5);
        save(&h, &out, &format!("mermaid-looks-{}.png", theme_id(theme)));
    }
}

fn label_bounds(h: &Harness, label: &str) -> Option<cpui::accesskit::Rect> {
    h.context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(label))
        .and_then(|(_, node)| node.bounds())
}

/// The fold's whole header toggles it, except its title, which a click edits in place.
#[test]
fn fold_header_toggles_beside_the_title_and_the_title_edits_in_place() {
    let temp = tempfile::tempdir().unwrap();
    let (_, path) = sections(temp.path())
        .into_iter()
        .find(|(name, _)| name == "05-section")
        .unwrap();
    let mut h = harness(vec![path], ThemeName::ChenGuang, 13, (1100., 900.));
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    settle(&mut h, 0.3);
    let chevron = label_bounds(&h, "展开内容").expect("a collapsed fold");
    let title = label_bounds(&h, "折叠块标题").expect("an editable title");
    assert!(title.width() < 260., "the title is as wide as its text: {title:?}");
    let y = ((chevron.y0 + chevron.y1) / 2.) as f32;
    h.click((title.x1 + 160.) as f32, y);
    settle(&mut h, 0.3);
    assert!(label_bounds(&h, "收起内容").is_some(), "clicking beside the title opens it");
    assert!(!h.app.active_tab().unwrap().dirty(), "expanding a fold is a reading action");
    let title = label_bounds(&h, "折叠块标题").unwrap();
    h.click(((title.x0 + title.x1) / 2.) as f32, y);
    settle(&mut h, 0.3);
    assert!(label_bounds(&h, "收起内容").is_some(), "clicking the title keeps it open");
    let tree = h.context.accessibility();
    let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
    assert_eq!(node.label(), Some("折叠块标题"));
}

#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_settings() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    for theme in [ThemeName::ChenGuang, ThemeName::MoYe] {
        let mut h = harness(vec![], theme, 13, (1100., 760.));
        settle(&mut h, 0.3);
        h.click_label("设置");
        settle(&mut h, 0.5);
        let id = theme_id(theme);
        save(&h, &out, &format!("settings-{id}-1-appearance.png"));
        if theme != ThemeName::ChenGuang {
            continue;
        }
        let pages = [
            ("排版与字体", "2-typography"),
            ("编辑器", "3-editor"),
            ("快捷键", "4-shortcuts"),
            ("文件与保存", "5-files"),
            ("关于", "6-about"),
        ];
        for (label, name) in pages {
            h.click_label(label);
            settle(&mut h, 0.5);
            save(&h, &out, &format!("settings-{id}-{name}.png"));
            if name == "5-files" {
                h.click_label("图片目录名称");
                settle(&mut h, 0.3);
                save(&h, &out, &format!("settings-{id}-5b-input-focus.png"));
                if let Some(bounds) = label_starting(&h, "暂存位置，") {
                    h.click(
                        ((bounds.x0 + bounds.x1) * 0.5) as f32,
                        ((bounds.y0 + bounds.y1) * 0.5) as f32,
                    );
                    settle(&mut h, 0.5);
                    save(&h, &out, &format!("settings-{id}-5c-staging-menu.png"));
                    h.key(cpui::Key::Escape);
                    settle(&mut h, 0.3);
                }
            }
        }
    }
}

fn label_starting(h: &Harness, prefix: &str) -> Option<cpui::accesskit::Rect> {
    h.context
        .accessibility()
        .nodes
        .iter()
        .find(|(_, node)| node.label().is_some_and(|label| label.starts_with(prefix)))
        .and_then(|(_, node)| node.bounds())
}

/// Every disclosure triangle on one page: a closed fold block, the outline's sections, a code
/// block's header and gutter, and the fold button beside a hovered heading.
#[test]
#[ignore = "writes review screenshots; run explicitly"]
fn ui_capture_triangles() {
    let Some(out) = capture_dir() else { return };
    fs::create_dir_all(&out).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let files = sections(temp.path());
    let pick = |prefix: &str| {
        let (_, path) = files.iter().find(|(name, _)| name.starts_with(prefix)).unwrap();
        let text = fs::read_to_string(path).unwrap();
        Document::open(Format::NoteBoard, &text).source().to_owned()
    };
    let first = pick("05-section");
    let mut body = first;
    for prefix in ["06-section", "10-section"] {
        let text = pick(prefix);
        body.push_str(&text[text.find("## ").unwrap()..]);
    }
    let path = temp.path().join("triangles.nb");
    let mut doc = Document::open(Format::NoteBoard, SHOWCASE);
    let all = doc.source().len();
    doc.replace(0..all, &body).unwrap();
    fs::write(&path, doc.try_serialize().unwrap()).unwrap();
    let mut h = harness(vec![path], ThemeName::ChenGuang, 13, (1180., 1500.));
    h.wait_until(|app| app.active_tab().is_some_and(|tab| tab.ready().is_some()));
    settle(&mut h, 2.0);
    if let Some(bounds) = label_starting(&h, "折叠章节") {
        h.context.input.pointer = Some((bounds.x1 as f32 + 40., ((bounds.y0 + bounds.y1) * 0.5) as f32));
        settle(&mut h, 0.6);
    }
    save(&h, &out, "triangles-chen-guang.png");
}
