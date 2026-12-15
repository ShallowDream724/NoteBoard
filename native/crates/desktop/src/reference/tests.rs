use super::*;
use crate::{
    palette::ThemeName,
    session::{SavedTab, View},
};
use cpui::{App, Context, Offscreen};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const WIDTH: f32 = 420.;
const HEIGHT: f32 = 450.;

struct Pane {
    tab: Tab,
    main: FilePreview,
    reference: ReferencePane,
}

impl Pane {
    fn open(path: &Path) -> Self {
        let tab = Tab::named(
            15,
            SavedTab {
                path: path.to_owned(),
                view: View::Source,
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            },
        );
        assert!(ReferencePane::supports(&tab));
        let mut reference = ReferencePane::default();
        reference.open(tab.id);
        Self {
            main: FilePreview::open(path).unwrap(),
            tab,
            reference,
        }
    }

    fn reference_status(&self) -> String {
        self.reference
            .media
            .as_ref()
            .map_or_else(String::new, FilePreview::status_text)
    }
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = ThemeName::ChenGuang.palette();
        ui.row().gap(0.).children(|ui| {
            ui.key("left", |ui| {
                ui.column().w(WIDTH).h(HEIGHT).children(|ui| {
                    self.main.ui_in(ui, WIDTH, HEIGHT);
                });
            });
            self.reference.ui(ui, &self.tab, WIDTH, HEIGHT, palette);
        });
    }
}

