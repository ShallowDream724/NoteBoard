//! Clicks, focus, editing, scroll limits and list virtualization.

use cpui::{App, Context, Edges, Key, Offscreen, Place, Rect, Style, Theme, Ui};

fn renderer() -> Offscreen {
    Offscreen::new(600.0, 400.0, 1.0).unwrap()
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[derive(Default)]
struct Form {
    clicks: u32,
    name: String,
    submitted: u32,
    button: Rect,
    input: Rect,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).gap(10.0).w_fill()).children(|ui| {
            let r = ui.button("按钮").response();
            self.button = r.rect();
            self.clicks += u32::from(r.clicked());
            let r = ui.text_input(&mut self.name).placeholder("名字").response();
            self.input = r.rect();
            self.submitted += u32::from(r.submitted());
        });
    }
}

fn click(
    ctx: &mut Context,
    r: &mut Offscreen,
    app: &mut impl App,
    at: (f32, f32),
    release: (f32, f32),
) {
    ctx.input.pointer = Some(at);
    ctx.input.pressed = true;
    ctx.frame(r, app);
    ctx.input.pointer = Some(release);
    ctx.input.released = true;
    ctx.frame(r, app);
}

#[test]
fn click_counts_once_and_needs_release_on_target() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.button);
    click(&mut ctx, &mut r, &mut app, at, at);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);

    click(&mut ctx, &mut r, &mut app, at, (590.0, 390.0));
    assert_eq!(app.clicks, 1);
}

#[test]
fn input_takes_focus_and_edits_by_grapheme() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.input);
    click(&mut ctx, &mut r, &mut app, at, at);

    ctx.input.text.push_str("ab👍🏽c");
    let out = ctx.frame(&mut r, &mut app);
    assert!(out.ime, "ime is enabled while focused");
    assert!(out.ime_area.is_some());
    assert_eq!(app.name, "ab👍🏽c");

    // Backspace deletes a whole grapheme cluster.
    ctx.input.keys.extend([Key::Left, Key::Backspace]);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "abc");
    ctx.input.text.push('中');
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "ab中c");

    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.submitted, 1);

    ctx.input.keys.push(Key::Escape);
    ctx.frame(&mut r, &mut app);
    assert!(!ctx.frame(&mut r, &mut app).ime, "escape releases focus");
}

#[test]
fn clicking_elsewhere_drops_focus() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.input);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert!(ctx.frame(&mut r, &mut app).ime);
    click(&mut ctx, &mut r, &mut app, (590.0, 390.0), (590.0, 390.0));
    assert!(!ctx.frame(&mut r, &mut app).ime);
    ctx.input.text.push('x');
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "", "typing is ignored without focus");
}

/// A touch tap presses and releases in one frame, then the finger leaves.
fn tap(ctx: &mut Context, r: &mut Offscreen, app: &mut impl App, at: (f32, f32)) -> bool {
    ctx.input.pointer = Some(at);
    (ctx.input.pressed, ctx.input.released) = (true, true);
    ctx.frame(r, app);
    ctx.input.pointer = None;
    ctx.frame(r, app).ime
}

#[test]
fn tapping_elsewhere_drops_focus() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.input);
    assert!(tap(&mut ctx, &mut r, &mut app, at));
    assert!(!tap(&mut ctx, &mut r, &mut app, (590.0, 390.0)));
}

struct Rows {
    count: usize,
    built: Vec<usize>,
}

impl App for Rows {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let built = &mut self.built;
        ui.list(self.count)
            .row_height(20.0)
            .style(Style::column().fill())
            .show(|ui, i| {
                built.push(i);
                ui.text(format_args!("第 {i} 行"));
            });
    }
}

#[test]
fn virtual_list_builds_only_visible_rows_and_clamps_scroll() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Rows {
        count: 100_000,
        built: Vec::new(),
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    // 20 rows fit; one more is partly visible.
    assert_eq!(app.built.first(), Some(&0));
    assert!(app.built.len() <= 22, "built {} rows", app.built.len());

    ctx.input.pointer = Some((100.0, 100.0));
    ctx.input.scroll = 20.0 * 50_000.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.first(), Some(&50_000));

    ctx.input.scroll = 1.0e9;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.last(), Some(&99_999));
    assert!(app.built.len() <= 22);

    ctx.input.scroll = -1.0e9;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.first(), Some(&0));
}

/// Drags the list `step` per 16 ms frame for `steps` frames, then releases.
struct Flick {
    r: Offscreen,
    ctx: Context,
    app: Rows,
    start: std::time::Instant,
    ms: u64,
}

impl Flick {
    fn new() -> Flick {
        let mut f = Flick {
            r: renderer(),
            ctx: Context::new(Theme::light()),
            app: Rows {
                count: 1000,
                built: Vec::new(),
            },
            start: std::time::Instant::now(),
            ms: 0,
        };
        f.frame();
        f.frame();
        f.ctx.input.pointer = Some((100.0, 100.0));
        f
    }

    /// Draws a frame; returns whether more are needed.
    fn frame(&mut self) -> bool {
        self.ms += 16;
        self.ctx.input.time = Some(self.start + std::time::Duration::from_millis(self.ms));
        self.ctx.frame(&mut self.r, &mut self.app).repaint
    }

