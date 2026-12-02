//! Calendar and date picker.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Date, Key, Locale, Ui};

fn date(year: i32, month: u8, day: u8) -> Option<Date> {
    Some(Date::new(year, month, day).unwrap())
}

struct Month {
    day: Option<Date>,
    min: Option<Date>,
    max: Option<Date>,
    changes: u32,
}

impl Month {
    fn on(day: Option<Date>) -> Month {
        Month {
            day,
            min: None,
            max: None,
            changes: 0,
        }
    }
}

impl App for Month {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let calendar = ui.calendar(&mut self.day);
        let calendar = calendar.when_some(self.min, |c, min| c.min(min));
        let calendar = calendar.when_some(self.max, |c, max| c.max(max));
        self.changes += u32::from(calendar.changed());
    }
}

fn heading<A: App>(d: &Driver<A>) -> String {
    let nodes = d.nodes();
    let group = nodes.iter().rfind(|(_, n)| n.role() == Role::Group);
    group.unwrap().1.label().unwrap().to_owned()
}

/// Day names from the top left.
fn days<A: App>(d: &Driver<A>) -> Vec<String> {
    (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label().map(str::to_owned))
        .filter(|label| label.len() == 10 && label.as_bytes()[4] == b'-')
        .collect()
}

#[test]
fn it_shows_six_weeks_around_the_selected_month() {
    let d = Driver::new(Month::on(date(2026, 3, 9)));
    assert_eq!(heading(&d), "March 2026");
    let days = days(&d);
    assert_eq!(days.len(), 42);
    // March 1, 2026 is a Sunday, where English weeks start.
    assert_eq!(
        (days[0].as_str(), days[41].as_str()),
        ("2026-03-01", "2026-04-11")
    );
    let selected = d.node(Role::Button, "2026-03-09");
    assert_eq!(selected.is_selected(), Some(true));
    assert_eq!(
        d.node(Role::Button, "2026-03-10").is_selected(),
        Some(false)
    );
}

#[test]
fn days_outside_the_supported_years_leave_blank_cells() {
    let first = Driver::new(Month::on(date(1, 1, 1)));
    let last = Driver::new(Month::on(date(9999, 12, 31)));
    let day_bounds = |d: &Driver<Month>, date| d.node(Role::Button, date).bounds().unwrap();
    let first_day = day_bounds(&first, "0001-01-01");
    let last_day = day_bounds(&last, "9999-12-31");
    assert_eq!(
        first_day.x0,
        first_day.x1 - first_day.x0,
        "Monday is in the second column"
    );
    assert_eq!(
        last_day.x0,
        5.0 * (last_day.x1 - last_day.x0),
        "Friday is in the sixth column"
    );
    assert_eq!(days(&first).len(), 41);
    assert_eq!(days(&last).len(), 34);
    let _ = accesskit_consumer::Tree::new(last.ctx.accessibility(), true);
}

#[test]
fn clicking_a_day_selects_it_and_the_arrows_turn_the_month() {
    let mut d = Driver::new(Month::on(date(2026, 3, 9)));
    d.click(Role::Button, "2026-03-20");
    assert_eq!((d.app.day, d.app.changes), (date(2026, 3, 20), 1));
    d.click(Role::Button, "2026-03-20");
    assert_eq!(
        d.app.changes, 1,
        "clicking the same day again is not a change"
    );
    d.click(Role::Button, "Next month");
    d.frame();
    assert_eq!(heading(&d), "April 2026");
    assert_eq!(
        d.app.day,
        date(2026, 3, 20),
        "changing the month keeps the value"
    );
    d.click(Role::Button, "Previous month");
    d.click(Role::Button, "Previous month");
    d.frame();
    assert_eq!(heading(&d), "February 2026");
    // A neighboring month's day selects it and turns the month.
    d.click(Role::Button, "2026-03-03");
    d.frame();
    assert_eq!(d.app.day, date(2026, 3, 3));
    assert_eq!(heading(&d), "March 2026");
    d.app.day = date(2027, 12, 25);
    d.frame();
    d.frame();
    assert_eq!(heading(&d), "December 2027");
}

