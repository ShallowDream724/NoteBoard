use super::{Layout, RichAction, Selection, full_area, persisted_width, row_min_height};
use crate::Palette;
use cpui::{Align, Color, Font, Place, Rect, Response, Ui};
use noteboard_document::{
    Format, RichFormat, TableArea, TableEdit, TableStyle, TableVerticalAlignment, TextAlignment,
    TextMark,
};
use serde_json::Value;

use crate::rich::glyphs::Glyph;
use crate::rich::toolbar::{
    FILLS, INKS, glyph_button, highlight_swatches, remember_text_style, screen_fill, screen_ink,
    split_arrow, style_swatches, text_style_preference,
};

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

pub(super) struct Target<'a> {
    pub version: u64,
    pub format: Format,
    pub area: TableArea,
    pub kind: Selection,
    pub dimensions: (usize, usize),
    pub rows: &'a [Value],
    pub layout: &'a Layout,
    pub widths: &'a [f32],
    pub row_geometry: &'a [(usize, Rect)],
    pub far_edge: bool,
    pub font_size: f32,
    pub style: TableStyle,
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
    let (merge, split, editable_cells) = ui.local(
        (
            "span-controls",
            target.version,
            target.area.rows.clone(),
            target.area.columns.clone(),
            explicit,
        ),
        || {
            let (merge, split) = target.span_controls();
            (merge, split, target.cells().next().is_some())
        },
    );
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
        if explicit && editable_cells { TEXT_GROUP } else { 0.0 },
        if editable_cells { STYLE_GROUP } else { 0.0 },
        layout_group,
        structure_group,
    ];
    let limit = frame.w - BORDER_PADDING - 16.0;
    let (content_width, content_height) = wrapped_groups(group_widths, limit);
    let width = content_width + BORDER_PADDING;
    let height = content_height + 10.0;
    let left =
        (anchor.x + anchor.w * 0.5 - width * 0.5).clamp(frame.x + 8.0, frame.right() - width - 8.0);
    let outer = grid.y - height - 28.0;
    let above = anchor.y - height - 6.0;
    let below = anchor.bottom() + 6.0;
    let from_bottom = target.kind == Selection::Column && target.far_edge;
    let covers_top_rail = target.kind == Selection::Column && !target.far_edge
        && above + height > grid.y - super::RAIL && above < grid.y + 6.;
    let under_grid = grid.bottom() + 20.;
    let top = if from_bottom && under_grid + height <= frame.bottom() - 6. {
        under_grid
    } else if !from_bottom && anchor.y - grid.y < height * 2.0 && outer >= frame.y + 6.0 {
        outer
    } else if above >= frame.y + 6.0 && !covers_top_rail {
        above
    } else {
        below.clamp(
            frame.y + 6.0,
            (frame.bottom() - height - 6.0).max(frame.y + 6.0),
        )
    };
    let (_, response) = ui.key("table-tools", |ui| {
        ui.overlay(Place::At(left, top))
            .scroll_through()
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
                        if explicit && editable_cells {
                            group(ui, TEXT_GROUP, limit, |ui| {
                                text_controls(ui, palette, &target, &mut result);
                            });
                        }
                        if editable_cells {
                            group(ui, STYLE_GROUP, limit, |ui| {
                                alignment(ui, palette, &target, &mut result);
                                fill(ui, palette, &target, &mut result);
                            });
                        }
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
                                        .map(|width| {
                                            persisted_width(
                                                width + if target.style.three_line() { 0.0 } else { 1.0 },
                                            )
                                        })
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
            .cells_in(&self.area)
            .filter(|cell| cell.is_within(&self.area))
            .map(|cell| &super::children(&self.rows[cell.row])[cell.index])
    }

    fn common_alignment(&self) -> (Option<TextAlignment>, Option<TableVerticalAlignment>) {
        let mut cells = self.cells().map(|cell| {
            let align = match super::attr(cell, "align") {
                "" => super::attr(cell, "textAlign"),
                align => align,
            };
            let horizontal = match align {
                "center" => TextAlignment::Center,
                "right" => TextAlignment::Right,
                _ => TextAlignment::Left,
            };
            let vertical = match super::attr(cell, "verticalAlign") {
                "middle" | "center" => TableVerticalAlignment::Middle,
                "bottom" => TableVerticalAlignment::Bottom,
                _ => TableVerticalAlignment::Top,
            };
            (horizontal, vertical)
        });
        let Some((x, y)) = cells.next() else {
            return (None, None);
        };
        let (mut horizontal, mut vertical) = (Some(x), Some(y));
        for (x, y) in cells {
            horizontal = horizontal.filter(|value| *value == x);
            vertical = vertical.filter(|value| *value == y);
            if horizontal.is_none() && vertical.is_none() {
                break;
            }
        }
        (horizontal, vertical)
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
        let mut matches = self.layout.cells_in(&self.area).map(super::Placed::area);
        let Some(first) = matches.next() else {
            return (false, false);
        };
        if first == self.area {
            return (false, first.rows.len() > 1 || first.columns.len() > 1);
        }
        let inside = |cell: TableArea| self.area.contains_cell(&cell.rows, &cell.columns);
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
    let marks = ui.local(
        (
            "selected-cell-marks",
            target.version,
            target.area.rows.clone(),
            target.area.columns.clone(),
        ),
        || {
            MARKS.map(|(mark, _, _)| {
                target.cells().any(|cell| has_mark(cell, mark.name()))
                    && target
                        .cells()
                        .all(|cell| all_text_marked(cell, mark.name()))
            })
        },
    );
    for ((mark, icon, label), active) in MARKS.into_iter().zip(marks) {
        if tool(ui, palette, icon, label, active, false).clicked() {
            result.operation = apply(RichFormat::Mark(mark));
        }
    }
    let previous = text_style_preference(target.format);
    let (mut color, mut highlight) = previous;
    let fill = highlight.map(|rgb| screen_fill(Color::hex(rgb), palette));
    let ink = screen_ink(
        color.map(Color::hex).unwrap_or(palette.ink),
        fill.unwrap_or(palette.paper),
    );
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
        let label = "选择文字颜色与高亮";
        let arrow = split_arrow(ui, palette, label, 22.0, false, false);
        let open = ui
            .dropdown_menu(&arrow)
            .hover_open(true)
            .align(Align::Center)
            .metrics(242.0, 0.0, 8.0, 28.0)
            .children(|ui| {
                ui.column().p(8).gap(8).children(|ui| {
                    if let Some(value) =
                        style_swatches(ui, palette, "文字颜色", "默认文字颜色", &INKS, true, color)
                    {
                        color = value;
                        result.operation = apply(RichFormat::TextColor(value));
                        ui.close_popover();
                    }
                    if let Some(value) = style_swatches(
                        ui,
                        palette,
                        "高亮",
                        "透明",
                        highlight_swatches(target.format),
                        false,
                        highlight,
                    ) {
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
        result.popup |= open;
    });
    remember_text_style(ui, target.format, previous, (color, highlight));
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
        let label = "清除与还原选项";
        let arrow = split_arrow(ui, palette, label, 20.0, false, false);
        result.popup |= table_menu(ui, &arrow, label, Align::Center, 240., 34., |ui| {
            if ui
                .menu_item("清除文字样式")
                .icon(&Glyph::RemoveFormatting.bitmap(palette.ink))
                .description("保留链接、列表和内容")
                .clicked()
            {
                result.operation = apply(RichFormat::ClearText);
            }
            if ui
                .menu_item("还原为正文")
                .icon(&Glyph::Pilcrow.bitmap(palette.ink))
                .description("取消标题、列表或引用，保留文字样式")
                .disabled(!target.cells().any(restorable_cell))
                .clicked()
            {
                result.operation = apply(RichFormat::Paragraph);
            }
        });
    });
    divider(ui, palette);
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

fn table_menu(
    ui: &mut Ui<'_>,
    trigger: &Response,
    label: &str,
    align: Align,
    width: f32,
    row_height: f32,
    items: impl FnOnce(&mut Ui<'_>),
) -> bool {
    ui.key(("table-menu", label), |ui| {
        ui.with_theme(ui.theme().with_font_size(13), |ui| {
            ui.dropdown_menu(trigger)
                .hover_open(true)
                .align(align)
                .metrics(width, 5., 8., row_height)
                .children(items)
                .is_some()
        })
    })
}

fn choice(ui: &mut Ui<'_>, label: &str, icon: Glyph, selected: bool) -> bool {
    let theme = ui.theme();
    let color = if selected {
        theme.accent
    } else {
        theme.foreground
    };
    ui.menu_item(label)
        .icon(&icon.bitmap(color))
        .choice(selected)
        .clicked()
}

fn alignment(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let area = &target.area;
    let label = "单元格对齐";
    let trigger = menu_button(ui, palette, Glyph::AlignLeft, label, false);
    result.popup |= table_menu(ui, &trigger, label, Align::Center, 170., 33., |ui| {
        let (horizontal, vertical) = ui.local(
            (
                "cell-alignment",
                target.version,
                area.rows.clone(),
                area.columns.clone(),
            ),
            || target.common_alignment(),
        );
        for (label, icon, alignment) in [
            ("左对齐", Glyph::AlignLeft, TextAlignment::Left),
            ("居中", Glyph::AlignCenter, TextAlignment::Center),
            ("右对齐", Glyph::AlignRight, TextAlignment::Right),
        ] {
            if choice(ui, label, icon, horizontal == Some(alignment)) {
                result.operation = Some(TableEdit::SetAlignment {
                    area: area.clone(),
                    alignment,
                });
            }
        }
        ui.menu_separator();
        for (label, icon, alignment) in [
            (
                "顶部对齐",
                Glyph::ArrowUpToLine,
                TableVerticalAlignment::Top,
            ),
            (
                "垂直居中",
                Glyph::AlignVerticalJustifyCenter,
                TableVerticalAlignment::Middle,
            ),
            (
                "底部对齐",
                Glyph::ArrowDownToLine,
                TableVerticalAlignment::Bottom,
            ),
        ] {
            if choice(ui, label, icon, vertical == Some(alignment)) {
                result.operation = Some(TableEdit::SetVerticalAlignment {
                    area: area.clone(),
                    alignment,
                });
            }
        }
    });
}

fn fill(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let label = if target.style.shows_fill() {
        "表格底色"
    } else {
        "三线表不使用底色"
    };
    let trigger = menu_button(ui, palette, Glyph::PaintBucket, label, !target.style.shows_fill());
    let mut scope = ui.local("table-fill-scope", || 0);
    let open = ui
        .dropdown_menu(&trigger)
        .hover_open(true)
        .align(Align::Center)
        .metrics(224.0, 0.0, 12.0, 28.0)
        .children(|ui| {
            let mut theme = ui.theme();
            theme.control_height_sm = 30.;
            theme.font_size_sm = 13.;
            theme.border_strong = palette.border;
            theme.radius_sm = 6.;
            ui.with_theme(theme, |ui| {
                ui.column().w_fill().p(12).gap(8).children(|ui| {
                    ui.text("表格底色")
                        .text_size(13)
                        .font_semibold()
                        .text_color(palette.ink);
                    ui.row()
                        .p(3)
                        .gap(3)
                        .bg(palette.paper)
                        .rounded(8)
                        .children(|ui| {
                            for (i, label) in ["选中格", "整行", "整列"].into_iter().enumerate()
                            {
                                if ui
                                    .button(label)
                                    .small()
                                    .w(62)
                                    .ghost()
                                    .colors(
                                        if scope == i {
                                            palette.bar
                                        } else {
                                            palette.paper
                                        },
                                        palette.hover,
                                        palette.active,
                                        if scope == i {
                                            palette.accent
                                        } else {
                                            palette.ink
                                        },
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
                    let current = target.cells().next().and_then(|cell| {
                        u32::from_str_radix(super::attr(cell, "background").strip_prefix('#')?, 16)
                            .ok()
                    });
                    if let Some(value) =
                        style_swatches(ui, palette, "", "透明", &FILLS, false, current)
                    {
                        choose(ui, value);
                    }
                    if ui
                        .button("重置")
                        .aria_label("重置底色")
                        .small()
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        choose(ui, None);
                    }
                    ui.text("填色保留表头原有样式")
                        .text_size(11)
                        .text_color(palette.faint);
                })
            });
        })
        .is_some();
    result.popup |= open;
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
    let label = "插入行列";
    let trigger = menu_button(ui, palette, Glyph::Plus, label, false);
    result.popup |= table_menu(ui, &trigger, label, Align::Center, 170., 33.5, |ui| {
        for (label, icon, operation) in [
            (
                "在上方插入行",
                Glyph::Rows3,
                TableEdit::InsertRow(area.rows.start),
            ),
            (
                "在下方插入行",
                Glyph::Rows3,
                TableEdit::InsertRow(area.rows.end),
            ),
            (
                "向左插入列",
                Glyph::Columns3,
                TableEdit::InsertColumn(area.columns.start),
            ),
            (
                "向右插入列",
                Glyph::Columns3,
                TableEdit::InsertColumn(area.columns.end),
            ),
        ] {
            if ui
                .menu_item(label)
                .icon(&icon.bitmap(palette.ink))
                .clicked()
            {
                result.operation = Some(operation);
            }
        }
    });
}

fn appearance(ui: &mut Ui<'_>, palette: Palette, target: &Target<'_>, result: &mut Result) {
    let icon = if target.style.three_line() {
        Glyph::ThreeLine
    } else {
        Glyph::Grid3X3
    };
    let label = "表格样式";
    let trigger = menu_button(ui, palette, icon, label, false);
    result.popup |= table_menu(ui, &trigger, label, Align::End, 205., 35., |ui| {
        ui.column().px(9).py(6).children(|ui| {
            ui.text("全文表格样式")
                .text_size(12)
                .text_color(palette.muted);
        });
        style_menu(ui, target.style, &mut result.operation);
    });
}

fn style_menu(ui: &mut Ui<'_>, current: TableStyle, operation: &mut Option<TableEdit>) {
    for (style, label, icon) in [
        (TableStyle::Standard, "标准表", Glyph::Grid3X3),
        (TableStyle::ThreeLine, "三线表", Glyph::ThreeLine),
        (TableStyle::ThreeLineFill, "三线表（保留底色）", Glyph::ThreeLine),
    ] {
        if choice(ui, label, icon, current == style) {
            *operation = Some(TableEdit::SetDocumentStyle(style));
        }
    }
    ui.menu_separator();
    let ink = ui.theme().foreground;
    if ui
        .menu_item("重置当前表尺寸")
        .icon(&Glyph::RotateCcw.bitmap(ink))
        .clicked()
    {
        *operation = Some(TableEdit::ResetDimensions);
    }
}

pub(in crate::rich) fn block_actions(
    ui: &mut Ui<'_>,
    node: &Value,
    index: usize,
    style: TableStyle,
) -> Option<RichAction> {
    let mut operation = None;
    let current = node["attrs"]["tableAlign"].as_str().unwrap_or("left");
    for (label, icon, alignment) in [
        ("表格居左", Glyph::AlignLeft, TextAlignment::Left),
        ("表格居中", Glyph::AlignCenter, TextAlignment::Center),
        ("表格居右", Glyph::AlignRight, TextAlignment::Right),
    ] {
        if choice(ui, label, icon, current == alignment.as_attr()) {
            operation = Some(TableEdit::SetTableAlignment(alignment));
        }
    }
    ui.menu_separator();
    style_menu(ui, style, &mut operation);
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
    glyph_button(
        ui,
        palette,
        label,
        MENU,
        BUTTON,
        false,
        disabled,
        Some(Rect::new(23.5, 10.5, 11., 11.)),
        |p, ink| p.bitmap(&glyph.bitmap(ink), Rect::new(5.5, 8., 16., 16.)),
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
