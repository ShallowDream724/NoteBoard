//! Editing a text input: where characters are, and what the pointer, touch and keys do to the
//! text and its caret.

use std::borrow::Cow;
use std::ops::Range;

use cpui_render::{Direction, Font, Rect, Renderer};
use unicode_bidi::BidiClass;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::context::Context;
use crate::context::touch::{EditCommand, move_end};
use crate::edit::{self, Affinity, Cursor};
use crate::element::Content;
use crate::id::Id;
use crate::input::{Key, Shortcut};
use crate::ui::{Response, Ui};
use crate::wrap::Wrapped;

pub(super) const DOT: &str = "•";

/// One dot per character. Does not allocate up to the length of the built-in dot string.
pub(super) fn masked(value: &str) -> Cow<'static, str> {
    const DOTS: &str = "••••••••••••••••••••••••••••••••••••••••••••••••••••••••••••••••";
    let count = value.chars().count();
    match DOTS.get(..count * DOT.len()) {
        Some(dots) => Cow::Borrowed(dots),
        None => Cow::Owned(DOT.repeat(count)),
    }
}

/// Whether `text[start..end]` is drawn in bidi order: in a right-to-left paragraph, or with
/// right-to-left letters. Elsewhere visual and logical order agree.
fn bidi(text: &str, (start, end): (usize, usize)) -> bool {
    let line = &text[start..end];
    crate::wrap::paragraph_dir(text, start).is_rtl()
        || (!line.is_ascii()
            && line.chars().any(|c| {
                matches!(
                    unicode_bidi::bidi_class(c),
                    BidiClass::R | BidiClass::AL | BidiClass::RLE | BidiClass::RLO | BidiClass::RLI
                )
            }))
}

pub(super) struct Layout<'r> {
    pub(super) renderer: &'r Renderer,
    pub(super) size: f32,
    pub(super) advance: f32,
    /// Measured as dots; positions remain byte positions in the real text.
    pub(super) password: bool,
}

