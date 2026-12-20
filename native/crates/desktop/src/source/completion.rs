use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use serde::Deserialize;

use super::buffer::Buffer;
use super::structure::{directive_partner, in_inline_literal};
use super::syntax::Syntax;

mod arguments;
mod color;
pub(crate) use color::ColorHint;
mod icons;
pub(crate) use icons::Icon;

#[derive(Deserialize)]
struct Command {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    fields: Vec<String>,
    #[serde(default, rename = "desktopFields")]
    desktop_fields: Vec<String>,
    description: String,
    example: String,
    #[serde(default)]
    internal: bool,
}

#[derive(Deserialize)]
struct Catalog {
    inline: Vec<Command>,
    block: Vec<Command>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    let mut catalog: Catalog = serde_json::from_str(include_str!(
        "../../../../../src/features/declarative/commands.json"
    ))
    .expect("valid authoring command catalog");
    for command in catalog.block.iter_mut().chain(&mut catalog.inline) {
        command.fields.append(&mut command.desktop_fields);
    }
    catalog
});

pub(super) struct Choice {
    pub label: String,
    pub detail: &'static str,
    pub text: String,
    pub icon: Icon,
    pub select: Range<usize>,
}

pub(super) struct Suggestions {
    pub replace: Range<usize>,
    pub choices: Vec<Choice>,
    pub selected: usize,
    pub(super) numbered: bool,
    scroll: f32,
    block: Option<(usize, usize)>,
}

enum Scope {
    Block { width: usize, needs_space: bool },
    Alert,
    Inline,
}

pub(crate) fn completion_slot(text: &str, shortcut: Option<cpui::Shortcut>) -> Option<usize> {
    let [digit @ b'1'..=b'6'] = text.as_bytes() else {
        return None;
    };
    (shortcut == Some(cpui::Shortcut::new(char::from(*digit))))
        .then_some(usize::from(*digit - b'1'))
}

pub(crate) fn paint_completion_number(
    painter: &mut cpui::Painter<'_>,
    x: f32,
    y: f32,
    slot: usize,
    palette: crate::palette::Palette,
) {
    const NUMBERS: [&str; 6] = ["1", "2", "3", "4", "5", "6"];
    painter.rounded(cpui::Rect::new(x, y, 16., 16.), 4., palette.hover);
    painter.text(cpui::Font::mono(10.), (x + 5., y + 2.), NUMBERS[slot], palette.muted);
}

