//! The sizes every widget shares: controls at the theme's three control heights, and every row
//! in a menu, list, table, tree, sidebar or accordion at its row height.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Style, TableColumn, Ui};

#[derive(Default)]
struct Page {
    name: String,
    fruit: usize,
    page: usize,
    selected: Option<&'static str>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12).w(360)).children(|ui| {
            ui.button("Small").small();
            ui.button("Medium");
            ui.button("Large").large();
            ui.text_input(&mut self.name).aria_label("Name");
            ui.select(&mut self.fruit, &[(0, "Apple"), (1, "Pear")]).aria_label("Fruit");
            ui.sidebar_item(&mut self.page, 0, "Inbox");
            ui.tree(&mut self.selected).children(|tree| {
                tree.item("src", "src").show();
            });
            ui.collapsible("More").children(|ui| {
                ui.text("Body");
            });
            ui.accordion().children(|a| {
                a.item("Shipping").children(|ui| {
                    ui.text("Body");
                });
            });
            let columns = [TableColumn::new("File")];
            ui.table(&columns, 1).show(|row, _| {
                row.text("a.txt");
            });
        });
    }
}

fn height(d: &Driver<Page>, role: Role, label: &str) -> f64 {
    d.node(role, label).bounds().unwrap().height()
}

#[test]
fn controls_take_the_three_control_heights() {
    let d = Driver::with_size(Page::default(), 400.0, 700.0);
    let t = d.ctx.theme();
    let (sm, md, lg) = (t.control_height_sm, t.control_height, t.control_height_lg);
    assert_eq!(height(&d, Role::Button, "Small"), f64::from(sm));
    assert_eq!(height(&d, Role::Button, "Medium"), f64::from(md));
    assert_eq!(height(&d, Role::Button, "Large"), f64::from(lg));
    assert_eq!(height(&d, Role::TextInput, "Name"), f64::from(md));
    assert_eq!(height(&d, Role::ComboBox, "Fruit"), f64::from(md));
}

#[test]
fn rows_take_the_row_height() {
    let mut d = Driver::with_size(Page::default(), 400.0, 700.0);
    // A table lays out its rows once it knows its height.
    d.frame();
    let row = f64::from(d.ctx.theme().row_height);
    assert_eq!(height(&d, Role::Link, "Inbox"), row);
    assert_eq!(height(&d, Role::TreeItem, "src"), row);
    assert_eq!(height(&d, Role::Button, "More"), row);
    assert_eq!(height(&d, Role::Button, "Shipping"), row);
    let rows = d.nodes().into_iter().filter(|(_, n)| n.role() == Role::Row);
    let rows: Vec<f64> = rows.map(|(_, n)| n.bounds().unwrap().height()).collect();
    assert_eq!(rows, [row]);
    // The options of an open select.
    d.click(Role::ComboBox, "Fruit");
    assert_eq!(height(&d, Role::ListBoxOption, "Pear"), row);
}
