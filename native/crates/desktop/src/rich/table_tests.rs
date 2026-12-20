use super::super::{RichAction, RichView};
use crate::{palette::ThemeName, test_support::snapshot};
use cpui::{App, Context, Offscreen, Rect, Ui};
use noteboard_document::{Document, Format, RichFormat, TableArea, TableEdit, TableStyle};

const SOURCE: &str = "正文\n\n| 第一列 | 第二列 |\n| --- | --- |\n| 第一格 | 第二格 |";

struct Pane {
    view: RichView,
    document: Document,
    theme: ThemeName,
    action: Option<TableEdit>,
    caption_requested: bool,
    find: Option<String>,
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let find = ui.input().shortcuts.contains(&cpui::Shortcut::command('f'));
        if find {
            self.find = Some(String::new());
        }
        if let Some(search) = &mut self.find {
            ui.overlay(cpui::Place::At(4.0, 0.0)).w(110).children(|ui| {
                let input = ui.text_input(search).aria_label("查找字段").response();
                if find {
                    ui.focus(&input);
                }
            });
        }
        let action = self.view.show(
            ui,
            &self.document,
            self.document.revision(),
            0,
            0,
            self.theme.palette(),
            ui.window_size().1 - 20.,
            None,
        );
        if let Some(RichAction::Table {
            index,
            path,
            operation,
        }) = action {
            self.document
                .edit_table(index, &path, operation.clone())
                .unwrap();
            self.action = Some(operation);
            ui.request_repaint();
        } else if matches!(action, Some(RichAction::BeginCaption(_))) {
            self.caption_requested = true;
        } else if let Some(action) = action {
            let caret = match action {
                RichAction::ReplaceSelection { from, to, text }
                | RichAction::WriteText { from, to, text, .. } =>
                    self.document.replace_rich_selection(&from, &to, &text),
                RichAction::PasteSelection { from, to, nodes, .. } =>
                    self.document.replace_rich_selection_with_nodes(&from, &to, &nodes),
                _ => return,
            }.unwrap();
            self.view
                .restore_selection(self.document.revision(), (caret.clone(), caret));
            ui.request_repaint();
        }
    }
}

fn controls(context: &Context, label: &str) -> Vec<Rect> {
    let mut matches: Vec<_> = context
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
        .collect();
    matches.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    matches
}

fn center(rect: Rect) -> (f32, f32) {
    (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0)
}

fn click(context: &mut Context, target: &mut Offscreen, pane: &mut Pane, rect: Rect) {
    context.input.pointer = Some(center(rect));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(target, pane);
    context.input.down = false;
    context.input.released = true;
    context.frame(target, pane);
    for _ in 0..3 {
        context.frame(target, pane);
    }
}

fn start_drag(
    context: &mut Context,
    target: &mut Offscreen,
    pane: &mut Pane,
    from: Rect,
    to: (f32, f32),
) {
    context.input.pointer = Some(center(from));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(target, pane);
    context.input.pointer = Some(to);
    context.frame(target, pane);
    assert!(
        pane.action.is_none(),
        "drag should only edit the document on release"
    );
}

fn release_drag(context: &mut Context, target: &mut Offscreen, pane: &mut Pane) {
    context.input.down = false;
    context.input.released = true;
    context.frame(target, pane);
}

fn point_in_cell(context: &Context, row: usize, column: usize) -> (f32, f32) {
    let rows = controls(context, "拖动调整行高");
    let mut columns = controls(context, "拖动调整列宽");
    columns.sort_by(|a, b| a.x.total_cmp(&b.x));
    let x = if column == 0 {
        rows[row].x
    } else {
        columns[column - 1].x + columns[column - 1].w * 0.5
    };
    (x + 15.0, rows[row].y - 15.0)
}

fn rail(
    context: &mut Context,
    target: &mut Offscreen,
    pane: &mut Pane,
    row: usize,
    col: usize,
    label: &str,
) -> Rect {
    context.input.pointer = Some(point_in_cell(context, row, col));
    for _ in 0..3 {
        context.frame(target, pane);
    }
    let handles = controls(context, label);
    assert_eq!(handles.len(), 1, "one floating handle per axis");
    handles[0]
}

