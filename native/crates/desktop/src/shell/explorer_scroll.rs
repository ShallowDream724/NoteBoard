use cpui::{FontKind, Rect, Response, Style, Ui};
use noteboard_settings::TypographySettings;
use std::{ops::Range, time::Duration};

use crate::{Palette, tree::Tree};

const SCROLLBAR_WIDTH: f32 = 12.0;

pub(super) enum ExplorerGesture {
    Scroll(f32),
    Zoom { size: u32, anchor: f32 },
}

// Precision gestures arrive as many factors close to one. Carry the fractional
// size across frames, but never across a new gesture or an external size change.
#[derive(Default)]
struct PinchSize {
    size: f32,
    applied: u32,
    active: bool,
    last: Duration,
}

impl PinchSize {
    fn apply(&mut self, current: u32, factor: f32, discrete: bool, now: Duration) -> u32 {
        let range = TypographySettings::EXPLORER_FONT_RANGE;
        if discrete {
            *self = Self::default();
            let step = if factor > 1.0 { 1 } else { -1 };
            return current
                .saturating_add_signed(step)
                .clamp(*range.start(), *range.end());
        }
        if self.applied != current || now.saturating_sub(self.last) >= Duration::from_millis(300) {
            self.size = current as f32;
            self.applied = current;
            self.active = false;
        }
        self.last = now;
        self.size = (self.size * factor).clamp(*range.start() as f32, *range.end() as f32);
        // Ignore slight changes in finger spacing during a pan. A small dead
        // band at each half-pixel also prevents toggling between adjacent rows.
        let delta = (self.size - current as f32).abs();
        let threshold = if self.active {
            0.6
        } else {
            (current as f32 * 0.05).clamp(0.6, 1.0)
        };
        if delta >= threshold {
            self.active = true;
            self.applied = self.size.round() as u32;
        }
        self.applied
    }
}

/// Window the file tree by row index so locating a file can scroll to an unloaded UI row.
pub(super) struct ExplorerScroll {
    height: f32,
    row_height: f32,
    scroll: f32,
    total: f32,
    rows: Range<usize>,
}

impl ExplorerScroll {
    pub fn row_rect(&self, index: usize, width: f32, top: f32) -> Rect {
        let row_top = top + index as f32 * self.row_height - self.scroll;
        let start = row_top.max(top);
        let end = (row_top + self.row_height).min(top + self.height);
        Rect::new(0.0, start, width, (end - start).max(0.0))
    }

    pub fn scrollbar_rect(&self, width: f32, top: f32) -> Option<Rect> {
        (self.total > self.height)
            .then(|| Rect::new(width - SCROLLBAR_WIDTH, top, SCROLLBAR_WIDTH, self.height))
    }

    pub fn new(tree: &mut Tree, height: f32, row_height: f32) -> Self {
        let count = tree.rows.len();
        let total = count as f32 * row_height;
        if let Some(path) = &tree.locate
            && let Some(index) = tree.rows.iter().position(|row| &row.path == path)
        {
            let top = index as f32 * row_height;
            tree.scroll = tree.scroll.min(top).max(top + row_height - height);
            tree.locate = None;
        }
        let scroll = tree.scroll.clamp(0.0, (total - height).max(0.0));
        tree.scroll = scroll;
        let start = (scroll / row_height).floor() as usize;
        let end = ((scroll + height) / row_height).ceil() as usize;
        Self {
            height,
            row_height,
            scroll,
            total,
            rows: start.min(count)..end.min(count),
        }
    }

    pub fn show(
        &self,
        ui: &mut Ui<'_>,
        width: f32,
        font_size: u32,
        show_bar: bool,
        palette: Palette,
        mut row: impl FnMut(&mut Ui<'_>, usize),
    ) -> (Option<ExplorerGesture>, Response) {
        let max_scroll = (self.total - self.height).max(0.0);
        let mut drag = None;
        let (background, viewport) = ui
            .container(Style::stack().size(width, self.height).overflow_hidden())
            .children_with_response(|ui| {
                let background = ui
                    .canvas(width, self.height)
                    .focusable()
                    .aria_role(cpui::accesskit::Role::Tree)
                    .aria_label("文件列表")
                    .paint(|_| {});
                if self.rows.is_empty() {
                    ui.container(Style::column().px(12).py(8)).children(|ui| {
                        ui.text("空文件夹")
                            .font(FontKind::Custom(1))
                            .text_size(12)
                            .text_color(palette.tree_muted);
                    });
                }
                let offset = self.rows.start as f32 * self.row_height - self.scroll;
                ui.container(Style::column().w(width).offset(0.0, offset))
                    .children(|ui| {
                        for index in self.rows.clone() {
                            row(ui, index);
                        }
                    });
                if max_scroll > 0.0 {
                    let thumb = (self.height * self.height / self.total)
                        .clamp(12.0_f32.min(self.height), self.height);
                    let travel = (self.height - thumb).max(1.0);
                    let y = self.scroll / max_scroll * travel;
                    let bar = ui
                        .container(
                            Style::column()
                                .size(SCROLLBAR_WIDTH, self.height)
                                .offset(width - SCROLLBAR_WIDTH, 0.0),
                        )
                        .children(|ui| {
                            ui.canvas(SCROLLBAR_WIDTH, self.height).paint(|painter| {
                                if show_bar || painter.response().pressed() {
                                    let color = palette.tree_muted.alpha(0.65);
                                    painter.rounded(Rect::new(2.0, y, 6.0, thumb), 3.0, color);
                                }
                            })
                        });
                    if bar.pressed() {
                        ui.set_drag_cursor(cpui::CursorIcon::Default);
                    }
                    if (bar.pressed() || bar.clicked())
                        && let Some((_, y)) = ui.input().pointer
                    {
                        drag = Some((y - bar.rect().y - thumb * 0.5) / travel * max_scroll);
                    }
                }
                background
            });
        // CPUI also routes Windows MK_CONTROL wheel messages here, even when
        // the physical Ctrl key is up. Only the topmost pinch target receives it.
        let pinch = ui.pinch_on(&viewport);
        let input = ui.input();
        let wheel = input.scroll;
        let discrete = input.scroll_notches;
        let interrupted =
            drag.is_some() || input.pressed || input.secondary || (pinch.is_none() && wheel != 0.);
        let now = ui.elapsed();
        let began = input.scroll_began;
        let (zoom, zooming) = ui.local_mut("tree-pinch", PinchSize::default, |state| {
            if interrupted || began {
                *state = PinchSize::default();
            }
            let Some(pinch) = pinch.filter(|p| !interrupted && p.factor != 1.) else {
                return (None, false);
            };
            let size = state.apply(font_size, pinch.factor, discrete, now);
            let zoom = (size != font_size).then_some(ExplorerGesture::Zoom {
                size,
                anchor: pinch.center.1,
            });
            (zoom, discrete || state.active)
        });
        if zooming {
            return (zoom, background);
        }
        let next = drag
            .or_else(|| viewport.hovered().then(|| self.scroll + wheel))
            .map(|next| next.clamp(0.0, max_scroll))
            .filter(|next| *next != self.scroll)
            .map(ExplorerGesture::Scroll);
        (next, background)
    }
}
