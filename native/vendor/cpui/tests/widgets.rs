//! Sliders, tabs, progress bars and bitmaps.

use cpui::{App, Bitmap, Context, Offscreen, Rect, Style, Theme, Ui};

#[derive(Default)]
struct Controls {
    value: f64,
    slider: Rect,
    changed: u32,
    tab: usize,
    tabs: Rect,
    tab_changes: u32,
    progress: f64,
    bar: Rect,
    bitmap: Option<Bitmap>,
}

impl App for Controls {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(16).w(300)).children(|ui| {
            let r = ui.slider(&mut self.value, 0.0..=10.0).step(1.0).response();
            self.slider = r.rect();
            self.changed += u32::from(r.changed());
            let tabs = [(0, "概览"), (1, "设置"), (2, "关于")];
            let r = ui.tabs(&mut self.tab, &tabs).response();
            self.tabs = r.rect();
            self.tab_changes += u32::from(r.changed());
            self.bar = ui.progress(self.progress).response().rect();
            if let Some(bitmap) = &self.bitmap {
                ui.image(bitmap).size(4, 2);
            }
        });
    }
}

fn setup(app: Controls) -> (Offscreen, Context, Controls) {
    let (mut r, mut ctx, mut app) = (
        Offscreen::new(400.0, 300.0, 1.0).unwrap(),
        Context::new(Theme::light()),
        app,
    );
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    (r, ctx, app)
}

#[test]
fn sliders_follow_the_pointer_and_snap_to_steps() {
    let (mut r, mut ctx, mut app) = setup(Controls::default());
    let s = app.slider;
    ctx.input.pointer = Some((s.right() - 1.0, s.y + 8.0));
    ctx.input.pressed = true;
    ctx.input.down = true;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.value, 10.0);
    // About 0.43, rounded by the step to 4.
    ctx.input.pointer = Some((s.x + 8.0 + (s.w - 16.0) * 0.43, s.y + 8.0));
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.value, 4.0);
    ctx.input.released = true;
    ctx.input.down = false;
    ctx.frame(&mut r, &mut app);
    ctx.input.pointer = Some((s.x + 1.0, s.y + 8.0));
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.value, 4.0);
    assert_eq!(app.changed, 2);
}

#[test]
fn tabs_select_the_clicked_label() {
    let (mut r, mut ctx, mut app) = setup(Controls::default());
    let t = app.tabs;
    // Click inside the third of three similar tabs.
    let at = (t.x + t.w * 0.85, t.y + t.h / 2.0);
    ctx.input.pointer = Some(at);
    ctx.input.pressed = true;
    ctx.frame(&mut r, &mut app);
    ctx.input.released = true;
    ctx.frame(&mut r, &mut app);
    assert_eq!((app.tab, app.tab_changes), (2, 1));
}

#[test]
fn progress_fills_its_fraction() {
    let (r, _, app) = setup(Controls {
        progress: 0.5,
        ..Controls::default()
    });
    let image = r.snapshot();
    let w = image.width as usize;
    let y = (app.bar.y + app.bar.h / 2.0) as usize;
    let px = |x: f32| image.pixels[y * w + x as usize];
    let (start, end) = (px(app.bar.x + 10.0), px(app.bar.right() - 10.0));
    assert_ne!(
        start, end,
        "left half is the accent color, right half the track color"
    );
    assert_eq!(px(app.bar.x + app.bar.w * 0.45), start);
    assert_eq!(px(app.bar.x + app.bar.w * 0.55), end);
}

#[test]
fn bitmaps_check_their_size_and_draw_without_redrawing_when_unchanged() {
    assert!(Bitmap::from_rgba(2, 2, vec![0; 15]).is_none());
    let red_green: Vec<u8> = [[255, 0, 0, 255], [0, 255, 0, 255]].concat();
    let bitmap = Bitmap::from_rgba(2, 1, red_green).unwrap();
    assert_eq!(bitmap.size(), (2, 1));
    let (mut r, mut ctx, mut app) = setup(Controls {
        bitmap: Some(bitmap),
        ..Controls::default()
    });
    let out = ctx.frame(&mut r, &mut app);
    assert_eq!(out.damaged, 0.0, "the same bitmap is not redrawn");
    // Scaled to 4×2: left red, right green.
    let image = r.snapshot();
    let reds = image.pixels.iter().filter(|&&p| p & 0xffffff == 0xff0000).count();
    let greens = image.pixels.iter().filter(|&&p| p & 0xffffff == 0x00ff00).count();
    assert_eq!((reds, greens), (4, 4));
}
