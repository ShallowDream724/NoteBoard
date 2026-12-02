use std::{borrow::Cow, sync::LazyLock};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

use super::{
    buffer::{Buffer, Edit},
    format::Indentation,
};

const UNAVAILABLE: &str = "无法完整识别文件语法，缩进操作未执行。";

struct IndentSyntax {
    parser: ParseState,
    scopes: ScopeStack,
}

static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static LITERAL: LazyLock<[Scope; 4]> = LazyLock::new(|| {
    ["string", "comment", "markup.raw", "meta.tag.pre"].map(|name| Scope::new(name).unwrap())
});

impl IndentSyntax {
    fn new(language: &str) -> Result<Option<Self>, &'static str> {
        let token = match language {
            "" | "text" | "txt" | "plain" | "plaintext" | "mermaid" | "plantuml" | "csv"
            | "tsv" => return Ok(None),
            "nb" | "noteboard" | "mdx" => "markdown",
            "shell" => "sh",
            _ => language,
        };
        let definition = SYNTAX.find_syntax_by_token(token).ok_or(UNAVAILABLE)?;
        Ok(Some(Self {
            parser: ParseState::new(definition),
            scopes: ScopeStack::new(),
        }))
    }

    fn literal_at_indent(&mut self, line: &str, indent: usize) -> Result<bool, &'static str> {
        let literal = |scopes: &ScopeStack| {
            scopes
                .as_slice()
                .iter()
                .any(|scope| LITERAL.iter().any(|prefix| prefix.is_prefix_of(*scope)))
        };
        let mut inside = None;
        for (at, change) in self
            .parser
            .parse_line(line, &SYNTAX)
            .map_err(|_| UNAVAILABLE)?
        {
            if at >= indent && inside.is_none() {
                inside = Some(literal(&self.scopes));
            }
            self.scopes.apply(&change).map_err(|_| UNAVAILABLE)?;
        }
        Ok(inside.unwrap_or_else(|| literal(&self.scopes)))
    }
}

fn markdown(language: &str) -> bool {
    matches!(language, "md" | "mdx" | "markdown" | "nb" | "noteboard")
}

fn scan(
    buffer: &Buffer,
    language: &str,
    max_lines: usize,
    max_bytes: usize,
    mut visit: impl FnMut(usize, &str),
) -> Result<(), &'static str> {
    let mut syntax = IndentSyntax::new(language)?;
    let mut from = 0_usize;
    for row in buffer.rope().lines().take(max_lines) {
        let line = Cow::from(row);
        let end = from + line.len();
        if end > max_bytes {
            break;
        }
        let rest = line.trim_start_matches([' ', '\t']);
        let indent = line.len() - rest.len();
        let literal = match &mut syntax {
            Some(syntax) => syntax.literal_at_indent(&line, indent)?,
            None => false,
        };
        if !literal && !rest.trim().is_empty() && !(markdown(language) && rest.starts_with(":::")) {
            visit(from, &line[..indent]);
        }
        from = end;
    }
    Ok(())
}

