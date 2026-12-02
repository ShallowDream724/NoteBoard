//! Radios, collapsibles, number inputs and tables.

mod common;

use common::Driver;
use cpui::accesskit::{Role, Toggled};
use cpui::{Align, App, Key, Style, TableColumn, Theme, Ui};

#[derive(Default)]
struct Page {
    plan: u8,
    open: bool,
    body_built: u32,
    amount: f64,
    amount_changes: u32,
    picked: Option<usize>,
    activated: Option<usize>,
    row_clicks: u32,
    selection_changes: u32,
    enter_leaked: bool,
    menu_open: bool,
    hovered_row: Option<usize>,
    removed: Option<usize>,
    cells: Vec<(usize, usize)>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.cells.clear();
        ui.container(Style::column().p(20).gap(10).w(360)).children(|ui| {
            for (value, name) in [(0u8, "免费"), (1, "专业"), (2, "团队")] {
                ui.radio(&mut self.plan, value, name);
            }
            let open = ui.collapsible("高级设置").children(|ui| {
                self.body_built += 1;
                ui.text("折叠的内容");
            });
            self.open = open.is_some();
            let amount = ui.number_input(&mut self.amount, 0.0..=10.0).response();
            self.amount_changes += u32::from(amount.changed());
            let columns = [
                TableColumn::new("名称"),
                TableColumn::new("大小").w(80).align(Align::End),
            ];
            let cells = &mut self.cells;
            let table = ui.table(&columns, 100).row_height(20.0).h(120);
            let result = table.selected(&mut self.picked).show(|row, i| {
                for column in 0..2 {
                    cells.push((i, column));
                    row.text(format_args!("{i}-{column}"));
                }
                row.tooltip(format_args!("第 {i} 行"));
            });
            if result.activated().is_some() {
                self.activated = result.activated();
            }
            self.row_clicks += u32::from(result.response().clicked());
            self.selection_changes += u32::from(result.response().changed());
            self.enter_leaked |= ui.key_pressed(Key::Enter);
            let menu = ui.context_menu(&result.response());
            let remove = menu.children(|ui| ui.menu_item("删除").clicked());
            self.menu_open = remove.is_some();
            self.hovered_row = result.hovered();
            if remove == Some(true) {
                self.removed = self.picked;
            }
        });
    }
}

fn page() -> Driver<Page> {
    let app = Page {
        amount: 5.0,
        ..Page::default()
    };
    Driver::with_size(app, 400.0, 500.0)
}

#[test]
fn radios_select_one_value() {
    let mut d = page();
    assert_eq!(
        d.node(Role::RadioButton, "免费").toggled(),
        Some(Toggled::True)
    );
    let team = d.node(Role::RadioButton, "团队");
    d.click_node(&team);
    assert_eq!(d.app.plan, 2);
    assert_eq!(
        d.node(Role::RadioButton, "团队").toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        d.node(Role::RadioButton, "免费").toggled(),
        Some(Toggled::False)
    );
}

#[test]
fn collapsing_builds_its_body_only_when_open() {
    let mut d = page();
    assert_eq!(d.app.body_built, 0);
    let header = d.node(Role::Button, "高级设置");
    assert_eq!(header.is_expanded(), Some(false));
    d.click_node(&header);
    assert!(d.app.open && d.app.body_built > 0);
    assert_eq!(d.node(Role::Button, "高级设置").is_expanded(), Some(true));
}

