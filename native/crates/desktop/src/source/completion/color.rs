use super::{Buffer, CATALOG, Cow, Syntax, arguments, in_inline_literal};
use crate::rich::{
    color_hex, parse_color,
    toolbar::{FILLS, INKS},
};
use cpui::{Align, Color, Place, Rect, Side, Ui};
use std::ops::Range;

/// The editor owns the range and history. The picker only owns a draft while open.
pub(crate) struct ColorHint {
    pub range: Range<usize>,
    color: Color,
    background: bool,
    suffix: &'static str,
    button: Rect,
    pub open: bool,
}

impl ColorHint {
    pub(crate) fn at(text: &str, cursor: usize, paragraph: bool) -> Option<Self> {
        let before = text.get(..cursor)?;
        let (start, end, field, suffix) = if let Some((lead, tail)) = before.rsplit_once('\\')
            && let Some((name @ ("bg" | "color"), _)) = tail.split_once('[')
        {
            if lead.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0
                || in_inline_literal(lead)
            {
                return None;
            }
            let open = lead.len() + 1 + name.len() + 1;
            let args = &text[open..];
            let end = open + args.find([']', '\n', '\r']).unwrap_or(args.len());
            // Only carry the delimiters up to the insertion point. A body, even
            // an unfinished one, is never part of the edit.
            let suffix = match text.get(end..cursor) {
                None | Some("") => "",
                Some("]") => "]",
                Some("]{") => "]{",
                _ => return None,
            };
            let start = text[open..end]
                .strip_prefix(name)
                .and_then(|s| s.strip_prefix('='))
                .map_or(open, |s| end - s.len());
            (start, end, name, suffix)
        } else {
            if !paragraph {
                return None;
            }
            let line = text.trim_start_matches(' ');
            let header = line
                .strip_prefix(":::")
                .map(|s| s.trim_start_matches(':'))
                .or_else(|| line.strip_prefix("：：："))?
                .trim_start();
            let (name, args) = header.split_once(char::is_whitespace)?;
            let mut offset = text.len() - args.len();
            let token = arguments::tokens(args).find(|token| {
                let end = offset + token.len();
                if (offset..=end).contains(&cursor) {
                    true
                } else {
                    offset = end + text[end..].chars().next().map_or(0, char::len_utf8);
                    false
                }
            })?;
            let (field, value) = token
                .split_once('=')
                .or_else(|| (name == "bg").then_some(("bg", token)))?;
            if !matches!(field, "bg" | "border" | "color")
                || !CATALOG
                    .block
                    .iter()
                    .any(|cmd| cmd.name == name && cmd.fields.iter().any(|f| f == field))
            {
                return None;
            }
            let end = offset + token.len();
            (end - value.len(), end, field, "")
        };
        if cursor < start || end - start > 64 {
            return None;
        }
        let normalized = noteboard_document::normalize_color(&text[start..end])?;
        Some(Self {
            range: start..end + suffix.len(),
            color: parse_color(&normalized)?,
            background: field == "bg",
            suffix,
            button: Rect::default(),
            open: false,
        })
    }

    pub(in crate::source) fn source(buffer: &Buffer, syntax: &Syntax) -> Option<Self> {
        if syntax.notes.is_none() || buffer.has_extra_selections() {
            return None;
        }
        let selected = buffer.selection().range();
        let line = buffer.line(selected.start);
        let start = buffer.line_start(line);
        let end = buffer.line_end(line);
        if selected.end > end
            || selected.start - start > 4096
            || end - start > 16384
            || !syntax.prose(line)
        {
            return None;
        }
        let text = Cow::from(buffer.rope().byte_slice(start..end));
        if text.starts_with("    ") || text.starts_with('\t') {
            return None;
        }
        let mut hint = Self::at(&text, selected.start - start, true)?;
        hint.range = start + hint.range.start..start + hint.range.end;
        if !selected.is_empty() && selected != hint.range && hint.suffix != "]{" {
            return None;
        }
        Some(hint)
    }

    pub(crate) fn engaged(&self, pointer: Option<(f32, f32)>) -> bool {
        self.open || pointer.is_some_and(|(x, y)| self.button.contains(x, y))
    }

    /// Returns a replacement and whether keyboard focus should return to the editor.
    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, caret: Rect) -> (Option<String>, bool) {
        let mut color = self.color;
        let anchor = Rect::new(caret.x + 18., caret.y, 1., caret.h);
        let response = ui.key(("declaration-color", self.range.start), |ui| {
            ui.overlay(Place::Anchored {
                anchor,
                side: Side::Top,
                align: Align::Start,
            })
            .children(|ui| {
                let presets: [_; INKS.len()] = std::array::from_fn(|i| {
                    Color::hex(if self.background {
                        FILLS[i].0
                    } else {
                        INKS[i].0
                    })
                });
                ui.color_picker(&mut color)
                    .alpha()
                    .swatch_only()
                    .presets(&presets)
                    .confirm("应用颜色")
                    .response()
            })
        });
        let was_open = self.open;
        self.button = response.rect();
        self.open = ui.popup_open(&response);
        let refocus = was_open && !self.open && (!ui.input().pressed || response.clicked());
        let replacement = response.changed().then(|| {
            let mut value = color_hex(color);
            value.push_str(self.suffix);
            value
        });
        (replacement, refocus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_edit_respects_command_boundaries_and_keeps_the_body_intact() {
        for (line, original) in [
            ("前\\bg[#abc]{|正文}后", "#abc]{"),
            ("\\color[re|d]{A}", "red"),
            ("\\bg[bg=#012345|67]{有{嵌套}}", "#01234567"),
            ("::: note title=\"前 言\" bg=#abcdef border=#fc|0", "#fc0"),
            ("：：： bg #aabbcc|", "#aabbcc"),
        ] {
            let cursor = line.find('|').unwrap();
            let text = line.replace('|', "");
            let hint = ColorHint::at(&text, cursor, true).unwrap();
            assert_eq!(&text[hint.range], original);
        }
        for line in [
            "\\bg[#ccdd00]{已填写",
            "\\bg[#ffeedd]{}",
            "\\\\bg[#ccdd00",
            "`\\color[#112233",
            "普通文字 #ff0000",
            "::: note title=\" bg=#111111",
            "::: pic bg=#ff0000",
            "\\bg[#112233正文",
            "\\bg[#xyz",
        ] {
            assert!(ColorHint::at(line, line.len(), true).is_none(), "{line}");
        }
    }
}