fn harness(theme: ThemeName, width: f32, format: Format) -> (Context, Offscreen, Pane) {
    sized_harness(theme, width, 360., format)
}

fn sized_harness(theme: ThemeName, width: f32, height: f32, format: Format) -> (Context, Offscreen, Pane) {
    let disk = Document::empty(format).serialize_source(SOURCE).unwrap();
    let mut pane = Pane {
        view: RichView::new(),
        document: Document::open(format, &disk),
        theme,
        action: None,
        caption_requested: false,
        find: None,
    };
    let mut context = Context::new(theme.theme());
    let mut target = Offscreen::new(width, height, 1.0).unwrap();
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    (context, target, pane)
}

#[test]
fn academic_table_edits_a_highlighted_cell_and_reopens_with_spans() {
    let sample = include_str!("../../../../../src/features/welcome/showcase.nb");
    let style = sample
        .lines()
        .find(|line| line.contains("three-line-fill"))
        .unwrap();
    let mut table = sample
        .lines()
        .skip_while(|line| !line.starts_with("@block {\"type\":\"table\""));
    let root = table.next().unwrap();
    let rows = table.take_while(|line| line.starts_with("@child "));
    let disk = ["#!noteboard 1", style, root]
        .into_iter()
        .chain(rows)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let theme = ThemeName::ChenGuang;
    let mut context = Context::new(theme.theme());
    let mut target = Offscreen::new(900.0, 560.0, 1.0).unwrap();
    let mut pane = Pane {
        view: RichView::new(),
        document: Document::open(Format::NoteBoard, &disk),
        theme,
        action: None,
        caption_requested: false,
        find: None,
    };
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    let start = pane.document.source().find("**39**").unwrap() + 2;
    let from = pane.document.semantic_anchor_at(start).unwrap();
    let to = pane.document.semantic_anchor_at(start + 2).unwrap();
    assert_eq!(from.path, [4, 10, 0, 0]);
    pane.view
        .restore_selection(pane.document.revision(), (from, to));
    for _ in 0..3 {
        context.frame(&mut target, &mut pane);
    }
    context.input.text.push_str("41");
    context.frame(&mut target, &mut pane);
    assert!(pane.document.source().contains("**41**"));

    let saved = pane.document.try_serialize().unwrap();
    let reopened = Document::open(Format::NoteBoard, &saved);
    let blocks = reopened.blocks();
    assert_eq!(
        blocks[0].node.as_ref().unwrap()["attrs"]["tableStyle"],
        "three-line-fill"
    );
    let tree = blocks[1].node.as_ref().unwrap();
    assert_eq!(tree["content"][0]["content"][0]["attrs"]["rowspan"], 3);
    assert_eq!(tree["content"][0]["content"][2]["attrs"]["colspan"], 5);
    assert_eq!(tree["content"][4]["content"][10]["attrs"]["background"], "#dceee1");
    assert!(reopened.source().contains("**41**"));
}

#[test]
fn continuous_scroll_passes_table_handles_and_toolbar_but_stops_at_the_menu() {
    let (mut context, mut target, mut pane) =
        harness(ThemeName::ChenGuang, 770.0, Format::Markdown);
    let source = format!("{SOURCE}{}", "\n\n正文".repeat(40));
    pane.document.set_source(&source).unwrap();
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    for label in ["选择整行", "选择整列"] {
        let handle = rail(&mut context, &mut target, &mut pane, 1, 0, label);
        let (x, y) = center(handle);
        context.input.pointer = Some((x, y));
        context.frame(&mut target, &mut pane);
        assert!(controls(&context, label).iter().any(|r| r.contains(x, y)));
        for delta in [4., 7., -5.] {
            let before = pane.view.scroll.offset;
            context.input.scroll = delta;
            context.frame(&mut target, &mut pane);
            assert!((pane.view.scroll.offset - before - delta).abs() < 0.5, "{label}");
        }
    }
    let row = rail(&mut context, &mut target, &mut pane, 1, 0, "选择整行");
    click(&mut context, &mut target, &mut pane, row);
    context.input.pointer = Some(center(controls(&context, "表格样式")[0]));
    let before = pane.view.scroll.offset;
    context.input.scroll = 12.;
    context.frame(&mut target, &mut pane);
    assert!(pane.view.scroll.offset > before + 10.);
    let style = controls(&context, "表格样式")[0];
    click(&mut context, &mut target, &mut pane, style);
    context.input.pointer = Some(center(controls(&context, "三线表")[0]));
    let before = pane.view.scroll.offset;
    context.input.scroll = 60.;
    context.frame(&mut target, &mut pane);
    assert_eq!(pane.view.scroll.offset, before);
    assert!(pane.action.is_none());
}

