//! Selecting and copying labels, and double-click word selection in inputs.

use cpui::{App, Context, Key, Offscreen, Rect, Style, Theme, Ui};

struct Page {
    name: String,
    input: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(360)).children(|ui| {
            ui.text("hello world 你好").selectable();
            ui.text("不可选中的文字");
            self.input = ui.text_input(&mut self.name).response().rect();
        });
    }
}

struct Driver {
    r: Offscreen,
    ctx: Context,
    app: Page,
}

impl Driver {
    fn new() -> Driver {
        let mut d = Driver {
            r: Offscreen::new(400.0, 300.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app: Page {
                name: "alpha beta".into(),
                input: Rect::new(0.0, 0.0, 0.0, 0.0),
            },
        };
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.r, &mut self.app);
    }

    fn press(&mut self, at: (f32, f32)) {
        self.ctx.input.pointer = Some(at);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frame();
    }

    fn release(&mut self) {
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frame();
    }

    fn copied(&mut self) -> Option<String> {
        self.ctx.input.keys.push(Key::Copy);
        self.ctx.frame(&mut self.r, &mut self.app).clipboard
    }
}

#[test]
fn dragging_across_a_selectable_label_selects_its_text() {
    let mut d = Driver::new();
    d.press((20.0, 28.0));
    d.ctx.input.pointer = Some((370.0, 28.0));
    d.frame();
    d.release();
    assert_eq!(d.copied().as_deref(), Some("hello world 你好"));
    d.press((200.0, 250.0));
    d.release();
    assert_eq!(d.copied(), None);
}

#[test]
fn double_click_selects_a_word_and_triple_click_everything() {
    let mut d = Driver::new();
    for _ in 0..2 {
        d.press((30.0, 28.0));
        d.release();
    }
    assert_eq!(d.copied().as_deref(), Some("hello"));
    d.press((30.0, 28.0));
    d.release();
    assert_eq!(d.copied().as_deref(), Some("hello world 你好"));
}

#[test]
fn plain_labels_are_not_selectable() {
    let mut d = Driver::new();
    d.press((20.0, 55.0));
    d.ctx.input.pointer = Some((200.0, 55.0));
    d.frame();
    d.release();
    assert_eq!(d.copied(), None);
}

#[test]
fn double_click_in_a_text_input_keeps_the_whole_word() {
    let mut d = Driver::new();
    let at = (d.app.input.x + 16.0, d.app.input.y + d.app.input.h / 2.0);
    for _ in 0..2 {
        d.press(at);
        d.release();
    }
    assert_eq!(d.copied().as_deref(), Some("alpha"));
}
