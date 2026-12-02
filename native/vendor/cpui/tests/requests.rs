//! App requests: focus and clipboard writes.

use cpui::{App, Context, Offscreen, Response, Shortcut, Theme, Ui};

#[derive(Default)]
struct Search {
    query: String,
    other: String,
    /// Last frame's search box.
    search: Option<Response>,
    copied: u32,
}

impl App for Search {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.shortcut_pressed(Shortcut::command('f'))
            && let Some(search) = &self.search
        {
            ui.focus(search);
        }
        ui.text_input(&mut self.other);
        self.search = Some(ui.text_input(&mut self.query).response());
        if ui.shortcut_pressed(Shortcut::command('k')) {
            ui.copy_text(format_args!("copied {}", self.copied));
            self.copied += 1;
        }
    }
}

fn setup() -> (Offscreen, Context, Search) {
    let mut target = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Search::default();
    ctx.frame(&mut target, &mut app);
    (target, ctx, app)
}

#[test]
fn focus_moves_to_the_widget_within_the_same_frame() {
    let (mut target, mut ctx, mut app) = setup();
    ctx.input.text.push_str("lost");
    ctx.frame(&mut target, &mut app);
    assert_eq!((app.query.as_str(), app.other.as_str()), ("", ""));
    // Focus moves first, so text typed in the same frame lands in the search box.
    ctx.input.shortcuts.push(Shortcut::command('f'));
    ctx.input.text.push_str("db");
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.query, "db");
    assert_eq!(app.other, "");
}

#[test]
fn copy_text_reaches_the_frame_output() {
    let (mut target, mut ctx, mut app) = setup();
    let output = ctx.frame(&mut target, &mut app);
    assert_eq!(output.clipboard, None);
    ctx.input.shortcuts.push(Shortcut::command('k'));
    let output = ctx.frame(&mut target, &mut app);
    assert_eq!(output.clipboard.as_deref(), Some("copied 0"));
    let output = ctx.frame(&mut target, &mut app);
    assert_eq!(output.clipboard, None, "written only once");
}

#[derive(Default)]
struct Long {
    values: Vec<String>,
    inputs: Vec<cpui::Rect>,
    /// Input to focus next frame.
    focus: Option<usize>,
    responses: Vec<Response>,
}

impl App for Long {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.values.is_empty() {
            self.values = vec![String::new(); 20];
        }
        if let Some(i) = self.focus.take()
            && let Some(response) = self.responses.get(i)
        {
            ui.focus(response);
        }
        let mut responses = Vec::new();
        ui.scroll().w_fill().fill().gap(8).children(|ui| {
            for value in &mut self.values {
                responses.push(ui.text_input(value).response());
            }
        });
        self.inputs = responses.iter().map(Response::rect).collect();
        self.responses = responses;
    }
}

fn long() -> (Offscreen, Context, Long) {
    let mut target = Offscreen::new(300.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Long::default();
    for _ in 0..3 {
        ctx.frame(&mut target, &mut app);
    }
    (target, ctx, app)
}

/// `covered` is the height hidden at the bottom of the 300 px scroll area.
fn visible(item: cpui::Rect, covered: f32) -> bool {
    item.y >= 0.0 && item.bottom() <= 300.0 - covered
}

#[test]
fn focusing_a_widget_scrolls_it_into_view() {
    let (mut target, mut ctx, mut app) = long();
    assert!(!visible(app.inputs[15], 0.0));
    app.focus = Some(15);
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    assert!(visible(app.inputs[15], 0.0), "{:?}", app.inputs[15]);
}

#[test]
fn a_shrinking_window_keeps_the_focused_input_in_view() {
    let (mut target, mut ctx, mut app) = long();
    app.focus = Some(6);
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    assert!(visible(app.inputs[6], 0.0));
    assert!(!visible(app.inputs[6], 200.0), "{:?}", app.inputs[6]);
    // The keyboard covers the bottom 200 px.
    ctx.set_insets(cpui::Edges {
        bottom: 200.0,
        ..cpui::Edges::default()
    });
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    assert!(visible(app.inputs[6], 200.0), "{:?}", app.inputs[6]);
}

#[test]
fn a_pointer_press_does_not_scroll() {
    let (mut target, mut ctx, mut app) = long();
    // Click the top edge of the partly visible input.
    let i = app.inputs.iter().position(|r| r.bottom() > 300.0).unwrap();
    let before = app.inputs[i];
    ctx.input.pointer = Some((before.x + 10.0, before.y + 4.0));
    ctx.frame(&mut target, &mut app);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut target, &mut app);
    (ctx.input.released, ctx.input.down) = (true, false);
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);
    assert_eq!(
        app.inputs[i], before,
        "no scrolling when focus comes from the pointer"
    );
}