#[test]
fn the_keyboard_moves_by_days_weeks_and_months() {
    let mut d = Driver::new(Month::on(date(2026, 3, 9)));
    d.click(Role::Button, "2026-03-11");
    for (key, expected) in [
        (Key::Right, date(2026, 3, 12)),
        (Key::Down, date(2026, 3, 19)),
        (Key::Left, date(2026, 3, 18)),
        (Key::Up, date(2026, 3, 11)),
        // March 11 is a Wednesday.
        (Key::Home, date(2026, 3, 8)),
        (Key::End, date(2026, 3, 14)),
        (Key::PageDown, date(2026, 4, 14)),
        (Key::PageUp, date(2026, 3, 14)),
    ] {
        d.key(key);
        assert_eq!(d.app.day, expected, "{key:?}");
    }
    d.app.day = date(2026, 3, 31);
    d.frame();
    d.key(Key::Right);
    d.frame();
    assert_eq!(
        (d.app.day, heading(&d).as_str()),
        (date(2026, 4, 1), "April 2026")
    );
}

#[test]
fn days_outside_the_limits_cannot_be_chosen() {
    let mut d = Driver::new(Month {
        min: date(2026, 3, 5),
        max: date(2026, 3, 20),
        ..Month::on(date(2026, 3, 9))
    });
    assert!(d.node(Role::Button, "2026-03-04").is_disabled());
    assert!(!d.node(Role::Button, "2026-03-05").is_disabled());
    d.click(Role::Button, "2026-03-25");
    assert_eq!((d.app.day, d.app.changes), (date(2026, 3, 9), 0));
    d.click(Role::Button, "2026-03-19");
    d.key(Key::Down);
    assert_eq!(d.app.day, date(2026, 3, 20));
    d.key(Key::PageUp);
    assert_eq!(d.app.day, date(2026, 3, 5));
}

#[test]
fn the_locale_names_the_months_and_starts_the_week() {
    let mut d = Driver::new(Month::on(date(2026, 3, 9)));
    d.ctx.set_locale(Locale::zh_cn());
    d.frame();
    assert_eq!(heading(&d), "2026年3月");
    // Chinese weeks start on Monday, so Sunday March 1 ends the first row.
    let days = days(&d);
    assert_eq!(
        (days[0].as_str(), days[6].as_str()),
        ("2026-02-23", "2026-03-01")
    );
    assert!(d.nodes().iter().any(|(_, n)| n.label() == Some("上个月")));
}

struct Picker {
    day: Option<Date>,
    changes: u32,
}

impl App for Picker {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        let picker = ui.date_picker(&mut self.day);
        self.changes += u32::from(picker.changed());
    }
}

fn open(d: &mut Driver<Picker>) {
    let trigger = d.first(Role::ComboBox);
    d.click_node(&trigger);
    d.frame();
}

#[test]
fn the_picker_shows_the_date_and_closes_on_a_choice() {
    let mut d = Driver::new(Picker {
        day: None,
        changes: 0,
    });
    let node = d.first(Role::ComboBox);
    assert_eq!(
        (node.value(), node.placeholder()),
        (None, Some("Pick a date"))
    );
    d.app.day = date(2026, 3, 9);
    d.frame();
    assert_eq!(d.first(Role::ComboBox).value(), Some("2026-03-09"));
    assert!(days(&d).is_empty());
    open(&mut d);
    assert_eq!(d.first(Role::ComboBox).is_expanded(), Some(true));
    assert_eq!(days(&d).len(), 42);
    d.click(Role::Button, "2026-03-17");
    d.frame();
    assert_eq!((d.app.day, d.app.changes), (date(2026, 3, 17), 1));
    assert!(days(&d).is_empty(), "closes after a pick");
    assert_eq!(d.first(Role::ComboBox).value(), Some("2026-03-17"));
}

