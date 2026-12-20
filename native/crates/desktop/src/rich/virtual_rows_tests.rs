use super::super::{Presentation, RichAction, RichView};
use crate::palette::ThemeName;
use cpui::{App, Context, Offscreen, Rect, Ui};
use noteboard_document::{Document, Format, TableArea, TableEdit};
use std::time::Duration;

const HEIGHT: f32 = 420.0;
const COUNT: usize = 360;

struct Pane {
    view: RichView,
    document: Document,
    action: Option<RichAction>,
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(action) = self.view.show(
            ui,
            &self.document,
            self.document.revision(),
            0,
            0,
            ThemeName::ChenGuang.palette(),
            HEIGHT,
            None,
        ) && !matches!(action, RichAction::MoveSelection(_))
        {
            self.action = Some(action);
        }
    }
}

fn harness(source: &str) -> (Context, Offscreen, Pane) {
    let mut settings = noteboard_settings::Settings::default();
    settings.editor.enable_block_handle = true;
    let mut view = RichView::new();
    view.configure(Presentation::new(&settings));
    let mut pane = Pane {
        view,
        document: Document::open(Format::Markdown, source),
        action: None,
    };
    let mut context = Context::new(ThemeName::ChenGuang.theme());
    let mut target = Offscreen::new(760.0, HEIGHT, 1.0).unwrap();
    frames(&mut context, &mut target, &mut pane);
    (context, target, pane)
}

fn frames(context: &mut Context, target: &mut Offscreen, pane: &mut Pane) {
    for _ in 0..6 {
        context.frame(target, pane);
    }
}

fn bounds(context: &Context, label: &str) -> Vec<Rect> {
    context
        .accessibility()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            (node.label() == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
        .map(|rect| {
            Rect::new(
                rect.x0 as f32,
                rect.y0 as f32,
                rect.width() as f32,
                rect.height() as f32,
            )
        })
        .collect()
}

fn middle(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)
}

fn assert_continuous(context: &Context, row_label: &str, max: usize) {
    assert!(
        (5..=max).contains(&bounds(context, row_label).len()),
        "bounded mounted rows for {row_label}"
    );
    assert!(bounds(context, "上一页").is_empty());
    assert!(bounds(context, "下一页").is_empty());
}

#[test]
fn editing_near_the_end_of_a_tall_paragraph_keeps_each_frame_in_place() {
    let source = format!("{}末尾", "一段中文".repeat(800));
    let (context, target, pane) = harness(&source);
    assert_eq!(pane.document.block_slice().len(), 1);
    check_edit_offsets(context, target, pane);
}

#[test]
fn editing_near_the_end_after_a_table_and_image_keeps_each_frame_in_place() {
    use super::super::assets;
    use base64::Engine;

    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="120"><rect width="160" height="120" fill="red"/></svg>"#;
    let src = format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    );
    // A wide word takes more lines than the initial byte-count estimate.
    let source = format!(
        "{}![插图]({src})\n\n| 甲 | 乙 |\n| --- | --- |\n| 一 | 二 |\n\n{}末尾",
        "上文\n\n".repeat(10),
        "W".repeat(180)
    );
    let (mut context, mut target, mut pane) = harness(&source);
    let key = assets::Key::photo(&src, None).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !assets::ready(&key) {
        context.frame(&mut target, &mut pane);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(&mut context, &mut target, &mut pane);
    check_edit_offsets(context, target, pane);
}

