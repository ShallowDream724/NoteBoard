use super::{
    Layout, RichAction, Selection, full_area, intersects, persisted_width, row_min_height,
};
use crate::Palette;
use cpui::{Align, Color, Font, IconName, Place, Rect, Response, Ui};
use noteboard_document::{
    RichFormat, TableArea, TableEdit, TableVerticalAlignment, TextAlignment, TextMark,
};
use serde_json::Value;

#[path = "table_icons.rs"]
mod icons;
use icons::Glyph;

const BUTTON: f32 = 32.0;
const BUTTON_GAP: f32 = 2.0;
const BORDER_PADDING: f32 = 12.0;
const MENU: f32 = 40.0;
const DIVIDER: f32 = 9.0;
const MARKS: [(TextMark, Glyph, &str); 5] = [
    (TextMark::Bold, Glyph::Bold, "粗体"),
    (TextMark::Italic, Glyph::Italic, "斜体"),
    (TextMark::Underline, Glyph::Underline, "下划线"),
    (TextMark::Strike, Glyph::Strikethrough, "删除线"),
    (TextMark::Code, Glyph::Code, "行内代码"),
];
const TEXT_GROUP: f32 = 5.0 * BUTTON + 47.0 + 46.0 + DIVIDER + 7.0 * BUTTON_GAP;
const STYLE_GROUP: f32 = 2.0 * MENU + BUTTON_GAP;
const FILLS: [(&str, Option<u32>); 16] = [
    ("透明", None),
    ("浅灰", Some(0xf1f5f9)),
    ("浅红", Some(0xfecaca)),
    ("浅橙", Some(0xfed7aa)),
    ("浅黄", Some(0xfef08a)),
    ("浅绿", Some(0xbbf7d0)),
    ("浅蓝", Some(0xbfdbfe)),
    ("浅紫", Some(0xe9d5ff)),
    ("灰色", Some(0xcbd5e1)),
    ("深灰", Some(0x94a3b8)),
    ("红色", Some(0xf87171)),
    ("橙色", Some(0xfb923c)),
    ("黄色", Some(0xfacc15)),
    ("绿色", Some(0x4ade80)),
    ("蓝色", Some(0x93c5fd)),
    ("紫色", Some(0xc4b5fd)),
];

pub(super) struct Target<'a> {
    pub area: TableArea,
    pub kind: Selection,
    pub dimensions: (usize, usize),
    pub rows: &'a [Value],
    pub layout: &'a Layout,
    pub widths: &'a [f32],
    pub row_geometry: &'a [(usize, Rect)],
    pub font_size: f32,
    pub three_line: bool,
}

