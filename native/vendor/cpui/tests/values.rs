//! Value widgets with odd ranges and large integers, change reporting, and shrunken tables.

mod common;

use common::{Driver, center};
use cpui::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
use cpui::{App, Key, TableColumn, Ui};

struct Numbers<N> {
    value: N,
    range: std::ops::RangeInclusive<N>,
    slider: bool,
    step: Option<N>,
    changes: u32,
}

impl<N: cpui::Num + 'static> App for Numbers<N> {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().p(10).w(300).children(|ui| {
            let changed = if self.slider {
                ui.slider(&mut self.value, self.range.clone())
                    .when_some(self.step, |slider, step| slider.step(step))
                    .changed()
            } else {
                ui.number_input(&mut self.value, self.range.clone())
                    .aria_label("Value")
                    .changed()
            };
            self.changes += u32::from(changed);
        });
    }
}

fn numbers<N: cpui::Num + 'static>(
    value: N,
    range: std::ops::RangeInclusive<N>,
    slider: bool,
) -> Driver<Numbers<N>> {
    let app = Numbers {
        value,
        range,
        slider,
        step: None,
        changes: 0,
    };
    Driver::with_size(app, 320.0, 100.0)
}

#[test]
fn assistive_numeric_values_update_number_inputs() {
    fn set<N: cpui::Num + 'static>(d: &mut Driver<Numbers<N>>, value: f64) -> bool {
        let accepted = d.ctx.accessibility_action(ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: d.id(Role::SpinButton, "Value"),
            data: Some(ActionData::NumericValue(value)),
        });
        d.frame();
        accepted
    }

    let mut d = numbers(3_i32, 0..=10, false);
    assert!(set(&mut d, 7.0));
    assert_eq!((d.app.value, d.app.changes), (7, 1));
    assert!(set(&mut d, 12.0));
    assert_eq!(d.app.value, 10);
    assert!(!set(&mut d, f64::NAN));
    assert_eq!(d.app.changes, 2);

    let mut d = numbers(0.0_f64, 0.0..=10.0, false);
    assert!(set(&mut d, 2.75));
    assert_eq!(d.app.value, 2.75);

    let mut d = numbers(0_u64, 0..=u64::MAX, false);
    let big = 1_u64 << 60;
    assert!(set(&mut d, big as f64));
    assert_eq!(d.app.value, big);
}

#[test]
// The reversed range is the input under test.
#[allow(clippy::reversed_empty_ranges)]
fn a_reversed_range_is_used_in_order_instead_of_panicking() {
    let mut d = numbers(5_i32, 10..=0, false);
    d.click_node(&d.first(Role::SpinButton));
    for _ in 0..8 {
        d.key(Key::Up);
    }
    assert_eq!(d.app.value, 10, "stops at the top of the range");

    let mut d = numbers(0.5_f64, 1.0..=0.0, true);
    d.click_node(&d.first(Role::Slider));
    d.key(Key::End);
    assert_eq!(d.app.value, 1.0);
}

#[test]
fn nan_bounds_do_not_panic() {
    for (slider, role) in [(false, Role::SpinButton), (true, Role::Slider)] {
        let mut d = numbers(0.5_f64, f64::NAN..=1.0, slider);
        d.click_node(&d.first(role));
        d.key(Key::Up);
        assert!(d.app.value.is_finite());
    }
}

#[test]
fn large_integers_are_left_untouched_until_the_user_changes_them() {
    // 2^53 + 1 has no exact f64.
    let big = 9_007_199_254_740_993_u64;
    for slider in [false, true] {
        let mut d = numbers(big, 0..=u64::MAX, slider);
        d.frame();
        d.frame();
        assert_eq!((d.app.value, d.app.changes), (big, 0));
    }
    // Stepping adds an integer, not a float.
    let mut d = numbers(big, 0..=u64::MAX, false);
    d.click_node(&d.first(Role::SpinButton));
    d.key(Key::Up);
    assert_eq!(d.app.value, big + 1);
    d.app.value = u64::MAX;
    d.key(Key::Up);
    assert_eq!(d.app.value, u64::MAX);
}