/// Content is built until collapsing finishes.
#[test]
fn collapsing_animates_its_height() {
    let mut d = page();
    // The driver disables motion by default.
    d.ctx.set_themes(Theme::light(), Theme::dark());
    let start = std::time::Instant::now();
    let mut ms = 0;
    let below = |d: &Driver<Page>| d.first(Role::SpinButton).bounds().unwrap().y0;
    let mut step = |d: &mut Driver<Page>| {
        ms += 20;
        d.ctx.input.time = Some(start + std::time::Duration::from_millis(ms));
        d.frame();
        below(d)
    };
    let closed = step(&mut d);
    let header = common::center(&d.node(Role::Button, "高级设置"));
    let click = |d: &mut Driver<Page>, step: &mut dyn FnMut(&mut Driver<Page>) -> f64| {
        d.ctx.input.pointer = Some(header);
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        step(d);
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
    };
    click(&mut d, &mut step);
    let opening: Vec<f64> = (0..3).map(|_| step(&mut d)).collect();
    assert!(
        opening.windows(2).all(|w| w[0] < w[1]) && closed < opening[0],
        "widgets below move down frame by frame while opening: {closed} {opening:?}"
    );
    let open = (0..20).map(|_| step(&mut d)).last().unwrap();
    assert!(opening[2] < open);
    assert_eq!(
        step(&mut d),
        open,
        "nothing moves after the transition ends"
    );

    click(&mut d, &mut step);
    let closing = step(&mut d);
    assert!(
        closed < closing && closing < open,
        "halfway closed: {closing}"
    );
    assert!(d.app.open, "content stays while closing");
    let built = d.app.body_built;
    let path: Vec<f64> = (0..20).map(|_| step(&mut d)).collect();
    // No jump at the last step: the gap collapses with the height.
    let last = (path.windows(2).map(|w| w[0] - w[1])).rfind(|&moved| moved > 0.0);
    assert!(
        last.unwrap() < (open - closed) / 3.0,
        "frames while closing: {closing} {path:?}"
    );
    let end = path[19];
    assert_eq!(end, closed, "back in place once closed");
    assert!(!d.app.open);
    step(&mut d);
    assert!(d.app.body_built > built);
    let settled = d.app.body_built;
    step(&mut d);
    assert_eq!(
        d.app.body_built, settled,
        "content is not built once closed"
    );
}

#[test]
fn number_input_steps_parses_and_clamps() {
    let mut d = page();
    let plus = d.node(Role::Button, "Increase");
    d.click_node(&plus);
    assert_eq!((d.app.amount, d.app.amount_changes), (6.0, 1));
    // Valid input applies at once; out of range clamps.
    let input = d.first(Role::SpinButton);
    assert_eq!(input.value(), Some("6"));
    assert_eq!(input.numeric_value(), Some(6.0));
    assert_eq!(
        (input.min_numeric_value(), input.max_numeric_value()),
        (Some(0.0), Some(10.0))
    );
    d.click_node(&input);
    d.key(Key::SelectAll);
    d.type_text("3.5");
    assert_eq!(d.app.amount, 3.5);
    d.key(Key::SelectAll);
    d.type_text("abc");
    assert_eq!(d.app.amount, 3.5, "not a number keeps the old value");
    d.key(Key::SelectAll);
    d.type_text("99");
    assert_eq!(d.app.amount, 10.0);
    d.key(Key::Down);
    assert_eq!(d.app.amount, 9.0);
}

#[test]
fn table_builds_visible_rows_and_reports_clicks() {
    let mut d = page();
    let rows: Vec<usize> = d.app.cells.iter().map(|&(row, _)| row).collect();
    assert_eq!(rows.first(), Some(&0));
    assert!(
        rows.iter().all(|&row| row < 8),
        "only visible rows are built: {rows:?}"
    );
    assert!(d.app.cells.contains(&(0, 1)));
    d.click_at(row_point(&d, 2));
    assert_eq!(d.app.picked, Some(2));
}

#[test]
fn arrow_keys_move_the_table_selection_and_keep_it_visible() {
    let mut d = page();
    d.click_at(row_point(&d, 0));
    assert_eq!(d.app.picked, Some(0));
    for _ in 0..3 {
        d.key(Key::Down);
    }
    assert_eq!(d.app.picked, Some(3));
    d.key(Key::End);
    assert_eq!(d.app.picked, Some(99));
    d.frame();
    assert!(d.app.cells.contains(&(99, 0)), "{:?}", d.app.cells.last());
    d.key(Key::Up);
    assert_eq!(d.app.picked, Some(98));
}

#[test]
fn page_keys_and_a_selection_set_by_the_app_keep_the_row_visible() {
    let mut d = page();
    d.click_at(row_point(&d, 0));
    d.key(Key::PageDown);
    // About 4 rows are visible, one page.
    let page = d.app.picked.unwrap();
    assert!((3..=5).contains(&page), "{page}");
    d.key(Key::PageDown);
    assert_eq!(d.app.picked, Some(2 * page));
    d.key(Key::PageUp);
    assert_eq!(d.app.picked, Some(page));
    d.app.picked = Some(60);
    d.frame();
    d.frame();
    assert!(d.app.cells.contains(&(60, 0)), "{:?}", d.app.cells.first());
}