#[test]
fn bottom_column_handle_and_caption_button_take_separate_clicks() {
    let (mut cx, mut target, mut pane) = harness(ThemeName::ChenGuang, 740., Format::Markdown);
    let handle = rail(&mut cx, &mut target, &mut pane, 1, 0, "选择整列");
    let caption = controls(&cx, "添加表注")[0];
    assert!(handle.bottom() <= caption.y);
    // Hit the upper part of the button, within the column-selection margin.
    click(&mut cx, &mut target, &mut pane, Rect::new(caption.x, caption.y, 20., 10.));
    assert!(pane.caption_requested);
    assert!(controls(&cx, "删除选中列").is_empty());
    let handle = rail(&mut cx, &mut target, &mut pane, 1, 0, "选择整列");
    click(&mut cx, &mut target, &mut pane, handle);
    assert!(!controls(&cx, "删除选中列").is_empty());
}

#[test]
fn table_clipboard_shortcuts_follow_keyboard_focus_into_another_input() {
    let (mut context, mut target, mut pane) =
        harness(ThemeName::ChenGuang, 770.0, Format::Markdown);
    let row = rail(&mut context, &mut target, &mut pane, 1, 0, "选择整行");
    click(&mut context, &mut target, &mut pane, row);
    let focus_label = |context: &Context| {
        let tree = context.accessibility();
        tree.nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, n)| n.label())
            .unwrap_or("")
            .to_owned()
    };
    assert_eq!(focus_label(&context), "表格选区");
    context.input.shortcuts.push(cpui::Shortcut::command('f'));
    context.frame(&mut target, &mut pane);
    context.frame(&mut target, &mut pane);
    assert_eq!(focus_label(&context), "查找字段");
    super::super::selection::clipboard::FORBID_HOST_CLIPBOARD.with(|flag| {
        flag.set(true);
        context.input.keys.push(cpui::Key::Cut);
        context.frame(&mut target, &mut pane);
        context.input.shortcuts.push(cpui::Shortcut::command('v'));
        context.input.text = "查找词".into();
        context.frame(&mut target, &mut pane);
        flag.set(false);
    });
    assert_eq!(pane.document.source(), SOURCE);
    assert!(pane.action.is_none());
    assert_eq!(pane.find.as_deref(), Some("查找词"));
}

