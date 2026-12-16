use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use cpui::{Color, Font, Painter};
use unicode_segmentation::UnicodeSegmentation;

use super::buffer::Buffer;
use super::reading::Break;
use super::syntax::{self, RowMode, Tone};
use crate::palette::Palette;

const MAX_HIGHLIGHT_BYTES: usize = 16_384;

#[derive(Default)]
pub(super) struct Lines {
    rows: BTreeMap<usize, Line>,
    widths: HashMap<String, f32>,
    pub cell: f32,
    font_size: f32,
    font_revision: Option<u64>,
}

impl Lines {
    pub fn set_metrics(&mut self, font_size: f32, cell: f32, font_revision: u64) -> bool {
        if self.cell != cell
            || self.font_size != font_size
            || self.font_revision != Some(font_revision)
        {
            let reflow = self.font_revision.is_some();
            self.cell = cell;
            self.font_size = font_size;
            self.font_revision = Some(font_revision);
            self.rows.clear();
            self.widths.clear();
            return reflow;
        }
        false
    }

    pub fn invalidate_from(&mut self, line: usize) {
        self.rows.split_off(&line);
    }

    pub fn keep(&mut self, range: Range<usize>) {
        self.rows.retain(|&line, _| range.contains(&line));
    }

    pub fn part_start(&self, line: usize, part: usize) -> Option<usize> {
        Some(self.rows.get(&line)?.part_bytes(part).start)
    }

    pub fn get(&mut self, buffer: &Buffer, number: usize, p: &Painter<'_>) -> &mut Line {
        let cell = self.cell;
        let font = Font::mono(self.font_size);
        let widths = &mut self.widths;
        self.rows.entry(number).or_insert_with(|| {
            let start = buffer.line_start(number);
            let end = buffer.line_end(number);
            let text = Cow::from(buffer.rope().byte_slice(start..end)).into_owned();
            Line::new(text, cell, buffer.indentation.width, |glyph| {
                if let Some(&width) = widths.get(glyph) {
                    return width;
                }
                let width = p.measure(font, glyph).max(cell);
                if widths.len() < 1024 && glyph.len() <= 32 {
                    widths.insert(glyph.to_owned(), width);
                }
                width
            })
        })
    }
}

#[derive(Clone, Copy)]
struct Stop {
    byte: usize,
    x: f32,
}

enum Stops {
    Ascii,
    Shaped(Vec<MetricPoint>),
}

// A run of equal grapheme widths and byte lengths needs only its endpoints.
// In particular, one Unicode edit in a multi-megabyte ASCII line must not
// turn the rest of the line into millions of individual stops.
#[derive(Clone, Copy)]
struct MetricPoint {
    index: usize,
    byte: usize,
    x: f64,
}

impl MetricPoint {
    fn run_to(self, next: Self) -> (usize, f64) {
        let count = next.index - self.index;
        (
            (next.byte - self.byte) / count,
            (next.x - self.x) / count as f64,
        )
    }
}

pub(super) struct Line {
    text: String,
    leading: usize,
    stops: Stops,
    cell: f32,
    highlights: Option<(RowMode, Vec<(Range<usize>, Tone)>)>,
    wrap: Wrap,
}

#[derive(Default)]
struct Wrap {
    width: f32,
    epoch: u64,
    parts: Vec<Part>,
}

#[derive(Clone, Copy, Default)]
struct Part {
    start: usize,
    indent: f32,
}

impl Line {
    fn new(text: String, cell: f32, tab_size: usize, measure: impl FnMut(&str) -> f32) -> Self {
        let ascii = printable_prefix(&text);
        let stops = if ascii == text.len() {
            Stops::Ascii
        } else {
            Stops::Shaped(shaped_metrics(&text, ascii, cell, tab_size, measure))
        };
        Self {
            leading: text
                .bytes()
                .take_while(|byte| matches!(byte, b' ' | b'\t'))
                .count(),
            text,
            stops,
            cell,
            highlights: None,
            wrap: Wrap {
                width: f32::INFINITY,
                parts: vec![Part::default()],
                ..Default::default()
            },
        }
    }

