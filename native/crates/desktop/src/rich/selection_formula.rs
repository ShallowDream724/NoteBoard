use super::{Fragment, Line, Region};
use crate::rich::attr;
use crate::source::embedded::Decorations;
use cpui::{Color, Font, Key, Painter, Place, Rect, Shortcut, Ui};
use noteboard_document::SemanticAnchor;
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

pub(in crate::rich) struct FormulaEditor {
    anchor: usize,
    head: usize,
    dragging: bool,
    closing_delimiter: Option<char>,
    colors: Decorations,
    pub(super) blur_to: Option<SemanticAnchor>,
}

pub(super) enum Outcome {
    Continue,
    ExitLeft,
    Finish,
    Remove,
}

pub(super) struct InlineSource {
    pub(super) child: usize,
    pub(super) prefix: usize,
    pub(super) text: String,
}

impl InlineSource {
    pub(super) fn new(child: usize, node: &Value, text: &str) -> (Self, Value) {
        let (open, close) = match attr(node, "delimiter") {
            "\\(" => ("\\(", "\\)"),
            _ => ("$", "$"),
        };
        let source = Self {
            child,
            prefix: open.len(),
            text: format!("{open}{text}{close}"),
        };
        let node = json!({"type":"text", "text":source.text,
            "marks":[{"type":"mathSource"}]});
        (source, node)
    }

    pub(super) fn offset(&self, anchor: &SemanticAnchor, len: usize) -> usize {
        anchor.byte_in_value.saturating_sub(self.prefix).min(len)
    }

    fn matches(&self, value: &str) -> bool {
        self.text.get(self.prefix..self.text.len() - self.prefix) == Some(value)
    }

    // Both caret stops and the painted runs come from the same grapheme layout.
    // Only the display has delimiters. Syntax ranges are in unwrapped LaTeX bytes.
    pub(super) fn paint(
        &self,
        p: &mut Painter<'_>,
        line: &Line,
        fragment: &Fragment,
        font: Font,
        top: f32,
        colors: &Decorations,
        palette: crate::Palette,
        selected: std::ops::Range<usize>,
        selection_color: Color,
    ) {
        let begin = *fragment.stops.start();
        let end = *fragment.stops.end();
        let mut token = colors
            .foreground
            .partition_point(|(range, _)| range.end + self.prefix <= line.stops[begin].byte);
        let mut start = begin;
        let mut previous = None;
        let flush = |p: &mut Painter<'_>, first: usize, last: usize, color| {
            let at = line.stops[first];
            p.text(
                font,
                (line.origin + at.x, top),
                &self.text[at.byte..line.stops[last].byte],
                color,
            );
        };
        for slot in begin..end {
            let at = line.stops[slot];
            let color = if selected.contains(&slot) {
                selection_color
            } else if at.byte < self.prefix || at.byte >= self.text.len() - self.prefix {
                palette.muted
            } else {
                let byte = at.byte - self.prefix;
                if let Some((_, color)) = colors
                    .background
                    .iter()
                    .find(|(range, _)| range.contains(&byte))
                {
                    let height = p.font_line_height(font);
                    p.rounded(
                        Rect::new(
                            line.origin + at.x,
                            top,
                            line.stops[slot + 1].x - at.x,
                            height,
                        ),
                        2.,
                        *color,
                    );
                }
                while colors
                    .foreground
                    .get(token)
                    .is_some_and(|(span, _)| span.end <= byte)
                {
                    token += 1;
                }
                colors
                    .foreground
                    .get(token)
                    .filter(|(span, _)| span.contains(&byte))
                    .map_or(palette.ink, |(_, color)| *color)
            };
            if let Some(last) = previous.replace(color)
                && last != color
            {
                flush(p, start, slot, last);
                start = slot;
            }
        }
        if let Some(color) = previous {
            flush(p, start, end, color);
        }
    }

    pub(super) fn anchor(&self, region: &Region, byte: usize) -> SemanticAnchor {
        SemanticAnchor {
            block_index: region.block,
            path: region.path.iter().copied().chain([self.child]).collect(),
            byte_in_value: byte + self.prefix,
        }
    }

    pub(super) fn move_vertically(
        &self,
        region: &Region,
        at: usize,
        down: bool,
        len: usize,
    ) -> usize {
        let Some((row, stop)) = region.locate(&self.anchor(region, at)) else {
            return at;
        };
        let target = if down {
            row.checked_add(1)
        } else {
            row.checked_sub(1)
        };
        let Some(line) = target.and_then(|row| region.layout.lines.get(row)) else {
            return if down { len } else { 0 };
        };
        let old = &region.layout.lines[row];
        let x = region.rect.x + old.origin + old.stops[stop].x;
        self.hit_on_line(region, line, x, len)
    }

    fn hit_on_line(&self, region: &Region, line: &Line, x: f32, len: usize) -> usize {
        let at = region.nearest(line, x);
        match at.path.last().copied().unwrap_or(0).cmp(&self.child) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Greater => len,
            std::cmp::Ordering::Equal => self.offset(&at, len),
        }
    }

    pub(super) fn hit(&self, region: &Region, x: f32, y: f32, len: usize) -> usize {
        let row = ((y - region.rect.y) / region.layout.line_height).max(0.0) as usize;
        let line = &region.layout.lines[row.min(region.layout.lines.len() - 1)];
        self.hit_on_line(region, line, x, len)
    }

    fn preview_position(&self, region: &Region, viewport: Rect) -> Option<Rect> {
        let mut matches = region
            .layout
            .lines
            .iter()
            .enumerate()
            .filter_map(|(row, line)| {
                let start = line.fragments.iter().find(|run| run.child == self.child)?;
                let x = region.rect.x + line.origin + line.stops[*start.stops.start()].x;
                let y = region.rect.y + row as f32 * region.layout.line_height;
                Some((x, y))
            });
        let (first_x, first_y) = matches.next()?;
        let (_, last_y) = matches.last().unwrap_or((first_x, first_y));
        let left = viewport.x.max(region.rect.x);
        let right = viewport.right().min(region.rect.right());
        let top = last_y + region.layout.line_height + 5.0;
        let usable = viewport.bottom() - top;
        (left < right && first_y < viewport.bottom() && top > viewport.y && usable >= 24.0)
            .then(|| Rect::new(first_x.clamp(left, right), top, right - left, usable))
    }
}

