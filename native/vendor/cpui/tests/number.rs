//! Number inputs: where the − and + buttons sit, and that they step wherever they are.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Style, Ui};

/// 0: buttons after the field; 1: before it; 2: one on each side.
struct Page(u8, i32);

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let input = ui.number_input(&mut self.1, 0..=9).w(64);
            match self.0 {
                0 => input.steppers_end(),
                1 => input.steppers_start(),
                _ => input.steppers_around(),
            };
        });
    }
}

/// Left edges of the − button, the field and the + button.
fn edges(d: &Driver<Page>) -> (f64, f64, f64) {
    let x = |role, label| d.node(role, label).bounds().unwrap().x0;
    let field = d.first(Role::SpinButton).bounds().unwrap().x0;
    (
        x(Role::Button, "Decrease"),
        field,
        x(Role::Button, "Increase"),
    )
}

#[test]
fn the_buttons_sit_where_asked() {
    let (minus, field, plus) = edges(&Driver::new(Page(0, 5)));
    assert!(field < minus && minus < plus, "after the field");
    let (minus, field, plus) = edges(&Driver::new(Page(1, 5)));
    assert!(minus < plus && plus < field, "before the field");
    let (minus, field, plus) = edges(&Driver::new(Page(2, 5)));
    assert!(minus < field && field < plus, "one on each side");
}

#[test]
fn a_button_before_the_field_steps_it() {
    for placement in [1, 2] {
        let mut d = Driver::new(Page(placement, 5));
        d.click(Role::Button, "Decrease");
        assert_eq!(d.app.1, 4);
        d.click(Role::Button, "Increase");
        d.click(Role::Button, "Increase");
        assert_eq!(d.app.1, 6);
        // The field shows the value at once.
        d.frame();
        assert_eq!(d.first(Role::SpinButton).value(), Some("6"));
    }
}

#[test]
fn a_button_is_disabled_at_the_end_it_steps_toward() {
    let disabled = |d: &Driver<Page>, label| d.node(Role::Button, label).is_disabled();
    let mut d = Driver::new(Page(0, 1));
    assert!(!disabled(&d, "Decrease") && !disabled(&d, "Increase"));
    d.click(Role::Button, "Decrease");
    assert_eq!(d.app.1, 0);
    d.frame();
    assert!(disabled(&d, "Decrease") && !disabled(&d, "Increase"));
    d.click(Role::Button, "Decrease");
    assert_eq!(d.app.1, 0);

    let mut d = Driver::new(Page(2, 9));
    assert!(!disabled(&d, "Decrease") && disabled(&d, "Increase"));
    d.click(Role::Button, "Increase");
    assert_eq!(d.app.1, 9);
}

#[test]
fn arrow_keys_still_stop_at_the_ends() {
    let mut d = Driver::new(Page(0, 8));
    d.click_node(&d.first(Role::SpinButton));
    d.key(Key::Up);
    d.key(Key::Up);
    assert_eq!(d.app.1, 9);
    d.frame();
    assert!(d.node(Role::Button, "Increase").is_disabled());
}