    fn count(&self) -> usize {
        match &self.stops {
            Stops::Ascii => self.text.len(),
            Stops::Shaped(stops) => stops.last().unwrap().index,
        }
    }

    fn stop(&self, index: usize) -> Stop {
        match &self.stops {
            Stops::Ascii => Stop {
                byte: index,
                x: index as f32 * self.cell,
            },
            Stops::Shaped(stops) => {
                let i = stops
                    .partition_point(|stop| stop.index <= index)
                    .saturating_sub(1);
                let start = stops[i];
                let (stride, advance) = stops
                    .get(i + 1)
                    .map_or((0, 0.0), |next| start.run_to(*next));
                let offset = index - start.index;
                Stop {
                    byte: start.byte + offset * stride,
                    x: (start.x + offset as f64 * advance) as f32,
                }
            }
        }
    }

    fn index_at_byte(&self, byte: usize) -> usize {
        match &self.stops {
            Stops::Ascii => byte.min(self.text.len()),
            Stops::Shaped(stops) => {
                let i = stops
                    .partition_point(|stop| stop.byte <= byte)
                    .saturating_sub(1);
                let start = stops[i];
                stops.get(i + 1).map_or(start.index, |next| {
                    start.index + (byte - start.byte) / start.run_to(*next).0
                })
            }
        }
    }

    fn index_at_x(&self, x: f32) -> usize {
        match &self.stops {
            Stops::Ascii => ((x / self.cell).max(0.0) as usize).min(self.count()),
            Stops::Shaped(stops) => {
                let i = stops
                    .partition_point(|stop| (stop.x as f32) <= x)
                    .saturating_sub(1);
                let start = stops[i];
                stops.get(i + 1).map_or(start.index, |next| {
                    let position =
                        ((f64::from(x) - start.x) / start.run_to(*next).1).max(0.0) as usize;
                    let at = (start.index + position).min(next.index - 1);
                    if at + 1 < next.index && self.stop(at + 1).x <= x {
                        at + 1
                    } else {
                        at
                    }
                })
            }
        }
    }

    pub fn x(&self, byte: usize) -> f32 {
        self.stop(self.index_at_byte(byte)).x
    }

    pub fn width(&self) -> f32 {
        self.stop(self.count()).x
    }

    pub fn byte(&self, x: f32) -> usize {
        let lower = self.index_at_x(x);
        let left = self.stop(lower);
        if lower == self.count() {
            return left.byte;
        }
        let right = self.stop(lower + 1);
        if x < (left.x + right.x) / 2.0 {
            left.byte
        } else {
            right.byte
        }
    }

