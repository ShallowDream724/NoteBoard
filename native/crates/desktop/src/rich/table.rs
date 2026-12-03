use super::{Draw, RichAction, attr, children, editing::Form, kind, parse_color};
use crate::Palette;
use cpui::{Color, CursorIcon, IconName, Key, Rect, Response, Ui};
use noteboard_document::{TableArea, TableEdit};
use serde_json::Value;
use std::{ops::Range, sync::Arc};

#[path = "table_controls.rs"]
mod controls;
pub(super) use controls::block_actions;

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;

const MAX_COLUMNS: usize = 256;
const RAIL: f32 = 16.0;

pub(super) fn drag_scroll_distance(ui: &Ui<'_>, viewport: Rect) -> f32 {
    let input = ui.input();
    let Some((_, y)) = input
        .pointer
        .filter(|_| input.down && !input.cancel && viewport.h > 0.0)
    else {
        return 0.0;
    };
    let margin = 30.0_f32.min(viewport.h * 0.25);
    y - y.clamp(viewport.y + margin, viewport.bottom() - margin)
}

impl Draw<'_, '_> {
    pub(super) fn table(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let rows = children(node);
        if rows.is_empty() {
            self.caption(ui, node);
            return;
        }
        let palette = self.content.palette;
        let editable = !self.content.read_only;
        let header_count = rows
            .iter()
            .take_while(|row| {
                !children(row).is_empty()
                    && children(row).iter().all(|cell| kind(cell) == "tableHeader")
            })
            .count();
        let layout = ui.local(("table-layout", self.version), || {
            Arc::new(Layout::read(rows))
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

        let mut state = ui.local("table-interaction", Interaction::default);
        let resize_key = ("table-column-drag", self.version);
        let mut resize: Option<ColumnDrag> = ui.local(resize_key, || None);
        let row_drag_key = ("table-row-drag", self.version);
        let mut row_drag: Option<RowDrag> = ui.local(row_drag_key, || None);
        let input = ui.input();
        let pointer = input.pointer;
        let (pressed, down, released, shift) =
            (input.pressed, input.down, input.released, input.shift);
        let escape = input.keys.contains(&Key::Escape);
        if input.cancel || escape {
            resize = None;
            row_drag = None;
            state.selection = None;
            state.cell_drag = false;
            state.dismissed = true;
        }
        if pressed {
            let outside = pointer.is_some_and(|(x, y)| {
                !state.bounds.contains(x, y) && !state.toolbar.contains(x, y)
            });
            if !state.popup && outside {
                state.selection = None;
                state.dismissed = true;
            } else if !outside {
                state.dismissed = false;
            }
        }

        let three_line = self.content.three_line_tables;
        let gap = if three_line { 0.0 } else { 1.0 };
        let rail = if editable { RAIL } else { 0.0 };
        let available = ui.available_width().max(1.0);
        let base_widths = column_widths(&layout.widths, available - rail, gap);
        let adjacent = self.content.presentation.adjacent_columns;
        let dragged_widths = resize
            .as_ref()
            .zip(pointer)
            .map(|(drag, (x, _))| drag.widths_at(x, adjacent));
        let widths = dragged_widths.as_deref().unwrap_or(&base_widths);
        let width = widths.iter().sum::<f32>() + gap * (widths.len() + 1) as f32;
        let alignment = attr(node, "tableAlign");
        let dimensions = (rows.len(), widths.len());
        let caret = self.editor.selection().and_then(|(anchor, head)| {
            (anchor == head && head.block_index == self.index && head.path.starts_with(&self.path))
                .then(|| head.path.get(self.path.len()..self.path.len() + 2))
                .flatten()
                .map(|path| (path[0], path[1]))
        });
        let mut geometry = Geometry::default();
        let font_size = self.content.presentation.size;
        let top_rule = |row| {
            if !three_line {
                1.0
            } else if row == 0 {
                2.0
            } else if row == header_count {
                1.0
            } else {
                0.0
            }
        };
        let widths_key = {
            use std::hash::{Hash, Hasher};
            let mut hash = std::hash::DefaultHasher::new();
            three_line.hash(&mut hash);
            editable.hash(&mut hash);
            for width in &base_widths {
                width.to_bits().hash(&mut hash);
            }
            hash.finish()
        };
        let mut virtual_rows =
            self.windowed_rows(available, rows.len(), widths_key, "table", |row| {
                row_min_height(&rows[row], font_size) + top_rule(row)
            });
        let window = virtual_rows
            .as_ref()
            .map(|rows| self.row_window(rows, rail, self.retained_row()));
        let ranges = window
            .as_ref()
            .map_or([0..rows.len(), 0..0], |window| window.ranges.clone());
        let (_, response) = ui.column().w_fill().children_with_response(|ui| {
            let mut draw = |ui: &mut Ui<'_>| {
                let table = super::aligned(ui.column().w(width + rail), alignment);
                table.children(|ui| {
                    if editable {
                        ui.row().h(RAIL).gap(gap).children(|ui| {
                            ui.key("all-cells", |ui| {
                                if selection_handle(
                                    ui,
                                    "选择整个表格",
                                    RAIL + gap,
                                    RAIL,
                                    true,
                                    false,
                                    state.selection.as_ref().is_some_and(|selection| {
                                        selection.kind == Selection::Table
                                    }),
                                    palette,
                                ) {
                                    state.select(Selection::Table, full_area(dimensions), false);
                                }
                            });
                            for (column, &width) in widths.iter().enumerate() {
                                ui.key(("column-selection", column), |ui| {
                                    let active =
                                        state.selection.as_ref().is_some_and(|selection| {
                                            selection.kind == Selection::Column
                                                && selection.area().columns.contains(&column)
                                        });
                                    if selection_handle(
                                        ui,
                                        "选择列",
                                        width,
                                        RAIL,
                                        true,
                                        state.hovered_column == Some(column),
                                        active,
                                        palette,
                                    ) {
                                        let columns =
                                            complete_axis(&layout.column_boundaries, column);
                                        state.select(
                                            Selection::Column,
                                            TableArea {
                                                rows: 0..rows.len(),
                                                columns,
                                            },
                                            shift,
                                        );
                                    }
                                });
                            }
                        });
                    }
                    let (_, grid) = ui.stack().w_fill().children_with_response(|ui| {
                        ui.column().w_fill().children(|ui| {
                            let mut written = 0;
                            for range in
                                ranges.clone().into_iter().filter(|range| !range.is_empty())
                            {
                                if let Some(rows) = &virtual_rows {
                                    let space = rows.space(written, range.start);
                                    if space > 0.0 {
                                        ui.column().h(space);
                                    }
                                }
                                written = range.end;
                                for row in range {
                                    let cells = &layout.rows[row];
                                    let inset = virtual_rows
                                        .as_ref()
                                        .zip(window.as_ref())
                                        .map_or(self.row_inset + rail, |(rows, window)| {
                                            window.inset + rows.space(0, row)
                                        });
                                    let (_, response) = self.with_row_inset(inset, |view| {
                                        ui.key(row, |ui| {
                                            let min_height = row_drag
                                                .as_ref()
                                                .zip(pointer)
                                                .filter(|(drag, (_, y))| {
                                                    drag.row == row && drag.moved(*y)
                                                })
                                                .map_or_else(
                                                    || row_min_height(&rows[row], font_size),
                                                    |(drag, (_, y))| drag.height_at(y),
                                                );
                                            let top_rule = top_rule(row);
                                            let line_color = if three_line {
                                                palette.muted
                                            } else {
                                                palette.border
                                            };
                                            ui.row()
                                                .w_fill()
                                                .items_stretch()
                                                .children_with_response(|ui| {
                                                    if editable {
                                                        let active = state
                                                            .selection
                                                            .as_ref()
                                                            .is_some_and(|selection| {
                                                                selection.kind == Selection::Row
                                                                    && selection
                                                                        .area()
                                                                        .rows
                                                                        .contains(&row)
                                                            });
                                                        let rail_height = state
                                                            .row_heights
                                                            .binary_search_by_key(
                                                                &row,
                                                                |&(row, _)| row,
                                                            )
                                                            .ok()
                                                            .map_or(min_height + top_rule, |i| {
                                                                state.row_heights[i].1
                                                            });
                                                        ui.column().w(RAIL).h(0).children(|ui| {
                                                            if selection_handle(
                                                                ui,
                                                                "选择行",
                                                                RAIL,
                                                                rail_height,
                                                                false,
                                                                state.hovered_row == Some(row),
                                                                active,
                                                                palette,
                                                            ) {
                                                                let rows = complete_axis(
                                                                    &layout.row_boundaries,
                                                                    row,
                                                                );
                                                                state.select(
                                                                    Selection::Row,
                                                                    TableArea {
                                                                        rows,
                                                                        columns: 0..widths.len(),
                                                                    },
                                                                    shift,
                                                                );
                                                            }
                                                        });
                                                    }
                                                    ui.row()
                                                        .w(width)
                                                        .gap(gap)
                                                        .px(gap)
                                                        .items_stretch()
                                                        .bg(line_color)
                                                        .children(|ui| {
                                                            let mut column = 0;
                                                            for placed in cells {
                                                                if placed.col > column {
                                                                    blank_cell(
                                                                        ui,
                                                                        span_width(
                                                                            widths,
                                                                            column..placed.col,
                                                                            gap,
                                                                        ),
                                                                        min_height,
                                                                        top_rule,
                                                                        palette.paper,
                                                                    );
                                                                }
                                                                column = placed.col + placed.span;
                                                                let cell =
                                                                    &children(&rows[placed.row])
                                                                        [placed.index];
                                                                let area = placed.area();
                                                                let selected = state
                                                                    .selection
                                                                    .as_ref()
                                                                    .is_some_and(|selection| {
                                                                        intersects(
                                                                            &selection.area(),
                                                                            &area,
                                                                        )
                                                                    });
                                                                let response =
                                                                    ui.key(
                                                                        (placed.row, placed.index),
                                                                        |ui| {
                                                                            view.draw_table_cell(
                                                                    ui,
                                                                    cell,
                                                                    placed,
                                                                    depth,
                                                                    CellFrame {
                                                                        width: span_width(
                                                                            widths,
                                                                            area.columns.clone(),
                                                                            gap,
                                                                        ),
                                                                        min_height,
                                                                        top_rule: if placed.row
                                                                            == row
                                                                            || three_line
                                                                        {
                                                                            top_rule
                                                                        } else {
                                                                            0.0
                                                                        },
                                                                        continuation: placed.row
                                                                            != row,
                                                                        selected,
                                                                    },
                                                                )
                                                                        },
                                                                    );
                                                                geometry.cells.push(VisibleCell {
                                                                    area,
                                                                    origin: (
                                                                        placed.row,
                                                                        placed.index,
                                                                    ),
                                                                    continuation: placed.row != row,
                                                                    response,
                                                                });
                                                            }
                                                            if column < widths.len() {
                                                                blank_cell(
                                                                    ui,
                                                                    span_width(
                                                                        widths,
                                                                        column..widths.len(),
                                                                        gap,
                                                                    ),
                                                                    min_height,
                                                                    top_rule,
                                                                    palette.paper,
                                                                );
                                                            }
                                                        });
                                                })
                                        })
                                    });
                                    geometry.rows.push((row, response.rect()));
                                    if let (Some(rows), Some(window)) = (&mut virtual_rows, &window)
                                    {
                                        self.measure_row(ui, rows, window, row, response.rect().h);
                                    }
                                }
                            }
                            if let Some(virtual_rows) = &virtual_rows {
                                let trailing = virtual_rows.space(written, rows.len());
                                if trailing > 0.0 {
                                    ui.column().h(trailing);
                                }
                            }
                            ui.row().children(|ui| {
                                ui.column().w(rail).children(|_| {});
                                ui.column()
                                    .w(width)
                                    .h(if three_line { 2.0 } else { 1.0 })
                                    .bg(if three_line {
                                        palette.muted
                                    } else {
                                        palette.border
                                    })
                                    .children(|_| {});
                            });
                        });
                        if editable {
                            if state.grid.h > 0.0 {
                                for &(row, rect) in &geometry.rows {
                                    if rect.h < 1.0 {
                                        continue;
                                    }
                                    ui.key(("resize-row", row), |ui| {
                                        let active =
                                            row_drag.as_ref().is_some_and(|drag| drag.row == row);
                                        if row_handle(
                                            ui,
                                            rail,
                                            width,
                                            rect.bottom() - state.grid.y,
                                            active,
                                        ) && pressed
                                            && row_drag.is_none()
                                            && resize.is_none()
                                            && let Some((_, start)) = pointer
                                        {
                                            row_drag = Some(RowDrag {
                                                row,
                                                start,
                                                height: rect.h,
                                            });
                                            state.cell_drag = false;
                                            ui.request_repaint();
                                        }
                                    });
                                }
                            }
                            let mut edge = rail + gap;
                            for (column, &width) in widths.iter().enumerate() {
                                edge += width;
                                ui.key(("resize-column", column), |ui| {
                                    let active =
                                        resize.as_ref().is_some_and(|drag| drag.column == column);
                                    let height = state.grid.h.max(33.0);
                                    if column_handle(ui, edge, height, active, palette)
                                        && pressed
                                        && resize.is_none()
                                        && row_drag.is_none()
                                        && let Some((start, _)) = pointer
                                    {
                                        resize = Some(ColumnDrag {
                                            column,
                                            start,
                                            widths: widths.to_vec(),
                                        });
                                        state.cell_drag = false;
                                        ui.request_repaint();
                                    }
                                });
                                edge += gap;
                            }
                        }
                    });
                    geometry.grid = grid.rect();
                });
            };
            if width + rail > available + 0.5 {
                ui.scroll().flex_row().w_fill().pb(10).children(&mut draw);
            } else {
                draw(ui);
            }
            super::aligned(ui.column().w(width.min(available)).pt(8), alignment)
                .children(|ui| self.caption(ui, node));
        });
        if let Some(rows) = virtual_rows {
            self.cache_rows(ui, rows, geometry.grid);
        }
        let frame = self.content.viewport;
        let clip = frame.intersect(response.rect());
        if geometry.grid.h > 0.0 {
            self.mount_handle_anchor(super::block_handle_view::Anchor {
                left: (geometry.grid.x + rail).max(clip.x) - 22.0,
                top: geometry.grid.y.max(response.rect().y),
                first_line_height: None,
            });
        }
        let point = pointer
            .map(|(x, y)| {
                if state.cell_drag && !pressed && clip.h > 2.0 {
                    (x, y.clamp(clip.y + 1.0, clip.bottom() - 1.0))
                } else {
                    (x, y)
                }
            })
            .filter(|&(x, y)| clip.contains(x, y));
        let hovered_cell = point.and_then(|(x, y)| {
            geometry
                .cells
                .iter()
                .find(|cell| cell.response.rect().contains(x, y))
        });
        let hovered_row = point.and_then(|(x, y)| {
            geometry
                .rows
                .iter()
                .find_map(|(row, rect)| rect.contains(x, y).then_some(*row))
        });
        let hovered_column = hovered_cell
            .map(|cell| cell.area.columns.start)
            .or_else(|| {
                let (x, y) = point?;
                if y < geometry.grid.y - rail || y > geometry.grid.bottom() {
                    return None;
                }
                let mut edge = geometry.grid.x + rail + gap;
                widths.iter().position(|width| {
                    let left = edge;
                    edge += width + gap;
                    x >= left && x < edge
                })
            });
        if editable
            && resize.is_none()
            && row_drag.is_none()
            && let Some((x, y)) = point
            && let Some(cell) = hovered_cell
        {
            if pressed && cell.response.hovered() {
                if cell.in_padding(x, y) {
                    state.select(Selection::Cells, cell.area.clone(), shift);
                    state.cell_drag = true;
                } else {
                    state.selection = None;
                }
            } else if state.cell_drag
                && (down || released)
                && let Some(selection) = &mut state.selection
            {
                selection.head = cell.area.clone();
            }
        }
        let selection_changed = state.cell_drag && (down || released) || pressed || escape;
        if editable && state.selection.is_some() && self.editor.selection().is_some() {
            self.editor.select_table_structure();
            ui.request_repaint();
        }
        if released {
            state.cell_drag = false;
        }
        *self.table_cell_drag |= state.cell_drag && down;
        if editable
            && !state.dismissed
            && !state.cell_drag
            && resize.is_none()
            && row_drag.is_none()
            && self.form.is_none()
        {
            let explicit = state
                .selection
                .as_ref()
                .filter(|selection| layout.contains(&selection.area(), rows.len()));
            let active = explicit
                .map(|selection| {
                    let anchor = geometry.selection_anchor(selection, clip);
                    (selection.area(), selection.kind, anchor)
                })
                .or_else(|| {
                    let origin = caret?;
                    let cell = geometry
                        .cells
                        .iter()
                        .find(|cell| cell.origin == origin && !cell.continuation)?;
                    Some((
                        cell.area.clone(),
                        Selection::Caret,
                        Some(cell.response.rect()),
                    ))
                });
            if let Some((area, kind, Some(anchor))) = active {
                let toolbar = controls::show(
                    ui,
                    palette,
                    frame,
                    anchor.intersect(clip),
                    geometry.grid,
                    controls::Target {
                        area,
                        kind,
                        dimensions,
                        rows,
                        layout: &layout,
                        widths,
                        row_geometry: &geometry.rows,
                        font_size,
                        three_line,
                    },
                );
                state.toolbar = toolbar.rect;
                state.popup = toolbar.popup;
                if let Some(operation) = toolbar.operation {
                    if matches!(
                        operation,
                        TableEdit::DeleteTable
                            | TableEdit::DeleteRows(_)
                            | TableEdit::DeleteColumns(_)
                            | TableEdit::InsertRow(_)
                            | TableEdit::InsertColumn(_)
                            | TableEdit::Merge { .. }
                            | TableEdit::Split { .. }
                    ) {
                        state.selection = None;
                    }
                    self.apply_table_edit(operation);
                }
            } else {
                state.toolbar = Rect::default();
                state.popup = false;
            }
        }
        if released && let Some(drag) = resize.take() {
            if let Some((x, _)) = pointer
                && (x - drag.start).abs() >= 2.0
            {
                let widths = drag
                    .widths_at(x, adjacent)
                    .into_iter()
                    .map(persisted_width)
                    .collect();
                self.apply_table_edit(TableEdit::ResizeColumns(widths));
            }
            ui.request_repaint();
        }
        if released && let Some(drag) = row_drag.take() {
            if let Some((_, y)) = pointer
                && drag.moved(y)
            {
                self.apply_table_edit(TableEdit::ResizeRows {
                    rows: drag.row..drag.row + 1,
                    height: drag.height_at(y).round() as u16,
                });
            }
            ui.request_repaint();
        }
        let row_heights: Vec<_> = geometry
            .rows
            .iter()
            .filter(|(_, rect)| rect.h > 1.0)
            .map(|&(row, rect)| (row, rect.h))
            .collect();
        if resize.is_some()
            || row_drag.is_some()
            || selection_changed
            || state.hovered_row != hovered_row
            || state.hovered_column != hovered_column
            || state.row_heights != row_heights
        {
            ui.request_repaint();
        }
        state.hovered_row = hovered_row;
        state.hovered_column = hovered_column;
        state.row_heights = row_heights;
        state.bounds = response.rect();
        state.grid = geometry.grid;
        ui.local_mut(resize_key, || None, |value| *value = resize);
        ui.local_mut(row_drag_key, || None, |value| *value = row_drag);
        ui.local_mut("table-interaction", Interaction::default, |value| {
            *value = state
        });
    }

    fn apply_table_edit(&mut self, operation: TableEdit) {
        *self.action = Some(RichAction::Table {
            index: self.index,
            path: self.path.clone(),
            operation,
        });
    }

    fn draw_table_cell(
        &mut self,
        ui: &mut Ui<'_>,
        cell: &Value,
        placed: &Placed,
        depth: usize,
        frame: CellFrame,
    ) -> Response {
        let palette = self.content.palette;
        let header = kind(cell) == "tableHeader";
        let standard = !self.content.three_line_tables;
        let fill = (!header && standard)
            .then(|| parse_color(attr(cell, "background")))
            .flatten();
        let surface = fill.unwrap_or(if header && standard {
            palette.code
        } else {
            palette.paper
        });
        ui.column()
            .w(frame.width)
            .pt(frame.top_rule)
            .children(|ui| {
                let (_, response) = ui.stack().w_fill().h_fill().children_with_response(|ui| {
                    let cell_view = ui
                        .column()
                        .w_fill()
                        .h_fill()
                        .min_h(frame.min_height)
                        .px(12)
                        .py(8)
                        .gap(6)
                        .bg(surface);
                    let cell_view = match attr(cell, "verticalAlign") {
                        "middle" | "center" => cell_view.justify_center(),
                        "bottom" => cell_view.justify_end(),
                        _ => cell_view,
                    };
                    cell_view.children(|ui| {
                        if !frame.continuation {
                            self.table_cell(ui, cell, placed, depth, fill.is_some());
                        }
                    });
                    if frame.selected {
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .bg(palette.accent.alpha(0.15))
                            .border(1, palette.accent.alpha(0.4))
                            .children(|_| {});
                    }
                });
                response
            })
    }

    fn table_cell(
        &mut self,
        ui: &mut Ui<'_>,
        cell: &Value,
        placed: &Placed,
        depth: usize,
        filled: bool,
    ) {
        let palette = self.content.palette;
        if filled {
            self.content.palette.ink = Color::hex(0x172033);
        }
        let align = attr(cell, "align");
        let align = if align.is_empty() {
            attr(cell, "textAlign")
        } else {
            align
        };
        for (i, content) in children(cell).iter().enumerate() {
            ui.key(i, |ui| {
                self.path.extend([placed.row, placed.index, i]);
                if kind(content) == "paragraph" {
                    let paragraph_align = attr(content, "textAlign");
                    self.paragraph(
                        ui,
                        children(content),
                        self.content.presentation.size,
                        kind(cell) == "tableHeader",
                        if paragraph_align.is_empty() {
                            align
                        } else {
                            paragraph_align
                        },
                    );
                    let edit_label = if Form::can_edit_text(content) {
                        "编辑表格单元格"
                    } else {
                        "编辑单元格所在块的源码"
                    };
                    if !self.content.read_only
                        && !super::selection::supported(children(content))
                        && ui
                            .button(edit_label)
                            .icon(IconName::Edit)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip(edit_label)
                            .clicked()
                    {
                        self.open_form(
                            ui,
                            Form::text(self.block, self.raw, self.path.clone(), "编辑表格单元格"),
                        );
                    }
                } else {
                    self.node(ui, content, depth + 1);
                }
                self.path.truncate(self.path.len() - 3);
            });
        }
        self.content.palette = palette;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Caret,
    Cells,
    Row,
    Column,
    Table,
}

#[derive(Clone)]
struct CellSelection {
    kind: Selection,
    anchor: TableArea,
    head: TableArea,
}

impl CellSelection {
    fn area(&self) -> TableArea {
        let a = &self.anchor;
        let b = &self.head;
        TableArea {
            rows: a.rows.start.min(b.rows.start)..a.rows.end.max(b.rows.end),
            columns: a.columns.start.min(b.columns.start)..a.columns.end.max(b.columns.end),
        }
    }
}

#[derive(Clone, Default)]
struct Interaction {
    selection: Option<CellSelection>,
    cell_drag: bool,
    dismissed: bool,
    hovered_row: Option<usize>,
    hovered_column: Option<usize>,
    row_heights: Vec<(usize, f32)>,
    popup: bool,
    bounds: Rect,
    toolbar: Rect,
    grid: Rect,
}

impl Interaction {
    fn select(&mut self, kind: Selection, area: TableArea, extend: bool) {
        if extend
            && let Some(selection) = &mut self.selection
            && selection.kind == kind
        {
            selection.head = area;
        } else {
            self.selection = Some(CellSelection {
                kind,
                anchor: area.clone(),
                head: area,
            });
        }
        self.dismissed = false;
    }
}

#[derive(Default)]
struct Geometry {
    rows: Vec<(usize, Rect)>,
    cells: Vec<VisibleCell>,
    grid: Rect,
}

impl Geometry {
    fn selection_anchor(&self, selection: &CellSelection, viewport: Rect) -> Option<Rect> {
        if matches!(selection.kind, Selection::Cells | Selection::Column)
            && let Some(rect) = self.cells.iter().find_map(|cell| {
                let rect = cell.response.rect().intersect(viewport);
                (intersects(&cell.area, &selection.head) && rect.w > 1.0 && rect.h > 1.0)
                    .then_some(rect)
            })
        {
            return Some(rect);
        }
        self.rows.iter().find_map(|(row, rect)| {
            (selection.head.rows.contains(row) && rect.intersect(viewport).h > 1.0).then_some(*rect)
        })
    }
}

struct CellFrame {
    width: f32,
    min_height: f32,
    top_rule: f32,
    continuation: bool,
    selected: bool,
}

struct VisibleCell {
    area: TableArea,
    origin: (usize, usize),
    continuation: bool,
    response: Response,
}

impl VisibleCell {
    fn in_padding(&self, x: f32, y: f32) -> bool {
        let rect = self.response.rect();
        x < rect.x + 10.0
            || x >= rect.right() - 10.0
            || y < rect.y + 7.0
            || y >= rect.bottom() - 7.0
    }
}

fn selection_handle(
    ui: &mut Ui<'_>,
    label: &str,
    w: f32,
    h: f32,
    horizontal: bool,
    visible: bool,
    active: bool,
    palette: Palette,
) -> bool {
    let handle = ui.canvas(w, h).focusable().aria_label(label).paint(|p| {
        let response = p.response();
        let color = if active || response.hovered() || response.focused() {
            palette.accent
        } else if visible {
            palette.border
        } else {
            return;
        };
        let bounds = if label == "选择整个表格" {
            Rect::new(4.0, 4.0, (w - 7.0).max(1.0), h - 7.0)
        } else if horizontal {
            Rect::new(1.0, h - 14.0, (w - 2.0).max(1.0), 8.0)
        } else {
            Rect::new(w - 14.0, 1.0, 8.0, (h - 2.0).max(1.0))
        };
        p.rounded(bounds, 3.0, color);
    });
    if handle.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
        ui.tooltip(&handle, label);
    }
    if handle.clicked() {
        ui.request_repaint();
        return true;
    }
    false
}

#[derive(Clone)]
struct ColumnDrag {
    column: usize,
    start: f32,
    widths: Vec<f32>,
}

#[derive(Clone, Copy)]
struct RowDrag {
    row: usize,
    start: f32,
    height: f32,
}

impl RowDrag {
    fn moved(self, y: f32) -> bool {
        (y - self.start).abs() >= 3.0
    }