#[test]
fn table_controls_select_rows_and_apply_document_style_in_a_narrow_pane() {
    for (theme, format) in [
        (ThemeName::ChenGuang, Format::Markdown),
        (ThemeName::HuPo, Format::NoteBoard),
        (ThemeName::MoYe, Format::Markdown),
    ] {
        let (mut context, mut target, mut pane) = harness(theme, 238.0, format);
        let source = pane.document.source().to_owned();
        let start = pane.document.semantic_anchor_at(0).unwrap();
        let end = pane.document.semantic_anchor_at("正文".len()).unwrap();
        pane.view
            .restore_selection(pane.document.revision(), (start, end));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        // The floating text toolbar covers the row handle in a narrow pane.
        context.input.keys.push(cpui::Key::Escape);
        context.frame(&mut target, &mut pane);
        assert!(pane.view.statistics_selection().is_some());
        let row = rail(&mut context, &mut target, &mut pane, 1, 0, "选择整行");
        click(&mut context, &mut target, &mut pane, row);
        assert!(pane.view.statistics_selection().is_none());
        assert!(!controls(&context, "平均分布列宽").is_empty());
        assert!(!controls(&context, "删除选中行").is_empty());
        let style = controls(&context, "表格样式")[0];
        assert!(style.x >= 0.0 && style.right() <= 238.0 && style.bottom() <= 340.0);
        click(&mut context, &mut target, &mut pane, style);
        let preset = *controls(&context, "三线表")
            .first()
            .unwrap_or_else(|| panic!("table preset popup opens in {theme:?} for {format:?}"));
        click(&mut context, &mut target, &mut pane, preset);
        assert_eq!(
            pane.action,
            Some(TableEdit::SetDocumentStyle(TableStyle::ThreeLine))
        );
        assert!(
            pane.document
                .source()
                .contains("\"tableStyle\":\"three-line\"")
        );
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), source);
    }
}

#[test]
fn column_handle_and_cell_drag_dispatch_the_correct_delete_scope() {
    let (mut context, mut target, mut pane) = harness(ThemeName::MoYe, 430.0, Format::Markdown);
    let column = rail(&mut context, &mut target, &mut pane, 0, 1, "选择整列");
    click(&mut context, &mut target, &mut pane, column);
    assert!(!controls(&context, "平均分布行高").is_empty());
    let delete = controls(&context, "删除选中列")[0];
    click(&mut context, &mut target, &mut pane, delete);
    assert_eq!(pane.action, Some(TableEdit::DeleteColumns(1..2)));
    assert!(pane.document.undo());
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    let (x, y) = point_in_cell(&context, 1, 0);
    let (other, _) = point_in_cell(&context, 1, 1);
    context.input.pointer = Some((x - 9.0, y));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut target, &mut pane);
    context.input.pointer = Some((other, y));
    context.frame(&mut target, &mut pane);
    context.input.down = false;
    context.input.released = true;
    context.frame(&mut target, &mut pane);
    for _ in 0..3 {
        context.frame(&mut target, &mut pane);
    }
    let clear = controls(&context, "清空选中单元格")[0];
    click(&mut context, &mut target, &mut pane, clear);
    assert_eq!(
        pane.action,
        Some(TableEdit::Clear(TableArea {
            rows: 1..2,
            columns: 0..2
        }))
    );
    assert!(pane.document.undo());
    assert_eq!(pane.document.source(), SOURCE);
}