    fn soft_break(&self, start: usize, cap: usize, end: usize) -> usize {
        if cap == start + 1 {
            return cap;
        }
        // Inspect only the tail of a visual row, even in multi-megabyte minified
        // files. Include right context so the cap isn't a synthetic end of text.
        let first = cap.saturating_sub(13).max(start);
        let from = self.stop(first).byte;
        let mut middle = self.stop(cap).byte;
        let limit = middle - from;
        let window = &self.text[from..self.stop((cap + 2).min(end)).byte];
        let bytes = window.as_bytes();
        if bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b' ' | b'\t'))
        {
            return bytes[..limit]
                .iter()
                .rposition(u8::is_ascii_whitespace)
                .map_or(cap, |i| first + i + 1);
        }
        if let Some(offset) = cpui::line_breaks(window)
            .take_while(|&at| at <= limit)
            .filter(|&at| at > 0)
            .last()
        {
            let index = self.index_at_byte(from + offset);
            if self.stop(index).byte == from + offset {
                return index;
            }
        }

        // A single token can exceed a row. Keep its last letter with any
        // closing marks, even if the marks extend past the lookback window.
        let mut right = self.stop(cap + 1).byte;
        let mut pair_start = None;
        for at in (start + 1..=cap).rev() {
            let left = self.stop(at - 1).byte;
            let before = &self.text[left..middle];
            let after = &self.text[middle..right];
            if matches!(after, "—" | "…") && before != after {
                pair_start.get_or_insert(at);
            }
            if cpui::allows_line_break(before, after)
                && !matches!(before, "\"" | "'")
                && !matches!(after, "\"" | "'")
            {
                return at;
            }
            right = middle;
            middle = left;
        }
        pair_start.unwrap_or(cap)
    }

    pub fn wrap(&mut self, width: f32, layout: Option<(u64, bool, &[Break])>) -> usize {
        let (epoch, hanging, breaks) = layout.unwrap_or((0, false, &[]));
        if width == self.wrap.width && epoch == self.wrap.epoch {
            return self.wrap.parts.len();
        }
        self.wrap.width = width;
        self.wrap.epoch = epoch;
        self.wrap.parts.clear();
        self.wrap.parts.push(Part::default());
        if breaks.is_empty() && self.width() <= width {
            return 1;
        }
        let mut start = 0;
        let mut indent = 0.;
        let count = self.count();
        for next in breaks
            .iter()
            .map(|next| Some(*next))
            .chain(std::iter::once(None))
        {
            let end = next.map_or(count, |next| self.index_at_byte(next.byte));
            while start < end {
                let target_x = self.stop(start).x + (width - indent).max(self.cell);
                let cap = self.index_at_x(target_x).max(start + 1);
                if cap >= end {
                    break;
                }
                start = self.soft_break(start, cap, end);
                if hanging {
                    indent = (2. * self.cell).min((width - self.cell).max(0.));
                }
                self.wrap.parts.push(Part {
                    start: self.stop(start).byte,
                    indent,
                });
            }
            if let Some(next) = next
                && end > start
                && end < count
            {
                start = end;
                indent = (f32::from(next.columns) * self.cell).min((width - self.cell).max(0.));
                self.wrap.parts.push(Part {
                    start: self.stop(start).byte,
                    indent,
                });
            }
        }
        self.wrap.parts.len()
    }

    pub fn part_at(&self, byte: usize) -> usize {
        self.wrap
            .parts
            .partition_point(|part| part.start <= byte)
            .saturating_sub(1)
    }

    pub fn part_bytes(&self, part: usize) -> Range<usize> {
        self.wrap
            .parts
            .get(part)
            .map_or(self.text.len(), |part| part.start)
            ..self
                .wrap
                .parts
                .get(part + 1)
                .map_or(self.text.len(), |part| part.start)
    }

    pub fn part_indent(&self, part: usize) -> f32 {
        self.wrap.parts.get(part).map_or(0., |part| part.indent)
    }

    pub fn byte_in_part(&self, part: usize, x: f32) -> usize {
        let range = self.part_bytes(part);
        let byte = self.byte(self.x(range.start) + x - self.part_indent(part));
        if byte >= range.end && range.end < self.text.len() {
            self.stop(self.index_at_byte(range.end).saturating_sub(1))
                .byte
                .max(range.start)
        } else {
            byte.clamp(range.start, range.end)
        }
    }

    pub fn grapheme_in_part(&self, part: usize, x: f32) -> usize {
        let range = self.part_bytes(part);
        let last = self.index_at_byte(range.end).saturating_sub(1);
        let at = self.index_at_x(self.x(range.start) + x - self.part_indent(part));
        self.stop(at.min(last)).byte.max(range.start)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn prepare(&mut self, mode: RowMode) {
        if self
            .highlights
            .as_ref()
            .is_some_and(|(current, _)| *current == mode)
        {
            return;
        }
        let mut end = self.text.len().min(MAX_HIGHLIGHT_BYTES);
        while !self.text.is_char_boundary(end) {
            end -= 1;
        }
        self.highlights = Some((mode, syntax::highlights(mode, &self.text[..end])));
    }

    /// Emit only the visible graphemes. ASCII runs are drawn together to limit command count.
    pub fn paint(&self, p: &mut Painter<'_>, palette: Palette, row: DrawLine) {
        let from = self
            .index_at_byte(row.bytes.start)
            .max(self.index_at_x(row.visible.start - row.origin));
        let to = self
            .index_at_byte(row.bytes.end)
            .min((self.index_at_x(row.visible.end - row.origin) + 1).min(self.count()));
        if row.guide > 0.0 {
            let first = ((row.visible.start - row.origin) / row.guide)
                .ceil()
                .max(1.0) as usize;
            let end = (self.x(self.leading).min(row.visible.end - row.origin) / row.guide).floor()
                as usize;
            let color = palette.border.alpha(0.7);
            for column in first..=end {
                let x = row.origin + column as f32 * row.guide;
                p.line((x, row.y), (x, row.y + self.cell * 1.7), 1.0, color);
            }
        }
        if row.whitespace {
            for index in from..to {
                let start = self.stop(index);
                let end = self.stop(index + 1);
                let marker = match &self.text[start.byte..end.byte] {
                    " " => "·",
                    "\t" => "→",
                    _ => continue,
                };
                p.text(
                    row.font,
                    (row.origin + start.x, row.y),
                    marker,
                    palette.muted.alpha(0.6),
                );
            }
        }
        let spans = self
            .highlights
            .as_ref()
            .map_or(&[][..], |(_, spans)| spans.as_slice());
        let mut i = from;
        let mut span = spans.partition_point(|(range, _)| range.end <= self.stop(i).byte);
        while i < to {
            let start = self.stop(i);
            let end = self.stop(i + 1);
            let glyph = &self.text[start.byte..end.byte];
            if glyph == "\t" {
                i += 1;
                continue;
            }
            while spans
                .get(span)
                .is_some_and(|(range, _)| range.end <= start.byte)
            {
                span += 1;
            }
            let (tone, boundary) = match spans.get(span) {
                Some((range, tone)) if range.contains(&start.byte) => (*tone, range.end),
                Some((range, _)) => (Tone::Plain, range.start),
                None => (Tone::Plain, self.text.len()),
            };
            let at = (start.x + row.origin, row.y);
            let color = tone_color(tone, palette);
            if glyph.len() == 1 && matches!(glyph.as_bytes()[0], b' '..=b'~') {
                let max = self.index_at_byte(boundary).max(i + 1).min(to);
                i = match &self.stops {
                    Stops::Ascii => max,
                    Stops::Shaped(_) => {
                        let mut j = i + 1;
                        while j < max {
                            let glyph = &self.text[self.stop(j).byte..self.stop(j + 1).byte];
                            if glyph.len() != 1 || !matches!(glyph.as_bytes()[0], b' '..=b'~') {
                                break;
                            }
                            j += 1;
                        }
                        j
                    }
                };
                p.text(
                    row.font,
                    at,
                    &self.text[start.byte..self.stop(i).byte],
                    color,
                );
            } else {
                let glyph = if glyph.starts_with(char::is_control) {
                    "·"
                } else {
                    glyph
                };
                p.text(row.font, at, glyph, color);
                i += 1;
            }
        }
    }
}

