//! Indeterminate checkboxes, line tabs, range sliders and sidebar items.

mod common;

use common::{Driver, center};
use cpui::accesskit::{Action, AriaCurrent, Role, Toggled};
use cpui::{App, IconName, Key, Ui};

struct Boxes {
    items: [bool; 3],
    changes: u32,
}

impl App for Boxes {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let count = self.items.iter().filter(|on| **on).count();
        let mut all = count == self.items.len();
        let some = count > 0 && !all;
        if ui.checkbox(&mut all, "All").indeterminate(some).changed() {
            self.items.fill(all);
            self.changes += 1;
        }
        for (i, item) in self.items.iter_mut().enumerate() {
            ui.checkbox(item, format_args!("Item {i}"));
        }
    }
}

#[test]
fn an_indeterminate_checkbox_reports_mixed_and_checks_when_clicked() {
    let mut d = Driver::new(Boxes {
        items: [true, false, false],
        changes: 0,
    });
    assert_eq!(
        d.node(Role::CheckBox, "All").toggled(),
        Some(Toggled::Mixed)
    );
    d.click(Role::CheckBox, "All");
    d.frame();
    assert_eq!((d.app.items, d.app.changes), ([true; 3], 1));
    assert_eq!(d.node(Role::CheckBox, "All").toggled(), Some(Toggled::True));
    d.click(Role::CheckBox, "All");
    d.frame();
    assert_eq!(d.app.items, [false; 3]);
    assert_eq!(
        d.node(Role::CheckBox, "All").toggled(),
        Some(Toggled::False)
    );
    d.click(Role::CheckBox, "Item 1");
    d.frame();
    assert_eq!(
        d.node(Role::CheckBox, "All").toggled(),
        Some(Toggled::Mixed)
    );
}

struct Pages {
    page: u8,
    line: bool,
}

impl App for Pages {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let tabs = [(0, "One"), (1, "Two"), (2, "Three")];
        let line = self.line;
        ui.tabs(&mut self.page, &tabs).when(line, |t| t.line());
    }
}

#[test]
fn line_tabs_switch_like_the_default_ones_and_are_as_tall() {
    let mut plain = Driver::new(Pages {
        page: 0,
        line: false,
    });
    let mut d = Driver::new(Pages {
        page: 0,
        line: true,
    });
    let height = |d: &Driver<Pages>| {
        let b = d.first(Role::TabList).bounds().unwrap();
        b.y1 - b.y0
    };
    assert_eq!(height(&d), height(&plain));
    for d in [&mut plain, &mut d] {
        d.click(Role::Tab, "Three");
        assert_eq!(d.app.page, 2);
        d.key(Key::Tab);
        d.key(Key::Left);
        assert_eq!(d.app.page, 1);
        assert_eq!(d.node(Role::Tab, "Two").is_selected(), Some(true));
    }
    // Text is vertically centered, as in the default style.
    let middle = |d: &Driver<Pages>| center(&d.node(Role::Tab, "Two")).1;
    assert!((middle(&d) - middle(&plain)).abs() <= 1.0);
}

struct Range {
    low: i32,
    high: i32,
    changes: u32,
}

impl App for Range {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // 216 wide minus the 16 thumb: 2 px of track per unit.
        let slider = ui.range_slider(&mut self.low, &mut self.high, 0..=100);
        self.changes += u32::from(slider.w(216).changed());
    }
}

/// (value, min, max) of both thumbs.
fn thumbs(d: &Driver<Range>) -> Vec<(f64, f64, f64)> {
    (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Slider)
        .map(|(_, n)| {
            let value = n.numeric_value().unwrap();
            (
                value,
                n.min_numeric_value().unwrap(),
                n.max_numeric_value().unwrap(),
            )
        })
        .collect()
}

fn drag(d: &mut Driver<Range>, value: f32, to: f32) {
    let b = d.first(Role::Slider).bounds().unwrap();
    let x = |value: f32| b.x0 as f32 + 8.0 + 2.0 * value;
    let y = ((b.y0 + b.y1) / 2.0) as f32;
    d.ctx.input.pointer = Some((x(value), y));
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((x(to), y));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
}

