//! Stacks, baseline alignment, self alignment and aspect ratios.

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Rect, Ui};

#[derive(Default)]
struct Page {
    avatar: Rect,
    badge: Rect,
    video: Rect,
    input: Rect,
    left: Rect,
    right: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().w(320).gap(8).children(|ui| {
            ui.stack().children(|ui| {
                self.avatar = (ui.row().size(40, 40)).children_with_response(|_| {}).1.rect();
                self.badge = ui.badge(3).self_start().justify_self_end().response().rect();
            });
            self.video = (ui.row().w_fill().aspect_ratio(16.0 / 9.0))
                .children_with_response(|_| {})
                .1
                .rect();
            ui.row().items_baseline().gap(8).children(|ui| {
                ui.title("Total");
                ui.text("items").text_sm();
                let mut value = String::from("42");
                self.input = ui.text_input(&mut value).w(80).response().rect();
            });
            self.left = ui.button("Left").response().rect();
            self.right = ui.button("Right").self_end().response().rect();
        });
    }
}

#[test]
fn a_badge_sits_in_the_corner_of_a_stack() {
    let mut d = Driver::new(Page::default());
    d.frame();
    let (avatar, badge) = (d.app.avatar, d.app.badge);
    assert_eq!((avatar.w, avatar.h), (40.0, 40.0));
    assert_eq!(badge.y, avatar.y, "aligned to the top");
    assert_eq!(badge.right(), avatar.right(), "aligned to the right");
    assert!(badge.w < avatar.w);
}

#[test]
fn an_aspect_ratio_follows_the_width() {
    let mut d = Driver::new(Page::default());
    d.frame();
    assert_eq!((d.app.video.w, d.app.video.h), (320.0, 180.0));
}

#[test]
fn text_of_different_sizes_shares_a_baseline() {
    let mut d = Driver::new(Page::default());
    d.frame();
    // Text takes no pointer, so read positions from the accessibility tree.
    let nodes = d.nodes();
    let bounds = |value: &str| {
        let named =
            |n: &cpui::accesskit::Node| n.value() == Some(value) || n.label() == Some(value);
        let found = nodes.iter().find(|(_, n)| named(n));
        found.unwrap().1.bounds().unwrap()
    };
    let (title, note) = (bounds("Total"), bounds("items"));
    // Aligned by baseline, not by bottom.
    assert!(note.y0 > title.y0, "{note:?} {title:?}");
    assert!(note.y1 < title.y1, "aligned by baseline, not by bottom");
    let input = d.app.input;
    assert!(f64::from(input.y) < note.y0 && f64::from(input.bottom()) > note.y1);
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::TextInput));
}

#[test]
fn a_widget_sets_its_own_alignment_in_a_column() {
    let mut d = Driver::new(Page::default());
    d.frame();
    assert_eq!(d.app.left.x, 0.0);
    assert_eq!(d.app.right.right(), 320.0);
}

#[derive(Default)]
struct More {
    name: Rect,
    path: Rect,
    wide: Rect,
    last: Rect,
    avatar: Rect,
    badge: Rect,
}

impl App for More {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().w(300).gap(8).children(|ui| {
            ui.row().w(200).gap(8).children(|ui| {
                let name = ui.text("report-final-version.pdf").truncate();
                self.name = name.layout_priority(1.0).selectable().response().rect();
                let path = ui.text("/Users/ada/Documents/work/2026/reports");
                self.path = path.truncate().selectable().response().rect();
            });
            ui.grid_cols(3).gap(10).children(|ui| {
                self.wide = ui.button("Wide").col_span(2).response().rect();
                ui.button("One");
                self.last = ui.button("Whole row").col_span(3).response().rect();
            });
            ui.stack().children(|ui| {
                self.avatar = (ui.row().size(40, 40)).children_with_response(|_| {}).1.rect();
                let badge = ui.badge(3).self_start().justify_self_end();
                self.badge = badge.offset(6, -6).response().rect();
            });
        });
    }
}

#[test]
fn the_higher_priority_text_keeps_its_width() {
    let mut d = Driver::new(More::default());
    d.frame();
    let (name, path) = (d.app.name, d.app.path);
    assert!(name.w > path.w, "{name:?} {path:?}");
    assert!(
        (name.w + 8.0 + path.w - 200.0).abs() < 1.0,
        "the two parts exactly fill the row"
    );
}

