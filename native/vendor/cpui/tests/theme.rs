//! Themes: choice by appearance, changes during a build and interaction in custom widgets.

use cpui::{App, Appearance, Color, Context, Offscreen, Rect, Theme, Ui};

fn target() -> Offscreen {
    Offscreen::new(300.0, 200.0, 1.0).expect("offscreen target")
}

/// The two themes without motion: a change shows at once.
fn still() -> (Theme, Theme) {
    let still = |theme: Theme| Theme {
        motion: 0.0,
        ..theme
    };
    (still(Theme::light()), still(Theme::dark()))
}

/// Without alpha.
fn corner(target: &Offscreen) -> u32 {
    let image = target.snapshot();
    image.pixels[((image.height - 1) * image.width) as usize] & 0x00ff_ffff
}

#[test]
fn appearance_selects_between_the_two_themes() {
    let mut ctx = Context::new(Theme::light());
    ctx.set_themes(Theme::light(), Theme::dark());
    assert!(!ctx.theme().is_dark());

    ctx.set_system_dark(true);
    assert!(ctx.theme().is_dark());
    ctx.set_appearance(Appearance::Light);
    assert!(!ctx.theme().is_dark());
    ctx.set_appearance(Appearance::Dark);
    ctx.set_system_dark(false);
    assert!(ctx.theme().is_dark());

    // A single theme ignores the appearance.
    let green = Theme::light().with_accent(Color::hex(0x16a34a));
    ctx.set_theme(green);
    assert_eq!(*ctx.theme(), green);
    ctx.set_appearance(Appearance::Light);
    assert_eq!(*ctx.theme(), green);
}

#[derive(Default)]
struct Toggle {
    /// Switches to dark on the next build, without input.
    switch: bool,
    dark_at_top: bool,
    button: Rect,
}

impl App for Toggle {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.dark_at_top = ui.theme().is_dark();
        let button = ui.button("深色").response();
        self.button = button.rect();
        if button.clicked() || self.switch {
            ui.set_appearance(Appearance::Dark);
        }
    }
}

#[test]
fn appearance_set_by_a_click_applies_to_the_same_frame() {
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Toggle::default());
    let (light, dark) = still();
    ctx.set_themes(light, dark);
    ctx.frame(&mut r, &mut app);
    assert_eq!(corner(&r), 0xffffff);

    let at = (app.button.x + 4.0, app.button.y + 4.0);
    ctx.input.pointer = Some(at);
    ctx.input.pressed = true;
    ctx.frame(&mut r, &mut app);
    ctx.input.released = true;
    ctx.frame(&mut r, &mut app);
    assert!(
        app.dark_at_top,
        "content before the button is still built with the old theme"
    );
    assert_eq!(corner(&r), 0x18181b);
}

#[test]
fn theme_set_without_input_rebuilds_within_the_frame() {
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Toggle::default());
    let (light, dark) = still();
    ctx.set_themes(light, dark);
    ctx.frame(&mut r, &mut app);
    app.switch = true;
    ctx.frame(&mut r, &mut app);
    assert!(app.dark_at_top);
    assert_eq!(corner(&r), 0x18181b);
}

#[derive(Default)]
struct Text {
    button: Rect,
}

impl App for Text {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.text("文字");
        self.button = ui.button("确定").primary().response().rect();
    }
}

#[test]
fn font_size_changes_the_layout() {
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Text::default());
    ctx.frame(&mut r, &mut app);
    let before = app.button.y;
    ctx.set_theme(Theme::light().with_font_size(28.0));
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert!(app.button.y > before, "{} → {}", before, app.button.y);
}

#[test]
fn accent_reaches_the_painted_button() {
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Text::default());
    ctx.set_theme(Theme::light().with_accent(Color::hex(0x16a34a)));
    ctx.frame(&mut r, &mut app);
    let image = r.snapshot();
    let (x, y) = (app.button.x + 4.0, app.button.y + app.button.h / 2.0);
    let pixel = image.pixels[(y as u32 * image.width + x as u32) as usize] & 0x00ff_ffff;
    assert_eq!(pixel, 0x16a34a);
}

#[test]
fn derived_tokens_follow_the_accent() {
    let yellow = Theme::light().with_accent(Color::hex(0xfacc15));
    assert_eq!(yellow.accent_foreground, Color::hex(0x000000));
    assert_eq!(
        yellow.ring,
        Color::hex(0xfacc15).alpha(Theme::light().ring.a)
    );
    assert_ne!(yellow.accent_hover, yellow.accent);
    let blue = Theme::dark().with_accent(Color::hex(0x2563eb));
    assert_eq!(blue.accent_foreground, Color::hex(0xffffff));

    let large = Theme::light().with_font_size(21.0);
    assert_eq!(
        (
            large.font_size_sm,
            large.font_size_heading,
            large.font_size_title
        ),
        (18.0, 27.0, 36.0)
    );
    // Integers are accepted.
    assert_eq!(Theme::light().with_font_size(21), large);
    assert_eq!(Theme::light().with_radius(12).radius, 12.0);
}

#[derive(Default)]
struct Drawn {
    hovered: bool,
}

impl App for Drawn {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.canvas(100, 40).paint(|p| self.hovered = p.response().hovered());
    }
}

#[test]
fn painter_reports_the_interaction_state() {
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Drawn::default());
    ctx.frame(&mut r, &mut app);
    assert!(!app.hovered);
    ctx.input.pointer = Some((10.0, 10.0));
    ctx.frame(&mut r, &mut app);
    assert!(app.hovered);
}