#[derive(Default)]
pub(super) struct Result {
    pub operation: Option<TableEdit>,
    pub popup: bool,
    pub rect: Rect,
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    palette: Palette,
    frame: Rect,
    anchor: Rect,
    grid: Rect,
    target: Target<'_>,
) -> Result {
    let anchor = anchor.intersect(frame);
    if anchor.h < 1.0 || anchor.w < 1.0 || frame.w < BUTTON + BORDER_PADDING + 16.0 {
        return Result::default();
    }
    let mut result = Result::default();
    let explicit = target.kind != Selection::Caret;
    let can_row_header = target.area.rows == (0..1) && target.layout.row_boundaries[1];
    let can_column_header = target.area.columns == (0..1) && target.layout.column_boundaries[1];
    let (merge, split) = target.span_controls();
    let distribute_columns =
        matches!(target.kind, Selection::Row | Selection::Table) && target.area.columns.len() > 1;
    let distribute_rows =
        matches!(target.kind, Selection::Column | Selection::Table) && target.area.rows.len() > 1;
    let layout_buttons = [distribute_columns, distribute_rows, merge, split]
        .into_iter()
        .filter(|&shown| shown)
        .count() as f32;
    let headers = usize::from(can_row_header) + usize::from(can_column_header);
    let layout_group = if layout_buttons > 0.0 {
        DIVIDER + layout_buttons * (BUTTON + BUTTON_GAP)
    } else {
        0.0
    };
    let structure_group = 2.0 * DIVIDER
        + 2.0 * MENU
        + (headers + 1) as f32 * BUTTON
        + (headers + 4) as f32 * BUTTON_GAP;
    let group_widths = [
        if explicit { TEXT_GROUP } else { 0.0 },
        STYLE_GROUP,
        layout_group,
        structure_group,
    ];
    let limit = frame.w - BORDER_PADDING - 16.0;
    let (content_width, content_height) = wrapped_groups(group_widths, limit);
    let width = content_width + BORDER_PADDING;
    let height = content_height + 10.0;
    let left =
        (anchor.x + anchor.w * 0.5 - width * 0.5).clamp(frame.x + 8.0, frame.right() - width - 8.0);
    let outer = grid.y - super::RAIL - height - 12.0;
    let above = anchor.y - height - 6.0;
    let below = anchor.bottom() + 6.0;
    let top = if anchor.y - grid.y < height * 2.0 && outer >= frame.y + 6.0 {
        outer
    } else if above >= frame.y + 6.0 {
        above
    } else {
        below.clamp(
            frame.y + 6.0,
            (frame.bottom() - height - 6.0).max(frame.y + 6.0),
        )
    };
    let (_, response) = ui.key("table-tools", |ui| {
        ui.overlay(Place::At(left, top))
            .w(width)
            .px(5)
            .py(4)
            .bg(palette.bar)
            .border(1, palette.border)
            .rounded(8)
            .shadow_md()
            .children_with_response(|ui| {
                ui.row()
                    .w_fill()
                    .items_center()
                    .flex_wrap()
                    .gap(BUTTON_GAP)
                    .children(|ui| {
                        if explicit {
                            group(ui, TEXT_GROUP, limit, |ui| {
                                text_controls(ui, palette, &target, &mut result);
                            });
                        }
                        group(ui, STYLE_GROUP, limit, |ui| {
                            alignment(ui, palette, &target, &mut result);
                            fill(ui, palette, &target, &mut result);
                        });
                        if layout_group > 0.0 {
                            group(ui, layout_group, limit, |ui| {
                                divider(ui, palette);
                                if distribute_columns
                                    && tool(
                                        ui,
                                        palette,
                                        Glyph::Columns3,
                                        "平均分布列宽",
                                        false,
                                        false,
                                    )
                                    .clicked()
                                {
                                    let mut widths: Vec<_> = target
                                        .widths
                                        .iter()
                                        .copied()
                                        .map(persisted_width)
                                        .collect();
                                    let selected = &mut widths[target.area.columns.clone()];
                                    let width =
                                        (selected.iter().copied().map(f32::from).sum::<f32>()
                                            / selected.len() as f32)
                                            .round() as u16;
                                    selected.fill(width);
                                    result.operation = Some(TableEdit::ResizeColumns(widths));
                                }
                                if distribute_rows
                                    && tool(ui, palette, Glyph::Rows3, "平均分布行高", false, false)
                                        .clicked()
                                {
                                    let height = target.average_rows();
                                    result.operation = Some(TableEdit::ResizeRows {
                                        rows: target.area.rows.clone(),
                                        height,
                                    });
                                }
                                if merge
                                    && tool(
                                        ui,
                                        palette,
                                        Glyph::Merge,
                                        "合并选中单元格",
                                        false,
                                        false,
                                    )
                                    .clicked()
                                {
                                    result.operation = Some(TableEdit::Merge {
                                        rows: target.area.rows.clone(),
                                        columns: target.area.columns.clone(),
                                    });
                                }
                                if split
                                    && tool(
                                        ui,
                                        palette,
                                        Glyph::Split,
                                        "拆分合并单元格",
                                        false,
                                        false,
                                    )
                                    .clicked()
                                {
                                    result.operation = Some(TableEdit::Split {
                                        row: target.area.rows.start,
                                        column: target.area.columns.start,
                                    });
                                }
                            });
                        }
                        group(ui, structure_group, limit, |ui| {
                            divider(ui, palette);
                            if can_row_header {
                                header(
                                    ui,
                                    palette,
                                    target.rows[0]["content"].as_array().is_some_and(|cells| {
                                        cells.iter().all(|cell| cell["type"] == "tableHeader")
                                    }),
                                    false,
                                    &mut result,
                                );
                            }
                            if can_column_header {
                                header(
                                    ui,
                                    palette,
                                    target.layout.first_column_header,
                                    true,
                                    &mut result,
                                );
                            }
                            insert(ui, palette, &target.area, &mut result);
                            appearance(ui, palette, &target, &mut result);
                            divider(ui, palette);
                            let (label, operation) = target.delete();
                            if tool(ui, palette, Glyph::Trash2, label, false, false).clicked() {
                                result.operation = Some(operation);
                            }
                        });
                    });
            })
    });
    result.rect = response.rect();
    result
}

