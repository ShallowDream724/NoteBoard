use super::{Geometry, Interaction, Layout, RAIL, Selection, full_area};
use crate::Palette;
use cpui::{CursorIcon, Key, Place, Rect, Ui};
use noteboard_document::{TableArea, TableEdit};
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Gesture {
    version: u64,
    axis: Selection,
    source: Range<usize>,
    origin: (f32, f32),
    moving: bool,
    destinations: Arc<[usize]>,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub owns_pointer: bool,
    pub scrolling: bool,
    pub horizontal: bool,
    pub operation: Option<TableEdit>,
}

struct Rail {
    axis: Selection,
    index: usize,
    target: Rect,
    mark: Rect,
}

impl Rail {
    fn paint(
        &self,
        ui: &mut Ui<'_>,
        palette: Palette,
        movable: bool,
        selected: bool,
    ) -> (bool, bool) {
        let r = self.target;
        let label = if self.axis == Selection::Row {
            "选择整行"
        } else {
            "选择整列"
        };
        ui.key((label, selected), |ui| {
            ui.overlay(Place::At(r.x, r.y))
                .scroll_through()
                .w(r.w)
                .h(r.h)
                .children(|ui| {
                    let response = ui
                        .canvas(r.w, r.h)
                        .keys(&[Key::Space, Key::Enter])
                        .aria_role(cpui::accesskit::Role::Button)
                        .aria_label(label)
                        .paint(|p| {
                            let ink = if p.response().hovered() || p.response().focused() {
                                palette.accent
                            } else if selected {
                                palette.accent.alpha(0.74)
                            } else {
                                palette.border
                            };
                            p.rounded(self.mark, 3.0, ink);
                        });
                    if response.hovered() {
                        ui.set_cursor(if movable {
                            CursorIcon::Grab
                        } else {
                            CursorIcon::Pointer
                        });
                        ui.tooltip(
                            &response,
                            if selected && movable {
                                if self.axis == Selection::Row {
                                    "拖动选中行"
                                } else {
                                    "拖动选中列"
                                }
                            } else if selected {
                                "拖选完整分组后移动"
                            } else {
                                label
                            },
                        );
                    }
                    let activated = ui.key_pressed_on(&response, Key::Space)
                        || ui.key_pressed_on(&response, Key::Enter);
                    (response.pressed(), activated)
                })
        })
    }
}

fn area(axis: Selection, span: Range<usize>, layout: &Layout) -> TableArea {
    let mut area = full_area((layout.rows.len(), layout.widths.len()));
    if axis == Selection::Row {
        area.rows = span
    } else {
        area.columns = span
    }
    area
}

fn row_rail(index: usize, row: Rect, grid: Rect, outer: Rect, x: f32, full: Rect) -> Rail {
    let left = x <= grid.x + grid.w * 0.5;
    let outside = if left {
        grid.x - RAIL >= outer.x
    } else {
        grid.right() + RAIL <= outer.right()
    };
    let width = if outside { 16.0 } else { 6.0 };
    let x = match (left, outside) {
        (true, true) => grid.x - RAIL,
        (true, false) => grid.x,
        (false, true) => grid.right() + 6.0,
        (false, false) => {
            grid.right()
                - width
                - if grid.right() >= full.right() - 0.5 {
                    6.0
                } else {
                    0.0
                }
        }
    };
    let mark_width = if outside { 8.0 } else { 3.0 };
    let offset = if left == outside {
        width - mark_width
    } else {
        0.0
    };
    Rail {
        axis: Selection::Row,
        index,
        target: Rect::new(x, row.y, width, row.h),
        mark: Rect::new(offset, 1.0, mark_width, (row.h - 2.0).max(0.0)),
    }
}

fn column_rail(
    index: usize,
    column: Rect,
    grid: Rect,
    outer: Rect,
    y: f32,
    geometry: &Geometry,
) -> Rail {
    let top = y <= grid.y + grid.h * 0.5;
    let outside = if top {
        grid.y - RAIL >= outer.y
    } else {
        let below = Rect::new(column.x, grid.bottom() + 6., column.w, 8.);
        let overlap = below.intersect(geometry.add_caption);
        below.bottom() <= outer.bottom() && (overlap.w <= 0. || overlap.h <= 0.)
    };
    let (y, height, offset, ink) = match (top, outside) {
        (true, true) => (grid.y - RAIL, 16.0, 8.0, 8.0),
        (true, false) => (grid.y, 6.0, 0.0, 3.0),
        (false, true) => (grid.bottom() + 6.0, 8.0, 2.0, 4.0),
        (false, false) => (
            grid.bottom()
                - 6.0
                - if grid.bottom() >= geometry.grid.bottom() - 0.5 {
                    6.0
                } else {
                    0.0
                },
            6.0,
            2.0,
            4.0,
        ),
    };
    Rail {
        axis: Selection::Column,
        index,
        target: Rect::new(column.x, y, column.w, height),
        mark: Rect::new(1.0, offset, (column.w - 2.0).max(0.0), ink),
    }
}