pub(super) fn preview(
    ui: &mut Ui<'_>,
    source: &InlineSource,
    region: &Region,
    viewport: Rect,
    value: &str,
    style: super::TextStyle<'_>,
    palette: crate::Palette,
    dpi: u16,
) {
    let Some(rect) = source.preview_position(region, viewport) else {
        return;
    };
    if value.trim().is_empty() || !style.render_math {
        return;
    }
    use super::{assets, theme};
    let result = assets::request(
        ui,
        assets::Key::Math(
            value.into(),
            false,
            theme(palette),
            dpi,
        ),
        true,
    );
    let assets::Preview::Ready(bitmap) = result else {
        return;
    };
    let (w, h) = bitmap.logical_size;
    let width = (w + 22.0).min(rect.w);
    let right = viewport.right().min(region.rect.right());
    let x = rect.x.min(right - width);
    let height = (h + 14.0).min(rect.h.min(288.0).min(ui.window_size().1 * 0.4));
    ui.overlay(Place::At(x, rect.y))
        .w(width)
        .h(height)
        .bg(palette.paper)
        .border(1, palette.border)
        .rounded(4)
        .children(|ui| {
            ui.scroll().w(width).h(height).children(|ui| {
                ui.column().w(w + 22.0).px(11).py(7).children(|ui| {
                    ui.image(&bitmap.bitmap).size(w, h).alt(value);
                });
            });
        });
}

impl FormulaEditor {
    pub(in crate::rich) fn new(text: &str) -> Self {
        Self {
            anchor: text.len(),
            head: text.len(),
            dragging: false,
            closing_delimiter: None,
            colors: Decorations::default(),
            blur_to: None,
        }
    }

    pub(in crate::rich) fn close_on(&mut self, delimiter: char) {
        self.closing_delimiter = matches!(delimiter, '$' | '￥' | '¥').then_some(delimiter);
    }

    pub(super) fn selection(&self, source: &InlineSource, region: &Region) -> super::Selection {
        (
            source.anchor(region, self.anchor),
            source.anchor(region, self.head),
        )
    }

    pub(super) fn point(&mut self, byte: usize, press: bool, shift: bool, down: bool) {
        if press {
            self.dragging = true;
            self.move_to(byte, shift);
        } else if self.dragging && down {
            self.move_to(byte, true);
        } else if !down {
            self.dragging = false;
        }
    }

