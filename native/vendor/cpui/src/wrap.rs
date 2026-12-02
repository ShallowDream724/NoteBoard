//! Line wrapping without allocation.
//!
//! Lines break after spaces, beside CJK characters, between the words of scripts written without
//! spaces (see [`words`]) and at `\n`, only between grapheme clusters.
//! Closing punctuation never starts a line and opening punctuation never ends one. An unbreakable
//! run wider than the line is split by grapheme. Trailing spaces take no width. Punctuation
//! squeezed across a seam is measured squeezed (see [`joint`]).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

mod words;

/// Baseline distance of wrapped lines: 1.5 × `size`, at least `line`.
pub(crate) fn line_advance(line: f32, size: f32) -> f32 {
    (size * 1.5).max(line).round()
}

pub(crate) const ELLIPSIS: &str = "…";

/// Direction of the paragraph containing byte `at`.
pub(crate) fn paragraph_dir(text: &str, at: usize) -> cpui_render::Direction {
    Paragraphs::new(text).dir(at)
}

/// Caches the last paragraph's direction to avoid rescanning.
pub(crate) struct Paragraphs<'a> {
    text: &'a str,
    last: Option<(Range<usize>, cpui_render::Direction)>,
}

impl<'a> Paragraphs<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Paragraphs { text, last: None }
    }

    pub(crate) fn dir(&mut self, at: usize) -> cpui_render::Direction {
        if let Some((range, dir)) = &self.last
            && range.contains(&at)
        {
            return *dir;
        }
        let text = self.text;
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let dir = cpui_render::Direction::of(&text[start..end]);
        // The end position belongs to the paragraph too, even an empty one.
        self.last = Some((start..end + 1, dir));
        dir
    }
}

/// Returns a line's offset within the `free` width. Right-to-left lines start on the right.
pub(crate) fn align_offset(
    align: crate::style::Align,
    free: f32,
    dir: cpui_render::Direction,
) -> f32 {
    use crate::style::Align;
    match (align, dir.is_rtl()) {
        (Align::Center, _) => free / 2.0,
        // Other alignments act as start.
        (Align::End, false) => free,
        (Align::End, true) => 0.0,
        (_, true) => free,
        _ => 0.0,
    }
}

/// Returns the bytes kept when truncating to `width`, without trailing spaces.
pub(crate) fn truncate(text: &str, width: f32, mut width_of: impl FnMut(&str) -> f32) -> usize {
    let mut used = 0.0;
    let mut end = 0;
    let mut prev = None;
    for (at, g) in text.grapheme_indices(true) {
        let here = at..at + g.len();
        let seam = prev.map_or(0.0, |prev| joint(text, prev, here.clone(), &mut width_of));
        used += width_of(g) + seam;
        if used > width {
            break;
        }
        end = here.end;
        prev = Some(here);
    }
    text[..end].trim_end_matches(' ').len()
}

/// Returns how much wider (usually negative) `a` and `b` are joined than measured apart.
///
/// Full-width punctuation is squeezed across the seam (see `cpui-render`). Measured only when both
/// sides are non-ASCII punctuation barred from a line start or end; otherwise 0.
fn joint(
    text: &str,
    a: Range<usize>,
    b: Range<usize>,
    width_of: &mut impl FnMut(&str) -> f32,
) -> f32 {
    let punct = |c: char| !c.is_ascii() && (no_break_before(c) || no_break_after(c));
    let (Some(p), Some(n)) = (
        text[a.clone()].chars().next_back(),
        text[b.clone()].chars().next(),
    ) else {
        return 0.0;
    };
    if !punct(p) || !punct(n) {
        return 0.0;
    }
    let (from, to) = (a.end - p.len_utf8(), b.start + n.len_utf8());
    width_of(&text[from..to]) - width_of(&text[from..a.end]) - width_of(&text[b.start..to])
}

