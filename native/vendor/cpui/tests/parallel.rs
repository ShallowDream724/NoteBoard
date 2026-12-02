//! Multithreaded drawing matches single-threaded drawing pixel for pixel.

#[path = "../examples/common/gallery.rs"]
mod gallery;

use cpui::{App, Color, Context, CustomOptions, Frame, Offscreen, Rect, Sizing, Style, Theme, Ui};

struct Rows;

impl App for Rows {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.heading("多线程绘制");
        ui.list(10_000).row_height(24.0).style(Style::column().fill()).show(|ui, i| {
            let stripe = if i % 2 == 1 {
                Color::hex(0xf6f8fa)
            } else {
                Color::hex(0xffffff)
            };
            ui.container(Style::row().fill().px(16).gap(12).bg(stripe)).children(|ui| {
                ui.text(i).muted();
                ui.text(format_args!(
                    "第 {i} 行：文字与 emoji 😀 一起混合，English too"
                ));
                ui.spacer();
                ui.custom(
                    0,
                    Sizing::Fixed(60.0),
                    Sizing::Fixed(10.0),
                    CustomOptions::new(),
                );
            });
        });
    }

    fn paint(&mut self, _key: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rounded(rect, 3.0, Color::hex(0x3574f0));
    }
}

/// Returns each frame's pixels after scrolling, hovering and partial redraws.
fn frames<A: App>(mut app: A, threads: usize) -> Vec<Vec<u32>> {
    let mut target = Offscreen::new(1500.0, 1100.0, 2.0).unwrap().with_threads(threads);
    let mut ctx = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut out = Vec::new();
    for step in 0..6 {
        match step {
            1 => ctx.input.pointer = Some((700.0, 500.0)),
            2 => ctx.input.scroll = 130.0,
            3 => ctx.input.pointer = Some((300.0, 200.0)),
            4 => target.invalidate(),
            _ => {}
        }
        ctx.frame(&mut target, &mut app);
        out.push(target.snapshot().pixels.clone());
    }
    out
}

fn assert_same(serial: &[Vec<u32>], parallel: &[Vec<u32>]) {
    for (i, (a, b)) in serial.iter().zip(parallel).enumerate() {
        let different = a.iter().zip(b).filter(|(a, b)| a != b).count();
        assert_eq!(different, 0, "frame {i} has {different} different pixels");
    }
}

#[test]
fn a_text_list_is_identical_with_and_without_threads() {
    assert_same(&frames(Rows, 1), &frames(Rows, 4));
}

#[test]
fn the_gallery_is_identical_with_and_without_threads() {
    let app = || gallery::Gallery {
        name: "张三".into(),
        dialog_open: true,
        ..gallery::Gallery::new()
    };
    assert_same(&frames(app(), 1), &frames(app(), 4));
}