#[test]
fn the_picker_works_from_the_keyboard() {
    // Tall enough for the calendar to open below the button.
    let picker = Picker {
        day: date(2026, 3, 9),
        changes: 0,
    };
    let mut d = Driver::with_size(picker, 400.0, 600.0);
    open(&mut d);
    d.click(Role::Button, "2026-03-10");
    d.frame();
    d.key(Key::Enter);
    d.frame();
    assert_eq!(days(&d).len(), 42);
    assert_eq!(d.app.day, date(2026, 3, 10));
    d.key(Key::Down);
    d.key(Key::Right);
    assert_eq!(d.app.day, date(2026, 3, 18));
    assert_eq!(days(&d).len(), 42, "arrow keys do not close it");
    d.key(Key::Enter);
    d.frame();
    assert!(days(&d).is_empty());
    assert_eq!(d.app.day, date(2026, 3, 18));
    d.key(Key::Enter);
    d.frame();
    d.key(Key::Escape);
    d.frame();
    assert!(days(&d).is_empty());
    open(&mut d);
    d.click(Role::Button, "Other");
    d.frame();
    assert!(days(&d).is_empty());
    assert_eq!(d.app.day, date(2026, 3, 18));
}

fn range(first: u8, last: u8) -> Option<(Date, Date)> {
    Some((date(2026, 3, first).unwrap(), date(2026, 3, last).unwrap()))
}

struct Span {
    range: Option<(Date, Date)>,
    picker: bool,
    changes: u32,
}

impl Span {
    fn on(range: Option<(Date, Date)>) -> Span {
        Span {
            range,
            picker: false,
            changes: 0,
        }
    }
}

impl App for Span {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let changed = match self.picker {
            true => ui.date_range_picker(&mut self.range).changed(),
            false => ui.calendar_range(&mut self.range).changed(),
        };
        self.changes += u32::from(changed);
    }
}

/// The days drawn as chosen, as days of March.
fn chosen<A: App>(d: &Driver<A>) -> Vec<String> {
    (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Button && n.is_selected() == Some(true))
        .filter_map(|(_, n)| n.label().map(|label| label[8..].to_owned()))
        .collect()
}

#[test]
fn two_clicks_choose_a_range_in_either_order() {
    let mut d = Driver::new(Span::on(range(9, 11)));
    assert_eq!(chosen(&d), ["09", "10", "11"]);
    d.click(Role::Button, "2026-03-20");
    d.frame();
    assert_eq!(
        (d.app.range, d.app.changes),
        (range(9, 11), 0),
        "the value waits for the second day"
    );
    assert_eq!(chosen(&d), ["20"], "the range begun replaces the one shown");
    // The earlier day second: the ends are put in order.
    d.click(Role::Button, "2026-03-17");
    d.frame();
    assert_eq!((d.app.range, d.app.changes), (range(17, 20), 1));
    assert_eq!(chosen(&d), ["17", "18", "19", "20"]);
    // The same day twice is that day alone.
    d.click(Role::Button, "2026-03-05");
    d.click(Role::Button, "2026-03-05");
    d.frame();
    assert_eq!((d.app.range, d.app.changes), (range(5, 5), 2));
}

#[test]
fn a_range_begun_follows_the_pointer_and_escape_gives_it_up() {
    let mut d = Driver::new(Span::on(range(2, 2)));
    d.click(Role::Button, "2026-03-10");
    let at = common::center(&d.node(Role::Button, "2026-03-13"));
    d.ctx.input.pointer = Some(at);
    d.frame();
    d.frame();
    assert_eq!(chosen(&d), ["10", "11", "12", "13"]);
    assert_eq!(d.app.range, range(2, 2));
    d.key(Key::Escape);
    d.frame();
    assert_eq!(chosen(&d), ["02"], "the value is shown again");
    assert_eq!((d.app.range, d.app.changes), (range(2, 2), 0));
}