/// Returns the single-line width (widest paragraph) and minimum width (widest unbreakable part).
/// Leading indent counts with the first word.
pub(crate) fn measure(text: &str, mut width_of: impl FnMut(&str) -> f32) -> (f32, f32) {
    let (mut widest_line, mut widest_unit) = (0.0f32, 0.0f32);
    for paragraph in text.split('\n') {
        let (mut line, mut indent) = (0.0, Some(0.0));
        let mut prev: Option<Range<usize>> = None;
        for unit in units(paragraph) {
            if let Some(prev) = prev.replace(unit.clone()) {
                line += joint(paragraph, prev, unit.clone(), &mut width_of);
            }
            let full = width_of(&paragraph[unit.clone()]);
            let visible = width_of(paragraph[unit].trim_end_matches(' '));
            match indent {
                // Still in the leading spaces.
                Some(lead) if visible == 0.0 => indent = Some(lead + full),
                Some(lead) => {
                    widest_unit = widest_unit.max(lead + visible);
                    indent = None;
                }
                None => widest_unit = widest_unit.max(visible),
            }
            line += full;
        }
        widest_line = widest_line.max(line);
    }
    (widest_line, widest_unit)
}

/// Passes each line's byte range, without trailing spaces or `\n`, to `line`.
///
/// Returns the line count, at least 1. Leading indent stays with the first visible character.
pub(crate) fn break_lines(
    text: &str,
    width: f32,
    mut width_of: impl FnMut(&str) -> f32,
    mut line: impl FnMut(Range<usize>),
) -> usize {
    let mut lines = 0;
    let mut emit = |r: Range<usize>| {
        let end = r.start + text[r.clone()].trim_end_matches(' ').len();
        line(r.start..end);
        lines += 1;
    };
    let mut base = 0;
    for paragraph in text.split('\n') {
        // `ink`: the line has visible text. `prev`: its last unit.
        let (mut start, mut used, mut ink) = (base, 0.0f32, false);
        let mut prev: Option<Range<usize>> = None;
        for unit in units(paragraph) {
            let unit = base + unit.start..base + unit.end;
            let visible = width_of(text[unit.clone()].trim_end_matches(' '));
            let mut seam = (prev.replace(unit.clone()))
                .map_or(0.0, |prev| joint(text, prev, unit.clone(), &mut width_of));
            if ink && used + seam + visible > width {
                emit(start..unit.start);
                (start, used, ink, seam) = (unit.start, 0.0, false, 0.0);
            }
            if !ink && visible > 0.0 && used + visible > width {
                // Too wide alone: split by grapheme, keeping the indent with the first character.
                for (at, g) in text[unit.clone()].grapheme_indices(true) {
                    let at = unit.start + at;
                    let w = width_of(g);
                    let visible = !g.trim().is_empty();
                    if ink && visible && used + w > width {
                        emit(start..at);
                        (start, used) = (at, 0.0);
                    }
                    used += w;
                    ink |= visible;
                }
                continue;
            }
            used += width_of(&text[unit]) + seam;
            ink |= visible > 0.0;
        }
        emit(start..base + paragraph.len());
        base += paragraph.len() + 1;
    }
    lines
}

/// The text and width a list of lines was wrapped from, so that wrapping a changed text again
/// redoes only the paragraphs the change touches.
#[derive(Default)]
pub(crate) struct Wrapped {
    text: String,
    /// The width, font size and font revision; `None` before the first wrap.
    key: Option<(u32, u32, u64)>,
    /// Lines of the paragraphs wrapped again, kept to reuse its memory.
    redone: Vec<(usize, usize)>,
}

