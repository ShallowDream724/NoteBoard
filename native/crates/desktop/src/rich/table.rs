use super::{Draw, RichAction, attr, children, editing::Form, kind, parse_color};
use crate::Palette;
use cpui::{Color, CursorIcon, IconName, Key, Rect, Response, Ui};
use noteboard_document::{TableArea, TableAxisMoves, TableEdit};
use serde_json::Value;
use std::{ops::Range, sync::Arc};

#[path = "table_controls.rs"]
mod controls;
#[path = "table_handles.rs"]
mod handles;
pub(super) use controls::block_actions;

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;

const MAX_COLUMNS: usize = 256;
const RAIL: f32 = 22.0;
const CELL_PADDING: f32 = 8.0;

/// Table operations use visual columns. Semantic paths count source children,
/// so a merged cell can change both the row and the index of the target.
pub(super) fn edit_cell(table: &Value, operation: &TableEdit) -> Option<[usize; 2]> {
    let area = match operation {
        TableEdit::FormatCells { area, .. } | TableEdit::SetAlignment { area, .. }
        | TableEdit::SetVerticalAlignment { area, .. } | TableEdit::SetFill { area, .. }
        | TableEdit::Paste { area, .. } | TableEdit::Clear(area) => area,
        _ => return None,
    };
    let rows = children(table);
    let layout = Layout::read(rows.get(..area.rows.end.saturating_add(1).min(rows.len()))?);
    if !layout.contains(area, layout.rows.len()) {
        return None;
    }
    let cell = if matches!(operation, TableEdit::Paste { .. }) {
        layout.cells_in(area).next()
    } else {
        layout.cells_in(area).find(|cell| cell.is_within(area))
    }?;
    Some([cell.row, cell.index])
}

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
        let header_rule = children(&rows[0])
            .iter()
            .any(|cell| kind(cell) == "tableHeader");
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
        if state.selection.is_some() && self.editor.selection().is_some()
            && !state.cell_drag && state.axis_drag.is_none() && !state.request_focus
        {
            // A newly restored text selection supersedes the old grid selection.
            state.selection = None;
        }
        let resize_key = ("table-column-drag", self.version);
        let mut resize: Option<ColumnDrag> = ui.local(resize_key, || None);
        let row_drag_key = ("table-row-drag", self.version);
        let mut row_drag: Option<RowDrag> = ui.local(row_drag_key, || None);
        let input = ui.input();
        let pointer = input.pointer;
        let touch = input.touch;
        let on_toolbar = state.popup || pointer.is_some_and(|(x, y)| state.toolbar.contains(x, y));
        let (pressed, down, released, shift) =
            (input.pressed, input.down, input.released, input.shift);
        let escape = input.keys.contains(&Key::Escape);
        if input.cancel || escape {
            resize = None;
            row_drag = None;
            state.selection = None;
            state.cell_drag = false;
            state.press_cell = None;
            state.dismissed = true;
        }
        if pressed {
            state.press_cell = None;
            let outside = pointer.is_some_and(|(x, y)| {
                !state.bounds.contains(x, y) && !state.toolbar.contains(x, y)
                    && !state.rails.iter().any(|rail| rail.contains(x, y))
            });
            if !state.popup && outside {
                state.selection = None;
                state.dismissed = true;
            } else if !outside {
                state.dismissed = false;
            }
        }

        let style = self.content.table_style;
        let three_line = style.three_line();
        let gap = if three_line { 0.0 } else { 1.0 };
        let outline = palette
            .border
            .mix(palette.muted, if palette.dark { 0.16 } else { 0.13 });
        let stripe = palette
            .paper
            .mix(palette.code, if palette.dark { 0.4 } else { 0.65 });
        let row_fill = |origin: usize| {
            // A cell spanning several rows keeps the tint of its first row.
            let body_index = origin.saturating_sub(layout.header_rows.max(usize::from(header_rule)));
            if !three_line && rows.len() >= 4 && body_index % 2 == 1 {
                stripe
            } else {
                palette.paper
            }
        };
        let available = ui.available_width().max(1.0);
        let font_size = self.content.presentation.size;
        let width_key = (
            "column-measures",
            self.version,
            self.content.presentation.font_revision,
            font_size.to_bits(),
        );
        let measures = ui
            .local(width_key, || None::<Arc<Vec<ColumnMeasure>>>)
            .unwrap_or_else(|| {
                let measures = Arc::new(layout.measure_columns(ui, rows, font_size));
                ui.local_mut(width_key, || None, |value| *value = Some(measures.clone()));
                measures
            });
        let base_widths = column_widths(&layout.widths, &measures, available, gap);
        let adjacent = self.content.presentation.adjacent_columns;
        let dragged_widths = resize
            .as_ref()
            .zip(pointer)
            .map(|(drag, (x, _))| drag.widths_at(x, adjacent, &measures));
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
        let selected_area = state.selection.as_ref().map(CellSelection::area);
        let top_rule = |row: usize| {
            if !three_line {
                1.0
            } else if row == 0 {
                2.0
            } else if row == layout.header_rows {
                1.0
            } else if row < layout.header_rows
                && layout.rows[row - 1]
                    .iter()
                    .any(|cell| cell.span > 1 && cell.row_end == row)
            {
                1.0
            } else {
                0.0
            }
        };
        let widths_key = {
            use std::hash::{Hash, Hasher};
            let mut hash = std::hash::DefaultHasher::new();
            three_line.hash(&mut hash);
            self.content.note_layout.hash(&mut hash);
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
            .map(|rows| self.row_window(rows, 0.0, self.retained_row()));
        let ranges = window
            .as_ref()
            .map_or([0..rows.len(), 0..0], |window| window.ranges.clone());
        let mut horizontal_scroll = None;
        let mut over_row_resize = false;
        let mut over_column_resize = false;
        let (_, response) = ui.column().w_fill().children_with_response(|ui| {
            let mut draw = |ui: &mut Ui<'_>| {
                let table = super::aligned(ui.column().w(width), alignment);
                table.children(|ui| {
                    let (_, grid) = ui.stack().w_fill().children_with_response(|ui| {
                        let draw_rows = |ui: &mut Ui<'_>| {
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
                                        .map_or(self.row_inset, |(rows, window)| {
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
                                            let group_rule = three_line && row > 0 && row < layout.header_rows;
                                            let line_color = if group_rule {
                                                palette.border
                                            } else if three_line {
                                                palette.muted
                                            } else if row <= 1 && header_rule {
                                                outline
                                            } else {
                                                palette.border
                                            };
                                            ui.row()
                                                .w_fill()
                                                .items_stretch()
                                                .children_with_response(|ui| {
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
                                                                        row_fill(row),
                                                                    );
                                                                }
                                                                column = placed.col + placed.span;
                                                                let cell =
                                                                    &children(&rows[placed.row])
                                                                        [placed.index];
                                                                let area = placed.area();
                                                                let selected = selected_area
                                                                    .as_ref()
                                                                    .is_some_and(|area| placed.is_within(area));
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
                                                                        top_rule: if group_rule {
                                                                            if placed.row == row && layout.rows[row - 1].iter().any(|previous| {
                                                                                previous.span > 1 && previous.row_end == row
                                                                                    && placed.col < previous.col + previous.span
                                                                                    && previous.col < placed.col + placed.span
                                                                            }) {
                                                                                top_rule
                                                                            } else {
                                                                                0.0
                                                                            }
                                                                        } else if placed.row == row || three_line {
                                                                            top_rule
                                                                        } else {
                                                                            0.0
                                                                        },
                                                                        continuation: placed.row
                                                                            != row,
                                                                        selected,
                                                                        surface: row_fill(placed.row),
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
                                                                    row_fill(row),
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
                        };
                        if three_line {
                            ui.column().w_fill().children(draw_rows);
                        } else {
                            // Clip only the sheet. The resize handles straddle its edges.
                            ui.row()
                                .w(width)
                                .rounded(8)
                                .border(1, outline)
                                .overflow_hidden()
                                .children(|ui| ui.column().w_fill().children(draw_rows));
                        }
                        if editable {
                            if state.grid.h > 0.0 {
                                for &(row, rect) in &geometry.rows {
                                    if rect.h < 1.0 {
                                        continue;
                                    }
                                    ui.key(("resize-row", row), |ui| {
                                        let active =
                                            row_drag.as_ref().is_some_and(|drag| drag.row == row);
                                        let hovered = row_handle(
                                            ui,
                                            0.0,
                                            width,
                                            rect.bottom() - state.grid.y,
                                            active,
                                        );
                                        over_row_resize |= hovered;
                                        if hovered
                                            && pressed
                                            && !on_toolbar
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
                            let mut edge = gap;
                            for (column, &width) in widths.iter().enumerate() {
                                edge += width;
                                ui.key(("resize-column", column), |ui| {
                                    let active =
                                        resize.as_ref().is_some_and(|drag| drag.column == column);
                                    let height = state.grid.h.max(33.0);
                                    let hovered = column_handle(ui, edge, height, active, palette);
                                    over_column_resize |= hovered;
                                    if hovered
                                        && pressed
                                        && !on_toolbar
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
            if width > available + 0.5 {
                let (_, response) = ui
                    .scroll()
                    .flex_row()
                    .w_fill()
                    // The bar widens to 10 px under the pointer: keep its strip
                    // clear of the last row and of the caption below.
                    .scrollbar_gutter()
                    .children_with_response(&mut draw);
                horizontal_scroll = Some(response);
            } else {
                draw(ui);
            }
            // The placeholder sits where the caption will: clicking it opens
            // the editor without moving the rows below.
            let caption_gap = if self.content.note_layout { 14. } else { 6. };
            geometry.add_caption = super::aligned(
                ui.column().w(width.min(available)).pt(caption_gap),
                alignment,
            )
            .children(|ui| self.caption_or_add(ui, node, state.grid));
        });
        if let Some(rows) = virtual_rows {
            self.cache_rows(ui, rows, geometry.grid);
        }
        let frame = self.content.viewport;
        let clip = frame.intersect(response.rect());
        // A compact grid can end well before the document margin. Anchor the
        // gutter to its visible right edge, even when it scrolls horizontally.
        let mut rail_viewport = frame;
        let gutter = self.corner_inset();
        if gutter > 0. && geometry.grid.w > 0. {
            let right = geometry.grid.right().min(response.rect().right());
            self.block_markers.align(right + gutter, geometry.grid.y + 18.);
            // Keep the first row's selection rail inside the grid and leave
            // clicks on the adjacent markers to the marker buttons.
            let first_row = geometry.rows.first().filter(|(index, _)| *index == 0);
            if first_row.is_some_and(|(_, row)| pointer.is_some_and(|(_, y)| y < row.bottom())) {
                rail_viewport.w = (right - frame.x).clamp(0., frame.w);
            }
        }
        if geometry.grid.h > 0.0 {
            self.mount_handle_anchor(super::block_handle_view::Anchor {
                left: geometry.grid.x.max(clip.x) - 22.0,
                top: geometry.grid.y.max(response.rect().y),
                first_line_height: None,
            });
        }
        // Geometry alone also hits the cells underneath an open menu. Only
        // start a gesture on the table's layer; an existing drag may leave it.
        let table_press = pressed && response.pressed();
        let point = pointer
            .filter(|_| !pressed || table_press)
            .map(|(x, y)| {
                let visible = clip.intersect(geometry.grid);
                if state.cell_drag && !pressed && visible.h > 2.0 && visible.w > 2.0 {
                    (
                        x.clamp(visible.x + 1.0, visible.right() - 1.0),
                        y.clamp(visible.y + 1.0, visible.bottom() - 1.0),
                    )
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
        let handles = if editable && resize.is_none() && row_drag.is_none() && !state.cell_drag {
            handles::show(
                ui,
                &mut state,
                &geometry,
                &layout,
                widths,
                gap,
                clip,
                rail_viewport,
                palette,
                self.version,
                table_press && !self.editor.pointer_on_boundary(),
            )
        } else {
            handles::Outcome::default()
        };
        if let Some(operation) = handles.operation {
            self.apply_table_edit(operation);
        }
        if editable
            && !handles.owns_pointer
            && resize.is_none()
            && row_drag.is_none()
            && let Some((x, y)) = point
            && !state.toolbar.contains(x, y)
            && !state.popup
            && let Some(cell) = hovered_cell
        {
            if pressed || (released && state.press_cell.is_some()) {
                state.last_cell = Some(cell.origin);
            }
            if pressed {
                state.press_cell = Some(cell.area.clone());
                if cell.in_padding(x, y) {
                    state.select(Selection::Cells, cell.area.clone(), shift);
                    state.cell_drag = true;
                } else {
                    state.selection = None;
                }
            } else if (down || released)
                && !state.cell_drag
                && state
                    .press_cell
                    .as_ref()
                    .is_some_and(|area| area != &cell.area)
            {
                let anchor = state.press_cell.take().unwrap();
                state.select(Selection::Cells, anchor, shift);
                state.cell_drag = true;
            }
            if state.cell_drag
                && (down || released)
                && let Some(selection) = &mut state.selection
            {
                selection.head = cell.area.clone();
            }
        }
        let selection_changed = state.cell_drag && (down || released) || pressed || escape;
        if editable && state.selection.is_some() && self.editor.selection().is_some() {
            self.editor.clear_selection();
            ui.request_repaint();
        }
        if editable
            && !state.dismissed
            && !state.popup
            && self.form.is_none()
            && let Some(selection) = &state.selection
        {
            let area = selection.area();
            let owner = ui.key("table-selection-keyboard", |ui| {
                ui.canvas(0.0, 0.0)
                    .focusable()
                    .aria_label("表格选区")
                    .paint(|_| {})
            });
            if std::mem::take(&mut state.request_focus) {
                ui.focus(&owner);
            }
            if owner.focused() && layout.contains(&area, rows.len()) {
                let input = ui.input();
                let cut = input.keys.contains(&Key::Cut)
                    || input.shortcuts.contains(&cpui::Shortcut::command('x'));
                if cut
                    || input.keys.contains(&Key::Copy)
                    || input.shortcuts.contains(&cpui::Shortcut::command('c'))
                {
                    use noteboard_document::TableScope;
                    let scope = match selection.kind(dimensions) {
                        Selection::Table => TableScope::Table,
                        Selection::Row => TableScope::Row,
                        Selection::Column => TableScope::Column,
                        Selection::Caret | Selection::Cells => TableScope::Cells,
                    };
                    let copied = self
                        .content
                        .document
                        .table_clipboard_slice(self.index, &self.path, &area)
                        .map_err(|e| e.to_string())
                        .and_then(|(plain, nodes)| {
                            super::selection::clipboard::write_scope(
                                ui,
                                plain,
                                &nodes,
                                self.content.path,
                                Some(scope),
                            )
                        });
                    if let Err(message) = copied {
                        *self.action = Some(RichAction::Rejected(message));
                    } else if cut {
                        self.apply_table_edit(match scope {
                            TableScope::Table => TableEdit::DeleteTable,
                            TableScope::Row => TableEdit::DeleteRows(area.rows),
                            TableScope::Column => TableEdit::DeleteColumns(area.columns),
                            TableScope::Cells => TableEdit::Clear(area),
                        });
                        state.selection = None;
                    }
                } else if input.shortcuts.contains(&cpui::Shortcut::command('v'))
                    && input.preedit.is_empty()
                {
                    let plain = input.text.clone();
                    let anchor = noteboard_document::SemanticAnchor {
                        block_index: self.index,
                        path: self.path.clone(),
                        byte_in_value: 0,
                    };
                    let target = super::selection::clipboard::TableTarget {
                        index: self.index,
                        path: self.path.clone(),
                        area,
                        explicit: true,
                    };
                    *self.action = super::selection::clipboard::paste_at(
                        &mut self.editor.pending_paste,
                        ui,
                        self.content.document,
                        anchor.clone(),
                        anchor,
                        plain,
                        self.content.path,
                        Some(target),
                    );
                }
            }
        }
        if released {
            state.cell_drag = false;
            state.press_cell = None;
        }
        if editable && !touch {
            if down && row_drag.is_some() {
                ui.set_drag_cursor(CursorIcon::ResizeRow);
            } else if down && resize.is_some() {
                ui.set_drag_cursor(CursorIcon::ResizeColumn);
            } else if down && state.cell_drag {
                ui.set_drag_cursor(CursorIcon::Crosshair);
            } else if !on_toolbar && !handles.owns_pointer {
                if over_row_resize {
                    ui.set_cursor(CursorIcon::ResizeRow);
                } else if over_column_resize {
                    ui.set_cursor(CursorIcon::ResizeColumn);
                } else if point
                    .zip(hovered_cell)
                    .is_some_and(|((x, y), cell)| cell.in_padding(x, y))
                {
                    ui.set_cursor(CursorIcon::Crosshair);
                }
            }
        }
        if down
            && (state.cell_drag || handles.horizontal)
            && let Some(scroll) = &horizontal_scroll
            && let Some(metrics) = ui.scroll_metrics(scroll)
            && let Some((x, _)) = pointer
        {
            let margin = 40.0_f32.min(clip.w * 0.25);
            let delta = x - x.clamp(clip.x + margin, clip.right() - margin);
            if delta.abs() > 0.1 {
                ui.set_scroll_offset(
                    scroll,
                    (metrics.offset + delta.clamp(-14.0, 14.0)).clamp(0.0, metrics.max_offset()),
                );
                ui.request_repaint();
            }
        }
        *self.table_cell_drag |= (state.cell_drag || handles.scrolling) && down;
        if editable
            && !state.dismissed
            && !state.cell_drag
            && state.axis_drag.is_none()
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
                    let anchor = (selection.kind == Selection::Cells)
                        .then_some(state.last_cell)
                        .flatten()
                        .and_then(|origin| {
                            geometry
                                .cells
                                .iter()
                                .find(|cell| cell.origin == origin && !cell.continuation)
                                .map(|cell| cell.response.rect())
                        })
                        .or_else(|| geometry.selection_anchor(selection, clip, widths, gap, state.far_edge));
                    (selection.area(), selection.kind(dimensions), anchor)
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
                        version: self.version,
                        format: self.content.document.format(),
                        area,
                        kind,
                        dimensions,
                        rows,
                        layout: &layout,
                        widths,
                        row_geometry: &geometry.rows,
                        far_edge: state.far_edge,
                        font_size,
                        style,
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
        } else {
            state.toolbar = Rect::default();
            state.popup = false;
        }
        if released && let Some(drag) = resize.take() {
            if let Some((x, _)) = pointer
                && (x - drag.start).abs() >= 2.0
            {
                let widths = drag
                    .widths_at(x, adjacent, &measures)
                    .into_iter()
                    .map(|width| persisted_width(width + gap))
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
        if resize.is_some() || row_drag.is_some() || selection_changed {
            ui.request_repaint();
        }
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
        let style = self.content.table_style;
        let fill = (!header && style.shows_fill())
            .then(|| parse_color(attr(cell, "background")))
            .flatten()
            .map(|color| super::toolbar::screen_fill(color, palette));
        let surface = fill.unwrap_or_else(|| {
            if !style.three_line() && header {
                palette
                    .code
                    .mix(palette.accent, if palette.dark { 0.08 } else { 0.05 })
            } else {
                frame.surface
            }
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
                        .px(CELL_PADDING)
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
                            self.table_cell(ui, cell, placed, depth, fill);
                        }
                    });
                    if frame.selected {
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .bg(palette.selected)
                            .border(1, palette.accent.alpha(0.45))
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
        fill: Option<Color>,
    ) {
        let palette = self.content.palette;
        if let Some(surface) = fill {
            self.content.palette.paper = surface;
            self.content.palette.ink = super::toolbar::screen_ink(
                if palette.dark {
                    palette.ink
                } else {
                    Color::hex(0x172033)
                },
                surface,
            );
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
                    if self.content.note_layout
                        && !super::selection::supported(children(content))
                        && ui
                            .button(edit_label)
                            .icon(IconName::Edit)
                            .icon_only()
                            .ghost()
                            .small()
                            .disabled(self.content.read_only)
                            .tooltip(edit_label)
                            .clicked()
                        && !self.content.read_only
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

    fn kind(&self, dimensions: (usize, usize)) -> Selection {
        if self.area() == full_area(dimensions) {
            Selection::Table
        } else {
            self.kind
        }
    }
}

#[derive(Clone, Default)]
struct Interaction {
    request_focus: bool,
    // The selected rail stays on the edge where the gesture began.
    far_edge: bool,
    rails: [Rect; 3],
    last_rail_point: Option<((f32, f32), std::time::Instant)>,
    selection: Option<CellSelection>,
    cell_drag: bool,
    press_cell: Option<TableArea>,
    last_cell: Option<(usize, usize)>,
    dismissed: bool,
    axis_drag: Option<handles::Gesture>,
    popup: bool,
    bounds: Rect,
    toolbar: Rect,
    grid: Rect,
}

impl Interaction {
    fn select(&mut self, kind: Selection, area: TableArea, extend: bool) {
        self.request_focus = true;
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
    add_caption: Rect,
}

impl Geometry {
    fn selection_anchor(
        &self,
        selection: &CellSelection,
        viewport: Rect,
        widths: &[f32],
        gap: f32,
        far_edge: bool,
    ) -> Option<Rect> {
        if selection.kind == Selection::Column {
            let area = selection.area();
            let band = self.column_band(area.columns.clone(), widths, gap).intersect(viewport);
            let mut eligible = self.cells.iter().filter_map(|cell| {
                let rect = cell.response.rect().intersect(band);
                (rect.w > 1. && rect.h > 1. && area.contains_cell(&cell.area.rows, &cell.area.columns))
                    .then_some(Rect::new(band.x, rect.y, band.w, rect.h))
            });
            // The first editable cell may start below several levels of shared headers.
            let near = if far_edge { eligible.next_back() } else { eligible.next() };
            return near.or_else(|| {
                let y = if far_edge { band.bottom() - 1. } else { band.y };
                (band.w > 1. && band.h > 1.).then_some(Rect::new(band.x, y, band.w, 1.))
            });
        }
        if selection.kind == Selection::Row {
            let row = self.row_band(&selection.head.rows, viewport)
                .or_else(|| self.row_band(&selection.area().rows, viewport))?;
            let x = if far_edge { row.right() - 1. } else { row.x };
            return Some(Rect::new(x, row.y, 1., row.h));
        }
        if let Some(rect) = self.cells.iter().rev().find_map(|cell| {
            let rect = cell.response.rect().intersect(viewport);
            (intersects(&cell.area, &selection.head) && rect.w > 1.0 && rect.h > 1.0)
                .then_some(rect)
        }) {
            return Some(rect);
        }
        self.rows.iter().find_map(|(row, rect)| {
            (selection.head.rows.contains(row) && rect.intersect(viewport).h > 1.0).then_some(*rect)
        })
    }

    fn column_band(&self, span: Range<usize>, widths: &[f32], gap: f32) -> Rect {
        let x = self.grid.x + gap + widths[..span.start].iter().sum::<f32>()
            + gap * span.start as f32;
        Rect::new(x, self.grid.y, span_width(widths, span, gap), self.grid.h)
    }

    fn row_band(&self, span: &Range<usize>, clip: Rect) -> Option<Rect> {
        let mut visible = self.rows.iter().filter_map(|(row, bounds)| {
            let rect = bounds.intersect(clip);
            (span.contains(row) && rect.h > 0.).then_some(rect)
        });
        let first = visible.next()?;
        let last = visible.next_back().unwrap_or(first);
        let grid = self.grid.intersect(clip);
        Some(Rect::new(grid.x, first.y, grid.w, last.bottom() - first.y))
    }
}

struct CellFrame {
    width: f32,
    min_height: f32,
    top_rule: f32,
    continuation: bool,
    selected: bool,
    surface: Color,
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
    ui.column()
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
        })
        .hovered()
}

impl ColumnDrag {
    fn widths_at(&self, x: f32, adjacent: bool, measures: &[ColumnMeasure]) -> Vec<f32> {
        let mut widths = self.widths.clone();
        let column = widths[self.column];
        let neighbor = widths.get(self.column + 1).copied().filter(|_| adjacent);
        let mut min = measures[self.column].minimum.min(column) - column;
        let mut max = 10000.0_f32.max(column) - column;
        if let Some(neighbor) = neighbor {
            min = min.max(neighbor - 10000.0_f32.max(neighbor));
            max = max.min(neighbor - measures[self.column + 1].minimum.min(neighbor));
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
    ui.column()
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
        })
        .hovered()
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

#[derive(Clone)]
struct Placed {
    row: usize,
    index: usize,
    col: usize,
    span: usize,
    row_end: usize,
}

impl Placed {
    fn is_within(&self, area: &TableArea) -> bool {
        area.contains_cell(&(self.row..self.row_end), &(self.col..self.col + self.span))
    }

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
    row_moves: TableAxisMoves,
    column_moves: TableAxisMoves,
    too_wide: bool,
    first_column_header: bool,
    header_rows: usize,
}

#[derive(Clone, Copy)]
struct ColumnMeasure {
    minimum: f32,
    preferred: f32,
}

impl Layout {
    fn measure_columns(&self, ui: &Ui<'_>, rows: &[Value], size: f32) -> Vec<ColumnMeasure> {
        let minimum = (size * 1.8 + 2.0 * CELL_PADDING).max(40.0);
        // Large tables share the viewport without shaping offscreen rows.
        if rows.len() >= 100 || rows.len() * self.widths.len() >= 600 {
            return self
                .widths
                .iter()
                .map(|hint| ColumnMeasure {
                    minimum: if hint.is_none() {
                        minimum.max(size * 8.0)
                    } else {
                        minimum
                    },
                    preferred: 10_000.0,
                })
                .collect();
        }
        let mut measures = vec![
            ColumnMeasure {
                minimum,
                preferred: minimum.max(size * 8.0),
            };
            self.widths.len()
        ];
        let body = cpui::Font::new(cpui::FontKind::Custom(0), size);
        let mut spanning = Vec::new();
        for (row, cells) in self.rows.iter().enumerate() {
            for cell in cells.iter().filter(|cell| cell.row == row) {
                let node = &children(&rows[row])[cell.index];
                let desired = cell_measure(ui, node, body);
                if cell.span == 1 {
                    let column = &mut measures[cell.col];
                    column.minimum = column.minimum.max(desired.minimum);
                    column.preferred = column.preferred.max(desired.preferred);
                } else {
                    spanning.push((cell.col..cell.col + cell.span, desired));
                }
            }
        }
        // Only the missing width of a merged cell belongs to its column group.
        for (range, desired) in spanning {
            let columns = &mut measures[range];
            let minimum = columns.iter().map(|column| column.minimum).sum::<f32>();
            let preferred = columns.iter().map(|column| column.preferred).sum::<f32>();
            let extra_minimum = (desired.minimum - minimum).max(0.0) / columns.len() as f32;
            let extra_preferred = (desired.preferred - preferred).max(0.0) / columns.len() as f32;
            for column in columns {
                column.minimum += extra_minimum;
                column.preferred = column.minimum.max(column.preferred + extra_preferred);
            }
        }
        measures
    }

    fn read(rows: &[Value]) -> Self {
        let mut active: Vec<Placed> = Vec::new();
        let mut widths: Vec<Option<f32>> = Vec::new();
        let mut row_boundaries = vec![true; rows.len() + 1];
        let mut column_boundaries = vec![true; MAX_COLUMNS + 1];
        let (mut row_groups, mut column_groups) = (Vec::new(), Vec::new());
        let mut placed = Vec::with_capacity(rows.len());
        let mut too_wide = false;
        let mut first_column_header = true;
        let mut leading_headers = true;
        let mut header_rows = 0;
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
                            *slot =
                                Some(slot.unwrap_or(0.0).max(width.clamp(20.0, 10000.0) as f32));
                        }
                    }
                }
                row_boundaries[row + 1..row + row_span].fill(false);
                column_boundaries[col + 1..col + span].fill(false);
                if row_span > 1 {
                    row_groups.push(row..row + row_span);
                }
                if span > 1 {
                    column_groups.push(col..col + span);
                }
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
            if leading_headers {
                leading_headers = !cells.is_empty() && cells.iter().all(|cell| {
                    kind(&children(&rows[cell.row])[cell.index]) == "tableHeader"
                });
                if leading_headers && cells.iter().all(|cell| cell.row_end == row + 1) {
                    header_rows = row + 1;
                }
            }
            placed.push(cells);
        }
        if widths.is_empty() {
            widths.push(None);
        }
        column_boundaries.truncate(widths.len() + 1);
        Self {
            row_moves: TableAxisMoves::new(rows.len(), row_groups),
            column_moves: TableAxisMoves::new(widths.len(), column_groups),
            rows: placed,
            widths,
            row_boundaries,
            column_boundaries,
            too_wide,
            first_column_header,
            header_rows,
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

fn cell_measure(ui: &Ui<'_>, cell: &Value, body: cpui::Font) -> ColumnMeasure {
    let header = kind(cell) == "tableHeader";
    let mut preferred = 0.0_f32;
    let mut minimum = 0.0_f32;
    for block in children(cell) {
        let mut text = String::new();
        let bold = cell_text(block, &mut text);
        let font = if header || bold { body.bold() } else { body };
        for line in text.lines() {
            let width = ui.measure_text(font, line);
            preferred = preferred.max(width);
            if line.chars().take(9).count() <= 8 {
                minimum = minimum.max(width);
            } else {
                for token in line
                    .split_whitespace()
                    .filter(|token| token.len() <= 10 && token.is_ascii())
                {
                    minimum = minimum.max(ui.measure_text(font, token));
                }
            }
        }
    }
    let inset = 2.0 * CELL_PADDING + 2.0;
    ColumnMeasure {
        minimum: minimum.ceil() + inset,
        preferred: preferred.ceil() + inset,
    }
}

fn cell_text(node: &Value, text: &mut String) -> bool {
    if let Some(value) = node["text"].as_str() {
        text.push_str(value);
        return node["marks"]
            .as_array()
            .is_some_and(|marks| marks.iter().any(|mark| kind(mark) == "bold"));
    } else if kind(node) == "hardBreak" {
        text.push('\n');
    }
    let mut bold = false;
    for child in children(node) {
        bold |= cell_text(child, text);
    }
    bold
}

fn column_widths(hints: &[Option<f32>], measures: &[ColumnMeasure], available: f32, gap: f32) -> Vec<f32> {
    let mut widths: Vec<_> = hints
        .iter()
        .zip(measures)
        .map(|(hint, measure)| {
            hint.map_or(measure.minimum, |hint| (hint - gap).max(measure.minimum))
        })
        .collect();
    let gaps = gap * (hints.len() + 1) as f32;
    let available = available - gaps - widths.iter().sum::<f32>();
    let room = hints
        .iter()
        .zip(measures)
        .filter(|(hint, _)| hint.is_none())
        .map(|(_, measure)| measure.preferred - measure.minimum)
        .sum::<f32>();
    if available > 0.0 && room > 0.0 {
        let fraction = (available / room).min(1.0);
        for ((width, hint), measure) in widths.iter_mut().zip(hints).zip(measures) {
            if hint.is_none() {
                *width += (measure.preferred - measure.minimum) * fraction;
            }
        }
    }
    widths
}

fn span_width(widths: &[f32], columns: Range<usize>, gap: f32) -> f32 {
    let inner_gaps = columns.len().saturating_sub(1);
    widths[columns].iter().sum::<f32>() + inner_gaps as f32 * gap
}

fn persisted_width(width: f32) -> u16 {
    width.round().clamp(20.0, 10000.0) as u16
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