    fn height_at(self, y: f32) -> f32 {
        (self.height + y - self.start).clamp(24.0, 10_000.0)
    }
}

fn row_handle(ui: &mut Ui<'_>, left: f32, width: f32, boundary: f32, active: bool) -> bool {
    let response = ui
        .column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset(left, boundary - 3.0)
        .children(|ui| {
            ui.canvas(width, 6.0).aria_label("拖动调整行高").paint(|p| {
                if active || p.response().hovered() {
                    p.rect(Rect::new(0.0, 1.0, width, 4.0), Color::hex(0x22a06b));
                }
            })
        });
    if active || response.hovered() {
        ui.set_cursor(CursorIcon::ResizeVertical);
    }
    response.hovered()
}

impl ColumnDrag {
    fn widths_at(&self, x: f32, adjacent: bool) -> Vec<f32> {
        let mut widths = self.widths.clone();
        let column = widths[self.column];
        let neighbor = widths.get(self.column + 1).copied().filter(|_| adjacent);
        let mut min = 40.0_f32.min(column) - column;
        let mut max = 1800.0_f32.max(column) - column;
        if let Some(neighbor) = neighbor {
            min = min.max(neighbor - 1800.0_f32.max(neighbor));
            max = max.min(neighbor - 40.0_f32.min(neighbor));
        }
        let delta = (x - self.start).clamp(min, max);
        widths[self.column] += delta;
        if neighbor.is_some() {
            widths[self.column + 1] -= delta;
        }
        widths
    }
}

fn column_handle(ui: &mut Ui<'_>, edge: f32, height: f32, active: bool, palette: Palette) -> bool {
    let response = ui
        .column()
        .w(0)
        .h(0)
        .self_start()
        .justify_self_start()
        .offset((edge - 4.0).max(0.0), 0)
        .children(|ui| {
            ui.canvas(8.0, height)
                .aria_label("拖动调整列宽")
                .paint(|p| {
                    if active || p.response().hovered() {
                        p.rect(Rect::new(3.0, 0.0, 3.0, height), palette.accent);
                    }
                })
        });
    if active || response.hovered() {
        ui.set_cursor(CursorIcon::ResizeHorizontal);
    }
    response.hovered()
}

fn intersects(a: &TableArea, b: &TableArea) -> bool {
    a.rows.start < b.rows.end
        && b.rows.start < a.rows.end
        && a.columns.start < b.columns.end
        && b.columns.start < a.columns.end
}

fn full_area((rows, columns): (usize, usize)) -> TableArea {
    TableArea {
        rows: 0..rows,
        columns: 0..columns,
    }
}

fn complete_axis(boundaries: &[bool], index: usize) -> Range<usize> {
    let start = (0..=index).rev().find(|&i| boundaries[i]).unwrap_or(0);
    let end = (index + 1..boundaries.len())
        .find(|&i| boundaries[i])
        .unwrap_or(boundaries.len() - 1);
    start..end
}

#[derive(Clone)]
struct Placed {
    row: usize,
    index: usize,
    col: usize,
    span: usize,
    row_end: usize,
}

impl Placed {
    fn area(&self) -> TableArea {
        TableArea {
            rows: self.row..self.row_end,
            columns: self.col..self.col + self.span,
        }
    }
}

struct Layout {
    rows: Vec<Vec<Placed>>,
    widths: Vec<Option<f32>>,
    row_boundaries: Vec<bool>,
    column_boundaries: Vec<bool>,
    too_wide: bool,
    first_column_header: bool,
}

impl Layout {
    fn read(rows: &[Value]) -> Self {
        let mut active: Vec<Placed> = Vec::new();
        let mut widths: Vec<Option<f32>> = Vec::new();
        let mut row_boundaries = vec![true; rows.len() + 1];
        let mut column_boundaries = vec![true; MAX_COLUMNS + 1];
        let mut placed = Vec::with_capacity(rows.len());
        let mut too_wide = false;
        let mut first_column_header = true;
        for (row, value) in rows.iter().enumerate() {
            active.retain(|cell| cell.row_end > row);
            let mut occupied = [false; MAX_COLUMNS];
            for cell in &active {
                occupied[cell.col..cell.col + cell.span].fill(true);
            }
            let mut col = 0;
            for (index, cell) in children(value).iter().enumerate() {
                let span = cell["attrs"]["colspan"]
                    .as_u64()
                    .unwrap_or(1)
                    .clamp(1, MAX_COLUMNS as u64 + 1) as usize;
                let row_span = cell["attrs"]["rowspan"]
                    .as_u64()
                    .unwrap_or(1)
                    .clamp(1, (rows.len() - row) as u64) as usize;
                while col + span <= MAX_COLUMNS
                    && occupied[col..col + span].iter().any(|&taken| taken)
                {
                    col += 1;
                }
                if col + span > MAX_COLUMNS {
                    too_wide = true;
                    break;
                }
                if widths.len() < col + span {
                    widths.resize(col + span, None);
                }
                if col == 0 && kind(cell) != "tableHeader" {
                    first_column_header = false;
                }
                if let Some(hints) = cell["attrs"]["colwidth"].as_array() {
                    for (slot, hint) in widths[col..col + span].iter_mut().zip(hints) {
                        if let Some(width) = hint
                            .as_f64()
                            .filter(|width| width.is_finite() && *width > 0.0)
                        {
                            *slot = Some(slot.unwrap_or(0.0).max(width.clamp(20.0, 1800.0) as f32));
                        }
                    }
                }
                row_boundaries[row + 1..row + row_span].fill(false);
                column_boundaries[col + 1..col + span].fill(false);
                active.push(Placed {
                    row,
                    index,
                    col,
                    span,
                    row_end: row + row_span,
                });
                col += span;
            }
            if too_wide {
                break;
            }
            let mut cells = active.clone();
            cells.sort_unstable_by_key(|cell| cell.col);
            placed.push(cells);
        }
        if widths.is_empty() {
            widths.push(None);
        }
        column_boundaries.truncate(widths.len() + 1);
        Self {
            rows: placed,
            widths,
            row_boundaries,
            column_boundaries,
            too_wide,
            first_column_header,
        }
    }