#[test]
fn a_range_is_chosen_from_the_keyboard() {
    let mut d = Driver::new(Span::on(range(9, 11)));
    d.key(Key::Tab);
    d.key(Key::Tab);
    d.key(Key::Tab);
    // From the last day of the range.
    d.key(Key::Right);
    d.key(Key::Space);
    assert_eq!(d.app.range, range(9, 11));
    d.key(Key::Down);
    d.frame();
    assert_eq!(
        chosen(&d).len(),
        8,
        "the range reaches to the keyboard's day"
    );
    d.key(Key::Enter);
    d.frame();
    assert_eq!((d.app.range, d.app.changes), (range(12, 19), 1));
}

#[test]
fn a_range_stays_inside_the_limits() {
    struct Limited(Option<(Date, Date)>);
    impl App for Limited {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (min, max) = range(5, 20).unwrap();
            ui.calendar_range(&mut self.0).min(min).max(max);
        }
    }
    let mut d = Driver::new(Limited(range(10, 10)));
    assert!(d.node(Role::Button, "2026-03-04").is_disabled());
    d.click(Role::Button, "2026-03-04");
    d.click(Role::Button, "2026-03-06");
    d.click(Role::Button, "2026-03-25");
    assert_eq!(
        d.app.0,
        range(10, 10),
        "a day outside the limits is not an end"
    );
    d.click(Role::Button, "2026-03-20");
    assert_eq!(d.app.0, range(6, 20));
}

#[test]
fn the_range_picker_closes_when_both_ends_are_chosen() {
    let app = Span {
        picker: true,
        ..Span::on(None)
    };
    let mut d = Driver::with_size(app, 400.0, 600.0);
    let node = d.first(Role::ComboBox);
    assert_eq!(
        (node.value(), node.placeholder()),
        (None, Some("Pick a date range"))
    );
    let open = |d: &mut Driver<Span>| {
        let trigger = d.first(Role::ComboBox);
        d.click_node(&trigger);
        d.frame();
    };
    d.app.range = range(9, 11);
    d.frame();
    open(&mut d);
    d.click(Role::Button, "2026-03-17");
    d.frame();
    assert_eq!(days(&d).len(), 42, "one end does not close it");
    // Closed halfway, the value is as it was, and the next opening starts again.
    d.key(Key::Escape);
    d.frame();
    assert!(days(&d).is_empty());
    assert_eq!((d.app.range, d.app.changes), (range(9, 11), 0));
    open(&mut d);
    assert_eq!(chosen(&d), ["09", "10", "11"]);
    d.click(Role::Button, "2026-03-17");
    d.click(Role::Button, "2026-03-19");
    d.frame();
    assert!(days(&d).is_empty());
    assert_eq!((d.app.range, d.app.changes), (range(17, 19), 1));
    let value = d.first(Role::ComboBox);
    assert_eq!(value.value(), Some("2026-03-17 – 2026-03-19"));
}

#[test]
fn dragging_from_one_day_to_another_chooses_the_range() {
    let mut d = Driver::new(Span::on(range(2, 2)));
    let at = |d: &Driver<Span>, day| common::center(&d.node(Role::Button, day));
    d.ctx.input.pointer = Some(at(&d, "2026-03-10"));
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some(at(&d, "2026-03-12"));
    d.frame();
    assert_eq!(chosen(&d), ["10", "11", "12"], "the range follows the drag");
    // Off the days, the range stays where it reached.
    d.ctx.input.pointer = Some((1.0, 1.0));
    d.frame();
    assert_eq!(chosen(&d), ["10", "11", "12"]);
    d.ctx.input.pointer = Some(at(&d, "2026-03-13"));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!((d.app.range, d.app.changes), (range(10, 13), 1));
}
