use super::super::{RichAction, RichView};
use crate::palette::ThemeName;
use cpui::{App, Context, Offscreen, Rect, Ui};
use noteboard_document::{Document, Format, RichFormat, TableArea, TableEdit};

const SOURCE: &str = "正文\n\n| 第一列 | 第二列 |\n| --- | --- |\n| 第一格 | 第二格 |";

struct Pane {
    view: RichView,
    document: Document,
    theme: ThemeName,
    action: Option<TableEdit>,
}

impl App for Pane {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(RichAction::Table {
            index,
            path,
            operation,
        }) = self.view.show(
            ui,
            &self.document,
            self.document.revision(),
            0,
            0,
            self.theme.palette(),
            340.0,
            None,
        ) {
            self.document
                .edit_table(index, &path, operation.clone())
                .unwrap();
            self.action = Some(operation);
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

fn click(context: &mut Context, target: &mut Offscreen, pane: &mut Pane, rect: Rect) {
    context.input.pointer = Some((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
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

fn harness(theme: ThemeName, width: f32, format: Format) -> (Context, Offscreen, Pane) {
    let disk = Document::empty(format).serialize_source(SOURCE).unwrap();
    let mut pane = Pane {
        view: RichView::new(),
        document: Document::open(format, &disk),
        theme,
        action: None,
    };
    let mut context = Context::new(theme.theme());
    let mut target = Offscreen::new(width, 360.0, 1.0).unwrap();
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    (context, target, pane)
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
        assert!(pane.view.statistics_selection().is_some());
        let rows = controls(&context, "选择行");
        assert_eq!(rows.len(), 2);
        click(&mut context, &mut target, &mut pane, rows[1]);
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
            Some(TableEdit::SetDocumentStyle { three_line: true })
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
    let columns = controls(&context, "选择列");
    assert_eq!(columns.len(), 2);
    click(&mut context, &mut target, &mut pane, columns[1]);
    assert!(!controls(&context, "平均分布行高").is_empty());
    let delete = controls(&context, "删除选中列")[0];
    click(&mut context, &mut target, &mut pane, delete);
    assert_eq!(pane.action, Some(TableEdit::DeleteColumns(1..2)));
    assert!(pane.document.undo());
    for _ in 0..4 {
        context.frame(&mut target, &mut pane);
    }
    let row = controls(&context, "选择行")[1];
    let column = controls(&context, "选择列")[1];
    let y = row.y + row.h * 0.5;
    context.input.pointer = Some((row.right() + 4.0, y));
    context.input.pressed = true;
    context.input.down = true;
    context.frame(&mut target, &mut pane);
    context.input.pointer = Some((column.x + column.w * 0.5, y));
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
    let row = controls(&context, "选择行")[1];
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
    assert!(pane.document.source().contains("#fef08a"));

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
    assert!(!pane.document.source().contains("#fef08a"));
}
