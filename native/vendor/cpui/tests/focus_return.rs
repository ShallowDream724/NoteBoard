//! Focus goes back where it was once a popup or a dialog closes.

mod common;

use common::Driver;
use cpui::accesskit::{NodeId, Role};
use cpui::{App, Key, Style, Ui};

#[derive(Default)]
struct Page {
    fruit: usize,
    /// Declares the dialog's trigger, so that a test can take it away.
    trigger: bool,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(8)).children(|ui| {
            ui.select(
                &mut self.fruit,
                &[(0, "Apple"), (1, "Banana"), (2, "Cherry")],
            );
            let more = ui.button("More").response();
            ui.popover(&more).children(|ui| {
                ui.button("Inside");
            });
            // Keyed, so that taking it away leaves the ids of the others alone.
            let rename = self.trigger && ui.key("rename", |ui| ui.button("Rename").clicked());
            if rename {
                ui.open_dialog("rename");
            }
            ui.dialog("rename").title("Rename").children(|ui| {
                ui.button("Keep");
                if ui.button("Done").clicked() {
                    ui.close_dialog("rename");
                }
            });
            if ui.button("Delete").clicked() {
                ui.open_dialog("delete");
            }
            let _ = ui.alert_dialog("delete", "Delete?").confirm("Yes").confirmed();
            if ui.button("Goal").clicked() {
                ui.open_dialog("goal");
            }
            ui.drawer("goal").title("Goal").children(|ui| {
                ui.button("Set");
            });
        });
    }
}

fn page() -> Driver<Page> {
    let page = Page {
        trigger: true,
        ..Page::default()
    };
    Driver::with_size(page, 600.0, 500.0)
}

fn focus(d: &Driver<Page>) -> NodeId {
    d.ctx.accessibility().focus
}

fn select(d: &Driver<Page>) -> NodeId {
    let nodes = d.nodes();
    nodes.into_iter().find(|(_, n)| n.role() == Role::ComboBox).unwrap().0
}

fn dialogs(d: &Driver<Page>) -> usize {
    let nodes = d.nodes();
    let dialog = |r| matches!(r, Role::Dialog | Role::AlertDialog);
    nodes.iter().filter(|(_, n)| dialog(n.role())).count()
}

#[test]
fn escape_from_a_select_list_entered_with_the_arrows_returns_to_the_select() {
    let mut d = page();
    d.key(Key::Tab);
    assert_eq!(focus(&d), select(&d));
    d.key(Key::Enter);
    d.frame();
    d.key(Key::Down);
    d.frame();
    assert_ne!(focus(&d), select(&d), "the arrows move focus into the list");
    d.key(Key::Escape);
    d.frame();
    assert!(!d.nodes().iter().any(|(_, n)| n.role() == Role::ListBox));
    assert_eq!(focus(&d), select(&d));
}

#[test]
fn escape_from_a_popover_returns_to_its_trigger() {
    let mut d = page();
    d.click(Role::Button, "More");
    d.frame();
    d.click(Role::Button, "Inside");
    d.frame();
    assert_eq!(focus(&d), d.id(Role::Button, "Inside"));
    d.key(Key::Escape);
    d.frame();
    assert!(d.nodes().iter().all(|(_, n)| n.label() != Some("Inside")));
    assert_eq!(focus(&d), d.id(Role::Button, "More"));
}

#[test]
fn a_dialog_returns_focus_to_its_trigger_however_it_closes() {
    let mut d = page();
    d.click(Role::Button, "Rename");
    d.frame();
    d.click(Role::Button, "Keep");
    d.frame();
    assert_eq!(focus(&d), d.id(Role::Button, "Keep"));
    d.key(Key::Escape);
    d.frame();
    assert_eq!(dialogs(&d), 0);
    assert_eq!(focus(&d), d.id(Role::Button, "Rename"), "after Escape");

    d.click(Role::Button, "Rename");
    d.frame();
    d.click(Role::Button, "Done");
    d.frame();
    assert_eq!(dialogs(&d), 0);
    assert_eq!(focus(&d), d.id(Role::Button, "Rename"), "after its button");

    d.click(Role::Button, "Rename");
    d.frame();
    d.click_at((590.0, 490.0));
    d.frame();
    assert_eq!(dialogs(&d), 0);
    assert_eq!(focus(&d), d.id(Role::Button, "Rename"), "after the scrim");
}

#[test]
fn a_dialog_whose_trigger_is_gone_leaves_focus_alone() {
    let mut d = page();
    d.click(Role::Button, "Rename");
    d.frame();
    d.app.trigger = false;
    d.frame();
    d.key(Key::Escape);
    d.frame();
    assert_eq!(dialogs(&d), 0);
    let root = d.ctx.accessibility().tree.unwrap().root;
    assert_eq!(focus(&d), root, "nothing is focused");
}

#[test]
fn an_alert_dialog_and_a_drawer_return_focus_to_their_triggers() {
    let mut d = page();
    d.key(Key::Tab);
    d.key(Key::Tab);
    d.key(Key::Tab);
    d.key(Key::Tab);
    assert_eq!(focus(&d), d.id(Role::Button, "Delete"));
    d.key(Key::Enter);
    d.frame();
    assert_eq!(focus(&d), d.id(Role::Button, "Yes"));
    d.key(Key::Enter);
    d.frame();
    assert_eq!(dialogs(&d), 0);
    assert_eq!(focus(&d), d.id(Role::Button, "Delete"));

    d.click(Role::Button, "Goal");
    d.frame();
    d.click(Role::Button, "Set");
    d.key(Key::Escape);
    d.frame();
    assert_eq!(dialogs(&d), 0);
    assert_eq!(focus(&d), d.id(Role::Button, "Goal"));
}
