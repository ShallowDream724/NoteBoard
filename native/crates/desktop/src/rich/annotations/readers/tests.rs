use super::*;
use crate::palette::ThemeName;
use cpui::{App, Context, Offscreen};
use noteboard_document::{Format, SemanticAnchor};

struct Pane {
    parent: Document,
    view: RichView,
    action: Option<RichAction>,
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.action = self.view.show(
            ui,
            &self.parent,
            1,
            0,
            0,
            ThemeName::ChenGuang.palette(),
            420.,
            None,
        );
    }
}

fn click(ctx: &mut Context, target: &mut Offscreen, pane: &mut Pane, point: (f32, f32)) {
    ctx.input.pointer = Some(point);
    ctx.frame(target, pane);
    ctx.input.down = true;
    ctx.input.pressed = true;
    ctx.frame(target, pane);
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.frame(target, pane);
}

#[test]
fn annotation_text_and_marker_open_a_nonmodal_pinnable_reader() {
    let mut parent = Document::open(
        Format::Markdown,
        "沿着溪边寻找林间线索，找一处平坦的地方休息。",
    );
    let from = parent.semantic_anchor_at("沿着溪边寻找".len()).unwrap();
    let mut to = from.clone();
    to.byte_in_value += "林间线索".len();
    parent.create_rich_annotation(&from, &to, "同一处景色，也有不同的光线与情绪。晨光记轮廓，林间记发现，暮色回看一天的变化。\n点击图钉固定这次说明。").unwrap();
    let original = parent.source().to_owned();
    let mut app = Pane {
        parent,
        view: RichView::new(),
        action: None,
    };
    let mut ctx = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(730., 420., 1.).unwrap();
    for _ in 0..5 {
        ctx.frame(&mut target, &mut app);
    }
    let (block, node) = app
        .parent
        .block_slice()
        .iter()
        .enumerate()
        .find_map(|(i, b)| {
            b.node
                .as_ref()
                .filter(|n| n["type"] == "paragraph")
                .map(|n| (i, n))
        })
        .unwrap();
    let end = super::super::markers(node, block)[0]
        .endpoint
        .clone()
        .unwrap();
    let caret = app.view.editor.caret_rect(&end).unwrap();
    let next = SemanticAnchor {
        path: vec![end.path[0] + 1],
        byte_in_value: 0,
        ..end
    };
    let after = app.view.editor.caret_rect(&next).unwrap();
    assert!((after.x - caret.x - 22.).abs() < 0.1);
    ctx.input.pointer = Some((caret.x - 8., caret.y + caret.h * 0.5));
    ctx.frame(&mut target, &mut app);
    let readers = &mut app.view.editor.readers;
    assert!(readers.panels.is_empty());
    readers.pending.as_mut().expect("delay hover opening").1 = Instant::now();
    ctx.frame(&mut target, &mut app);
    let rect = app.view.editor.readers.panels[0].rect;
    ctx.input.pointer = Some((rect.x + 20., rect.y + 20.));
    ctx.frame(&mut target, &mut app);
    assert!(app.view.editor.readers.panels[0].leave.is_none());
    ctx.input.pointer = Some((40., 390.));
    ctx.frame(&mut target, &mut app);
    let panel = &mut app.view.editor.readers.panels[0];
    *panel.leave.as_mut().expect("delay hover dismissal") = Instant::now();
    ctx.frame(&mut target, &mut app);
    assert!(app.view.editor.readers.panels.is_empty());
    click(
        &mut ctx,
        &mut target,
        &mut app,
        (caret.x - 8., caret.y + caret.h * 0.5),
    );
    assert_eq!(app.view.editor.readers.panels.len(), 1);
    ctx.input.keys.push(Key::Escape);
    ctx.frame(&mut target, &mut app);
    assert!(app.view.editor.readers.panels.is_empty());
    click(
        &mut ctx,
        &mut target,
        &mut app,
        (caret.x + 11., caret.y + 7.),
    );
    for _ in 0..5 {
        ctx.frame(&mut target, &mut app);
    }
    assert!(app.view.annotation.is_none());
    let rect = app.view.editor.readers.panels[0].rect;
    if let Some(path) = std::env::var_os("NOTEBOARD_READER_IMAGE") {
        let snapshot = target.snapshot();
        let samples: Vec<_> = snapshot
            .pixels
            .iter()
            .flat_map(|pixel| {
                let [a, r, g, b] = pixel.to_be_bytes();
                [r, g, b, a]
            })
            .collect();
        image::save_buffer(
            path,
            &samples,
            snapshot.width as u32,
            snapshot.height as u32,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    click(
        &mut ctx,
        &mut target,
        &mut app,
        (rect.x + rect.w - 51., rect.y + 18.),
    );
    assert!(app.view.editor.readers.panels[0].pinned);
    ctx.frame(&mut target, &mut app);
    ctx.input.pointer = Some((rect.x + 30., rect.y + 16.));
    ctx.frame(&mut target, &mut app);
    ctx.input.down = true;
    ctx.input.pressed = true;
    ctx.frame(&mut target, &mut app);
    ctx.input.pointer = Some((rect.x + 60., rect.y + 36.));
    ctx.frame(&mut target, &mut app);
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.frame(&mut target, &mut app);
    let moved = app.view.editor.readers.panels[0].rect;
    assert_eq!((moved.x, moved.y), (rect.x + 30., rect.y + 20.));
    ctx.input.keys.push(Key::Right);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.view.editor.readers.panels[0].rect.x, moved.x + 10.);
    ctx.frame(&mut target, &mut app);
    let moved = app.view.editor.readers.panels[0].rect;
    click(
        &mut ctx,
        &mut target,
        &mut app,
        (moved.x + moved.w - 8., moved.y + moved.h - 8.),
    );
    ctx.input.keys.push(Key::Right);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.view.editor.readers.panels[0].rect.w, moved.w + 16.);
    click(&mut ctx, &mut target, &mut app, (40., 390.));
    assert_eq!(app.view.editor.readers.panels.len(), 1);
    assert_eq!(app.parent.source(), original);
}
