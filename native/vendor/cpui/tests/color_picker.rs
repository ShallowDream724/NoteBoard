//! Color pickers: the panel under the button, and choosing by pointer, hex code and preset.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Color, Key, Style, Ui};

struct Page {
    color: Color,
    changes: u32,
}

const PRESETS: [Color; 2] = [Color::hex(0xdc2626), Color::hex(0x16a34a)];

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            if ui.color_picker(&mut self.color).presets(&PRESETS).changed() {
                self.changes += 1;
            }
        });
    }
}

fn open() -> Driver<Page> {
    let color = Color::hex(0x2563eb);
    let mut d = Driver::with_size(Page { color, changes: 0 }, 400.0, 400.0);
    assert_eq!(d.first(Role::ComboBox).value(), Some("#2563EB"));
    d.click_node(&d.first(Role::ComboBox));
    d.frame();
    d
}

fn rgb(color: Color) -> u32 {
    let byte = |c: f32| (c * 255.0).round() as u32;
    byte(color.r) << 16 | byte(color.g) << 8 | byte(color.b)
}

#[test]
fn opening_changes_nothing() {
    let mut d = open();
    d.frame();
    assert_eq!(
        d.app.color,
        Color::hex(0x2563eb),
        "exactly the color it was given"
    );
    assert_eq!(d.app.changes, 0);
}

#[test]
fn a_hex_code_typed_into_the_field_sets_the_color() {
    let mut d = open();
    let field = d.first(Role::TextInput);
    d.click_node(&field);
    d.key(Key::SelectAll);
    d.type_text("#ff8800");
    d.frame();
    assert_eq!(rgb(d.app.color), 0xff8800);
    assert_eq!(d.first(Role::ComboBox).value(), Some("#FF8800"));
    assert!(d.app.changes > 0);
}

#[test]
fn a_press_in_the_area_sets_saturation_and_brightness() {
    let mut d = open();
    let button = d.first(Role::ComboBox).bounds().unwrap();
    // The panel is 4 under the button; its border and padding are 13. The area's top left
    // corner is white, but for the knob there.
    let corner = (
        button.x0 as f32 + 13.0 + 2.0,
        button.y1 as f32 + 4.0 + 13.0 + 2.0,
    );
    d.click_at(corner);
    d.frame();
    let c = d.app.color;
    assert!(c.r > 0.95 && c.g > 0.95 && c.b > 0.95, "{c:?}");
}

#[test]
fn escape_closes_the_panel() {
    let mut d = open();
    assert!(d.nodes().iter().any(|(_, n)| n.role() == Role::TextInput));
    d.key(Key::Escape);
    d.frame();
    assert!(!d.nodes().iter().any(|(_, n)| n.role() == Role::TextInput));
    assert_eq!(d.app.changes, 0);
}

fn focused(d: &Driver<Page>) -> cpui::accesskit::NodeId {
    d.ctx.accessibility().focus
}

fn tab(d: &mut Driver<Page>) {
    d.key(Key::Tab);
}

#[test]
fn the_area_and_the_hue_bar_are_sliders_moved_by_arrows() {
    let mut d = open();
    tab(&mut d);
    let area = "Saturation and brightness";
    assert_eq!(focused(&d), d.id(Role::Slider, area));
    // #2563EB: saturation 84%, brightness 92%.
    assert_eq!(d.node(Role::Slider, area).value(), Some("84%, 92%"));
    d.key(Key::Right);
    d.key(Key::Up);
    assert_eq!(d.node(Role::Slider, area).value(), Some("85%, 93%"));
    assert!(d.app.changes > 0);
    d.ctx.input.shift = true;
    d.key(Key::Left);
    d.ctx.input.shift = false;
    assert_eq!(
        d.node(Role::Slider, area).value(),
        Some("75%, 93%"),
        "Shift steps by ten"
    );

    tab(&mut d);
    assert_eq!(focused(&d), d.id(Role::Slider, "Hue"));
    let hue = |d: &Driver<Page>| d.node(Role::Slider, "Hue").numeric_value().unwrap();
    let start = hue(&d);
    d.key(Key::Right);
    assert!((hue(&d) - start - 1.0).abs() < 0.01, "one degree");
    d.key(Key::Home);
    assert_eq!(hue(&d), 0.0);
    // Hue 0 is red.
    let c = d.app.color;
    assert!(c.r > c.g && c.g == c.b, "{c:?}");
    d.key(Key::End);
    assert_eq!(hue(&d), 360.0);
    assert_eq!(d.node(Role::Slider, "Hue").max_numeric_value(), Some(360.0));
}

#[test]
fn a_preset_is_a_button_chosen_with_the_keyboard() {
    let mut d = open();
    // The area, the hue bar, the hex field, then the presets.
    for _ in 0..4 {
        tab(&mut d);
    }
    assert_eq!(focused(&d), d.id(Role::Button, "#DC2626"));
    tab(&mut d);
    assert_eq!(focused(&d), d.id(Role::Button, "#16A34A"));
    d.key(Key::Space);
    d.frame();
    assert_eq!(rgb(d.app.color), 0x16a34a);
    assert_eq!(d.first(Role::ComboBox).value(), Some("#16A34A"));
}

struct Translucent(Color);

impl App for Translucent {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            ui.color_picker(&mut self.0).alpha();
        });
    }
}

#[test]
fn the_opacity_bar_steps_by_a_percent() {
    let color = Color::hex(0x2563eb).alpha(0.5);
    let mut d = Driver::with_size(Translucent(color), 400.0, 400.0);
    d.click_node(&d.first(Role::ComboBox));
    d.frame();
    for _ in 0..3 {
        d.key(Key::Tab);
    }
    let opacity = |d: &Driver<Translucent>| d.node(Role::Slider, "Opacity").numeric_value();
    assert_eq!(opacity(&d), Some(50.0));
    d.key(Key::Left);
    assert!((d.app.0.a - 0.49).abs() < 1e-4, "{}", d.app.0.a);
    d.key(Key::Home);
    assert_eq!(d.app.0.a, 0.0);
    assert_eq!(opacity(&d), Some(0.0));
}