#[test]
fn axis_selection_highlights_and_formats_only_complete_cells() {
    let source = concat!(
        "样点\n\n模拟观测\n\n记录如下\n\n",
        "| 河段 | 晨间 | |\n",
        "| --- | --- | --- |\n",
        "| 湿地 | 19.2 | 107 |\n",
        "| | 12.6 | 32 |\n",
        "| 高地 | 18.0 | 22 |",
    );
    for column in [true, false] {
        let (mut context, mut target, mut pane) =
            sized_harness(ThemeName::ChenGuang, 900., 568., Format::Markdown);
        pane.document.set_source(source).unwrap();
        for (rows, columns) in [(0..1, 1..3), (1..3, 0..1)] {
            pane.document
                .edit_table(3, &[], TableEdit::Merge { rows, columns })
                .unwrap();
        }
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }
        let (handle, area, delete_label, deletion) = if column {
            (
                rail(&mut context, &mut target, &mut pane, 3, 2, "选择整列"),
                TableArea { rows: 0..4, columns: 2..3 },
                "删除选中列",
                TableEdit::DeleteColumns(2..3),
            )
        } else {
            (
                rail(&mut context, &mut target, &mut pane, 2, 0, "选择整行"),
                TableArea { rows: 2..3, columns: 0..3 },
                "删除选中行",
                TableEdit::DeleteRows(2..3),
            )
        };
        let (partly_selected_merge, fully_selected_cell) = if column {
            (point_in_cell(&context, 0, 2), point_in_cell(&context, 3, 2))
        } else {
            (point_in_cell(&context, 2, 0), point_in_cell(&context, 2, 1))
        };
        let pixel = |target: &Offscreen, (x, y): (f32, f32)| {
            let frame = target.snapshot();
            frame.pixels[y as usize * frame.width as usize + x as usize]
        };
        let before_merge = pixel(&target, partly_selected_merge);
        let before_cell = pixel(&target, fully_selected_cell);

        click(&mut context, &mut target, &mut pane, handle);
        assert_eq!(before_merge, pixel(&target, partly_selected_merge));
        assert_ne!(before_cell, pixel(&target, fully_selected_cell));
        let bold = controls(&context, "粗体")[0];
        click(&mut context, &mut target, &mut pane, bold);
        assert!(matches!(pane.action.as_ref(), Some(TableEdit::FormatCells {
            area: edited, format: RichFormat::Mark(_),
        }) if *edited == area));
        assert!(pane.document.source().contains(if column { "**107**" } else { "**12.6**" }));
        assert!(!pane.document.source().contains("**晨间**"));
        assert!(!pane.document.source().contains("**湿地**"));

        let delete = controls(&context, delete_label)[0];
        click(&mut context, &mut target, &mut pane, delete);
        assert_eq!(pane.action, Some(deletion));
        assert!(pane.document.source().contains("晨间"));
        assert!(pane.document.source().contains("湿地"));
        assert!(pane.document.source().contains("19.2"));
        assert!(!pane.document.source().contains(if column { "107" } else { "12.6" }));
    }
}

#[test]
fn narrow_manually_sized_tables_keep_short_text_on_one_line_and_scroll() {
    let source = "| 水温 | 合计 | 溶氧 | 列甲 | 列乙 |\n| --- | --- | --- | --- | --- |\n| 19.2 | **107** | 8.1 | 17 | 33 |";
    let (mut context, _, mut pane) = harness(ThemeName::ChenGuang, 230.0, Format::Markdown);
    pane.document.set_source(source).unwrap();
    pane.document.edit_table(0, &[], TableEdit::ResizeColumns(vec![37; 5])).unwrap();
    let mut settings = noteboard_settings::Settings::default();
    settings.typography.content_font_size = 28;
    pane.view.presentation = super::super::presentation::Presentation::new(&settings);
    let mut fonts = cpui::FontSet::default();
    fonts.add(cpui::FontStack::proportional(vec![
        cpui::FontSpec::Name("Segoe Print".into()),
        cpui::FontSpec::Name("KaiTi".into()),
    ]));
    context.set_fonts(fonts);
    let mut target = Offscreen::new(230.0, 360.0, 1.0).unwrap();
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    let start_of = |text: &str| pane.document.source().find(text).unwrap();
    for text in ["水温", "合计", "19.2", "107"] {
        let start = start_of(text);
        let end = start + text.len();
        let rect = |at| {
            pane.view.editor.caret_rect(&pane.document.semantic_anchor_at(at).unwrap()).unwrap()
        };
        assert_eq!(rect(start).y, rect(end).y, "{text}");
    }
    let observed = pane.document.semantic_anchor_at(start_of("19.2") + 1).unwrap();
    let before = pane.view.editor.caret_rect(&observed).unwrap();
    context.input.pointer = Some((before.x, before.y + before.h * 0.5));
    context.input.scroll_x = 44.0;
    context.frame(&mut target, &mut pane);
    context.frame(&mut target, &mut pane);
    let after = pane.view.editor.caret_rect(&observed).unwrap();
    assert!(after.x < before.x - 20.0, "{before:?} -> {after:?}");
}

