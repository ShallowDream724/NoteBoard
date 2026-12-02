use super::{Draw, attr, children, editing::Form, kind, paginated, parse_color};
use cpui::{Color, CursorIcon, IconName, Rect, Ui};
use noteboard_document::TableEdit;
use serde_json::Value;
use std::{ops::Range, sync::Arc};

const ROWS_PER_PAGE: usize = 48;
const MAX_COLUMNS: usize = 256;

impl Draw<'_, '_> {
    pub(super) fn table(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let palette = self.content.palette;
        let rows = children(node);
        if rows.is_empty() {
            self.caption(ui, node);
            return;
        }
        let editing = !self.content.read_only && ui.local("table-editing", || false);
        let mut selection: Option<CellSelection> =
            ui.local(("table-selection", self.version), || None);
        let header_count = rows
            .iter()
            .take_while(|row| {
                !children(row).is_empty()
                    && children(row).iter().all(|cell| kind(cell) == "tableHeader")
            })
            .count()
            .min(8);
        let body_count = rows.len().saturating_sub(header_count);
        let page = paginated(ui, "table-page", body_count, ROWS_PER_PAGE, "行", palette);
        let start = header_count + page * ROWS_PER_PAGE;
        let end = (start + ROWS_PER_PAGE).min(rows.len());
        let layout = ui.local(("table-layout", self.version, page), || {
            Arc::new(place_rows(rows, header_count, start, end))
        });
        if layout.too_wide {
            super::placeholder(
                ui,
                "表格",
                "列数超过可视面板的布局上限，完整内容可以在块源码中查看和编辑。",
                palette,
            );
            return;
        }
        let available = ui.available_width().max(1.0);
        let column_gap = if self.content.three_line_tables {
            0.0
        } else {
            1.0
        };
        let widths = widths(&layout.widths, available, column_gap);
        let resize_id = ("table-column-drag", self.version);
        let mut resize: Option<ColumnDrag> = ui.local(resize_id, || None);
        let (pressed, released, cancel, pointer) = {
            let input = ui.input();
            (input.pressed, input.released, input.cancel, input.pointer)
        };
        if cancel {
            resize = None;
        }
        let adjacent = self.content.presentation.adjacent_columns;
        let resized = resize
            .as_ref()
            .zip(pointer)
            .map(|(drag, (x, _))| drag.widths_at(x, adjacent));
        let widths = resized.as_deref().unwrap_or(&widths);
        let width =
            widths.iter().sum::<f32>() + column_gap * (widths.len().saturating_sub(1)) as f32;
        let alignment = attr(node, "tableAlign");
        let (hovered, menu_open) = ui.local("table-tools-visible", || (false, false));
        let contains_caret = self.editor.selection().is_some_and(|(_, caret)| {
            caret.block_index == self.index
                && caret.path.starts_with(&self.path)
                && caret.path.len() > self.path.len()
        });
        let mut open = false;
        let mut toggle = false;
        let (_, response) = ui.stack().w_fill().children_with_response(|ui| {
            ui.column().w_fill().children(|ui| {
                let mut draw = |ui: &mut Ui<'_>| {
                    let three_line = self.content.three_line_tables;
                    let table = super::aligned(
                        ui.column()
                            .w(width)
                            .gap(if three_line { 0 } else { 1 })
                            .rounded(5)
                            .bg(palette.border),
                        alignment,
                    );
                    let table = if three_line {
                        table.py(2)
                    } else {
                        table.border(1, palette.border)
                    };
                    table.children(|ui| {
                        ui.stack().w_fill().children(|ui| {
                            ui.column()
                                .w_fill()
                                .gap(if three_line { 0 } else { 1 })
                                .children(|ui| {
                                    for (index, cells) in &layout.rows {
                                        let index = *index;
                                        let row = &rows[index];
                                        let head = index < header_count;
                                        ui.key(index, |ui| {
                                            let surface = if head && !three_line {
                                                palette.bar
                                            } else {
                                                palette.paper
                                            };
                                            let min_height = row["attrs"]["height"]
                                                .as_f64()
                                                .unwrap_or(34.0)
                                                .clamp(28.0, 600.0)
                                                as f32;
                                            ui.row()
                                                .w_fill()
                                                .gap(column_gap)
                                                .items_stretch()
                                                .children(|ui| {
                                                    let mut col = 0;
                                                    for placed in cells {
                                                        if placed.col > col {
                                                            empty_cell(
                                                                ui,
                                                                width_for(
                                                                    &widths, col, placed.col,
                                                                    column_gap,
                                                                ),
                                                                surface,
                                                                min_height,
                                                            );
                                                        }
                                                        col = placed.col + placed.span;
                                                        let cell = &children(row)[placed.index];
                                                        let row_span = cell["attrs"]["rowspan"]
                                                            .as_u64()
                                                            .unwrap_or(1)
                                                            .clamp(1, rows.len() as u64)
                                                            as usize;
                                                        let target = CellRect {
                                                            rows: index
                                                                ..(index + row_span)
                                                                    .min(rows.len()),
                                                            columns: placed.col..col,
                                                        };
                                                        let selected = editing
                                                            && selection.as_ref().is_some_and(
                                                                |selection| {
                                                                    intersects(
                                                                        &selection.area(),
                                                                        &target,
                                                                    )
                                                                },
                                                            );
                                                        let background =
                                                            parse_color(attr(cell, "background"))
                                                                .unwrap_or(surface);
                                                        let background = if selected {
                                                            palette.accent.alpha(0.18)
                                                        } else {
                                                            background
                                                        };
                                                        let cell_view = ui
                                                            .column()
                                                            .w(width_for(
                                                                &widths, placed.col, col,
                                                                column_gap,
                                                            ))
                                                            .min_h(min_height)
                                                            .px(8)
                                                            .py(6)
                                                            .gap(4)
                                                            .bg(background);
                                                        let cell_view =
                                                            match attr(cell, "verticalAlign") {
                                                                "middle" | "center" => {
                                                                    cell_view.justify_center()
                                                                }
                                                                "bottom" => cell_view.justify_end(),
                                                                _ => cell_view,
                                                            };
                                                        cell_view.children(|ui| {
                                                            if editing
                                                    && ui
                                                        .button(if selected {
                                                            "已选中"
                                                        } else {
                                                            "选中"
                                                        })
                                                        .small()
                                                        .ghost()
                                                        .tooltip(
                                                            "单击选中单元格，按住 Shift 扩展区域",
                                                        )
                                                        .clicked()
                                                {
                                                    if ui.input().shift
                                                        && let Some(selection) = &mut selection
                                                    {
                                                        selection.head = target.clone();
                                                    } else {
                                                        selection = Some(CellSelection {
                                                            anchor: target.clone(),
                                                            head: target.clone(),
                                                        });
                                                    }
                                                    ui.request_repaint();
                                                }
                                                            let align = attr(cell, "textAlign");
                                                            for (i, content) in
                                                                children(cell).iter().enumerate()
                                                            {
                                                                ui.key(i, |ui| {
                                                        if kind(content) == "paragraph" {
                                                            let paragraph_align =
                                                                attr(content, "textAlign");
                                                            self.path.extend([
                                                                index,
                                                                placed.index,
                                                                i,
                                                            ]);
                                                            self.paragraph(
                                                                ui,
                                                                children(content),
                                                                self.content.presentation.size * (13.0 / 16.0),
                                                                head || kind(cell) == "tableHeader",
                                                                if paragraph_align.is_empty() {
                                                                    align
                                                                } else {
                                                                    paragraph_align
                                                                },
                                                            );
                                                            self.path.truncate(self.path.len() - 3);
                                                            let edit_label =
                                                                if Form::can_edit_text(content) {
                                                                    "编辑单元格"
                                                                } else {
                                                                    "编辑单元格所在块的源码"
                                                                };
                                                            if editing
                                                                && !super::selection::supported(
                                                                    children(content),
                                                                )
                                                                && ui
                                                                    .button("")
                                                                    .icon(cpui::IconName::Edit)
                                                                    .icon_only()
                                                                    .ghost()
                                                                    .small()
                                                                    .tooltip(edit_label)
                                                                    .clicked()
                                                            {
                                                                let mut path = self.path.clone();
                                                                path.extend([
                                                                    index,
                                                                    placed.index,
                                                                    i,
                                                                ]);
                                                                self.open_form(
                                                                    ui,
                                                                    Form::text(
                                                                        self.block,
                                                                        self.raw,
                                                                        path,
                                                                        "编辑表格单元格",
                                                                    ),
                                                                );
                                                            }
                                                        } else {
                                                            self.at_child(index, |view| {
                                                                view.at_child(
                                                                    placed.index,
                                                                    |view| {
                                                                        view.at_child(i, |view| {
                                                                            view.node(
                                                                                ui,
                                                                                content,
                                                                                depth + 1,
                                                                            )
                                                                        })
                                                                    },
                                                                )
                                                            });
                                                        }
                                                    });
                                                            }
                                                        });
                                                    }
                                                    if col < widths.len() {
                                                        empty_cell(
                                                            ui,
                                                            width_for(
                                                                &widths,
                                                                col,
                                                                widths.len(),
                                                                column_gap,
                                                            ),
                                                            surface,
                                                            min_height,
                                                        );
                                                    }
                                                });
                                            if three_line && index + 1 == header_count {
                                                ui.column()
                                                    .w_fill()
                                                    .h(1)
                                                    .bg(palette.border)
                                                    .children(|_| {});
                                            }
                                        });
                                    }
                                });
                            if !self.content.read_only {
                                let mut edge = 0.0;
                                for (index, &column_width) in widths.iter().enumerate() {
                                    edge += column_width;
                                    ui.key(("resize-column", index), |ui| {
                                        let active = resize
                                            .as_ref()
                                            .is_some_and(|drag| drag.column == index);
                                        if column_handle(ui, edge, active, palette)
                                            && pressed
                                            && resize.is_none()
                                            && let Some((start, _)) = pointer
                                        {
                                            resize = Some(ColumnDrag {
                                                column: index,
                                                start,
                                                widths: widths.to_vec(),
                                            });
                                            ui.request_repaint();
                                        }
                                    });
                                    edge += column_gap;
                                }
                            }
                        })
                    });
                };
                if width > available + 0.5 {
                    let height = (layout.rows.len() as f32 * if editing { 65.0 } else { 43.0 })
                        .clamp(74.0, 420.0);
                    ui.scroll()
                        .flex_row()
                        .w_fill()
                        .h(height + 10.0)
                        .children(|ui| {
                            ui.scroll().w(width + 12.0).h(height).children(&mut draw);
                        });
                } else {
                    draw(ui);
                }
                super::aligned(ui.column().w(width.min(available)).pt(4), alignment).children(
                    |ui| {
                        self.caption(ui, node);
                    },
                );
            });
            if !self.content.read_only && (hovered || contains_caret || menu_open || editing) {
                ui.row().justify_self_end().self_start().children(|ui| {
                    let menu = ui
                        .button("表格操作")
                        .icon(IconName::ChevronDown)
                        .icon_only()
                        .small()
                        .outline()
                        .tooltip("表格操作")
                        .response();
                    open = ui
                        .dropdown_menu(&menu)
                        .children(|ui| {
                            let label = if editing {
                                "结束单元格框选"
                            } else {
                                "选择单元格"
                            };
                            toggle = ui.menu_item(label).clicked();
                            if ui.menu_item("编辑表注").clicked() {
                                self.open_form(
                                    ui,
                                    Form::caption(self.block, self.raw, self.path.clone()),
                                );
                            }
                            if let Some(selection) = &selection
                                && let Some(operation) =
                                    table_menu(ui, selection, rows.len(), layout.widths.len())
                            {
                                *self.action = Some(super::RichAction::Table {
                                    index: self.index,
                                    path: self.path.clone(),
                                    operation,
                                });
                            }
                        })
                        .is_some();
                });
            }
        });
        if response.hovered() != hovered || open != menu_open {
            ui.local_mut(
                "table-tools-visible",
                || (false, false),
                |state| {
                    *state = (response.hovered(), open);
                },
            );
            ui.request_repaint();
        }
        if toggle {
            ui.local_mut("table-editing", || false, |value| *value = !editing);
            if editing {
                selection = None;
            }
            ui.request_repaint();
        }
        if released && let Some(drag) = resize.take() {
            if let Some((x, _)) = pointer
                && (x - drag.start).abs() >= 2.0
            {
                let widths = drag
                    .widths_at(x, adjacent)
                    .into_iter()
                    .map(|width| width.round().clamp(20.0, 1800.0) as u16)
                    .collect();
                *self.action = Some(super::RichAction::Table {
                    index: self.index,
                    path: self.path.clone(),
                    operation: TableEdit::ResizeColumns(widths),
                });
            }
            ui.request_repaint();
        } else if resize.is_some() {
            ui.request_repaint();
        }
        ui.local_mut(resize_id, || None, |state| *state = resize);
        ui.local_mut(
            ("table-selection", self.version),
            || None,
            |value| *value = selection,
        );
    }
}

