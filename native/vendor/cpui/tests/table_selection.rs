//! Multiple selection in tables.

mod common;

use std::collections::BTreeSet;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, TableColumn, Ui};

#[derive(Default)]
struct Page {
    picked: BTreeSet<usize>,
    last: Option<usize>,
    changes: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [TableColumn::new("名称")];
        let table = ui.table(&columns, 8).row_height(20.0).h(240);
        let table = table.selected(&mut self.last).selection(&mut self.picked);
        let result = table.show(|row, i| {
            row.text(format_args!("第 {i} 行"));
        });
        self.changes += u32::from(result.changed());
    }
}

fn click(d: &mut Driver<Page>, row: usize, command: bool, shift: bool) {
    let rows: Vec<_> = (d.nodes().into_iter()).filter(|(_, n)| n.role() == Role::Row).collect();
    (d.ctx.input.command, d.ctx.input.shift) = (command, shift);
    d.click_node(&rows[row].1);
    (d.ctx.input.command, d.ctx.input.shift) = (false, false);
}

fn picked(d: &Driver<Page>) -> Vec<usize> {
    d.app.picked.iter().copied().collect()
}

#[test]
fn clicks_select_one_row_toggle_with_command_and_extend_with_shift() {
    let mut d = Driver::new(Page::default());
    click(&mut d, 1, false, false);
    assert_eq!((picked(&d), d.app.last), (vec![1], Some(1)));
    click(&mut d, 4, true, false);
    assert_eq!(picked(&d), [1, 4]);
    click(&mut d, 4, true, false);
    assert_eq!(picked(&d), [1]);
    // Shift selects from the last anchor.
    click(&mut d, 6, false, true);
    assert_eq!(picked(&d), [4, 5, 6]);
    click(&mut d, 2, false, true);
    assert_eq!(picked(&d), [2, 3, 4]);
    click(&mut d, 0, false, false);
    assert_eq!(picked(&d), [0]);
    let selected: Vec<_> = (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Row)
        .map(|(_, n)| n.is_selected())
        .collect();
    assert_eq!(selected[..2], [Some(true), Some(false)]);
}

#[test]
fn the_keyboard_moves_extends_and_selects_all() {
    let mut d = Driver::new(Page::default());
    click(&mut d, 2, false, false);
    d.key(Key::Down);
    assert_eq!(picked(&d), [3]);
    d.ctx.input.shift = true;
    d.key(Key::Down);
    d.key(Key::Down);
    assert_eq!(
        picked(&d),
        [3, 4, 5],
        "Shift with an arrow extends from the anchor"
    );
    d.key(Key::Up);
    assert_eq!(picked(&d), [3, 4]);
    d.ctx.input.shift = false;
    d.key(Key::SelectAll);
    assert_eq!(picked(&d), (0..8).collect::<Vec<_>>());
    let changes = d.app.changes;
    d.key(Key::SelectAll);
    d.frame();
    assert_eq!(d.app.changes, changes);
}

#[test]
fn a_secondary_click_keeps_a_selection_it_lands_on() {
    let mut d = Driver::new(Page::default());
    click(&mut d, 1, false, false);
    click(&mut d, 3, false, true);
    let rows: Vec<_> = (d.nodes().into_iter()).filter(|(_, n)| n.role() == Role::Row).collect();
    let secondary = |d: &mut Driver<Page>, row: usize| {
        d.ctx.input.pointer = Some(common::center(&rows[row].1));
        d.ctx.input.secondary = true;
        d.frame();
        d.frame();
    };
    secondary(&mut d, 2);
    assert_eq!(picked(&d), [1, 2, 3]);
    secondary(&mut d, 6);
    assert_eq!(picked(&d), [6]);
}

struct Wide;

impl App for Wide {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [
            TableColumn::new("名称").w(120).resizable(),
            TableColumn::new("大小"),
        ];
        ui.table(&columns, 3).row_height(20.0).show(|row, i| {
            row.text(format_args!("甲{i}"));
            row.text(format_args!("乙{i}"));
        });
    }
}

