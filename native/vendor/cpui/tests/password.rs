//! Password inputs: the button that shows what was typed, and the text area shorthand.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Style, Ui};

struct Page {
    secret: String,
    notes: String,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12).w(300)).children(|ui| {
            ui.text_input(&mut self.secret).password().revealable();
            ui.textarea(&mut self.notes);
        });
    }
}

fn page() -> Driver<Page> {
    let (secret, notes) = ("hunter2".to_owned(), String::new());
    Driver::with_size(Page { secret, notes }, 340.0, 300.0)
}

#[test]
fn the_button_shows_the_password_and_hides_it_again() {
    let mut d = page();
    // Hidden at first: assistive technology is not given the text either.
    assert_ne!(d.first(Role::PasswordInput).value(), Some("hunter2"));
    assert_eq!(
        d.node(Role::Button, "Show password").toggled(),
        Some(false.into())
    );
    d.click(Role::Button, "Show password");
    d.frame();
    assert_eq!(d.first(Role::PasswordInput).value(), Some("hunter2"));
    d.click(Role::Button, "Hide password");
    d.frame();
    assert_ne!(d.first(Role::PasswordInput).value(), Some("hunter2"));
    assert_eq!(d.app.secret, "hunter2", "showing it never changes it");
}

#[test]
fn a_text_area_has_three_rows() {
    let d = page();
    let line = d.first(Role::PasswordInput).bounds().unwrap().height();
    let area = d.first(Role::MultilineTextInput).bounds().unwrap().height();
    assert!(area > 2.0 * line, "{area} against one line of {line}");
}