#[derive(Clone)]
struct ColumnDrag {
    column: usize,
    start: f32,
    widths: Vec<f32>,
}

impl ColumnDrag {
    fn widths_at(&self, x: f32, adjacent: bool) -> Vec<f32> {
        let mut widths = self.widths.clone();
        let column = widths[self.column];
        let neighbor = widths.get(self.column + 1).copied().filter(|_| adjacent);
        let mut min = 48.0_f32.min(column) - column;
        let mut max = 1800.0_f32.max(column) - column;
        if let Some(neighbor) = neighbor {
            min = min.max(neighbor - 1800.0_f32.max(neighbor));
            max = max.min(neighbor - 48.0_f32.min(neighbor));
        }
        let delta = (x - self.start).clamp(min, max);
        widths[self.column] += delta;
        if neighbor.is_some() {
            widths[self.column + 1] -= delta;
        }
        widths
    }
}

fn column_handle(ui: &mut Ui<'_>, edge: f32, active: bool, palette: crate::Palette) -> bool {
    let response = ui
        .column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset((edge - 6.0).max(0.0), 0)
        .children(|ui| {
            ui.canvas(8.0, 33.0).aria_label("拖动调整列宽").paint(|p| {
                if active || p.response().hovered() {
                    p.rect(Rect::new(5.0, 0.0, 2.0, 33.0), palette.accent);
                }
            })
        });
    if active || response.hovered() {
        ui.set_cursor(CursorIcon::ResizeHorizontal);
    }
    response.hovered()
}

