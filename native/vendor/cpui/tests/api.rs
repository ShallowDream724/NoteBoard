//! API ergonomics: stable ids, keys, canvas recording and widget sizes.

use cpui::{Align, App, Color, Context, Font, Offscreen, Rect, Sizing, Style, Theme, Ui};

fn renderer() -> Offscreen {
    Offscreen::new(600.0, 400.0, 1.0).unwrap()
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(ctx: &mut Context, r: &mut Offscreen, app: &mut impl App, at: (f32, f32)) {
    ctx.input.pointer = Some(at);
    ctx.input.pressed = true;
    ctx.frame(r, app);
    ctx.input.released = true;
    ctx.frame(r, app);
}

#[derive(Default)]
struct Hint {
    show_hint: bool,
    name: String,
    input: Rect,
}

impl App for Hint {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.show_hint {
            ui.text("提示：名字不能为空");
        }
        self.input = ui.text_input(&mut self.name).placeholder("名字").response().rect();
        ui.text("在输入框后面的文字");
    }
}

#[test]
fn conditional_label_does_not_move_focus_off_the_input() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Hint::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.input);
    click(&mut ctx, &mut r, &mut app, at);
    ctx.input.text.push('张');
    ctx.frame(&mut r, &mut app);

    // Ids counted per kind survive the extra text.
    app.show_hint = true;
    ctx.input.text.push('三');
    let out = ctx.frame(&mut r, &mut app);
    assert!(out.ime);
    assert_eq!(app.name, "张三");
}

struct Todos {
    items: Vec<(u32, String)>,
    inputs: Vec<(u32, Rect)>,
}

impl App for Todos {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.inputs.clear();
        for (key, text) in &mut self.items {
            let rect = ui.key(*key, |ui| {
                ui.text_input(text).placeholder("待办").response().rect()
            });
            self.inputs.push((*key, rect));
        }
    }
}

#[test]
fn keyed_items_keep_focus_when_reordered() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Todos {
        items: vec![(1, "买菜".into()), (2, "写代码".into())],
        inputs: Vec::new(),
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let second = app.inputs.iter().find(|(k, _)| *k == 2).unwrap().1;
    click(&mut ctx, &mut r, &mut app, center(second));

    // Focus follows the keyed item.
    app.items.swap(0, 1);
    ctx.input.text.push('！');
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.items[0], (2, "写代码！".into()));
    assert_eq!(app.items[1], (1, "买菜".into()));
}

struct Chart {
    value: f32,
    sizes: Vec<(f32, f32)>,
}

impl App for Chart {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w_fill()).children(|ui| {
            let value = self.value;
            let sizes = &mut self.sizes;
            ui.canvas(Sizing::FILL, 100).paint(|p| {
                sizes.push(p.size());
                let (w, h) = p.size();
                p.rect(Rect::new(0.0, 0.0, w, h), Color::hex(0x101418));
                p.rect(Rect::new(0.0, 0.0, w * value, h), Color::hex(0x00ff00));
                p.text(
                    Font::ui(14.0),
                    (4.0, 4.0),
                    format_args!("{:.0}%", value * 100.0),
                    Color::hex(0xffffff),
                );
                p.opaque();
            });
        });
    }
}

#[test]
fn canvas_records_draws_and_skips_unchanged_frames() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Chart {
        value: 0.5,
        sizes: Vec::new(),
    };

    // The first presented frame already uses real sizes.
    let first = ctx.frame(&mut r, &mut app);
    assert!(!first.repaint);
    assert_eq!(app.sizes, vec![(0.0, 0.0), (560.0, 100.0)]);

    let image = r.snapshot();
    let px = |x: u32, y: u32| image.pixels[(y * image.width + x) as usize] & 0x00ff_ffff;
    assert_eq!(px(150, 100), 0x00ff00);
    assert_eq!(px(450, 100), 0x101418);

    assert_eq!(ctx.frame(&mut r, &mut app).damaged, 0.0);
    app.value = 0.8;
    let changed = ctx.frame(&mut r, &mut app);
    assert!(
        changed.damaged > 0.0 && changed.damaged < 600.0 * 400.0 * 0.4,
        "{}",
        changed.damaged
    );
    let image = r.snapshot();
    assert_eq!(
        image.pixels[(100 * image.width + 450) as usize] & 0x00ff_ffff,
        0x00ff00
    );
}