fn destinations(layout: &Layout, axis: Selection, span: Range<usize>) -> Arc<[usize]> {
    let moves = if axis == Selection::Row {
        &layout.row_moves
    } else {
        &layout.column_moves
    };
    moves
        .destinations(span)
        .into_iter()
        .enumerate()
        .filter_map(|(index, allowed)| allowed.then_some(index))
        .collect()
}

impl Gesture {
    // Snap past an indivisible neighbouring group, but never jump back into
    // the source group when the pointer has left its parent.
    fn boundary(&self, raw: usize) -> Option<usize> {
        if raw > self.source.end {
            self.destinations
                .get(self.destinations.partition_point(|&b| b < raw))
                .copied()
        } else if raw < self.source.start {
            let end = self.destinations.partition_point(|&b| b <= raw);
            self.destinations[..end].last().copied()
        } else {
            None
        }
    }

    fn preview(
        &self,
        ui: &mut Ui<'_>,
        boundary: usize,
        geometry: &Geometry,
        widths: &[f32],
        gap: f32,
        clip: Rect,
        palette: Palette,
    ) {
        let row = self.axis == Selection::Row;
        let before = boundary < self.source.start;
        let (edge, size) = if row {
            let row_edge = |index| {
                geometry.rows.iter().find_map(|(r, rect)| {
                    if *r == index {
                        Some(rect.y)
                    } else if *r + 1 == index {
                        Some(rect.bottom())
                    } else {
                        None
                    }
                })
            };
            let Some(edge) = row_edge(boundary) else {
                return;
            };
            // Long selections can scroll their start out of the mounted row window.
            let size = row_edge(self.source.start)
                .zip(row_edge(self.source.end))
                .map(|(start, end)| end - start);
            (edge, size)
        } else {
            let edge = geometry.grid.x
                + widths[..boundary].iter().sum::<f32>()
                + gap * (boundary + 1) as f32;
            (
                edge,
                Some(super::span_width(widths, self.source.clone(), gap)),
            )
        };
        // Only inspect visible cells. Shared headers and row labels remain fixed.
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for cell in &geometry.cells {
            let span = if row {
                &cell.area.rows
            } else {
                &cell.area.columns
            };
            if span.start >= self.source.start && span.end <= self.source.end {
                let rect = cell.response.rect().intersect(clip);
                if rect.w > 0. && rect.h > 0. {
                    low = low.min(if row { rect.x } else { rect.y });
                    high = high.max(if row { rect.right() } else { rect.bottom() });
                }
            }
        }
        if low >= high {
            (low, high) = if row {
                (clip.x, clip.right())
            } else {
                (clip.y, clip.bottom())
            };
        }
        let band = |start, size| {
            let rect = if row {
                Rect::new(low, start, high - low, size)
            } else {
                Rect::new(start, low, size, high - low)
            };
            rect.intersect(clip)
        };
        if let Some(size) = size {
            let rect = band(if before { edge } else { edge - size }, size);
            if rect.w > 1. && rect.h > 1. {
                ui.decorative_overlay(
                    Place::At(rect.x, rect.y),
                    cpui::Style::column()
                        .size(rect.w, rect.h)
                        .rounded(4)
                        .bg(palette.accent.alpha(0.10))
                        .border(1., palette.accent.alpha(0.72)),
                );
            }
        }
        let guide = band(edge - 1.5, 3.);
        if guide.w > 0. && guide.h > 0. {
            ui.decorative_overlay(
                Place::At(guide.x, guide.y),
                cpui::Style::column()
                    .size(guide.w, guide.h)
                    .rounded(2)
                    .bg(palette.accent),
            );
        }
    }
}

