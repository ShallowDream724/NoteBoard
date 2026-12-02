//! Frame flow, cursors, secondary and double clicks, scrollbars and wakeups.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

mod common;

use common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Context, CursorIcon, Offscreen, Response, Style, Theme, Ui, Waker};

#[derive(Default)]
struct Counter {
    count: u32,
    name: String,
    button: Option<Response>,
    input: Option<Response>,
    double: u32,
    menu: Vec<&'static str>,
    first_row: usize,
}

impl App for Counter {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(300)).children(|ui| {
            ui.heading(format_args!("计数 {}", self.count));
            let button = ui.button("加一").response();
            self.count += u32::from(button.clicked());
            self.double += u32::from(button.double_clicked());
            ui.context_menu(&button).children(|ui| {
                for item in ["复制", "删除"] {
                    if ui.menu_item(item).clicked() {
                        self.menu.push(item);
                    }
                }
            });
            self.button = Some(button);
            self.input = Some(ui.text_input(&mut self.name).placeholder("名字").response());
            let mut first = usize::MAX;
            let list = Style::column().w_fill().h(100);
            ui.list(1000).row_height(20.0).style(list).show(|ui, row| {
                first = first.min(row);
                ui.text(format_args!("第 {row} 行"));
            });
            self.first_row = first;
        });
    }
}

fn counter() -> Driver<Counter> {
    Driver::with_size(Counter::default(), 400.0, 400.0)
}

impl Driver<Counter> {
    fn heading(&self) -> String {
        self.first(Role::Heading).label().unwrap().to_owned()
    }
}

fn center(r: &Response) -> (f32, f32) {
    let r = r.rect();
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn the_presented_frame_reflects_state_changed_by_its_input() {
    let mut d = counter();
    let at = center(d.app.button.as_ref().unwrap());
    d.click_at(at);
    // The heading, declared first, already shows the count in the release frame.
    assert_eq!((d.app.count, d.heading().as_str()), (1, "计数 1"));
}

#[test]
fn the_first_frame_already_knows_its_layout() {
    let d = counter();
    let button = d.app.button.as_ref().unwrap().rect();
    assert!(button.w > 0.0 && button.h > 0.0);
}

#[test]
fn double_clicks_are_reported_once() {
    let mut d = counter();
    let at = center(d.app.button.as_ref().unwrap());
    d.click_at(at);
    d.click_at(at);
    assert_eq!((d.app.count, d.app.double), (2, 1));
}

#[test]
fn hovering_a_text_input_shows_the_text_cursor() {
    let mut d = counter();
    assert_eq!(d.frame().cursor, CursorIcon::Default);
    assert!(!d.ctx.pointer_grabbed());
    d.ctx.input.pointer = Some(center(d.app.input.as_ref().unwrap()));
    assert_eq!(d.frame().cursor, CursorIcon::Text);
}

#[test]
fn secondary_click_opens_a_menu_that_closes_on_choice() {
    let mut d = counter();
    let at = center(d.app.button.as_ref().unwrap());
    d.ctx.input.pointer = Some(at);
    d.ctx.input.secondary = true;
    d.frame();
    let menu = |d: &Driver<Counter>| {
        let nodes = d.ctx.accessibility().nodes;
        nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Menu)
            .map(|(_, n)| n.bounds().unwrap())
    };
    let bounds = menu(&d).expect("the menu is open");
    assert_eq!(
        (bounds.x0 as f32, bounds.y0 as f32),
        at,
        "the menu is at the pointer"
    );
    d.click_at((bounds.x0 as f32 + 20.0, bounds.y1 as f32 - 12.0));
    assert_eq!(d.app.menu, ["删除"]);
    assert!(menu(&d).is_none());
    assert_eq!(
        d.app.count, 0,
        "clicking a menu item does not click the button below"
    );
}

