//! Keys handled by the focused widget or an open popup are not reported to the interface.

mod common;

use common::Driver;
use cpui::{App, Key, Rect, Style, Ui};

const WATCHED: [Key; 5] = [
    Key::Backspace,
    Key::Enter,
    Key::Escape,
    Key::Left,
    Key::Space,
];

#[derive(Default)]
struct Page {
    text: String,
    clicks: u32,
    dialog: bool,
    /// Keys seen before the widgets are declared.
    seen: Vec<Key>,
    input: Rect,
    button: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        for key in WATCHED {
            if ui.key_pressed(key) {
                self.seen.push(key);
            }
        }
        ui.container(Style::column().p(20).gap(10).w(300)).children(|ui| {
            self.input = ui.text_input(&mut self.text).placeholder("名字").response().rect();
            let button = ui.button("提交").response();
            self.button = button.rect();
            self.clicks += u32::from(button.clicked());
        });
        if self.dialog {
            ui.open_dialog("confirm");
        }
        ui.dialog("confirm").title("确认").children(|ui| {
            ui.text("内容");
        });
        self.dialog = ui.is_dialog_open("confirm");
    }
}

fn page() -> Driver<Page> {
    let app = Page {
        text: "张三".into(),
        ..Page::default()
    };
    Driver::new(app)
}

impl Driver<Page> {
    fn click_rect(&mut self, rect: Rect) {
        self.click_at((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
    }

    fn press(&mut self, key: Key) -> Vec<Key> {
        self.app.seen.clear();
        self.key(key);
        self.app.seen.clone()
    }
}

#[test]
fn keys_reach_the_interface_when_nothing_has_focus() {
    let mut d = page();
    assert_eq!(d.press(Key::Backspace), [Key::Backspace]);
    assert_eq!(d.press(Key::Enter), [Key::Enter]);
    assert_eq!(d.app.text, "张三");
}

#[test]
fn a_focused_text_input_keeps_its_editing_keys() {
    let mut d = page();
    d.click_rect(d.app.input);
    assert_eq!(d.press(Key::Backspace), []);
    assert_eq!(d.app.text, "张");
    assert_eq!(d.press(Key::Left), []);
    // Inputs ignore Escape.
    assert_eq!(d.press(Key::Escape), [Key::Escape]);
}

#[test]
fn a_focused_button_keeps_space_and_enter_only() {
    let mut d = page();
    d.click_rect(d.app.button);
    assert_eq!(d.app.clicks, 1);
    assert_eq!(d.press(Key::Enter), []);
    assert_eq!(d.press(Key::Space), []);
    assert_eq!(d.app.clicks, 3);
    assert_eq!(d.press(Key::Backspace), [Key::Backspace]);
}

#[test]
fn keys_are_reported_again_after_focus_moves_away() {
    let mut d = page();
    d.click_rect(d.app.input);
    assert_eq!(d.press(Key::Backspace), []);
    d.click_rect(d.app.button);
    assert_eq!(d.press(Key::Backspace), [Key::Backspace]);
    assert_eq!(d.app.text, "张");
}

#[test]
fn an_open_dialog_keeps_escape() {
    let mut d = page();
    d.app.dialog = true;
    d.frame();
    assert_eq!(d.press(Key::Escape), []);
    assert!(!d.app.dialog);
    d.frame();
    assert_eq!(d.press(Key::Escape), [Key::Escape]);
}