#[test]
fn the_pointer_reaches_both_slider_endpoints() {
    let mut stepped = numbers(0_i32, 0..=10, true);
    stepped.app.step = Some(3);
    stepped.frame();
    let bounds = stepped.first(Role::Slider).bounds().unwrap();
    let y = ((bounds.y0 + bounds.y1) / 2.0) as f32;
    stepped.click_at(((bounds.x1 - 1.0) as f32, y));
    assert_eq!(stepped.app.value, 10);
    stepped.click_at(((bounds.x0 + 1.0) as f32, y));
    assert_eq!(stepped.app.value, 0);

    let lo = 1_u64 << 53;
    let mut big = numbers(lo, lo..=lo + 1, true);
    let bounds = big.first(Role::Slider).bounds().unwrap();
    let y = ((bounds.y0 + bounds.y1) / 2.0) as f32;
    big.click_at(((bounds.x1 - 1.0) as f32, y));
    assert_eq!(big.app.value, lo + 1);
    big.click_at(((bounds.x0 + 1.0) as f32, y));
    assert_eq!(big.app.value, lo);
}

#[test]
fn a_stepped_slider_snaps_to_the_nearer_endpoint_before_the_edge() {
    fn check<N: cpui::Num + PartialEq + std::fmt::Debug + 'static>(
        lo: N,
        hi: N,
        step: N,
        last_step: N,
    ) {
        let mut d = numbers(lo, lo..=hi, true);
        d.app.step = Some(step);
        d.frame();
        let slider = d.first(Role::Slider);
        let b = slider.bounds().unwrap();
        let y = center(&slider).1;
        let inside_track = |fraction: f64| (b.x0 + 8.0 + fraction * (b.width() - 16.0)) as f32;
        d.click_at((inside_track(0.94), y));
        assert_eq!(d.app.value, last_step);
        d.click_at((inside_track(0.97), y));
        assert_eq!(d.app.value, hi);
    }

    check(0, 10, 3, 9);
    check(0.0, 1.0, 0.3, 0.3 * 3.0);
}

#[test]
fn a_value_outside_the_range_is_kept_until_edited() {
    let mut d = numbers(50_i32, 0..=10, false);
    d.frame();
    assert_eq!((d.app.value, d.app.changes), (50, 0));
}

#[test]
fn holding_a_float_slider_still_reports_no_change() {
    let mut d = numbers(0.0_f32, 0.0..=1.0, true);
    let slider = d.first(Role::Slider);
    let b = slider.bounds().unwrap();
    let at = ((b.x0 + (b.x1 - b.x0) * 0.3) as f32, center(&slider).1);
    d.ctx.input.pointer = Some(at);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    assert_eq!(d.app.changes, 1);
    for _ in 0..5 {
        d.frame();
    }
    assert_eq!(d.app.changes, 1, "holding still is not a change");
}

#[test]
fn table_keys_start_from_the_last_row_when_the_selection_no_longer_exists() {
    struct Filtered {
        rows: usize,
        selected: Option<usize>,
        activated: Option<usize>,
    }
    impl App for Filtered {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let columns = [TableColumn::new("Name")];
            let table = ui.table(&columns, self.rows).selected(&mut self.selected);
            let table = table.show(|row, i| {
                row.text(i);
            });
            self.activated = self.activated.or(table.activated());
        }
    }
    let app = Filtered {
        rows: 10,
        selected: Some(8),
        activated: None,
    };
    let mut d = Driver::with_size(app, 320.0, 300.0);
    let b = d.first(Role::Table).bounds().unwrap();
    d.click_at(((b.x0 + 20.0) as f32, (b.y0 + 50.0) as f32));
    d.app.selected = Some(8);
    d.app.rows = 3;
    d.frame();
    // The selected row 8 is gone.
    d.key(Key::Enter);
    assert_eq!(d.app.activated, None);
    d.key(Key::Up);
    assert_eq!(d.app.selected, Some(1), "one row up from the last row (2)");
}