#[test]
fn a_range_slider_moves_the_nearer_thumb_and_keeps_them_in_order() {
    let mut d = Driver::new(Range {
        low: 20,
        high: 80,
        changes: 0,
    });
    assert_eq!(thumbs(&d), [(20.0, 0.0, 80.0), (80.0, 20.0, 100.0)]);
    drag(&mut d, 30.0, 40.0);
    assert_eq!((d.app.low, d.app.high), (40, 80));
    drag(&mut d, 70.0, 90.0);
    assert_eq!((d.app.low, d.app.high), (40, 90));
    // The high thumb cannot pass the low one.
    drag(&mut d, 90.0, 10.0);
    assert_eq!((d.app.low, d.app.high), (40, 40));
    // When they coincide, pressing right grabs the high one and left the low one.
    drag(&mut d, 45.0, 60.0);
    assert_eq!((d.app.low, d.app.high), (40, 60));
    drag(&mut d, 35.0, 30.0);
    assert_eq!((d.app.low, d.app.high), (30, 60));
    let changes = d.app.changes;
    d.frame();
    assert_eq!(d.app.changes, changes, "no change reported when idle");
}

#[test]
fn each_thumb_of_a_range_slider_takes_the_keyboard() {
    let mut d = Driver::new(Range {
        low: 20,
        high: 22,
        changes: 0,
    });
    d.key(Key::Tab);
    d.key(Key::Right);
    d.key(Key::Right);
    d.key(Key::Right);
    assert_eq!(
        (d.app.low, d.app.high),
        (22, 22),
        "stops at the other thumb"
    );
    d.key(Key::Home);
    assert_eq!(d.app.low, 0);
    d.key(Key::Tab);
    d.key(Key::Right);
    assert_eq!((d.app.low, d.app.high), (0, 23));
    d.key(Key::End);
    assert_eq!(d.app.high, 100);
    d.key(Key::Home);
    assert_eq!((d.app.low, d.app.high), (0, 0));
}

#[derive(Default)]
struct Nav {
    page: u8,
    changes: u32,
}

impl App for Nav {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().w(200).gap(2).children(|ui| {
            ui.sidebar_label("Mail");
            let inbox = ui.sidebar_item(&mut self.page, 0, "Inbox");
            self.changes += u32::from(inbox.icon(IconName::Mail).badge(12).changed());
            self.changes += u32::from(ui.sidebar_item(&mut self.page, 1, "Archive").changed());
            let muted = ui.sidebar_item(&mut self.page, 2, "Spam").disabled(true);
            self.changes += u32::from(muted.changed());
        });
    }
}

#[test]
fn sidebar_items_select_their_value_and_fill_the_width() {
    let mut d = Driver::new(Nav::default());
    let inbox = d.node(Role::Link, "Inbox");
    assert_eq!(inbox.aria_current(), Some(AriaCurrent::Page));
    assert_eq!(inbox.is_selected(), None, "links are current, not selected");
    assert_eq!(
        inbox.description(),
        Some("12"),
        "the count is the description"
    );
    let b = inbox.bounds().unwrap();
    assert_eq!(b.x1 - b.x0, 200.0);
    d.click(Role::Link, "Archive");
    assert_eq!((d.app.page, d.app.changes), (1, 1));
    let current = |d: &Driver<Nav>, label| d.node(Role::Link, label).aria_current();
    assert_eq!(current(&d, "Archive"), Some(AriaCurrent::Page));
    assert_eq!(current(&d, "Inbox"), None);
    d.click(Role::Link, "Archive");
    assert_eq!(
        d.app.changes, 1,
        "clicking the selected item again is not a change"
    );
    d.click(Role::Link, "Spam");
    assert_eq!(d.app.page, 1);
    d.key(Key::Tab);
    d.key(Key::Enter);
    assert_eq!((d.app.page, d.app.changes), (0, 2));
}

#[test]
fn sidebar_items_are_links_not_tabs() {
    let d = Driver::new(Nav::default());
    let roles: Vec<Role> = d.nodes().into_iter().map(|(_, n)| n.role()).collect();
    assert!(!roles.contains(&Role::Tab), "no tab outside a tab list");
    let inbox = d.node(Role::Link, "Inbox");
    assert!(inbox.supports_action(Action::Click) && inbox.supports_action(Action::Focus));
    assert!(inbox.children().is_empty(), "the link speaks for its text");
    assert!(!d.node(Role::Link, "Spam").supports_action(Action::Click));
}
