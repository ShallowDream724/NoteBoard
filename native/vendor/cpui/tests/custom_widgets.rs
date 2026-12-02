//! What a widget made outside CPUI can do through the public API: take focus and keys, describe
//! itself to assistive technology, chain its own settings and show a tooltip that follows the
//! pointer.

mod common;

use std::time::{Duration, Instant};

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Element, Key, Rect, Response, Style, Ui, Widget};

/// Stars from 0 to `max`, set with the arrow keys.
struct Stars<'v> {
    value: &'v mut u32,
    max: u32,
}

trait StarsExt {
    fn max(self, max: u32) -> Self;
}

impl StarsExt for Element<'_, '_, Stars<'_>> {
    fn max(self, max: u32) -> Self {
        self.with(|stars| stars.max = max)
    }
}

impl Widget for Stars<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let value = *self.value;
        let mut response = ui
            .canvas(20.0 * self.max as f32, 20)
            .keys(&[Key::Left, Key::Right])
            .rounded(4)
            .aria_role(Role::Slider)
            .aria_range(f64::from(value), 0.0, f64::from(self.max))
            .aria_value(format_args!("{value} of {} stars", self.max))
            .paint(|p| {
                let color = p.theme().accent;
                p.rect(Rect::new(0.0, 0.0, 20.0 * value as f32, 20.0), color);
            });
        if ui.key_pressed_on(&response, Key::Right) {
            *self.value = (value + 1).min(self.max);
        }
        if ui.key_pressed_on(&response, Key::Left) {
            *self.value = value.saturating_sub(1);
        }
        if *self.value != value {
            response.mark_changed();
        }
        response
    }
}

#[derive(Default)]
struct Page {
    quality: u32,
    price: u32,
    /// Seen by the rest of the window through `key_pressed`.
    window_right: bool,
    chart: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12)).children(|ui| {
            let quality = Stars {
                value: &mut self.quality,
                max: 5,
            };
            ui.add(quality).aria_label("Quality");
            let price = Stars {
                value: &mut self.price,
                max: 5,
            };
            ui.add(price).max(3).aria_label("Price");
            let chart = ui.canvas(200, 40).aria_label("Chart").paint(|_| {});
            self.chart = chart.rect();
            if let Some((x, _)) = ui.pointer().filter(|_| chart.hovered()) {
                let at = ((x - chart.rect().x) / 20.0).floor();
                ui.tooltip(&chart, format_args!("Point {at}"));
            }
            // Any pass of the frame: keys are read in its first.
            self.window_right |= ui.key_pressed(Key::Right);
        });
    }
}

fn node(d: &Driver<Page>, label: &str) -> cpui::accesskit::Node {
    let nodes = d.nodes();
    let found = nodes.into_iter().find(|(_, n)| n.label() == Some(label));
    found.unwrap_or_else(|| panic!("no node {label}")).1
}

#[test]
fn a_canvas_is_a_tab_stop_and_takes_its_keys() {
    let mut d = Driver::new(Page::default());
    d.key(Key::Tab);
    assert!(d.ctx.accessibility().focus == d.id(Role::Slider, "Quality"));
    d.app.window_right = false;
    d.key(Key::Right);
    d.key(Key::Right);
    assert_eq!((d.app.quality, d.app.price), (2, 0), "only the focused one");
    assert!(
        !d.app.window_right,
        "the window does not see a key the canvas takes"
    );
    d.key(Key::Tab);
    for _ in 0..5 {
        d.key(Key::Right);
    }
    assert_eq!(d.app.price, 3, "the setting chained on the element");
    // Without focus there, the window has the key.
    d.click_at((390.0, 290.0));
    assert!(d.ctx.accessibility().focus != d.id(Role::Slider, "Price"));
    d.app.window_right = false;
    d.key(Key::Right);
    assert!(d.app.window_right);
}

#[test]
fn a_canvas_describes_itself() {
    let d = Driver::new(Page::default());
    let quality = node(&d, "Quality");
    assert_eq!(quality.role(), Role::Slider);
    assert_eq!(
        (quality.numeric_value(), quality.max_numeric_value()),
        (Some(0.0), Some(5.0))
    );
    assert_eq!(quality.value(), Some("0 of 5 stars"));
    assert_eq!(node(&d, "Price").max_numeric_value(), Some(3.0));
    // A name alone makes it an image.
    assert_eq!(node(&d, "Chart").role(), Role::Image);
}

#[test]
fn a_tooltip_can_follow_the_pointer() {
    let mut d = Driver::new(Page::default());
    let start = Instant::now();
    let tip = |d: &Driver<Page>| {
        let nodes = d.nodes();
        let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
        let texts = nodes.iter().filter(|(id, _)| tip.children().contains(id));
        texts.filter_map(|(_, n)| n.value().map(str::to_owned)).next()
    };
    let chart = d.app.chart;
    d.ctx.input.time = Some(start);
    d.ctx.input.pointer = Some((chart.x + 45.0, chart.y + 10.0));
    d.frame();
    assert_eq!(tip(&d), None, "not before the delay");
    d.ctx.input.time = Some(start + Duration::from_millis(300));
    d.frame();
    assert_eq!(tip(&d).as_deref(), Some("Point 2"));
    d.ctx.input.pointer = Some((chart.x + 125.0, chart.y + 10.0));
    d.frame();
    assert_eq!(tip(&d).as_deref(), Some("Point 6"));
}
