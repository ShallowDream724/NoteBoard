mod annotations;
mod authoring;
mod buffer;
mod completion;
mod data_format;
mod diagnostics;
mod display;
pub(crate) mod embedded;
mod format;
#[cfg(windows)]
mod image_paste;
mod indentation;
mod line;
mod markdown_style;
pub(crate) mod markdown_toolbar;
mod presentation;
mod quick_navigation;
mod reading;
mod structure;
mod syntax;
mod writing;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use cpui::{Color, CursorIcon, Font, Ime, Key, Painter, Rect, Shortcut, Ui, accesskit};

use crate::palette::Palette;

use self::buffer::{Buffer, Edit};
pub(crate) use self::authoring::supports as supports_shortcut;
use self::completion::Suggestions;
pub(crate) use self::completion::ColorHint;
pub(crate) use self::completion::{
    Icon as CompletionIcon, VisualHint, completion_slot, paint_completion_number, visual_hints_at,
};
#[cfg(test)]
pub(crate) use self::completion::visual_hints;
pub(crate) use self::data_format::{DataAction, DataResult, DataScope};
use self::display::{Display, Visual};
pub(crate) use self::format::{Indentation, LineEnding};
use self::line::{DrawLine, Lines};
pub(crate) use self::presentation::Presentation;
use self::syntax::{Mode, RowMode, Syntax};

const ROW_HEIGHT: f32 = 22.0;
const TOP_PAD: f32 = 10.0;
const TEXT_PAD: f32 = 12.0;
const SCROLL_WIDTH: f32 = 12.0;
const FOLD_WIDTH: f32 = 16.0;
const SUGGESTION_HEIGHT: f32 = 26.0;

#[derive(Clone, Copy)]
enum Drag {
    Text,
    Words { start: usize, end: usize },
    Lines { anchor: usize, from_gutter: bool },
    Scrollbar { grip: f32 },
}

/// A position in the shared authoring buffer and the screen line it occupied.
/// Reading away from the insertion point must not move the selection on a mode switch.
#[derive(Clone, Copy)]
pub(crate) struct ModePosition {
    pub byte: usize,
    pub screen_y: f32,
    pub reading: bool,
}

#[derive(Clone, Default)]
struct View {
    context_selection: Option<Range<usize>>,
    top: f64,
    left: f32,
    preferred_x: Option<f32>,
    drag: Option<Drag>,
    last_auto_scroll: Option<Instant>,
    reveal: bool,
    center_caret: bool,
    mode_target: Option<ModePosition>,
    visible_caret: Option<(usize, f32)>,
    screen_top: f32,
    reading_anchor: Option<usize>,
    pane_anchor: Option<(usize, f64)>,
    composing: bool,
    escape_tab: bool,
    refocus_after_tab: bool,
    tab_navigation: bool,
    preview_scroll: bool,
}

pub(crate) struct PanePosition {
    text: ropey::Rope,
    buffer: Arc<()>,
    revision: u64,
    selections: Vec<buffer::Selection>,
    first: usize,
    within: f64,
    view: View,
}

fn nearby_pane_byte(old: &ropey::Rope, new: &ropey::Rope, byte: usize) -> usize {
    let line = old.byte_to_line(byte.min(old.len_bytes()));
    let column = byte.saturating_sub(old.line_to_byte(line));
    let original = old.line(line);
    let expected = line.min(new.len_lines() - 1);
    let line = if (1..=4096).contains(&original.len_bytes()) {
        (0..=16).flat_map(|distance| [expected.checked_sub(distance), expected.checked_add(distance)])
            .flatten().find(|&candidate| new.get_line(candidate).is_some_and(|row| row == original))
            .unwrap_or(expected)
    } else {
        expected
    };
    let byte = new.line_to_byte(line) + column.min(new.line(line).len_bytes());
    new.char_to_byte(new.byte_to_char(byte))
}

struct Input {
    pointer: Option<(f32, f32)>,
    down: bool,
    pressed: bool,
    released: bool,
    cancel: bool,
    scroll: f32,
    scroll_x: f32,
    shift: bool,
    command: bool,
    jump: bool,
    back: bool,
    keys: Vec<Key>,
    authoring: Option<authoring::Action>,
    paste: bool,
    number_key: Option<Shortcut>,
}

impl From<&cpui::Input> for Input {
    fn from(input: &cpui::Input) -> Self {
        let paste = Shortcut::command('v');
        Self {
            pointer: input.pointer,
            down: input.down,
            pressed: input.pressed,
            released: input.released,
            cancel: input.cancel,
            scroll: input.scroll,
            scroll_x: input.scroll_x,
            shift: input.shift,
            command: input.command,
            jump: input.shortcuts.contains(&Shortcut::new(Key::F12)) ||
                (!input.command && !input.shift && input.keys.contains(&Key::F12)),
            back: input.shortcuts.contains(&Shortcut::new(Key::Left).alt()),
            keys: input.keys.iter().copied().filter(|key| *key != Key::Enter ||
                !input.shortcuts.iter().any(|key| key.key == Key::Enter.into()
                    && (key.mods.ctrl || key.mods.alt || key.mods.cmd))).collect(),
            authoring: None,
            number_key: match input.shortcuts.as_slice() {
                [shortcut] => Some(*shortcut),
                _ => None,
            },
            paste: input.shortcuts.iter().any(|key| {
                key.key == paste.key
                    && ((paste.mods.ctrl && key.mods.ctrl) || (paste.mods.cmd && key.mods.cmd))
            }),
        }
    }
}

pub(crate) struct SourceEditor {
    caret_motion: crate::caret::Motion,
    quick_navigation: quick_navigation::CodeNavigation,
    comparison: Option<(Vec<Range<usize>>, cpui::Color)>,
    comparison_focused: bool,
    buffer: Buffer,
    pane_buffer: Arc<()>,
    bindings: crate::preferences::Bindings,
    code_shortcuts: bool,
    markdown_shortcuts: bool,
    presentation: Presentation,
    custom_indentation: bool,
    read_only: bool,
    pane_passive: bool,
    lines: Lines,
    syntax: Syntax,
    language: String,
    display: Display,
    view: View,
    soft_wrap: bool,
    reading: reading::Reading,
    match_for: Option<(u64, usize, usize)>,
    pair: Option<structure::Pair>,
    completion_for: Option<(u64, usize, usize)>,
    completion: Option<Suggestions>,
    color_hint: Option<ColorHint>,
    note_jump: Option<(u64, usize, usize)>,
    suggestion_rect: Option<Rect>,
    data_format: Option<data_format::Pending>,
    diagnostics: diagnostics::Diagnostics,
    #[cfg(windows)]
    image_paste: image_paste::Images,
}

impl SourceEditor {
    pub(crate) fn new(source: &str) -> Self {
        Self::with_buffer(Buffer::new(source))
    }

    pub(crate) fn from_rope(source: ropey::Rope, ending: LineEnding) -> Self {
        Self::with_buffer(Buffer::from_rope(source, ending))
    }

    fn with_buffer(buffer: Buffer) -> Self {
        Self {
            caret_motion: crate::caret::Motion::default(),
            quick_navigation: quick_navigation::CodeNavigation::default(),
            comparison: None,
            comparison_focused: false,
            display: Display::new(buffer.line_count()),
            buffer,
            pane_buffer: Arc::new(()),
            bindings: crate::preferences::Bindings::default(),
            code_shortcuts: true,
            markdown_shortcuts: false,
            presentation: Presentation::default(),
            custom_indentation: false,
            read_only: false,
            pane_passive: false,
            lines: Lines::default(),
            syntax: Syntax::new(),
            language: "markdown".into(),
            view: View::default(),
            soft_wrap: true,
            reading: reading::Reading::default(),
            match_for: None,
            pair: None,
            completion_for: None,
            completion: None,
            color_hint: None,
            note_jump: None,
            suggestion_rect: None,
            data_format: None,
            diagnostics: diagnostics::Diagnostics::default(),
            #[cfg(windows)]
            image_paste: image_paste::Images::default(),
        }
    }

    pub(crate) fn text(&self) -> String {
        self.buffer.rope().to_string()
    }

    pub(crate) fn set_comparison_rows(
        &mut self,
        changed: Vec<Range<usize>>,
        fill: cpui::Color,
        folds: Vec<Range<usize>>,
    ) {
        self.comparison = Some((changed, fill));
        self.display.replace_folds(folds);
    }

    pub(crate) fn comparison_focused(&self) -> bool {
        self.comparison_focused
    }

    pub(crate) fn context_selection(&self) -> Option<Range<usize>> {
        self.view.context_selection.clone()
    }

    pub(crate) fn comparison_top_line(&self) -> usize {
        self.display.at((self.view.top / f64::from(self.presentation.row_height)) as usize).line
    }

    pub(crate) fn comparison_scroll_to(&mut self, line: usize) {
        let line = line.min(self.buffer.line_count().saturating_sub(1));
        self.view.top = self.display.first(line) as f64 * f64::from(self.presentation.row_height);
    }

    pub(crate) fn text_rope(&self) -> &ropey::Rope {
        self.buffer.rope()
    }

    pub(crate) fn read_only(source: &str, language: &str) -> Self {
        let mut editor = Self::new(source);
        editor.set_language(language);
        editor.read_only = true;
        editor
    }

    pub(crate) fn read_only_rope(source: ropey::Rope, language: &str) -> Self {
        let ending = LineEnding::detect_rope(&source);
        let mut editor = Self::from_rope(source, ending);
        editor.set_language(language);
        editor.read_only = true;
        editor
    }

    pub(crate) fn revision(&self) -> u64 {
        self.buffer.revision()
    }

    pub(crate) fn advance_revision_after(&mut self, previous: u64) {
        self.buffer.advance_revision_after(previous);
    }

    pub(crate) fn last_edit_order(&self) -> Option<u64> {
        self.buffer.last_edit_order()
    }

    pub(crate) fn history_order(&self, redo: bool) -> Option<u64> {
        self.buffer.history_order(redo)
    }

    pub(crate) fn is_saved(&self) -> bool {
        self.buffer.is_saved()
    }

    pub(crate) fn mark_saved(&mut self) {
        self.buffer.mark_saved();
    }

    pub(crate) fn invalidate_saved_snapshot(&mut self) {
        self.buffer.invalidate_saved_snapshot();
    }

    pub(crate) fn set_language(&mut self, label: &str) {
        if self.language == label {
            return;
        }
        self.language = label.to_owned();
        self.note_jump = None;
        self.syntax.set_language(label);
        if self.reading.active() {
            let anchor = self.reading_top_byte();
            self.reading.stop();
            self.reset_reading_rows(anchor);
        }
        self.match_for = None;
        self.completion_for = None;
    }

    pub(crate) fn language(&self) -> &str {
        &self.language
    }

    fn diagnostic_revision(&self) -> Option<diagnostics::Revision> {
        if self.view.composing || self.comparison.is_some() {
            return None;
        }
        diagnostics::Language::from_label(self.language())
            .map(|language| diagnostics::Revision(language, self.revision()))
    }

    fn diagnostics(&self) -> &[diagnostics::Diagnostic] {
        self.diagnostic_revision()
            .map_or(&[], |key| self.diagnostics.issues(key))
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.view.composing
    }

    pub(crate) fn transfer_blocked(&self) -> bool {
        self.is_composing() || self.data_format.is_some()
    }

    pub(crate) fn line_ending(&self) -> LineEnding {
        self.buffer.line_ending()
    }

    pub(crate) fn output_line_ending(&self) -> Option<LineEnding> {
        self.buffer.output_line_ending()
    }

    pub(crate) fn convert_line_ending(&mut self, ending: LineEnding) -> bool {
        if self.read_only { return false; }
        let changed = self.buffer.convert_line_ending(ending);
        if changed {
            self.reveal();
        }
        changed
    }

    pub(crate) fn indentation(&self) -> Indentation {
        self.buffer.indentation
    }

    pub(crate) fn set_indentation(&mut self, mut indentation: Indentation) {
        indentation.width = indentation.width.clamp(1, 8);
        self.custom_indentation = true;
        self.apply_indentation(indentation);
    }

    fn apply_indentation(&mut self, indentation: Indentation) {
        if self.buffer.indentation.width != indentation.width {
            self.lines.invalidate_from(0);
            self.display.reset_rows();
            self.reveal();
        }
        self.buffer.indentation = indentation;
    }

