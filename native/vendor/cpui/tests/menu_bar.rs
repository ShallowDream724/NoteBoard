//! Menu bar.

mod common;

use common::{Driver, center};
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

#[derive(Default)]
struct Editor {
    open: Vec<&'static str>,
    chosen: Option<&'static str>,
}

impl App for Editor {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.open.clear();
        ui.menu_bar().children(|ui| {
            for (menu, items) in [
                ("File", ["New", "Open"]),
                ("Edit", ["Undo", "Redo"]),
                ("Help", ["About", "Docs"]),
            ] {
                let shown = ui.menu(menu).children(|ui| {
                    for item in items {
                        if ui.menu_item(item).clicked() {
                            self.chosen = Some(item);
                        }
                    }
                });
                if shown.is_some() {
                    self.open.push(menu);
                }
            }
        });
        ui.column().p(20).children(|ui| {
            ui.text("Document");
        });
    }
}

fn editor() -> Driver<Editor> {
    Driver::with_size(Editor::default(), 500.0, 300.0)
}

impl Driver<Editor> {
    fn hover(&mut self, label: &str) {
        self.ctx.input.pointer = Some(center(&self.node(Role::MenuItem, label)));
        self.frame();
        self.frame();
    }
}

#[test]
fn clicking_a_title_opens_its_menu_and_choosing_closes_it() {
    let mut d = editor();
    assert!(d.app.open.is_empty());
    d.click(Role::MenuItem, "File");
    assert_eq!(d.app.open, ["File"]);
    assert_eq!(d.node(Role::MenuItem, "File").is_expanded(), Some(true));
    d.click(Role::MenuItem, "Open");
    assert_eq!(d.app.chosen, Some("Open"));
    d.frame();
    assert!(d.app.open.is_empty(), "closes after an item is chosen");
}

#[test]
fn hovering_another_title_switches_only_while_a_menu_is_open() {
    let mut d = editor();
    d.hover("Edit");
    assert!(
        d.app.open.is_empty(),
        "hover opens nothing while no menu is open"
    );
    d.click(Role::MenuItem, "File");
    d.hover("Edit");
    assert_eq!(d.app.open, ["Edit"]);
    d.hover("Help");
    assert_eq!(d.app.open, ["Help"]);
    d.click(Role::MenuItem, "Help");
    assert!(d.app.open.is_empty());
}

#[test]
fn clicking_another_title_directly_opens_it() {
    let mut d = editor();
    d.click(Role::MenuItem, "File");
    // A click without prior hover (touch, fast click) switches menus.
    let at = center(&d.node(Role::MenuItem, "Help"));
    d.click_at(at);
    assert_eq!(d.app.open, ["Help"]);
}

#[test]
fn left_and_right_move_between_menus_and_wrap() {
    let mut d = editor();
    d.click(Role::MenuItem, "File");
    d.key(Key::Right);
    assert_eq!(d.app.open, ["Edit"]);
    d.key(Key::Left);
    d.key(Key::Left);
    assert_eq!(
        d.app.open,
        ["Help"],
        "left from the first wraps to the last"
    );
}

#[test]
fn escape_or_a_press_outside_closes_the_menu() {
    let mut d = editor();
    d.click(Role::MenuItem, "Edit");
    d.key(Key::Escape);
    assert!(d.app.open.is_empty());
    d.click(Role::MenuItem, "Edit");
    d.click_at((250.0, 250.0));
    assert!(d.app.open.is_empty());
}

#[test]
fn the_keyboard_opens_a_menu_and_chooses_an_item() {
    let mut d = editor();
    d.key(Key::Tab);
    d.key(Key::Down);
    assert_eq!(d.app.open, ["File"]);
    d.key(Key::Down);
    d.key(Key::Enter);
    assert_eq!(d.app.chosen, Some("Open"));
}

#[test]
fn the_bar_is_described_as_a_menu_bar() {
    let mut d = editor();
    d.click(Role::MenuItem, "File");
    let nodes = d.ctx.accessibility().nodes;
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::MenuBar));
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Menu));
}

/// Menus whose titles are in `off` are disabled.
struct Partly {
    off: &'static [&'static str],
    open: Vec<&'static str>,
}

impl App for Partly {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.open.clear();
        ui.menu_bar().children(|ui| {
            for menu in ["File", "Edit", "View", "Help"] {
                let off = self.off.contains(&menu);
                let shown = ui.row().disabled(off).children(|ui| {
                    ui.menu(menu).children(|ui| {
                        ui.menu_item("Item");
                    })
                });
                if shown.is_some() {
                    self.open.push(menu);
                }
            }
        });
    }
}

#[test]
fn left_and_right_skip_disabled_menus() {
    let partly = Partly {
        off: &["Edit", "View"],
        open: Vec::new(),
    };
    let mut d = Driver::with_size(partly, 500.0, 300.0);
    d.click(Role::MenuItem, "File");
    d.key(Key::Right);
    assert_eq!(d.app.open, ["Help"]);
    d.key(Key::Left);
    assert_eq!(d.app.open, ["File"]);
    d.key(Key::Left);
    assert_eq!(d.app.open, ["Help"], "wrapping skips them too");

    d.app.off = &["Edit", "View", "Help"];
    d.click(Role::MenuItem, "File");
    d.key(Key::Right);
    assert_eq!(d.app.open, ["File"], "with no other enabled menu it stays");
    d.key(Key::Left);
    assert_eq!(d.app.open, ["File"]);
}
