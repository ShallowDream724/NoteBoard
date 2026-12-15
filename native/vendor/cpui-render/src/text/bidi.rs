//! The directions of paragraphs: the embedding level of each of their bytes, resolved once for
//! all their rows.
//!
//! A row of a paragraph takes the directions the rest of it gives its letters, so a wrapped
//! paragraph has to be resolved as a whole before any of its rows is shaped. The levels are kept
//! of the paragraphs read last, so that a settled frame neither resolves nor allocates them again.

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

use crate::Direction;

/// Paragraphs whose levels are kept, the least recently read replaced first: those of a screen
/// of wrapped text, so that a settled frame resolves none of them again.
const PARAGRAPHS: usize = 256;

/// The embedding levels of the paragraphs read last.
#[derive(Default)]
pub(crate) struct Bidi {
    entries: Vec<Entry>,
    /// The frame being drawn; a text at the same address may hold another paragraph by then.
    frame: u64,
    /// The paragraph last read this frame: its address, length, direction and entry.
    last: Option<(usize, usize, Direction, usize, u64)>,
}

struct Entry {
    text: Box<str>,
    dir: Direction,
    /// The embedding level of each byte.
    levels: Vec<Level>,
    /// The frame it was last read in.
    read: u64,
}

impl Bidi {
    /// Starts a frame: text of the last may have moved, and its address hold another paragraph.
    pub(crate) fn new_frame(&mut self) {
        self.frame += 1;
        self.last = None;
    }

    /// Fills `out` with the embedding level of each byte of `range` of the paragraph `text`.
    ///
    /// Whitespace ending the row takes the paragraph's level, as rule L1 of UAX#9 asks of a line.
    pub(crate) fn row(
        &mut self,
        text: &str,
        dir: Direction,
        range: Range<usize>,
        out: &mut Vec<Level>,
    ) {
        let entry = self.entry(text, dir);
        out.clear();
        out.extend_from_slice(&self.entries[entry].levels[range.clone()]);
        let ink = text[range.clone()].trim_end_matches(char::is_whitespace).len();
        out[ink..].fill(Self::level(dir));
    }

    /// The entry of the paragraph `text`, resolved if it was not kept.
    fn entry(&mut self, text: &str, dir: Direction) -> usize {
        let frame = self.frame;
        if let Some((at, len, kept, entry, read)) = self.last
            && read == frame
            && at == text.as_ptr() as usize
            && len == text.len()
            && kept == dir
        {
            self.entries[entry].read = frame;
            return entry;
        }
        let found = self
            .entries
            .iter()
            .position(|entry| entry.dir == dir && entry.text.as_ref() == text);
        let entry = match found {
            Some(entry) => entry,
            None => {
                let levels = BidiInfo::new(text, Some(Self::level(dir))).levels;
                self.insert(text, dir, levels)
            }
        };
        self.entries[entry].read = frame;
        self.last = Some((text.as_ptr() as usize, text.len(), dir, entry, frame));
        entry
    }

    /// Keeps the levels of a paragraph, replacing the one read longest ago.
    fn insert(&mut self, text: &str, dir: Direction, levels: Vec<Level>) -> usize {
        let entry = Entry {
            text: text.into(),
            dir,
            levels,
            read: self.frame,
        };
        if self.entries.len() < PARAGRAPHS {
            self.entries.push(entry);
            return self.entries.len() - 1;
        }
        let oldest = self
            .entries
            .iter()
            .enumerate()
            .min_by_key(|&(_, entry)| entry.read)
            .map_or(0, |(at, _)| at);
        self.entries[oldest] = entry;
        oldest
    }

    fn level(dir: Direction) -> Level {
        match dir {
            Direction::Ltr => Level::ltr(),
            Direction::Rtl => Level::rtl(),
        }
    }
}