    fn move_to(&mut self, byte: usize, extend: bool) {
        self.head = byte;
        if !extend {
            self.anchor = byte;
        }
    }

    fn range(&self) -> std::ops::Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }

    pub(super) fn highlights(&mut self, value: &str, palette: crate::Palette) -> &Decorations {
        self.colors
            .update("latex", value, Some(self.range()), palette);
        &self.colors
    }

    fn insert(&mut self, value: &mut String, text: &str) {
        let range = self.range();
        self.move_to(range.start + text.len(), false);
        value.replace_range(range, text);
    }

    pub(super) fn input(
        &mut self,
        ui: &mut Ui<'_>,
        value: &mut String,
        source: &InlineSource,
        region: &Region,
    ) -> Outcome {
        let input = ui.input();
        let composing = !input.preedit.is_empty();
        let shift = input.shift;
        let command = input.command;
        let finish = input.shortcuts.contains(&Shortcut::command(Key::Enter));
        let keys = input.keys.clone();
        if !composing && self.head == value.len() && self.range().is_empty()
            && !input.shortcuts.contains(&Shortcut::command('v'))
            && self.closing_delimiter.is_some_and(|delimiter| {
                let mut chars = input.text.chars();
                chars.next() == Some(delimiter) && chars.next().is_none()
            })
        {
            return Outcome::Finish;
        }
        if !input.text.is_empty() {
            self.insert(value, &input.text.replace("\r\n", "\n").replace('\r', "\n"));
            ui.request_repaint();
        }
        if composing {
            return Outcome::Continue;
        }
        if finish {
            return Outcome::Finish;
        }
        for key in keys {
            let range = self.range();
            let before = &value[..self.head];
            let after = &value[self.head..];
            match key {
                Key::Escape => return Outcome::Finish,
                Key::Enter if !shift => return Outcome::Finish,
                Key::Enter => self.insert(value, "\n"),
                Key::Backspace | Key::Delete if value.trim().is_empty() => return Outcome::Remove,
                Key::Left | Key::WordLeft if !shift && range.is_empty() && self.head == 0 => {
                    return Outcome::ExitLeft;
                }
                Key::Right | Key::WordRight
                    if !shift && range.is_empty() && self.head == value.len() =>
                {
                    return Outcome::Finish;
                }
                Key::Backspace | Key::Delete => {
                    if range.is_empty() {
                        self.anchor = if key == Key::Backspace {
                            previous(before)
                        } else {
                            self.head + next(after)
                        };
                    }
                    self.insert(value, "");
                }
                Key::SelectAll => {
                    self.anchor = 0;
                    self.head = value.len();
                }
                Key::Copy | Key::Cut if !range.is_empty() => {
                    ui.copy_text(&value[range]);
                    if key == Key::Cut {
                        self.insert(value, "");
                    }
                }
                Key::Left | Key::Right if !shift && !range.is_empty() => {
                    self.move_to(
                        if key == Key::Left {
                            range.start
                        } else {
                            range.end
                        },
                        false,
                    );
                }
                Key::Left => self.move_to(previous(before), shift),
                Key::Right => self.move_to(self.head + next(after), shift),
                Key::WordLeft => self.move_to(
                    before
                        .unicode_word_indices()
                        .next_back()
                        .map_or(0, |(offset, _)| offset),
                    shift,
                ),
                Key::WordRight => self.move_to(
                    self.head
                        + after
                            .unicode_word_indices()
                            .next()
                            .map_or(after.len(), |(offset, word)| offset + word.len()),
                    shift,
                ),
                Key::Home => self.move_to(
                    if command {
                        0
                    } else {
                        before.rfind('\n').map_or(0, |i| i + 1)
                    },
                    shift,
                ),
                Key::End => self.move_to(
                    if command {
                        value.len()
                    } else {
                        self.head + after.find('\n').unwrap_or(after.len())
                    },
                    shift,
                ),
                Key::Up | Key::Down if source.matches(value) => {
                    self.move_to(
                        source.move_vertically(region, self.head, key == Key::Down, value.len()),
                        shift,
                    );
                }
                _ => {}
            }
            ui.request_repaint();
        }
        Outcome::Continue
    }
}

fn previous(value: &str) -> usize {
    value
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(offset, _)| offset)
}

fn next(value: &str) -> usize {
    value.graphemes(true).next().map_or(0, str::len)
}
