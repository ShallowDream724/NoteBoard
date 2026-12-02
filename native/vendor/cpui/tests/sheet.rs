//! Sheets: a modal panel along an edge of the window, opened and closed as a dialog is.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Side, Style, Ui};

struct Page(Side);

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            if ui.button("Open").clicked() {
                ui.open_dialog("panel");
            }
            ui.sheet("panel").title("Panel").side(self.0).size(200).children(|ui| {
                ui.spacer();
                if ui.button("Done").clicked() {
                    ui.close_dialog("panel");
                }
            });
        });
    }
}

fn open(side: Side) -> Driver<Page> {
    let mut d = Driver::with_size(Page(side), 600.0, 400.0);
    d.click(Role::Button, "Open");
    d.frame();
    d
}

fn is_open(d: &Driver<Page>) -> bool {
    d.nodes().iter().any(|(_, n)| n.role() == Role::Dialog)
}

#[test]
fn a_sheet_floats_beside_its_edge() {
    let rect = |side| {
        let d = open(side);
        let b = d.first(Role::Dialog).bounds().unwrap();
        (b.x0, b.y0, b.width(), b.height())
    };
    // 8 from every edge of the window it is beside.
    assert_eq!(rect(Side::Right), (392.0, 8.0, 200.0, 384.0));
    assert_eq!(rect(Side::Left), (8.0, 8.0, 200.0, 384.0));
    assert_eq!(rect(Side::Top), (8.0, 8.0, 584.0, 200.0));
    assert_eq!(rect(Side::Bottom), (8.0, 192.0, 584.0, 200.0));
}

#[test]
fn escape_the_scrim_and_its_own_button_close_it() {
    let mut d = open(Side::Right);
    assert!(is_open(&d));
    assert_eq!(d.first(Role::Dialog).label(), Some("Panel"));
    d.key(Key::Escape);
    d.frame();
    assert!(!is_open(&d), "Escape");

    let mut d = open(Side::Right);
    // Outside the sheet, on the scrim.
    d.click_at((100.0, 300.0));
    d.frame();
    assert!(!is_open(&d), "a click on the scrim");

    let mut d = open(Side::Right);
    d.click(Role::Button, "Done");
    d.frame();
    assert!(!is_open(&d), "its own button");
}

#[test]
fn what_is_under_an_open_sheet_takes_no_clicks() {
    let mut d = Driver::with_size(Page(Side::Right), 600.0, 400.0);
    let trigger = common::center(&d.node(Role::Button, "Open"));
    d.click_at(trigger);
    d.frame();
    assert!(is_open(&d));
    // The button that opened it is under the scrim: the click closes the sheet, and does not
    // open it again.
    d.click_at(trigger);
    d.frame();
    assert!(!is_open(&d));
}

#[test]
fn a_spacer_pushes_the_buttons_to_the_bottom() {
    let d = open(Side::Right);
    let sheet = d.first(Role::Dialog).bounds().unwrap();
    let done = d.node(Role::Button, "Done").bounds().unwrap();
    // Down to the sheet's padding.
    assert!(
        sheet.y1 - done.y1 < 30.0,
        "{} under the button",
        sheet.y1 - done.y1
    );
}

#[test]
fn closing_returns_focus_to_the_button_that_opened_it() {
    let focused = |d: &Driver<Page>| d.ctx.accessibility().focus;
    let mut d = open(Side::Right);
    d.click(Role::Button, "Done");
    d.frame();
    assert_eq!(focused(&d), d.id(Role::Button, "Open"), "its own button");

    let mut d = open(Side::Right);
    d.key(Key::Escape);
    d.frame();
    assert_eq!(focused(&d), d.id(Role::Button, "Open"), "Escape");
}