#[derive(Default)]
struct Wide {
    button: Rect,
}

impl App for Wide {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().w(300).p(10)).children(|ui| {
            self.button = ui.button("占满宽度").w_fill().response().rect();
        });
    }
}

#[test]
fn button_builder_sets_width() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Wide::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.button.w, 280.0);
}

struct Paragraph {
    wrap: bool,
    after: Rect,
}

impl App for Paragraph {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().w(200).gap(4)).children(|ui| {
            let text =
                "CPU 渲染的立即模式 UI 框架：不创建 GPU 上下文，常驻内存更少，中文排版一流。";
            if self.wrap {
                ui.text(text);
            } else {
                ui.text(text).truncate();
            }
            self.after = ui.button("之后").response().rect();
        });
    }
}

#[test]
fn long_labels_wrap_to_their_container() {
    let mut y = [0.0; 2];
    for (k, wrap) in [false, true].into_iter().enumerate() {
        let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
        let mut app = Paragraph {
            wrap,
            after: Rect::new(0.0, 0.0, 0.0, 0.0),
        };
        ctx.frame(&mut r, &mut app);
        ctx.frame(&mut r, &mut app);
        y[k] = app.after.y;
    }
    // Wraps to at least three lines.
    let line = Theme::light().font_size * 1.5;
    assert!(
        y[1] >= y[0] + 2.0 * line,
        "before wrapping {}, after wrapping {}",
        y[0],
        y[1]
    );
}

struct LongRow {
    button: Rect,
}

impl App for LongRow {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let text = "第 1 行：CPU 合成，只画看得见的部分，其余的一概不画";
        ui.list(1).row_height(30.0).style(Style::column().w(200).h(120)).show(|ui, _| {
            ui.text(text);
            self.button = ui.button("选中").response().rect();
        });
    }
}

#[test]
fn list_rows_keep_text_on_one_line_with_an_ellipsis() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = LongRow {
        button: Rect::new(0.0, 0.0, 0.0, 0.0),
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert!(
        app.button.x + app.button.w <= 200.5,
        "button pushed out of the row: {:?}",
        app.button
    );
    let image = r.snapshot();
    let px = |x: usize, y: usize| image.pixels[y * image.width as usize + x];
    let background = px(590, 390);
    let spilled = (32..120).any(|y| (0..200).any(|x| px(x, y) != background));
    assert!(!spilled, "text spilled out of the fixed-height row");
    let text_right = app.button.x as usize;
    let ends_near_button =
        (0..30).any(|y| (text_right - 20..text_right).any(|x| px(x, y) != background));
    assert!(
        ends_near_button,
        "truncated text should reach the button (ellipsis)"
    );
}

struct Aligned(Align);

impl App for Aligned {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().w(200)).children(|ui| {
            ui.text("对齐的段落会按行对齐：最后一行比较短。").text_align(self.0);
        });
    }
}

#[test]
fn wrapped_lines_follow_the_text_alignment() {
    // The leftmost inked x of the last line.
    let last_line_start = |align: Align| {
        let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
        let mut app = Aligned(align);
        ctx.frame(&mut r, &mut app);
        let image = r.snapshot();
        let (w, bg) = (image.width as usize, image.pixels[0]);
        let inked = |y: usize| (0..w).find(|&x| image.pixels[y * w + x] != bg);
        let last = (0..image.height as usize).rev().find(|&y| inked(y).is_some());
        inked(last.unwrap()).unwrap()
    };
    let (start, center, end) = (
        last_line_start(Align::Start),
        last_line_start(Align::Center),
        last_line_start(Align::End),
    );
    assert!(start < center && center < end, "{start} {center} {end}");
}