#[test]
fn dragging_a_column_rail_reorders_without_resizing_or_losing_content() {
    let (mut context, mut target, mut pane) = harness(ThemeName::HuPo, 740.0, Format::Markdown);
    let handle = rail(&mut context, &mut target, &mut pane, 0, 0, "选择整列");
    let right = controls(&context, "拖动调整列宽")
        .into_iter()
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    start_drag(
        &mut context,
        &mut target,
        &mut pane,
        handle,
        (right.x - 8.0, center(handle).1),
    );
    release_drag(&mut context, &mut target, &mut pane);
    assert_eq!(
        pane.action,
        Some(TableEdit::MoveColumns {
            columns: 0..1,
            boundary: 2
        })
    );
    assert!(pane.document.source().contains("| 第二列 | 第一列 |"));
    assert!(pane.document.undo());
    assert_eq!(pane.document.source(), SOURCE);
}

#[test]
fn dragged_axis_selection_remains_available_for_moving_the_range() {
    let source = concat!(
        "样点\n\n模拟观测\n\n记录如下\n\n",
        "| 观测 | | | | | 备注 | 批次 |\n",
        "| --- | --- | --- | --- | --- | --- | --- |\n",
        "| 读数 | | 估值 | | | 标记 | 标签 |\n",
        "| a1 | a2 | a3 | a4 | a5 | a6 | a7 |\n",
        "| b1 | b2 | b3 | b4 | b5 | b6 | b7 |\n",
        "| c1 | c2 | c3 | c4 | c5 | c6 | c7 |",
    );
    for column in [true, false] {
        let (mut context, mut target, mut pane) =
            sized_harness(ThemeName::ChenGuang, 900., 568., Format::Markdown);
        pane.document.set_source(source).unwrap();
        for (rows, columns) in [(0..1, 0..5), (1..2, 0..2), (1..2, 2..5)] {
            pane.document
                .edit_table(3, &[], TableEdit::Merge { rows, columns })
                .unwrap();
        }
        let original = pane.document.source().to_owned();
        for _ in 0..4 {
            context.frame(&mut target, &mut pane);
        }

        let (label, first, second) = if column {
            ("选择整列", (0, 0), (0, 1))
        } else {
            ("选择整行", (2, 0), (3, 0))
        };
        let second = rail(
            &mut context,
            &mut target,
            &mut pane,
            second.0,
            second.1,
            label,
        );
        let first = rail(
            &mut context,
            &mut target,
            &mut pane,
            first.0,
            first.1,
            label,
        );
        context.input.shift = true;
        start_drag(&mut context, &mut target, &mut pane, first, center(second));
        release_drag(&mut context, &mut target, &mut pane);
        context.input.shift = false;
        assert_eq!(pane.document.source(), original);

        context.input.pointer = Some((5.0, 5.0));
        for _ in 0..3 {
            context.frame(&mut target, &mut pane);
        }
        let covers_selection = |handle: &Rect| {
            let ((first_x, first_y), (second_x, second_y)) = (center(first), center(second));
            if column {
                handle.x < first_x && handle.right() > second_x
            } else {
                handle.y < first_y && handle.bottom() > second_y
            }
        };
        let handles = controls(&context, label);
        let combined = *handles
            .iter()
            .find(|handle| covers_selection(handle))
            .unwrap_or_else(|| {
                panic!("the selected range retains a combined {label} handle: {handles:?}")
            });
        let to = if column {
            let toolbar = controls(&context, "粗体")[0];
            assert!(toolbar.bottom() <= combined.y);
            snapshot(&target, "table-axis-selection.png");
            let mut boundaries = controls(&context, "拖动调整列宽");
            boundaries.sort_by(|a, b| a.x.total_cmp(&b.x));
            (center(boundaries[4]).0 - 9.0, center(combined).1)
        } else {
            let last = controls(&context, "拖动调整行高")[4];
            (center(combined).0, last.y - 6.0)
        };
        start_drag(&mut context, &mut target, &mut pane, combined, to);
        if column {
            snapshot(&target, "table-axis-drag.png");
        }
        release_drag(&mut context, &mut target, &mut pane);

        let (operation, expected): (_, &[&str]) = if column {
            (
                TableEdit::MoveColumns {
                    columns: 0..2,
                    boundary: 5,
                },
                &["a3", "a4", "a5", "a1", "a2"],
            )
        } else {
            (
                TableEdit::MoveRows {
                    rows: 2..4,
                    boundary: 5,
                },
                &["c1", "a1", "b1"],
            )
        };
        assert_eq!(pane.action, Some(operation));
        let blocks = pane.document.blocks();
        let rows = blocks[3].node.as_ref().unwrap()["content"]
            .as_array()
            .unwrap();
        let cells: Vec<_> = if column {
            rows[2]["content"].as_array().unwrap()[..5].iter().collect()
        } else {
            rows[2..].iter().map(|row| &row["content"][0]).collect()
        };
        let values: Vec<_> = cells
            .into_iter()
            .map(|cell| cell["content"][0]["content"][0]["text"].as_str().unwrap())
            .collect();
        assert_eq!(values.as_slice(), expected);
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), original);
    }
}