impl Layout<'_> {
    pub(super) fn width(&self, s: &str) -> f32 {
        self.renderer.font_system().measure(Font::ui(self.size), s)
    }

    /// The line `pos` is on: the last one starting at or before it.
    pub(super) fn line_of(lines: &[(usize, usize)], pos: usize) -> usize {
        lines.partition_point(|&(start, _)| start <= pos).saturating_sub(1)
    }

    pub(super) fn face(&self) -> Font {
        Font::ui(self.size)
    }

    pub(super) fn shown_width(&self, text: &str) -> f32 {
        if self.password {
            self.width(&masked(text))
        } else {
            self.width(text)
        }
    }

    /// Moves to the next visual grapheme or word in the direction of the key, from `pos` drawn
    /// against its `affinity` side. Returns the new position and the side its caret is drawn
    /// against.
    fn horizontal(
        &self,
        text: &str,
        lines: &[(usize, usize)],
        (pos, affinity): (usize, Affinity),
        right: bool,
        word: bool,
    ) -> (usize, Affinity) {
        let mut row = Self::line_of(lines, pos);
        // A row drawn in logical order moves logically, as long as the caret stays on it or lands
        // on another such row; otherwise it must enter that row by its painted edge.
        let visual = |row: usize| bidi(text, lines[row]);
        if self.password || !visual(row) {
            let next = match (right, word) {
                (true, true) => edit::next_word(text, pos),
                (false, true) => edit::prev_word(text, pos),
                (true, false) => edit::next_grapheme(text, pos),
                (false, false) => edit::prev_grapheme(text, pos),
            };
            let landed = Self::line_of(lines, next);
            if self.password || landed == row || !visual(landed) {
                return (next, Affinity::Before);
            }
        }

        // Whether a line break, not a soft wrap, separates row `r` from the next.
        let broken = |r: usize| text[lines[r].1..lines[r + 1].0].contains(['\n', '\r']);
        // The first and last rows of the paragraph row `r` is in.
        let paragraph = |r: usize| {
            let (mut first, mut last) = (r, r);
            while first > 0 && !broken(first - 1) {
                first -= 1;
            }
            while last + 1 < lines.len() && !broken(last) {
                last += 1;
            }
            (first, last)
        };
        // Right moves down the text when the text starts left to right, and up otherwise.
        let ahead = right != crate::wrap::paragraph_dir(text, 0).is_rtl();
        // On the caret's row, start from where it is painted; on the next rows, from the edge
        // the caret enters by, so that the nearest stop is the one painted closest to that edge.
        let mut from = None;
        loop {
            let (start, end) = lines[row];
            let line = &text[start..end];
            let dir = crate::wrap::paragraph_dir(text, start);
            let at = pos.clamp(start, end) - start;
            let x = from.unwrap_or_else(|| self.caret_x(line, dir, at, affinity));
            // A soft wrap shares its offset between two rows, and the caret there is painted on
            // the following one, wherever that row's bidi order puts it: reach it only by entering
            // that row. Nor does entering a row land on the caret's own offset.
            let shared = lines.get(row + 1).is_some_and(|next| next.0 == end);
            let skip =
                |i: usize| (shared && i == line.len()) || (from.is_some() && start + i == pos);
            if let Some((next, side)) = self.visual_neighbor(line, dir, x, right, word, skip) {
                return (start + next, side);
            }
            // An empty line has no stops to compare but its start.
            if from.is_some() && line.is_empty() && start != pos {
                return (start, Affinity::Before);
            }
            // Within a paragraph the key goes on to the row its direction leads to.
            let down = right != dir.is_rtl();
            let within = if down {
                (row + 1 < lines.len() && !broken(row)).then(|| row + 1)
            } else {
                (row > 0 && !broken(row - 1)).then(|| row - 1)
            };
            row = match within {
                Some(next) => next,
                // At the paragraph's end it moves to the next paragraph in the text's direction,
                // whatever that paragraph's own direction, so paragraphs of both directions
                // cannot send the caret back and forth. It enters by the end from which the key
                // crosses that paragraph.
                None => {
                    let (first, last) = paragraph(row);
                    let next = if ahead {
                        Some(last + 1)
                    } else {
                        first.checked_sub(1)
                    };
                    let Some(next) = next.filter(|&next| next < lines.len()) else {
                        return (pos, affinity);
                    };
                    let (first, last) = paragraph(next);
                    let dir = crate::wrap::paragraph_dir(text, lines[next].0);
                    if right != dir.is_rtl() { first } else { last }
                }
            };
            from = Some(if right {
                f32::NEG_INFINITY
            } else {
                f32::INFINITY
            });
        }
    }

    /// The stop nearest `from` in the direction of the key, and the side its caret is drawn
    /// against.
    ///
    /// Each boundary of `line` is a stop against the character before it and one against the
    /// character after it. They are drawn apart where those characters are, as where the
    /// direction changes, and there every place on screen is a stop. Where two stops share a
    /// place, the key stops against the character it just crossed, on that character's far side.
    fn visual_neighbor(
        &self,
        line: &str,
        dir: Direction,
        from: f32,
        right: bool,
        word: bool,
        skip: impl Fn(usize) -> bool,
    ) -> Option<(usize, Affinity)> {
        const SAME: f32 = 1.0 / 1024.0;
        let fonts = self.renderer.font_system();
        let mut stops = if word {
            let mut stops = vec![0];
            stops.extend(
                line.split_word_bound_indices()
                    .filter(|(_, part)| part.chars().any(char::is_alphanumeric))
                    .map(|(i, part)| {
                        if right != Direction::of(part).is_rtl() {
                            i + part.len()
                        } else {
                            i
                        }
                    }),
            );
            stops.sort_unstable();
            stops.dedup();
            stops
        } else {
            line.grapheme_indices(true).map(|(i, _)| i).collect()
        };
        stops.push(line.len());
        stops.retain(|&i| !skip(i));
        // The nearest stop: its x, whether it is on the far side of its character, and itself.
        let mut best: Option<(f32, bool, usize, Affinity)> = None;
        fonts.clusters(self.face(), line, dir, |cluster| {
            let (a, b) = (cluster.range.start, cluster.range.end);
            let first = stops.partition_point(|&i| i < a);
            let last = stops.partition_point(|&i| i <= b);
            let count = line[a..b].chars().count().max(1);
            for &i in &stops[first..last] {
                // A cluster's start is against it, its end and inner boundaries before them.
                let side = if i == a && a < b {
                    Affinity::After
                } else {
                    Affinity::Before
                };
                let fraction = line[a..i].chars().count() as f32 / count as f32;
                let fraction = if cluster.rtl {
                    1.0 - fraction
                } else {
                    fraction
                };
                let x = cluster.x + cluster.width * fraction;
                if (if right { x - from } else { from - x }) <= SAME {
                    continue;
                }
                let far = if right {
                    x >= cluster.x + cluster.width - SAME
                } else {
                    x <= cluster.x + SAME
                };
                let better = best.is_none_or(|(best_x, best_far, ..)| {
                    let nearer = if right {
                        x < best_x - SAME
                    } else {
                        x > best_x + SAME
                    };
                    nearer || ((x - best_x).abs() <= SAME && far && !best_far)
                });
                if better {
                    best = Some((x, far, i, side));
                }
            }
        });
        best.map(|(.., i, side)| (i, side))
    }

    /// The caret x at byte `at` of `line`, drawn against its `affinity` side.
    fn caret_x(&self, line: &str, dir: Direction, at: usize, affinity: Affinity) -> f32 {
        let fonts = self.renderer.font_system();
        if affinity == Affinity::After && at < line.len() {
            let mut after = None;
            fonts.clusters(self.face(), line, dir, |cluster| {
                if cluster.range.start == at {
                    after = Some(match cluster.rtl {
                        true => cluster.x + cluster.width,
                        false => cluster.x,
                    });
                }
            });
            if let Some(x) = after {
                return x;
            }
        }
        fonts.caret_x(self.face(), line, dir, at)
    }

    /// The position of `pos`, drawn against its `affinity` side, from the text area's top left,
    /// before scrolling.
    pub(super) fn point(
        &self,
        text: &str,
        lines: &[(usize, usize)],
        (pos, affinity): (usize, Affinity),
    ) -> (f32, f32) {
        if self.password {
            let dots = masked(text);
            let at = text[..pos.min(text.len())].chars().count() * DOT.len();
            let dir = crate::wrap::paragraph_dir(&dots, 0);
            return (
                self.renderer.font_system().caret_x(self.face(), &dots, dir, at),
                0.0,
            );
        }
        let i = Self::line_of(lines, pos);
        let (start, end) = lines[i];
        let dir = crate::wrap::paragraph_dir(text, start);
        let at = pos.clamp(start, end) - start;
        (
            self.caret_x(&text[start..end], dir, at, affinity),
            i as f32 * self.advance,
        )
    }

    /// The byte position nearest `(x, y)`, from the text area's top left, before scrolling, and
    /// the side whose caret is drawn nearer.
    pub(super) fn offset(
        &self,
        text: &str,
        lines: &[(usize, usize)],
        (x, y): (f32, f32),
    ) -> (usize, Affinity) {
        if self.password {
            let dots = masked(text);
            let dir = crate::wrap::paragraph_dir(&dots, 0);
            let dot = self.renderer.font_system().index_at(self.face(), &dots, dir, x) / DOT.len();
            let pos = text.char_indices().nth(dot).map_or(text.len(), |(i, _)| i);
            return (pos, Affinity::Before);
        }
        let i = ((y / self.advance).floor().max(0.0) as usize).min(lines.len() - 1);
        let (start, end) = lines[i];
        let (line, dir) = (&text[start..end], crate::wrap::paragraph_dir(text, start));
        let at = self.renderer.font_system().index_at(self.face(), line, dir, x);
        // Where the direction changes, the position nearest `x` may be drawn against the
        // character after it.
        let side = if bidi(text, (start, end)) {
            let before = self.caret_x(line, dir, at, Affinity::Before);
            let after = self.caret_x(line, dir, at, Affinity::After);
            if (x - after).abs() < (x - before).abs() {
                Affinity::After
            } else {
                Affinity::Before
            }
        } else {
            Affinity::Before
        };
        (start + at, side)
    }
}