    pub(crate) fn convert_indentation(&mut self, spaces: bool) -> Result<bool, &'static str> {
        if self.read_only { return Ok(false); }
        let changed = indentation::convert(&mut self.buffer, &self.language, spaces)?;
        self.custom_indentation = true;
        if changed {
            self.reveal();
        }
        Ok(changed)
    }

    pub(crate) fn detect_indentation(&self) -> Result<Option<Indentation>, &'static str> {
        indentation::detect(&self.buffer, &self.language)
    }

    pub(crate) fn soft_wrap(&self) -> bool {
        self.soft_wrap
    }

    pub(crate) fn reading_status(&self) -> Option<bool> {
        self.reading.available().then(|| self.reading.active())
    }

    pub(crate) fn toggle_reading(&mut self, waker: cpui::Waker) {
        if self.view.composing {
            return;
        }
        let anchor = if self.reading.active() {
            let anchor = self.reading_top_byte();
            self.reading.stop();
            anchor
        } else {
            let caret = self.caret();
            let caret_line = self.buffer.line(caret);
            let Some(target) = self.reading.start(self.buffer.rope(), &self.language, caret_line, waker) else {
                return;
            };
            if caret_line == target { caret } else { self.buffer.line_start(target) }
        };
        self.reset_reading_rows(anchor);
    }

    fn reading_top_byte(&self) -> usize {
        let top = ((self.view.top - f64::from(self.presentation.top_pad())).max(0.)
            / f64::from(self.presentation.row_height)) as usize;
        let visual = self.display.at(top);
        let line = visual.line.min(self.buffer.line_count() - 1);
        (self.buffer.line_start(line) + self.lines.part_start(line, visual.part).unwrap_or_default())
            .min(self.buffer.line_end(line))
    }

    pub(crate) fn mode_position(&self) -> ModePosition {
        if let Some((byte, screen_y)) = self.view.visible_caret.filter(|(at, _)| *at == self.caret()) {
            ModePosition { byte, screen_y, reading: false }
        } else {
            ModePosition {
                byte: self.reading_top_byte(),
                screen_y: self.view.screen_top + self.presentation.row_height * 0.5,
                reading: true,
            }
        }
    }

    pub(crate) fn align_mode(&mut self, position: ModePosition) {
        self.view.mode_target = Some(position);
        self.view.pane_anchor = None;
        self.view.reading_anchor = None;
        self.view.reveal = false;
    }

    pub(crate) fn pane_position(&self) -> PanePosition {
        let (first, within) = self.view.pane_anchor.unwrap_or_else(|| {
            let row = f64::from(self.presentation.row_height);
            let top = self.view.top;
            let pad = f64::from(self.presentation.top_pad());
            (self.reading_top_byte(), top - ((top - pad).max(0.) / row).floor() * row)
        });
        PanePosition {
            text: self.buffer.rope().clone(),
            buffer: self.pane_buffer.clone(),
            revision: self.buffer.revision(),
            selections: self.buffer.pane_selections(),
            first,
            within,
            view: self.view.clone(),
        }
    }

    pub(crate) fn restore_pane_position(&mut self, position: &PanePosition) {
        let text = self.buffer.rope();
        let same_buffer = Arc::ptr_eq(&position.buffer, &self.pane_buffer);
        let mapping = (!same_buffer).then(|| crate::tab::ExternalPositions::new(&position.text, text));
        let map = |byte: usize| {
            if let Some(mapping) = &mapping {
                mapping.exact(byte).map_or_else(|| (mapping.map(byte), false), |byte| (byte, true))
            } else {
                self.buffer.map_pane_byte(position.revision, byte)
                    .unwrap_or_else(|| (nearby_pane_byte(&position.text, text, byte), false))
            }
        };
        let selections: Vec<_> = position.selections.iter().map(|selection| {
            let (anchor, anchor_exact) = map(selection.anchor);
            let (head, head_exact) = map(selection.head);
            buffer::Selection { anchor: if anchor_exact && head_exact { anchor } else { head }, head }
        }).collect();
        let first = map(position.first).0;
        self.buffer.set_pane_selections(selections);
        self.view = if same_buffer { position.view.clone() } else { View::default() };
        self.view.pane_anchor = Some((first, position.within));
        self.view.left = position.view.left;
    }

    pub(crate) fn set_pane_passive(&mut self, passive: bool) {
        self.pane_passive = passive;
    }

    fn reset_reading_rows(&mut self, anchor: usize) {
        self.display.reset_rows();
        self.view.reading_anchor = Some(anchor);
        self.view.reveal = false;
        self.view.preferred_x = None;
        self.view.left = 0.;
    }

    fn wraps(&self) -> bool {
        self.soft_wrap || self.reading.active()
    }

    pub(crate) fn set_soft_wrap(&mut self, enabled: bool) {
        if self.soft_wrap != enabled {
            self.soft_wrap = enabled;
            self.view.left = 0.0;
        }
    }

    pub(crate) fn goto_line(&mut self, line: usize) {
        let line = line.saturating_sub(1).min(self.buffer.line_count() - 1);
        let byte = self.buffer.line_start(line);
        self.select_range(byte..byte);
    }

    pub(crate) fn caret(&self) -> usize {
        self.buffer.caret()
    }

    pub(crate) fn position(&self) -> (usize, usize) {
        self.buffer.position()
    }

    pub(crate) fn selection(&self) -> Range<usize> {
        self.buffer.selection().range()
    }

    pub(crate) fn select_range(&mut self, range: Range<usize>) {
        self.buffer.select(range.start, range.end);
        self.reveal();
    }

    pub(crate) fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        if self.read_only { return false; }
        let changed = self.buffer.replace(range, text, Edit::Separate);
        self.reveal();
        changed
    }

    pub(crate) fn link_state(&self) -> Option<&crate::linked_save::LinkState> {
        self.buffer.link_state()
    }

    pub(crate) fn apply_linked_update(&mut self, update: crate::linked_save::LinkedUpdate) {
        let changed = if let Some((range, text)) = update.patch {
            let selection = self.buffer.selection();
            let map = |byte| {
                if byte <= range.start {
                    byte
                } else if byte >= range.end {
                    byte - range.len() + text.len()
                } else {
                    range.start + text.len()
                }
            };
            let changed = self.buffer.replace(range.clone(), &text, Edit::Separate);
            self.buffer.select(map(selection.anchor), map(selection.head));
            changed
        } else {
            false
        };
        self.buffer.set_link_state(update.state, changed);
        self.reveal();
    }

    pub(crate) fn adopt_rebased_source(&mut self, value: crate::linked_save::RebasedSource) {
        self.buffer.adopt_rebased_source(value);
        self.reveal();
    }

    pub(crate) fn adopt_saved_images(&mut self, references: &crate::app::document_images::References) {
        let revision = self.buffer.revision();
        self.buffer.adopt_saved_images(references);
        if self.buffer.revision() != revision {
            self.reveal();
        }
    }

    #[cfg(windows)]
    pub(crate) fn allow_image_paste(&mut self, allowed: bool) {
        self.image_paste.allowed = allowed;
    }

    #[cfg(windows)]
    pub(crate) fn take_image_paste_error(&mut self) -> Option<String> {
        self.image_paste.error.take()
    }

    pub(crate) fn undo(&mut self) -> bool {
        if self.read_only { return false; }
        let changed = self.buffer.undo();
        if changed {
            self.reveal();
        }
        changed
    }

    pub(crate) fn redo(&mut self) -> bool {
        if self.read_only { return false; }
        let changed = self.buffer.redo();
        if changed {
            self.reveal();
        }
        changed
    }

    pub(crate) fn find(&mut self, query: &str, backwards: bool) -> bool {
        if let Some(range) = self.buffer.find(query, backwards) {
            self.display.reveal(self.buffer.line(range.start));
            self.display.reveal(self.buffer.line(range.end));
            self.select_range(range);
            true
        } else {
            false
        }
    }

    pub(crate) fn set_shortcuts(&mut self, bindings: &crate::preferences::Bindings, code_context: bool) {
        self.bindings = bindings.clone();
        self.code_shortcuts = code_context;
    }

    pub(crate) fn set_markdown_shortcuts(&mut self, active: bool) {
        self.markdown_shortcuts = active;
    }

    pub(crate) fn replace_all(&mut self, query: &str, replacement: &str) -> usize {
        if self.read_only || self.is_composing() || query.is_empty() {
            return 0;
        }
        let Ok(query) = regex::RegexBuilder::new(&regex::escape(query)).case_insensitive(true).build() else {
            return 0;
        };
        let text = self.text();
        let mut matches = query.find_iter(&text).peekable();
        if matches.peek().is_none() {
            return 0;
        }
        let mut output = String::with_capacity(text.len());
        let (mut offset, mut count) = (0, 0);
        for found in matches {
            output.push_str(&text[offset..found.start()]);
            output.push_str(replacement);
            offset = found.end();
            count += 1;
        }
        output.push_str(&text[offset..]);
        let caret = self.caret();
        if self.replace(0..text.len(), &output) {
            self.select_range(caret..caret);
        }
        count
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        width: f32,
        height: f32,
        focus: bool,
    ) {
        self.show_surface(ui, palette, width, height, focus, false);
    }

    /// A preview inside another scroll area opts in only for the current pointer visit.
    pub(crate) fn show_nested_preview(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        width: f32,
        height: f32,
    ) {
        self.show_surface(ui, palette, width, height, false, true);
    }

    fn show_surface(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        width: f32,
        height: f32,
        focus: bool,
        preview: bool,
    ) {
        #[cfg(windows)]
        let mut chose_image_paste = false;
        #[cfg(windows)]
        if self.image_paste.allowed && !self.read_only && !self.pane_passive && !self.view.composing
            && let Some((selection, text)) = self.image_paste.finish(self.buffer.revision())
        {
            self.replace(selection, &text);
        }
        self.dismiss_stale_completion();
        let press_count = ui.press_count();
        let raw = ui.input();
        let mut input = Input::from(raw);
        if self.pane_passive {
            input.down = false;
            input.pressed = false;
            input.released = false;
        }
        input.authoring = if self.markdown_shortcuts {
            markdown_style::shortcut(&self.bindings, raw).map(authoring::Action::Markdown)
        } else {
            None
        }.or_else(|| authoring::shortcut(&self.bindings, raw, self.code_shortcuts));
        let mut clipboard = None;
        let mut repaint = false;
        let mut cursor = None;
        let mut text_region = Rect::default();
        let mut insertion = None;
        let mut color_caret = None;
        let mut hovered_diagnostic = None;
        let pending_focus = !self.pane_passive && std::mem::take(&mut self.view.refocus_after_tab);
        if !self.pane_passive {
            self.caret_motion.begin(ui);
        }
        let font_revision = ui.font_revision();
        let canvas = ui.canvas(width.max(1.0), height.max(1.0));
        // Nested canvases must never also apply the parent area's raw wheel input.
        let routed_delta = if self.presentation.embedded || preview {
            input.scroll = 0.;
            if preview {
                input.scroll_x = 0.;
            }
            canvas.scroll_delta_y()
        } else { 0. };
        let canvas = if self.completion.is_some() {
            canvas.keys(&[Key::Escape])
        } else {
            canvas
        };
        let canvas = if self.pane_passive { canvas } else {
            canvas.ime().shared_history().keys(&[Key::PageUp, Key::PageDown, Key::Tab])
        };
        let response = canvas
            .aria_role(accesskit::Role::MultilineTextInput)
            .aria_label(if self.presentation.embedded { "代码内容" } else { "源码编辑器" })
            .paint(|p| {
                let response = p.response();
                self.view.preview_scroll = preview && response.hovered() && !input.cancel
                    && (input.pressed || (self.view.preview_scroll && response.focused()));
                let nested_scroll = self.presentation.embedded || self.view.preview_scroll;
                if nested_scroll && routed_delta != 0. {
                    self.view.reveal = false;
                    self.view.top += f64::from(routed_delta);
                }
                let actual = p.size();
                let size = if actual.0 > 0.0 && actual.1 > 0.0 {
                    actual
                } else {
                    (width, height)
                };
                let font = Font::mono(self.presentation.font_size);
                let cell = p.measure(font, "0").max(1.0);
                let reveal_before_layout = self.view.reveal;
                if self.lines.set_metrics(self.presentation.font_size, cell, font_revision) {
                    self.display.reset_rows();
                    self.view.reveal = true;
                }
                self.invalidate_lines();
                let mut area = self.configure_area(p, size);
                if let Some((anchor, within)) = self.view.pane_anchor.take() {
                    let line = self.buffer.line(anchor);
                    self.ensure_line(p, line);
                    let offset = anchor - self.buffer.line_start(line);
                    let part = self.lines.get(&self.buffer, line, p).part_at(offset);
                    let row = self.display.first(line) + part;
                    self.view.top = row as f64 * f64::from(area.row_height) + within;
                    area.rows = self.display.len();
                    self.view.reveal = reveal_before_layout;
                }
                if self.presentation.embedded {
                    self.view.top = self.view.top.clamp(0., area.max_top());
                }
                let pointer = input
                    .pointer
                    .map(|(x, y)| (x - response.rect().x, y - response.rect().y));
                if response.hovered() || self.view.drag.is_some() {
                    repaint |= self.pointer(
                        p,
                        &area,
                        &input,
                        pointer,
                        response.hovered(),
                        press_count,
                    );
                }
                let ime = p.ime().filter(|_| !self.pane_passive);
                if let Some(ime) = ime {
                    #[cfg(windows)]
                    {
                        chose_image_paste = self.image_paste.allowed && !self.read_only && input.paste
                            && ime.text().is_empty() && ime.preedit().is_empty();
                    }
                    clipboard = self.keyboard(p, &area, &input, ime);
                } else {
                    self.view.composing = false;
                }
                self.invalidate_lines();
                if self.note_jump.is_some() && self.note_jump != Some(self.authoring_key()) {
                    self.note_jump = None;
                }
                let references = self.syntax.notes.is_some() && self.completion_for != Some(self.authoring_key())
                    && self.selection().is_empty() && {
                        let start = self.buffer.line_start(self.buffer.line(self.caret()));
                        self.caret() - start <= 4096 &&
                            Cow::from(self.buffer.rope().byte_slice(start..self.caret())).contains("ref=")
                    };
                let indexing = (self.note_jump.is_some() || references)
                    && self.syntax.advance(self.buffer.rope(), self.buffer.line_count());
                repaint |= indexing;
                if !indexing && self.note_jump.take().is_some()
                    && let Some(destination) = self.syntax.notes.as_ref()
                        .and_then(|notes| notes.jump(&self.buffer, self.caret()))
                {
                    self.jump_to_symbol(destination);
                    self.completion = None;
                    self.completion_for = Some(self.authoring_key());
                }
                if self.reading.complete() {
                    let anchor = self.view.reading_anchor.unwrap_or_else(|| self.reading_top_byte());
                    self.reset_reading_rows(anchor);
                }
                area = self.configure_area(p, size);
                if let Some(anchor) = self.view.reading_anchor.take() {
                    let line = self.buffer.line(anchor);
                    self.display.reveal(line);
                    self.ensure_line(p, line);
                    let offset = anchor - self.buffer.line_start(line);
                    let first = self.display.first(line);
                    let unwrapped = !self.wraps();
                    let layout = self.lines.get(&self.buffer, line, p);
                    self.view.top = (first + layout.part_at(offset)) as f64 * f64::from(area.row_height);
                    if unwrapped {
                        self.view.left = layout.x(offset);
                    }
                    area.rows = self.display.len();
                }
                self.view.top = self.view.top.clamp(0.0, area.max_top());
                let reveal = std::mem::take(&mut self.view.reveal);
                let mode = self.view.mode_target.take();
                if reveal || mode.is_some() {
                    self.reveal_caret(p, &mut area, mode, response.rect().y);
                    if response.rect().h < area.row_height && mode.is_some() {
                        self.view.mode_target = mode;
                        repaint = true;
                    }
                }
                let visible = self.ensure_visible(p, &mut area);
                if nested_scroll && area.max_top() > 0. {
                    p.set_scroll_y(self.view.top as f32, area.extent() as f32);
                }
                let first = self.display.at(visible.start).line;
                let last = self.display.at(visible.end.saturating_sub(1)).line;
                if !self.presentation.embedded && !self.pane_passive {
                    let byte = self.caret();
                    let line = self.buffer.line(byte);
                    let bounds = response.rect();
                    let (x, y) = if line < first {
                        (area.text_left, bounds.y - 1.)
                    } else if line > last {
                        (area.text_left, bounds.bottom() + 1.)
                    } else {
                        let offset = byte - self.buffer.line_start(line);
                        let wraps = self.wraps();
                        let layout = self.lines.get(&self.buffer, line, p);
                        let part = layout.part_at(offset);
                        let row = self.display.first(line) + part;
                        let x = if wraps {
                            area.text_left + layout.x(offset) - layout.x(layout.part_bytes(part).start)
                                + layout.part_indent(part)
                        } else {
                            area.text_left + layout.x(offset) - self.view.left
                        };
                        (x, bounds.y + area.y(row, self.view.top) + area.row_height * 0.5)
                    };
                    self.view.screen_top = bounds.y;
                    self.view.visible_caret = (y >= bounds.y && y < bounds.bottom()).then_some((byte, y));
                    if self.view.visible_caret.is_some() && !self.read_only
                        && x >= area.text_left && x <= area.track_x
                    {
                        color_caret = Some(Rect::new(bounds.x + x, y - area.row_height * 0.5, 1., area.row_height));
                    }
                    if ime.is_some() && !self.read_only {
                        let lane = Rect::new(bounds.x + area.text_left, bounds.y, area.text_width(), bounds.h);
                        insertion = Some((lane, (bounds.x + x, y)));
                    }
                }
                repaint |= self.syntax.advance(self.buffer.rope(), last + 1);
                if !self.pane_passive {
                    let editing = !self.read_only && ime.is_some_and(|ime| ime.preedit().is_empty());
                    let picking = self.color_hint.as_ref().is_some_and(|hint| hint.engaged(input.pointer));
                    self.refresh_authoring(editing || picking);
                    if picking && !editing {
                        self.completion = None;
                    }
                }
                if indexing && references { self.completion_for = None; }
                hovered_diagnostic = self.paint(
                    p,
                    palette,
                    &area,
                    visible,
                    ime.filter(|_| !self.read_only),
                    reveal,
                    pointer.filter(|_| response.hovered()),
                );
                if response.hovered() && self.suggestion_rect.is_none() && self.diagnostics().is_empty()
                    && pointer.is_some_and(|(x, _)| x >= area.gutter && x < area.track_x)
                {
                    let rect = response.rect();
                    text_region = Rect::new(rect.x + area.gutter, rect.y, area.track_x - area.gutter, rect.h);
                }
                cursor = match self.view.drag {
                    Some(Drag::Text | Drag::Words { .. } | Drag::Lines { from_gutter: false, .. }) => {
                        Some(CursorIcon::Text)
                    }
                    Some(Drag::Lines { .. } | Drag::Scrollbar { .. }) => None,
                    None => pointer.filter(|_| response.hovered()).and_then(|(x, y)| {
                        if self.suggestion_rect.is_some_and(|rect| rect.contains(x, y)) {
                            hovered_diagnostic = None;
                            return Some(CursorIcon::Pointer);
                        }
                        if x >= area.gutter {
                            return (x < area.track_x || area.bar(&self.view).is_none())
                                .then_some(CursorIcon::Text);
                        }
                        if !input.shift && area.fold_gutter(x, self.presentation.embedded) {
                            let row = area.row_at(f64::from(y) + self.view.top);
                            let Visual { line, part } = self.display.at(row);
                            if part == 0 && (self.display.folded(line) || structure::foldable(
                                &self.syntax, line, self.lines.get(&self.buffer, line, p).text(),
                            )) {
                                return Some(CursorIcon::Pointer);
                            }
                        }
                        None
                    }),
                };
                self.lines
                    .keep(first.saturating_sub(16)..last.saturating_add(17));
            });
        if !self.pane_passive {
            self.caret_motion.finish(ui);
        }
        if !self.presentation.embedded {
            let (viewport, center) = insertion.map_or((response.rect(), None), |(lane, at)| (lane, Some(at)));
            if crate::caret::guide(ui, palette, viewport, center) {
                self.view.center_caret = true;
                self.view.reveal = true;
            }
        }
        if focus || pending_focus {
            ui.focus(&response);
        }
        if let Some(caret) = color_caret && let Some(hint) = &mut self.color_hint {
            let (change, refocus) = hint.show(ui, caret);
            if let Some(value) = change {
                let range = hint.range.clone();
                let selection = self.buffer.selection().range();
                let after = (selection.start == range.end && !selection.is_empty())
                    .then(|| range.start + value.len()..range.start + value.len() + selection.len());
                if self.replace(range, &value) && let Some(after) = after {
                    self.select_range(after);
                }
                self.color_hint = None;
                repaint = true;
            }
            if refocus {
                ui.focus_without_scroll(&response);
                repaint = true;
            }
        }
        self.comparison_focused = focus || pending_focus || response.focused();
        if let Some(clipboard) = clipboard {
            ui.copy_text(clipboard);
        }
        #[cfg(windows)]
        if chose_image_paste
            && let Err(error) = self.image_paste.start(self.buffer.revision(), self.buffer.selection().range(), ui.waker())
        {
            self.image_paste.error = Some(format!("无法读取剪贴板图片：{error}"));
        }
        ui.hover_region(&response, text_region);
        if preview {
            ui.watch_hover(response.rect());
        }
        if self.view.drag.is_some() {
            ui.set_drag_cursor(cursor.unwrap_or_default());
        } else if let Some(cursor) = cursor {
            ui.set_cursor(cursor);
        }
        if let Some(issue) = hovered_diagnostic.and_then(|index| self.diagnostics().get(index)) {
            ui.tooltip(&response, &issue.message);
        }
        let revision = self.diagnostic_revision();
        repaint |= self.diagnostics.update(revision, self.buffer.rope(), ui.waker());
        if !self.read_only && !matches!(self.language.as_str(), "markdown" | "md" | "noteboard" | "nb") {
            repaint |= self.reading.scan(self.buffer.rope());
        }
        if repaint {
            ui.request_repaint();
        }
    }

    fn reveal(&mut self) {
        self.view.reveal = true;
        self.view.preferred_x = None;
    }

    fn invalidate_lines(&mut self) {
        if let Some(first) = self.buffer.take_dirty_line() {
            self.lines.invalidate_from(first);
            self.syntax.invalidate_from(first);
            self.display.invalidate(first);
            if self.reading.invalidate(first, self.buffer.rope()) {
                self.display.reset_rows();
                self.view.reading_anchor = None;
                self.reveal();
            }
            self.display
                .configure(self.buffer.line_count(), self.display.width());
        }
    }

    fn refresh_authoring(&mut self, active: bool) {
        if !active {
            self.completion = None;
            self.completion_for = None;
            self.color_hint = None;
            self.match_for = None;
            return;
        }
        let key = self.authoring_key();
        let line = self.buffer.line(self.caret());
        if self.syntax.knows(line) && self.match_for != Some(key) {
            self.pair = structure::match_at(&self.buffer, &self.syntax);
            self.color_hint = if self.presentation.embedded || self.read_only {
                None
            } else {
                ColorHint::source(&self.buffer, &self.syntax)
            };
            self.match_for = Some(key);
        } else if !self.syntax.knows(line) {
            self.pair = None;
            self.color_hint = None;
            self.match_for = None;
        }
        if self.syntax.knows(line) && self.completion_for != Some(key) {
            self.completion = if !self.buffer.has_extra_selections()
                && matches!(self.syntax.row(line), RowMode::Lex(Mode::Markdown))
            {
                Suggestions::suggest(&self.buffer, &self.syntax)
            } else {
                None
            };
            self.completion_for = Some(key);
        }
    }

    fn authoring_key(&self) -> (u64, usize, usize) {
        let selection = self.buffer.selection();
        (self.revision(), selection.anchor, selection.head)
    }

    fn dismiss_stale_completion(&mut self) {
        if self.completion_for != Some(self.authoring_key()) {
            self.completion = None;
            self.suggestion_rect = None;
        }
    }

    fn accept_suggestion(&mut self, index: Option<usize>) {
        let mut values = false;
        if let Some(mut completion) = self.completion.take() {
            if let Some(index) = index {
                completion.selected = index;
            }
            values = completion.choices[completion.selected].text.ends_with('=');
            completion.apply(&mut self.buffer, &self.syntax);
            self.reveal();
            self.invalidate_lines();
        }
        self.completion_for = (!values).then(|| self.authoring_key());
    }

    fn toggle_fold(&mut self, line: usize, only_close: bool, only_open: bool) -> bool {
        if !only_close && self.display.open_at(line) {
            return true;
        }
        if only_open || self.display.folded(line) {
            return false;
        }
        let Some(end) = structure::fold_end(&self.buffer, &self.syntax, line) else {
            return false;
        };
        let hidden = line + 1..end;
        if hidden.contains(&self.buffer.line(self.caret())) {
            self.buffer.move_to(self.buffer.line_end(line), false);
        }
        self.display.fold(hidden);
        true
    }

    fn configure_area(&mut self, p: &Painter<'_>, size: (f32, f32)) -> Area {
        let mut area = Area::new(
            size,
            self.buffer.line_count(),
            self.lines.cell,
            self.display.len(),
            self.presentation,
        );
        let wrap_width = if self.wraps() {
            let width = area.text_width();
            if self.reading.active() && !self.reading.structured() {
                width.min(100. * self.lines.cell)
            } else {
                width
            }
        } else {
            f32::INFINITY
        };
        if self.display.width() != wrap_width {
            let old = area.row_at(self.view.top);
            let anchor = self.display.at(old).line;
            self.display.configure(self.buffer.line_count(), wrap_width);
            self.ensure_line(p, anchor);
            self.view.top +=
                (self.display.first(anchor) as f64 - old as f64) * f64::from(area.row_height);
            area.rows = self.display.len();
        }
        area
    }

    fn ensure_line(&mut self, p: &Painter<'_>, line: usize) -> usize {
        let layout = self.reading.active().then(|| (
            self.reading.epoch(), !self.reading.structured(), self.reading.breaks(line),
        ));
        let rows = self
            .lines
            .get(&self.buffer, line, p)
            .wrap(self.display.width(), layout);
        self.display.set_rows(line, rows);
        rows
    }

    fn ensure_preceding_rows(&mut self, p: &Painter<'_>, mut before: usize, mut rows: usize) {
        while before > 0 && rows > 0 {
            let line = self.display.at(before - 1).line;
            rows = rows.saturating_sub(self.ensure_line(p, line));
            before = self.display.first(line);
        }
    }

    fn ensure_visible(&mut self, p: &Painter<'_>, area: &mut Area) -> Range<usize> {
        let first = area.row_at(self.view.top);
        let end = first + (area.height / area.row_height).ceil() as usize + 2;
        for row in first..end {
            if row >= self.display.len() {
                break;
            }
            self.ensure_line(p, self.display.at(row).line);
        }
        area.rows = self.display.len();
        area.visible_rows(self.view.top)
    }

    fn reveal_caret(&mut self, p: &Painter<'_>, area: &mut Area, mode: Option<ModePosition>, screen_top: f32) {
        let byte = mode.map_or_else(|| self.caret(), |at| at.byte);
        let line = self.buffer.line(byte);
        self.display.reveal(line);
        self.ensure_line(p, line);
        let offset = byte - self.buffer.line_start(line);
        let part = self.lines.get(&self.buffer, line, p).part_at(offset);
        area.rows = self.display.len();
        let first = self.display.first(line);
        let row_height = area.row_height;
        let top_pad = area.top_pad;
        // A newly mounted canvas may still have the loading label's height.
        // Never scroll past the target row to fit padding into that first frame.
        let bottom_inset = (area.height - row_height - top_pad).max(top_pad);
        let top_of = |row: usize| f64::from(top_pad) + row as f64 * f64::from(row_height);
        let mut row_top = top_of(first + part);
        let center = std::mem::take(&mut self.view.center_caret);
        if center || mode.is_some() {
            if self.wraps() {
                let before = ((area.height / row_height).ceil() as usize).saturating_sub(part);
                self.ensure_preceding_rows(p, first, before);
                area.rows = self.display.len();
                row_top = top_of(self.display.first(line) + part);
            }
            let target = mode.map_or((area.height - row_height) * 0.5, |at| {
                (at.screen_y - screen_top - row_height * 0.5).clamp(0., (area.height - row_height).max(0.))
            });
            self.view.top = (row_top - f64::from(target))
                .clamp(0., area.max_top());
        } else if row_top < self.view.top + f64::from(top_pad) {
            self.view.top = (row_top - f64::from(top_pad)).max(0.0);
        } else if row_top > self.view.top + f64::from(bottom_inset) {
            if self.wraps() {
                // Unmeasured wrapping above a distant target would otherwise move it again.
                let before = ((area.height / row_height).ceil() as usize).saturating_sub(part);
                self.ensure_preceding_rows(p, first, before);
                area.rows = self.display.len();
                row_top = top_of(self.display.first(line) + part);
            }
            self.view.top = (row_top - f64::from(bottom_inset))
                .clamp(0.0, area.max_top());
        }
        if self.wraps() {
            self.view.left = 0.0;
            return;
        }
        let layout = self.lines.get(&self.buffer, line, p);
        let x = layout.x(offset);
        let width = area.text_width();
        if center && !(self.view.left..=self.view.left + width).contains(&x) {
            let max_left = (layout.width() + TEXT_PAD - width).max(0.);
            self.view.left = (x - width * 0.5).clamp(0., max_left);
        } else if x < self.view.left {
            self.view.left = (x - TEXT_PAD).max(0.0);
        } else if x + TEXT_PAD > self.view.left + width {
            self.view.left = (x + TEXT_PAD - width).max(0.0);
        }
    }

    fn keyboard(
        &mut self,
        p: &Painter<'_>,
        area: &Area,
        input: &Input,
        ime: Ime<'_>,
    ) -> Option<String> {
        let composing = !ime.preedit().is_empty();
        let committing = self.view.composing && !ime.text().is_empty();
        if !self.read_only && (composing || committing) {
            self.view.escape_tab = false;
            if !ime.text().is_empty() {
                if composing || !self.markdown_symbol(ime.text()) {
                    self.buffer.insert(ime.text(), false);
                }
                self.reveal();
            }
            self.view.composing = composing;
            return None;
        }
        self.view.composing = false;
        let mut clipboard = None;
        if self.syntax.notes.is_some() && input.back && !self.buffer.has_extra_selections()
            && self.return_from_symbol()
        {
            self.completion = None;
            self.completion_for = Some(self.authoring_key());
            return None;
        }
        if let Some(action) = input.authoring {
            self.authoring_action(p, action);
            return None;
        }
        if self.syntax.notes.is_some() && !self.buffer.has_extra_selections() {
            if input.jump && self.at_jump_destination() && self.return_from_symbol() {
                self.completion = None;
                self.completion_for = Some(self.authoring_key());
                return None;
            }
            if input.jump {
                self.note_jump = Some(self.authoring_key());
                return None;
            }
        }
        self.dismiss_stale_completion();
        if !self.read_only && !input.paste && !input.shift && input.keys.is_empty()
            && self.suggestion_rect.is_some()
            && let Some(slot) = completion_slot(ime.text(), input.number_key)
            && let Some(suggestions) = &self.completion
            && suggestions.numbered
            && slot < suggestions.visible_count()
        {
            self.accept_suggestion(Some(suggestions.first_visible() + slot));
            return None;
        }
        for key in input.keys.iter().copied() {
            self.dismiss_stale_completion();
            let caret = self.caret();
            let selection = self.selection();
            let line = self.buffer.line(caret);
            if key != Key::Tab && key != Key::Escape {
                self.view.escape_tab = false;
            }
            if let Some(suggestions) = self.completion.as_mut() {
                match key {
                    Key::Up | Key::Down => {
                        suggestions.shift(key == Key::Down);
                        continue;
                    }
                    Key::Escape => {
                        self.completion = None;
                        self.view.escape_tab = true;
                        continue;
                    }
                    Key::Enter | Key::Tab
                        if !input.command && !input.shift
                            && (key != Key::Tab || !self.view.tab_navigation) =>
                    {
                        if key == Key::Tab {
                            self.view.refocus_after_tab = true;
                        }
                        self.accept_suggestion(None);
                        continue;
                    }
                    _ => {}
                }
            }
            match key {
                Key::Backspace | Key::Delete | Key::Tab | Key::Enter if self.read_only => {}
                Key::Copy | Key::Cut => {
                    clipboard = self.buffer.copy_selections();
                    if key == Key::Cut && !self.read_only && clipboard.is_some() {
                        self.buffer.replace_selections("");
                        self.reveal();
                        self.invalidate_lines();
                    }
                }
                Key::SelectAll => self.select_range(0..self.buffer.len()),
                Key::Escape => {
                    self.buffer.clear_extra_selections();
                    self.view.escape_tab = true;
                }
                Key::Tab if !input.command && !self.view.tab_navigation
                    && !std::mem::take(&mut self.view.escape_tab) =>
                {
                    if self.buffer.has_extra_selections() {
                        self.buffer.indent_at_selections(input.shift);
                    } else {
                        self.buffer.indent(input.shift);
                    }
                    self.view.refocus_after_tab = true;
                    self.reveal();
                    self.invalidate_lines();
                }
                Key::Enter => {
                    if self.buffer.has_extra_selections() {
                        self.buffer.enter_at_selections();
                    } else if input.shift || input.command || !self.enter_markdown_block() {
                        self.buffer.enter();
                    }
                    self.reveal();
                    self.invalidate_lines();
                }
                Key::Backspace | Key::Delete => {
                    if self.buffer.has_extra_selections() {
                        self.buffer.delete_at_selections(key == Key::Delete, input.command);
                        self.reveal();
                        self.invalidate_lines();
                        continue;
                    }
                    if key == Key::Backspace && !input.command && self.buffer.delete_pair() {
                        self.reveal();
                        self.invalidate_lines();
                        continue;
                    }
                    let forwards = key == Key::Delete;
                    let (range, kind) = if selection.is_empty() {
                        let other = if input.command {
                            self.buffer.offset_word(caret, forwards)
                        } else {
                            self.buffer.offset_char(caret, forwards)
                        };
                        let kind = if forwards {
                            Edit::Delete
                        } else {
                            Edit::Backspace
                        };
                        (caret.min(other)..caret.max(other), kind)
                    } else {
                        (selection, Edit::Separate)
                    };
                    if !range.is_empty() {
                        self.buffer.replace(range, "", kind);
                        self.reveal();
                        self.invalidate_lines();
                    }
                }
                Key::Left | Key::Right | Key::WordLeft | Key::WordRight => {
                    let forwards = matches!(key, Key::Right | Key::WordRight);
                    let target = if !input.shift && !selection.is_empty() {
                        if forwards {
                            selection.end
                        } else {
                            selection.start
                        }
                    } else if matches!(key, Key::WordLeft | Key::WordRight) {
                        self.buffer.offset_word(caret, forwards)
                    } else {
                        self.buffer.offset_char(caret, forwards)
                    };
                    if !input.shift && selection.is_empty() && target != caret && matches!(key, Key::Left | Key::Right) {
                        self.caret_motion.arrow(forwards);
                    }
                    self.buffer.move_to(target, input.shift);
                    self.reveal();
                }
                Key::Home | Key::End => {
                    let target = match (key, input.command) {
                        (Key::Home, true) => 0,
                        (Key::Home, false) => self.buffer.line_start(line),
                        (_, true) => self.buffer.len(),
                        (_, false) => self.buffer.line_end(line),
                    };
                    self.buffer.move_to(target, input.shift);
                    self.reveal();
                }
                Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                    let step = if matches!(key, Key::PageUp | Key::PageDown) {
                        ((area.height / area.row_height) as usize)
                            .saturating_sub(1)
                            .max(1)
                    } else {
                        1
                    };
                    self.ensure_line(p, line);
                    let source_line = self.lines.get(&self.buffer, line, p);
                    let offset = caret - self.buffer.line_start(line);
                    let part = source_line.part_at(offset);
                    let active = self.display.first(line) + part;
                    let x = self.view.preferred_x.unwrap_or_else(|| {
                        source_line.x(offset) - source_line.x(source_line.part_bytes(part).start) + source_line.part_indent(part)
                    });
                    let target = if matches!(key, Key::Up | Key::PageUp) {
                        active.saturating_sub(step)
                    } else {
                        (active + step).min(self.display.len() - 1)
                    };
                    let target = self.display.at(target);
                    self.ensure_line(p, target.line);
                    let offset = self
                        .lines
                        .get(&self.buffer, target.line, p)
                        .byte_in_part(target.part, x);
                    self.buffer
                        .move_to(self.buffer.line_start(target.line) + offset, input.shift);
                    self.view.preferred_x = Some(x);
                    self.view.reveal = true;
                }
                _ => {}
            }
        }
        if !self.read_only && !ime.text().is_empty() {
            self.view.escape_tab = false;
            self.type_text(ime.text(), input.paste);
            self.reveal();
        }
        clipboard
    }

    fn type_text(&mut self, text: &str, paste: bool) {
        if !paste && self.markdown_symbol(text) { return; }
        if !self.buffer.has_extra_selections() && !paste && let [byte] = text.as_bytes() {
            if matches!(byte, b')' | b']' | b'}') && self.buffer.skip_closer(char::from(*byte)) {
                return;
            }
            let close = match byte {
                b'(' => Some(b')'),
                b'[' => Some(b']'),
                b'{' => Some(b'}'),
                _ => None,
            };
            if let Some(close) = close
                && self.allows_pair()
                && self.buffer.insert_pair(*byte, close)
            {
                return;
            }
        }
        self.buffer.insert(text, !paste);
    }

    fn allows_pair(&self) -> bool {
        let at = self.caret();
        let line = self.buffer.line(at);
        let start = self.buffer.line_start(line);
        match self.syntax.row(line) {
            RowMode::Fence => false,
            RowMode::Lex(Mode::Markdown) if at - start <= 4096 => {
                !structure::in_inline_literal(&Cow::from(self.buffer.rope().byte_slice(start..at)))
            }
            RowMode::Lex(_) => true,
        }
    }

    fn pointer(
        &mut self,
        p: &Painter<'_>,
        area: &Area,
        input: &Input,
        pointer: Option<(f32, f32)>,
        hovered: bool,
        press_count: u32,
    ) -> bool {
        if input.cancel {
            self.view.drag = None;
            return false;
        }
        let Some((x, y)) = pointer else {
            if !input.down {
                self.view.drag = None;
            }
            return false;
        };
        if hovered
            && let (Some(rect), Some(suggestions)) = (self.suggestion_rect, &mut self.completion)
            && (rect.x..=rect.x + rect.w).contains(&x)
            && (rect.y..rect.y + rect.h).contains(&y)
        {
            let row = (((y - rect.y) / SUGGESTION_HEIGHT) as usize)
                .min(suggestions.visible_count() - 1);
            if input.pressed {
                let choice = suggestions.first_visible() + row;
                self.accept_suggestion(Some(choice));
                return false;
            }
            if input.scroll != 0. || input.scroll_x != 0. {
                return suggestions.scroll_rows(input.scroll / SUGGESTION_HEIGHT, row);
            }
        }
        if hovered && (input.scroll != 0.0 || input.scroll_x != 0.0) {
            self.view.reveal = false;
            let horizontal = if input.shift && input.scroll_x == 0.0 {
                input.scroll
            } else {
                input.scroll_x
            };
            let vertical = if !self.wraps() && input.shift && input.scroll_x == 0.0 {
                0.0
            } else {
                input.scroll
            };
            self.view.top = (self.view.top + f64::from(vertical)).clamp(0.0, area.max_top());
            if !self.wraps() && horizontal != 0.0 {
                let max_width = area
                    .visible_rows(self.view.top)
                    .map(|row| {
                        self.lines
                            .get(&self.buffer, self.display.at(row).line, p)
                            .width()
                    })
                    .fold(0.0_f32, f32::max);
                let max_left = (max_width + TEXT_PAD - area.text_width()).max(0.0);
                self.view.left = (self.view.left + horizontal).clamp(0.0, max_left);
            }
        }
        if hovered && input.pressed {
            self.view.reveal = false;
            self.view.preferred_x = None;
            if let Some(bar) = area.bar(&self.view).filter(|_| x >= area.track_x) {
                let grip = if (bar.y..=bar.y + bar.h).contains(&y) {
                    y - bar.y
                } else {
                    bar.h / 2.0
                };
                self.view.drag = Some(Drag::Scrollbar { grip });
                self.scroll_thumb(area, bar, y, grip);
            } else {
                let Visual { line, part } =
                    self.display.at(area.row_at(f64::from(y) + self.view.top));
                if area.fold_gutter(x, self.presentation.embedded)
                    && part == 0
                    && !input.shift
                    && self.toggle_fold(line, false, false)
                {
                    return false;
                }
                let from_gutter = x < area.gutter && !input.shift;
                let clicks = if input.shift || input.command || x >= area.track_x {
                    1
                } else {
                    press_count
                };
                if from_gutter || clicks >= 3 {
                    self.buffer.select(
                        self.buffer.line_start(line),
                        self.buffer.line_start(line + 1),
                    );
                    self.view.drag = Some(Drag::Lines { anchor: line, from_gutter });
                } else if clicks == 2 {
                    let range = self.word_hit(p, area, (x, y));
                    self.buffer.select(range.start, range.end);
                    self.view.drag = Some(Drag::Words { start: range.start, end: range.end });
                } else {
                    let head = self.hit(p, area, (x, y));
                    self.buffer.move_to(head, input.shift);
                    if input.command && !input.shift && !self.view.composing && self.syntax.notes.is_some() {
                        self.note_jump = Some(self.authoring_key());
                        self.view.drag = None;
                        return true;
                    }
                    self.view.drag = Some(Drag::Text);
                }
                self.view.last_auto_scroll = None;
            }
        }

        let mut repaint = false;
        match self.view.drag {
            Some(Drag::Scrollbar { grip }) if input.down || input.released => {
                if let Some(bar) = area.bar(&self.view) {
                    self.scroll_thumb(area, bar, y, grip);
                }
            }
            Some(Drag::Text | Drag::Words { .. } | Drag::Lines { .. }) if input.down || input.released => {
                if !input.pressed {
                    let outside = if y < 0.0 {
                        y
                    } else {
                        (y - area.height).max(0.0)
                    };
                    if input.down && outside != 0.0 && area.max_top() > 0.0 {
                        let now = Instant::now();
                        let dt = self
                            .view
                            .last_auto_scroll
                            .replace(now)
                            .map_or(0.016, |last| {
                                now.duration_since(last).as_secs_f32().min(0.050)
                            });
                        self.view.top = (self.view.top
                            + f64::from(outside.clamp(-160.0, 160.0) * 14.0 * dt))
                        .clamp(0.0, area.max_top());
                        repaint = self.view.top > 0.0 && self.view.top < area.max_top();
                    } else {
                        self.view.last_auto_scroll = None;
                    }
                    let y = y.clamp(0.0, (area.height - 1.0).max(0.0));
                    if let Some(Drag::Lines { anchor, .. }) = self.view.drag {
                        let line = self
                            .display
                            .at(area.row_at(f64::from(y) + self.view.top))
                            .line;
                        let (anchor, head) = if line < anchor {
                            (anchor + 1, line)
                        } else {
                            (anchor, line + 1)
                        };
                        self.buffer
                            .select(self.buffer.line_start(anchor), self.buffer.line_start(head));
                    } else if let Some(Drag::Words { start, end }) = self.view.drag {
                        let target = self.word_hit(p, area, (x, y));
                        if target.start < start {
                            self.buffer.select(end, target.start);
                        } else {
                            self.buffer.select(start, target.end);
                        }
                    } else {
                        let head = self.hit(p, area, (x, y));
                        if head != self.caret() {
                            self.buffer.move_to(head, true);
                        }
                    }
                }
            }
            _ => {}
        }
        if !input.down {
            self.view.drag = None;
        }
        repaint
    }

    fn scroll_thumb(&mut self, area: &Area, bar: Rect, y: f32, grip: f32) {
        let travel = area.height - bar.h - 4.0;
        if travel > 0.0 {
            let portion = ((y - grip - 2.0) / travel).clamp(0.0, 1.0);
            self.view.top = f64::from(portion) * area.max_top();
        }
    }

    fn hit(&mut self, p: &Painter<'_>, area: &Area, (x, y): (f32, f32)) -> usize {
        let Visual { line, part } = self.display.at(area.row_at(f64::from(y) + self.view.top));
        self.ensure_line(p, line);
        let start = self.buffer.line_start(line);
        start
            + self
                .lines
                .get(&self.buffer, line, p)
                .byte_in_part(part, x.min(area.text_right) - area.text_left + self.view.left)
    }

    fn word_hit(&mut self, p: &Painter<'_>, area: &Area, (x, y): (f32, f32)) -> Range<usize> {
        let Visual { line, part } = self.display.at(area.row_at(f64::from(y) + self.view.top));
        self.ensure_line(p, line);
        let start = self.buffer.line_start(line);
        let layout = self.lines.get(&self.buffer, line, p);
        let local_x = x.min(area.text_right) - area.text_left + self.view.left;
        let byte = layout.grapheme_in_part(part, local_x);
        let word = crate::words::at(layout.text(), byte);
        start + word.start..start + word.end
    }

    fn paint(
        &mut self,
        p: &mut Painter<'_>,
        palette: Palette,
        area: &Area,
        visible: Range<usize>,
        ime: Option<Ime<'_>>,
        moved: bool,
        pointer: Option<(f32, f32)>,
    ) -> Option<usize> {
        p.rect(Rect::new(0.0, 0.0, area.width, area.height), palette.paper);
        p.opaque();
        let caret = self.caret();
        let caret_line = self.buffer.line(caret);
        let selection = self.selection();
        let extra_selections = self.buffer.extra_selections();
        self.view.context_selection = None;
        let composition = ime.filter(|ime| !ime.preedit().is_empty());
        let composition_line = self.buffer.line(selection.start);
        let cell = self.lines.cell;
        let appearance = self.presentation;
        let markdown = appearance.markdown.is_some();
        let font = Font::mono(appearance.font_size);
        let glyph_top = (area.row_height - appearance.font_size) * 0.5;
        let guide = if appearance.guides { cell * self.buffer.indentation.width as f32 } else { 0.0 };
        let mut caret_for_suggestions = None;
        let revision = self.diagnostic_revision();
        let diagnostics = revision.map_or(&[][..], |key| self.diagnostics.issues(key));
        let mut hovered_diagnostic = None;
        for row in visible.clone() {
            let Visual { line: number, part } = self.display.at(row);
            let y = area.y(row, self.view.top);
            if let Some((ranges, color)) = &self.comparison {
                let after = ranges.partition_point(|range| range.end <= number);
                if ranges.get(after).is_some_and(|range| range.contains(&number)) {
                    p.rect(Rect::new(0.0, y, area.track_x, area.row_height), *color);
                }
            }
            let glyph_y = y + glyph_top;
            let start = self.buffer.line_start(number);
            let end = self.buffer.line_end(number);
            let line = self.lines.get(&self.buffer, number, p);
            line.prepare(self.syntax.prepare_row(number, self.buffer.rope()));
            let bytes = line.part_bytes(part);
            let origin = area.text_left + line.part_indent(part) - self.view.left - line.x(bytes.start);
            let active = number == caret_line && line.part_at(caret - start) == part;
            let composing =
                number == composition_line && line.part_at(selection.start - start) == part;
            if active && !appearance.embedded {
                p.rect(
                    Rect::new(area.gutter, y, area.track_x - area.gutter, area.row_height),
                    if markdown {
                        palette.paper.mix(palette.accent, if palette.dark { 0.08 } else { 0.05 })
                    } else {
                        palette.hover
                    },
                );
            }
            let clipped = area.text_left..area.text_right;
            let visual_start = start + bytes.start;
            let visual_end = start + bytes.end;
            let last_part = visual_end == end;
            let selection_end = visual_end
                + if last_part {
                    self.buffer.line_start(number + 1) - end
                } else {
                    0
                };
            for span in std::iter::once(selection.clone()).chain(extra_selections.iter().map(|range| range.range())) {
                if span.is_empty() || span.start >= selection_end || span.end <= visual_start {
                    continue;
                }
                let x1 = origin + line.x(span.start.max(visual_start) - start);
                let tail = if last_part && span.end > end {
                    cell * 0.75
                } else {
                    0.0
                };
                let x2 = origin + line.x(span.end.min(visual_end) - start) + tail;
                fill_horizontal(p, clipped.clone(), x1..x2, y, area.row_height, palette.selected);
                if p.response().secondary_clicked() && pointer.is_some_and(|(x, py)| {
                    clipped.contains(&x) && (x1..x2).contains(&x)
                        && (y..y + area.row_height).contains(&py)
                }) {
                    self.view.context_selection = Some(span);
                }
            }
            let first = diagnostics.partition_point(|issue| issue.bytes.end < visual_start);
            for (offset, issue) in diagnostics[first..].iter().enumerate() {
                let span = &issue.bytes;
                let at_end = span.is_empty() && last_part && span.start == visual_end;
                if span.start >= selection_end && !at_end {
                    break;
                }
                if at_end || span.start < selection_end && span.end > visual_start {
                    let left = origin + line.x(span.start.max(visual_start).min(visual_end) - start);
                    let right = origin + line.x(span.end.min(visual_end) - start);
                    let right = right.max(left + if at_end { cell * 0.5 } else { 3.0 });
                    let color = p.theme().danger;
                    fill_horizontal(p, clipped.clone(), left..right, y + area.row_height - 3.0, 2.0, color);
                    if pointer.is_some_and(|(x, py)| {
                        clipped.contains(&x) && (left..right).contains(&x)
                            && (y..y + area.row_height).contains(&py)
                    }) {
                        hovered_diagnostic = Some(first + offset);
                    }
                }
            }
            if p.response().focused()
                && let Some(pair) = self.pair.as_ref()
            {
                let color = if pair.partner.is_some() {
                    palette.accent.alpha(0.22)
                } else {
                    Color::hex(0xda5650).alpha(0.26)
                };
                for token in std::iter::once(&pair.token).chain(pair.partner.as_ref()) {
                    if token.start < visual_end && token.end > visual_start {
                        let left = origin + line.x(token.start.max(visual_start) - start);
                        let right = origin + line.x(token.end.min(visual_end) - start);
                        fill_horizontal(p, clipped.clone(), left..right, y, area.row_height, color);
                    }
                }
            }
            let mut caret_x = None;
            if let Some(ime) = composition.filter(|_| composing) {
                let head = selection.start.saturating_sub(start);
                let suffix = selection.end.min(visual_end).saturating_sub(start);
                let x = origin + line.x(head);
                let composed = ime.preedit();
                let width = p.measure(font, composed);
                line.paint(
                    p,
                    palette,
                    DrawLine {
                        bytes: bytes.start..head,
                        visible: clipped.clone(),
                        origin,
                        y: glyph_y,
                        font,
                        whitespace: appearance.whitespace,
                        guide,
                    },
                );
                if x + width > area.text_left && x < area.text_right {
                    p.text(font, (x, glyph_y), composed, palette.ink);
                    fill_horizontal(
                        p,
                        clipped.clone(),
                        x..x + width,
                        y + area.row_height - 3.0,
                        1.0,
                        palette.accent,
                    );
                }
                line.paint(
                    p,
                    palette,
                    DrawLine {
                        bytes: suffix..bytes.end,
                        visible: clipped.clone(),
                        origin: x + width - line.x(suffix),
                        y: glyph_y,
                        font,
                        whitespace: appearance.whitespace,
                        guide,
                    },
                );
                caret_x = Some(x + p.measure(font, crate::caret::preedit_prefix(ime)));
            } else {
                if active && composition.is_none() {
                    caret_x = Some(origin + line.x(caret - start));
                }
                line.paint(
                    p,
                    palette,
                    DrawLine {
                        bytes,
                        visible: clipped,
                        origin,
                        y: glyph_y,
                        font,
                        whitespace: appearance.whitespace,
                        guide,
                    },
                );
            }
            if appearance.endings && last_part && selection_end > end && !(composing && composition.is_some()) {
                let x = origin + line.x(end - start) + 2.0;
                if area.text_left <= x && x < area.text_right {
                    p.text(font, (x, glyph_y), "↵", palette.muted.alpha(0.6));
                }
            }
            if ime.is_some() {
                for cursor in extra_selections.iter().filter(|cursor| cursor.anchor == cursor.head
                    && cursor.head >= start && cursor.head <= end) {
                    let byte = cursor.head - start;
                    if line.part_at(byte) == part {
                        let x = origin + line.x(byte);
                        if x >= area.text_left && x <= area.text_right {
                            let rect = crate::caret::rect(p, font, x, y, area.row_height, area.text_left..area.text_right);
                            crate::caret::paint(p, rect, palette, moved);
                        }
                    }
                }
            }
            if ime.is_some()
                && let Some(x) = caret_x
                && (composition.is_some() || (area.text_left..=area.text_right).contains(&x))
            {
                let rect = crate::caret::rect(p, font, x, y, area.row_height, area.text_left..area.text_right);
                p.ime_caret(rect);
                if composition.is_some() || selection.is_empty() {
                    self.caret_motion.draw(p, rect, area.row_height, area.text_left..area.text_right, palette, moved);
                }
                if composition.is_none() {
                    caret_for_suggestions = Some(rect);
                }
            }
        }

        // Mask partially visible glyphs at the edges of the text lane.
        if markdown {
            p.rect(
                Rect::new(area.gutter, 0.0, area.text_left - area.gutter, area.height),
                palette.paper,
            );
            p.rect(
                Rect::new(
                    area.text_right,
                    0.0,
                    area.track_x - area.text_right,
                    area.height,
                ),
                palette.paper,
            );
        }
        p.rect(
            Rect::new(0.0, 0.0, area.gutter, area.height),
            if markdown { palette.paper } else { palette.sidebar },
        );
        if !appearance.embedded {
            p.rect(Rect::new(area.gutter - 1.0, 0.0, 1.0, area.height), palette.border);
        }
        for row in visible {
            let Visual { line: number, part } = self.display.at(row);
            if part > 0 {
                continue;
            }
            let size = (appearance.font_size - 2.0).max(8.0);
            let gutter_font = Font::mono(size);
            let y = area.y(row, self.view.top) + (area.row_height - size) * 0.5;
            if appearance.numbers {
                let text = (number + 1).to_string();
                let inset = if appearance.embedded { FOLD_WIDTH + 4.0 } else { 10.0 };
                let x = area.gutter - inset - p.measure(gutter_font, &text);
                p.text(gutter_font, (x.max(1.0), y), text,
                    if appearance.embedded { palette.faint } else if number == caret_line { palette.ink } else { palette.muted });
            }
            let folded = self.display.folded(number);
            let line = self.lines.get(&self.buffer, number, p);
            if folded || structure::foldable(&self.syntax, number, line.text()) {
                let x = if appearance.embedded { area.gutter - FOLD_WIDTH + 3.0 } else { 3.0 };
                let middle = area.y(row, self.view.top) + area.row_height * 0.5;
                crate::shell::disclosure::paint(
                    p,
                    Rect::new(x, middle - 5.0, 10.0, 10.0),
                    palette.muted,
                    if folded { 0.0 } else { 1.0 },
                    crate::shell::disclosure::SOFT,
                );
            }
        }
        p.rect(
            Rect::new(area.track_x, 0.0, SCROLL_WIDTH, area.height),
            palette.paper,
        );
        if let Some(thumb) = area.bar(&self.view) {
            let opacity = if matches!(self.view.drag, Some(Drag::Scrollbar { .. })) {
                0.72
            } else {
                0.43
            };
            p.rounded(thumb, 3.0, palette.muted.alpha(opacity));
        }
        self.suggestion_rect = caret_for_suggestions.and_then(|caret| {
            self.completion
                .as_ref()
                .and_then(|suggestions| paint_suggestions(p, palette, area, caret, suggestions))
        });
        hovered_diagnostic
    }
}

