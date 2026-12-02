use cpui_render::Rect;

use crate::app::App;
use crate::context::Context;
use crate::input::Key;
use crate::offscreen::Offscreen;
use crate::theme::Theme;
use crate::ui::{Response, Ui};

const TEXT: &str = "hello brave new world";

#[derive(Default)]
struct Page {
    value: String,
    label: Rect,
    input: Rect,
    menu_opened: bool,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, row): ((), Response) = ui.column().p(40).gap(40).children_with_response(|ui| {
            self.label = ui.text(TEXT).selectable().response().rect();
            self.input = ui.text_input(&mut self.value).w(300).response().rect();
        });
        self.menu_opened |=
            ui.context_menu(&row).children(|ui| ui.menu_item("Menu").clicked()).is_some();
    }
}

struct Driver {
    target: Offscreen,
    ctx: Context,
    app: Page,
    clipboard: Option<String>,
}

impl Driver {
    fn new() -> Driver {
        let mut d = Driver {
            target: Offscreen::new(500.0, 300.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app: Page {
                value: TEXT.to_owned(),
                ..Page::default()
            },
            clipboard: None,
        };
        d.frames();
        d
    }

    fn frames(&mut self) {
        for _ in 0..2 {
            let output = self.ctx.frame(&mut self.target, &mut self.app);
            self.clipboard = output.clipboard.or(self.clipboard.take());
        }
    }

    fn long_press(&mut self, at: (f32, f32)) {
        let input = &mut self.ctx.input;
        (input.touch, input.pointer, input.pressed, input.down) = (true, Some(at), true, true);
        self.frames();
        (self.ctx.input.secondary, self.ctx.input.cancel) = (true, true);
        self.frames();
    }

    /// A lift after a long press or drag is not a click.
    fn lift(&mut self, cancel: bool) {
        let input = &mut self.ctx.input;
        (input.released, input.down, input.cancel) = (true, false, cancel);
        self.frames();
    }

    fn tap(&mut self, at: (f32, f32)) {
        let input = &mut self.ctx.input;
        (input.touch, input.pointer, input.pressed, input.down) = (true, Some(at), true, true);
        self.frames();
        self.lift(false);
    }

    fn menu_button(&self, label: &str) -> (f32, f32) {
        let nodes = self.ctx.accessibility().nodes;
        let (_, node) = nodes
            .into_iter()
            .find(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some(label))
            .unwrap_or_else(|| panic!("no \"{label}\" in the edit menu"));
        let b = node.bounds().unwrap();
        (((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }

    fn selected(&self) -> std::ops::Range<usize> {
        self.ctx.text_selection.map_or(0..0, |(_, c)| c.selection())
    }
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn a_long_press_on_text_selects_the_word_without_the_context_menu() {
    let mut d = Driver::new();
    let label = d.app.label;
    d.long_press((label.x + 4.0, label.y + label.h / 2.0));
    assert_eq!(d.selected(), 0..5);
    assert!(
        !d.app.menu_opened,
        "a long press on text selects a word, not the context menu"
    );
    let touch = &d.ctx.touch;
    assert!(touch.owner.is_some() && touch.handles.iter().all(Option::is_some));
    assert!(
        touch.menu.is_empty(),
        "no edit menu while the finger is down"
    );

    d.lift(true);
    assert!(!d.ctx.touch.menu.is_empty());
    d.tap(d.menu_button("Copy"));
    assert_eq!(d.clipboard.as_deref(), Some("hello"));
    assert!(
        d.ctx.touch.owner.is_none(),
        "copy hides the handles and the menu"
    );
    assert_eq!(d.selected(), 0..5, "the selection is kept");
}

#[test]
fn dragging_the_end_handle_extends_the_selection() {
    let mut d = Driver::new();
    let label = d.app.label;
    d.long_press((label.x + 4.0, label.y + label.h / 2.0));
    d.lift(true);
    let handle = d.ctx.touch.handles[1].unwrap();
    let at = center(d.ctx.full_rect_of(handle).unwrap());
    let input = &mut d.ctx.input;
    (input.pointer, input.pressed, input.down) = (Some(at), true, true);
    d.frames();
    d.ctx.input.pointer = Some((label.right() - 1.0, at.1));
    d.frames();
    assert_eq!(d.selected(), 0..TEXT.len());
    d.lift(true);
    assert_eq!(d.selected(), 0..TEXT.len());
    assert!(
        d.ctx.touch.owner.is_some(),
        "still in touch selection after dragging a handle"
    );
}

#[test]
fn the_text_input_menu_selects_all_and_cuts() {
    let mut d = Driver::new();
    let input = d.app.input;
    d.long_press((input.x + 14.0, input.y + input.h / 2.0));
    d.lift(true);
    let touch = &d.ctx.touch;
    assert!(touch.editable && touch.owner.is_some());
    d.tap(d.menu_button("Select All"));
    assert!(
        d.ctx.touch.owner.is_some(),
        "the menu stays after select all"
    );
    d.tap(d.menu_button("Cut"));
    assert_eq!(d.app.value, "");
    assert_eq!(d.clipboard.as_deref(), Some(TEXT));
}

#[test]
fn a_mouse_press_leaves_touch_selection() {
    let mut d = Driver::new();
    let label = d.app.label;
    d.long_press((label.x + 4.0, label.y + label.h / 2.0));
    d.lift(true);
    let input = &mut d.ctx.input;
    (input.touch, input.pointer, input.pressed, input.down) = (false, Some((5.0, 5.0)), true, true);
    d.frames();
    assert!(d.ctx.touch.owner.is_none());
    assert!(d.ctx.touch.handles.iter().all(Option::is_none));
}

#[test]
fn a_long_press_in_an_empty_input_offers_paste_at_the_caret() {
    let mut d = Driver::new();
    d.app.value.clear();
    d.frames();
    let input = d.app.input;
    d.long_press((input.x + 14.0, input.y + input.h / 2.0));
    d.lift(true);
    let touch = &d.ctx.touch;
    assert!(touch.collapsed && touch.owner.is_some());
    assert!(
        touch.handles.iter().all(Option::is_none),
        "no handles with only a caret"
    );
    d.menu_button("Select All");
    d.tap(d.menu_button("Paste"));
    assert!(d.ctx.touch.owner.is_none(), "paste hides the menu");
    d.app.value.clear();
    d.long_press((input.x + 14.0, input.y + input.h / 2.0));
    d.lift(true);
    // Typing dismisses the menu.
    d.ctx.input.text.push('x');
    d.frames();
    assert!(d.ctx.touch.owner.is_none());
    assert_eq!(d.app.value, "x");
}

#[test]
fn the_caret_handle_stays_with_the_caret_where_directions_meet() {
    // In a right-to-left paragraph ending in Latin, the left of `a` is drawn against `a`, not
    // where the same index would be drawn against the space before it.
    let mut d = Driver::new();
    d.app.value = "אבגד abc".to_owned();
    d.frames();
    let input = d.app.input;
    d.long_press((input.x + 14.0, input.y + input.h / 2.0));
    d.lift(true);
    d.ctx.input.keys.push(Key::SelectAll);
    d.frames();
    // From the end, after `c`, across `c`, `b` and `a`.
    d.ctx.input.shift = true;
    for _ in 0..3 {
        d.ctx.input.keys.push(Key::Left);
        d.frames();
    }
    let caret = d.ctx.frame(&mut d.target, &mut d.app).ime_area.unwrap();
    let [Some(_), Some((x, ..))] = d.ctx.touch.ends else {
        panic!("both handles of a selection");
    };
    assert!(
        (x - caret.x).abs() < 0.5,
        "handle at {x}, caret at {}",
        caret.x
    );
}
