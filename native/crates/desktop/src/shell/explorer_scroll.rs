use cpui::{Rect, Style, Ui};
use std::ops::Range;

use crate::{Palette, tree::Tree};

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
        palette: Palette,
        mut row: impl FnMut(&mut Ui<'_>, usize),
    ) -> Option<f32> {
        let max_scroll = (self.total - self.height).max(0.0);
        let bar_width = if max_scroll > 0.0 { 8.0 } else { 0.0 };
        let row_width = (width - bar_width).max(1.0);
        let mut drag = None;
        let (_, viewport) = ui
            .container(
                Style::row()
                    .items_start()
                    .size(width, self.height)
                    .overflow_hidden(),
            )
            .children_with_response(|ui| {
                let offset = self.rows.start as f32 * self.row_height - self.scroll;
                ui.container(Style::column().w(row_width).offset(0.0, offset))
                    .children(|ui| {
                        for index in self.rows.clone() {
                            ui.key(index, |ui| row(ui, index));
                        }
                    });
                if max_scroll > 0.0 {
                    let thumb = (self.height * self.height / self.total)
                        .clamp(12.0_f32.min(self.height), self.height);
                    let travel = (self.height - thumb).max(1.0);
                    let y = self.scroll / max_scroll * travel;
                    let bar = ui.canvas(bar_width, self.height).paint(|painter| {
                        painter.rounded(
                            Rect::new(2.0, y, 4.0, thumb),
                            2.0,
                            palette.tree_muted.alpha(0.65),
                        );
                    });
                    if (bar.pressed() || bar.clicked())
                        && let Some((_, y)) = ui.input().pointer
                    {
                        drag = Some((y - bar.rect().y - thumb * 0.5) / travel * max_scroll);
                    }
                }
            });
        let next = drag
            .or_else(|| viewport.hovered().then(|| self.scroll + ui.input().scroll))?
            .clamp(0.0, max_scroll);
        (next != self.scroll).then_some(next)
    }
}
