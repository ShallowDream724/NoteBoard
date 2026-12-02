use cpui::{Font, Key, Painter, Rect, Sizing, Ui, accesskit};
use noteboard_office::{DelimitedTable, Summary, column_label};
use std::ops::Range;

const GUTTER: f32 = 58.;
const COLUMN: f32 = 158.;
const ROW: f32 = 27.;
const TRACK: f32 = 12.;
const GRID_FONT: Font = Font::ui(13.);

#[derive(Default)]
pub(super) struct Grid {
    top: f32,
    left: f32,
    drag: Option<Drag>,
    window: Option<Window>,
    focus: bool,
    reveal: Option<(usize, usize)>,
}

struct Drag {
    vertical: bool,
    grip: f32,
}

struct Window {
    rows: Range<usize>,
    columns: Range<usize>,
    excerpts: Vec<(u32, Vec<Excerpt>)>,
}

struct Excerpt {
    text: String,
    truncated: bool,
    missing: bool,
}

#[derive(Clone, Copy)]
struct Axis {
    origin: f32,
    length: f32,
    unit: f32,
    count: usize,
    visible: usize,
}

#[derive(Clone, Copy)]
struct Viewport {
    width: f32,
    height: f32,
    rows: Axis,
    columns: Axis,
}

impl Grid {
    pub(super) fn invalidate(&mut self) {
        self.window = None;
    }

    pub(super) fn focus_next_frame(&mut self) {
        self.focus = true;
    }

    pub(super) fn reveal_next_frame(&mut self, cell: Option<(usize, usize)>) {
        self.reveal = cell;
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        table: &DelimitedTable,
        height: f32,
        mut selection: Option<(usize, usize)>,
        jump: Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let summary = table.summary();
        let width = ui.available_width().max(1.);
        let input = ui.input();
        let pointer = input.pointer;
        let pressed = input.pressed;
        let down = input.down;
        let held = input.command;
        let (dx, dy) = if input.shift && input.scroll_x == 0. {
            (input.scroll, 0.)
        } else {
            (input.scroll_x, input.scroll)
        };
        let keys = [
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::WordLeft,
            Key::WordRight,
            Key::Home,
            Key::End,
            Key::Enter,
            Key::Escape,
            Key::Copy,
            Key::PageUp,
            Key::PageDown,
        ];
        let mut actual = Viewport::new(width, height, summary);
        let response = ui
            .canvas(Sizing::FILL, height)
            .keys(&keys)
            .aria_role(accesskit::Role::Grid)
            .aria_label(format_args!(
                "数据表格，{} 行 {} 列",
                summary.rows, summary.columns
            ))
            .paint(|p| {
                let (w, _) = p.size();
                if w > 0. {
                    actual = Viewport::new(w, height, summary);
                }
                let canvas = p.response();
                let local = pointer.map(|(x, y)| (x - canvas.rect().x, y - canvas.rect().y));
                if let Some(cell) = jump {
                    selection = Some(cell);
                }
                if let Some(cell) = jump.or(self.reveal.take()) {
                    self.reveal(actual, cell);
                }
                if canvas.hovered() {
                    self.left += dx;
                    self.top += dy;
                    if pressed && let Some((x, y)) = local {
                        selection = self.press(actual, x, y).or(selection);
                    }
                }
                if let (Some(drag), Some((x, y))) = (&self.drag, local)
                    && (down || pressed)
                {
                    if drag.vertical {
                        self.top = actual.rows.drag_to(y, drag.grip);
                    } else {
                        self.left = actual.columns.drag_to(x, drag.grip);
                    }
                }
                if !down && !pressed {
                    self.drag = None;
                }
                self.top = self.top.clamp(0., actual.rows.max_offset());
                self.left = self.left.clamp(0., actual.columns.max_offset());
                self.paint(p, actual, table, selection);
            });
        if jump.is_some() || std::mem::take(&mut self.focus) {
            ui.focus(&response);
        }
        if ui.key_pressed_on(&response, Key::Escape) {
            return None;
        }
        if ui.key_pressed_on(&response, Key::Copy)
            && let Some((row, column)) = selection
            && let Some(cell) = table.cell(row, column)
            && !cell.missing
        {
            ui.copy_text(cell.text);
        }
        let active =
            selection.unwrap_or((actual.rows.first(self.top), actual.columns.first(self.left)));
        let page = actual.rows.visible.max(1);
        for key in keys {
            if !ui.key_pressed_on(&response, key) {
                continue;
            }
            let (row, column) = active;
            let next = match key {
                Key::Up => (row.saturating_sub(1), column),
                Key::Down => ((row + 1).min(summary.rows - 1), column),
                Key::Left | Key::WordLeft => (row, column.saturating_sub(1)),
                Key::Right | Key::WordRight => (row, (column + 1).min(summary.columns - 1)),
                Key::Home => (if held { 0 } else { row }, 0),
                Key::End => (
                    if held { summary.rows - 1 } else { row },
                    summary.columns - 1,
                ),
                Key::PageUp => (row.saturating_sub(page), column),
                Key::PageDown => ((row + page).min(summary.rows - 1), column),
                Key::Enter if selection.is_none() => (row, column),
                _ => continue,
            };
            selection = Some(next);
            self.reveal(actual, next);
            ui.request_repaint();
            break;
        }
        selection
    }

