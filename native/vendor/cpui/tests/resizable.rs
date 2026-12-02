//! Split panes.

mod common;

use common::{Driver, center};
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

struct Page {
    size: f32,
    vertical: bool,
    second: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let vertical = self.vertical;
        let panes = ui.resizable(&mut self.size).min(100).max(400);
        let panes = if vertical { panes.vertical() } else { panes };
        let rest = panes.first(|ui| {
            ui.button("左");
        });
        // Declared in turn, so both can borrow the app's state.
        self.second += rest.second(|ui| {
            ui.button("右");
            1
        });
    }
}

fn page(vertical: bool) -> Driver<Page> {
    let app = Page {
        size: 200.0,
        vertical,
        second: 0,
    };
    Driver::with_size(app, 600.0, 400.0)
}

/// Top left corners of the two buttons and the divider.
fn places(d: &Driver<Page>) -> [(f64, f64); 3] {
    let at = |role, label: Option<&str>| {
        let node = match label {
            Some(label) => d.node(role, label),
            None => d.first(role),
        };
        let b = node.bounds().unwrap();
        (b.x0, b.y0)
    };
    [
        at(Role::Button, Some("左")),
        at(Role::Splitter, None),
        at(Role::Button, Some("右")),
    ]
}

#[test]
fn panes_sit_on_either_side_of_the_divider() {
    let d = page(false);
    let [left, bar, right] = places(&d);
    assert_eq!((left.0, bar.0, right.0), (0.0, 200.0, 205.0));
    assert!(d.app.second > 0);
    let bar = d.first(Role::Splitter);
    assert_eq!(
        bar.bounds().unwrap().y1,
        400.0,
        "the handle is as tall as the panes"
    );
    let range = (bar.min_numeric_value(), bar.max_numeric_value());
    assert_eq!(
        (bar.numeric_value(), range),
        (Some(200.0), (Some(100.0), Some(400.0)))
    );

    let d = page(true);
    let [top, bar, bottom] = places(&d);
    assert_eq!((top.1, bar.1, bottom.1), (0.0, 200.0, 205.0));
}

#[test]
fn dragging_the_divider_resizes_within_the_limits() {
    let mut d = page(false);
    let bar = center(&d.first(Role::Splitter));
    let drag_to = |d: &mut Driver<Page>, x: f32| {
        d.ctx.input.pointer = Some(bar);
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        d.frame();
        d.ctx.input.pointer = Some((x, bar.1));
        d.frame();
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
        d.frame();
        d.frame();
    };
    drag_to(&mut d, 302.5);
    assert_eq!(d.app.size, 300.0, "the handle's center follows the pointer");
    assert_eq!(places(&d)[2].0, 305.0);
    d.ctx.input.pointer = Some((150.0, 50.0));
    d.frame();
    assert_eq!(d.app.size, 300.0);
}

#[test]
fn the_limits_hold_and_leave_room_for_the_second_pane() {
    let mut d = page(false);
    let drag = |d: &mut Driver<Page>, x: f32| {
        let bar = center(&d.first(Role::Splitter));
        d.ctx.input.pointer = Some(bar);
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        d.frame();
        d.ctx.input.pointer = Some((x, bar.1));
        d.frame();
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
        d.frame();
        d.frame();
    };
    drag(&mut d, 10.0);
    assert_eq!(d.app.size, 100.0, "not below the minimum");
    drag(&mut d, 590.0);
    assert_eq!(d.app.size, 400.0, "not above the maximum");
    // The second pane keeps its minimum in a 300 wide window; the caller's value is unchanged.
    let app = Page {
        size: 400.0,
        vertical: false,
        second: 0,
    };
    let d = Driver::with_size(app, 300.0, 200.0);
    assert_eq!(places(&d)[1].0, 195.0);
    assert_eq!(d.app.size, 400.0);
}

#[test]
fn the_keyboard_moves_a_focused_divider() {
    let mut d = page(false);
    d.key(Key::Tab);
    d.key(Key::Tab);
    d.key(Key::Right);
    assert_eq!(d.app.size, 216.0);
    d.key(Key::Left);
    d.key(Key::Left);
    assert_eq!(d.app.size, 184.0);
    d.key(Key::Home);
    assert_eq!(d.app.size, 100.0);
    d.key(Key::End);
    assert_eq!(d.app.size, 400.0);
}

/// Later widgets do not fall into the split.
#[test]
fn a_split_without_a_second_pane_still_closes() {
    struct Half(f32);
    impl App for Half {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().w(300).h(100).children(|ui| {
                let _ = ui.resizable(&mut self.0).first(|ui| {
                    ui.button("内");
                });
            });
            ui.button("外");
        }
    }
    let d = Driver::with_size(Half(120.0), 400.0, 300.0);
    let outside = d.node(Role::Button, "外").bounds().unwrap();
    assert_eq!((outside.x0, outside.y0), (0.0, 100.0));
}

/// The ring shows only when the divider is reached from the keyboard.
#[test]
fn a_divider_focused_from_the_keyboard_shows_the_focus_ring() {
    let mut d = page(false);
    // Beside the 1 px line at 202, inside the 5 px grab area that starts at 200.
    let beside = |d: &Driver<Page>| {
        let image = d.r.snapshot();
        image.pixels[(100 * image.width + 200) as usize]
    };
    let plain = beside(&d);
    d.click_at(center(&d.first(Role::Splitter)));
    d.ctx.input.pointer = Some((500.0, 300.0));
    d.frame();
    assert_eq!(beside(&d), plain, "no ring after a click");
    let mut d = page(false);
    d.key(Key::Tab);
    d.key(Key::Tab);
    assert_ne!(beside(&d), plain);
}