#[test]
fn arrow_keys_and_enter_choose_a_menu_item() {
    let mut d = counter();
    d.ctx.input.pointer = Some(center(d.app.button.as_ref().unwrap()));
    d.ctx.input.secondary = true;
    d.frame();
    for key in [cpui::Key::Down, cpui::Key::Down, cpui::Key::Enter] {
        d.ctx.input.keys.push(key);
        d.frame();
    }
    assert_eq!(d.app.menu, ["删除"]);
    let nodes = d.ctx.accessibility().nodes;
    assert!(nodes.iter().all(|(_, n)| n.role() != Role::Menu));
    assert_eq!(d.app.count, 0);
}

#[test]
fn dropped_files_and_fullscreen_requests_pass_through() {
    struct Drop(Vec<std::path::PathBuf>, bool);
    impl App for Drop {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0.extend_from_slice(ui.dropped_files());
            self.1 = ui.files_hovering();
            if !ui.dropped_files().is_empty() {
                ui.set_fullscreen(true);
            }
        }
    }
    let mut r = Offscreen::new(100.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Drop(Vec::new(), false);
    ctx.input.file_hover = true;
    let hovering = ctx.frame(&mut r, &mut app);
    assert!(app.1 && hovering.fullscreen.is_none());
    ctx.input.file_hover = false;
    ctx.input.dropped.push("/tmp/a.txt".into());
    let dropped = ctx.frame(&mut r, &mut app);
    assert_eq!(app.0, [std::path::PathBuf::from("/tmp/a.txt")]);
    assert_eq!(dropped.fullscreen, Some(true));
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.0.len(), 1, "dropped files are reported for one frame");
}

#[test]
fn dragging_the_scrollbar_scrolls_the_list() {
    let mut d = counter();
    let input = d.app.input.as_ref().unwrap().rect();
    // The list is below the input, its scrollbar at the right.
    let (right, top) = (input.right(), input.bottom() + 10.0);
    d.ctx.input.pointer = Some((right - 5.0, top + 6.0));
    d.frame();
    assert!(
        d.ctx.pointer_grabbed(),
        "the scrollbar handles its own drag"
    );
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    assert_eq!(d.app.first_row, 0);
    d.ctx.input.pointer = Some((right - 5.0, top + 6.0 + 38.0));
    d.frame();
    // Track 96, thumb 24: just over half of the 72 travel scrolls just over halfway.
    assert!((480..560).contains(&d.app.first_row), "{}", d.app.first_row);
}

#[test]
fn wakers_quit_and_title_reach_the_window_layer() {
    struct Commands(u32);
    impl App for Commands {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0 += 1;
            ui.set_title(format_args!("第 {} 帧", self.0));
            if self.0 == 1 {
                ui.waker().wake();
                ui.quit();
            }
        }
    }
    let mut r = Offscreen::new(100.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let woken = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&woken);
    ctx.set_waker(Waker::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    }));
    let mut app = Commands(0);
    let first = ctx.frame(&mut r, &mut app);
    assert!(woken.load(Ordering::Relaxed) >= 1);
    assert!(first.quit);
    assert!(first.title.is_some_and(|t| t.starts_with("第 ")));
    assert!(
        !ctx.frame(&mut r, &mut app).quit,
        "the quit request is reported for one frame"
    );
}

#[derive(Default)]
struct Strip {
    first: f32,
}

impl App for Strip {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w(240)).children(|ui| {
            ui.scroll().style(Style::row().w_fill().gap(10)).children(|ui| {
                for i in 0..10 {
                    let button = ui.key(i, |ui| ui.button(i).w(80).response());
                    if i == 0 {
                        self.first = button.rect().x;
                    }
                }
            });
        });
    }
}

#[test]
fn rows_scroll_sideways_with_either_wheel_axis() {
    let mut r = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Strip::default();
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.first, 20.0);
    ctx.input.pointer = Some((100.0, 30.0));
    ctx.input.scroll_x = 150.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.first, -130.0);
    // With no vertical scroll area, the wheel scrolls it, up to 890 - 200.
    ctx.input.scroll = 1000.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.first, 20.0 - 690.0);
}