/// Returns `text` as typed or pasted into the input: line breaks become spaces in a single line.
fn flatten(text: &str, multiline: bool) -> Cow<'_, str> {
    if multiline || !text.contains(['\n', '\r']) {
        text.into()
    } else {
        text.replace(['\n', '\r'], " ").into()
    }
}

/// The text of an input being edited this frame: its caret, its lines and its limits.
pub(super) struct Editor<'v, 'r> {
    pub(super) id: Id,
    pub(super) value: &'v mut String,
    pub(super) cursor: Cursor,
    /// Byte ranges of the lines; one without wrapping.
    pub(super) lines: Vec<(usize, usize)>,
    /// What a multiline input's `lines` were wrapped from, kept between frames.
    pub(super) wrapped: Wrapped,
    pub(super) layout: Layout<'r>,
    /// The width lines wrap at, for a multiline input.
    pub(super) wrap: Option<f32>,
    pub(super) multiline: bool,
    pub(super) read_only: bool,
    pub(super) max_length: Option<usize>,
}

impl Editor<'_, '_> {
    /// Splits the text into lines again, after it changed. A multiline input wraps again only
    /// the paragraphs that changed since its last frame.
    pub(super) fn relayout(&mut self) {
        let Some(width) = self.wrap else {
            self.lines.clear();
            self.lines.push((0, self.value.len()));
            return;
        };
        let layout = &self.layout;
        let measure = (
            layout.size.to_bits(),
            layout.renderer.font_system().revision(),
        );
        let width_of = |s: &str| layout.width(s);
        (self.wrapped).rewrap(self.value, width, measure, width_of, &mut self.lines);
    }

