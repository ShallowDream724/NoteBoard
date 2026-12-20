use super::valid_range;
use std::ops::Range;

/// Merged-cell spans projected onto the row or column axis of a table.
pub struct TableAxisMoves {
    length: usize,
    spans: Vec<Range<usize>>,
}

impl TableAxisMoves {
    pub fn new(length: usize, spans: impl IntoIterator<Item = Range<usize>>) -> Self {
        let spans = spans
            .into_iter()
            .filter(|span| span.len() > 1 && span.end <= length)
            .collect();
        Self { length, spans }
    }

    /// For each insertion boundary on the original axis, whether a move there
    /// changes the order without splitting any merged cell. A span covering the
    /// entire exchange window remains in place.
    pub fn destinations(&self, source: Range<usize>) -> Vec<bool> {
        let length = self.length;
        let mut allowed = vec![false; length + 1];
        if valid_range(&source, length) {
            if source.end < length {
                right_destinations(
                    source.clone(),
                    length,
                    self.spans.iter().cloned(),
                    allowed[source.end + 1..].iter_mut(),
                );
            }
            if source.start > 0 {
                right_destinations(
                    length - source.end..length - source.start,
                    length,
                    self.spans
                        .iter()
                        .map(|span| length - span.end..length - span.start),
                    allowed[..source.start].iter_mut().rev(),
                );
            }
        }
        allowed
    }
}

fn right_destinations<'a>(
    source: Range<usize>,
    length: usize,
    spans: impl Iterator<Item = Range<usize>>,
    candidates: impl Iterator<Item = &'a mut bool>,
) {
    let mut last_boundary = length;
    let mut blocked_until_by_start = vec![0; length - source.end];
    for span in spans {
        if span.end <= source.start || (span.start >= source.start && span.end <= source.end) {
            continue;
        }
        if span.start <= source.start {
            // The window must fit inside this enclosing span.
            last_boundary = last_boundary.min(span.end);
        } else if span.start < source.end {
            // This span straddles the rotation split and cannot enclose the window.
            return;
        } else {
            // Moving through a span beyond the source includes the whole span or none of it.
            let offset = span.start - source.end;
            blocked_until_by_start[offset] = blocked_until_by_start[offset].max(span.end);
        }
    }

    // Each span starts blocking at its first interior boundary. Track the
    // farthest end seen so overlapping spans also block their combined interior.
    let mut blocked_until = 0;
    for ((boundary, span_end), candidate) in (source.end + 1..=last_boundary)
        .zip(blocked_until_by_start)
        .zip(candidates)
    {
        blocked_until = blocked_until.max(span_end);
        *candidate = boundary >= blocked_until;
    }
}