impl Suggestions {
    pub fn suggest(buffer: &Buffer, syntax: &Syntax) -> Option<Self> {
        if !buffer.selection().range().is_empty() || buffer.has_extra_selections() {
            return None;
        }
        let caret = buffer.caret();
        let line = buffer.line(caret);
        let start = buffer.line_start(line);
        if caret - start > 4096 || buffer.line_end(line) - start > 16384 || !syntax.prose(line) {
            return None;
        }
        let before = Cow::from(buffer.rope().byte_slice(start..caret));
        if in_inline_literal(&before) || before.starts_with("    ") || before.starts_with('\t') {
            return None;
        }
        let trimmed = before.trim_start_matches(' ');
        let indent = &before[..before.len() - trimmed.len()];
        let width = trimmed.bytes().take_while(|&byte| byte == b':').count();
        let (from, scope, mut choices): (usize, Scope, Vec<Choice>) = if let Some(notes) =
            &syntax.notes
            && indent.len() <= 3
            && width >= 3
        {
            let header = &trimmed[width..];
            let typed = header.trim_start_matches([' ', '\t']);
            let needs_space = header.len() == typed.len();
            let fields = typed.bytes().any(|b| b.is_ascii_whitespace());
            if fields {
                let (name, args) = typed.split_once(char::is_whitespace)?;
                let cmd = CATALOG.block.iter().find(|cmd| {
                    available(cmd, notes.parent(line))
                        && (cmd.name == name || cmd.aliases.iter().any(|a| a == name))
                })?;
                return arguments::suggest(buffer, notes, cmd, args, false);
            } else if typed.bytes().all(|b| b.is_ascii_alphabetic()) {
                let needle = typed.to_ascii_lowercase();
                let choices = CATALOG
                    .block
                    .iter()
                    .filter(|cmd| {
                        available(cmd, notes.parent(line))
                            && (cmd.name.starts_with(&needle)
                                || cmd.aliases.iter().any(|a| a.starts_with(&needle)))
                    })
                    .map(|cmd| {
                        let template = cmd.example.strip_prefix("::: ").unwrap_or(&cmd.example);
                        let mut text = String::new();
                        if needs_space {
                            text.push(' ');
                        }
                        for (row, content) in template.split('\n').enumerate() {
                            if row > 0 {
                                text.push('\n');
                                text.push_str(indent);
                            }
                            if content == ":::" {
                                text.extend(std::iter::repeat_n(':', width));
                            } else {
                                text.push_str(content);
                            }
                        }
                        let select = template_selection(&text, indent.len());
                        Choice {
                            label: cmd.name.clone(),
                            detail: match cmd.name.as_str() {
                                "left" => "左对齐 · l",
                                "center" => "居中 · m",
                                "right" => "右对齐 · r",
                                _ => &cmd.description,
                            },
                            text,
                            icon: Icon::command(&cmd.name, false),
                            select,
                        }
                    })
                    .collect();
                (
                    caret - typed.len(),
                    Scope::Block { width, needs_space },
                    choices,
                )
            } else {
                return None;
            }
        } else if let Some(alert) = trimmed
            .strip_prefix('>')
            .map(str::trim_start)
            .unwrap_or(trimmed)
            .strip_prefix("[!")
        {
            if !alert.bytes().all(|b| b.is_ascii_alphabetic()) {
                return None;
            }
            let needle = alert.to_ascii_lowercase();
            let options = ["note", "tip", "important", "warning", "caution"]
                .into_iter()
                .filter(|name| name.starts_with(&needle))
                .map(|name| {
                    let label = name.to_ascii_uppercase();
                    let text = format!("> [!{label}]\n{indent}> ");
                    let at = text.len();
                    Choice {
                        label,
                        detail: "醒目块",
                        text,
                        icon: Icon::command(name, false),
                        select: at..at,
                    }
                })
                .collect();
            (start + indent.len(), Scope::Alert, options)
        } else {
            let notes = syntax.notes.as_ref()?;
            let (lead, name) = before.rsplit_once('\\')?;
            if lead.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0 {
                return None;
            }
            if let Some((name, arg)) = name.split_once('[') {
                let cmd = CATALOG
                    .inline
                    .iter()
                    .find(|cmd| !cmd.internal && cmd.name == name)?;
                return arguments::suggest(buffer, notes, cmd, arg, true);
            }
            if !name.bytes().all(|b| b.is_ascii_alphabetic()) {
                return None;
            }
            let needle = name.to_ascii_lowercase();
            let choices = CATALOG
                .inline
                .iter()
                .filter(|cmd| {
                    !cmd.internal
                        && (cmd.name.starts_with(&needle)
                            || cmd.aliases.iter().any(|a| a.starts_with(&needle)))
                })
                .map(|cmd| {
                    let text = cmd
                        .example
                        .strip_prefix('\\')
                        .unwrap_or(&cmd.example)
                        .to_owned();
                    let select = template_selection(&text, 0);
                    Choice {
                        label: cmd.name.clone(),
                        detail: &cmd.description,
                        text,
                        icon: Icon::command(&cmd.name, true),
                        select,
                    }
                })
                .collect();
            (caret - name.len(), Scope::Inline, choices)
        };
        if choices.is_empty() {
            return None;
        }
        let line_end = buffer.line_end(line);
        let mut end = caret;
        let suffix = buffer.rope().byte_slice(caret..line_end);
        for c in suffix.chars() {
            if c.is_ascii_alphabetic() || c == '-' {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        if matches!(scope, Scope::Inline) && end > caret {
            let name = Cow::from(buffer.rope().byte_slice(from..end));
            let known = CATALOG.inline.iter().any(|cmd| {
                !cmd.internal && (cmd.name.eq_ignore_ascii_case(&name)
                    || cmd.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(&name)))
            });
            let extends_word = buffer.rope().byte_slice(end..line_end).chars().next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            if !known || extends_word {
                end = caret;
            }
        }
        if matches!(scope, Scope::Alert) && buffer.rope().get_byte(end) == Some(b']') {
            end += 1;
        }
        let rest = Cow::from(buffer.rope().byte_slice(end..line_end));
        let use_existing = match scope {
            Scope::Block { width, .. } => {
                if trimmed[width..].is_empty()
                    && rest.trim().is_empty()
                    && end == caret
                    && directive_partner(buffer, syntax, line, indent.len(), width, true).is_some()
                {
                    return None;
                }
                !rest.trim().is_empty()
            }
            Scope::Alert => {
                !rest.trim().is_empty()
                    || buffer.rope().get_line(line + 1).is_some_and(|next| {
                        next.chars().skip_while(|&c| c == ' ').next() == Some('>')
                    })
            }
            Scope::Inline => rest.starts_with(['[', '{']),
        };
        if use_existing {
            for choice in &mut choices {
                if matches!(scope, Scope::Block { .. }) && choice.label == "pic"
                    && let Some(icon) = rest.split_ascii_whitespace().find_map(|token| {
                        Icon::grid_from_token(token.strip_prefix("grid=").unwrap_or(token))
                    })
                {
                    choice.icon = icon;
                }
                choice.text = match scope {
                    Scope::Block {
                        needs_space: true, ..
                    } => format!(" {}", choice.label),
                    Scope::Alert => format!("> [!{}]", choice.label),
                    // Reuse the body. Keep a new command's default arguments only
                    // when there is no parameter group supplied by the author.
                    Scope::Inline if rest.starts_with('{') => choice.text.split_once('{')
                        .map_or(choice.label.as_str(), |(prefix, _)| prefix).to_owned(),
                    _ => choice.label.clone(),
                };
                let at = choice.text.len();
                choice.select = at..at;
            }
        }
        Some(Self {
            replace: from..end,
            choices,
            selected: 0,
            numbered: !matches!(scope, Scope::Alert),
            scroll: 0.,
            block: match scope {
                Scope::Block { width, .. } if !use_existing => Some((indent.len(), width)),
                _ => None,
            },
        })
    }

    pub fn shift(&mut self, forward: bool) {
        let len = self.choices.len();
        self.selected = if forward {
            (self.selected + 1) % len
        } else {
            (self.selected + len - 1) % len
        };
        let first = self.first_visible();
        let last = first + self.visible_count() - 1;
        if self.selected < first {
            self.scroll = self.selected as f32;
        } else if self.selected > last {
            self.scroll = (self.selected + 1 - self.visible_count()) as f32;
        }
    }

    pub(super) fn visible_count(&self) -> usize {
        self.choices.len().min(6)
    }

    pub(super) fn first_visible(&self) -> usize {
        self.scroll.floor() as usize
    }

    pub(super) fn scroll_progress(&self) -> f32 {
        self.scroll / (self.choices.len() - self.visible_count()).max(1) as f32
    }

    pub(super) fn scroll_rows(&mut self, delta: f32, row: usize) -> bool {
        let previous = self.scroll;
        let first = self.first_visible();
        let end = (self.choices.len() - self.visible_count()) as f32;
        self.scroll = (self.scroll + delta).clamp(0., end);
        if self.first_visible() != first {
            self.selected = self.first_visible() + row.min(self.visible_count() - 1);
        }
        self.scroll != previous
    }

    pub fn apply(self, buffer: &mut Buffer, syntax: &Syntax) -> bool {
        let choice = &self.choices[self.selected];
        // Looking for a distant closing fence can traverse the entire suffix.
        // Only accepting a template needs this check, never a prefix keystroke.
        if let Some((indent, width)) = self.block
            && directive_partner(
                buffer,
                syntax,
                buffer.line(self.replace.start),
                indent,
                width,
                false,
            )
            .is_some()
        {
            let space = if choice.text.starts_with(' ') {
                " "
            } else {
                ""
            };
            let name = format!("{space}{}", choice.label);
            return buffer.insert_template(self.replace, &name, name.len()..name.len());
        }
        buffer.insert_template(self.replace, &choice.text, choice.select.clone())
    }
}

fn available(command: &Command, parent: Option<&str>) -> bool {
    !command.internal
        && match (parent, command.name.as_str()) {
            (Some("table"), "row") | (Some("row"), "cell") => true,
            (Some("table" | "row"), _) | (_, "cell" | "row") | (Some(_), "annotation") => false,
            _ => true,
        }
}

pub(crate) struct VisualHint {
    pub label: String,
    pub detail: &'static str,
    pub text: String,
    pub icon: Icon,
    pub numbered: bool,
}

/// Use the source grammar on the current plain-text run, including any
/// existing command name, parameters and groups after the caret.
pub(crate) fn visual_hints_at(
    run: &str,
    cursor: usize,
    at_start: bool,
) -> Option<(Range<usize>, Vec<VisualHint>)> {
    let before = &run[..cursor];
    let block = at_start && (before.starts_with(":::") || before.starts_with("：：："));
    if !block && !before.contains('\\') {
        return None;
    }
    let normalized = run.strip_prefix("：：：").filter(|_| block)
        .map(|suffix| format!(":::{suffix}"));
    let source = normalized.as_deref().unwrap_or(run);
    let shift = run.len() - source.len();
    let mut buffer = Buffer::new(source);
    buffer.move_to(cursor - shift, false);
    let mut syntax = Syntax::new();
    syntax.set_language("markdown");
    syntax.advance(buffer.rope(), 1);
    let list = Suggestions::suggest(&buffer, &syntax)?;
    let start = list.replace.start;
    let needle = &source[list.replace.clone()];
    let inline_name = source[..start].ends_with('\\');
    let header = list.block.is_some();
    if header && list.choices.iter().any(|c| c.label == needle) { return None; }
    let mut hints = Vec::with_capacity(list.choices.len());
    for item in list.choices {
        let text = if header {
            item.text.lines().next()?.to_owned()
        } else if inline_name {
            let mut template = item.text;
            if let Some((prefix, _)) = template.split_once('{') {
                template = format!("{prefix}{{}}");
            }
            template
        } else { item.text };
        if text != needle {
            hints.push(VisualHint {
                label: item.label,
                detail: item.detail,
                text,
                icon: item.icon,
                numbered: list.numbered,
            });
        }
    }
    (!hints.is_empty()).then_some((start + shift..list.replace.end + shift, hints))
}

#[cfg(test)]
pub(crate) fn visual_hints(line: &str, at_start: bool) -> Option<(usize, Vec<VisualHint>)> {
    visual_hints_at(line, line.len(), at_start).map(|(range, hints)| (range.start, hints))
}

fn template_selection(template: &str, indent: usize) -> Range<usize> {
    if let Some(from) = template.find("内容") {
        return from..from + "内容".len();
    }
    let at = template
        .find('\n')
        .map_or(template.len(), |end| end + 1 + indent);
    at..at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyphs::Glyph;
    use noteboard_document::CalloutKind;

    fn suggest(buffer: &Buffer) -> Option<Suggestions> {
        let mut syntax = Syntax::new();
        syntax.set_language("noteboard");
        while syntax.advance(buffer.rope(), buffer.line_count()) {}
        Suggestions::suggest(buffer, &syntax)
    }

    #[test]
    fn visual_completion_keeps_source_icons_for_commands_and_arguments() {
        for (line, label, icon) in [
            (":::", "pic", Icon::Glyph(Glyph::Image)),
            (":::", "slide", Icon::Glyph(Glyph::GalleryHorizontalEnd)),
            (":::", "table", Icon::Glyph(Glyph::Table)),
            (":::", "fold", Icon::Glyph(Glyph::PanelTopClose)),
            (":::", "tip", Icon::Callout(CalloutKind::Tip)),
            ("::: pic grid=", "2*3", Icon::Glyph(Glyph::Grid3X2)),
            ("::: pic grid=", "2*2", Icon::Glyph(Glyph::Grid2X2)),
            ("::: pic align=", "r", Icon::Glyph(Glyph::AlignRight)),
            ("::: pic align=", "centre", Icon::Glyph(Glyph::AlignCenter)),
            ("::: table layout=", "grid", Icon::Glyph(Glyph::Grid3X3)),
            ("::: table layout=grid cell-align=", "right", Icon::Glyph(Glyph::AlignRight)),
            ("::: table layout=grid head-rows=", "1", Icon::Glyph(Glyph::HeaderRow)),
            ("::: note bg=", "#eff6ff", Icon::Swatch(0xeff6ff)),
            ("\\color[", "red", Icon::Swatch(0xff0000)),
        ] {
            let mut buffer = Buffer::new(line);
            buffer.move_to(buffer.len(), false);
            let source = suggest(&buffer).unwrap();
            let (_, visual) = visual_hints(line, true).unwrap();
            assert!(source.choices.iter().any(|c| c.label == label && c.icon == icon), "{line} {label}");
            assert!(visual.iter().any(|c| c.label == label && c.icon == icon), "{line} {label}");
        }
        let (_, root) = visual_hints(":::", true).unwrap();
        assert!(root.iter().all(|hint| hint.icon != Icon::Glyph(Glyph::Code)));
        let mut buffer = Buffer::new("::: pi grid=2×2");
        buffer.move_to("::: pi".len(), false);
        assert!(suggest(&buffer).unwrap().choices.iter().any(|c| {
            c.label == "pic" && c.icon == Icon::Glyph(Glyph::Grid2X2)
        }));
        assert!(Icon::argument("widths", Some("[84, auto, 99]")) == Icon::Glyph(Glyph::Columns3));
    }

    #[test]
    fn offers_only_unused_parameters_and_replaces_a_single_value() {
        let candidates = |line: &str| {
            let mut b = Buffer::new(line);
            b.move_to(b.len(), false);
            suggest(&b)
                .map(|s| s.choices.into_iter().map(|c| c.label).collect::<Vec<_>>())
                .unwrap_or_default()
        };
        assert_eq!(candidates("::: p"), ["pic"]);
        assert_eq!(
            candidates("::: pic 2*3 r "),
            ["width", "50%", "75%", "100%"]
        );
        assert_eq!(candidates("::: pic align=r"), ["right", "r"]);
        assert_eq!(candidates("::: pic r"), ["right", "r"]);
        assert_eq!(candidates("::: fold \"带 空格\" "), ["open"]);
        assert_eq!(candidates("::: slide print-cols="), ["2", "3", "1"]);
        assert_eq!(candidates("::: table layout="), ["grid"]);
        assert_eq!(candidates("::: table hea"), ["header"]);
        assert!(candidates("::: table cell-align=").is_empty());
        assert!(candidates("::: table layout=grid header=false head-rows=").is_empty());
        assert!(candidates("::: table layout=grid head-rows=2 header=").is_empty());
        assert_eq!(candidates("::: table 2*3 layout=grid head-rows="), ["0", "1", "2"]);
        assert_eq!(candidates("::: table\n::: r"), ["row"]);
        assert_eq!(candidates("::: table\n::: row\n::: c"), ["cell"]);
        assert_eq!(
            candidates("::: table\n::: row\n::: cell valign="),
            ["top", "middle", "bottom"]
        );
        for bad in [
            "::: cell ",
            "::: table width=",
            "::: fold align=",
            "::: pic grid=2*3 grid=",
            "::: annotation term ",
            "::: fold \"title ",
            "    ::: p",
            "\\(\\no",
            "$\\no",
            "$$\n::: p",
            "\\[\n::: p",
            "~~~md\n::: p",
            "~~~~\n\\no",
        ] {
            assert!(candidates(bad).is_empty(), "{bad}");
        }
        let mut b = Buffer::new("::: pic align=ri 50%");
        b.move_to("::: pic align=r".len(), false);
        assert!(suggest(&b).unwrap().apply(&mut b, &Syntax::new()));
        assert_eq!(b.rope(), "::: pic align=right 50%");
    }

    #[test]
    fn grid_parameters_see_layout_to_the_right_of_the_caret() {
        let prefix = "::: table head-r";
        let mut buffer = Buffer::new("::: table head-r layout=grid");
        buffer.move_to(prefix.len(), false);
        let options = suggest(&buffer).unwrap();
        assert_eq!(options.choices.len(), 1);
        assert_eq!(options.choices[0].text, "head-rows=");
    }

    #[test]
    fn references_include_later_declarations_and_ignore_ambiguous_or_literal_names() {
        let source = "前 \\note[ref=te]{术语}\r\n\r\n::: annotation id=\"term-2\"\r\n解释\r\n:::\r\n~~~md\n::: annotation test\n:::\n~~~\n::: annotation test2\n:::\n::: annotation test2\n:::";
        let mut b = Buffer::new(source);
        b.move_to("前 \\note[ref=t".len(), false);
        let list = suggest(&b).unwrap();
        assert_eq!(list.choices.len(), 1);
        assert!(list.apply(&mut b, &Syntax::new()));
        assert!(
            b.rope()
                .to_string()
                .starts_with("前 \\note[ref=term-2]{术语}\r\n")
        );
        assert!(b.undo());
        assert_eq!(b.rope(), source);
    }

    #[test]
    fn uses_the_command_catalog_and_places_the_caret_after_crlf() {
        let mut buffer = Buffer::new("甲\r\n  ::: fo");
        buffer.move_to(buffer.len(), false);
        let choices = suggest(&buffer).unwrap();
        assert_eq!(choices.choices[0].label, "fold");
        assert!(choices.apply(&mut buffer, &Syntax::new()));
        assert_eq!(
            buffer.rope(),
            "甲\r\n  ::: fold \"详情\"\r\n  内容\r\n  :::"
        );
        assert_eq!(buffer.selected_text(), "内容");
        assert!(buffer.undo());
        assert_eq!(buffer.rope(), "甲\r\n  ::: fo");
    }

    #[test]
    fn scopes_inline_and_parameter_completion() {
        let mut buffer = Buffer::new("前\\co");
        buffer.move_to(buffer.len(), false);
        assert_eq!(suggest(&buffer).unwrap().choices[0].label, "color");
        let mut buffer = Buffer::new("::: slide print-");
        buffer.move_to(buffer.len(), false);
        assert_eq!(suggest(&buffer).unwrap().choices[0].label, "print-cols");
        let mut buffer = Buffer::new("`\\co");
        buffer.move_to(buffer.len(), false);
        assert!(suggest(&buffer).is_none());
    }

    #[test]
    fn inline_command_rename_reuses_authored_groups_in_both_editors() {
        for tail in [
            r"{}",
            r"{正文}后续 123",
            r"[unknown=123]{有内容}{另一组}尾巴",
            r"{未闭合",
            r"[未闭合",
            r"{嵌套{内容}和转义\}括号}{末组}",
        ] {
            let source = format!(r"前 \blur{tail}");
            let caret = r"前 \b".len();
            let mut buffer = Buffer::new(&source);
            buffer.move_to(caret, false);
            let mut suggestions = suggest(&buffer).unwrap();
            suggestions.selected = suggestions.choices.iter().position(|item| item.label == "b").unwrap();
            assert!(suggestions.apply(&mut buffer, &Syntax::new()));
            let expected = format!(r"前 \b{tail}");
            assert_eq!(buffer.rope(), expected.as_str());

            let (range, hints) = visual_hints_at(&source, caret, false).unwrap();
            let hint = hints.iter().find(|hint| hint.label == "b").unwrap();
            assert_eq!(hint.text, "b");
            assert_eq!(&source[range.clone()], "blur");
            let mut visual = source.clone();
            visual.replace_range(range, &hint.text);
            assert_eq!(visual, expected);
        }
    }

    #[test]
    fn inline_command_rename_leaves_unrecognized_or_escaped_text_alone() {
        for original in [r"前 \blurword{} 后", r"前 \blur2026{}", r"前 \blur\{} 后"] {
            let caret = r"前 \b".len();
            let mut buffer = Buffer::new(original);
            buffer.move_to(caret, false);
            let mut suggestions = suggest(&buffer).unwrap();
            suggestions.selected = suggestions.choices.iter().position(|item| item.label == "b").unwrap();
            let boundary = if original.contains(r"\{") { r"前 \blur".len() } else { caret };
            assert_eq!(suggestions.replace.end, boundary);
            assert!(suggestions.apply(&mut buffer, &Syntax::new()));
            assert_eq!(buffer.rope(), format!("前 \\b{{内容}}{}", &original[boundary..]).as_str());

            let (range, options) = visual_hints_at(original, caret, false).unwrap();
            let hint = options.iter().find(|hint| hint.label == "b").unwrap();
            assert_eq!(range.end, boundary);
            assert_eq!(hint.text, "b{}");
        }
        for prefix in [r"前 \\b", r"`前 \b"] {
            let mut buffer = Buffer::new(prefix);
            buffer.move_to(buffer.len(), false);
            assert!(suggest(&buffer).is_none());
            assert!(visual_hints_at(prefix, prefix.len(), false).is_none());
        }
    }

    #[test]
    fn completion_preserves_existing_parameters_body_and_delimiters() {
        for (original, cursor, expected) in [
            ("前\\co[#abc]{正文}", "前\\co", "前\\color[#abc]{正文}"),
            ("前\\co{正文}", "前\\co", "前\\color[#2563eb]{正文}"),
            (
                "::: fold ti=\"详情\"",
                "::: fold ti",
                "::: fold title=\"详情\"",
            ),
            (":::: fo\n正文\n::::", ":::: fo", ":::: fold\n正文\n::::"),
            ("> [!TI]\n> 正文", "> [!TI", "> [!TIP]\n> 正文"),
        ] {
            let mut buffer = Buffer::new(original);
            buffer.move_to(cursor.len(), false);
            assert!(suggest(&buffer).unwrap().apply(&mut buffer, &Syntax::new()));
            assert_eq!(buffer.rope(), expected);
        }

        let mut buffer = Buffer::new(":::: fold \"详情\"\n正文\n::::");
        buffer.move_to(buffer.len(), false);
        assert!(suggest(&buffer).is_none());

        let mut buffer = Buffer::new("  ::::fo");
        buffer.move_to(buffer.len(), false);
        assert!(suggest(&buffer).unwrap().apply(&mut buffer, &Syntax::new()));
        assert_eq!(buffer.rope(), "  :::: fold \"详情\"\n  内容\n  ::::");
    }
}
