//! Drawers: panels from the bottom of the window, closed by dragging them down.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

#[derive(Default)]
struct Drawn {
    shown: bool,
}

impl App for Drawn {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.button("Open").clicked() {
            ui.open_dialog("drawer");
        }
        let drawer = ui.drawer("drawer").title("Move goal");
        self.shown = drawer.children(|ui| drop(ui.button("Submit"))).is_some();
    }
}

#[test]
fn a_drawer_closes_when_dragged_far_enough_down() {
    let mut d = Driver::new(Drawn::default());
    d.click(Role::Button, "Open");
    d.frame();
    assert!(d.app.shown);
    let panel = d.node(Role::Dialog, "Move goal").bounds().unwrap();
    let grip = (200.0, panel.y0 as f32 + 8.0);
    let drag = |d: &mut Driver<Drawn>, by: f32| {
        d.ctx.input.pointer = Some(grip);
        d.frame();
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        d.frame();
        d.ctx.input.pointer = Some((grip.0, grip.1 + by));
        d.frame();
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
        d.frame();
        d.frame();
    };
    // A little way, and it stays; most of its height, and it goes.
    drag(&mut d, 10.0);
    assert!(d.app.shown);
    drag(&mut d, 200.0);
    assert!(!d.app.shown);
    // Escape closes it too.
    d.click(Role::Button, "Open");
    d.frame();
    assert!(d.app.shown);
    d.key(Key::Escape);
    d.frame();
    assert!(!d.app.shown);
}
