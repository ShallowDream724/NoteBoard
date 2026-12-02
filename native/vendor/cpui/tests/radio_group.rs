//! Radio and toggle groups: arrow keys within the group, and one Tab stop for it.

mod common;

use common::Driver;
use cpui::accesskit::{NodeId, Role};
use cpui::{App, Key, Style, Ui};

#[derive(Default)]
struct Page {
    plan: u8,
    /// Disables the radio for plan 2.
    locked: bool,
    view: Option<u8>,
    marks: Vec<u8>,
    clicks: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(8)).children(|ui| {
            self.clicks += u32::from(ui.button("Before").clicked());
            ui.radio(&mut self.plan, 0, "Free");
            ui.radio(&mut self.plan, 1, "Pro");
            ui.radio(&mut self.plan, 2, "Team").disabled(self.locked);
            ui.radio(&mut self.plan, 3, "Enterprise");
            ui.toggle_group(&mut self.view).children(|group| {
                group.item(0, "List");
                group.item(1, "Grid");
                group.item(2, "Board");
            });
            ui.multi_toggle_group(&mut self.marks).children(|group| {
                group.item(0, "Bold");
                group.item(1, "Italic");
            });
            ui.button("After");
        });
    }
}

fn focus<A: App>(d: &Driver<A>) -> NodeId {
    d.ctx.accessibility().focus
}

fn tab<A: App>(d: &mut Driver<A>, back: bool) {
    d.ctx.input.shift = back;
    d.key(Key::Tab);
    d.ctx.input.shift = false;
}

/// Focuses the "Before" button with the keyboard. Groups are told apart by where their value
/// is stored, so the driver must have stayed in place for a frame: it moved when returned.
fn start(d: &mut Driver<Page>) {
    d.frame();
    tab(d, false);
    assert_eq!(focus(d), d.id(Role::Button, "Before"));
}

#[test]
fn arrows_select_the_next_radio_and_wrap() {
    let mut d = Driver::new(Page::default());
    start(&mut d);
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::RadioButton, "Free"));
    d.key(Key::Down);
    assert_eq!(d.app.plan, 1);
    assert_eq!(
        focus(&d),
        d.id(Role::RadioButton, "Pro"),
        "focus moves along"
    );
    d.key(Key::Right);
    d.key(Key::Right);
    assert_eq!(d.app.plan, 3);
    d.key(Key::Down);
    assert_eq!(d.app.plan, 0, "wraps after the last");
    d.key(Key::Up);
    assert_eq!(d.app.plan, 3, "and before the first");
    d.key(Key::Left);
    assert_eq!(d.app.plan, 2);
    assert_eq!(focus(&d), d.id(Role::RadioButton, "Team"));
}

#[test]
fn arrows_skip_a_disabled_radio() {
    let mut d = Driver::new(Page {
        plan: 1,
        locked: true,
        ..Page::default()
    });
    start(&mut d);
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::RadioButton, "Pro"));
    d.key(Key::Down);
    assert_eq!(d.app.plan, 3);
    d.key(Key::Up);
    assert_eq!(d.app.plan, 1);
}

#[test]
fn tab_stops_once_on_the_selected_radio() {
    let mut d = Driver::new(Page {
        plan: 2,
        ..Page::default()
    });
    start(&mut d);
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::RadioButton, "Team"));
    tab(&mut d, false);
    assert_eq!(
        focus(&d),
        d.id(Role::Button, "List"),
        "past the other radios"
    );
    tab(&mut d, true);
    assert_eq!(focus(&d), d.id(Role::RadioButton, "Team"));
    tab(&mut d, true);
    assert_eq!(focus(&d), d.id(Role::Button, "Before"));
}

#[test]
fn arrows_move_focus_in_a_toggle_group_without_pressing() {
    let mut d = Driver::new(Page::default());
    start(&mut d);
    tab(&mut d, false);
    tab(&mut d, false);
    assert_eq!(
        focus(&d),
        d.id(Role::Button, "List"),
        "the first without a pressed one"
    );
    d.key(Key::Right);
    assert_eq!(focus(&d), d.id(Role::Button, "Grid"));
    assert_eq!(d.app.view, None, "moving does not press");
    d.key(Key::Space);
    assert_eq!(d.app.view, Some(1));
    d.key(Key::End);
    assert_eq!(focus(&d), d.id(Role::Button, "Board"));
    d.key(Key::Down);
    assert_eq!(focus(&d), d.id(Role::Button, "List"), "wraps");
    d.key(Key::Home);
    d.key(Key::Up);
    assert_eq!(focus(&d), d.id(Role::Button, "Board"));
    assert_eq!(d.app.view, Some(1));
    // One stop per group: on to the multiple group, whose first toggle has it.
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::Button, "Bold"));
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::Button, "After"));
}

#[test]
fn tab_enters_a_toggle_group_at_its_pressed_toggle() {
    let mut d = Driver::new(Page {
        view: Some(2),
        marks: vec![1],
        ..Page::default()
    });
    start(&mut d);
    tab(&mut d, false);
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::Button, "Board"));
    tab(&mut d, false);
    assert_eq!(focus(&d), d.id(Role::Button, "Italic"));
    d.key(Key::Left);
    d.key(Key::Enter);
    assert_eq!(d.app.marks, vec![1, 0]);
    tab(&mut d, true);
    assert_eq!(
        focus(&d),
        d.id(Role::Button, "Board"),
        "leaves the group backwards"
    );
}