/// `off` disables the group; one more checkbox is disabled by itself.
#[derive(Default)]
struct Locked {
    off: bool,
    name: String,
    agree: bool,
    plan: u8,
    volume: f64,
    fruit: usize,
    amount: f64,
    clicks: u32,
    alone: bool,
}

impl App for Locked {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(360)).children(|ui| {
            ui.container(Style::default()).disabled(self.off).children(|ui| {
                ui.text_input(&mut self.name).placeholder("名字");
                ui.checkbox(&mut self.agree, "同意");
                ui.radio(&mut self.plan, 1, "专业");
                ui.slider(&mut self.volume, 0.0..=10.0);
                ui.select(&mut self.fruit, &[(0, "苹果"), (1, "香蕉")]);
                ui.number_input(&mut self.amount, 0.0..=10.0);
                self.clicks += u32::from(ui.button("提交").clicked());
            });
            ui.checkbox(&mut self.alone, "单独停用").disabled(true);
        });
    }
}

#[test]
fn a_disabled_scope_ignores_pointer_and_keyboard() {
    let mut d = Driver::with_size(
        Locked {
            off: true,
            ..Locked::default()
        },
        400.0,
        500.0,
    );
    let roles = [
        Role::TextInput,
        Role::CheckBox,
        Role::RadioButton,
        Role::Slider,
        Role::ComboBox,
        Role::Button,
    ];
    for role in roles {
        let node = d.first(role);
        assert!(node.is_disabled(), "{role:?} should be marked disabled");
        d.click_node(&node);
    }
    for _ in 0..4 {
        d.key(Key::Tab);
        d.ctx.input.keys.push(Key::Space);
        d.ctx.input.text.push('x');
        d.frame();
    }
    let app = &d.app;
    assert_eq!((app.name.as_str(), app.agree, app.plan), ("", false, 0));
    assert_eq!(
        (app.volume, app.fruit, app.amount, app.clicks),
        (0.0, 0, 0.0, 0)
    );
    assert!(
        !app.alone,
        "a checkbox disabled on its own does not respond"
    );
}

#[test]
fn the_same_widgets_respond_when_the_scope_is_enabled() {
    let mut d = Driver::with_size(Locked::default(), 400.0, 500.0);
    for role in [Role::CheckBox, Role::RadioButton] {
        let node = d.first(role);
        assert!(!node.is_disabled());
        d.click_node(&node);
    }
    assert!(d.app.agree && d.app.plan == 1);
    let nodes = d.nodes();
    let boxes: Vec<bool> = (nodes.iter())
        .filter(|(_, n)| n.role() == Role::CheckBox)
        .map(|(_, n)| n.is_disabled())
        .collect();
    assert_eq!(boxes, [false, true]);
}

#[derive(Default)]
struct Filled {
    text: String,
    number: f64,
    level: f64,
    choice: usize,
    widths: [f32; 5],
}

impl App for Filled {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().w(300).gap(8)).children(|ui| {
            let button = ui.button("确定").w_fill().response();
            let text = ui.text_input(&mut self.text).w_fill().response();
            let slider = ui.slider(&mut self.level, 0.0..=1.0).w_fill().response();
            let options = [(0, "甲"), (1, "乙")];
            let select = ui.select(&mut self.choice, &options).w_fill().response();
            let number = ui.number_input(&mut self.number, 0.0..=9.0).w_fill().response();
            self.widths = [button, text, slider, select, number].map(|r| r.rect().w);
        });
    }
}

#[test]
fn w_fill_makes_each_control_take_the_container_width() {
    let mut d = Driver::new(Filled::default());
    d.frame();
    let [button, text, slider, select, number] = d.app.widths;
    assert_eq!([button, text, slider, select], [300.0; 4]);
    assert!((200.0..300.0).contains(&number), "{number}");
}

/// A point in row `row`: a 20 px header, a 1 px line, then 20 px rows.
fn row_point(d: &Driver<Page>, row: usize) -> (f32, f32) {
    let b = d.first(Role::Table).bounds().unwrap();
    (
        b.x0 as f32 + 40.0,
        b.y0 as f32 + 21.0 + (row as f32 + 0.5) * 20.0,
    )
}

