//! The damaged region: up to three rectangles in physical pixels, without allocating.
//!
//! Overlapping rectangles merge, and extra ones join where area grows least. Nothing is lost, but
//! the region may exceed the true union.

use crate::draw::canvas::IRect;

/// Most rectangles a region holds.
pub(crate) const MAX: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Region {
    rects: [IRect; MAX],
    count: usize,
}

impl Region {
    pub(crate) const EMPTY: Region = Region {
        rects: [IRect {
            x0: 0,
            y0: 0,
            x1: 0,
            y1: 0,
        }; MAX],
        count: 0,
    };

    pub(crate) fn add(&mut self, rect: IRect) {
        if rect.is_empty() {
            return;
        }
        // Merge until disjoint, so no pixel is drawn twice.
        let mut merged = rect;
        let overlaps = |a: IRect, b: IRect| !a.intersect(b).is_empty();
        while let Some(i) = (0..self.count).find(|&i| overlaps(self.rects[i], merged)) {
            merged = self.rects[i].union(merged);
            self.remove(i);
        }
        if self.count < MAX {
            self.rects[self.count] = merged;
            self.count += 1;
            return;
        }
        let grow = |r: IRect| area(r.union(merged)) - area(r);
        let best = (0..self.count).min_by_key(|&i| grow(self.rects[i])).unwrap_or(0);
        let combined = self.rects[best].union(merged);
        self.remove(best);
        self.add(combined);
    }

    pub(crate) fn merge(&mut self, other: &Region) {
        for &r in other.iter() {
            self.add(r);
        }
    }

    /// Expanding one rectangle can reach another. Each pass that changes the
    /// region includes at least one more whole filter, with at most MAX in all.
    pub(crate) fn include_intersecting(&mut self, filters: &Region) {
        for _ in 0..filters.count {
            let mut expanded = false;
            for &filter in filters.iter() {
                if self.iter().any(|&r| {
                    let overlap = r.intersect(filter);
                    !overlap.is_empty() && overlap != filter
                }) {
                    self.add(filter);
                    expanded = true;
                }
            }
            if !expanded {
                break;
            }
        }
    }

    /// Disjoint rectangles.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &IRect> {
        self.rects[..self.count].iter()
    }

    /// Total area in pixels.
    pub(crate) fn area(&self) -> i64 {
        self.iter().map(|&r| area(r)).sum()
    }

    fn remove(&mut self, i: usize) {
        self.rects.copy_within(i + 1..self.count, i);
        self.count -= 1;
    }
}

fn area(r: IRect) -> i64 {
    r.pixels() as i64
}

#[cfg(test)]
mod tests;