impl Wrapped {
    /// Updates `lines`, last wrapped from the text this saw, to `text` at `width` as
    /// [`break_lines`] would. `measure`, the font size's bits and the fonts' revision, changes
    /// whenever `width_of` measures differently.
    pub(crate) fn rewrap(
        &mut self,
        text: &str,
        width: f32,
        measure: (u32, u64),
        mut width_of: impl FnMut(&str) -> f32,
        lines: &mut Vec<(usize, usize)>,
    ) {
        let key = Some((width.to_bits(), measure.0, measure.1));
        if self.key != key || lines.is_empty() {
            lines.clear();
            break_lines(text, width, width_of, |r| lines.push((r.start, r.end)));
        } else if self.text != text {
            let old = self.text.as_str();
            let mut prefix = common_prefix(old.as_bytes(), text.as_bytes());
            let room = old.len().min(text.len()) - prefix;
            let suffix = common_suffix(old.as_bytes(), text.as_bytes()).min(room);
            let mut tail = text.len() - suffix;
            // Widened to whole characters, then to the paragraphs the change starts and ends in.
            while !text.is_char_boundary(prefix) {
                prefix -= 1;
            }
            while !text.is_char_boundary(tail) {
                tail += 1;
            }
            let start = text[..prefix].rfind('\n').map_or(0, |i| i + 1);
            let end = text[tail..].find('\n').map_or(text.len(), |i| tail + i);
            let old_end = end + old.len() - text.len();
            let from = lines.partition_point(|&(a, _)| a < start);
            let to = lines.partition_point(|&(a, _)| a <= old_end);
            let redone = &mut self.redone;
            redone.clear();
            break_lines(&text[start..end], width, &mut width_of, |r| {
                redone.push((start + r.start, start + r.end));
            });
            for line in &mut lines[to..] {
                line.0 = line.0 + text.len() - old.len();
                line.1 = line.1 + text.len() - old.len();
            }
            lines.splice(from..to, redone.drain(..));
        }
        self.key = key;
        if self.text != text {
            self.text.clear();
            self.text.push_str(text);
        }
    }
}

/// The length of the bytes `a` and `b` start with in common.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let words = a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0);
    let same = words.take_while(|(x, y)| x == y).count() * 8;
    same + (a[same..].iter().zip(&b[same..])).take_while(|(x, y)| x == y).count()
}

/// The length of the bytes `a` and `b` end with in common.
fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let words = a.as_rchunks::<8>().1.iter().rev().zip(b.as_rchunks::<8>().1.iter().rev());
    let same = words.take_while(|(x, y)| x == y).count() * 8;
    let (a, b) = (&a[..a.len() - same], &b[..b.len() - same]);
    same + (a.iter().rev().zip(b.iter().rev())).take_while(|(x, y)| x == y).count()
}

/// Byte ranges of unbreakable units, each with its trailing spaces.
fn units(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut graphemes = text.grapheme_indices(true).peekable();
    let words = words::Words::of(text);
    let mut start = 0;
    std::iter::from_fn(move || {
        let (_, first) = graphemes.next()?;
        let mut prev = first;
        while let Some(&(at, next)) = graphemes.peek() {
            if breaks_between(prev, next) || words.breaks_at(at) {
                let unit = start..at;
                start = at;
                return Some(unit);
            }
            prev = next;
            graphemes.next();
        }
        let unit = start..text.len();
        start = text.len();
        Some(unit)
    })
}

fn breaks_between(prev: &str, next: &str) -> bool {
    let (Some(p), Some(n)) = (prev.chars().next_back(), next.chars().next()) else {
        return false;
    };
    if n == ' ' {
        return false;
    }
    if p == ' ' {
        return !no_break_before(n);
    }
    if no_break_after(p) || no_break_before(n) {
        return false;
    }
    is_cjk(p) || is_cjk(n)
}

/// CJK, full-width and emoji characters, breakable on both sides.
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF
        | 0x20000..=0x3FFFD)
}

/// Never starts a line.
fn no_break_before(c: char) -> bool {
    matches!(
        c,
        '，' | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '」'
            | '』'
            | '】'
            | '》'
            | '〉'
            | '〕'
            | '〗'
            | '〙'
            | '〛'
            | '…'
            | '—'
            | '～'
            | '・'
            | '’'
            | '”'
            | '％'
            | '·'
            | ','
            | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '%'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ー'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
    )
}

/// Never ends a line.
fn no_break_after(c: char) -> bool {
    matches!(
        c,
        '（' | '「'
            | '『'
            | '【'
            | '《'
            | '〈'
            | '〔'
            | '〖'
            | '〘'
            | '〚'
            | '‘'
            | '“'
            | '('
            | '['
            | '{'
    )
}

#[cfg(test)]
mod tests;
