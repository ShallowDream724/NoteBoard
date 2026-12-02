use std::borrow::Cow;
use std::ops::Range;
use std::sync::LazyLock;

use serde::Deserialize;

use super::buffer::Buffer;
use super::structure::{directive_partner, in_inline_literal};
use super::syntax::Syntax;

#[derive(Deserialize)]
struct Command {
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    fields: Vec<String>,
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
    serde_json::from_str(include_str!(
        "../../../../../src/features/declarative/commands.json"
    ))
    .expect("valid authoring command catalog")
});

pub(super) struct Choice {
    pub label: String,
    pub detail: &'static str,
    pub text: String,
    pub select: Range<usize>,
}

pub(super) struct Suggestions {
    pub replace: Range<usize>,
    pub choices: Vec<Choice>,
    pub selected: usize,
}

enum Scope {
    Block { width: usize, needs_space: bool },
    Field,
    Alert,
    Inline,
}

impl Suggestions {
    pub fn suggest(buffer: &Buffer, syntax: &Syntax) -> Option<Self> {
        if !buffer.selection().range().is_empty() {
            return None;
        }
        let caret = buffer.caret();
        let line = buffer.line(caret);
        let start = buffer.line_start(line);
        if caret - start > 4096 {
            return None;
        }
        let before = Cow::from(buffer.rope().byte_slice(start..caret));
        if in_inline_literal(&before) {
            return None;
        }
        let trimmed = before.trim_start_matches(' ');
        let indent = &before[..before.len() - trimmed.len()];
        let width = trimmed.bytes().take_while(|&byte| byte == b':').count();
        let (from, scope, mut choices): (usize, Scope, Vec<Choice>) =
            if indent.len() <= 3 && width >= 3 {
                let header = &trimmed[width..];
                let typed = header.trim_start_matches([' ', '\t']);
                let needs_space = header.len() == typed.len();
                let fields = typed.bytes().any(|b| b.is_ascii_whitespace());
                if fields {
                    let (name, _args) = typed.split_once(char::is_whitespace)?;
                    let original = typed.rsplit(char::is_whitespace).next()?;
                    if !original
                        .bytes()
                        .all(|b| b.is_ascii_alphabetic() || b == b'-')
                        || typed.bytes().filter(|&b| b == b'"').count() % 2 != 0
                    {
                        return None;
                    }
                    let needle = original.to_ascii_lowercase();
                    let cmd = CATALOG
                        .block
                        .iter()
                        .find(|cmd| cmd.name.eq_ignore_ascii_case(name))?;
                    let choices = cmd
                        .fields
                        .iter()
                        .filter(|field| field.starts_with(&needle))
                        .map(|field| {
                            let text = format!("{field}=");
                            let at = text.len();
                            Choice {
                                label: field.clone(),
                                detail: "参数",
                                text,
                                select: at..at,
                            }
                        })
                        .collect();
                    (caret - original.len(), Scope::Field, choices)
                } else if typed.bytes().all(|b| b.is_ascii_alphabetic()) {
                    let needle = typed.to_ascii_lowercase();
                    let choices = CATALOG
                        .block
                        .iter()
                        .filter(|command| !command.internal && command.name.starts_with(&needle))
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
                                detail: &cmd.description,
                                text,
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
                            select: at..at,
                        }
                    })
                    .collect();
                (start + indent.len(), Scope::Alert, options)
            } else {
                let (lead, name) = before.rsplit_once('\\')?;
                if !name.bytes().all(|b| b.is_ascii_alphabetic())
                    || lead.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0
                {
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
        if matches!(scope, Scope::Alert) && buffer.rope().get_byte(end) == Some(b']') {
            end += 1;
        }
        let rest = Cow::from(buffer.rope().byte_slice(end..line_end));
        let use_existing = match scope {
            Scope::Block { width, .. } => {
                if trimmed[width..].trim().is_empty()
                    && rest.trim().is_empty()
                    && end == caret
                    && directive_partner(buffer, syntax, line, indent.len(), width, true).is_some()
                {
                    return None;
                }
                !rest.trim().is_empty()
                    || directive_partner(buffer, syntax, line, indent.len(), width, false).is_some()
            }
            Scope::Field => rest.starts_with('='),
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
                choice.text = match scope {
                    Scope::Block {
                        needs_space: true, ..
                    } => format!(" {}", choice.label),
                    Scope::Alert => format!("> [!{}]", choice.label),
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
        })
    }

    pub fn shift(&mut self, forward: bool) {
        let len = self.choices.len();
        self.selected = if forward {
            (self.selected + 1) % len
        } else {
            (self.selected + len - 1) % len
        };
    }

    pub fn apply(self, buffer: &mut Buffer) -> bool {
        let choice = &self.choices[self.selected];
        buffer.insert_template(self.replace, &choice.text, choice.select.clone())
    }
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

    fn suggest(buffer: &Buffer) -> Option<Suggestions> {
        let mut syntax = Syntax::new();
        while syntax.advance(buffer.rope(), buffer.line_count()) {}
        Suggestions::suggest(buffer, &syntax)
    }

    #[test]
    fn uses_the_command_catalog_and_places_the_caret_after_crlf() {
        let mut buffer = Buffer::new("甲\r\n  ::: fo");
        buffer.move_to(buffer.len(), false);
        let choices = suggest(&buffer).unwrap();
        assert_eq!(choices.choices[0].label, "fold");
        assert!(choices.apply(&mut buffer));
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
    fn completion_preserves_existing_parameters_body_and_delimiters() {
        for (original, cursor, expected) in [
            ("前\\co[#abc]{正文}", "前\\co", "前\\color[#abc]{正文}"),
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
            assert!(suggest(&buffer).unwrap().apply(&mut buffer));
            assert_eq!(buffer.rope(), expected);
        }

        let mut buffer = Buffer::new(":::: fold \"详情\"\n正文\n::::");
        buffer.move_to(buffer.len(), false);
        assert!(suggest(&buffer).is_none());

        let mut buffer = Buffer::new("  ::::fo");
        buffer.move_to(buffer.len(), false);
        assert!(suggest(&buffer).unwrap().apply(&mut buffer));
        assert_eq!(buffer.rope(), "  :::: fold \"详情\"\n  内容\n  ::::");
    }
}
