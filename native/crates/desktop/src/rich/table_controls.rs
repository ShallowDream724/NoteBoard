use super::{
    Layout, RichAction, Selection, full_area, intersects, persisted_width, row_min_height,
};
use crate::Palette;
use cpui::{Align, Color, IconName, Place, Rect, Response, Ui};
use noteboard_document::{
    RichFormat, TableArea, TableEdit, TableVerticalAlignment, TextAlignment, TextMark,
};
use serde_json::Value;

const BUTTON: f32 = 32.0;
const BUTTON_GAP: f32 = 2.0;
const BORDER_PADDING: f32 = 12.0;
const MARKS: [(TextMark, IconName, &str); 5] = [
    (TextMark::Bold, IconName::Bold, "加粗"),
    (TextMark::Italic, IconName::Italic, "斜体"),
    (TextMark::Underline, IconName::Underline, "下划线"),
    (TextMark::Strike, IconName::Strikethrough, "删除线"),
    (TextMark::Code, IconName::Code, "行内代码"),
];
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
    pub caption: bool,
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
    let capacity =
        ((frame.w - BORDER_PADDING - 16.0 + BUTTON_GAP) / (BUTTON + BUTTON_GAP)).floor() as usize;
    // Preserve the button hit areas. Keep the marks together on narrow panes by
    // moving them into a single menu when they would occupy most of a row.
    let direct_marks = capacity >= 11;
    let count = 5
        + usize::from(can_row_header)
        + usize::from(can_column_header)
        + usize::from(distribute_columns)
        + usize::from(distribute_rows)
        + usize::from(merge)
        + usize::from(split)
        + if explicit && direct_marks {
            MARKS.len() + 1
        } else {
            usize::from(explicit)
        };
    let columns = count.min(capacity.max(1));
    let lines = count.div_ceil(columns);
    let width = columns as f32 * (BUTTON + BUTTON_GAP) - BUTTON_GAP + BORDER_PADDING;
    let height = lines as f32 * (BUTTON + BUTTON_GAP) - BUTTON_GAP + 10.0;
    let left =
        (anchor.x + anchor.w * 0.5 - width * 0.5).clamp(frame.x + 8.0, frame.right() - width - 8.0);
    let outer = grid.y - height - 20.0;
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
                            text_controls(ui, palette, &target.area, direct_marks, &mut result);
                        }
                        alignment(ui, palette, &target.area, &mut result);
                        fill(ui, palette, &target, &mut result);
                        if distribute_columns
                            && tool(
                                ui,
                                palette,
                                IconName::SplitView,
                                "平均分布列宽",
                                false,
                                false,
                            )
                            .clicked()
                        {
                            let mut widths: Vec<_> =
                                target.widths.iter().copied().map(persisted_width).collect();
                            let selected = &mut widths[target.area.columns.clone()];
                            let width = (selected.iter().copied().map(f32::from).sum::<f32>()
                                / selected.len() as f32)
                                .round() as u16;
                            selected.fill(width);
                            result.operation = Some(TableEdit::ResizeColumns(widths));
                        }
                        if distribute_rows
                            && tool(
                                ui,
                                palette,
                                IconName::PanelBottom,
                                "平均分布行高",
                                false,
                                false,
                            )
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
                                IconName::Modules,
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
                            && tool(ui, palette, IconName::Table, "拆分合并单元格", false, false)
                                .clicked()
                        {
                            result.operation = Some(TableEdit::Split {
                                row: target.area.rows.start,
                                column: target.area.columns.start,
                            });
                        }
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
                        let (label, operation) = target.delete();
                        let danger = ui.theme().danger;
                        let trash = ui
                            .button(label)
                            .icon(IconName::Trash)
                            .icon_only()
                            .w(BUTTON)
                            .metrics(BUTTON, 0.0, 6.0, 13.0, 16.0)
                            .ghost()
                            .tooltip(label)
                            .colors(
                                Color::hex(0).alpha(0.0),
                                palette.hover,
                                palette.active,
                                danger,
                                danger,
                            );
                        if trash.clicked() {
                            result.operation = Some(operation);
                        }
                    });
            })
    });
    result.rect = response.rect();
    result
}

impl Target<'_> {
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

fn text_controls(
    ui: &mut Ui<'_>,
    palette: Palette,
    area: &TableArea,
    direct: bool,
    result: &mut Result,
) {
    let apply = |format| {
        Some(TableEdit::FormatCells {
            area: area.clone(),
            format,
        })
    };
    if direct {
        for (mark, icon, label) in MARKS {
            if tool(ui, palette, icon, label, false, false).clicked() {
                result.operation = apply(RichFormat::Mark(mark));
            }
        }
        if tool(ui, palette, IconName::Eraser, "清除文字格式", false, false).clicked() {
            result.operation = apply(RichFormat::ClearText);
        }
        return;
    }
    let trigger = tool(ui, palette, IconName::Bold, "文字格式", false, false);
    result.popup |= ui
        .dropdown_menu(&trigger)
        .children(|ui| {
            for (mark, icon, label) in MARKS {
                if ui.menu_item(label).icon(icon).clicked() {
                    result.operation = apply(RichFormat::Mark(mark));
                }
            }
            ui.menu_separator();
            if ui
                .menu_item("清除文字格式")
                .icon(IconName::Eraser)
                .clicked()
            {
                result.operation = apply(RichFormat::ClearText);
            }
        })
        .is_some();
}

fn alignment(ui: &mut Ui<'_>, palette: Palette, area: &TableArea, result: &mut Result) {
    let trigger = tool(ui, palette, IconName::AlignLeft, "单元格对齐", false, false);
    result.popup |= ui
        .dropdown_menu(&trigger)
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
    let trigger = tool(
        ui,
        palette,
        IconName::Brush,
        "表格底色",
        false,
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
        (true, false) => ("首列设为表头", IconName::Sidebar),
        (true, true) => ("取消表头列", IconName::Sidebar),
        (false, false) => ("首行设为表头", IconName::PanelBottom),
        (false, true) => ("取消表头行", IconName::PanelBottom),
    };
    if tool(ui, palette, icon, label, active, false).clicked() {
        result.operation = Some(TableEdit::ToggleHeader { column });
    }
}

fn insert(ui: &mut Ui<'_>, palette: Palette, area: &TableArea, result: &mut Result) {
    let trigger = tool(ui, palette, IconName::Plus, "插入行列", false, false);
    result.popup |= ui
        .dropdown_menu(&trigger)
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
        IconName::Menu
    } else {
        IconName::Table
    };
    let trigger = tool(ui, palette, icon, "表格样式", false, false);
    result.popup |= ui
        .dropdown_menu(&trigger)
        .align(Align::End)
        .children(|ui| {
            ui.column().px(9).py(4).children(|ui| {
                ui.text("全文表格样式").text_sm().text_color(palette.faint);
            });
            style_menu(ui, target.three_line, &mut result.operation);
            if ui.menu_item("编辑表注").icon(IconName::Edit).clicked() {
                result.caption = true;
            }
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

fn tool(
    ui: &mut Ui<'_>,
    palette: Palette,
    icon: IconName,
    label: &str,
    active: bool,
    disabled: bool,
) -> Response {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .ghost()
        .disabled(disabled)
        .tooltip(label)
        .w(BUTTON)
        .metrics(BUTTON, 0.0, 6.0, 13.0, 16.0)
        .colors(
            if active {
                palette.active
            } else {
                Color::hex(0).alpha(0.0)
            },
            palette.hover,
            palette.active,
            if active { palette.accent } else { palette.ink },
            palette.ink,
        )
        .response()
}
