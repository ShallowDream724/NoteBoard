use cpui::Rect;
use noteboard_document::{Block, BlockKind, Document};
use std::{
    collections::HashMap,
    ops::Range,
    time::{Duration, Instant},
};

/// Positive vertical margins of adjacent blocks collapse to the larger one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    Paragraph, Heading, List, Table, Callout, Disclosure, Collection, Rule, Figure, Math, EmptyMath,
}

impl Flow {
    pub(super) fn node(node: &serde_json::Value) -> Self {
        match super::kind(node) {
            "heading" => Self::Heading,
            "orderedList" | "bulletList" | "taskList" => Self::List,
            "table" => Self::Table,
            "githubAlert" => Self::Callout,
            "disclosure" => Self::Disclosure,
            "imageCollection" => Self::Collection,
            "horizontalRule" => Self::Rule,
            "mathBlock" => Self::math(super::attr(node, "latex")),
            "codeBlock" | "image" | "mermaidBlock" | "plantumlBlock" | "infographicBlock" => Self::Figure,
            _ => Self::Paragraph,
        }
    }

    fn block(block: &Block) -> Self {
        block.node.as_ref().map(Self::node).unwrap_or_else(|| match block.kind {
            BlockKind::Heading(_) => Self::Heading,
            BlockKind::List => Self::List,
            BlockKind::Table => Self::Table,
            BlockKind::Rule => Self::Rule,
            BlockKind::Math => Self::math(&block.text),
            BlockKind::Code(_) | BlockKind::Image | BlockKind::Diagram(_) => Self::Figure,
            _ => Self::Paragraph,
        })
    }

    fn math(source: &str) -> Self {
        if source.trim().is_empty() { Self::EmptyMath } else { Self::Math }
    }

    fn margins(self, size: f32, line_height: f32, editing: bool) -> (f32, f32) {
        match self {
            Self::Paragraph => (0.0, 16.0),
            Self::Heading => (24.0, 16.0),
            Self::List => (0.3 * size, 0.6 * size * line_height),
            Self::Table => (if editing { 24.0 } else { 16.0 }, 16.0),
            Self::Callout => (0.85 * size, 0.85 * size),
            Self::Disclosure => (size, size),
            Self::Collection => (1.3 * size, 1.3 * size),
            Self::Rule => (12.0, 12.0),
            Self::Figure | Self::EmptyMath => (16.0, 16.0),
            Self::Math => (0.0, 0.0),
        }
    }

    pub(super) fn gap(self, next: Option<Self>, size: f32, line_height: f32, editing: bool) -> f32 {
        next.map_or(0.0, |next| self.margins(size, line_height, editing).1
            .max(next.margins(size, line_height, editing).0))
    }
}

/// Web suppresses the first child's margin. A preceding hidden store has no
/// height but leaves the first visible block's own top margin intact.
pub(super) fn leading_margin(blocks: &[Block], first: Option<usize>, size: f32, line_height: f32, editing: bool) -> f32 {
    match first {
        Some(i) if i > 0 && editing => Flow::block(&blocks[i]).margins(size, line_height, true).0,
        _ => 0.,
    }
}