fn paint_suggestions(
    p: &mut Painter<'_>,
    palette: Palette,
    area: &Area,
    caret: Rect,
    suggestions: &Suggestions,
) -> Option<Rect> {
    let shown = suggestions.visible_count();
    let measured = shown as f32 * SUGGESTION_HEIGHT;
    let width = area.text_width().min(336.0);
    if width < 65.0 || measured >= area.height {
        return None;
    }
    let x = caret.x.clamp(area.text_left, area.text_right - width);
    let y = if caret.y + caret.h + measured + 4.0 < area.height {
        caret.y + caret.h + 2.0
    } else {
        (caret.y - measured - 2.0).max(0.0)
    };
    let rect = Rect::new(x, y, width, measured);
    p.rect(
        Rect::new(x - 1.0, y - 1.0, width + 2.0, measured + 2.0),
        palette.border,
    );
    p.rect(rect, palette.paper);
    let first = suggestions.first_visible();
    let overflow = suggestions.choices.len() > shown;
    let right = width - if overflow { 10. } else { 6. };
    for (row, choice) in suggestions.choices[first..first + shown].iter().enumerate() {
        let y = y + row as f32 * SUGGESTION_HEIGHT;
        let selected = row + first == suggestions.selected;
        if selected {
            p.rect(Rect::new(x, y, width, SUGGESTION_HEIGHT), palette.selected);
        }
        choice.icon.paint(p, Rect::new(x + 8., y + 5., 16., 16.), palette, selected);
        let font = Font::mono(14.0);
        let mut label = Cow::Borrowed(choice.label.as_str());
        let label_x = 31.0;
        let text_end = if suggestions.numbered { right - 21. } else { right };
        let label_width = text_end - label_x;
        if p.measure(font, &label) > label_width {
            let count = ((label_width - p.measure(font, "…")) / p.measure(font, "M").max(1.0)) as usize;
            label = Cow::Owned(format!("{}…", label.chars().take(count).collect::<String>()));
        }
        p.text(font, (x + label_x, y + 5.0), &label, palette.ink);
        let detail_x = (p.measure(font, &label) + label_x + 12.0).max(136.0);
        if detail_x + p.measure(Font::ui(12.0), choice.detail) <= text_end {
            p.text(
                Font::ui(12.0),
                (x + detail_x, y + 6.0),
                choice.detail,
                palette.muted,
            );
        }
        if suggestions.numbered {
            paint_completion_number(p, x + right - 16., y + 5., row, palette);
        }
    }
    if overflow {
        let thumb = (measured * shown as f32 / suggestions.choices.len() as f32).max(8.);
        let top = y + (measured - thumb) * suggestions.scroll_progress();
        p.rounded(Rect::new(x + width - 5., top, 3., thumb), 1.5, palette.muted.alpha(0.6));
    }
    Some(rect)
}