    fn reveal(&mut self, viewport: Viewport, (row, column): (usize, usize)) {
        self.top = viewport.rows.reveal(self.top, row);
        self.left = viewport.columns.reveal(self.left, column);
    }

    fn press(&mut self, view: Viewport, x: f32, y: f32) -> Option<(usize, usize)> {
        if x >= view.width - TRACK && y >= ROW && y < view.height - TRACK {
            let (thumb, size) = view.rows.thumb(self.top);
            if size < view.rows.length {
                self.drag = Some(Drag {
                    vertical: true,
                    grip: if (thumb..thumb + size).contains(&y) {
                        y - thumb
                    } else {
                        size / 2.
                    },
                });
            }
            return None;
        }
        if y >= view.height - TRACK && x >= GUTTER && x < view.width - TRACK {
            let (thumb, size) = view.columns.thumb(self.left);
            if size < view.columns.length {
                self.drag = Some(Drag {
                    vertical: false,
                    grip: if (thumb..thumb + size).contains(&x) {
                        x - thumb
                    } else {
                        size / 2.
                    },
                });
            }
            return None;
        }
        let row = view.rows.at(self.top, y)?;
        let column = view.columns.at(self.left, x)?;
        Some((row, column))
    }

    fn paint(
        &mut self,
        p: &mut Painter<'_>,
        view: Viewport,
        table: &DelimitedTable,
        selection: Option<(usize, usize)>,
    ) {
        let theme = *p.theme();
        p.rect(Rect::new(0., 0., view.width, view.height), theme.surface);
        if view.columns.length == 0. || view.rows.length == 0. {
            return;
        }
        p.rect(
            Rect::new(0., 0., view.width, ROW.min(view.height)),
            theme.muted,
        );
        p.rect(
            Rect::new(0., ROW, GUTTER.min(view.width), view.rows.length),
            theme.muted,
        );
        label(
            p,
            "行",
            false,
            0.,
            0.,
            GUTTER.min(view.width),
            theme.muted_foreground,
        );
        let rows = view.rows.range(self.top);
        let columns = view.columns.range(self.left);
        if self
            .window
            .as_ref()
            .is_none_or(|window| window.rows != rows || window.columns != columns)
        {
            self.window = Some(Window {
                excerpts: table
                    .window(rows.clone(), columns.clone())
                    .into_iter()
                    .map(|row| {
                        let excerpts = row
                            .cells
                            .into_iter()
                            .map(|cell| Excerpt {
                                text: cell.text.into_owned(),
                                truncated: cell.truncated,
                                missing: cell.missing,
                            })
                            .collect();
                        (row.source_line, excerpts)
                    })
                    .collect(),
                rows: rows.clone(),
                columns: columns.clone(),
            });
        }
        let Some(window) = &self.window else { return };
        let cell_width = COLUMN.min(view.columns.length);
        for (offset, column) in columns.clone().enumerate() {
            let x = GUTTER + offset as f32 * COLUMN;
            label(
                p,
                &column_label(column),
                false,
                x,
                0.,
                cell_width,
                theme.muted_foreground,
            );
            p.rect(Rect::new(x - 1., 0., 1., view.height - TRACK), theme.border);
        }
        let cell_height = ROW.min(view.rows.length);
        for ((offset, row), (line, cells)) in rows.enumerate().zip(&window.excerpts) {
            let y = ROW + offset as f32 * ROW;
            p.rect(Rect::new(0., y - 1., view.width - TRACK, 1.), theme.border);
            label(
                p,
                &line.to_string(),
                false,
                0.,
                y,
                GUTTER,
                theme.muted_foreground,
            );
            for ((offset, column), cell) in columns.clone().enumerate().zip(cells) {
                let x = GUTTER + offset as f32 * COLUMN;
                if selection == Some((row, column)) {
                    p.rect(
                        Rect::new(x, y, cell_width - 1., cell_height - 1.),
                        theme.selection,
                    );
                }
                let (text, color) = if cell.missing {
                    ("·", theme.muted_foreground)
                } else {
                    (cell.text.as_str(), theme.foreground)
                };
                label(p, text, cell.truncated, x, y, cell_width, color);
            }
        }
        let (top, h) = view.rows.thumb(self.top);
        let (left, w) = view.columns.thumb(self.left);
        p.rect(
            Rect::new(view.width - TRACK, ROW, TRACK, view.rows.length),
            theme.muted,
        );
        p.rect(
            Rect::new(GUTTER, view.height - TRACK, view.columns.length, TRACK),
            theme.muted,
        );
        if h < view.rows.length {
            p.rounded(
                Rect::new(view.width - TRACK + 3., top, 6., h),
                3.,
                theme.border_strong,
            );
        }
        if w < view.columns.length {
            p.rounded(
                Rect::new(left, view.height - TRACK + 3., w, 6.),
                3.,
                theme.border_strong,
            );
        }
    }
}