fn printable_prefix(text: &str) -> usize {
    const HIGH: u64 = u64::from_ne_bytes([0x80; 8]);
    const SPACE: u64 = u64::from_ne_bytes([b' '; 8]);
    const ONE: u64 = u64::from_ne_bytes([1; 8]);
    let mut prefix = 0;
    if text.len() >= 256 {
        for bytes in text.as_bytes().as_chunks::<8>().0 {
            let word = u64::from_ne_bytes(*bytes);
            // ASCII addition cannot carry between bytes. Set high bits before
            // subtracting spaces so that bytes below space cannot borrow either.
            if word & HIGH != 0
                || ((word | HIGH) - SPACE) & HIGH != HIGH
                || (word + ONE) & HIGH != 0
            {
                break;
            }
            prefix += 8;
        }
    }
    prefix
        + text.as_bytes()[prefix..]
            .iter()
            .take_while(|&&b| matches!(b, b' '..=b'~'))
            .count()
}

fn shaped_metrics(
    text: &str,
    mut ascii: usize,
    cell: f32,
    tab_size: usize,
    mut measure: impl FnMut(&str) -> f32,
) -> Vec<MetricPoint> {
    let cell = f64::from(cell);
    let tab = cell * tab_size.max(1) as f64;
    let mut points = Vec::new();
    let mut at = MetricPoint {
        index: 0,
        byte: 0,
        x: 0.0,
    };
    let mut last = None;
    while at.byte < text.len() {
        let rest = &text[at.byte..];
        // Leave one ASCII character beside Unicode so a following combining
        // mark can join it before we assign positions.
        let simple = if ascii == rest.len() {
            ascii
        } else {
            ascii.saturating_sub(1)
        };
        let (stride, advance, count) = if simple > 0 {
            (1, cell, simple)
        } else {
            let glyph = rest.graphemes(true).next().expect("nonempty remainder");
            let advance = match glyph {
                "\t" => ((at.x / tab).floor() + 1.0) * tab - at.x,
                _ if glyph.is_ascii() => cell,
                _ => f64::from(measure(glyph)),
            };
            (glyph.len(), advance, 1)
        };
        if last != Some((stride, advance)) {
            points.push(at);
            last = Some((stride, advance));
        }
        at.byte += stride * count;
        at.index += count;
        at.x += advance * count as f64;
        ascii = if simple > 0 {
            ascii - simple
        } else {
            printable_prefix(&text[at.byte..])
        };
    }
    points.push(at);
    points
}