struct Area {
    width: f32,
    height: f32,
    rows: usize,
    gutter: f32,
    text_left: f32,
    text_right: f32,
    track_x: f32,
    top_pad: f32,
    row_height: f32,
}

impl Area {
    fn new((width, height): (f32, f32), line_count: usize, cell: f32, rows: usize, presentation: Presentation) -> Self {
        let width = width.max(1.0);
        let digits = (line_count.ilog10() + 1).max(2) as f32;
        let gutter = (if presentation.numbers { digits * cell + 26.0 } else { FOLD_WIDTH }).min(width * 0.42);
        let track_x = (width - SCROLL_WIDTH).max(gutter);
        let mut text_left = (gutter + TEXT_PAD).min(track_x);
        let mut text_right = track_x;
        if let Some(markdown) = presentation.markdown {
            let available = (track_x - gutter).max(1.0);
            let lane = markdown.width(available);
            let margin = (available - lane) * 0.5;
            text_left = (gutter + margin + 6.0).min(track_x);
            text_right = (track_x - margin).max(text_left);
        }
        Self {
            width,
            height: height.max(1.0),
            rows,
            gutter,
            text_left,
            text_right,
            track_x,
            top_pad: presentation.top_pad(),
            row_height: presentation.row_height,
        }
    }

    fn text_width(&self) -> f32 {
        (self.text_right - self.text_left).max(1.0)
    }