    /// The position of `pos` from the text area's top left, before scrolling.
    pub(super) fn point(&self, pos: usize) -> (f32, f32) {
        self.layout.point(self.value, &self.lines, (pos, Affinity::Before))
    }

    /// The position of the caret, drawn against its side, from the text area's top left.
    pub(super) fn caret_point(&self) -> (f32, f32) {
        let Cursor {
            caret, affinity, ..
        } = self.cursor;
        self.layout.point(self.value, &self.lines, (caret, affinity))
    }

    /// The byte position nearest `at`, from the text area's top left, before scrolling, and the
    /// side its caret is drawn against.
    fn offset(&self, at: (f32, f32)) -> (usize, Affinity) {
        self.layout.offset(self.value, &self.lines, at)
    }

    /// Replaces the selection with what of `text` fits the length limit. Returns whether the
    /// text changed; pasting nothing keeps the selection.
    fn insert(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let (value, cursor) = (&mut *self.value, &mut self.cursor);
        let Some(limit) = self.max_length else {
            edit::replace(value, cursor, text);
            return true;
        };
        let kept = value.chars().count() - value[cursor.selection()].chars().count();
        let room = limit.saturating_sub(kept);
        let end = text.char_indices().nth(room).map_or(text.len(), |(i, _)| i);
        let fits = end > 0 || cursor.has_selection();
        if fits {
            edit::replace(value, cursor, &text[..end]);
        }
        fits
    }

    /// Selects the word at `pos`. A password is one word, so word boundaries stay hidden.
    fn select_word(&mut self, pos: usize) {
        let word = match self.layout.password {
            true => 0..self.value.len(),
            false => edit::word_at(self.value, pos),
        };
        self.cursor = Cursor::span(word.start, word.end);
    }

    /// Replaces the text with one set by assistive technology, within the limits of typing and
    /// pasting. Returns whether the text changed.
    pub(super) fn set(&mut self, mut text: String) -> bool {
        if text.contains('\r') {
            text = text.replace("\r\n", "\n").replace('\r', "\n");
        }
        if !self.multiline {
            text = text.replace('\n', " ");
        }
        if let Some((end, _)) = self.max_length.and_then(|limit| text.char_indices().nth(limit)) {
            text.truncate(end);
        }
        let changed = *self.value != text;
        *self.value = text;
        changed
    }