pub(super) fn block_gap(block: &Block, next: Option<&Block>, layout: Layout) -> f32 {
    Flow::block(block).gap(next.map(Flow::block), layout.font_size, layout.line_height, layout.editing)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    pub width: f32,
    pub top: f32,
    pub bottom: f32,
    pub font_size: f32,
    pub line_height: f32,
    pub font_revision: u64,
    pub editing: bool,
    pub flags: (bool, bool, bool),
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Stamp {
    start: usize,
    end: usize,
    text_bytes: usize,
    class: u8,
    flow: Flow,
}

impl Stamp {
    fn new(block: &Block) -> Self {
        let class = match block.kind {
            BlockKind::Paragraph => 0,
            BlockKind::Heading(level) => level.clamp(1, 6),
            BlockKind::Quote => 7,
            BlockKind::List => 8,
            BlockKind::Table => 9,
            BlockKind::Code(_) => 10,
            BlockKind::Math => 11,
            BlockKind::Diagram(_) => 12,
            BlockKind::Image => 13,
            BlockKind::Rule => 14,
            BlockKind::Native(_) => 15,
            BlockKind::Error => 16,
        };
        Self {
            start: block.range.start,
            end: block.range.end,
            text_bytes: block.text.len(),
            class,
            flow: Flow::block(block),
        }
    }

    fn suffix(self, other: Self, old_len: usize, new_len: usize) -> bool {
        self.class == other.class && self.flow == other.flow
            && self.text_bytes == other.text_bytes
            && self.end - self.start == other.end - other.start
            && old_len.saturating_sub(self.end) == new_len.saturating_sub(other.end)
    }
}

fn stamped_gap(stamps: &[Stamp], slot: usize, layout: Layout) -> f32 {
    stamps[slot].flow.gap(stamps.get(slot + 1).map(|next| next.flow),
        layout.font_size, layout.line_height, layout.editing)
}

#[derive(Default)]
pub(super) struct Heights {
    rows: Vec<f64>,
    sums: Vec<f64>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Disclosure {
    pub expanded: Option<bool>,
    pub code_wrap: Option<bool>,
}

#[derive(Clone, Default)]
pub(super) struct Disclosures {
    revision: u64,
    states: HashMap<usize, HashMap<Vec<usize>, Disclosure>>,
}

impl Disclosures {
    pub(super) fn get(&self, source_start: usize, path: &[usize]) -> Disclosure {
        self.states
            .get(&source_start)
            .and_then(|block| block.get(path))
            .copied()
            .unwrap_or_default()
    }

    pub(super) fn edit(&mut self, source_start: usize, path: &[usize]) -> &mut Disclosure {
        self.states
            .entry(source_start)
            .or_default()
            .entry(path.to_vec())
            .or_default()
    }

    pub(super) fn sync(&mut self, document: &Document) {
        if self.revision == document.revision() {
            return;
        }
        let blocks = document.block_slice();
        self.states = std::mem::take(&mut self.states)
            .into_iter()
            .filter_map(|(source_start, state)| {
                let start = document.rebase_source_byte(self.revision, source_start)?;
                blocks
                    .binary_search_by_key(&start, |block| block.range.start)
                    .ok()?;
                Some((start, state))
            })
            .collect();
        self.revision = document.revision();
    }
}

impl Heights {
    pub(super) fn new(rows: Vec<f64>) -> Self {
        let mut sums = Vec::with_capacity(rows.len() + 1);
        sums.push(0.0);
        sums.extend_from_slice(&rows);
        for index in 1..sums.len() {
            let parent = index + (index & index.wrapping_neg());
            if parent < sums.len() {
                sums[parent] += sums[index];
            }
        }
        Self { rows, sums }
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn set(&mut self, slot: usize, height: f64) -> f64 {
        let old = self.rows[slot];
        let change = height - old;
        if change.abs() <= 0.25 {
            return 0.0;
        }
        self.rows[slot] = height;
        let mut index = slot + 1;
        while index < self.sums.len() {
            self.sums[index] += change;
            index += index & index.wrapping_neg();
        }
        change
    }

    pub(super) fn before(&self, mut slot: usize) -> f64 {
        let mut offset = 0.0;
        while slot > 0 {
            offset += self.sums[slot];
            slot &= slot - 1;
        }
        offset
    }

    pub(super) fn slot(&self, mut offset: f64) -> usize {
        let mut slot = 0;
        let mut step = self.rows.len().next_power_of_two();
        while step > 0 {
            let next = slot + step;
            if next < self.sums.len() && self.sums[next] <= offset {
                offset -= self.sums[next];
                slot = next;
            }
            step /= 2;
        }
        slot.min(self.rows.len().saturating_sub(1))
    }
}

pub(super) fn merge_ranges(
    visible: Range<usize>,
    retained: Option<Range<usize>>,
) -> [Range<usize>; 2] {
    let Some(retained) = retained else {
        return [visible, 0..0];
    };
    if retained.end < visible.start {
        [retained, visible]
    } else if visible.end < retained.start {
        [visible, retained]
    } else {
        [
            visible.start.min(retained.start)..visible.end.max(retained.end),
            0..0,
        ]
    }
}

#[derive(Default)]
pub(super) struct Scroll {
    pending_read: Option<ReadingPosition>,
    layout: Option<Layout>,
    revision: Option<u64>,
    row_visibility_changed: bool,
    stamps: Vec<Stamp>,
    source_len: usize,
    heights: Heights,
    correction: f64,
    pub offset: f32,
    pub viewport: Rect,
    pub disclosures: Disclosures,
    drag_at: Option<Instant>,
    block_drag_speed: f32,
}

#[derive(Clone, Copy)]
struct ReadingPosition {
    block: usize,
    within: f32,
}

impl super::RichView {
    #[cfg(test)]
    pub(crate) fn reading_offset(&self) -> f32 { self.scroll.offset }

    #[cfg(test)]
    pub(crate) fn reading_viewport(&self) -> Rect { self.scroll.viewport }

    fn current_reading(&self) -> Option<ReadingPosition> {
        if let Some(pending) = self.scroll.pending_read { return Some(pending); }
        let scroll = &self.scroll;
        let top = scroll.layout?.top;
        let relative = scroll.offset - top;
        let slot = scroll.heights.slot(relative as f64);
        Some(ReadingPosition {
            block: *self.visible_blocks.get(slot)?,
            within: relative - scroll.heights.before(slot) as f32,
        })
    }

    pub(crate) fn copy_pane_reading_from(&mut self, other: &Self) {
        self.scroll.pending_read = other.current_reading();
        self.scroll.disclosures = other.scroll.disclosures.clone();
        self.heading_folds = other.heading_folds.clone();
        self.scroll.invalidate_visibility();
    }

    pub(crate) fn inherit_reading(&mut self, old: &Self, previous: &Document, next: &Document) {
        let Some(mut at) = old.current_reading() else { return };
        let before = previous.block_slice();
        let after = next.block_slice();
        if after.is_empty() { return; }
        if at.block != 0 || old.scroll.offset > 0. {
            // Prefer unchanged adjacent text when an external writer inserted or
            // removed whole paragraphs. Search once per reload, never per frame.
            let guess = at.block.min(after.len()-1);
            let candidates = [Some(at.block), at.block.checked_add(1), at.block.checked_sub(1)];
            at.block = candidates.into_iter().flatten().find_map(|old_index| {
                let original = before.get(old_index)?;
                if original.text.is_empty() { return None; }
                let (index, _) = after.iter().enumerate()
                    .filter(|(_, block)| block.kind == original.kind && block.text == original.text)
                    .min_by_key(|(i, _)| i.abs_diff(guess))?;
                Some(index.saturating_add_signed(at.block as isize - old_index as isize))
            }).unwrap_or(guess).min(after.len()-1);
        }
        self.scroll.pending_read = Some(at);
    }
}

pub(super) struct Window {
    pub rows: Range<usize>,
    anchor: usize,
    at_end: bool,
}

impl Scroll {
    pub(super) fn has_reading_position(&self) -> bool {
        self.pending_read.is_some()
    }

    pub(super) fn invalidate_visibility(&mut self) {
        self.row_visibility_changed = true;
    }

    pub(super) fn update(
        &mut self,
        offset: f32,
        layout: Layout,
        revision: u64,
        shown: &[usize],
        blocks: &[Block],
        source_len: usize,
    ) -> (f32, bool) {
        let offset = (f64::from(offset) + std::mem::take(&mut self.correction)).max(0.0);
        if !std::mem::take(&mut self.row_visibility_changed) && self.pending_read.is_none()
            && self.layout == Some(layout)
            && self.revision == Some(revision)
        {
            return (offset as f32, false);
        }
        let top = self.layout.map_or(layout.top, |old| old.top);
        let previous = self.heights.slot(offset - f64::from(top));
        let shift = offset - (f64::from(top) + self.heights.before(previous));
        let stamps: Vec<_> = shown
            .iter()
            .map(|&index| Stamp::new(&blocks[index]))
            .collect();
        let prefix = self
            .stamps
            .iter()
            .zip(&stamps)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = self.stamps[prefix..]
            .iter()
            .rev()
            .zip(stamps[prefix..].iter().rev())
            .take_while(|(a, b)| a.suffix(**b, self.source_len, source_len))
            .count();
        let old_tail = self.stamps.len() - suffix;
        let new_tail = stamps.len() - suffix;
        // A local edit changes the byte length, not necessarily the line count.
        // Keep the last height until the mounted block reports its new bounds;
        // clamping to the text-length estimate here can scroll back a whole page.
        let edited_in_place = old_tail == prefix + 1
            && new_tail == old_tail
            && self.stamps[prefix].start == stamps[prefix].start
            && self.stamps[prefix].class == stamps[prefix].class
            && self.stamps[prefix].flow == stamps[prefix].flow;
        let rows = shown
            .iter()
            .enumerate()
            .map(|(slot, &index)| {
                let gap = stamped_gap(&stamps, slot, layout);
                let reusable = if slot < prefix || (slot == prefix && edited_in_place) {
                    Some(slot)
                } else if slot >= new_tail {
                    Some(old_tail + slot - new_tail)
                } else {
                    None
                };
                if self.layout == Some(layout)
                    && let Some(old) = reusable
                {
                    let old_gap = stamped_gap(&self.stamps, old, layout);
                    self.heights.rows[old] + f64::from(gap - old_gap)
                } else {
                    f64::from(estimate(&blocks[index], layout) + gap)
                }
            })
            .collect();
        self.heights = Heights::new(rows);
        self.layout = Some(layout);
        self.revision = Some(revision);
        self.stamps = stamps;
        self.source_len = source_len;
        if let Some(position) = self.pending_read.take().filter(|_| !shown.is_empty()) {
            let slot = shown.partition_point(|&index| index < position.block).min(shown.len() - 1);
            let within = position.within.min(self.heights.rows[slot] as f32 - 1.);
            return ((layout.top + self.heights.before(slot) as f32 + within).max(0.), true);
        }
        if self.heights.rows.is_empty() || offset == 0.0 {
            return (0.0, true);
        }
        let slot = if previous >= old_tail && suffix > 0 {
            new_tail + previous - old_tail
        } else {
            previous.min(new_tail.min(self.heights.rows.len() - 1))
        };
        let within = shift.clamp(-f64::from(layout.top), self.heights.rows[slot] - 1.0);
        (
            (self.heights.before(slot) + f64::from(layout.top) + within).max(0.0) as f32,
            true,
        )
    }

    pub(super) fn centered(&self, slot: usize, within: Option<f32>, viewport: f32) -> f32 {
        let y = within.map_or(self.heights.rows[slot] * 0.5, f64::from);
        let top = self.layout.map_or(0.0, |layout| layout.top);
        (self.heights.before(slot) + f64::from(top - viewport * 0.5) + y) as f32
    }

    pub(super) fn reveal(&self, offset: f32, viewport: f32, slot: usize) -> f32 {
        let top = self.heights.before(slot) as f32 + self.layout.map_or(0.0, |layout| layout.top);
        let height = self.heights.rows[slot] as f32;
        if top > offset + viewport || top + height < offset {
            top - viewport * 0.25
        } else {
            offset
        }
    }

    pub(super) fn clamp(&self, offset: f32, viewport: f32) -> f32 {
        let padding = self.layout.map_or(0.0, |layout| layout.top + layout.bottom);
        let content = self.heights.before(self.heights.rows.len()) as f32 + padding;
        offset.clamp(0.0, (content - viewport).max(0.0))
    }

    pub(super) fn window(&self, scrolling: f32, viewport: f32) -> Window {
        let len = self.heights.rows.len();
        if len == 0 {
            return Window {
                rows: 0..0,
                anchor: 0,
                at_end: false,
            };
        }
        let top = f64::from(scrolling - self.layout.map_or(0.0, |layout| layout.top));
        let margin = f64::from(viewport * 0.65);
        let first = self.heights.slot(top - margin);
        let end = self.heights.slot(top + f64::from(viewport) + margin) + 1;
        Window {
            rows: first..end,
            anchor: self.heights.slot(top),
            at_end: scrolling > 0.0 && scrolling >= self.clamp(f32::MAX, viewport) - 0.25,
        }
    }

    /// Keep the focused editor and its adjacent blocks active during passive scrolling.
    pub(super) fn mounted(&self, window: &Window, focused: Option<usize>) -> [Range<usize>; 2] {
        merge_ranges(
            window.rows.clone(),
            focused.map(|slot| slot.saturating_sub(2)..(slot + 3).min(self.stamps.len())),
        )
    }

    pub(super) fn correct_inside(&mut self, window: &Window, slot: usize, delta: f64) {
        if slot == window.anchor && !window.at_end {
            self.correction += delta;
        }
    }

    pub(super) fn space(&self, from: usize, to: usize) -> f32 {
        (self.heights.before(to) - self.heights.before(from)) as f32
    }

    pub(super) fn measure(&mut self, window: &Window, slot: usize, height: f32) -> bool {
        if !height.is_finite() || height <= 0.0 {
            return false;
        }
        let delta = self.heights.set(slot, f64::from(height));
        if window.at_end {
            // The scroll area already clamps a shrinking extent. New content at
            // the end needs the offset to advance so the last row stays visible.
            self.correction += delta.max(0.0);
        } else if slot < window.anchor {
            self.correction += delta;
        }
        delta != 0.0
    }

    pub(super) fn drag_scroll(
        &mut self,
        distance: f32,
        target_speed: f32,
        now: Instant,
    ) -> (f32, Option<Duration>) {
        if target_speed == 0.0 || target_speed.signum() != self.block_drag_speed.signum() {
            self.block_drag_speed = 0.0;
        }
        if distance == 0.0 && target_speed == 0.0 {
            self.drag_at = None;
            return (0.0, None);
        }
        const INTERVAL: Duration = Duration::from_millis(16);
        if let Some(next) = self.drag_at
            && now < next
        {
            return (0.0, Some(next - now));
        }
        let elapsed = self
            .drag_at
            .map_or(INTERVAL, |next| {
                now.saturating_duration_since(next - INTERVAL)
            })
            .min(Duration::from_millis(32))
            .as_secs_f32();
        self.drag_at = Some(now + INTERVAL);
        self.block_drag_speed +=
            (target_speed - self.block_drag_speed) * (1.0 - (-elapsed / 0.09).exp());
        let block_delta = self.block_drag_speed * elapsed;
        (
            distance.clamp(-48.0, 48.0) * 0.65 + block_delta,
            Some(INTERVAL),
        )
    }
}

fn estimate(block: &Block, layout: Layout) -> f32 {
    let line = (layout.line_height * layout.font_size).max(16.0);
    let columns = (layout.width / (layout.font_size * 0.55)).max(14.0);
    let rows = (block.text.len() as f32 / columns).ceil().clamp(1.0, 48.0);
    match block.kind {
        BlockKind::Paragraph => rows * line,
        BlockKind::Heading(level) => {
            let size = super::heading_size(u64::from(level)) * layout.font_size / 16.0;
            rows * size * 1.25 + if level <= 2 { size * 0.3 + 1.0 } else { 0.0 }
        }
        BlockKind::Rule => 26.0,
        BlockKind::Image | BlockKind::Diagram(_) => (layout.width * 0.34).clamp(85.0, 360.0),
        BlockKind::Math => line * 2.4,
        BlockKind::List => block.node.as_ref().map_or((rows + 2.0) * line, |node| {
            let items = super::children(node);
            items
                .iter()
                .map(|item| super::virtual_rows::list_item_height(item, layout.font_size, layout.line_height))
                .sum::<f32>()
                + items.len().saturating_sub(1) as f32 * layout.font_size * 0.25
        }),
        BlockKind::Table => block.node.as_ref().map_or(2.0 * (line + 13.0), |node| {
            super::children(node)
                .iter()
                .map(|row| super::table::row_min_height(row, layout.font_size) + 1.0)
                .sum::<f32>()
                + 24.0
        }),
        _ => (rows + 2.0) * line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_measurement_above_the_view_keeps_the_same_reading_position() {
        let layout = Layout {
            editing: true,
            width: 700.,
            top: 51.2,
            bottom: 108.8,
            font_size: 16.,
            line_height: 1.7,
            font_revision: 1,
            flags: (true, true, false),
        };
        let mut scroll = Scroll {
            heights: Heights::new(vec![40.; 200]),
            layout: Some(layout),
            revision: Some(0),
            ..Scroll::default()
        };
        let offset = 30. * 40. + layout.top + 8.;
        let window = scroll.window(offset, 500.);
        assert!(window.rows.contains(&28));
        assert_eq!(window.anchor, 30);
        assert!(scroll.measure(&window, 28, 180.));
        let (corrected, rebuilt) = scroll.update(offset, layout, 0, &[], &[], 0);
        assert!(!rebuilt);
        assert_eq!(corrected, offset + (180. - 40.));
        assert_eq!(scroll.window(corrected, 500.).anchor, 30);
    }
}

/// Speed for a drag resting at `y`: zero in the middle, rising to full
/// speed at the viewport's top or bottom edge.
pub(super) fn edge_speed(viewport: Rect, y: f32) -> f32 {
    if viewport.h <= 0.0 {
        return 0.0;
    }
    let margin = 56.0_f32.min(viewport.h * 0.5);
    let upper = viewport.y + margin;
    let lower = (viewport.y + viewport.h - margin).max(upper);
    let proximity = ((y - y.clamp(upper, lower)) / margin).clamp(-1.0, 1.0);
    840.0 * proximity * (0.15 + 0.85 * proximity.abs())
}