impl Target<'_> {
    fn cells(&self) -> impl Iterator<Item = &Value> {
        self.layout
            .rows
            .iter()
            .flat_map(|(row, cells)| cells.iter().filter(move |cell| cell.row == *row))
            .filter(|cell| intersects(&cell.area(), &self.area))
            .map(|cell| &super::children(&self.rows[cell.row])[cell.index])
    }
    fn average_rows(&self) -> u16 {
        let sum: f32 = self
            .area
            .rows
            .clone()
            .map(|index| {
                let row = &self.rows[index];
                if !row["attrs"]["height"].is_number()
                    && let Ok(i) = self.row_geometry.binary_search_by_key(&index, |&(i, _)| i)
                    && self.row_geometry[i].1.h > 1.0
                {
                    return self.row_geometry[i].1.h;
                }
                row_min_height(row, self.font_size)
            })
            .sum();
        (sum / self.area.rows.len() as f32)
            .round()
            .clamp(24.0, 10000.0) as u16
    }

    fn delete(&self) -> (&'static str, TableEdit) {
        match self.kind {
            Selection::Table => ("删除整个表格", TableEdit::DeleteTable),
            Selection::Row if self.area.rows.len() == self.dimensions.0 => {
                ("删除整个表格", TableEdit::DeleteTable)
            }
            Selection::Column if self.area.columns.len() == self.dimensions.1 => {
                ("删除整个表格", TableEdit::DeleteTable)
            }
            Selection::Row => ("删除选中行", TableEdit::DeleteRows(self.area.rows.clone())),
            Selection::Column => (
                "删除选中列",
                TableEdit::DeleteColumns(self.area.columns.clone()),
            ),
            Selection::Caret | Selection::Cells => {
                ("清空选中单元格", TableEdit::Clear(self.area.clone()))
            }
        }
    }

    fn span_controls(&self) -> (bool, bool) {
        let mut matches = self
            .layout
            .rows
            .iter()
            .flat_map(|(row, cells)| {
                cells
                    .iter()
                    .filter(move |cell| cell.row == *row)
                    .map(super::Placed::area)
            })
            .filter(|cell| intersects(cell, &self.area));
        let Some(first) = matches.next() else {
            return (false, false);
        };
        if first == self.area {
            return (false, first.rows.len() > 1 || first.columns.len() > 1);
        }
        let inside = |cell: TableArea| {
            self.area.rows.start <= cell.rows.start
                && cell.rows.end <= self.area.rows.end
                && self.area.columns.start <= cell.columns.start
                && cell.columns.end <= self.area.columns.end
        };
        (
            self.kind != Selection::Caret && inside(first) && matches.all(inside),
            false,
        )
    }
}