    fn contains(&self, area: &TableArea, rows: usize) -> bool {
        area.rows.end <= rows && area.columns.end <= self.widths.len()
    }

    fn cells_in<'a>(&'a self, area: &'a TableArea) -> impl Iterator<Item = &'a Placed> {
        area.rows.clone().flat_map(move |row| {
            self.rows[row].iter().filter(move |cell| {
                (row == area.rows.start || cell.row == row) && intersects(&cell.area(), area)
            })
        })
    }
}

fn column_widths(hints: &[Option<f32>], available: f32, gap: f32) -> Vec<f32> {
    let remaining =
        available - hints.iter().flatten().sum::<f32>() - gap * (hints.len() + 1) as f32;
    let unset = hints.iter().filter(|width| width.is_none()).count().max(1);
    let fallback = (remaining / unset as f32).max(40.0);
    hints.iter().map(|hint| hint.unwrap_or(fallback)).collect()
}

fn span_width(widths: &[f32], columns: Range<usize>, gap: f32) -> f32 {
    let inner_gaps = columns.len().saturating_sub(1);
    widths[columns].iter().sum::<f32>() + inner_gaps as f32 * gap
}

fn persisted_width(width: f32) -> u16 {
    width.round().clamp(20.0, 1800.0) as u16
}

pub(super) fn row_min_height(row: &Value, font: f32) -> f32 {
    (row["attrs"]["height"]
        .as_f64()
        .unwrap_or((font * 1.5 + 16.0).into()) as f32)
        .clamp(24.0, 10000.0)
}

fn blank_cell(ui: &mut Ui<'_>, width: f32, height: f32, top: f32, paper: Color) {
    ui.column().w(width).pt(top).children(|ui| {
        ui.column()
            .w_fill()
            .h_fill()
            .min_h(height)
            .bg(paper)
            .children(|_| {});
    });
}
