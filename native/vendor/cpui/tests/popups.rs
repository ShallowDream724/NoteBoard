//! Tooltips, popovers, selects and dialogs.

use std::time::{Duration, Instant};

use cpui::{App, Context, Key, Offscreen, Rect, Response, Style, Theme, Ui};

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

struct Driver<A> {
    r: Offscreen,
    ctx: Context,
    app: A,
    start: Instant,
    ms: u64,
}

impl<A: App> Driver<A> {
    fn new(app: A) -> Driver<A> {
        let mut d = Driver {
            r: Offscreen::new(600.0, 400.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app,
            start: Instant::now(),
            ms: 0,
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) -> cpui::FrameOutput {
        self.ms += 16;
        self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
        self.ctx.frame(&mut self.r, &mut self.app)
    }

    fn wait(&mut self, ms: u64) {
        self.ms += ms;
    }

    fn hover(&mut self, at: (f32, f32)) {
        self.ctx.input.pointer = Some(at);
        self.frame();
    }

    fn click(&mut self, at: (f32, f32)) {
        self.ctx.input.pointer = Some(at);
        self.ctx.input.pressed = true;
        self.frame();
        self.ctx.input.released = true;
        self.frame();
        self.frame();
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frame();
        self.frame();
    }
}

#[derive(Default)]
struct Tip {
    button: Rect,
}

impl App for Tip {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let r = ui.button("保存").tooltip("保存到磁盘").response();
            self.button = r.rect();
        });
    }
}

#[test]
fn tooltips_wait_before_appearing() {
    let mut d = Driver::new(Tip::default());
    let shown = |d: &Driver<Tip>| {
        let nodes = d.ctx.accessibility().nodes;
        nodes.iter().any(|(_, n)| n.role() == cpui::accesskit::Role::Tooltip)
    };
    d.hover(center(d.app.button));
    // The tooltip delay, a tenth of a second, has not passed: frames are 16 ms apart here.
    for _ in 0..2 {
        d.frame();
    }
    let out = d.frame();
    let wake = out.wake.expect("asks for a frame at the time the tooltip is due");
    assert!(wake > d.start + Duration::from_millis(d.ms));
    assert!(!shown(&d), "not before the delay");
    d.wait(400);
    d.frame();
    assert!(shown(&d), "after the delay");
}

#[test]
fn a_press_hides_the_tooltip_until_the_pointer_leaves() {
    let mut d = Driver::new(Tip::default());
    let shown = |d: &Driver<Tip>| {
        let nodes = d.ctx.accessibility().nodes;
        nodes.iter().any(|(_, n)| n.role() == cpui::accesskit::Role::Tooltip)
    };
    // Clicked as soon as the pointer arrives, as a button that opens a popover is.
    d.click(center(d.app.button));
    d.wait(400);
    d.frame();
    assert!(!shown(&d), "hidden over the popup the press opened");
    d.hover((590.0, 390.0));
    d.hover(center(d.app.button));
    d.wait(400);
    d.frame();
    assert!(shown(&d), "back once the pointer has left and returned");
}

#[derive(Default)]
struct Pop {
    open: bool,
    toggle: Rect,
    inside: Rect,
}

impl App for Pop {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let r: Response = ui.button("更多").response();
            self.toggle = r.rect();
            let shown = ui.popover(&r).children(|ui| {
                self.inside = ui.button("面板里的按钮").response().rect();
            });
            self.open = shown.is_some();
        });
    }
}

#[test]
fn popovers_close_on_escape_or_outside_press() {
    let mut d = Driver::new(Pop::default());
    d.click(center(d.app.toggle));
    assert!(d.app.open);
    d.click(center(d.app.inside));
    assert!(d.app.open);
    d.click((590.0, 390.0));
    assert!(!d.app.open);
    d.click(center(d.app.toggle));
    assert!(d.app.open);
    d.key(Key::Escape);
    assert!(!d.app.open);
    // A press on the toggle is not outside; its click closes.
    d.click(center(d.app.toggle));
    d.click(center(d.app.toggle));
    assert!(!d.app.open);
}

#[derive(Default)]
struct Choose {
    selected: usize,
    field: Rect,
    changed: u32,
}