#[derive(Clone)]
struct CellRect {
    rows: Range<usize>,
    columns: Range<usize>,
}

#[derive(Clone)]
struct CellSelection {
    anchor: CellRect,
    head: CellRect,
}

impl CellSelection {
    fn area(&self) -> CellRect {
        let a = &self.anchor;
        let b = &self.head;
        CellRect {
            rows: a.rows.start.min(b.rows.start)..a.rows.end.max(b.rows.end),
            columns: a.columns.start.min(b.columns.start)..a.columns.end.max(b.columns.end),
        }
    }
}

fn intersects(a: &CellRect, b: &CellRect) -> bool {
    a.rows.start < b.rows.end
        && b.rows.start < a.rows.end
        && a.columns.start < b.columns.end
        && b.columns.start < a.columns.end
}

fn table_menu(
    ui: &mut Ui<'_>,
    selection: &CellSelection,
    rows: usize,
    columns: usize,
) -> Option<TableEdit> {
    let area = selection.area();
    let row = selection.head.rows.start;
    let column = selection.head.columns.start;
    let multiple = selection.anchor.rows.start != row || selection.anchor.columns.start != column;
    let merged = selection.head.rows.len() > 1 || selection.head.columns.len() > 1;
    [
        ("在上方插入行", TableEdit::InsertRow(area.rows.start), true),
        ("在下方插入行", TableEdit::InsertRow(area.rows.end), true),
        ("删除所在行", TableEdit::DeleteRow(row), rows > 1),
        (
            "在左侧插入列",
            TableEdit::InsertColumn(area.columns.start),
            true,
        ),
        (
            "在右侧插入列",
            TableEdit::InsertColumn(area.columns.end),
            true,
        ),
        ("删除所在列", TableEdit::DeleteColumn(column), columns > 1),
        (
            "合并所选单元格",
            TableEdit::Merge {
                rows: area.rows,
                columns: area.columns,
            },
            multiple,
        ),
        (
            "拆分单元格",
            TableEdit::Split { row, column },
            merged && !multiple,
        ),
    ]
    .into_iter()
    .find_map(|(label, operation, enabled)| {
        ui.menu_item(label)
            .disabled(!enabled)
            .clicked()
            .then_some(operation)
    })
}