#[derive(Default)]
struct Sizes {
    text: String,
    number: f64,
    choice: usize,
    heights: Vec<f32>,
}

impl App for Sizes {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut heights = Vec::new();
        ui.column().w(400).gap(4).children(|ui| {
            heights.push(ui.button("小").small().response().rect().h);
            heights.push(ui.button("中").response().rect().h);
            heights.push(ui.button("大").large().response().rect().h);
            heights.push(ui.text_input(&mut self.text).response().rect().h);
            heights.push(ui.text_input(&mut self.text).small().response().rect().h);
            let options = [(0, "甲"), (1, "乙")];
            heights.push(ui.select(&mut self.choice, &options).response().rect().h);
            heights.push(ui.number_input(&mut self.number, 0.0..=9.0).response().rect().h);
            heights.push(ui.tabs(&mut self.choice, &options).response().rect().h);
        });
        self.heights = heights;
    }
}

fn heights(theme: Theme) -> Vec<f32> {
    let (mut r, mut ctx, mut app) = (target(), Context::new(theme), Sizes::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    app.heights
}

#[test]
fn controls_take_their_height_from_the_theme() {
    let t = Theme::light();
    let (sm, md, lg) = (t.control_height_sm, t.control_height, t.control_height_lg);
    assert_eq!(heights(t), [sm, md, lg, md, sm, md, md, md]);

    let dense = Theme::light().compact();
    assert!(dense.control_height < md);
    let (sm, md, lg) = (
        dense.control_height_sm,
        dense.control_height,
        dense.control_height_lg,
    );
    assert_eq!(heights(dense), [sm, md, lg, md, sm, md, md, md]);
}

#[test]
fn pressed_danger_differs_from_hovered_as_accent_does() {
    let sum = |c: Color| c.r + c.g + c.b;
    for t in [Theme::light(), Theme::dark()] {
        assert_ne!(t.danger_active, t.danger_hover);
        assert_ne!(t.danger_active, t.danger);
        // Pressed sits on the same side of the base color as the accent's.
        let accent = sum(t.accent_active) < sum(t.accent);
        assert_eq!(sum(t.danger_active) < sum(t.danger), accent);
    }
    let light = Theme::light();
    assert!(sum(light.danger_active) < sum(light.danger_hover));
}

#[test]
fn compact_rows_shrink_with_controls() {
    let (t, dense) = (Theme::light(), Theme::light().compact());
    assert_eq!(dense.row_height, 24.0);
    assert!(dense.row_height < t.row_height);
    assert!(dense.row_height <= dense.control_height);
}

#[test]
fn a_new_theme_fades_in_once_something_is_shown() {
    use std::time::{Duration, Instant};
    let (mut r, mut ctx, mut app) = (target(), Context::new(Theme::light()), Toggle::default());
    ctx.set_themes(Theme::light(), Theme::dark());
    let start = Instant::now();
    let at = |ms: u64| Some(start + Duration::from_millis(ms));
    ctx.input.time = at(0);
    ctx.frame(&mut r, &mut app);
    app.switch = true;
    ctx.input.time = at(16);
    let out = ctx.frame(&mut r, &mut app);
    assert!(out.repaint, "asks for the next frames of the fade");
    let mut ms = 16;
    let mut seen = Vec::new();
    while ctx.frame(&mut r, &mut app).repaint {
        ms += 16;
        ctx.input.time = at(ms);
        seen.push(corner(&r));
        assert!(ms < 1000, "the fade ends");
    }
    assert!(
        seen.iter().any(|&c| c != 0xffffff && c != 0x18181b),
        "in between on the way: {seen:x?}"
    );
    assert_eq!(corner(&r), 0x18181b);
    assert_eq!(*ctx.theme(), Theme::dark());
}

#[test]
fn a_theme_set_every_frame_still_arrives() {
    // Setting the same theme again must not start its fade over.
    struct Every(bool);
    impl App for Every {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.0 {
                ui.set_theme(Theme::dark());
            }
            ui.text("x");
        }
    }
    use std::time::{Duration, Instant};
    let (mut r, mut ctx) = (target(), Context::new(Theme::light()));
    let start = Instant::now();
    ctx.input.time = Some(start);
    let mut app = Every(false);
    ctx.frame(&mut r, &mut app);
    app.0 = true;
    for frame in 1..60 {
        ctx.input.time = Some(start + Duration::from_millis(16 * frame));
        ctx.frame(&mut r, &mut app);
    }
    assert_eq!(*ctx.theme(), Theme::dark());
}

#[test]
fn a_set_font_size_is_the_same_on_every_platform() {
    let sizes = |t: Theme| {
        let fonts = (
            t.font_size,
            t.font_size_sm,
            t.font_size_heading,
            t.font_size_title,
        );
        let heights = (
            t.control_height_sm,
            t.control_height,
            t.control_height_lg,
            t.row_height,
        );
        (fonts, heights)
    };
    let heights = (24.0, 32.0, 40.0, 28.0);
    let standard = sizes(Theme::light().with_font_size(14));
    assert_eq!(standard, ((14.0, 12.0, 18.0, 24.0), heights));
    let mac = sizes(Theme::dark().with_font_size(13));
    assert_eq!(
        mac,
        ((13.0, 11.0, 17.0, 22.0), heights),
        "smaller text keeps the controls"
    );
    let default = sizes(Theme::light());
    assert!(default == standard || default == mac, "{default:?}");
}