    fn fold_gutter(&self, x: f32, embedded: bool) -> bool {
        if embedded {
            (self.gutter - FOLD_WIDTH..self.gutter).contains(&x)
        } else {
            x < FOLD_WIDTH
        }
    }

    fn extent(&self) -> f64 {
        self.rows as f64 * f64::from(self.row_height) + 2.0 * f64::from(self.top_pad)
    }

    fn max_top(&self) -> f64 {
        (self.extent() - f64::from(self.height)).max(0.0)
    }

    fn row_at(&self, document_y: f64) -> usize {
        (((document_y - f64::from(self.top_pad)).max(0.0) / f64::from(self.row_height)) as usize)
            .min(self.rows - 1)
    }

    fn visible_rows(&self, top: f64) -> Range<usize> {
        let start = self.row_at(top);
        let end = self.row_at(top + f64::from(self.height)) + 1;
        start..end
    }

    fn y(&self, row: usize, top: f64) -> f32 {
        (f64::from(self.top_pad) + row as f64 * f64::from(self.row_height) - top) as f32
    }

    fn bar(&self, view: &View) -> Option<Rect> {
        let track = self.height - 4.0;
        if self.max_top() <= 0.0 || track < 30.0 {
            return None;
        }
        let height = ((f64::from(self.height) / self.extent()) as f32 * track).clamp(25.0, track);
        let y = (view.top / self.max_top()) as f32 * (track - height) + 2.0;
        Some(Rect::new(self.width - 8.0, y, 5.0, height))
    }
}