fn check_edit_offsets(mut context: Context, mut target: Offscreen, mut pane: Pane) {
    let byte = pane.document.source().find("末尾").unwrap();
    pane.view.scroll_to_source(byte);
    frames(&mut context, &mut target, &mut pane);
    let before = pane.view.scroll.offset;
    assert!(before > 100.0, "expected a scrolled document, got {before}");
    let caret_y = |pane: &Pane| {
        let (_, caret) = pane.view.editor.selection().unwrap();
        pane.view.editor.caret_rect(caret).unwrap().y
    };
    let y = caret_y(&pane);
    assert!((0.0..HEIGHT).contains(&y));
    context.input.preedit = "zhong".into();
    context.input.preedit_cursor = Some((5, 5));
    context.frame(&mut target, &mut pane);
    assert!(pane.action.is_none());
    context.input.preedit.clear();
    context.input.preedit_cursor = None;
    for insert in [true, false] {
        if insert {
            context.input.text.push('中');
        } else {
            context.input.keys.push(cpui::Key::Backspace);
        }
        context.frame(&mut target, &mut pane);
        let (from, to, text) = match (insert, pane.action.take()) {
            (true, Some(RichAction::WriteText { from, to, text, .. }))
            | (false, Some(RichAction::ReplaceSelection { from, to, text })) => (from, to, text),
            _ => panic!("expected a text edit"),
        };
        assert_eq!(text, if insert { "中" } else { "" });
        let caret = pane
            .document
            .replace_rich_selection(&from, &to, &text)
            .unwrap();
        pane.view
            .restore_selection(pane.document.revision(), (caret.clone(), caret));
        // Sampling only the final frame misses a jump and correction on consecutive frames.
        for frame in 0..5 {
            context.frame(&mut target, &mut pane);
            let offset = pane.view.scroll.offset;
            let current_y = caret_y(&pane);
            assert!(
                (offset - before).abs() <= 0.5 && (current_y - y).abs() <= 0.5,
                "frame {frame} after {text:?}, scroll {before} → {offset}, caret {y} → {current_y}"
            );
        }
    }
    assert_eq!(pane.document.source().find("末尾"), Some(byte));

    // A real line wrap must still grow the scroll range and follow the end.
    let (_, at) = pane.view.editor.selection().unwrap();
    let caret = pane
        .document
        .replace_rich_selection(at, at, &"字".repeat(48))
        .unwrap();
    pane.view
        .restore_selection(pane.document.revision(), (caret.clone(), caret));
    frames(&mut context, &mut target, &mut pane);
    let end = pane.view.scroll.clamp(f32::MAX, HEIGHT);
    assert!(end > before + 10.0);
    assert!((pane.view.scroll.offset - end).abs() < 0.5);
}

