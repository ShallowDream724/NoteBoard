//! Modal focus and accessibility in nested layouts.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Style, TableColumn, Ui};

#[derive(Default)]
struct InAccordion;

impl App for InAccordion {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.accordion().children(|a| {
            a.item("Section").children(|ui| {
                if ui.button("Open").clicked() {
                    ui.open_dialog("d");
                }
                ui.dialog("d").title("Dlg").children(|ui| {
                    ui.button("Inside");
                });
            });
        });
    }
}

#[test]
fn dialog_inside_accordion_stays_in_access_tree() {
    let mut d = Driver::with_size(InAccordion, 600.0, 400.0);
    d.click(Role::Button, "Section");
    d.frame();
    d.click(Role::Button, "Open");
    d.frame();
    assert!(
        d.nodes().iter().any(|(_, n)| n.role() == Role::Dialog),
        "dialog missing"
    );
    assert!(
        d.nodes().iter().any(|(_, n)| n.label() == Some("Inside")),
        "inside button missing"
    );
}

struct InTable;

impl App for InTable {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [TableColumn::new("Name")];
        ui.table(&columns, 1).show(|row, _| {
            row.cell(|ui| {
                if ui.button("Del").clicked() {
                    ui.open_dialog("d");
                }
                ui.dialog("d").title("Dlg").children(|ui| {
                    ui.button("Inside");
                });
            });
        });
    }
}

#[test]
fn dialog_inside_table_stays_in_access_tree() {
    let mut d = Driver::with_size(InTable, 600.0, 400.0);
    d.click(Role::Button, "Del");
    d.frame();
    assert!(
        d.nodes().iter().any(|(_, n)| n.role() == Role::Dialog),
        "dialog missing"
    );
    assert!(
        d.nodes().iter().any(|(_, n)| n.label() == Some("Inside")),
        "inside button missing"
    );
}

#[derive(Default)]
struct FocusAfter {
    name: String,
    focus_name: bool,
}

impl App for FocusAfter {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(8)).children(|ui| {
            let name = ui.text_input(&mut self.name).placeholder("名字").response();
            if std::mem::take(&mut self.focus_name) {
                ui.focus(&name);
            }
            if ui.button("Edit").clicked() {
                ui.open_dialog("d");
            }
            let mut save = false;
            ui.dialog("d").title("Dlg").children(|ui| {
                save = ui.button("Save").clicked();
                if save {
                    ui.close_dialog("d");
                }
            });
            if save {
                self.focus_name = true;
            }
        });
    }
}

#[test]
fn focus_requested_right_after_closing_a_dialog() {
    let mut d = Driver::with_size(FocusAfter::default(), 600.0, 400.0);
    d.click(Role::Button, "Edit");
    d.frame();
    d.click(Role::Button, "Save");
    d.frame();
    d.frame();
    let input = d.nodes().into_iter().find(|(_, n)| n.role() == Role::TextInput).unwrap().0;
    assert_eq!(
        d.ctx.accessibility().focus,
        input,
        "ui.focus after close was dropped"
    );
}

#[derive(Default)]
struct Nested;

impl App for Nested {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(8)).children(|ui| {
            if ui.button("A").clicked() {
                ui.open_dialog("a");
            }
            ui.dialog("a").title("DA").children(|ui| {
                if ui.button("OpenB").clicked() {
                    ui.open_dialog("b");
                }
                ui.dialog("b").title("DB").children(|ui| {
                    if ui.button("CloseB").clicked() {
                        ui.close_dialog("b");
                    }
                });
            });
        });
    }
}

#[test]
fn nested_dialogs_return_focus() {
    let mut d = Driver::with_size(Nested, 600.0, 400.0);
    d.click(Role::Button, "A");
    d.frame();
    d.click(Role::Button, "OpenB");
    d.frame();
    d.click(Role::Button, "CloseB");
    d.frame();
    assert_eq!(d.ctx.accessibility().focus, d.id(Role::Button, "OpenB"));
    d.key(Key::Escape);
    d.frame();
    assert_eq!(d.ctx.accessibility().focus, d.id(Role::Button, "A"));
}

#[derive(Default)]
struct AutofocusBehind {
    show_input: bool,
    text: String,
}

impl App for AutofocusBehind {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.show_input {
            ui.text_input(&mut self.text).autofocus();
        }
        if ui.button("Open").clicked() {
            ui.open_dialog("modal");
        }
        ui.dialog("modal").title("Modal").children(|ui| {
            ui.button("Inside");
        });
    }
}

#[test]
fn a_background_autofocus_request_waits_for_the_modal_to_close() {
    let mut d = Driver::with_size(AutofocusBehind::default(), 600.0, 400.0);
    d.click(Role::Button, "Open");
    d.app.show_input = true;
    d.frame();
    d.type_text("blocked");
    assert!(d.app.text.is_empty());
    d.key(Key::Escape);
    d.frame();
    let field = d.nodes().into_iter().find(|(_, n)| n.role() == Role::TextInput).unwrap().0;
    assert_eq!(d.ctx.accessibility().focus, field);
}