#[test]
fn double_click_activates_a_table_row() {
    let mut d = page();
    let at = row_point(&d, 2);
    d.click_at(at);
    assert_eq!((d.app.picked, d.app.activated), (Some(2), None));
    d.click_at(at);
    assert_eq!((d.app.picked, d.app.activated), (Some(2), Some(2)));
    assert_eq!((d.app.row_clicks, d.app.selection_changes), (2, 1));
}

#[test]
fn enter_activates_the_selected_row_and_is_not_passed_on() {
    let mut d = page();
    d.click_at(row_point(&d, 0));
    d.key(Key::Down);
    // Arrow selection is not a click.
    assert_eq!((d.app.picked, d.app.row_clicks), (Some(1), 1));
    d.key(Key::Enter);
    assert_eq!(d.app.activated, Some(1));
    assert!(
        !d.app.enter_leaked,
        "enter still reached the ui after the table"
    );
}

#[test]
fn secondary_click_selects_the_row_and_opens_the_table_menu() {
    let mut d = page();
    d.ctx.input.pointer = Some(row_point(&d, 3));
    d.frame();
    d.ctx.input.secondary = true;
    d.frame();
    d.frame();
    assert_eq!((d.app.picked, d.app.activated), (Some(3), None));
    assert!(d.app.menu_open);
    assert_eq!(d.app.row_clicks, 0);

    d.click_node(&d.first(Role::MenuItem));
    d.frame();
    assert_eq!(d.app.removed, Some(3));
    assert!(!d.app.menu_open);
}

#[test]
fn a_hovered_row_shows_its_own_tooltip() {
    let mut d = page();
    let start = std::time::Instant::now();
    let tooltip = |d: &Driver<Page>| {
        let nodes = d.nodes();
        let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
        let texts = nodes.iter().filter(|(id, _)| tip.children().contains(id));
        texts.filter_map(|(_, n)| n.value()).next().map(str::to_owned)
    };
    d.ctx.input.time = Some(start);
    d.ctx.input.pointer = Some(row_point(&d, 1));
    d.frame();
    d.frame();
    assert_eq!(d.app.hovered_row, Some(1));
    assert_eq!(tooltip(&d), None, "not shown before the hover delay");

    d.ctx.input.time = Some(start + std::time::Duration::from_millis(600));
    d.frame();
    assert_eq!(tooltip(&d).as_deref(), Some("第 1 行"));

    // Right after one tooltip the next shows without the wait.
    d.ctx.input.pointer = Some(row_point(&d, 2));
    d.frame();
    d.frame();
    assert_eq!(d.app.hovered_row, Some(2));
    assert_eq!(tooltip(&d).as_deref(), Some("第 2 行"));

    // Away for a while, the wait is back.
    d.ctx.input.pointer = None;
    d.frame();
    d.ctx.input.time = Some(start + std::time::Duration::from_millis(3000));
    d.ctx.input.pointer = Some(row_point(&d, 1));
    d.frame();
    d.frame();
    assert_eq!(tooltip(&d), None);
    d.ctx.input.time = Some(start + std::time::Duration::from_millis(3400));
    d.frame();
    assert_eq!(tooltip(&d).as_deref(), Some("第 1 行"));
}

#[derive(Default)]
struct Listing {
    list: Option<cpui::Response>,
    menu: bool,
    count: u64,
}

impl App for Listing {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let list = ui.list(100).row_height(20.0).h(200).show(|ui, row| {
            ui.button(format_args!("第 {row} 行")).ghost().small();
        });
        self.menu |= ui
            .context_menu(&list)
            .children(|ui| ui.menu_item("全部复制").clicked())
            .is_some();
        self.list = Some(list);
        ui.slider(&mut self.count, 0..=1000).step(1);
    }
}

#[test]
fn a_list_reports_the_pointer_over_its_rows_and_opens_its_menu() {
    let mut d = Driver::with_size(Listing::default(), 300.0, 300.0);
    let r = d.app.list.unwrap().rect();
    assert!(r.h > 100.0, "{r:?}");
    // A button in a row counts as over the list.
    d.ctx.input.pointer = Some((r.x + 20.0, r.y + 10.0));
    d.frame();
    d.frame();
    assert!(d.app.list.unwrap().hovered());
    d.ctx.input.secondary = true;
    d.frame();
    d.frame();
    assert!(d.app.menu, "right click opens the list's menu");
}
