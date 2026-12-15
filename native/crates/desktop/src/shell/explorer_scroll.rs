use cpui::{FontKind, Rect, Response, Style, Ui};
use std::ops::Range;

use crate::{Palette, tree::Tree};

const SCROLLBAR_WIDTH: f32 = 12.0;

pub(super) enum ExplorerGesture {
    Scroll(f32),
    Zoom(i32),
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
        let wheel = ui.input().scroll;
        if drag.is_none() && viewport.hovered() && ui.input().command && wheel != 0.0 {
            let step = if wheel < 0.0 { 1 } else { -1 };
            return (Some(ExplorerGesture::Zoom(step)), background);
        }
        let next = drag
            .or_else(|| viewport.hovered().then(|| self.scroll + wheel))
            .map(|next| next.clamp(0.0, max_scroll))
            .filter(|next| *next != self.scroll)
            .map(ExplorerGesture::Scroll);
        (next, background)
    }
}
