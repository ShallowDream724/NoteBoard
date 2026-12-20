use super::{Geometry, Interaction, Layout, RAIL, Selection, full_area};
use crate::Palette;
use cpui::{CursorIcon, Key, Place, Rect, Ui};
use noteboard_document::{TableArea, TableEdit};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Gesture {
    version: u64,
    axis: Selection,
    index: usize,
    origin: (f32, f32),
    moving: bool,
    selecting: bool,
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
        partial: bool,
    ) -> (bool, bool) {
        let r = self.target;
        let label = if self.axis == Selection::Row {
            "选择整行"
        } else {
            "选择整列"
        };
        ui.key(label, |ui| {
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
                            if partial {
                                "移动前需选中完整的合并范围"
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

fn column_rail(index: usize, column: Rect, grid: Rect, outer: Rect, y: f32, geometry: &Geometry) -> Rail {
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
    let Some((x, y)) = input.pointer else {
        if !down {
            state.axis_drag = None;
        }
        return result;
    };
    let grid = geometry.grid.intersect(clip);
    if grid.w <= 1.0 || grid.h <= 1.0 || geometry.rows.is_empty() {
        return result;
    }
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
    let source = |state: &Interaction, axis, index| {
        state
            .selection
            .as_ref()
            .filter(|selection| selection.kind == axis)
            .map(|selection| {
                let area = selection.area();
                if axis == Selection::Row {
                    area.rows
                } else {
                    area.columns
                }
            })
            .filter(|span| span.contains(&index) && span.end < ranges(axis).len())
            .unwrap_or(index..index + 1)
    };
    let movable = |axis, span: &Range<usize>| {
        let bounds = ranges(axis);
        bounds[span.start] && bounds[span.end] && span.len() + 1 < bounds.len()
    };
    if state.axis_drag.is_none() {
        let mut start = None;
        if near || lingering {
            for rail in rails {
                let span = source(state, rail.axis, rail.index);
                let bounds = ranges(rail.axis);
                let partial = !bounds[span.start] || !bounds[span.end];
                let can_move = movable(rail.axis, &span);
                let (rail_pressed, activated) = rail.paint(ui, palette, can_move, partial);
                if lingering {
                    continue;
                }
                result.owns_pointer |= rail.target.contains(x, y);
                if pressed && (rail_pressed || table_press) && rail.target.contains(x, y) {
                    start = Some((rail.axis, rail.index, shift || !can_move));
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
                start = Some((Selection::Row, row_index, true));
            } else if near && x >= grid.x && x < grid.right() && (y < grid.y || y >= grid.bottom())
            {
                start = Some((Selection::Column, col, true));
            }
        }
        if let Some((axis, index, selecting)) = start {
            state.axis_drag = Some(Gesture {
                version,
                axis,
                index,
                origin: (x, y),
                moving: false,
                selecting,
            });
            if selecting {
                state.select(axis, area(axis, index..index + 1, layout), shift);
            }
            ui.request_repaint();
        }
    }
    let Some(mut drag) = state.axis_drag.take() else {
        return result;
    };
    result.owns_pointer = true;
    drag.moving |= (x - drag.origin.0).hypot(y - drag.origin.1) >= 4.0;
    let axis = drag.axis;
    let bounds = ranges(axis);
    let source = source(state, axis, drag.index);
    let (index, coordinate, low, high) = if axis == Selection::Row {
        (row_index, y, row.y, row.bottom())
    } else {
        (col, x, column.x, column.right())
    };
    if drag.selecting {
        state.select(axis, area(axis, index..index + 1, layout), true);
        if mouse_down {
            ui.set_drag_cursor(CursorIcon::Crosshair);
        }
    } else if drag.moving {
        let raw = index + usize::from(coordinate > (low + high) * 0.5);
        let boundary = if bounds[raw] {
            raw
        } else if raw > drag.index {
            (raw..bounds.len()).find(|&i| bounds[i]).unwrap()
        } else {
            (0..raw).rev().find(|&i| bounds[i]).unwrap()
        };
        let valid = movable(axis, &source) && !(source.start..=source.end).contains(&boundary);
        if mouse_down {
            ui.set_drag_cursor(if valid {
                CursorIcon::Grabbing
            } else {
                CursorIcon::NotAllowed
            });
        }
        if valid {
            let edge = if axis == Selection::Row {
                geometry.rows.iter().find_map(|(r, b)| {
                    if *r == boundary {
                        Some(b.y)
                    } else if *r + 1 == boundary {
                        Some(b.bottom())
                    } else {
                        None
                    }
                })
            } else {
                Some(
                    geometry.grid.x
                        + gap
                        + widths[..boundary].iter().sum::<f32>()
                        + gap * boundary as f32,
                )
            };
            if let Some(edge) = edge {
                let guide = if axis == Selection::Row {
                    Rect::new(grid.x, edge - 1.5, grid.w, 3.0)
                } else {
                    Rect::new(edge - 1.5, grid.y, 3.0, grid.h)
                };
                let guide = guide.intersect(clip);
                if guide.w > 0.0 && guide.h > 0.0 {
                    ui.decorative_overlay(
                        Place::At(guide.x, guide.y),
                        cpui::Style::column()
                            .w(guide.w)
                            .h(guide.h)
                            .bg(palette.accent)
                            .rounded(2),
                    );
                }
            }
            if released {
                let start = if boundary < source.start {
                    boundary
                } else {
                    boundary - source.len()
                };
                state.select(axis, area(axis, start..start + source.len(), layout), false);
                result.operation = Some(if axis == Selection::Row {
                    TableEdit::MoveRows {
                        rows: source,
                        boundary,
                    }
                } else {
                    TableEdit::MoveColumns {
                        columns: source,
                        boundary,
                    }
                });
            }
        }
    } else if released {
        state.select(axis, area(axis, drag.index..drag.index + 1, layout), shift);
    } else if mouse_down {
        ui.set_drag_cursor(if source.len() + 1 < bounds.len() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Pointer
        });
    }
    result.scrolling = drag.moving && axis == Selection::Row;
    result.horizontal = drag.moving && axis == Selection::Column;
    if down && !released {
        state.axis_drag = Some(drag);
    }
    ui.request_repaint();
    result
}