fn text_controls(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let apply = |format| {
        Some(TableEdit::FormatCells {
            area: target.area.clone(),
            format,
        })
    };
    for (mark, icon, label) in MARKS {
        let active = target.cells().any(|cell| has_mark(cell, mark.name()))
            && target
                .cells()
                .all(|cell| all_text_marked(cell, mark.name()));
        if tool(ui, palette, icon, label, active, false).clicked() {
            result.operation = apply(RichFormat::Mark(mark));
        }
    }
    let (mut color, mut highlight) = ui.local("table-text-style", || (None, Some(0xfef08a)));
    let fill = highlight.map(Color::hex);
    let ink = color
        .map(Color::hex)
        .or_else(|| fill.map(|color| super::super::containers::readable_ink(color, palette.paper)))
        .unwrap_or(palette.ink);
    ui.row().w(47).items_center().children(|ui| {
        if button(
            ui,
            palette,
            "应用文字颜色与高亮",
            25.0,
            28.0,
            false,
            false,
            false,
            |p, _| {
                if let Some(fill) = fill {
                    p.rounded(Rect::new(3.5, 4.5, 18.0, 19.0), 2.0, fill);
                }
                p.text(Font::ui(17.0), (6.7, 3.5), "A", ink);
            },
        )
        .clicked()
        {
            result.operation = apply(RichFormat::TextStyle { color, highlight });
        }
        let arrow = chevron(ui, palette, "选择文字颜色与高亮", 22.0);
        result.popup |= ui
            .popover(&arrow)
            .w(228)
            .children(|ui| {
                ui.column().p(8).gap(8).children(|ui| {
                    if let Some(value) = text_swatches(ui, palette, "文字颜色", &INKS, true) {
                        color = value;
                        result.operation = apply(RichFormat::TextColor(value));
                        ui.close_popover();
                    }
                    if let Some(value) = text_swatches(ui, palette, "高亮", &FILLS, false) {
                        highlight = value;
                        result.operation = apply(RichFormat::Highlight(value));
                        ui.close_popover();
                    }
                    if ui
                        .button("重置文字颜色与高亮")
                        .small()
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        color = None;
                        highlight = None;
                        result.operation = apply(RichFormat::TextStyle { color, highlight });
                        ui.close_popover();
                    }
                });
            })
            .is_some();
    });
    ui.local_mut(
        "table-text-style",
        || (None, Some(0xfef08a)),
        |pair| *pair = (color, highlight),
    );
    ui.row().w(46).items_center().children(|ui| {
        let reset = Glyph::RemoveFormatting.bitmap(palette.muted);
        if button(
            ui,
            palette,
            "清除文字样式",
            26.0,
            28.0,
            false,
            false,
            false,
            |p, _| {
                p.bitmap(&reset, Rect::new(5.5, 6.5, 15.0, 15.0));
            },
        )
        .clicked()
        {
            result.operation = apply(RichFormat::ClearText);
        }
        let arrow = chevron(ui, palette, "清除与还原选项", 20.0);
        result.popup |= ui
            .dropdown_menu(&arrow)
            .hover_open(true)
            .children(|ui| {
                if ui
                    .menu_item("清除文字样式")
                    .icon(IconName::Eraser)
                    .description("保留链接、列表和内容")
                    .clicked()
                {
                    result.operation = apply(RichFormat::ClearText);
                }
                if ui
                    .menu_item("还原为正文")
                    .icon(IconName::Type)
                    .description("取消标题、列表或引用，保留文字样式")
                    .disabled(!target.cells().any(restorable_cell))
                    .clicked()
                {
                    result.operation = apply(RichFormat::Paragraph);
                }
            })
            .is_some();
    });
    divider(ui, palette);
}

const INKS: [(&str, Option<u32>); 8] = [
    ("默认文字颜色", None),
    ("灰色", Some(0x64748b)),
    ("红色", Some(0xdc2626)),
    ("橙色", Some(0xc2410c)),
    ("金色", Some(0xa16207)),
    ("绿色", Some(0x15803d)),
    ("蓝色", Some(0x2563eb)),
    ("紫色", Some(0x7c3aed)),
];

fn text_swatches(
    ui: &mut Ui<'_>,
    palette: Palette,
    title: &str,
    options: &[(&str, Option<u32>)],
    text_color: bool,
) -> Option<Option<u32>> {
    ui.text(title).text_sm().text_color(palette.muted);
    let mut chosen = None;
    for row in options.chunks(8) {
        ui.row().gap(3).children(|ui| {
            for &(name, color) in row {
                let swatch = color.map(Color::hex);
                if button(
                    ui,
                    palette,
                    name,
                    22.0,
                    22.0,
                    false,
                    false,
                    false,
                    |p, _| {
                        if text_color {
                            p.text(
                                Font::ui(14.0),
                                (6.0, 3.0),
                                "A",
                                swatch.unwrap_or(palette.ink),
                            );
                        } else if let Some(swatch) = swatch {
                            p.rounded(Rect::new(2.0, 2.0, 18.0, 18.0), 4.0, swatch);
                        } else {
                            p.line((4.0, 18.0), (18.0, 4.0), 1.0, palette.muted);
                        }
                    },
                )
                .clicked()
                {
                    chosen = Some(color);
                }
            }
        });
    }
    chosen
}

