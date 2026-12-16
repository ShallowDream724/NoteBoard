use super::{Draw, children, scroll::Heights};
use cpui::{Rect, Ui};
use noteboard_document::Document;
use serde_json::Value;
use std::{collections::HashMap, ops::Range};

#[cfg(test)]
#[path = "virtual_rows_tests.rs"]
mod tests;

const WINDOW_THRESHOLD: usize = 48;

#[derive(Default)]
pub(super) struct Cache {
    revision: u64,
    blocks: HashMap<usize, HashMap<Vec<usize>, Rows>>,
}

impl Cache {
    pub(super) fn sync(&mut self, document: &Document) {
        if self.revision == document.revision() {
            return;
        }
        self.blocks = std::mem::take(&mut self.blocks)
            .into_iter()
            .filter_map(|(start, rows)| {
                let start = document.rebase_source_byte(self.revision, start)?;
                let index = document
                    .block_slice()
                    .binary_search_by_key(&start, |block| block.range.start)
                    .ok()?;
                let node = document.block_slice()[index].node.as_ref()?;
                let rows = rows
                    .into_iter()
                    .filter(|(path, _)| {
                        path.iter()
                            .try_fold(node, |node, &index| children(node).get(index))
                            .is_some()
                    })
                    .collect();
                Some((start, rows))
            })
            .collect();
        self.revision = document.revision();
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    width: f32,
    font_size: f32,
    line_height: f32,
    font_revision: u64,
    detail: u64,
    kind: &'static str,
}

pub(super) struct Rows {
    layout: Layout,
    heights: Heights,
    inset: Option<f32>,
}

pub(super) struct Window {
    pub ranges: [Range<usize>; 2],
    pub inset: f32,
    anchor: Option<usize>,
}

impl Rows {
    pub(super) fn space(&self, from: usize, to: usize) -> f32 {
        (self.heights.before(to) - self.heights.before(from)) as f32
    }

    fn window(&self, top: f32, height: f32, fallback: f32, retained: Option<usize>) -> Window {
        let inset = self.inset.unwrap_or(fallback);
        let top = f64::from(top - inset);
        let height = f64::from(height);
        let len = self.heights.len();
        let margin = height * 0.55;
        let anchor = (top >= 0.0 && top < self.heights.before(len)).then(|| self.heights.slot(top));
        let visible = self.heights.slot(top - margin)..self.heights.slot(top + height + margin) + 1;
        let ranges = super::scroll::merge_ranges(
            visible,
            retained
                .filter(|&row| row < len)
                .map(|row| row.saturating_sub(2)..(row + 3).min(len)),
        );
        Window {
            ranges,
            inset,
            anchor,
        }
    }
}

impl Draw<'_, '_> {
    pub(super) fn windowed_rows(
        &mut self,
        width: f32,
        count: usize,
        detail: u64,
        kind: &'static str,
        estimate: impl FnMut(usize) -> f32,
    ) -> Option<Rows> {
        if count <= WINDOW_THRESHOLD {
            return None;
        }
        let presentation = self.content.presentation;
        let layout = Layout {
            width,
            font_size: presentation.size,
            line_height: presentation.line_height,
            font_revision: presentation.font_revision,
            detail,
            kind,
        };
        let old = self
            .virtual_rows
            .blocks
            .get_mut(&self.block.range.start)
            .and_then(|block| block.remove(&self.path));
        if let Some(old) = old.filter(|rows| rows.layout == layout && rows.heights.len() == count) {
            return Some(old);
        }
        Some(Rows {
            layout,
            heights: Heights::new((0..count).map(estimate).map(f64::from).collect()),
            inset: None,
        })
    }

    pub(super) fn row_window(&self, rows: &Rows, inset: f32, retained: Option<usize>) -> Window {
        rows.window(
            self.block_view_top,
            self.viewport_height,
            self.row_inset + inset,
            retained,
        )
    }

    pub(super) fn retained_row(&self) -> Option<usize> {
        let path = self.row_target.or(self.reveal_path).or_else(|| self.editor.selected_boundary_path()
            .filter(|at| at.block_index == self.index).map(|at| at.path.as_slice())).or_else(|| {
            let (_, head) = self.editor.selection()?;
            (self.editor.focus_block() == Some(self.index)
                || self.editor.keyboard_block() == Some(self.index))
            .then(|| head.path.as_slice())
        })?;
        path.strip_prefix(self.path.as_slice())?.first().copied()
    }

    pub(super) fn with_row_inset<R>(&mut self, inset: f32, draw: impl FnOnce(&mut Self) -> R) -> R {
        let previous = std::mem::replace(&mut self.row_inset, inset);
        let out = draw(self);
        self.row_inset = previous;
        out
    }

    pub(super) fn measure_row(
        &mut self,
        ui: &mut Ui<'_>,
        rows: &mut Rows,
        window: &Window,
        index: usize,
        height: f32,
    ) {
        if !height.is_finite() || height <= 0.0 {
            return;
        }
        let delta = rows.heights.set(index, f64::from(height));
        if window.anchor.is_some_and(|anchor| index < anchor) {
            self.row_correction += delta;
        }
        if delta != 0.0 {
            ui.request_repaint();
        }
    }

    pub(super) fn cache_rows(&mut self, ui: &mut Ui<'_>, mut rows: Rows, bounds: Rect) {
        if self.block_bounds.h > 0.0 && bounds.h > 0.0 {
            let inset = bounds.y - self.block_bounds.y;
            if rows.inset.is_none_or(|old| (old - inset).abs() > 0.25) {
                rows.inset = Some(inset);
                ui.request_repaint();
            }
        }
        self.virtual_rows
            .blocks
            .entry(self.block.range.start)
            .or_default()
            .insert(self.path.clone(), rows);
    }
}

pub(super) fn list_item_height(item: &Value, size: f32, line_spacing: f32) -> f32 {
    let body = &children(item)[noteboard_document::list_item_body_start(item)..];
    let Some(first) = body.first() else { return size * line_spacing };
    let metrics = super::inline::TextMetrics::new(first, size, line_spacing);
    metrics.height() + metrics.rule_height() + (body.len() - 1) as f32 * size * line_spacing
}
