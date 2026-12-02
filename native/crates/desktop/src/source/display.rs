use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Visual {
    pub line: usize,
    pub part: usize,
}

/// Sparse row counts: unopened logical lines have one row, and folded rows have zero.
pub(super) struct Display {
    count: usize,
    root: RowCounts,
    folds: Vec<Range<usize>>,
    width: f32,
}

impl Display {
    pub fn new(count: usize) -> Self {
        Self {
            count,
            root: RowCounts::default(),
            folds: Vec::new(),
            width: f32::INFINITY,
        }
    }

    pub fn configure(&mut self, count: usize, width: f32) {
        if self.count != count || self.width != width {
            self.count = count;
            self.width = width;
            self.folds.retain(|range| range.end <= count);
            self.reset_rows();
        }
    }

    pub fn reset_rows(&mut self) {
        self.root = RowCounts::default();
        for range in &self.folds {
            self.root.change(0..self.count, range, Change::Fold(true));
        }
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn len(&self) -> usize {
        self.root.total(self.count)
    }

    pub fn set_rows(&mut self, line: usize, rows: usize) {
        self.root
            .change(0..self.count, &(line..line + 1), Change::Rows(rows));
    }

    pub fn first(&self, line: usize) -> usize {
        self.root.before(0..self.count, line)
    }

    pub fn at(&self, row: usize) -> Visual {
        self.root
            .at(0..self.count, row.min(self.len().saturating_sub(1)))
    }

    pub fn folded(&self, line: usize) -> bool {
        self.folds.iter().any(|range| range.start == line + 1)
    }

    pub fn open_at(&mut self, line: usize) -> bool {
        self.open(|range| range.start == line + 1)
    }

    pub fn replace_folds(&mut self, ranges: Vec<Range<usize>>) {
        self.folds = ranges;
        self.reset_rows();
    }

    pub fn reveal(&mut self, line: usize) -> bool {
        self.open(|range| range.contains(&line))
    }

    fn open(&mut self, predicate: impl FnMut(&Range<usize>) -> bool) -> bool {
        let Some(index) = self.folds.iter().position(predicate) else {
            return false;
        };
        let range = self.folds.remove(index);
        self.root.change(0..self.count, &range, Change::Fold(false));
        true
    }

    pub fn fold(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.folds.len() {
            if self.folds[i].start < range.end && range.start < self.folds[i].end {
                let prior = self.folds.remove(i);
                self.root.change(0..self.count, &prior, Change::Fold(false));
            } else {
                i += 1;
            }
        }
        self.root.change(0..self.count, &range, Change::Fold(true));
        self.folds.push(range);
    }

    pub fn invalidate(&mut self, first: usize) {
        if first < self.count {
            self.folds.retain(|range| {
                if range.end > first {
                    self.root.change(0..self.count, range, Change::Fold(false));
                    false
                } else {
                    true
                }
            });
            self.root
                .change(0..self.count, &(first..self.count), Change::Reset);
        }
    }
}

#[derive(Clone, Copy)]
enum Change {
    Rows(usize),
    Fold(bool),
    Reset,
}

#[derive(Default)]
struct RowCounts {
    unmasked: Option<usize>,
    folded: bool,
    children: Option<Box<[RowCounts; 2]>>,
}

impl RowCounts {
    fn total(&self, len: usize) -> usize {
        if self.folded {
            0
        } else {
            self.unmasked.unwrap_or(len)
        }
    }

    fn split(range: &Range<usize>) -> (Range<usize>, Range<usize>) {
        let mid = range.start + range.len() / 2;
        (range.start..mid, mid..range.end)
    }

    fn change(&mut self, whole: Range<usize>, range: &Range<usize>, change: Change) {
        if whole.end <= range.start || whole.start >= range.end {
            return;
        }
        if range.start <= whole.start && range.end >= whole.end {
            match change {
                Change::Rows(rows) => self.unmasked = Some(rows),
                Change::Fold(value) => self.folded = value,
                Change::Reset => *self = Self::default(),
            }
            return;
        }
        let (left, right) = Self::split(&whole);
        if matches!(
            change,
            Change::Rows(1) | Change::Fold(false) | Change::Reset
        ) && self.children.is_none()
        {
            return;
        }
        let children = self.children.get_or_insert_with(Default::default);
        children[0].change(left.clone(), range, change);
        children[1].change(right.clone(), range, change);
        self.unmasked = Some(children[0].total(left.len()) + children[1].total(right.len()));
    }

    fn before(&self, whole: Range<usize>, line: usize) -> usize {
        if self.folded || line <= whole.start {
            return 0;
        }
        if line >= whole.end {
            return self.total(whole.len());
        }
        let Some(children) = self.children.as_ref() else {
            return line - whole.start;
        };
        let (left, right) = Self::split(&whole);
        if line < right.start {
            children[0].before(left, line)
        } else {
            children[0].total(left.len()) + children[1].before(right, line)
        }
    }

    fn at(&self, whole: Range<usize>, row: usize) -> Visual {
        let Some(children) = self.children.as_ref() else {
            return if whole.len() == 1 {
                Visual {
                    line: whole.start,
                    part: row,
                }
            } else {
                Visual {
                    line: whole.start + row,
                    part: 0,
                }
            };
        };
        let (left, right) = Self::split(&whole);
        let left_rows = children[0].total(left.len());
        if row < left_rows {
            children[0].at(left, row)
        } else {
            children[1].at(right, row - left_rows)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Display, Visual};

    #[test]
    fn sparse_row_index_wraps_and_folds_without_shifting_source_lines() {
        let mut rows = Display::new(950_000);
        rows.set_rows(4, 3);
        rows.set_rows(1_204, 5);
        assert_eq!(rows.at(5), Visual { line: 4, part: 1 });
        rows.fold(5..12_000);
        assert_eq!(
            rows.at(7),
            Visual {
                line: 12_000,
                part: 0
            }
        );
        assert_eq!(rows.first(12_000), 7);
        assert!(rows.reveal(1_204));
        assert_eq!(rows.first(12_000), 12_006);
        rows.fold(40..60);
        rows.fold(65..80);
        rows.invalidate(55);
        assert_eq!(rows.first(12_000), 12_002);
    }
}