fn has_mark(node: &Value, mark: &str) -> bool {
    node["marks"]
        .as_array()
        .is_some_and(|marks| marks.iter().any(|value| value["type"] == mark))
        || super::children(node)
            .iter()
            .any(|child| has_mark(child, mark))
}

fn all_text_marked(node: &Value, mark: &str) -> bool {
    if super::kind(node) == "text" {
        return has_mark(node, mark);
    }
    super::children(node)
        .iter()
        .all(|child| all_text_marked(child, mark))
}

fn restorable_cell(node: &Value) -> bool {
    matches!(
        super::kind(node),
        "heading"
            | "blockquote"
            | "githubAlert"
            | "disclosure"
            | "bulletList"
            | "orderedList"
            | "taskList"
    ) || (super::kind(node) != "table" && super::children(node).iter().any(restorable_cell))
}

fn alignment(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let area = &target.area;
    let glyph = match target.cells().next().map(|node| super::attr(node, "align")) {
        Some("center") => Glyph::AlignCenter,
        Some("right") => Glyph::AlignRight,
        _ => Glyph::AlignLeft,
    };
    let trigger = menu_button(ui, palette, glyph, "单元格对齐", false);
    result.popup |= ui
        .dropdown_menu(&trigger)
        .hover_open(true)
        .children(|ui| {
            for (label, icon, alignment) in [
                ("左对齐", IconName::AlignLeft, TextAlignment::Left),
                ("居中对齐", IconName::AlignCenter, TextAlignment::Center),
                ("右对齐", IconName::AlignRight, TextAlignment::Right),
            ] {
                if ui.menu_item(label).icon(icon).clicked() {
                    result.operation = Some(TableEdit::SetAlignment {
                        area: area.clone(),
                        alignment,
                    });
                }
            }
            ui.menu_separator();
            for (label, alignment) in [
                ("顶端对齐", TableVerticalAlignment::Top),
                ("垂直居中", TableVerticalAlignment::Middle),
                ("底端对齐", TableVerticalAlignment::Bottom),
            ] {
                if ui.menu_item(label).clicked() {
                    result.operation = Some(TableEdit::SetVerticalAlignment {
                        area: area.clone(),
                        alignment,
                    });
                }
            }
        })
        .is_some();
}

fn fill(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let trigger = menu_button(
        ui,
        palette,
        Glyph::PaintBucket,
        if target.three_line {
            "三线表不使用底色"
        } else {
            "表格底色"
        },
        target.three_line,
    );
    let mut scope = ui.local("table-fill-scope", || 0);
    result.popup |= ui
        .popover(&trigger)
        .w(212)
        .children(|ui| {
            ui.column().p(8).gap(8).children(|ui| {
                ui.text("表格底色").text_color(palette.ink);
                ui.row().gap(3).children(|ui| {
                    for (i, label) in ["选中格", "整行", "整列"].into_iter().enumerate() {
                        if ui
                            .button(label)
                            .small()
                            .w(58)
                            .ghost()
                            .colors(
                                if scope == i {
                                    palette.active
                                } else {
                                    palette.paper
                                },
                                palette.hover,
                                palette.active,
                                palette.ink,
                                palette.ink,
                            )
                            .clicked()
                        {
                            scope = i;
                            ui.request_repaint();
                        }
                    }
                });
                let mut choose = |ui: &mut Ui<'_>, color| {
                    let mut area = target.area.clone();
                    let full = full_area(target.dimensions);
                    if scope == 1 {
                        area.columns = full.columns;
                    }
                    if scope == 2 {
                        area.rows = full.rows;
                    }
                    result.operation = Some(TableEdit::SetFill { area, color });
                    ui.close_popover();
                };
                ui.column().gap(6).children(|ui| {
                    for row in FILLS.chunks(4) {
                        ui.row().gap(6).children(|ui| {
                            for &(label, value) in row {
                                let swatch = value.map(Color::hex).unwrap_or(palette.paper);
                                if ui
                                    .button(label)
                                    .icon_only()
                                    .small()
                                    .w(38)
                                    .tooltip(label)
                                    .colors(swatch, swatch, swatch, palette.ink, palette.ink)
                                    .clicked()
                                {
                                    choose(ui, value);
                                }
                            }
                        });
                    }
                });
                if ui.button("重置底色").small().outline().w_fill().clicked() {
                    choose(ui, None);
                }
                ui.text("填色保留表头原有样式")
                    .text_sm()
                    .text_color(palette.muted);
            });
        })
        .is_some();
    ui.local_mut("table-fill-scope", || 0, |value| *value = scope);
}