fn label(
    p: &mut Painter<'_>,
    text: &str,
    more: bool,
    x: f32,
    y: f32,
    width: f32,
    color: cpui::Color,
) {
    let room = width - 14.;
    let first = text.split(['\r', '\n']).next().unwrap_or("");
    let more = more || first.len() < text.len();
    if !more && p.measure(GRID_FONT, first) <= room {
        p.text(GRID_FONT, (x + 7., y + 5.), first, color);
    } else {
        let room = room - p.measure(GRID_FONT, "…");
        if room <= 0. {
            return;
        }
        let mut ends: Vec<usize> = first.char_indices().map(|(byte, _)| byte).collect();
        ends.push(first.len());
        let fit = ends.partition_point(|&end| p.measure(GRID_FONT, &first[..end]) <= room);
        p.text(
            GRID_FONT,
            (x + 7., y + 5.),
            format_args!("{}…", &first[..ends[fit.saturating_sub(1)]]),
            color,
        );
    }
}

impl Viewport {
    fn new(width: f32, height: f32, data: Summary) -> Self {
        Self {
            width,
            height,
            rows: Axis::new(ROW, height - ROW - TRACK, ROW, data.rows, 128),
            columns: Axis::new(GUTTER, width - GUTTER - TRACK, COLUMN, data.columns, 64),
        }
    }
}

impl Axis {
    fn new(origin: f32, length: f32, unit: f32, count: usize, limit: usize) -> Self {
        let length = length.max(0.);
        let visible = ((length / unit) as usize).clamp(1, limit).min(count);
        Self {
            origin,
            length,
            unit,
            count,
            visible,
        }
    }

    fn max_offset(self) -> f32 {
        (self.count - self.visible) as f32 * self.unit
    }

    fn first(self, offset: f32) -> usize {
        (offset / self.unit) as usize
    }

    fn range(self, offset: f32) -> Range<usize> {
        let first = self.first(offset);
        first..first + self.visible
    }

    fn at(self, offset: f32, pointer: f32) -> Option<usize> {
        if !(self.origin..self.origin + self.length).contains(&pointer) {
            return None;
        }
        let item = self.first(pointer - self.origin);
        (item < self.visible).then_some(self.first(offset) + item)
    }

    fn reveal(self, offset: f32, item: usize) -> f32 {
        let first = self.first(offset);
        let visible = self.visible.max(1);
        let goal = if item < first {
            item
        } else {
            first.max((item + 1).saturating_sub(visible))
        };
        (goal as f32 * self.unit).min(self.max_offset())
    }

    fn thumb(self, offset: f32) -> (f32, f32) {
        let max = self.max_offset();
        if max == 0. {
            return (self.origin, self.length);
        }
        let size = (self.length * self.visible as f32 / self.count as f32)
            .max(20.)
            .min(self.length);
        (self.origin + offset / max * (self.length - size), size)
    }

    fn drag_to(self, position: f32, grip: f32) -> f32 {
        let travel = self.length - self.thumb(0.).1;
        if travel <= 0. {
            return 0.;
        }
        ((position - self.origin - grip) / travel).clamp(0., 1.) * self.max_offset()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};
    use noteboard_office::{Delimiter, parse_address};

    struct Pane {
        table: DelimitedTable,
        grid: Grid,
        selection: Option<(usize, usize)>,
        jump: Option<(usize, usize)>,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.selection = self
                .grid
                .ui(ui, &self.table, 280., self.selection, self.jump.take());
        }
    }

    #[test]
    fn grid_reveals_and_copies_a_far_cell_with_a_bounded_window() {
        let row = "x,".repeat(29);
        let mut source = format!("{row}x\r\n").repeat(99_999);
        source.push_str(&format!("{row}\"last\r\ncell\""));
        let target = parse_address("AD100000");
        let mut pane = Pane {
            table: DelimitedTable::open(source, Delimiter::Comma).unwrap(),
            grid: Grid::default(),
            selection: None,
            jump: target,
        };
        let mut context = Context::new(Theme::light());
        let mut display = Offscreen::new(650., 280., 1.).unwrap();
        context.frame(&mut display, &mut pane);
        assert_eq!(pane.selection, target);
        let window = pane.grid.window.as_ref().unwrap();
        assert_eq!(window.rows.end, 100_000);
        assert_eq!(window.columns.end, 30);
        assert!(window.rows.len() * window.columns.len() < 60);

        context.input.keys.push(Key::Copy);
        let result = context.frame(&mut display, &mut pane);
        assert_eq!(result.clipboard.as_deref(), Some("last\r\ncell"));
        context.input.keys.push(Key::Up);
        context.frame(&mut display, &mut pane);
        assert_eq!(pane.selection, Some((99_998, 29)));
    }
}
