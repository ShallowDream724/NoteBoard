//! Table sorting by header clicks and keys, arrows and accessibility.

mod common;

use common::Driver;
use cpui::accesskit::{Node, Role, SortDirection as AxSort};
use cpui::{Align, App, Key, Sort, SortDirection, TableColumn, Ui};

struct Files {
    rows: Vec<(&'static str, u64)>,
    sort: Option<Sort>,
    sort_changes: u32,
}

impl App for Files {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [
            TableColumn::new("Name").sortable(),
            TableColumn::new("Size").w(80).align(Align::End).sortable(),
            TableColumn::new("Notes").w(80),
        ];
        let (rows, sort) = (&self.rows, &mut self.sort);
        let mut changed = false;
        ui.column().p(10).w(400).children(|ui| {
            let table = ui.table(&columns, rows.len()).sort(sort).show(|row, i| {
                row.text(rows[i].0);
                row.text(rows[i].1);
                row.text("");
            });
            changed = table.sort_changed();
        });
        if changed {
            self.sort_changes += 1;
            match self.sort {
                Some(sort) if sort.column == 0 => {
                    self.rows.sort_by(|a, b| sort.order(a.0.cmp(b.0)));
                }
                Some(sort) => self.rows.sort_by(|a, b| sort.order(a.1.cmp(&b.1))),
                None => {}
            }
        }
    }
}

fn files() -> Driver<Files> {
    let app = Files {
        rows: vec![("b.txt", 20), ("c.txt", 5), ("a.txt", 10)],
        sort: None,
        sort_changes: 0,
    };
    Driver::with_size(app, 500.0, 300.0)
}

impl Driver<Files> {
    fn header(&self, label: &str) -> Node {
        self.node(Role::ColumnHeader, label)
    }

    fn click_header(&mut self, label: &str) {
        self.click(Role::ColumnHeader, label);
    }

    fn names(&self) -> Vec<&'static str> {
        self.app.rows.iter().map(|r| r.0).collect()
    }
}

#[test]
fn clicking_a_header_cycles_ascending_descending_and_off() {
    let mut d = files();
    d.click_header("Name");
    assert_eq!(d.app.sort, Some(Sort::ascending(0)));
    assert_eq!(d.names(), ["a.txt", "b.txt", "c.txt"]);
    d.click_header("Name");
    assert_eq!(d.app.sort, Some(Sort::descending(0)));
    assert_eq!(d.names(), ["c.txt", "b.txt", "a.txt"]);
    d.click_header("Name");
    assert_eq!(d.app.sort, None);
    assert_eq!(d.app.sort_changes, 3);
}

#[test]
fn another_column_starts_ascending() {
    let mut d = files();
    d.click_header("Name");
    d.click_header("Name");
    d.click_header("Size");
    assert_eq!(d.app.sort, Some(Sort::ascending(1)));
    assert_eq!(d.names(), ["c.txt", "a.txt", "b.txt"]);
}

#[test]
fn only_sortable_columns_are_headers_and_they_report_the_direction() {
    let mut d = files();
    let nodes = d.ctx.accessibility().nodes;
    let headers: Vec<_> = nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::ColumnHeader)
        .map(|(_, n)| n.label().unwrap().to_owned())
        .collect();
    assert_eq!(headers, ["Name", "Size"]);
    assert_eq!(d.header("Name").sort_direction(), None);
    d.click_header("Size");
    assert_eq!(d.header("Size").sort_direction(), Some(AxSort::Ascending));
    d.click_header("Size");
    assert_eq!(d.header("Size").sort_direction(), Some(AxSort::Descending));
}

#[test]
fn the_keyboard_sorts_a_focused_header() {
    let mut d = files();
    d.key(Key::Tab);
    d.key(Key::Enter);
    assert_eq!(d.app.sort, Some(Sort::ascending(0)));
    d.key(Key::Space);
    assert_eq!(
        d.app.sort.map(|s| s.direction),
        Some(SortDirection::Descending)
    );
}

#[test]
fn without_a_binding_headers_stay_plain_text() {
    struct Plain;
    impl App for Plain {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let columns = [TableColumn::new("Name").sortable()];
            ui.table(&columns, 1).show(|row, _| {
                row.text("a");
            });
        }
    }
    let d = Driver::with_size(Plain, 300.0, 200.0);
    assert!(!d.nodes().iter().any(|(_, n)| n.role() == Role::ColumnHeader));
}