fn header(ui: &mut Ui<'_>, palette: Palette, active: bool, column: bool, result: &mut Result) {
    let (label, icon) = match (column, active) {
        (true, false) => ("首列设为表头", Glyph::HeaderColumn),
        (true, true) => ("取消表头列", Glyph::HeaderColumn),
        (false, false) => ("首行设为表头", Glyph::HeaderRow),
        (false, true) => ("取消表头行", Glyph::HeaderRow),
    };
    if tool(ui, palette, icon, label, active, false).clicked() {
        result.operation = Some(TableEdit::ToggleHeader { column });
    }
}

fn insert(ui: &mut Ui<'_>, palette: Palette, area: &TableArea, result: &mut Result) {
    let trigger = menu_button(ui, palette, Glyph::Plus, "插入行列", false);
    result.popup |= ui
        .dropdown_menu(&trigger)
        .hover_open(true)
        .children(|ui| {
            for (label, operation) in [
                ("在上方插入行", TableEdit::InsertRow(area.rows.start)),
                ("在下方插入行", TableEdit::InsertRow(area.rows.end)),
                ("向左插入列", TableEdit::InsertColumn(area.columns.start)),
                ("向右插入列", TableEdit::InsertColumn(area.columns.end)),
            ] {
                if ui.menu_item(label).clicked() {
                    result.operation = Some(operation);
                }
            }
        })
        .is_some();
}

fn appearance(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let icon = if target.three_line {
        Glyph::ThreeLine
    } else {
        Glyph::Grid3X3
    };
    let trigger = menu_button(ui, palette, icon, "表格样式", false);
    result.popup |= ui
        .dropdown_menu(&trigger)
        .align(Align::End)
        .children(|ui| {
            ui.column().px(9).py(4).children(|ui| {
                ui.text("全文表格样式").text_sm().text_color(palette.faint);
            });
            style_menu(ui, target.three_line, &mut result.operation);
        })
        .is_some();
}

fn style_menu(ui: &mut Ui<'_>, current: bool, operation: &mut Option<TableEdit>) {
    for (three_line, label, icon) in [
        (false, "标准表", IconName::Table),
        (true, "三线表", IconName::Menu),
    ] {
        let icon = if current == three_line {
            IconName::Check
        } else {
            icon
        };
        if ui.menu_item(label).icon(icon).clicked() {
            *operation = Some(TableEdit::SetDocumentStyle { three_line });
        }
    }
    ui.menu_separator();
    if ui
        .menu_item("重置当前表尺寸")
        .icon(IconName::Undo)
        .clicked()
    {
        *operation = Some(TableEdit::ResetDimensions);
    }
}

pub(in crate::rich) fn block_actions(
    ui: &mut Ui<'_>,
    node: &Value,
    index: usize,
    three_line: bool,
) -> Option<RichAction> {
    let mut operation = None;
    for (label, icon, alignment) in [
        ("表格居左", IconName::AlignLeft, TextAlignment::Left),
        ("表格居中", IconName::AlignCenter, TextAlignment::Center),
        ("表格居右", IconName::AlignRight, TextAlignment::Right),
    ] {
        let icon = if node["attrs"]["tableAlign"] == alignment.as_attr() {
            IconName::Check
        } else {
            icon
        };
        if ui.menu_item(label).icon(icon).clicked() {
            operation = Some(TableEdit::SetTableAlignment(alignment));
        }
    }
    ui.menu_separator();
    style_menu(ui, three_line, &mut operation);
    operation.map(|operation| RichAction::Table {
        index,
        path: Vec::new(),
        operation,
    })
}