pub(super) struct DrawLine {
    pub bytes: Range<usize>,
    pub visible: Range<f32>,
    pub origin: f32,
    pub y: f32,
    pub font: Font,
    pub whitespace: bool,
    pub guide: f32,
}

pub(super) fn tone_color(tone: Tone, p: Palette) -> Color {
    match tone {
        Tone::Plain => p.ink,
        Tone::Heading | Tone::Selector => p.syntax_title,
        Tone::Marker => p.syntax_punctuation,
        Tone::Keyword => p.syntax_keyword,
        Tone::Builtin => p.syntax_builtin,
        Tone::String => p.syntax_string,
        Tone::Number => p.syntax_number,
        Tone::Comment => p.syntax_comment,
        Tone::Property => p.syntax_attr,
    }
}

#[cfg(test)]
mod tests {
    use super::{Break, Line, Stops, printable_prefix};

    #[test]
    fn hit_testing_uses_tab_stops_and_whole_graphemes() {
        let row = Line::new("A\t中e\u{301}Z".into(), 10.0, 2, |s| {
            if s == "中" { 20.0 } else { 10.0 }
        });
        assert_eq!(row.width(), 60.0);
        assert_eq!(row.x(2), 20.0);
        assert_eq!(row.byte(28.0), 2);
        assert_eq!(row.byte(38.0), 5);
        assert_eq!(row.byte(47.0), 8);
        assert_eq!(row.x(6), 40.0);
    }

    #[test]
    fn wrap_boundaries_do_not_split_cjk_and_combining_characters() {
        let mut line = Line::new("中e\u{301}中文".into(), 10.0, 2, |s| {
            if s == "e\u{301}" { 10.0 } else { 20.0 }
        });
        assert_eq!(line.wrap(25.0, None), 4);
        assert_eq!(line.part_bytes(0), 0..3);
        assert_eq!(line.part_bytes(1), 3..6);
        assert_eq!(line.part_bytes(2), 6..9);
        assert_eq!(line.part_at(9), 3);
    }

