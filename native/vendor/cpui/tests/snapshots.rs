//! Draws example screens to PNGs in `target/tmp/cpui-snapshots/` for visual checks:
//! `cargo test -p cpui --test snapshots -- --ignored`.

use std::path::PathBuf;

#[path = "../examples/common/catalog.rs"]
mod catalog;
#[path = "../examples/common/gallery.rs"]
mod gallery;
#[path = "../../../assets/fonts.rs"]
mod web_fonts;

use cpui::{
    App, Color, Context, CustomOptions, Edges, Frame, Offscreen, Rect, Sizing, Style, Theme, Ui,
};

#[derive(Default)]
struct Hello {
    count: u32,
    agree: bool,
    name: String,
    input: Rect,
}

impl App for Hello {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let muted = ui.theme().muted_foreground;
        ui.container(Style::column().p(24.0).gap(14.0).w_fill()).children(|ui| {
            ui.heading("你好，CPUI");
            ui.text("CPU 渲染的立即模式 UI 框架：不创建 GPU 上下文，常驻内存更少。")
                .text_color(muted);
            ui.row().gap(8).children(|ui| {
                if ui.button(format_args!("点击 {}", self.count)).clicked() {
                    self.count += 1;
                }
                ui.checkbox(&mut self.agree, "我已了解");
            });
            ui.container(Style::row().gap(8.0).w(420.0)).children(|ui| {
                let input = ui.text_input(&mut self.name);
                self.input = input.placeholder("输入文字，支持中文输入法").response().rect();
                ui.button("发送");
            });
            ui.text(format_args!("内容：{}", self.name)).text_color(muted);
        });
        let theme = ui.theme();
        let stripe = theme.background.mix(theme.foreground, 0.04);
        ui.list(1000).row_height(26.0).style(Style::column().fill()).show(|ui, i| {
            let bg = if i % 2 == 1 { stripe } else { theme.background };
            let row = Style::row().fill().padding(Edges::xy(24.0, 0.0)).gap(12.0).bg(bg);
            ui.container(row).children(|ui| {
                let number = Style::row().w(36.0).justify_end().items_center();
                ui.container(number).children(|ui| {
                    ui.text(format_args!("{}", i + 1)).text_color(muted);
                });
                ui.text(format_args!("第 {} 行：只画看得见的部分", i + 1));
            });
        });
        ui.custom(
            0,
            Sizing::Grow(1.0),
            Sizing::Fixed(60.0),
            CustomOptions::new().opaque(),
        );
    }

    fn paint(&mut self, _key: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, Color::hex(0x101418));
        for i in 0..24 {
            let h = (10 + (i * 7) % 40) as f32;
            let bar = Rect::new(
                rect.x + 24.0 + i as f32 * 14.0,
                rect.y + rect.h - h - 8.0,
                10.0,
                h,
            );
            frame.rounded(bar, 2.0, Color::hex(0x3574f0));
        }
    }
}