#[test]
fn large_task_list_keeps_logical_rows_and_accepts_drag_after_scrolling() {
    let source = (0..COUNT)
        .map(|i| {
            let detail = if i % 17 == 0 {
                " plus a paragraph that wraps".repeat(12)
            } else {
                String::new()
            };
            format!("- [ ] Task {i:03}{detail}")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let (mut context, mut target, mut pane) = harness(&source);
    assert_continuous(&context, "切换完成状态", 48);
    let byte = source.find("Task 143").unwrap() + 3;
    let anchor = pane.document.semantic_anchor_at(byte).unwrap();
    pane.view.scroll_to_source(byte);
    frames(&mut context, &mut target, &mut pane);
    let text = pane.view.editor.caret_rect(&anchor).unwrap_or_else(|| {
        panic!(
            "missing list anchor {anchor:?}, offset {}, selection {:?}",
            pane.view.scroll.offset,
            pane.view.editor.selection()
        )
    });
    assert!((text.y - HEIGHT * 0.5).abs() < 32.0);
    assert_continuous(&context, "切换完成状态", 52);

    context.input.pointer = Some((text.x + 6.0, text.y + text.h * 0.5));
    frames(&mut context, &mut target, &mut pane);
    let handle = bounds(&context, "编辑列表项")[0];
    context.input.pointer = Some(middle(handle));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut target, &mut pane);
    let initial = pane.view.scroll.offset;
    context.input.pointer = Some((text.x + 6.0, HEIGHT - 1.0));
    for _ in 0..35 {
        std::thread::sleep(Duration::from_millis(18));
        context.frame(&mut target, &mut pane);
    }
    assert!(
        pane.view.scroll.offset > initial + HEIGHT,
        "stationary edge drag crossed a viewport"
    );
    context.input.pointer = Some((text.x + 6.0, HEIGHT * 0.5));
    frames(&mut context, &mut target, &mut pane);
    let (destination, rect) = pane
        .view
        .block_controls
        .nested
        .iter()
        .find(|(at, rect)| {
            at.path.len() == 1 && at.path[0] > 153 && rect.y > 120.0 && rect.bottom() < 320.0
        })
        .cloned()
        .unwrap();
    context.input.pointer = Some((rect.x + rect.w * 0.5, rect.y + rect.h * 0.8));
    context.frame(&mut target, &mut pane);
    context.input.down = false;
    context.input.released = true;
    context.frame(&mut target, &mut pane);
    let Some(RichAction::MoveBlocks {
        target: actual,
        after,
        ..
    }) = pane.action.take()
    else {
        panic!("drag across the list window must resolve to a sibling item");
    };
    assert_eq!(actual.block_index, destination.block_index);
    assert_eq!(actual.path.len(), 1);
    assert_eq!(actual.path[0] + usize::from(after), destination.path[0] + 1);

    context.input.pointer = Some((730.0, 260.0));
    context.input.scroll = 15_000.0;
    frames(&mut context, &mut target, &mut pane);
    assert!(
        pane.view
            .block_controls
            .nested
            .iter()
            .any(|(at, rect)| { at.path == [COUNT - 1] && rect.y > 0.0 && rect.bottom() < HEIGHT }),
        "offset {}, last rows {:?}",
        pane.view.scroll.offset,
        pane.view
            .block_controls
            .nested
            .iter()
            .rev()
            .take(5)
            .collect::<Vec<_>>()
    );
    assert_continuous(&context, "切换完成状态", 52);
}

#[test]
fn large_table_drag_extends_one_selection_across_row_windows() {
    let mut source = String::from("| Key | Status |\n| --- | --- |\n");
    for i in 1..COUNT {
        let detail = if i % 19 == 0 {
            " Long detail".repeat(18)
        } else {
            String::new()
        };
        source.push_str(&format!("| Row {i:03}{detail} | Ready |\n"));
    }
    let (mut context, mut target, mut pane) = harness(&source);
    assert_continuous(&context, "拖动调整行高", 32);
    let byte = source.find("Row 137").unwrap() + 2;
    let mut anchor = pane.document.semantic_anchor_at(byte).unwrap();
    anchor.byte_in_value = 0;
    pane.view.scroll_to_source(byte);
    frames(&mut context, &mut target, &mut pane);
    let caret = pane.view.editor.caret_rect(&anchor).unwrap_or_else(|| {
        panic!(
            "missing table anchor {anchor:?}, offset {}, selection {:?}",
            pane.view.scroll.offset,
            pane.view.editor.selection()
        )
    });
    assert!((caret.y - HEIGHT * 0.5).abs() < 32.0);
    assert_continuous(&context, "拖动调整行高", 32);

    context.input.pointer = Some((caret.x - 8.0, caret.y + 4.0));
    context.frame(&mut target, &mut pane);
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut target, &mut pane);
    let initial = pane.view.scroll.offset;
    context.input.scroll = 3_700.0;
    frames(&mut context, &mut target, &mut pane);
    assert!(pane.view.scroll.offset > initial + HEIGHT * 4.0);
    let (row, caret) = (179..COUNT)
        .find_map(|row| {
            let byte = source.find(&format!("Row {row:03}"))?;
            let at = pane.document.semantic_anchor_at(byte)?;
            let caret = pane.view.editor.caret_rect(&at)?;
            (caret.y > 100.0 && caret.y < 290.0).then_some((row, caret))
        })
        .unwrap();
    context.input.pointer = Some((caret.x - 8.0, caret.y + 4.0));
    context.frame(&mut target, &mut pane);
    context.input.down = false;
    context.input.released = true;
    frames(&mut context, &mut target, &mut pane);

    let clear = bounds(&context, "清空选中单元格")[0];
    context.input.pointer = Some(middle(clear));
    context.input.down = true;
    context.input.pressed = true;
    context.frame(&mut target, &mut pane);
    context.input.down = false;
    context.input.released = true;
    context.frame(&mut target, &mut pane);
    assert!(matches!(&pane.action, Some(RichAction::Table {
        operation: TableEdit::Clear(TableArea { rows, columns }), ..
    }) if *rows == (137..row + 1) && *columns == (0..1)));

    context.input.pointer = Some((730.0, 260.0));
    context.input.scroll = 25_000.0;
    frames(&mut context, &mut target, &mut pane);
    let end = pane
        .document
        .semantic_anchor_at(source.find("Row 359").unwrap())
        .unwrap();
    let caret = pane.view.editor.caret_rect(&end).unwrap();
    assert!(caret.y > 0.0 && caret.y < HEIGHT);
    assert_continuous(&context, "拖动调整行高", 32);
}
