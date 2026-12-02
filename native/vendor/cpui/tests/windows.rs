//! Multiple windows: open and close requests, and the host's report of open windows.

use cpui::{App, Context, Offscreen, Options, Rect, Theme, Ui, Window};

#[derive(Default)]
struct Page {
    built_for: Vec<Window>,
    settings_open: bool,
    open: Rect,
    done: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built_for.push(ui.window());
        self.settings_open = ui.is_window_open(Window::named("settings"));
        if ui.window() == Window::named("settings") {
            let done = ui.button("完成").response();
            self.done = done.rect();
            if done.clicked() {
                ui.close_window();
            }
            return;
        }
        let open = ui.button("设置").response();
        self.open = open.rect();
        if open.clicked() {
            ui.open_window(
                Window::named("settings"),
                Options::new("设置").size(300, 200),
            );
        }
    }
}

fn click(ctx: &mut Context, target: &mut Offscreen, app: &mut Page, r: Rect) -> cpui::FrameOutput {
    ctx.input.pointer = Some((r.x + 4.0, r.y + 4.0));
    ctx.input.pressed = true;
    ctx.frame(target, app);
    ctx.input.released = true;
    ctx.frame(target, app)
}

#[test]
fn a_click_requests_a_window_with_its_options() {
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let (mut ctx, mut app) = (Context::new(Theme::light()), Page::default());
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.built_for.last(), Some(&Window::MAIN));
    assert!(!app.settings_open);

    let open = app.open;
    let output = click(&mut ctx, &mut target, &mut app, open);
    let (window, options) = &output.open_windows[0];
    assert_eq!(*window, Window::named("settings"));
    assert_eq!(
        (options.title.as_str(), options.size),
        ("设置", (300.0, 200.0))
    );
    assert!(!output.close_window);
    // Reported once.
    assert!(ctx.frame(&mut target, &mut app).open_windows.is_empty());
}

#[test]
fn a_window_builds_its_own_interface_and_can_close_itself() {
    let settings = Window::named("settings");
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let (mut ctx, mut app) = (Context::new(Theme::light()), Page::default());
    ctx.set_windows(settings, &[Window::MAIN, settings]);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.built_for.last(), Some(&settings));
    assert!(app.settings_open);

    let done = app.done;
    let output = click(&mut ctx, &mut target, &mut app, done);
    assert!(output.close_window);
    assert!(output.open_windows.is_empty());
}