fn frame_until(
    app: &mut Pane,
    ctx: &mut Context,
    screen: &mut Offscreen,
    predicate: impl Fn(&Pane) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !predicate(app) {
        assert!(
            Instant::now() < deadline,
            "left={} right={}",
            app.main.status_text(),
            app.reference_status()
        );
        ctx.frame(screen, app);
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn image_zoom_is_local_to_the_right_pane_and_restores_after_close() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("原图副本.png");
    image::RgbaImage::from_fn(960, 720, |x, y| {
        image::Rgba([(x % 255) as u8, (y % 255) as u8, 160, 255])
    })
    .save(&path)
    .unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut app = Pane::open(&path);
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut screen = Offscreen::new(WIDTH * 2., HEIGHT, 1.).unwrap();
    frame_until(&mut app, &mut ctx, &mut screen, |app| {
        app.main.status_text().contains("960 × 720") && app.reference_status().contains("960 × 720")
    });
    let left = app.main.status_text();
    let right = app.reference_status();
    ctx.input.pointer = Some((WIDTH + 160., 200.));
    ctx.input.command = true;
    ctx.input.scroll = -150.;
    ctx.frame(&mut screen, &mut app);
    ctx.frame(&mut screen, &mut app);
    assert_eq!(app.main.status_text(), left);
    let zoomed = app.reference_status();
    assert_ne!(zoomed, right);
    app.reference.close();
    assert_eq!(app.reference.active(), None);
    app.reference.open(app.tab.id);
    frame_until(&mut app, &mut ctx, &mut screen, |app| {
        app.reference_status() == zoomed
    });
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn pdf_scroll_does_not_move_the_left_reader_and_reopens_on_the_same_page() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("讲义副本.pdf");
    write_pdf(&path, 8);
    let mut app = Pane::open(&path);
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut screen = Offscreen::new(WIDTH * 2., HEIGHT, 1.).unwrap();
    frame_until(&mut app, &mut ctx, &mut screen, |app| {
        app.main.status_text().starts_with("1 / 8") && app.reference_status().starts_with("1 / 8")
    });
    ctx.input.pointer = Some((WIDTH + 130., 200.));
    ctx.input.scroll = 1550.;
    ctx.frame(&mut screen, &mut app);
    let right = app.reference_status();
    assert!(right.contains("/ 8"));
    assert!(!right.starts_with("1 / 8"), "{right}");
    assert!(app.main.status_text().starts_with("1 / 8"));
    app.reference.close();
    app.reference.open(app.tab.id);
    frame_until(&mut app, &mut ctx, &mut screen, |app| {
        app.reference_status() == right
    });
    assert!(app.main.status_text().starts_with("1 / 8"));
}

#[cfg(windows)]
#[test]
fn desktop_can_save_a_note_while_a_pdf_is_pinned() {
    use crate::app::Desktop;
    use cpui::Shortcut;

    struct Workspace {
        desktop: Desktop,
        open: Option<(TabId, TabId)>,
    }

    impl App for Workspace {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some((note, pdf)) = self.open.take() {
                self.desktop.activate(note, ui);
                self.desktop.set_view(View::Source);
                self.desktop.open_reference(pdf, ui);
            }
            self.desktop.ui(ui);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let note_path = dir.path().join("课件笔记.md");
    let pdf_path = dir.path().join("课件副本.pdf");
    let note = "# 课件笔记\n\n正文\n";
    std::fs::write(&note_path, note).unwrap();
    write_pdf(&pdf_path, 4);
    let original_pdf = std::fs::read(&pdf_path).unwrap();
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut screen = Offscreen::new(1240., 780., 1.).unwrap();
    let mut app = Workspace {
        desktop: Desktop::new(vec![pdf_path.clone(), note_path.clone()], false),
        open: None,
    };
    ctx.frame(&mut screen, &mut app);
    let named = |filename: &str| {
        app.desktop
            .tabs
            .iter()
            .find(|tab| tab.title == filename)
            .unwrap()
            .id
    };
    let note_id = named("课件笔记.md");
    let pdf_id = named("课件副本.pdf");
    app.open = Some((note_id, pdf_id));
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        ctx.frame(&mut screen, &mut app);
        if app.desktop.active_tab().is_some_and(|tab| {
            tab.id == note_id && tab.view == View::Source && tab.ready().is_some()
        }) && app
            .desktop
            .reference
            .media
            .as_ref()
            .is_some_and(|media| media.status_text().starts_with("1 / 4"))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "note or reference PDF did not load"
        );
        std::thread::sleep(Duration::from_millis(4));
    }
    // Loading the source-first tab may finish before or after the view switch.
    // Place the caret after the heading marker through the editor in either case.
    ctx.input.keys.push(cpui::Key::Home);
    ctx.frame(&mut screen, &mut app);
    for _ in 0..2 {
        ctx.input.keys.push(cpui::Key::Right);
        ctx.frame(&mut screen, &mut app);
    }
    ctx.input.text.push_str("课堂 ");
    ctx.frame(&mut screen, &mut app);
    assert!(app.desktop.active_tab().unwrap().dirty());
    ctx.input.shortcuts.push(Shortcut::command('s'));
    ctx.frame(&mut screen, &mut app);
    while app.desktop.active_tab().unwrap().dirty() {
        assert!(Instant::now() < deadline, "left editor did not save");
        ctx.frame(&mut screen, &mut app);
        std::thread::sleep(Duration::from_millis(4));
    }
    assert_eq!(
        std::fs::read_to_string(note_path).unwrap(),
        "# 课堂 课件笔记\n\n正文\n"
    );
    assert_eq!(app.desktop.reference.active(), Some(pdf_id));
    assert_eq!(std::fs::read(pdf_path).unwrap(), original_pdf);
}