fn selected_rail(
    state: &Interaction,
    geometry: &Geometry,
    layout: &Layout,
    grid: Rect,
    outer: Rect,
    widths: &[f32],
    gap: f32,
) -> Option<(Rail, Range<usize>)> {
    let selection = state.selection.as_ref()?;
    let area = selection.area();
    if !layout.contains(&area, layout.rows.len()) {
        return None;
    }
    let far = state.far_edge;
    match selection.kind {
        Selection::Row => {
            let row = geometry.row_band(&area.rows, grid)?;
            let x = if far { grid.right() } else { grid.x };
            Some((
                row_rail(area.rows.start, row, grid, outer, x, geometry.grid),
                area.rows,
            ))
        }
        Selection::Column => {
            let col = geometry
                .column_band(area.columns.clone(), widths, gap)
                .intersect(grid);
            let y = if far { grid.bottom() } else { grid.y };
            (col.w > 1.).then(|| {
                (
                    column_rail(area.columns.start, col, grid, outer, y, geometry),
                    area.columns,
                )
            })
        }
        _ => None,
    }
}

pub(super) fn show(
    ui: &mut Ui<'_>,
    state: &mut Interaction,
    geometry: &Geometry,
    layout: &Layout,
    widths: &[f32],
    gap: f32,
    clip: Rect,
    outer: Rect,
    palette: Palette,
    version: u64,
    table_press: bool,
) -> Outcome {
    let mut result = Outcome::default();
    let input = ui.input();
    let (pressed, released, down, shift) = (input.pressed, input.released, input.down, input.shift);
    let mouse_down = down && !released && !input.touch;
    if input.cancel
        || input.keys.contains(&Key::Escape)
        || state
            .axis_drag
            .as_ref()
            .is_some_and(|drag| drag.version != version)
    {
        state.axis_drag = None;
        return result;
    }
    state.rails = [Rect::default(); 3];
    let grid = geometry.grid.intersect(clip);
    if grid.w <= 1.0 || grid.h <= 1.0 || geometry.rows.is_empty() {
        if !down {
            state.axis_drag = None;
        }
        return result;
    }
    let selected = selected_rail(state, geometry, layout, grid, outer, widths, gap);
    let mut picked = None;
    if let Some((rail, span)) = &selected {
        let moving = state.axis_drag.is_some();
        let targets = if moving {
            Arc::default()
        } else {
            ui.local(
                (
                    "table-moves",
                    version,
                    rail.axis == Selection::Row,
                    span.clone(),
                ),
                || destinations(layout, rail.axis, span.clone()),
            )
        };
        let (hit, activated) = rail.paint(ui, palette, !targets.is_empty(), true);
        state.rails[0] = rail.target;
        if !moving && !state.popup {
            if pressed && hit {
                picked = Some((rail.axis, targets));
            } else if activated {
                state.request_focus = true;
                ui.request_repaint();
            }
        }
    }
    let Some((x, y)) = ui.input().pointer else {
        if !down {
            state.axis_drag = None;
        }
        return result;
    };
    if state.axis_drag.is_none()
        && (state.toolbar.contains(x, y)
            || geometry.add_caption.contains(x, y)
            || state.popup
            || !outer.contains(x, y))
    {
        return result;
    }
    let near = x >= grid.x - RAIL
        && x < grid.right() + RAIL
        && y >= grid.y - RAIL
        && y < grid.bottom() + 14.0;
    let row_margin = y >= grid.y
        && y < grid.bottom()
        && (x < grid.x || x >= grid.right())
        && x >= clip.x
        && x < clip.right();
    let mut lingering = false;
    let (x, y) = if near {
        state.last_rail_point = Some(((x, y), Instant::now()));
        (x, y)
    } else if state.axis_drag.is_none() && !row_margin {
        let Some((point, last)) = state.last_rail_point else {
            return result;
        };
        let Some(delay) = Duration::from_millis(450).checked_sub(last.elapsed()) else {
            state.last_rail_point = None;
            return result;
        };
        ui.request_repaint_after(delay);
        lingering = true;
        point
    } else {
        (x, y)
    };
    let yy = y.clamp(grid.y, grid.bottom() - 0.5);
    let i = geometry
        .rows
        .partition_point(|(_, rect)| rect.bottom() <= yy)
        .min(geometry.rows.len() - 1);
    let (row_index, row) = geometry.rows[i];
    let mut left = geometry.grid.x + gap;
    let xx = x.clamp(grid.x, grid.right() - 0.5);
    let col = widths
        .iter()
        .position(|width| {
            if xx < left + width + gap {
                return true;
            }
            left += width + gap;
            false
        })
        .unwrap_or(widths.len() - 1);
    let column = Rect::new(left, grid.y, widths[col], grid.h);
    let rails = [
        row_rail(
            row_index,
            row.intersect(grid),
            grid,
            outer,
            x,
            geometry.grid,
        ),
        column_rail(col, column.intersect(grid), grid, outer, y, geometry),
    ];
    let ranges = |axis| {
        if axis == Selection::Row {
            &layout.row_boundaries
        } else {
            &layout.column_boundaries
        }
    };
    if state.axis_drag.is_none() {
        let mut start = picked.map(|(axis, targets)| {
            let index = if axis == Selection::Row {
                row_index
            } else {
                col
            };
            (axis, index, Some(targets))
        });
        if near || lingering {
            for (slot, rail) in rails.into_iter().enumerate() {
                if let Some((active, span)) = &selected
                    && rail.axis == active.axis
                    && span.contains(&rail.index)
                {
                    result.owns_pointer |= active.target.contains(x, y);
                    continue;
                }
                let bounds = ranges(rail.axis);
                let can_move = bounds[rail.index] && bounds[rail.index + 1] && bounds.len() > 2;
                let (rail_pressed, activated) = rail.paint(ui, palette, can_move, false);
                state.rails[slot + 1] = rail.target;
                if lingering {
                    continue;
                }
                result.owns_pointer |= rail.target.contains(x, y);
                if pressed
                    && (rail_pressed || table_press)
                    && rail.target.contains(x, y)
                    && start.is_none()
                {
                    let targets = (can_move && !shift)
                        .then(|| destinations(layout, rail.axis, rail.index..rail.index + 1));
                    start = Some((rail.axis, rail.index, targets));
                } else if activated {
                    state.select(
                        rail.axis,
                        area(rail.axis, rail.index..rail.index + 1, layout),
                        shift,
                    );
                    ui.request_repaint();
                }
            }
        }
        if table_press && !lingering && start.is_none() {
            if row_margin {
                start = Some((Selection::Row, row_index, None));
            } else if near && x >= grid.x && x < grid.right() && (y < grid.y || y >= grid.bottom())
            {
                start = Some((Selection::Column, col, None));
            }
        }
        if let Some((axis, index, targets)) = start {
            state.far_edge = if axis == Selection::Row {
                x > grid.x + grid.w * 0.5
            } else {
                y > grid.y + grid.h * 0.5
            };
            let destinations = targets.filter(|_| !shift).unwrap_or_default();
            let source = selected
                .as_ref()
                .filter(|(rail, span)| rail.axis == axis && span.contains(&index))
                .map_or(index..index + 1, |(_, span)| span.clone());
            if destinations.is_empty() {
                state.select(axis, area(axis, index..index + 1, layout), shift);
            }
            state.axis_drag = Some(Gesture {
                version,
                axis,
                source,
                origin: (x, y),
                moving: false,
                destinations,
            });
            ui.request_repaint();
        }
    }
    let Some(mut drag) = state.axis_drag.take() else {
        return result;
    };
    result.owns_pointer = true;
    drag.moving |= (x - drag.origin.0).hypot(y - drag.origin.1) >= 4.0;
    let axis = drag.axis;
    let source = &drag.source;
    let (index, coordinate, low, high) = if axis == Selection::Row {
        (row_index, y, row.y, row.bottom())
    } else {
        (col, x, column.x, column.right())
    };
    if drag.destinations.is_empty() {
        state.select(axis, area(axis, index..index + 1, layout), true);
        if mouse_down {
            ui.set_drag_cursor(CursorIcon::Crosshair);
        }
    } else if drag.moving {
        let raw = index + usize::from(coordinate > (low + high) * 0.5);
        let boundary = drag.boundary(raw);
        if mouse_down {
            ui.set_drag_cursor(if boundary.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::NotAllowed
            });
        }
        if let Some(boundary) = boundary {
            drag.preview(ui, boundary, geometry, widths, gap, grid, palette);
            if released {
                let start = if boundary < source.start {
                    boundary
                } else {
                    boundary - source.len()
                };
                state.select(axis, area(axis, start..start + source.len(), layout), false);
                result.operation = Some(if axis == Selection::Row {
                    TableEdit::MoveRows {
                        rows: source.clone(),
                        boundary,
                    }
                } else {
                    TableEdit::MoveColumns {
                        columns: source.clone(),
                        boundary,
                    }
                });
            }
        }
    } else if released {
        state.select(axis, area(axis, source.clone(), layout), shift);
    } else if mouse_down {
        ui.set_drag_cursor(CursorIcon::Grabbing);
    }
    result.scrolling = drag.moving && axis == Selection::Row;
    result.horizontal = drag.moving && axis == Selection::Column;
    if down && !released {
        state.axis_drag = Some(drag);
    }
    ui.request_repaint();
    result
}