#[test]
fn widgets_span_columns_of_a_grid() {
    let mut d = Driver::new(More::default());
    d.frame();
    // About 93.3 per column.
    let column = (300.0 - 20.0) / 3.0;
    assert!(
        (d.app.wide.w - (2.0 * column + 10.0)).abs() < 0.01,
        "{:?}",
        d.app.wide
    );
    assert_eq!(d.app.last.w, 300.0);
    assert!(d.app.last.y > d.app.wide.y);
}

#[test]
fn an_offset_pushes_a_badge_out_of_the_corner() {
    let mut d = Driver::new(More::default());
    d.frame();
    let (avatar, badge) = (d.app.avatar, d.app.badge);
    assert_eq!(badge.right(), avatar.right() + 6.0);
    assert_eq!(badge.y, avatar.y - 6.0);
}

/// A resizable column choosing its direction from the available width.
struct Adaptive {
    width: f32,
    seen: f32,
    builds: u32,
    first: Rect,
    second: Rect,
}

impl App for Adaptive {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.builds += 1;
        ui.column().w(self.width).p(10).children(|ui| {
            self.seen = ui.available_width();
            let style = if self.seen >= 300.0 {
                cpui::Style::row()
            } else {
                cpui::Style::column()
            };
            ui.container(style.gap(8)).children(|ui| {
                self.first = ui.button("First").response().rect();
                self.second = ui.button("Second").response().rect();
            });
        });
    }
}

#[test]
fn the_available_width_is_that_of_the_container_in_the_frame_shown() {
    let app = Adaptive {
        width: 200.0,
        seen: 0.0,
        builds: 0,
        first: Rect::new(0.0, 0.0, 0.0, 0.0),
        second: Rect::new(0.0, 0.0, 0.0, 0.0),
    };
    let mut d = Driver::new(app);
    // The first frame already uses the container's inner width, not the window's.
    assert_eq!(d.app.seen, 180.0);
    d.frame();
    assert_eq!(d.app.first.x, d.app.second.x, "stacked vertically");
    assert!(d.app.second.y > d.app.first.y);
    let builds = d.app.builds;
    d.frame();
    assert_eq!(d.app.builds, builds + 1);
    d.app.width = 360.0;
    d.frame();
    assert_eq!(d.app.seen, 340.0);
    d.frame();
    assert_eq!(d.app.first.y, d.app.second.y, "laid out in a row");
    assert!(d.app.second.x > d.app.first.x);
}

struct Shadowed;

impl App for Shadowed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.column().p(40).children(|ui| {
            ui.row().size(80, 40).shadow_lg().children(|_| {});
        });
    }
}

#[test]
fn a_shadow_stays_outside_a_box_with_no_background() {
    let mut d = Driver::new(Shadowed);
    d.frame();
    let image = d.r.snapshot();
    let at = |x: u32, y: u32| image.pixels[(y * image.width + x) as usize] & 0xff_ffff;
    let background = at(1, 1);
    // The middle of the box is untouched; just below it the shadow darkens the page.
    assert_eq!(at(80, 60), background);
    assert_ne!(at(80, 84), background);
}

struct Tables;

impl App for Tables {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [cpui::TableColumn::new("Name")];
        ui.column().w(300).gap(20).children(|ui| {
            ui.table(&columns, 3).show(|row, i| {
                row.text(i);
            });
            ui.table(&columns, 100).show(|row, i| {
                row.text(i);
            });
        });
    }
}

#[test]
fn a_table_is_as_tall_as_its_rows_up_to_a_limit() {
    use cpui::accesskit::Role;
    let mut d = Driver::new(Tables);
    d.frame();
    d.frame();
    let nodes = d.ctx.accessibility().nodes;
    let heights: Vec<f64> = (nodes.iter())
        .filter(|(_, n)| n.role() == Role::Table)
        .map(|(_, n)| n.bounds().unwrap().height())
        .collect();
    let row = f64::from(d.ctx.theme().row_height);
    assert_eq!(heights, [4.0 * row + 3.0, 240.0]);
}
