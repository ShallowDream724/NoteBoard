//! Toggles: buttons that stay pressed.

mod common;

use common::Driver;
use cpui::accesskit::{Role, Toggled};
use cpui::{App, Key, Ui};

#[derive(Default)]
struct Page {
    bold: bool,
    off: bool,
    changes: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.changes += u32::from(ui.toggle(&mut self.bold, "Bold").changed());
        ui.toggle(&mut self.off, "Locked").disabled(true);
    }
}

#[test]
fn a_click_or_a_key_flips_it_and_it_says_so() {
    let mut d = Driver::new(Page::default());
    assert_eq!(d.node(Role::Button, "Bold").toggled(), Some(Toggled::False));
    d.click(Role::Button, "Bold");
    assert!(d.app.bold);
    assert_eq!(d.node(Role::Button, "Bold").toggled(), Some(Toggled::True));
    // It took focus with the click, so Space and Enter flip it too.
    d.key(Key::Space);
    assert!(!d.app.bold);
    d.key(Key::Enter);
    assert!(d.app.bold);
    assert_eq!(d.app.changes, 3);
}

#[test]
fn a_disabled_one_stays_as_it_is() {
    let mut d = Driver::new(Page::default());
    d.click(Role::Button, "Locked");
    assert!(!d.app.off);
    assert!(d.node(Role::Button, "Locked").is_disabled());
}

#[derive(Default)]
struct Groups {
    align: Option<u8>,
    styles: Vec<&'static str>,
    changes: u32,
}

impl App for Groups {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let changed = ui.toggle_group(&mut self.align).children(|group| {
            group.item(0, "Left");
            group.item(1, "Center");
            group.item(2, "Right").disabled(true);
        });
        self.changes += u32::from(changed);
        ui.multi_toggle_group(&mut self.styles).outline().children(|group| {
            group.item("bold", "Bold");
            group.item("italic", "Italic");
        });
    }
}

fn pressed(d: &Driver<Groups>, label: &str) -> bool {
    d.node(Role::Button, label).toggled() == Some(Toggled::True)
}

#[test]
fn a_group_keeps_one_pressed_or_none() {
    let mut d = Driver::new(Groups::default());
    d.click(Role::Button, "Left");
    assert_eq!(d.app.align, Some(0));
    d.click(Role::Button, "Center");
    assert_eq!(d.app.align, Some(1));
    assert!(pressed(&d, "Center") && !pressed(&d, "Left"));
    // Pressing it again releases it.
    d.click(Role::Button, "Center");
    assert_eq!((d.app.align, d.app.changes), (None, 3));
    d.click(Role::Button, "Right");
    assert_eq!(d.app.align, None, "a disabled one cannot be pressed");
}

#[test]
fn a_multiple_group_keeps_any_number_pressed() {
    let mut d = Driver::new(Groups::default());
    d.click(Role::Button, "Italic");
    d.click(Role::Button, "Bold");
    assert_eq!(d.app.styles, ["italic", "bold"]);
    assert!(pressed(&d, "Italic") && pressed(&d, "Bold"));
    d.click(Role::Button, "Italic");
    assert_eq!(d.app.styles, ["bold"]);
}