fn save(renderer: &Offscreen, name: &str) -> PathBuf {
    let image = renderer.snapshot();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cpui-snapshots");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut rgba = Vec::with_capacity(image.pixels.len() * 4);
    for &p in &image.pixels {
        rgba.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, 0xff]);
    }
    let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let mut encoder = png::Encoder::new(file, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    path
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_snapshots() {
    for (theme, name) in [
        (Theme::light(), "hello-light.png"),
        (Theme::dark(), "hello-dark.png"),
    ] {
        let mut renderer = Offscreen::new(640.0, 480.0, 2.0).unwrap();
        let mut ctx = Context::new(theme);
        let mut app = Hello {
            name: "中文输入".into(),
            ..Hello::default()
        };
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        let at = (app.input.x + 40.0, app.input.y + 10.0);
        ctx.input.pointer = Some(at);
        ctx.input.pressed = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.input.preedit = "pin'yin".into();
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pointer = Some((300.0, 300.0));
        ctx.input.scroll = 130.0;
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_gallery() {
    for (theme, name) in [
        (Theme::light(), "gallery-light.png"),
        (Theme::dark(), "gallery-dark.png"),
    ] {
        let mut renderer = Offscreen::new(1040.0, 1500.0, 2.0).unwrap();
        let mut ctx = Context::new(Theme {
            motion: 0.0,
            ..theme
        });
        let mut app = gallery::Gallery {
            name: "Ada".into(),
            row: Some(2),
            sort: Some(cpui::Sort::descending(1)),
            folder: Some(2),
            wave_time: 0.6,
            ..gallery::Gallery::new()
        };
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        let at = (app.input.x + 30.0, app.input.y + 10.0);
        ctx.input.pointer = Some(at);
        ctx.input.pressed = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.input.pointer = Some((1030.0, 1490.0));
        ctx.frame(&mut renderer, &mut app);
        ctx.input.shift = true;
        ctx.input.keys.push(cpui::Key::Left);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.shift = false;
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
    // Phone width: one grid column, wrapped buttons.
    let mut renderer = Offscreen::new(390.0, 844.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = gallery::Gallery::new();
    ctx.frame(&mut renderer, &mut app);
    ctx.input.pointer = Some((200.0, 400.0));
    ctx.input.scroll = 5000.0;
    ctx.frame(&mut renderer, &mut app);
    ctx.frame(&mut renderer, &mut app);
    println!("{}", save(&renderer, "gallery-narrow.png").display());
}

/// The catalog, or one of its rows alone.
struct Rows {
    catalog: catalog::Catalog,
    alone: Option<catalog::Alone>,
}

impl App for Rows {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        match self.alone {
            Some(alone) => self.catalog.show_alone(ui, alone),
            None => self.catalog.ui(ui),
        }
    }

    fn paint(&mut self, tag: u32, frame: &mut Frame<'_>, rect: Rect) {
        self.catalog.paint(tag, frame, rect);
    }
}

/// Writes what the documentation site needs to know of each catalog row, as
/// `src/data/widgets.json` there: `cargo test -p cpui --test snapshots measure_site -- --ignored`.
/// The site is its own repository, expected beside this one as `cpui-frontend`; `CPUI_SITE`
/// names another place.
///
/// The site draws every row live, in a canvas. Each row is drawn alone here the same way, with
/// the same fonts and hinting, to learn how much room it takes: the page keeps that room before
/// the canvas has drawn, and places the row in it.
#[test]
#[ignore = "writes the site's list of widgets"]
fn measure_site() {
    const SCALE: f32 = 2.0;
    /// Margin the site keeps around a widget, in physical pixels.
    const MARGIN: usize = 32;
    /// Canvas for one row, and where the row's layout starts in it, in logical pixels.
    const SIZE: (f32, f32) = (480.0, 400.0);
    const ORIGIN: f32 = 40.0;
    let site = std::env::var_os("CPUI_SITE").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../cpui-frontend"),
        PathBuf::from,
    );
    assert!(
        site.join("src/data").is_dir(),
        "no site at {}: set CPUI_SITE",
        site.display()
    );
    // The site runs in a browser, whose type scale is 14 px; this host's may be smaller.
    let theme = Theme {
        motion: 0.0,
        ..Theme::light().with_font_size(14)
    };
    let renderer = Offscreen::with_fonts(SIZE.0, SIZE.1, SCALE, &web_fonts::set()).unwrap();
    let mut renderer = renderer.with_hinting(true);
    let mut app = Rows {
        catalog: catalog::Catalog::new(),
        alone: None,
    };
    // The whole catalog once, to learn what each row is.
    Context::new(theme).frame(&mut renderer, &mut app);
    let rows: Vec<_> = catalog::SHOWN.with_borrow(|shown| {
        let row = |row: &catalog::Shown| (row.group.clone(), row.api.clone(), row.what.clone());
        shown.iter().map(row).collect()
    });
    let mut manifest = String::from("[\n");
    let mut slugs = std::collections::BTreeMap::<String, u32>::new();
    for (index, (group, api, what)) in rows.iter().enumerate() {
        app.alone = Some(catalog::Alone {
            row: index,
            ink: Rect::new(0.0, 0.0, SIZE.0 - 2.0 * ORIGIN, 0.0),
            top: Some(ORIGIN),
        });
        // A new context: rows alone have the same ids, so one would inherit another's state.
        let mut ctx = Context::new(theme);
        renderer.invalidate();
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        // The bounding box of what differs from the background.
        let ink = |renderer: &Offscreen| {
            let image = renderer.snapshot();
            let (width, height) = (image.width as usize, image.height as usize);
            let background = image.pixels[0];
            let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
            for y in 0..height {
                for x in 0..width {
                    if image.pixels[y * width + x] != background {
                        (left, right) = (left.min(x), right.max(x + 1));
                        (top, bottom) = (top.min(y), bottom.max(y + 1));
                    }
                }
            }
            (left, top, right, bottom, width, height)
        };
        let (mut left, top, mut right, bottom, width, height) = ink(&renderer);
        // And under the pointer: a row's hover fill is wider than its title, and the page
        // centers what the widget can draw, not only what it draws at rest.
        if left < right {
            let at = (left as f32 / SCALE + 8.0, top as f32 / SCALE + 8.0);
            ctx.input.pointer = Some(at);
            ctx.frame(&mut renderer, &mut app);
            ctx.frame(&mut renderer, &mut app);
            if what == "Collapsible group" {
                for i in 0..3 {
                    let o = ctx.frame(&mut renderer, &mut app);
                    eprintln!(
                        "DBG frame {i} {:?} {:?}",
                        ink(&renderer),
                        (o.drawn, o.repaint)
                    );
                }
            }
            let (hover_left, hover_top, hover_right, hover_bottom, ..) = ink(&renderer);
            if api.contains("collapsible") {
                eprintln!(
                    "DBG {what}: {left} {top} {right} {bottom} -> {hover_left} {hover_top} {hover_right} {hover_bottom} at {at:?}"
                );
            }
            // Only a fill around what was drawn; a tooltip or popup beside it is not part of it.
            let around = (12.0 * SCALE) as usize;
            if hover_top + around >= top && hover_bottom <= bottom + around {
                (left, right) = (left.min(hover_left), right.max(hover_right));
            }
        }
        assert!(left < right, "{api} draws nothing");
        assert!(
            left > 0 && top > 0 && right < width && bottom < height,
            "{api} ({what}) is cut off"
        );
        let (w, h) = (right - left + 2 * MARGIN, bottom - top + 2 * MARGIN);
        let words = api.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let words: Vec<_> = words.filter(|w| !w.is_empty() && *w != "ui").collect();
        let mut slug = words.join("-").replace('_', "-");
        let count = slugs.entry(slug.clone()).or_default();
        *count += 1;
        if *count > 1 {
            slug = format!("{slug}-{count}");
        }
        // `x` and `y`: where the drawing starts, from where the row's layout starts.
        manifest += &format!(
            "  {{\"group\": {group:?}, \"api\": {api:?}, \"what\": {what:?}, \
             \"slug\": {slug:?}, \"width\": {}, \"height\": {}, \"x\": {}, \"y\": {}}},\n",
            w as f32 / SCALE,
            h as f32 / SCALE,
            left as f32 / SCALE - ORIGIN,
            top as f32 / SCALE - ORIGIN
        );
    }
    let manifest = manifest.trim_end_matches(",\n").to_owned() + "\n]\n";
    std::fs::write(site.join("src/data/widgets.json"), manifest).unwrap();
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_catalog() {
    for (theme, name) in [
        (Theme::light(), "catalog-light.png"),
        (Theme::dark(), "catalog-dark.png"),
    ] {
        let theme = Theme {
            motion: 0.0,
            ..theme
        };
        let mut height = 14000.0;
        for _ in 0..2 {
            let mut renderer = Offscreen::new(900.0, height, 2.0).unwrap();
            let mut ctx = Context::new(theme);
            let mut app = catalog::Catalog::new();
            ctx.frame(&mut renderer, &mut app);
            ctx.frame(&mut renderer, &mut app);
            let nodes = ctx.accessibility().nodes;
            let bottom = (nodes.iter())
                .filter_map(|(_, n)| n.bounds())
                .map(|b| b.y1)
                .filter(|&y| y < f64::from(height) - 1.0)
                .fold(0.0, f64::max);
            let content = (bottom as f32 + 24.0).ceil();
            if content >= height {
                println!("{}", save(&renderer, name).display());
                break;
            }
            height = content;
        }
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_popups() {
    for (theme, name) in [
        (Theme::light(), "popups-light.png"),
        (Theme::dark(), "popups-dark.png"),
    ] {
        let mut renderer = Offscreen::new(1040.0, 720.0, 2.0).unwrap();
        let mut ctx = Context::new(Theme {
            motion: 0.0,
            ..theme
        });
        let mut app = gallery::Gallery::default();
        let start = std::time::Instant::now();
        let mut ms = 0;
        let mut step = |r: &mut Offscreen, ctx: &mut Context, app: &mut gallery::Gallery, wait| {
            ms += wait;
            ctx.input.time = Some(start + std::time::Duration::from_millis(ms));
            ctx.frame(r, app);
        };
        step(&mut renderer, &mut ctx, &mut app, 16);
        step(&mut renderer, &mut ctx, &mut app, 16);
        // Opens the select, then hovers "More" for its tooltip.
        let at = (app.select.x + 10.0, app.select.y + 10.0);
        ctx.input.pointer = Some(at);
        ctx.input.pressed = true;
        step(&mut renderer, &mut ctx, &mut app, 16);
        ctx.input.released = true;
        step(&mut renderer, &mut ctx, &mut app, 16);
        let first = (app.select.x + 20.0, app.select.bottom() + 12.0);
        ctx.input.pointer = Some(first);
        step(&mut renderer, &mut ctx, &mut app, 16);
        step(&mut renderer, &mut ctx, &mut app, 16);
        println!("{}", save(&renderer, &format!("select-{name}")).display());

        ctx.input.keys.push(cpui::Key::Escape);
        step(&mut renderer, &mut ctx, &mut app, 16);
        ctx.input.pointer = Some((app.more.x + 10.0, app.more.y + 10.0));
        step(&mut renderer, &mut ctx, &mut app, 16);
        step(&mut renderer, &mut ctx, &mut app, 600);
        println!("{}", save(&renderer, &format!("tooltip-{name}")).display());

        app.dialog_open = true;
        step(&mut renderer, &mut ctx, &mut app, 16);
        step(&mut renderer, &mut ctx, &mut app, 16);
        println!("{}", save(&renderer, &format!("dialog-{name}")).display());
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_menu_bar() {
    for (theme, name) in [
        (Theme::light(), "menu-bar-light.png"),
        (Theme::dark(), "menu-bar-dark.png"),
    ] {
        let mut renderer = Offscreen::new(1040.0, 360.0, 2.0).unwrap();
        let mut ctx = Context::new(Theme {
            motion: 0.0,
            ..theme
        });
        ctx.set_locale(cpui::Locale::zh_cn());
        let mut app = gallery::Gallery::default();
        ctx.frame(&mut renderer, &mut app);
        let nodes = ctx.accessibility().nodes;
        let view = nodes
            .iter()
            .find(|(_, n)| n.role() == cpui::accesskit::Role::MenuItem && n.label() == Some("View"))
            .and_then(|(_, n)| n.bounds())
            .expect("the menu bar has \"View\"");
        let at = (
            ((view.x0 + view.x1) / 2.0) as f32,
            ((view.y0 + view.y1) / 2.0) as f32,
        );
        ctx.input.pointer = Some(at);
        ctx.input.pressed = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pointer = Some((at.0 + 10.0, at.1 + 36.0));
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_long_select() {
    struct Long {
        value: usize,
        options: Vec<(usize, String)>,
    }
    impl App for Long {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let options: Vec<(usize, &str)> =
                self.options.iter().map(|(v, s)| (*v, s.as_str())).collect();
            ui.column().p(16).w(240).children(|ui| {
                ui.select(&mut self.value, &options);
            });
        }
    }
    let mut renderer = Offscreen::new(320.0, 260.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut app = Long {
        value: 0,
        options: (0..40).map(|i| (i, format!("Option {i}"))).collect(),
    };
    ctx.frame(&mut renderer, &mut app);
    ctx.input.pointer = Some((60.0, 32.0));
    ctx.input.pressed = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.released = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.frame(&mut renderer, &mut app);
    println!("{}", save(&renderer, "select-long.png").display());
}

#[derive(Default)]
struct Feedback {
    shown: bool,
}

cpui::actions! {
    enum Command {
        Undo = "undo",
    }
}

impl App for Feedback {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.empty("还没有文件")
            .icon(cpui::IconName::Folder)
            .description("把文件拖到窗口上，或打开一个文件夹。")
            .children(|ui| {
                ui.button("打开文件夹").primary();
            });
        if !std::mem::replace(&mut self.shown, true) {
            ui.toast("已保存").success();
            ui.toast("已删除 3 个文件").action("撤销", Command::Undo);
            ui.toast("上传失败").description("检查网络连接后重试。").danger();
        }
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_feedback() {
    for (theme, size, name) in [
        (Theme::light(), (720.0, 480.0), "feedback-light.png"),
        (Theme::dark(), (720.0, 480.0), "feedback-dark.png"),
        (Theme::light(), (390.0, 640.0), "feedback-narrow.png"),
    ] {
        let mut renderer = Offscreen::new(size.0, size.1, 2.0).unwrap();
        let mut ctx = Context::new(theme);
        let mut app = Feedback::default();
        let mut time = std::time::Instant::now();
        for _ in 0..30 {
            ctx.input.time = Some(time);
            ctx.frame(&mut renderer, &mut app);
            time += std::time::Duration::from_millis(16);
        }
        println!("{}", save(&renderer, name).display());
    }
}

/// Catalog dialogs, checking panels do not clip the focus ring.
#[test]
#[ignore = "writes images for visual inspection"]
fn render_catalog_dialogs() {
    use cpui::accesskit::Role;
    for (button, name) in [
        ("Open dialog", "catalog-dialog.png"),
        ("Delete file…", "catalog-alert-dialog.png"),
    ] {
        let theme = Theme {
            motion: 0.0,
            ..Theme::light()
        };
        let mut renderer = Offscreen::new(900.0, 14000.0, 2.0).unwrap();
        let mut ctx = Context::new(theme);
        let mut app = catalog::Catalog::new();
        ctx.frame(&mut renderer, &mut app);
        let nodes = ctx.accessibility().nodes;
        let (_, node) = (nodes.iter())
            .find(|(_, n)| n.role() == Role::Button && n.label() == Some(button))
            .unwrap();
        let b = node.bounds().unwrap();
        ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        (ctx.input.pressed, ctx.input.down) = (true, true);
        ctx.frame(&mut renderer, &mut app);
        (ctx.input.released, ctx.input.down) = (true, false);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pointer = None;
        ctx.input.keys.push(cpui::Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(cpui::Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
}

/// Chinese typography, including punctuation squeezing and line-breaking rules.
struct Chinese {
    input: String,
}

impl App for Chinese {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().p(20).gap(14).w_fill().children(|ui| {
            ui.title("中文排版 Title");
            ui.heading("小节标题：粗体 Heading");
            ui.text("常规：永和九年，岁在癸丑，暮春之初，会于会稽山阴之兰亭。");
            ui.text("粗体：永和九年，岁在癸丑，暮春之初，会于会稽山阴之兰亭。")
                .font_bold();
            ui.text("中英混排：CPUI 是 CPU 渲染的 UI 框架，2026 年发布 v0.1.0，常驻内存约 28 MB。");
            ui.text("标点挤压：「引号」『书名』（括号）《书名号》，他说：「你好。」（完）");
            ui.column().w(300).children(|ui| {
                ui.text("折行与避头尾：这是一段比较长的中文文字，用来检查行首不出现逗号、句号，行尾不出现左括号（例如这里）和左引号「像这样」。");
            });
            ui.column().w(200).children(|ui| {
                ui.text("截短：一段很长很长很长很长的文件名.pdf").truncate();
            });
            ui.row().gap(8).children(|ui| {
                ui.button("确定").primary();
                ui.button("取消");
                ui.badge("新");
            });
            ui.column().w(320).children(|ui| {
                ui.text_input(&mut self.input);
            });
        });
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_chinese() {
    for (scale, theme, name) in [
        (2.0, Theme::light(), "chinese-2x.png"),
        (1.0, Theme::light(), "chinese-1x.png"),
        (2.0, Theme::dark(), "chinese-dark-2x.png"),
    ] {
        let mut renderer = Offscreen::new(720.0, 560.0, scale).unwrap();
        let mut ctx = Context::new(Theme {
            motion: 0.0,
            ..theme
        });
        let mut app = Chinese {
            input: "输入框：「中文」（标点）".into(),
        };
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
}

struct Folding;

impl App for Folding {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().p(16).gap(8).w(300).children(|ui| {
            ui.collapsible("高级选项").children(|ui| {
                ui.text("第一行内容");
                ui.text("第二行内容");
                ui.button("按钮");
            });
            ui.text("折叠下面的文字");
        });
    }
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_collapsing() {
    let mut renderer = Offscreen::new(320.0, 200.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Folding;
    let start = std::time::Instant::now();
    let mut frame = |ctx: &mut Context, ms: u64| {
        ctx.input.time = Some(start + std::time::Duration::from_millis(ms));
        ctx.frame(&mut renderer, &mut app);
    };
    frame(&mut ctx, 0);
    ctx.input.pointer = Some((60.0, 28.0));
    (ctx.input.pressed, ctx.input.down) = (true, true);
    frame(&mut ctx, 10);
    (ctx.input.released, ctx.input.down) = (true, false);
    for ms in [20, 40, 60] {
        frame(&mut ctx, ms);
    }
    println!("{}", save(&renderer, "collapsing-half.png").display());
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_pickers() {
    struct Pickers {
        city: usize,
        day: Option<cpui::Date>,
    }
    impl App for Pickers {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let cities: Vec<(usize, String)> =
                (0..30).map(|i| (i, format!("City {i:02}"))).collect();
            ui.row().p(16).gap(24).children(|ui| {
                ui.combobox(&mut self.city, &cities).w(200);
                ui.date_picker(&mut self.day);
            });
        }
    }
    for (theme, name, at, text) in [
        (Theme::light(), "combobox.png", (60.0, 32.0), "1"),
        (Theme::dark(), "date-picker.png", (300.0, 32.0), ""),
    ] {
        let mut renderer = Offscreen::new(520.0, 380.0, 2.0).unwrap();
        let mut ctx = Context::new(Theme {
            motion: 0.0,
            ..theme
        });
        let mut app = Pickers {
            city: 12,
            day: cpui::Date::new(2026, 3, 9),
        };
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pointer = Some(at);
        ctx.input.pressed = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.text.push_str(text);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(cpui::Key::Down);
        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        println!("{}", save(&renderer, name).display());
    }
}

/// Text the interface font lacks uses system fallback fonts (fontconfig on Linux).
#[test]
#[ignore = "writes images for visual inspection"]
fn render_scripts() {
    struct Scripts;
    impl App for Scripts {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(16).gap(8).children(|ui| {
                for (name, sample) in [
                    ("Latin", "The quick brown fox"),
                    ("中文", "敏捷的棕色狐狸"),
                    ("Thai", "สวัสดีชาวโลก ภาษาไทย"),
                    ("Devanagari", "नमस्ते दुनिया हिन्दी"),
                    ("Greek", "Γειά σου Κόσμε"),
                    ("Cyrillic", "Привет, мир"),
                    ("Symbols", "→ ✓ ★ ∑ ∞ ≠ ⌘"),
                ] {
                    ui.row().gap(12).children(|ui| {
                        ui.text(name).muted().w(96);
                        ui.text(sample);
                    });
                }
            });
        }
    }
    let mut renderer = Offscreen::new(420.0, 260.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut renderer, &mut Scripts);
    println!("{}", save(&renderer, "scripts.png").display());
}

#[test]
#[ignore = "writes images for visual inspection"]
fn render_latin() {
    struct Latin {
        input: String,
    }
    impl App for Latin {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(16).gap(6).w(560).children(|ui| {
                ui.title("AVATAR Type Wave To");
                ui.heading("office affiliate fluffy difficult");
                ui.text(
                    "The office filed five affidavits. Fluffy waffles, AVATAR, To Wa, Ty, LT, P.",
                );
                ui.text("中英混排：打开 File → Open（或按 ⌘O）。「引号」，句号。👍🏽 🇨🇳 Tofu");
                ui.text("fn main() -> Result<(), Error> { a != b && c >= d }").mono();
                ui.text("Total 1,117.71  11:17  7/11").text_sm();
                ui.text_input(&mut self.input);
            });
        }
    }
    let mut renderer = Offscreen::new(592.0, 250.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Latin {
        input: "Type AVATAR here".into(),
    };
    ctx.frame(&mut renderer, &mut app);
    println!("{}", save(&renderer, "latin.png").display());
}