pub(super) fn convert(
    buffer: &mut Buffer,
    language: &str,
    spaces: bool,
) -> Result<bool, &'static str> {
    let source_indentation = buffer.indentation;
    let target_indentation = Indentation {
        spaces,
        ..source_indentation
    };
    let markdown_tabs = Indentation {
        width: 4,
        spaces: false,
    };
    let mut edits = Vec::new();
    scan(buffer, language, usize::MAX, usize::MAX, |from, indent| {
        if indent.is_empty() || (spaces && !indent.contains('\t')) {
            return;
        }
        let replacement = target_indentation.prefix(source_indentation.column(indent.bytes()));
        let preserves_markdown = !markdown(language)
            || markdown_tabs.column(indent.bytes()) == markdown_tabs.column(replacement.bytes());
        if replacement != indent && preserves_markdown {
            edits.push((from, indent.len(), replacement));
        }
    })?;
    buffer.indentation = target_indentation;
    if edits.is_empty() {
        return Ok(false);
    }

    let from = edits[0].0;
    let last = edits.last().unwrap();
    let end = last.0 + last.1;
    let selection = buffer.selection();
    let mut anchor = selection.anchor;
    let mut head = selection.head;
    let mut source = String::with_capacity(end - from);
    let mut previous = from;
    for (start, len, replacement) in edits {
        for chunk in buffer.rope().byte_slice(previous..start).chunks() {
            source.push_str(chunk);
        }
        for (old, mapped) in [(selection.anchor, &mut anchor), (selection.head, &mut head)] {
            if old >= start + len {
                *mapped = *mapped - len + replacement.len();
            } else if old >= start {
                let prefix = buffer.rope().byte_slice(start..old);
                let column = source_indentation.column(prefix.bytes());
                let (byte, _) =
                    replacement
                        .bytes()
                        .enumerate()
                        .fold((0, 0), |(n, x), (index, byte)| {
                            let next = target_indentation.advance(x, byte);
                            (if next <= column { index + 1 } else { n }, next)
                        });
                *mapped = from + source.len() + byte;
            }
        }
        source.push_str(&replacement);
        previous = start + len;
    }
    if buffer.replace(from..end, &source, Edit::Separate) {
        buffer.select(anchor, head);
        Ok(true)
    } else {
        Ok(false)
    }
}

pub(super) fn auto_indent(buffer: &mut Buffer, language: &str) -> bool {
    if markdown(language) {
        return buffer.indent(false);
    }
    let selected = buffer.selected_lines();
    let indent = buffer.indentation;
    let colon_indent = matches!(language, "py" | "python");
    let mut depth = 0_usize;
    let mut increased = false;
    let mut edits = Vec::new();
    let status = scan(
        buffer,
        language,
        selected.end,
        usize::MAX,
        |from, leading| {
            let line = buffer.line(from);
            let end = buffer.line_end(line);
            let text = Cow::from(buffer.rope().byte_slice(from + leading.len()..end));
            let actual = indent.column(leading.bytes());
            let change = if selected.contains(&line) {
                if text.starts_with(['}', ']', ')']) {
                    depth.saturating_sub(indent.width)
                } else if colon_indent && !increased && actual < depth {
                    actual
                } else {
                    depth
                }
            } else {
                actual
            };
            if selected.contains(&line) && (change != actual || increased) {
                let replacement = indent.prefix(change);
                if replacement != leading {
                    edits.push((from, leading.len(), replacement));
                }
            }
            let tail = text.trim_end();
            increased = tail.ends_with(['{', '[', '(']) || (colon_indent && tail.ends_with(':'));
            depth = change + if increased { indent.width } else { 0 };
        },
    );
    status.is_ok() && buffer.replace_prefixes(edits)
}

pub(super) fn detect(buffer: &Buffer, language: &str) -> Result<Option<Indentation>, &'static str> {
    let mut spaces = 0;
    let mut tabs = 0;
    let mut previous = Some(0_usize);
    let mut widths = [0_usize; 9];
    scan(buffer, language, 10_000, 512 * 1024, |_, indent| {
        if indent.contains('\t') {
            tabs += usize::from(indent.starts_with('\t'));
            previous = None;
            return;
        }
        spaces += usize::from(!indent.is_empty());
        if let Some(earlier) = previous {
            let increase = indent.len().saturating_sub(earlier);
            if (1..=8).contains(&increase) {
                widths[increase] += 1;
            }
        }
        previous = Some(indent.len());
    })?;
    let mut result = buffer.indentation;
    if tabs == spaces {
        return Ok(None);
    }
    result.spaces = spaces > tabs;
    if result.spaces {
        let best = widths.into_iter().max().unwrap_or(0);
        if best > 0
            && let Some(width) = widths.iter().position(|&count| count == best)
            && widths
                .iter()
                .enumerate()
                .all(|(size, &count)| count != best || size % width == 0)
        {
            result.width = width;
        }
    }
    Ok(Some(result))
}