    /// A press places the caret, a double click selects a word, a triple click everything, and
    /// a drag extends the selection. `at` is the pointer in the text area.
    pub(super) fn pointer(&mut self, ctx: &mut Context, id: Id, at: (f32, f32)) {
        if ctx.input.pressed && ctx.hot == Some(id) {
            ctx.focus = Some(id);
            ctx.focus_claimed = true;
            ctx.focus_visible = false;
            let (pos, side) = self.offset(at);
            match ctx.clicks {
                2 => self.select_word(pos),
                n if n >= 3 => self.cursor = Cursor::all(self.value),
                _ => self.cursor.move_to_side(pos, side, ctx.input.shift),
            }
        } else if ctx.active == Some(id) && ctx.dragged() {
            let (pos, side) = self.offset(at);
            self.cursor.move_to_side(pos, side, true);
        }
    }

    /// A long press at `at` selects the word there and shows the touch handles.
    pub(super) fn long_press(&mut self, ctx: &mut Context, id: Id, at: (f32, f32)) {
        let (pos, _) = self.offset(at);
        self.select_word(pos);
        (ctx.focus, ctx.touch.owner) = (Some(id), Some(id));
    }

    /// Follows a dragged selection handle and runs a command of the touch edit menu. `to_text`
    /// maps a window position into the text area. Returns whether the text changed.
    pub(super) fn touch(
        &mut self,
        ctx: &mut Context,
        to_text: impl Fn((f32, f32)) -> (f32, f32),
    ) -> bool {
        if let Some((end, at)) = ctx.touch.drag {
            self.cursor = move_end(self.cursor, end, self.offset(to_text(at)).0);
        }
        let (password, read_only) = (self.layout.password, self.read_only);
        let command = ctx.touch.command.take();
        let command = command
            .filter(|c| !(password && matches!(c, EditCommand::Copy | EditCommand::Cut)))
            .filter(|c| !(read_only && matches!(c, EditCommand::Cut | EditCommand::Paste)));
        if matches!(command, Some(EditCommand::Copy | EditCommand::Cut)) {
            ctx.clipboard = Some(self.value[self.cursor.selection()].to_owned());
        }
        let edited = match command {
            Some(EditCommand::Cut) => edit::delete(self.value, &mut self.cursor),
            Some(EditCommand::Paste) => {
                let text = crate::platform::clipboard_text().unwrap_or_default();
                self.insert(&flatten(&text, self.multiline))
            }
            Some(EditCommand::SelectAll) => {
                self.cursor = Cursor::all(self.value);
                false
            }
            Some(EditCommand::Copy) | None => false,
        };
        if matches!(
            command,
            Some(EditCommand::Copy | EditCommand::Cut | EditCommand::Paste)
        ) {
            ctx.touch.owner = None;
        }
        if edited {
            self.relayout();
        }
        edited
    }

    /// Applies what was typed and the keys pressed this frame, and records a change or a
    /// submission in `response`.
    pub(super) fn keys(&mut self, ctx: &mut Context, response: &mut Response, command_enter: bool) {
        let (multiline, read_only, password) =
            (self.multiline, self.read_only, self.layout.password);
        let mut changed = false;
        if !read_only && self.insert(&flatten(&ctx.input.text, multiline)) {
            changed = true;
            self.relayout();
        }
        let composing = command_enter && !ctx.input.preedit.is_empty();
        let submit = command_enter && ctx.input.shortcuts.contains(&Shortcut::command(Key::Enter));
        response.submitted |= submit && !composing;
        let shift = ctx.input.shift;
        for i in 0..ctx.input.keys.len() {
            let key = ctx.input.keys[i];
            if (key == Key::Enter && submit)
                || (composing
                    && matches!(key, Key::Enter | Key::Escape | Key::Backspace | Key::Delete))
            {
                continue;
            }
            let edited = match key {
                Key::Backspace | Key::Delete | Key::Cut if read_only => false,
                Key::Enter if multiline && read_only => false,
                Key::Backspace => edit::backspace(self.value, &mut self.cursor),
                Key::Delete => edit::delete(self.value, &mut self.cursor),
                Key::Cut if self.cursor.has_selection() && !password => {
                    ctx.clipboard = Some(self.value[self.cursor.selection()].to_owned());
                    edit::delete(self.value, &mut self.cursor)
                }
                Key::Enter if multiline => self.insert("\n"),
                _ => false,
            };
            if edited {
                changed = true;
                self.relayout();
                continue;
            }
            self.navigate(ctx, key, shift, response);
        }
        response.changed |= changed;
    }