/// No narrower than the minimum; a double click restores the declared width.
#[test]
fn dragging_a_header_edge_resizes_the_column() {
    let mut d = Driver::new(Wide);
    // Left edges of the second column's header and body text.
    let second = |d: &Driver<Wide>| {
        let left = |value: &str| {
            let nodes = d.nodes();
            let found = nodes.iter().find(|(_, n)| n.value() == Some(value));
            found.unwrap().1.bounds().unwrap().x0
        };
        (left("大小"), left("乙0"))
    };
    assert_eq!(
        second(&d),
        (145.0, 145.0),
        "border 1, padding 12, first column 120, gap 12"
    );
    // The handle is 7 wide, centered at 129.5.
    let drag = |d: &mut Driver<Wide>, from: f32, x: f32| {
        d.ctx.input.pointer = Some((from, 11.0));
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        d.frame();
        d.ctx.input.pointer = Some((x, 11.0));
        d.frame();
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
        d.frame();
        d.frame();
    };
    drag(&mut d, 129.5, 209.5);
    assert_eq!(
        second(&d),
        (225.0, 225.0),
        "the handle's centre follows the pointer: 80 wider"
    );
    drag(&mut d, 209.5, 20.0);
    assert_eq!(
        second(&d),
        (65.0, 65.0),
        "not below the minimum width of 40"
    );
    // The handle is now at 13 + 40 - 3.5.
    let at = (49.5, 11.0);
    d.click_at(at);
    d.click_at(at);
    d.frame();
    assert_eq!(second(&d), (145.0, 145.0));
}

/// The app's empty vector gets filled; drags write to it and its widths are used.
#[derive(Default)]
struct Kept {
    widths: Vec<f32>,
}

impl App for Kept {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [
            TableColumn::new("名称").w(120).resizable(),
            TableColumn::new("大小"),
        ];
        let table = ui.table(&columns, 3).row_height(20.0);
        table.column_widths(&mut self.widths).show(|row, i| {
            row.text(format_args!("甲{i}"));
            row.text(format_args!("乙{i}"));
        });
    }
}

#[test]
fn column_widths_can_be_bound_to_the_application() {
    let mut d = Driver::new(Kept::default());
    assert_eq!(
        d.app.widths,
        [-1.0, -1.0],
        "columns never dragged are negative"
    );
    let second = |d: &Driver<Kept>| {
        let nodes = d.nodes();
        let found = nodes.iter().find(|(_, n)| n.value() == Some("乙0"));
        found.unwrap().1.bounds().unwrap().x0
    };
    d.ctx.input.pointer = Some((129.5, 11.0));
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((209.5, 11.0));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(d.app.widths, [200.0, -1.0]);
    assert_eq!(second(&d), 225.0);
    d.app.widths = vec![60.0, -1.0];
    d.frame();
    d.frame();
    assert_eq!(second(&d), 85.0);
}

/// With nothing selected, keys toward the end start from the end, as in a list box.
#[test]
fn without_a_selection_keys_start_from_the_end_they_point_to() {
    for (key, row) in [
        (Key::Down, 0),
        (Key::PageDown, 0),
        (Key::Home, 0),
        (Key::Up, 7),
        (Key::PageUp, 7),
        (Key::End, 7),
    ] {
        let mut d = Driver::new(Page::default());
        d.key(Key::Tab);
        d.key(key);
        assert_eq!(d.app.last, Some(row), "{key:?}");
    }
}

/// The edge is a Tab stop: arrows step the width, Enter restores the declared one.
#[test]
fn the_keyboard_resizes_a_column_from_its_edge() {
    let mut d = Driver::new(Wide);
    let second = |d: &Driver<Wide>| {
        let nodes = d.nodes();
        let found = nodes.iter().find(|(_, n)| n.value() == Some("乙0"));
        found.unwrap().1.bounds().unwrap().x0
    };
    let edge = d.node(Role::Splitter, "名称");
    let range = (edge.min_numeric_value(), edge.max_numeric_value());
    assert_eq!(edge.numeric_value(), Some(120.0));
    assert_eq!(range.0, Some(40.0));
    assert!(range.1 >= Some(120.0));
    d.key(Key::Tab);
    d.key(Key::Right);
    d.frame();
    assert_eq!(second(&d), 161.0);
    assert_eq!(d.node(Role::Splitter, "名称").numeric_value(), Some(136.0));
    for _ in 0..8 {
        d.key(Key::Left);
    }
    d.frame();
    assert_eq!(second(&d), 65.0, "not below the minimum width of 40");
    d.key(Key::Enter);
    d.frame();
    assert_eq!(second(&d), 145.0);
}