fn wrapped_groups(widths: [f32; 4], limit: f32) -> (f32, f32) {
    let mut max_width = 0.0_f32;
    let mut row = 0.0_f32;
    let mut height = BUTTON;
    for width in widths.into_iter().filter(|&width| width > 0.0) {
        let next = width.min(limit);
        if row > 0.0 && row + BUTTON_GAP + next > limit {
            max_width = max_width.max(row);
            row = 0.0;
            height += BUTTON + BUTTON_GAP;
        }
        row += if row > 0.0 { BUTTON_GAP + next } else { next };
    }
    (max_width.max(row), height)
}

fn group(ui: &mut Ui<'_>, width: f32, limit: f32, draw: impl FnOnce(&mut Ui<'_>)) {
    if width > limit {
        ui.scroll().flex_row().w(limit).h(BUTTON).children(|ui| {
            ui.row()
                .w(width)
                .h(BUTTON)
                .gap(BUTTON_GAP)
                .items_center()
                .children(draw);
        });
    } else {
        ui.row()
            .w(width)
            .h(BUTTON)
            .gap(BUTTON_GAP)
            .items_center()
            .children(draw);
    }
}

fn divider(ui: &mut Ui<'_>, palette: Palette) {
    ui.canvas(DIVIDER, 18.0).decorative().paint(|p| {
        p.rect(Rect::new(4.0, 0.0, 1.0, 18.0), palette.border);
    });
}

fn tool(
    ui: &mut Ui<'_>,
    palette: Palette,
    glyph: Glyph,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    let danger = glyph == Glyph::Trash2;
    let size = if matches!(glyph, Glyph::HeaderColumn | Glyph::HeaderRow) {
        17.0
    } else {
        16.0
    };
    let offset = (BUTTON - size) * 0.5;
    button(
        ui,
        palette,
        label,
        BUTTON,
        BUTTON,
        active,
        disabled,
        danger,
        |p, hovered| {
            let ink = if danger && hovered {
                Color::hex(0xef4444)
            } else if active {
                palette.accent
            } else {
                palette.ink
            };
            p.bitmap(&glyph.bitmap(ink), Rect::new(offset, offset, size, size));
        },
    )
}

fn menu_button(
    ui: &mut Ui<'_>,
    palette: Palette,
    glyph: Glyph,
    label: &str,
    disabled: bool,
) -> Response {
    let ink = if disabled {
        palette.ink.alpha(0.4)
    } else {
        palette.ink
    };
    let glyph = glyph.bitmap(ink);
    let arrow = Glyph::ChevronDown.bitmap(ink);
    button(
        ui,
        palette,
        label,
        MENU,
        BUTTON,
        false,
        disabled,
        false,
        |p, _| {
            p.bitmap(&glyph, Rect::new(5.5, 8.0, 16.0, 16.0));
            p.bitmap(&arrow, Rect::new(23.5, 10.5, 11.0, 11.0));
        },
    )
}

fn chevron(ui: &mut Ui<'_>, palette: Palette, label: &str, width: f32) -> Response {
    let glyph = Glyph::ChevronDown.bitmap(palette.muted);
    button(
        ui,
        palette,
        label,
        width,
        28.0,
        false,
        false,
        false,
        |p, _| {
            p.bitmap(&glyph, Rect::new((width - 12.0) * 0.5, 8.0, 12.0, 12.0));
        },
    )
}

fn button(
    ui: &mut Ui<'_>,
    palette: Palette,
    label: &str,
    w: f32,
    h: f32,
    active: bool,
    disabled: bool,
    danger: bool,
    paint: impl FnOnce(&mut cpui::Painter<'_>, bool),
) -> Response {
    ui.key(("table-toolbar-button", label), |ui| {
        ui.stack().w(w).h(h).children(|ui| {
            let transparent = Color::hex(0).alpha(0.0);
            let idle = if active {
                palette.accent.alpha(0.15)
            } else {
                transparent
            };
            let hover = if danger {
                Color::hex(0xef4444).alpha(0.12)
            } else {
                palette.hover
            };
            let response = ui
                .button("")
                .aria_label(label)
                .ghost()
                .tooltip(label)
                .disabled(disabled)
                .w(w)
                .metrics(h, 0.0, 6.0, 13.0, 16.0)
                .colors(idle, hover, palette.active, palette.ink, palette.ink)
                .response();
            ui.canvas(w, h)
                .decorative()
                .paint(|p| paint(p, response.hovered()));
            response
        })
    })
}