    fn flick(&mut self, step: f32, steps: usize) {
        self.ctx.input.down = true;
        for _ in 0..steps {
            (self.ctx.input.scroll, self.ctx.input.touch_scroll) = (step, true);
            self.frame();
        }
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
    }

    fn first_row(&self) -> usize {
        self.app.built[0]
    }
}

#[test]
fn flick_keeps_scrolling_then_stops() {
    let mut f = Flick::new();
    f.flick(16.0, 10);
    assert!(f.frame());
    let released_at = f.first_row();
    let mut frames = 0;
    while f.frame() {
        frames += 1;
        assert!(frames < 300, "the fling never stopped");
    }
    f.frame();
    // Released at about 1000 px/s after 160 px, it glides about 475 px more (20 px rows).
    assert!(released_at < 10, "{released_at}");
    assert!((25..40).contains(&f.first_row()), "{}", f.first_row());
}

#[test]
fn touching_again_catches_the_fling() {
    let mut f = Flick::new();
    f.flick(16.0, 10);
    for _ in 0..5 {
        f.frame();
    }
    f.ctx.input.pressed = true;
    assert!(!f.frame(), "no fling after a press");
    let caught_at = f.first_row();
    f.frame();
    assert_eq!(f.first_row(), caught_at);
}

#[test]
fn fling_stops_at_the_edge() {
    let mut f = Flick::new();
    f.flick(-16.0, 10);
    f.frame();
    assert!(!f.frame(), "nothing to fling past the top");
    assert_eq!(f.first_row(), 0);
}

#[derive(Default)]
struct Layers {
    menu_open: bool,
    scrim: bool,
    menu_clicks: u32,
    base_clicks: u32,
    menu: Rect,
}

impl App for Layers {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).w_fill()).children(|ui| {
            let anchor = Rect::new(20.0, 20.0, 100.0, 30.0);
            if self.menu_open {
                ui.overlay(Place::Below(anchor)).style(Style::column()).children(|ui| {
                    let r = ui.button("浮层按钮").response();
                    self.menu = r.rect();
                    self.menu_clicks += u32::from(r.clicked());
                });
            }
            // The overlay is above, though the button below is declared later.
            ui.container(Style::column().padding(Edges::xy(0.0, 34.0))).children(|ui| {
                self.base_clicks += u32::from(ui.button("底层按钮").clicked());
            });
            if self.scrim {
                ui.overlay(Place::Fill).style(Style::default()).children(|_| {});
            }
        });
    }
}

#[test]
fn overlays_receive_the_pointer_before_the_base_layer() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Layers {
        menu_open: true,
        ..Layers::default()
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = center(app.menu);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert_eq!((app.menu_clicks, app.base_clicks), (1, 0));

    // An empty full-window overlay blocks everything below, like a dialog scrim.
    app.scrim = true;
    ctx.frame(&mut r, &mut app);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert_eq!((app.menu_clicks, app.base_clicks), (1, 0));
}

#[test]
fn a_release_and_the_next_press_in_one_frame_count_as_two_clicks() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    let at = center(app.button);
    ctx.input.pointer = Some(at);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut r, &mut app);
    (ctx.input.released, ctx.input.pressed, ctx.input.down) = (true, true, true);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);
    (ctx.input.released, ctx.input.down) = (true, false);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 2);
}

#[test]
fn a_press_and_release_in_one_frame_is_one_click() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.input.pointer = Some(center(app.button));
    (ctx.input.pressed, ctx.input.released) = (true, true);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);
}

#[test]
fn focusing_the_focused_widget_every_frame_lets_the_window_idle() {
    #[derive(Default)]
    struct Palette {
        query: String,
        passes: u32,
    }
    impl App for Palette {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.passes += 1;
            let search = ui.text_input(&mut self.query).response();
            ui.focus(&search);
        }
    }
    // Focus ring motion would request redraws itself.
    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(theme), Palette::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let before = app.passes;
    let output = ctx.frame(&mut r, &mut app);
    assert_eq!(app.passes, before + 1, "an idle frame builds once");
    assert!(!output.repaint);
}

/// A later area with the same id starts at the top.
#[test]
fn a_scroll_area_that_disappears_forgets_its_offset() {
    struct Pages {
        shown: bool,
        first: Rect,
    }
    impl App for Pages {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.shown {
                ui.scroll().h(100).children(|ui| {
                    for i in 0..40 {
                        let r = ui.button(format_args!("第 {i} 项")).response();
                        if i == 0 {
                            self.first = r.rect();
                        }
                    }
                });
            }
        }
    }
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Pages {
        shown: true,
        first: Rect::default(),
    };
    ctx.frame(&mut r, &mut app);
    let top = app.first.y;
    ctx.input.pointer = Some((20.0, 50.0));
    ctx.input.scroll = 300.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert!(app.first.y < top, "has scrolled");
    app.shown = false;
    ctx.frame(&mut r, &mut app);
    app.shown = true;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.first.y, top, "starts from the top when it reappears");
}