    /// Moves the caret or the selection for `key`, or runs the key's command.
    fn navigate(&mut self, ctx: &mut Context, key: Key, shift: bool, response: &mut Response) {
        let (value, password) = (&*self.value, self.layout.password);
        let caret = self.cursor.caret;
        let line = self.lines[Layout::line_of(&self.lines, caret)];
        match key {
            Key::Left | Key::Right if self.cursor.has_selection() && !shift => {
                // Each end is drawn against the selected text, at the edge of the selection.
                let range = self.cursor.selection();
                let (x0, y0) =
                    self.layout.point(value, &self.lines, (range.start, Affinity::After));
                let (x1, y1) = self.layout.point(value, &self.lines, (range.end, Affinity::Before));
                let left_is_start = if y0 == y1 {
                    x0 <= x1
                } else {
                    !crate::wrap::paragraph_dir(value, range.start).is_rtl()
                };
                let (pos, side) = match left_is_start == (key == Key::Left) {
                    true => (range.start, Affinity::After),
                    false => (range.end, Affinity::Before),
                };
                self.cursor.move_to_side(pos, side, false);
            }
            Key::WordLeft if password => self.cursor.move_to(0, shift),
            Key::WordRight if password => self.cursor.move_to(value.len(), shift),
            Key::Left | Key::Right | Key::WordLeft | Key::WordRight => {
                let right = matches!(key, Key::Right | Key::WordRight);
                let word = matches!(key, Key::WordLeft | Key::WordRight);
                let from = (caret, self.cursor.affinity);
                let (next, side) = self.layout.horizontal(value, &self.lines, from, right, word);
                self.cursor.move_to_side(next, side, shift);
            }
            Key::Home => self.cursor.move_to(line.0, shift),
            Key::End => self.cursor.move_to(line.1, shift),
            Key::Up | Key::Down if self.multiline => {
                let (x, y) = self.caret_point();
                let dy = if key == Key::Up { -1.0 } else { 1.0 };
                let target = y + self.layout.advance * (dy + 0.5);
                let (pos, side) = if target < 0.0 {
                    (0, Affinity::Before)
                } else if target >= self.lines.len() as f32 * self.layout.advance {
                    (value.len(), Affinity::Before)
                } else {
                    self.offset((x, target))
                };
                self.cursor.move_to_side(pos, side, shift);
            }
            Key::Up => self.cursor.move_to(0, shift),
            Key::Down => self.cursor.move_to(value.len(), shift),
            Key::SelectAll => self.cursor = Cursor::all(value),
            Key::Copy if self.cursor.has_selection() && !password => {
                ctx.clipboard = Some(value[self.cursor.selection()].to_owned());
            }
            // A multiline Enter that could not insert a newline submits nothing.
            Key::Enter => response.submitted |= !self.multiline,
            Key::Escape => ctx.focus = None,
            _ => {}
        }
    }