#[test]
fn dragging_a_row_boundary_changes_only_that_row_in_one_undo_step() {
    for format in [Format::Markdown, Format::NoteBoard] {
        let (mut context, mut target, mut pane) = harness(ThemeName::HuPo, 600.0, format);
        let source = pane.document.source().to_owned();
        let guide = controls(&context, "拖动调整行高")[0];
        let x = guide.x + guide.w * 0.25;
        let y = guide.y + guide.h * 0.5;
        context.input.pointer = Some((x, y));
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.document.source(), source);
        context.input.pointer = Some((x, y + 31.0));
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.document.source(), source);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut pane);
        let Some(TableEdit::ResizeRows { rows, height }) = &pane.action else {
            panic!("row boundary dispatches a resize for {format:?}");
        };
        assert_eq!(rows, &(0..1));
        let blocks = pane.document.blocks();
        let table = blocks[1].node.as_ref().unwrap();
        assert_eq!(table["content"][0]["attrs"]["height"], *height);
        assert!(table["content"][1]["attrs"]["height"].is_null());
        assert!(pane.document.undo());
        assert_eq!(pane.document.source(), source);
    }
}

#[test]
fn table_text_buttons_follow_the_released_order_and_clear_from_their_own_menu() {
    let (mut context, mut target, mut pane) =
        harness(ThemeName::ChenGuang, 770.0, Format::Markdown);
    let row = rail(&mut context, &mut target, &mut pane, 1, 0, "选择整行");
    click(&mut context, &mut target, &mut pane, row);
    let labels = [
        "粗体",
        "斜体",
        "下划线",
        "删除线",
        "行内代码",
        "应用文字颜色与高亮",
        "选择文字颜色与高亮",
        "清除文字样式",
        "清除与还原选项",
        "单元格对齐",
        "表格底色",
        "平均分布列宽",
        "合并选中单元格",
        "插入行列",
        "表格样式",
        "删除选中行",
    ];
    let positions: Vec<_> = labels
        .into_iter()
        .map(|label| controls(&context, label)[0])
        .collect();
    assert!(
        positions
            .windows(2)
            .all(|pair| pair[0].right() <= pair[1].x + 0.5)
    );
    let apply = positions[5];
    click(&mut context, &mut target, &mut pane, apply);
    assert!(matches!(
        pane.action,
        Some(TableEdit::FormatCells {
            format: RichFormat::TextStyle {
                color: None,
                highlight: Some(0xfef08a)
            },
            ..
        })
    ));
    assert!(pane.document.source().contains("==第一格=="));

    let clear_menu = controls(&context, "清除与还原选项")[0];
    click(&mut context, &mut target, &mut pane, clear_menu);
    assert!(!controls(&context, "还原为正文").is_empty());
    let clear = controls(&context, "清除文字样式")
        .into_iter()
        .max_by(|a, b| a.w.total_cmp(&b.w))
        .unwrap();
    click(&mut context, &mut target, &mut pane, clear);
    assert!(matches!(
        pane.action,
        Some(TableEdit::FormatCells {
            format: RichFormat::ClearText,
            ..
        })
    ));
    assert!(!pane.document.source().contains("==第一格=="));
}