impl App for Choose {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let options = [(0, "苹果"), (1, "香蕉"), (2, "很长很长的橙子")];
            let r = ui.select(&mut self.selected, &options).response();
            self.field = r.rect();
            self.changed += u32::from(r.changed());
        });
    }
}

#[test]
fn select_opens_a_menu_and_picks_an_option() {
    let mut d = Driver::new(Choose {
        selected: 2,
        ..Choose::default()
    });
    let field = d.app.field;
    assert!(
        field.w > 100.0,
        "width follows the longest option: {field:?}"
    );
    d.click(center(field));
    // The first item touches the menu's top edge.
    let first = (field.x + 20.0, field.bottom() + 4.0 + 1.0 + 4.0 + 6.0);
    d.click(first);
    assert_eq!((d.app.selected, d.app.changed), (0, 1));
    assert_eq!(d.app.field, field, "width stays when the selection changes");
    d.click(first);
    assert_eq!(d.app.selected, 0);
    d.click(center(field));
    d.key(Key::Escape);
    d.click(first);
    assert_eq!((d.app.selected, d.app.changed), (0, 1));
}

#[derive(Default)]
struct Modal {
    open: bool,
    base_clicks: u32,
    base: Rect,
    inside: Rect,
    inside_clicks: u32,
}

impl App for Modal {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w_fill().h_fill()).children(|ui| {
            let b = ui.button("底层按钮").response();
            self.base = b.rect();
            self.base_clicks += u32::from(b.clicked());
            if self.open {
                ui.open_dialog("modal");
            }
            ui.dialog("modal").title("确认").children(|ui| {
                let r = ui.button("确定").response();
                self.inside = r.rect();
                self.inside_clicks += u32::from(r.clicked());
            });
            self.open = ui.is_dialog_open("modal");
        });
    }
}

#[test]
fn dialogs_block_the_window_and_close_on_escape_or_scrim() {
    let mut d = Driver::new(Modal {
        open: true,
        ..Modal::default()
    });
    d.frame();
    d.click(center(d.app.base));
    assert_eq!((d.app.base_clicks, d.app.open), (0, false));
    d.app.open = true;
    d.frame();
    d.frame();
    d.click(center(d.app.inside));
    assert_eq!((d.app.inside_clicks, d.app.open), (1, true));
    d.key(Key::Escape);
    assert!(!d.app.open);
    d.click(center(d.app.base));
    assert_eq!(d.app.base_clicks, 1);
}

#[test]
fn dialogs_fade_in_and_out_without_taking_input_while_closing() {
    let dialog = |d: &Driver<Modal>| {
        let nodes = d.ctx.accessibility().nodes;
        let found = nodes.into_iter().find(|(_, n)| n.role() == cpui::accesskit::Role::Dialog);
        found.map(|(_, n)| n.bounds().unwrap())
    };
    // The window's corner, under the scrim: lighter while the scrim fades in.
    let corner = |d: &Driver<Modal>| {
        let image = d.r.snapshot();
        image.pixels[(image.height as usize - 2) * image.width as usize + 1] & 0xff
    };
    let mut d = Driver::new(Modal::default());
    let clear = corner(&d);
    d.app.open = true;
    d.frame();
    assert!(dialog(&d).is_some(), "shown from the first frame");
    let fading = corner(&d);
    for _ in 0..20 {
        d.frame();
    }
    let dimmed = corner(&d);
    assert!(
        clear > fading && fading > dimmed,
        "{clear} > {fading} > {dimmed}"
    );

    d.key(Key::Escape);
    assert!(!d.app.open);
    assert!(dialog(&d).is_some(), "still drawn while it fades out");
    // A click where its button is reaches nothing in it.
    d.click(center(d.app.inside));
    assert_eq!(d.app.inside_clicks, 0);
    for _ in 0..20 {
        d.frame();
    }
    assert_eq!(dialog(&d), None, "gone once faded out");
}

/// A popover on `side`, aligned by `align`, around a button in the middle of the window.
struct Placed {
    side: cpui::Side,
    align: cpui::Align,
    /// Padding around the button, which moves it in the window.
    pad: f32,
    button: Rect,
    panel: Rect,
}

