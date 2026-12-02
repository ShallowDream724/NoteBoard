//! Icons stay in bounds, take no pointer in buttons, and icon-only buttons keep names.

use cpui::accesskit::Role;
use cpui::{App, Color, Context, IconName, Offscreen, Rect, Theme, Ui};

#[derive(Default)]
struct Page {
    icon: Rect,
    hovered: bool,
    button: Rect,
    clicks: u32,
    text_button: Rect,
    square: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.row().gap(8).children(|ui| {
            let icon = ui.icon(IconName::Folder).text_color(Color::hex(0xff0000)).response();
            (self.icon, self.hovered) = (icon.rect(), icon.hovered());
            let button = ui.button("新建").icon(IconName::Plus).response();
            self.button = button.rect();
            self.clicks += u32::from(button.clicked());
            self.text_button = ui.button("文字").response().rect();
            let square = ui.button("刷新").icon(IconName::Refresh).icon_only();
            self.square = square.tooltip("刷新").response().rect();
        });
    }
}

struct Driver {
    target: Offscreen,
    ctx: Context,
    app: Page,
}

impl Driver {
    fn new() -> Driver {
        let mut d = Driver {
            target: Offscreen::new(400.0, 100.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app: Page::default(),
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.app);
    }

    fn count(&self, rect: Rect, color: u32) -> usize {
        let image = self.target.snapshot();
        let near =
            |p: u32, shift: u32| ((p >> shift) & 0xff).abs_diff((color >> shift) & 0xff) < 60;
        let mut n = 0;
        for y in rect.y as u32..rect.bottom() as u32 {
            for x in rect.x as u32..rect.right() as u32 {
                let p = image.pixels[(y * image.width + x) as usize];
                n += usize::from(near(p, 16) && near(p, 8) && near(p, 0));
            }
        }
        n
    }
}

#[test]
fn an_icon_draws_inside_its_square_in_its_color() {
    let d = Driver::new();
    // Two pixels larger than the text by default.
    let side = Theme::light().font_size + 2.0;
    assert_eq!((d.app.icon.w, d.app.icon.h), (side, side));
    assert!(d.count(d.app.icon, 0xff0000) > 20, "the icon was not drawn");
    let beside = Rect::new(d.app.icon.right() + 1.0, 0.0, 30.0, 40.0);
    assert_eq!(d.count(beside, 0xff0000), 0);
}

#[test]
fn an_icon_reports_hover_for_tooltips() {
    let mut d = Driver::new();
    let r = d.app.icon;
    d.ctx.input.pointer = Some((r.x + 8.0, r.y + 8.0));
    d.frame();
    assert!(d.app.hovered);
}

#[test]
fn clicking_the_icon_inside_a_button_clicks_the_button() {
    let mut d = Driver::new();
    let r = d.app.button;
    // The icon follows the button's left padding.
    d.ctx.input.pointer = Some((r.x + 14.0 + 8.0, r.y + r.h / 2.0));
    d.ctx.input.pressed = true;
    d.frame();
    d.ctx.input.released = true;
    d.frame();
    assert_eq!(d.app.clicks, 1);
}

#[test]
fn an_icon_only_button_is_square_and_keeps_its_name() {
    let d = Driver::new();
    let (square, text) = (d.app.square, d.app.text_button);
    assert_eq!(square.w, square.h);
    assert_eq!(square.h, text.h, "as tall as a text button");
    let nodes = d.ctx.accessibility().nodes;
    let names: Vec<&str> = (nodes.iter())
        .filter(|(_, n)| n.role() == Role::Button)
        .filter_map(|(_, n)| n.label())
        .collect();
    assert_eq!(names, ["新建", "文字", "刷新"]);
}

#[test]
fn every_icon_draws_something_at_every_size() {
    for &name in IconName::ALL {
        struct One(IconName, f32);
        impl App for One {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.icon(self.0).size(self.1).text_color(Color::hex(0x000000));
            }
        }
        for size in [12.0, 16.0, 24.0] {
            let mut target = Offscreen::new(40.0, 40.0, 2.0).unwrap();
            let mut ctx = Context::new(Theme::light());
            ctx.frame(&mut target, &mut One(name, size));
            let image = target.snapshot();
            let inked = image.pixels.iter().filter(|&&p| p & 0xff < 0x80).count();
            assert!(inked > 8, "{name:?} barely draws at {size}");
        }
    }
}