    #[test]
    fn soft_wrap_keeps_punctuation_with_its_text() {
        for (text, columns, first) in [
            ("今天下雨了，带伞。", 5, "今天下雨"),
            ("甲乙丙；丁", 3, "甲乙"),
            ("甲乙丙／丁", 4, "甲乙"),
            ("甲乙丙·丁", 3, "甲乙"),
            ("甲乙丙——丁", 4, "甲乙"),
            ("甲乙丙……丁", 4, "甲乙"),
            ("甲……乙", 2, "甲"),
            ("甲乙《丙丁》", 3, "甲乙"),
            ("甲乙「丙丁」", 3, "甲乙"),
            ("甲乙丙丁！”然后", 5, "甲乙丙"),
            ("hello world!", 8, "hello "),
            ("abcdefgh, next", 8, "abcdefg"),
            ("abcdefgh(ijkl)", 9, "abcdefgh"),
            ("\"abcdefgh\"", 9, "\"abcdefg"),
            ("abcde\u{301}）》！", 6, "abcd"),
            ("abcdefghijklmnop)))))))))))))))", 30, "abcdefghijklmno"),
        ] {
            let mut line = Line::new(text.into(), 1., 4, |_| 1.);
            let count = line.wrap(columns as f32, None);
            assert_eq!(&text[line.part_bytes(0)], first, "{text}");
            let rows: Vec<_> = (0..count).map(|i| &text[line.part_bytes(i)]).collect();
            assert_eq!(rows.concat(), text);
        }
    }

    #[test]
    fn narrow_wrap_keeps_graphemes_and_respects_structural_breaks() {
        let text = "abcde,fg👩‍💻！";
        let mut line = Line::new(text.into(), 1., 4, |_| 2.);
        let breaks = [Break {
            byte: 5,
            columns: 3,
        }];
        line.wrap(4., Some((1, true, &breaks)));
        assert_eq!(line.part_bytes(0), 0..4);
        assert_eq!(line.part_indent(1), 2.);
        assert_eq!(line.part_bytes(1), 4..5);
        assert_eq!(line.part_bytes(2), 5..6);
        assert_eq!(line.part_indent(2), 3.);
        let count = line.wrap(0., None);
        assert_eq!(count, 10);
        assert_eq!(&text[line.part_bytes(8)], "👩‍💻");
        assert_eq!(&text[line.part_bytes(9)], "\u{ff01}");
    }

    #[test]
    fn a_unicode_edit_near_the_end_keeps_large_ascii_runs_sparse() {
        for tail in ["\t", "\u{7f}", "中"] {
            let text = format!("{}{tail}z", "x".repeat(259));
            assert_eq!(printable_prefix(&text), 259);
        }
        let at = 3_300_000;
        let mut value = "x".repeat(at);
        value.push_str("e\u{301}中\t末");
        let start = std::time::Instant::now();
        let mut line = Line::new(value, 8.0, 4, |s| if s == "e\u{301}" { 8.0 } else { 16.0 });
        let shaped = start.elapsed();
        assert!(matches!(&line.stops, Stops::Shaped(points) if points.len() == 6));
        assert_eq!(line.index_at_byte(at + 1), at);
        assert_eq!(line.byte(line.x(at + 3)), at + 3);
        assert_eq!(line.byte(line.x(at + 7)), at + 7);
        let total = line.wrap(800.0, None);
        assert!(total >= 33_000);
        let end = line.part_bytes(total - 1);
        assert_eq!(end.end, line.text.len());
        assert!(line.text.is_char_boundary(end.start));
        eprintln!(
            "metrics {:?}, wrap and metrics {:?}",
            shaped,
            start.elapsed()
        );
    }
}