struct Placed {
    index: usize,
    col: usize,
    span: usize,
}

struct Layout {
    rows: Vec<(usize, Vec<Placed>)>,
    widths: Vec<Option<f32>>,
    too_wide: bool,
}

fn place_rows(rows: &[Value], header_count: usize, start: usize, end: usize) -> Layout {
    let mut occupied_until = [0; MAX_COLUMNS];
    let mut widths = vec![None; MAX_COLUMNS];
    let mut placed = Vec::with_capacity((end - start) + header_count);
    let mut columns = 1;
    let mut too_wide = false;
    for (i, row) in rows.iter().enumerate() {
        let preview = i < header_count || (start..end).contains(&i);
        let mut cells = Vec::new();
        let mut column = 0;
        for (index, cell) in children(row).iter().enumerate() {
            let span = cell["attrs"]["colspan"]
                .as_u64()
                .unwrap_or(1)
                .clamp(1, MAX_COLUMNS as u64 + 1) as usize;
            let row_span = cell["attrs"]["rowspan"]
                .as_u64()
                .unwrap_or(1)
                .clamp(1, 4096) as usize;
            while column + span <= MAX_COLUMNS
                && occupied_until[column..column + span]
                    .iter()
                    .any(|until| *until > i)
            {
                column += 1;
            }
            if column + span > MAX_COLUMNS {
                too_wide = true;
                break;
            }
            occupied_until[column..column + span].fill(i + row_span);
            if let Some(hints) = cell["attrs"]["colwidth"].as_array() {
                for (slot, hint) in widths[column..column + span].iter_mut().zip(hints) {
                    if let Some(width) = hint
                        .as_f64()
                        .filter(|width| width.is_finite() && *width > 0.0)
                    {
                        let width = width.clamp(20.0, 1800.0) as f32;
                        *slot = Some(slot.unwrap_or(0.0_f32).max(width));
                    }
                }
            }
            if preview {
                cells.push(Placed {
                    index,
                    col: column,
                    span,
                });
            }
            column += span;
        }
        columns = columns.max(column);
        if preview {
            placed.push((i, cells));
        }
        if too_wide {
            break;
        }
    }
    widths.truncate(columns);
    Layout {
        rows: placed,
        widths,
        too_wide,
    }
}

fn widths(hints: &[Option<f32>], available: f32, col_gap: f32) -> Vec<f32> {
    let remaining = available
        - hints.iter().filter_map(|width| *width).sum::<f32>()
        - col_gap * hints.len().saturating_sub(1) as f32
        - 2.0;
    let unset = hints.iter().filter(|width| width.is_none()).count().max(1);
    let fallback = (remaining / unset as f32).max(68.0);
    hints.iter().map(|hint| hint.unwrap_or(fallback)).collect()
}

fn width_for(widths: &[f32], start: usize, end: usize, gap: f32) -> f32 {
    widths[start..end].iter().sum::<f32>() + (end - start).saturating_sub(1) as f32 * gap
}

fn empty_cell(ui: &mut Ui<'_>, width: f32, color: Color, height: f32) {
    ui.column()
        .w(width)
        .min_h(height)
        .bg(color)
        .children(|_| {});
}