    /// Scrolls so that the caret at `caret` stays inside a `view` of this size; `line` is the
    /// caret's height.
    pub(super) fn scroll_to(
        &self,
        caret: (f32, f32),
        scroll: (f32, f32),
        view: (f32, f32),
        line: f32,
    ) -> (f32, f32) {
        if view.0 <= 0.0 || view.1 <= 0.0 {
            return scroll;
        }
        let fit = |pos: f32, len: f32, scroll: f32, extent: f32, view: f32| {
            let scroll = scroll.min(pos).max(pos + len - view);
            scroll.min((extent - view).max(0.0)).max(0.0)
        };
        if self.multiline {
            let extent = self.lines.len() as f32 * self.layout.advance;
            (0.0, fit(caret.1, line, scroll.1, extent, view.1))
        } else {
            let extent = self.layout.shown_width(self.value) + 2.0;
            (fit(caret.0, 2.0, scroll.0, extent, view.0), 0.0)
        }
    }

    /// Returns what the input draws: its text or `placeholder`, the composition of an input
    /// method, the lines, the caret and the selection. Also returns the text shown, whether it is
    /// the placeholder, and the caret in the text area. The lines go back to the context for the
    /// next input.
    pub(super) fn element(
        &mut self,
        ui: &mut Ui<'_>,
        placeholder: Range<u32>,
        focused: bool,
        caret_point: (f32, f32),
        scroll: (f32, f32),
    ) -> (Content, Range<u32>, bool, Rect) {
        let (value, password) = (self.value.as_str(), self.layout.password);
        let lines = std::mem::take(&mut self.lines);
        // Preedit left over from an editable input must not show in a read-only one.
        let composing = focused && !self.read_only;
        let preedit_shown = composing && !ui.ctx.input.preedit.is_empty();
        let placeholder_shown = value.is_empty() && !preedit_shown;
        // A password shows a dot per character: positions count dots.
        let shown = |pos: usize| match password {
            true => value[..pos].chars().count() * DOT.len(),
            false => pos,
        };
        let text = if placeholder_shown {
            placeholder
        } else if password {
            ui.push_text(masked(value))
        } else {
            ui.push_text(value)
        };
        let preedit = if composing {
            let start = ui.ctx.strings.len() as u32;
            let ctx = &mut *ui.ctx;
            ctx.strings.push_str(&ctx.input.preedit);
            start..ui.ctx.strings.len() as u32
        } else {
            0..0
        };
        // Without a valid IME caret, put the caret after the preedit.
        let composed = &ui.ctx.input.preedit;
        let end = preedit.len() as u32;
        let preedit_cursor = (ui.ctx.input.preedit_cursor)
            .filter(|&(a, b)| {
                a <= b && composed.is_char_boundary(a) && composed.is_char_boundary(b)
            })
            .filter(|_| composing)
            .map_or((end, end), |(a, b)| (a as u32, b as u32));
        let ctx = &mut *ui.ctx;
        let first = ctx.input_lines.len() as u32;
        if placeholder_shown {
            ctx.input_lines.push((text.start, text.end));
        } else {
            let base = text.start;
            let absolute =
                lines.iter().map(|&(a, b)| (base + shown(a) as u32, base + shown(b) as u32));
            ctx.input_lines.extend(absolute);
        }
        let line_range = first..ctx.input_lines.len() as u32;
        match self.wrap {
            Some(_) => {
                let wrapped = std::mem::take(&mut self.wrapped);
                ctx.wraps.insert(self.id, (wrapped, lines, ctx.frames));
            }
            None => ctx.scratch_lines = lines,
        }
        let (caret, selection) = if placeholder_shown {
            (0, 0..0)
        } else {
            let range = self.cursor.selection();
            (
                shown(self.cursor.caret) as u32,
                shown(range.start) as u32..shown(range.end) as u32,
            )
        };
        let caret_at = if placeholder_shown {
            (0.0, 0.0)
        } else {
            (caret_point.0 - scroll.0, caret_point.1 - scroll.1)
        };
        let caret_rect = Rect::new(caret_at.0, caret_at.1, 1.0, self.layout.advance);
        let element = Content::Input {
            text: text.clone(),
            preedit,
            preedit_cursor,
            caret,
            selection,
            lines: line_range,
            caret_at,
            scroll,
            advance: self.layout.advance,
            placeholder: placeholder_shown,
            focused,
            size: self.layout.size,
        };
        (element, text, placeholder_shown, caret_rect)
    }
}