impl App for Placed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(self.pad)).children(|ui| {
            let r = ui.button("Open").response();
            self.button = r.rect();
            ui.popover(&r).side(self.side).align(self.align).w(200).children(|ui| {
                self.panel = ui.button("Inside").w_fill().response().rect();
            });
        });
    }
}

fn placed(side: cpui::Side, align: cpui::Align, pad: f32) -> (Rect, Rect) {
    let empty = Rect::new(0.0, 0.0, 0.0, 0.0);
    let mut d = Driver::new(Placed {
        side,
        align,
        pad,
        button: empty,
        panel: empty,
    });
    d.click(center(d.app.button));
    d.frame();
    (d.app.button, d.app.panel)
}

#[test]
fn a_popover_goes_on_the_side_asked_for() {
    use cpui::{Align, Side};
    let (button, panel) = placed(Side::Bottom, Align::Start, 160.0);
    assert!(panel.y > button.bottom() && panel.x >= button.x);
    let (button, panel) = placed(Side::Top, Align::Start, 160.0);
    assert!(panel.bottom() < button.y);
    let (button, panel) = placed(Side::Right, Align::Start, 160.0);
    assert!(panel.x > button.right());
    let (button, panel) = placed(Side::Left, Align::Start, 240.0);
    assert!(panel.right() < button.x);
    // Without room above, it goes below.
    let (button, panel) = placed(Side::Top, Align::Start, 20.0);
    assert!(panel.y > button.bottom());
}

#[test]
fn a_popover_is_aligned_along_its_side() {
    use cpui::{Align, Side};
    let middle = |r: Rect| r.x + r.w / 2.0;
    let (button, start) = placed(Side::Bottom, Align::Start, 240.0);
    let (_, centered) = placed(Side::Bottom, Align::Center, 240.0);
    let (_, end) = placed(Side::Bottom, Align::End, 240.0);
    assert!((middle(centered) - middle(button)).abs() < 1.0);
    assert!(start.x > centered.x && centered.x > end.x);
    // The panel's padding and border are the same on both sides.
    let inset = start.x - button.x;
    assert!((button.right() - end.right() - inset).abs() < 1.0);
}

#[derive(Default)]
struct FormPop {
    name: String,
    plan: u8,
    open: bool,
    button: Rect,
    input: Rect,
    select: Rect,
    saved: Option<String>,
}

impl App for FormPop {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let r = ui.button("Rename").response();
            self.button = r.rect();
            let shown = ui.popover(&r).w(260).children(|ui| {
                ui.field("Name").children(|ui| {
                    self.input = ui.text_input(&mut self.name).w_fill().response().rect();
                });
                ui.field("Plan").children(|ui| {
                    let plans = [(0, "Free"), (1, "Pro")];
                    self.select = ui.select(&mut self.plan, &plans).w_fill().response().rect();
                });
                if ui.button("Save").primary().clicked() {
                    self.saved = Some(self.name.clone());
                    ui.close_popover();
                }
            });
            self.open = shown.is_some();
        });
    }
}

#[test]
fn a_form_in_a_popover_takes_text_and_opens_its_own_popups() {
    use cpui::accesskit::Role;
    let mut d = Driver::new(FormPop::default());
    d.click(center(d.app.button));
    assert!(d.app.open);
    // Typing goes to the input, and the popover stays.
    d.click(center(d.app.input));
    d.ctx.input.text.push_str("Report");
    d.frame();
    assert_eq!(d.app.name, "Report");
    assert!(d.app.open);
    // A select in it opens over it, and choosing an option closes only the select.
    d.click(center(d.app.select));
    let nodes = d.ctx.accessibility().nodes;
    let pro = nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Pro") && n.role() != Role::ComboBox);
    let b = pro.expect("the option Pro").1.bounds().unwrap();
    d.click((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    assert_eq!(d.app.plan, 1);
    assert!(d.app.open, "choosing an option keeps the popover");
    // The button in it reads the form and closes the popover.
    let nodes = d.ctx.accessibility().nodes;
    let save = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label() == Some("Save"));
    let b = save.unwrap().1.bounds().unwrap();
    d.click((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
    assert_eq!(d.app.saved.as_deref(), Some("Report"));
    assert!(!d.app.open);
}