#[test]
fn reference_note_opens_its_images_and_routes_local_links() {
    use crate::app::Desktop;

    struct Workspace {
        desktop: Desktop,
        pin: Option<TabId>,
    }

    impl App for Workspace {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(id) = self.pin.take() {
                self.desktop.open_reference(id, ui);
            }
            self.desktop.ui(ui);
        }
    }

    fn position(ctx: &Context, label: &str) -> Option<(f32, f32)> {
        let bounds = ctx
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label) || node.value() == Some(label))?
            .1
            .bounds()?;
        Some((
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        ))
    }

    fn click(ctx: &mut Context, target: &mut Offscreen, app: &mut Workspace, label: &str) {
        ctx.input.pointer = Some(position(ctx, label).unwrap());
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(target, app);
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(target, app);
        ctx.frame(target, app);
    }

    let dir = tempfile::tempdir().unwrap();
    let reference = dir.path().join("reference.md");
    let primary = dir.path().join("primary.txt");
    let folder = dir.path().join("nested");
    let linked = folder.join("linked.txt");
    std::fs::create_dir(&folder).unwrap();
    image::RgbaImage::from_pixel(80, 40, image::Rgba([225, 140, 70, 255]))
        .save(folder.join("reference.png"))
        .unwrap();
    let markdown = format!(
        "![Reference image](nested/reference.png)\n\n[Local file](nested/linked.txt)\n\n[Jump](#destination)\n\n{}# Destination\n",
        "A paragraph preceding the destination.\n\n".repeat(80)
    );
    std::fs::write(&reference, &markdown).unwrap();
    std::fs::write(&primary, "Unrelated primary document").unwrap();
    std::fs::write(&linked, "Local file contents").unwrap();

    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(1240., 780., 1.).unwrap();
    let mut app = Workspace {
        desktop: Desktop::new(vec![reference.clone(), primary], false),
        pin: None,
    };
    ctx.frame(&mut target, &mut app);
    let id = app
        .desktop
        .tabs
        .iter()
        .find(|tab| tab.path.as_ref() == Some(&reference))
        .unwrap()
        .id;
    app.pin = Some(id);
    let deadline = Instant::now() + Duration::from_secs(15);
    while !ctx.accessibility().nodes.iter().any(|(_, node)| {
        node.role() == cpui::accesskit::Role::Image && node.label() == Some("Reference image")
    }) {
        assert!(Instant::now() < deadline, "reference note did not render");
        ctx.frame(&mut target, &mut app);
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(app.desktop.active_tab().unwrap().title, "primary.txt");
    assert!(position(&ctx, "Destination").is_none());
    click(&mut ctx, &mut target, &mut app, "Reference image");
    assert!(position(&ctx, "图片预览区域").is_some());
    assert!(position(&ctx, "编辑图片").is_none(), "reference pane stays read-only");
    click(&mut ctx, &mut target, &mut app, "关闭预览");
    assert_eq!(app.desktop.active_tab().unwrap().title, "primary.txt");

    for label in ["Local file", "Jump"] {
        click(&mut ctx, &mut target, &mut app, label);
        assert_eq!(
            app.desktop.active_tab().unwrap().path.as_ref(),
            Some(&linked)
        );
        assert_eq!(app.desktop.reference.active(), Some(id));
    }
    assert!(position(&ctx, "Destination").is_some());
    assert_eq!(std::fs::read_to_string(reference).unwrap(), markdown);
}

#[cfg(windows)]
fn write_pdf(path: &Path, pages: usize) {
    use std::fmt::Write;
    let mut contents = String::from("%PDF-1.4\n");
    let kids = (3..3 + pages)
        .map(|page| format!("{page} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut offsets = Vec::new();
    let mut object = |body: &str| {
        offsets.push(contents.len());
        writeln!(contents, "{} 0 obj\n{body}\nendobj", offsets.len()).unwrap();
    };
    object("<< /Type /Catalog /Pages 2 0 R >>");
    object(&format!("<< /Type /Pages /Count {pages} /Kids [{kids}] >>"));
    for _ in 0..pages {
        object("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 700] /Resources << >> >>");
    }
    let xref = contents.len();
    let size = offsets.len() + 1;
    writeln!(contents, "xref\n0 {size}\n0000000000 65535 f ").unwrap();
    for offset in offsets {
        writeln!(contents, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        contents,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    std::fs::write(path, contents).unwrap();
}
