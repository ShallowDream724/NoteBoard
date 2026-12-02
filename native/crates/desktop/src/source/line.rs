use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use cpui::{Color, Font, Painter};
use unicode_segmentation::UnicodeSegmentation;

use super::buffer::Buffer;
use super::syntax::{self, RowMode, Tone};
use crate::palette::Palette;

const MAX_HIGHLIGHT_BYTES: usize = 16_384;

#[derive(Default)]
pub(super) struct Lines {
    rows: BTreeMap<usize, Line>,
    widths: HashMap<String, f32>,
    pub cell: f32,
    font_size: f32,
}

impl Lines {
    pub fn set_metrics(&mut self, font_size: f32, cell: f32) {
        if self.cell != cell || self.font_size != font_size {
            self.cell = cell;
            self.font_size = font_size;
            self.rows.clear();
            self.widths.clear();
        }
    }

    pub fn invalidate_from(&mut self, line: usize) {
        self.rows.split_off(&line);
    }

    pub fn keep(&mut self, range: Range<usize>) {
        self.rows.retain(|&line, _| range.contains(&line));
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
    Shaped(Vec<Stop>),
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
    starts: Vec<usize>,
}

impl Line {
    fn new(text: String, cell: f32, tab_size: usize, mut measure: impl FnMut(&str) -> f32) -> Self {
        let stops = if text.bytes().all(|b| matches!(b, b' '..=b'~')) {
            Stops::Ascii
        } else {
            let mut stops = Vec::new();
            let mut x = 0.0;
            for (byte, glyph) in text.grapheme_indices(true) {
                stops.push(Stop { byte, x });
                x += match glyph {
                    "\t" => {
                        let tab = cell * tab_size as f32;
                        ((x / tab).floor() + 1.0) * tab - x
                    }
                    _ if glyph.is_ascii() => cell,
                    _ => measure(glyph),
                };
            }
            stops.push(Stop {
                byte: text.len(),
                x,
            });
            Stops::Shaped(stops)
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
                starts: vec![0],
            },
        }
    }

    fn count(&self) -> usize {
        match &self.stops {
            Stops::Ascii => self.text.len(),
            Stops::Shaped(stops) => stops.len() - 1,
        }
    }

    fn stop(&self, index: usize) -> Stop {
        match &self.stops {
            Stops::Ascii => Stop {
                byte: index,
                x: index as f32 * self.cell,
            },
            Stops::Shaped(stops) => stops[index],
        }
    }

    fn index_at_byte(&self, byte: usize) -> usize {
        match &self.stops {
            Stops::Ascii => byte.min(self.text.len()),
            Stops::Shaped(stops) => stops
                .partition_point(|stop| stop.byte <= byte)
                .saturating_sub(1),
        }
    }

    fn index_at_x(&self, x: f32) -> usize {
        match &self.stops {
            Stops::Ascii => ((x / self.cell).max(0.0) as usize).min(self.count()),
            Stops::Shaped(stops) => stops.partition_point(|stop| stop.x <= x).saturating_sub(1),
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

    pub fn wrap(&mut self, width: f32) -> usize {
        if width == self.wrap.width {
            return self.wrap.starts.len();
        }
        self.wrap.width = width;
        self.wrap.starts.clear();
        self.wrap.starts.push(0);
        if self.width() <= width {
            return 1;
        }
        let mut start = 0;
        let count = self.count();
        while start < count {
            let target_x = self.stop(start).x + width;
            let cap = self.index_at_x(target_x).max(start + 1);
            if cap >= count {
                break;
            }
            let preferred = (cap.saturating_sub(12).max(start + 1)..=cap)
                .rev()
                .find(|&at| {
                    self.text[self.stop(at - 1).byte..self.stop(at).byte]
                        .starts_with(char::is_whitespace)
                });
            start = preferred.unwrap_or(cap);
            self.wrap.starts.push(self.stop(start).byte);
        }
        self.wrap.starts.len()
    }

    pub fn part_at(&self, byte: usize) -> usize {
        self.wrap
            .starts
            .partition_point(|&i| i <= byte)
            .saturating_sub(1)
    }

    pub fn part_bytes(&self, part: usize) -> Range<usize> {
        self.wrap
            .starts
            .get(part)
            .copied()
            .unwrap_or(self.text.len())
            ..self
                .wrap
                .starts
                .get(part + 1)
                .copied()
                .unwrap_or(self.text.len())
    }

    pub fn byte_in_part(&self, part: usize, x: f32) -> usize {
        let range = self.part_bytes(part);
        let byte = self.byte(self.x(range.start) + x);
        if byte >= range.end && range.end < self.text.len() {
            self.stop(self.index_at_byte(range.end).saturating_sub(1))
                .byte
                .max(range.start)
        } else {
            byte.clamp(range.start, range.end)
        }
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

pub(super) struct DrawLine {
    pub bytes: Range<usize>,
    pub visible: Range<f32>,
    pub origin: f32,
    pub y: f32,
    pub font: Font,
    pub whitespace: bool,
    pub guide: f32,
}

fn tone_color(tone: Tone, p: Palette) -> Color {
    let paired = |dark, light| Color::hex(if p.dark { dark } else { light });
    match tone {
        Tone::Plain => p.ink,
        Tone::Heading => p.accent,
        Tone::Marker => p.muted,
        Tone::Keyword => paired(0xC9A5ED, 0x703991),
        Tone::String => paired(0xA8CB9A, 0x39622D),
        Tone::Number => paired(0xEABB80, 0x975618),
        Tone::Comment => p.muted,
    }
}

#[cfg(test)]
mod tests {
    use super::Line;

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
        assert_eq!(line.wrap(25.0), 4);
        assert_eq!(line.part_bytes(0), 0..3);
        assert_eq!(line.part_bytes(1), 3..6);
        assert_eq!(line.part_bytes(2), 6..9);
        assert_eq!(line.part_at(9), 3);
    }
}
