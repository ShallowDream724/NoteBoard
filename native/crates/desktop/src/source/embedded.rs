//! The rich editor owns the text, caret and history. Share the source editor's
//! language colors and structural matching without mounting another document.
use super::{
    Buffer, Mode, RowMode, Syntax,
    line::tone_color,
    structure,
    syntax::{self, Tone},
};
use crate::Palette;
use cpui::Color;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Decorations {
    text: String,
    language: &'static str,
    theme: (bool, bool),
    selection: Option<Range<usize>>,
    matching: Option<Box<Buffer>>,
    comments: Vec<Range<usize>>,
    pub(crate) foreground: Vec<(Range<usize>, Color)>,
    pub(crate) background: Vec<(Range<usize>, Color)>,
}

impl Decorations {
    pub(crate) fn update(
        &mut self,
        language: &'static str,
        text: &str,
        selection: Option<Range<usize>>,
        palette: Palette,
    ) {
        let theme = (palette.dark, palette.amber);
        if self.text != text || self.language != language || self.theme != theme {
            self.language = language;
            self.theme = theme;
            self.text.clear();
            self.text.push_str(text);
            self.selection = None;
            self.matching = None;
            self.comments.clear();
            self.foreground.clear();
            self.background.clear();
            let latex = language == "latex";
            let mode = if latex {
                Mode::Plain
            } else {
                Mode::from_label(language)
            };
            let mut offset = 0;
            for line in text.split_inclusive('\n') {
                let row = line.trim_end_matches(['\r', '\n']);
                let spans = if latex {
                    math_tokens(row)
                } else {
                    syntax::highlights(RowMode::Lex(mode), row)
                };
                for (r, tone) in spans {
                    let span = offset + r.start..offset + r.end;
                    if tone == Tone::Comment {
                        self.comments.push(span.clone());
                    }
                    self.foreground.push((span, tone_color(tone, palette)));
                }
                offset += line.len();
            }
        }
        if self.selection == selection {
            return;
        }
        self.selection.clone_from(&selection);
        self.background.clear();
        let Some(range) = selection.filter(|r| r.len() <= 1 && text.get(r.clone()).is_some())
        else {
            return;
        };
        if !text.as_bytes()[range.start.saturating_sub(1)..(range.start + 1).min(text.len())]
            .iter()
            .any(|b| b"{}[]()".contains(b))
        {
            return;
        }
        let matching = self.matching.get_or_insert_with(|| {
            // Comments may contain arbitrary unmatched delimiters. Preserve byte offsets.
            if self.comments.is_empty() {
                Box::new(Buffer::new(text))
            } else {
                let mut code = text.to_owned();
                for span in &self.comments {
                    code.replace_range(span.clone(), &" ".repeat(span.len()));
                }
                Box::new(Buffer::new(&code))
            }
        });
        matching.select(range.start, range.end);
        let mut syntax = Syntax::new();
        syntax.set_language("plain");
        if let Some(pair) = structure::match_at(matching, &syntax) {
            let color = if pair.partner.is_some() {
                palette.accent
            } else {
                palette.save_error
            }
            .alpha(if palette.dark { 0.34 } else { 0.22 });
            self.background.push((pair.token, color));
            if let Some(other) = pair.partner {
                self.background.push((other, color));
            }
        }
    }
}

// Embedded math is already inside its delimiters. A document grammar would
// interpret bare formulas as prose and miss scripts, numbers and operators.
fn math_tokens(row: &str) -> Vec<(Range<usize>, Tone)> {
    let mut spans = Vec::new();
    let mut chars = row.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let tone = match ch {
            '\\' => {
                if chars.next_if(|(_, c)| c.is_ascii_alphabetic()).is_some() {
                    while chars.next_if(|(_, c)| c.is_ascii_alphabetic()).is_some() {}
                } else {
                    chars.next();
                }
                Tone::Keyword
            }
            '%' => {
                spans.push((start..row.len(), Tone::Comment));
                break;
            }
            '0'..='9' => {
                while chars
                    .next_if(|(_, c)| c.is_ascii_digit() || *c == '.')
                    .is_some()
                {}
                Tone::Number
            }
            '^' | '_' | '&' | '=' | '+' | '-' | '*' | '/' | '<' | '>' => Tone::Builtin,
            '(' | ')' | '[' | ']' | '{' | '}' => Tone::Marker,
            _ => continue,
        };
        let end = chars.peek().map_or(row.len(), |(i, _)| *i);
        spans.push((start..end, tone));
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::ThemeName;

    #[test]
    fn math_marks_follow_the_caret_across_lines_and_skip_comments_and_escapes() {
        let mut marks = Decorations::default();
        let text = "\\frac{中^{2} % }\n+\\{x\\}}{a}";
        let palette = ThemeName::ChenGuang.palette();
        let open = text.find('{').unwrap();
        let close = text.find("}{a}").unwrap();
        marks.update("latex", text, Some(open..open), palette);
        assert_eq!(marks.foreground[0], (0..5, palette.syntax_keyword));
        assert_eq!(marks.background[0].0, open..open + 1);
        assert_eq!(marks.background[1].0, close..close + 1);
        let escaped = text.find("\\{").unwrap() + 1;
        marks.update("latex", text, Some(escaped..escaped), palette);
        assert!(marks.background.is_empty());
        marks.update("latex", text, Some(text.len()..text.len()), palette);
        assert_eq!(marks.background[1].0, close + 1..close + 2);
        marks.update("latex", text, None, palette);
        assert!(marks.background.is_empty());
        marks.update("latex", "{x", Some(0..0), palette);
        assert_eq!(marks.background.len(), 1);
    }

    #[test]
    fn mermaid_source_recolors_on_theme_change_and_keeps_utf8_offsets() {
        let mut marks = Decorations::default();
        let text = "flowchart LR\n  A[收集] --> B[分享]";
        for theme in [ThemeName::ChenGuang, ThemeName::MoYe, ThemeName::HuPo] {
            let palette = theme.palette();
            marks.update("mermaid", text, Some(text.len()..text.len()), palette);
            assert!(!marks.foreground.is_empty());
            assert!(
                marks
                    .foreground
                    .iter()
                    .all(|(r, _)| text.get(r.clone()).is_some())
            );
            assert_eq!(marks.background.len(), 2);
            assert_eq!(marks.background[1].0.start, text.rfind('[').unwrap());
        }
    }
}