fn fill_horizontal(
    p: &mut Painter<'_>,
    clip: Range<f32>,
    span: Range<f32>,
    y: f32,
    height: f32,
    color: Color,
) {
    let start = span.start.max(clip.start);
    let end = span.end.min(clip.end);
    if end > start {
        p.rect(Rect::new(start, y, end - start, height), color);
    }
}

#[cfg(test)]
mod tests {
    use cpui::{App, Context, Key, Offscreen, Shortcut, Theme, Ui};

    use super::{Indentation, LineEnding, SourceEditor};
    use crate::palette::ThemeName;

    struct Pane {
        editor: SourceEditor,
        focus: bool,
    }

    impl App for Pane {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.editor.show(
                ui,
                ThemeName::ChenGuang.palette(),
                540.0,
                300.0,
                std::mem::take(&mut self.focus),
            );
            ui.button("下一个");
        }
    }

    #[test]
    fn ctrl_location_centers_a_distant_source_caret_on_request() {
        use std::time::{Duration, Instant};
        let text = "0123456789\n".repeat(350);
        let mut app = Pane { editor: SourceEditor::new(&text), focus: true };
        let mut cx = Context::new(Theme::light());
        let mut target = Offscreen::new(540., 330., 1.).unwrap();
        let start = Instant::now();
        let byte = 11 * 180;
        app.editor.buffer.select(byte, byte);
        for _ in 0..4 {
            cx.frame(&mut target, &mut app);
        }
        app.editor.view.top = 0.;
        for ms in [0u64, 800, 1020] {
            cx.input.control_released_alone = true;
            for i in 0..3 {
                cx.input.time = Some(start + Duration::from_millis(ms + 16 * i));
                cx.frame(&mut target, &mut app);
            }
            if ms < 1020 {
                assert_eq!(app.editor.view.top, 0.);
            }
        }
        assert!(app.editor.view.top > 2000.);
        assert_eq!(app.editor.caret(), byte);
    }

    #[test]
    fn ctrl_locates_a_caret_beyond_either_horizontal_edge() {
        use std::time::{Duration, Instant};

        for (byte, scroll) in [(5, 700.), (160, -700.)] {
            let text = "0123456789".repeat(40);
            let mut app = Pane { editor: SourceEditor::new(&text), focus: true };
            app.editor.set_soft_wrap(false);
            app.editor.select_range(byte..byte);
            let mut theme = Theme::light();
            theme.motion = 0.;
            let mut cx = Context::new(theme);
            let mut target = Offscreen::new(540., 330., 1.).unwrap();
            cx.input.pointer = Some((270., 70.));
            for _ in 0..4 {
                cx.frame(&mut target, &mut app);
            }
            let visible = |area: Option<cpui::Rect>| area.filter(|rect| rect.w <= 6.);
            assert!(visible(cx.frame(&mut target, &mut app).ime_area).is_some());
            cx.input.scroll_x = scroll;
            assert!(visible(cx.frame(&mut target, &mut app).ime_area).is_none());
            let reading_left = app.editor.view.left;
            let before = target.snapshot().pixels.clone();

            let start = Instant::now();
            cx.input.time = Some(start);
            cx.input.control_released_alone = true;
            assert!(visible(cx.frame(&mut target, &mut app).ime_area).is_none());
            assert_eq!(app.editor.view.left, reading_left);
            let after = target.snapshot();
            let stride = after.width as usize;
            let changed_at_edge = before
                .iter()
                .zip(&after.pixels)
                .enumerate()
                .filter(|(i, (a, b))| a != b && if scroll > 0. {
                    i % stride < 100
                } else {
                    i % stride > stride - 100
                })
                .count();
            assert!(changed_at_edge > 80, "the side with the hidden caret should show an arrow");

            cx.input.time = Some(start + Duration::from_millis(170));
            cx.input.control_released_alone = true;
            cx.frame(&mut target, &mut app);
            let rect = visible(cx.frame(&mut target, &mut app).ime_area).expect("original caret visible");
            assert!(rect.x > 0. && rect.x < 530.);
            assert!((reading_left - app.editor.view.left) * scroll > 0.);
            assert_eq!(app.editor.caret(), byte);
        }
    }

    #[test]
    fn source_multiclick_selects_the_clicked_word_and_wrapped_logical_line() {
        use std::time::{Duration, Instant};

        let line = "prefix snake_case+suffix ".repeat(12);
        let text = format!("{line}\nlast");
        for embedded in [false, true] {
            let mut ctx = Context::new(Theme::light());
            let mut target = Offscreen::new(540., 330., 1.).unwrap();
            let mut pane = Pane { editor: SourceEditor::new(&text), focus: true };
            if embedded {
                pane.editor.configure_fence(14., true, false);
            }
            ctx.frame(&mut target, &mut pane);
            let rect = ctx.accessibility().nodes.iter()
                .find(|(_, node)| node.role() == cpui::accesskit::Role::MultilineTextInput)
                .and_then(|(_, node)| node.bounds()).unwrap();
            let editor = &pane.editor;
            let cell = editor.lines.cell;
            let area = super::Area::new(
                (540., 300.), editor.buffer.line_count(), cell, editor.display.len(), editor.presentation,
            );
            let part = editor.lines.part_start(0, 1).unwrap();
            let at = part + line[part..].find("snake_case").unwrap();
            let word_end = at + "snake_case".len();
            // The caret snaps after the letter, while the click still lands on it.
            let left = rect.x0 as f32 + area.text_left;
            let x = left + ((word_end - part) as f32 - 0.2) * cell;
            let y = rect.y0 as f32 + area.y(1, 0.) + area.row_height / 2.;
            let mut time = Instant::now();
            ctx.input.pointer = Some((x, y));

            for expected in [word_end..word_end, at..word_end, 0..line.len() + 1, 0..line.len() + 1] {
                time += Duration::from_millis(40);
                ctx.input.time = Some(time);
                ctx.input.pressed = true;
                ctx.input.down = true;
                ctx.frame(&mut target, &mut pane);
                assert_eq!(pane.editor.selection(), expected);

                time += Duration::from_millis(40);
                ctx.input.time = Some(time);
                ctx.input.down = false;
                ctx.input.released = true;
                ctx.frame(&mut target, &mut pane);
                assert_eq!(pane.editor.selection(), expected);
            }

            time += Duration::from_millis(40);
            ctx.input.time = Some(time);
            ctx.input.shift = true;
            ctx.input.pressed = true;
            ctx.input.down = true;
            ctx.frame(&mut target, &mut pane);
            assert_eq!(pane.editor.selection(), 0..word_end);

            ctx.input.shift = false;
            for (delay, pointer, pressed, down, expected) in [
                (40, (x, y), false, false, 0..word_end),
                (600, (x, y), true, true, word_end..word_end),
                (40, (x, y), false, false, word_end..word_end),
                (40, (x, y), true, true, at..word_end),
                (40, (left + 0.2 * cell, y - area.row_height), false, true, 0..word_end),
                (40, (x, y), false, true, at..word_end),
                (40, (x, y), false, false, at..word_end),
            ] {
                time += Duration::from_millis(delay);
                ctx.input.time = Some(time);
                ctx.input.pointer = Some(pointer);
                ctx.input.pressed = pressed;
                ctx.input.down = down;
                ctx.input.released = !down;
                ctx.frame(&mut target, &mut pane);
                assert_eq!(pane.editor.selection(), expected);
            }
        }
    }

    #[test]
    fn preview_scroll_requires_a_new_click_after_leaving() {
        struct Page(SourceEditor, f32);
        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let (_, page) = ui.scroll().w(480.).h(340.).children_with_response(|ui| {
                    ui.column().h(90.);
                    self.0.show_nested_preview(ui, ThemeName::ChenGuang.palette(), 460., 160.);
                    ui.column().h(500.);
                });
                self.1 = ui.scroll_offset(&page);
            }
        }
        let mut page = Page(SourceEditor::read_only(&"指南正文\n".repeat(80), "markdown"), 0.);
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(480., 340., 1.).unwrap();
        for _ in 0..4 { ctx.frame(&mut target, &mut page); }
        let mut step = |y, press, scroll| {
            ctx.input.pointer = Some((100., y));
            ctx.input.pressed = press;
            ctx.input.down = press;
            ctx.input.scroll = scroll;
            ctx.input.scroll_began = scroll != 0.;
            ctx.frame(&mut target, &mut page);
            if press {
                ctx.input.down = false;
                ctx.input.released = true;
                ctx.frame(&mut target, &mut page);
            }
            (page.1, page.0.view.top)
        };
        assert_eq!(step(120., false, 20.), (20., 0.));
        step(120., true, 0.);
        assert_eq!(step(120., false, 52.), (20., 52.));
        assert_eq!(step(300., false, 12.), (32., 52.));
        assert_eq!(step(120., false, 20.), (52., 52.));
        step(120., true, 0.);
        assert_eq!(step(120., false, -12.), (52., 40.));
    }

    #[test]
    fn continuous_scroll_keeps_the_document_or_fence_until_handoff() {
        struct Note(SourceEditor, f32);
        impl App for Note {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let (_, page) = ui.scroll().w(480.).h(300.).children_with_response(|ui| {
                    ui.column().h(90.);
                    self.0.show(ui, ThemeName::ChenGuang.palette(), 460., 140., false);
                    ui.column().h(500.);
                });
                self.1 = ui.scroll_offset(&page);
            }
        }
        let mut note = Note(SourceEditor::new(&"let x = 0;\n".repeat(80)), 0.);
        note.0.configure_fence(14., false, false);
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(480., 300., 1.).unwrap();
        ctx.input.pointer = Some((100., 70.));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut note);
        }
        let mut now = std::time::Instant::now();
        let mut step = |began, delta| {
            now += std::time::Duration::from_millis(16);
            ctx.input.time = Some(now);
            ctx.input.scroll_began = began;
            ctx.input.scroll = delta;
            ctx.frame(&mut target, &mut note);
            (note.1, note.0.view.top)
        };
        // The fence passes under the stationary pointer during a document gesture.
        assert_eq!(step(true, 48.), (48., 0.));
        assert_eq!(step(false, 12.), (60., 0.));
        assert_eq!(step(true, 35.), (60., 35.));
        let (page, end) = step(false, 10_000.);
        assert_eq!(page, 60.);
        assert!(end > 1_000.);
        assert_eq!(step(false, 20.), (80., end));
        assert_eq!(step(false, -10.), (70., end));
        assert_eq!(step(true, -20.), (70., end - 20.));

        // A wheel notch is delivered across several frames, including frames without input.
        ctx.input.scroll_notches = true;
        ctx.input.scroll = -48.;
        for _ in 0..12 {
            now += std::time::Duration::from_millis(16);
            ctx.input.time = Some(now);
            ctx.frame(&mut target, &mut note);
        }
        assert_eq!(note.1, 70.);
        assert!((note.0.view.top - (end - 68.)).abs() < 0.1);
    }

    #[test]
    fn native_syntax_yaml_paints_two_errors_from_one_automatic_pass() {
        use std::time::{Duration, Instant};

        let input = "第一处: @错误\n正常: true\n第二处: @另一个错误\n";
        let mut pane = Pane { editor: SourceEditor::new(input), focus: true };
        pane.editor.set_language("yaml");
        let theme = Theme::light();
        let danger = theme.danger;
        let rgb = [danger.r, danger.g, danger.b]
            .into_iter()
            .fold(0, |color, x| (color << 8) | (x * 255.).round() as u32);
        let mut context = Context::new(theme);
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while pane.editor.diagnostics().is_empty() {
            assert!(Instant::now() < deadline);
            context.frame(&mut target, &mut pane);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(pane.editor.diagnostics().len(), 2);
        context.frame(&mut target, &mut pane);
        let snapshot = target.snapshot();
        let mut marks = 0;
        let mut previous = false;
        for pixels in snapshot.pixels.chunks_exact(snapshot.width as usize) {
            let marked = pixels.iter().any(|pixel| pixel & 0x00ff_ffff == rgb);
            marks += usize::from(marked && !previous);
            previous = marked;
        }
        assert_eq!(marks, 2);
        assert_eq!(pane.editor.text(), input);
    }

    #[test]
    fn native_source_canvas_detects_unlabelled_fences_after_an_edit() {
        use super::{Mode, RowMode};

        let mut pane = Pane {
            editor: SourceEditor::new("```\ndef run():\n    return 42\n```\n"),
            focus: true,
        };
        pane.editor.set_language("noteboard");
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        context.frame(&mut target, &mut pane);
        assert!(matches!(pane.editor.syntax.row(1), RowMode::Lex(Mode::Python)));

        pane.editor.select_range(4.."```\ndef run():\n    return 42".len());
        context.input.text.push_str("const result = 42;");
        context.frame(&mut target, &mut pane);
        assert!(matches!(pane.editor.syntax.row(1), RowMode::Lex(Mode::JavaScript)));
        assert_eq!(pane.editor.text(), "```\nconst result = 42;\n```\n");
    }

    #[test]
    fn long_line_reading_installs_syntax_rows_and_exits_on_edit() {
        use std::time::{Duration, Instant};

        let before = format!("const first = {};const second = 2;", "1000000000+".repeat(38) + "1");
        let mut pane = Pane { editor: SourceEditor::new(&before), focus: true };
        pane.editor.set_language("javascript");
        pane.editor.set_soft_wrap(false);
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.display.len(), 1);
        pane.editor.toggle_reading(cpui::Waker::new(|| {}));

        let deadline = Instant::now() + Duration::from_secs(5);
        while !pane.editor.reading.structured() {
            assert!(Instant::now() < deadline);
            context.frame(&mut target, &mut pane);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert!(pane.editor.display.len() > 2);
        assert_eq!(pane.editor.reading.breaks(0)[0].byte, before.find("const second").unwrap());
        assert_eq!(pane.editor.text(), before);
        context.input.text.push('x');
        context.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.reading_status(), Some(false));
        assert_eq!(pane.editor.display.len(), 1);
        assert_eq!(pane.editor.text(), format!("x{before}"));
    }

    #[test]
    fn native_line_commands_keep_crlf_lf_and_the_unterminated_final_line() {
        let original = "甲\r\nsecond\n末尾";
        let mut pane = Pane { editor: SourceEditor::new(original), focus: true };
        let start = "甲\r\n".len();
        pane.editor.select_range(start..start + "second".len());
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Down);
        ctx.input.shortcuts.push(Shortcut::new(Key::Down).alt());
        ctx.frame(&mut target, &mut pane);
        let moved = "甲\r\n末尾\nsecond";
        assert_eq!(pane.editor.text(), moved);
        assert_eq!(pane.editor.selection(), moved.find("second").unwrap()..moved.len());
        ctx.input.keys.push(Key::Down);
        ctx.input.shortcuts.push(Shortcut::new(Key::Down).alt().shift());
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), format!("{moved}{}second", pane.editor.line_ending().separator()));
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), moved);
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), original);
        assert_eq!(pane.editor.selection(), start..start + "second".len());
    }

    #[test]
    fn multiple_native_carets_commit_ime_and_undo_as_one_edit() {
        let original = "甲😀\r\n乙🎈\n丙";
        let mut pane = Pane { editor: SourceEditor::new(original), focus: true };
        let at = "甲".len();
        pane.editor.select_range(at..at);
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        ctx.frame(&mut target, &mut pane);
        ctx.input.shortcuts.push(Shortcut::command(Key::Down).alt());
        ctx.input.keys.push(Key::Down);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.buffer.extra_selections().len(), 1);
        ctx.input.preedit = "zhong".into();
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), original);
        ctx.input.preedit.clear();
        ctx.input.text.push_str("中");
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "甲中😀\r\n乙中🎈\n丙");
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), original);
        assert_eq!(pane.editor.buffer.extra_selections().len(), 1);
        assert!(!pane.editor.undo());
    }

    #[test]
    fn source_display_settings_update_geometry_and_inherit_indentation() {
        let mut settings = noteboard_settings::Settings::default();
        settings.typography.mono_font_size = 18;
        settings.typography.mono_line_height = 1.75;
        settings.editor.show_line_numbers = false;
        settings.editor.show_line_endings = true;
        settings.editor.show_whitespace = true;
        settings.editor.tab_size = 4;
        let presentation = super::Presentation::new(&settings);
        let mut pane = Pane { editor: SourceEditor::new("x\r\n"), focus: true };
        pane.editor.configure(presentation);
        let area = super::Area::new((540.0, 300.0), 2, 8.0, 2, presentation);
        assert_eq!(area.row_height, 32.0);
        assert_eq!(area.gutter, super::FOLD_WIDTH);
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "    x\r\n");

        pane.editor.set_indentation(Indentation { width: 2, spaces: false });
        pane.editor.configure(presentation);
        assert_eq!(pane.editor.indentation(), Indentation { width: 2, spaces: false });
    }

    #[test]
    fn source_shortcuts_fold_comment_and_replay_the_selection() {
        let original = "function f() {\n  call(foo);\n}\nsecond();";
        let mut pane = Pane { editor: SourceEditor::new(original), focus: true };
        pane.editor.set_language("javascript");
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        ctx.frame(&mut target, &mut pane);
        let mut press = |shortcut, pane: &mut Pane| {
            ctx.input.shortcuts.push(shortcut);
            ctx.frame(&mut target, pane);
        };
        press(Shortcut::command('[').alt(), &mut pane);
        assert!(pane.editor.display.folded(0));
        press(Shortcut::command(']').alt(), &mut pane);
        assert!(!pane.editor.display.folded(0));
        let start = original.find("foo").unwrap();
        pane.editor.select_range(start..start);
        press(Shortcut::command('i'), &mut pane);
        assert_eq!(pane.editor.selection(), start..start + 3);
        press(Shortcut::command('i'), &mut pane);
        assert_eq!(pane.editor.selection(), start - 1..start + 4);
        press(Shortcut::command('u'), &mut pane);
        assert_eq!(pane.editor.selection(), start..start + 3);
        press(Shortcut::new('u').alt(), &mut pane);
        assert_eq!(pane.editor.selection(), start - 1..start + 4);
        press(Shortcut::command('/'), &mut pane);
        assert_eq!(pane.editor.text(), original.replace("  call", "  // call"));
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), original);
    }

    #[test]
    fn source_caret_tracks_focus_selection_and_ime_at_fractional_scale() {
        let mut ctx = Context::new(Theme::light());
        let scale = 1.25;
        let mut target = Offscreen::new(540.0, 300.0, scale).unwrap();
        let mut pane = Pane { editor: SourceEditor::new("abc"), focus: true };
        pane.editor.select_range(3..3);
        let sample = |target: &Offscreen, rect: cpui::Rect| {
            let image = target.snapshot();
            let x = ((rect.x + 0.5 * rect.w) * scale) as usize;
            let y = ((rect.y + 0.5 * rect.h) * scale) as usize;
            image.pixels[y * image.width as usize + x]
        };
        ctx.frame(&mut target, &mut pane);
        let focused = ctx.frame(&mut target, &mut pane);
        let rect = focused.ime_area.unwrap();
        assert!(focused.wake.is_some());
        for edge in [rect.x, rect.y, rect.w, rect.h] {
            assert!((edge * scale - (edge * scale).round()).abs() < 0.001);
        }
        let ink = sample(&target, rect);
        ctx.set_window_focused(false);
        ctx.frame(&mut target, &mut pane);
        assert_ne!(sample(&target, rect), ink);
        ctx.set_window_focused(true);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(sample(&target, rect), ink);

        pane.editor.select_range(0..3);
        let selected = ctx.frame(&mut target, &mut pane);
        assert_eq!(selected.ime_area, Some(rect));
        assert_ne!(sample(&target, rect), ink);
        ctx.input.preedit = "中文".into();
        ctx.input.preedit_cursor = Some((0, "中".len()));
        let converting = ctx.frame(&mut target, &mut pane).ime_area.unwrap();
        assert_eq!(sample(&target, converting), ink);
        ctx.input.preedit_cursor = Some((0, 0));
        let start = ctx.frame(&mut target, &mut pane).ime_area.unwrap();
        assert!(start.x < converting.x);
        assert_eq!(pane.editor.text(), "abc");
    }

    #[test]
    fn focused_canvas_composes_and_commits_text_once() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let mut pane = Pane {
            editor: SourceEditor::new("开头\r\n"),
            focus: true,
        };
        let at = pane.editor.text().len();
        pane.editor.select_range(at..at);
        assert!(ctx.frame(&mut target, &mut pane).ime);
        let start_revision = pane.editor.revision();

        ctx.input.preedit = "zhong".into();
        ctx.input.preedit_cursor = Some((2, 2));
        assert!(ctx.frame(&mut target, &mut pane).ime_area.is_some());
        assert_eq!(pane.editor.revision(), start_revision);

        ctx.input.preedit.clear();
        ctx.input.keys.push(Key::Enter);
        ctx.input.text.push_str("中文");
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "开头\r\n中文");
        assert_eq!(pane.editor.revision(), start_revision + 1);
    }

    #[test]
    fn search_reveals_and_copies_a_selection_at_the_end_of_a_long_document() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let text = format!(
            "{}{}\r\n{}目标条目",
            "- 项目\r\n".repeat(99_989),
            "长行 ".repeat(400),
            "- 项目\r\n".repeat(10),
        );
        let mut pane = Pane {
            editor: SourceEditor::new(&text),
            focus: true,
        };
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.find("目标条目", false));
        let output = ctx.frame(&mut target, &mut pane);
        assert!(output.ime_area.is_some());
        assert_eq!(pane.editor.position(), (100_001, 5));
        assert!(pane.editor.view.top > 2_000_000.0);
        let row = pane.editor.display.first(100_000);
        let bottom = f64::from(super::TOP_PAD) + (row + 1) as f64 * f64::from(super::ROW_HEIGHT);
        assert!(bottom - pane.editor.view.top <= 300.0);

        ctx.input.keys.push(Key::Copy);
        let output = ctx.frame(&mut target, &mut pane);
        assert_eq!(output.clipboard.as_deref(), Some("目标条目"));

        ctx.input.keys.push(Key::Left);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.position(), (100_001, 1));
        ctx.input.keys.push(Key::Backspace);
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.text().ends_with("- 项目目标条目"));
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), text);
    }

    #[test]
    fn first_source_line_survives_a_short_initial_canvas_and_a_return_from_the_end() {
        struct Resizing(SourceEditor, f32);
        impl App for Resizing {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.show(ui, ThemeName::ChenGuang.palette(), 540.0, self.1, false);
            }
        }
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let mut pane = Resizing(SourceEditor::new(&"正文\n".repeat(100)), 17.0);
        pane.0.set_language("noteboard");
        pane.0.select_range(0..0);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.0.view.top, 0.0);
        pane.1 = 300.0;
        ctx.frame(&mut target, &mut pane);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.0.view.top, 0.0);
        let end = pane.0.buffer.len();
        pane.0.select_range(end..end);
        ctx.frame(&mut target, &mut pane);
        assert!(pane.0.view.top > 0.0);
        pane.0.select_range(0..0);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.0.view.top, 0.0);
    }

    #[test]
    fn physical_number_selects_a_name_but_parameter_and_committed_digits_stay_literal() {
        for (source, caret, digit, physical, expected) in [
            (r"前 \blur{} 后", r"前 \b".len(), '1', true, r"前 \b{} 后"),
            ("::: table layout=grid head-rows=", "::: table layout=grid head-rows=".len(), '2', true,
                "::: table layout=grid head-rows=2"),
            (r"\b", 2, '1', false, r"\b1"),
            ("普通文字", "普通文字".len(), '1', true, "普通文字1"),
        ] {
            let mut ctx = Context::new(Theme::light());
            let mut target = Offscreen::new(560., 360., 1.5).unwrap();
            let mut pane = Pane { editor: SourceEditor::new(source), focus: true };
            pane.editor.set_language("markdown");
            pane.editor.select_range(caret..caret);
            for _ in 0..4 {
                ctx.frame(&mut target, &mut pane);
            }
            if physical {
                ctx.input.push_shortcut(Shortcut::new(digit));
            }
            ctx.input.text.push(digit);
            ctx.frame(&mut target, &mut pane);
            assert_eq!(pane.editor.text(), expected);
        }
    }

    #[test]
    fn syntax_menu_scrolls_under_the_pointer_and_keeps_keyboard_selection() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(560., 360., 1.5).unwrap();
        let mut pane = Pane {
            editor: SourceEditor::new(&format!(":::\n\n{}", "正文\n".repeat(100))),
            focus: true,
        };
        pane.editor.set_language("markdown");
        pane.editor.select_range(3..3);
        for _ in 0..4 {
            ctx.frame(&mut target, &mut pane);
        }
        let menu = pane.editor.suggestion_rect.unwrap();
        let top = pane.editor.view.top;
        ctx.input.pointer = Some((menu.x + 20., menu.y + 10.));
        for _ in 0..3 {
            ctx.input.scroll = 20.;
            ctx.frame(&mut target, &mut pane);
        }
        let completion = pane.editor.completion.as_ref().unwrap();
        assert_eq!(completion.first_visible(), 2);
        assert_eq!(completion.choices[completion.selected].label, "table");
        assert_eq!(pane.editor.view.top, top);

        ctx.input.pointer = Some((500., 260.));
        ctx.input.scroll = 8.;
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.view.top > top);
        ctx.input.keys.push(Key::Down);
        ctx.frame(&mut target, &mut pane);
        ctx.input.push_shortcut(Shortcut::new('2'));
        ctx.input.text.push('2');
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.text().starts_with("::: fold "));
    }

    #[test]
    fn nb_authoring_chains_parameter_values_and_returns_to_the_actual_reference() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 360.0, 1.0).unwrap();
        let mut pane = Pane { editor: SourceEditor::new(""), focus: true };
        pane.editor.set_language("text");
        ctx.frame(&mut target, &mut pane);
        ctx.input.text.push_str("::: pic al");
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.completion.is_none());
        pane.editor.set_language("markdown");
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.completion.is_some());
        pane.editor.set_language("nb");
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "::: pic align=");
        let menu = pane.editor.suggestion_rect.unwrap();
        ctx.input.pointer = Some((menu.x + 15., menu.y + 10.));
        assert_eq!(ctx.frame(&mut target, &mut pane).cursor, cpui::CursorIcon::Pointer);
        ctx.input.pointer = None;
        ctx.input.text.push('r');
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "::: pic align=right");
        let text = "::: annotation term\n解释\n:::\n\n\\note[ref=term]{甲}\n\n表格\n\n::: explain ref=term\n:::";
        pane.editor.replace(0..pane.editor.text().len(), text);
        let from = text.rfind("term").unwrap()+1;
        pane.editor.select_range(from..from);
        ctx.frame(&mut target, &mut pane);
        for (key, at) in [(Key::F12, text.find("term").unwrap()), (Key::F12, from)] {
            ctx.input.push_shortcut(Shortcut::new(key));
            ctx.frame(&mut target, &mut pane);
            assert_eq!(pane.editor.caret(), at);
        }
        let start = text.find('甲').unwrap();
        pane.editor.select_range(start..start);
        ctx.input.push_shortcut(Shortcut::new(Key::F12));
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.caret(), text.find("term").unwrap());
        ctx.input.push_shortcut(Shortcut::new(Key::Left).alt());
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.caret(), start);
        assert_eq!(pane.editor.text(), text);
    }

    #[test]
    fn tab_indents_or_completes_and_escape_tab_moves_focus() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 360.0, 1.0).unwrap();
        let mut pane = Pane {
            editor: SourceEditor::new(""),
            focus: true,
        };
        pane.editor.set_language("noteboard");
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Tab);
        let result = ctx.frame(&mut target, &mut pane);
        assert!(result.ime);
        assert_eq!(pane.editor.text(), "  ");
        ctx.input.shift = true;
        ctx.input.keys.push(Key::Tab);
        assert!(ctx.frame(&mut target, &mut pane).ime);
        assert_eq!(pane.editor.text(), "");
        ctx.input.shift = false;
        ctx.input.text.push_str("::: fo");
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.suggestion_rect.is_some());
        ctx.input.keys.push(Key::Tab);
        assert!(ctx.frame(&mut target, &mut pane).ime);
        assert_eq!(pane.editor.text(), "::: fold \"详情\"\n内容\n:::");
        assert_eq!(pane.editor.buffer.selected_text(), "内容");
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Tab);
        assert!(!ctx.frame(&mut target, &mut pane).ime);
    }

    #[test]
    fn keyboard_pairs_nest_and_paste_keeps_its_own_undo_step() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let mut pane = Pane {
            editor: SourceEditor::new(""),
            focus: true,
        };
        ctx.frame(&mut target, &mut pane);
        for c in ['(', '['] {
            ctx.input.text.push(c);
            ctx.frame(&mut target, &mut pane);
        }
        assert_eq!(pane.editor.text(), "([])");
        ctx.input.keys.push(Key::Backspace);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "()");

        ctx.input.text.push_str("中文");
        ctx.frame(&mut target, &mut pane);
        let revision = pane.editor.revision();
        ctx.input.text.push(')');
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "(中文)");
        assert_eq!(pane.editor.revision(), revision);
        assert_eq!(pane.editor.caret(), "(中文)".len());

        ctx.input.text.push('甲');
        ctx.frame(&mut target, &mut pane);
        ctx.input.shortcuts.push(Shortcut::command('v'));
        ctx.input.text.push('[');
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.text(), "(中文)甲[");
        assert!(pane.editor.undo());
        assert_eq!(pane.editor.text(), "(中文)甲");
    }

    #[test]
    fn replacing_an_answer_keeps_its_blur_marks_and_undo_restores_the_source() {
        let before = "一、\\blur{Fox}\r\n二、\\blur{\\b{fox}}";
        let mut editor = SourceEditor::new(before);
        assert!(editor.find("fox", false));
        assert_eq!(editor.buffer.selected_text(), "Fox");
        assert_eq!(editor.replace_all("fox", "狐狸"), 2);
        assert_eq!(editor.text(), "一、\\blur{狐狸}\r\n二、\\blur{\\b{狐狸}}");
        assert!(editor.undo());
        assert_eq!(editor.text(), before);
    }

    #[test]
    fn changing_line_ending_keeps_unicode_selection_and_history() {
        let before = "首行\r\n乙丙\n末行";
        let mut editor = SourceEditor::new(before);
        let anchor = before.find("末").unwrap();
        let head = before.find("丙").unwrap();
        editor.buffer.select(anchor, head);
        assert!(editor.convert_line_ending(LineEnding::Lf));
        assert_eq!(editor.text(), "首行\n乙丙\n末行");
        assert_eq!(editor.buffer.selected_text(), "丙\n");
        assert_eq!(editor.caret(), head - 1);
        assert_eq!(editor.output_line_ending(), Some(LineEnding::Lf));
        assert!(!editor.is_saved());
        assert!(editor.undo());
        assert!(editor.is_saved());
        assert_eq!(editor.text(), before);
        assert_eq!(editor.line_ending(), LineEnding::Crlf);
        assert_eq!(editor.output_line_ending(), None);
        assert_eq!(editor.caret(), head);
        assert!(editor.redo());
        assert_eq!(editor.line_ending(), LineEnding::Lf);
    }

    #[test]
    fn converts_indentation_and_preserves_multiline_string_bytes() {
        let before = "const value = `\n    kept\n`;\n    run(value);\n";
        let mut editor = SourceEditor::new(before);
        editor.set_language("javascript");
        editor.set_indentation(Indentation {
            width: 4,
            spaces: true,
        });
        let start = before.find("run").unwrap();
        editor.select_range(start..start + 3);
        assert_eq!(
            editor.detect_indentation(),
            Ok(Some(Indentation {
                width: 4,
                spaces: true
            }))
        );
        assert_eq!(editor.convert_indentation(false), Ok(true));
        assert_eq!(
            editor.text(),
            "const value = `\n    kept\n`;\n\trun(value);\n"
        );
        assert_eq!(editor.buffer.selected_text(), "run");
        assert!(editor.undo());
        assert_eq!(editor.text(), before);
        assert_eq!(editor.selection(), start..start + 3);
    }

    #[test]
    fn arrows_navigate_wrapped_rows_and_folding_preserves_bytes() {
        let mut ctx = Context::new(Theme::light());
        let mut target = Offscreen::new(540.0, 300.0, 1.0).unwrap();
        let text = format!("# 第一节 {}\n内容\n# 后续\n结尾", "长内容 ".repeat(120));
        let mut pane = Pane {
            editor: SourceEditor::new(&text),
            focus: true,
        };
        ctx.frame(&mut target, &mut pane);
        ctx.input.keys.push(Key::Down);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.position().0, 1);
        assert!(pane.editor.caret() > 20);
        ctx.input.keys.push(Key::Up);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.position(), (1, 1));
        pane.editor.set_soft_wrap(false);
        ctx.frame(&mut target, &mut pane);
        ctx.input.shortcuts.push(Shortcut::command('[').shift());
        ctx.frame(&mut target, &mut pane);
        assert!(pane.editor.display.folded(0));
        assert_eq!(pane.editor.display.len(), 3);
        ctx.input.keys.push(Key::Down);
        ctx.frame(&mut target, &mut pane);
        assert_eq!(pane.editor.position(), (3, 1));
        assert!(pane.editor.find("内容\n#", false));
        ctx.frame(&mut target, &mut pane);
        assert!(!pane.editor.display.folded(0));
        assert_eq!(pane.editor.text(), text);
        assert!(pane.editor.is_saved());
    }
}
