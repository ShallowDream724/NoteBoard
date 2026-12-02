use std::ops::Range;

use ropey::Rope;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Plain,
    Markdown,
    Code,
    HashCode,
    Data,
    Web,
}

impl Mode {
    pub fn from_label(label: &str) -> Self {
        match label.to_ascii_lowercase().as_str() {
            "md" | "mdx" | "markdown" | "nb" | "noteboard" => Self::Markdown,
            "text" | "txt" | "plain" | "plaintext" | "csv" | "tsv" | "" => Self::Plain,
            "html" | "htm" | "xml" | "svg" | "vue" | "svelte" => Self::Web,
            "json" | "jsonc" | "json5" => Self::Data,
            "py" | "python" | "ruby" | "rb" | "sh" | "bash" | "shell" | "powershell" | "ps1"
            | "yml" | "yaml" | "toml" | "ini" | "dockerfile" | "makefile" => Self::HashCode,
            _ => Self::Code,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tone {
    #[default]
    Plain,
    Heading,
    Marker,
    Keyword,
    String,
    Number,
    Comment,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Fence {
    marker: u8,
    length: usize,
    indent: usize,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowMode {
    Lex(Mode),
    Fence,
}

pub(super) struct Syntax {
    mode: Mode,
    /// Each entry applies to the rows after the delimiter row.
    states: Vec<(usize, Option<Fence>)>,
    next: usize,
}

impl Syntax {
    pub fn new() -> Self {
        Self {
            mode: Mode::Markdown,
            states: Vec::new(),
            next: 0,
        }
    }

    pub fn set_language(&mut self, label: &str) {
        let mode = Mode::from_label(label);
        if mode != self.mode {
            self.mode = mode;
            self.invalidate_from(0);
        }
    }

    pub fn invalidate_from(&mut self, line: usize) {
        self.next = self.next.min(line);
        self.states
            .truncate(self.states.partition_point(|state| state.0 <= self.next));
    }

    /// Keep a distant jump from blocking the UI while looking for Markdown fences.
    pub fn advance(&mut self, text: &Rope, through: usize) -> bool {
        if self.mode != Mode::Markdown {
            return false;
        }
        let end = through
            .min(self.next.saturating_add(12_000))
            .min(text.len_lines());
        if self.next >= end {
            return false;
        }
        let mut current = self.states.last().and_then(|state| state.1);
        for (line, row) in text.lines_at(self.next).take(end - self.next).enumerate() {
            let mut prefix = row.chars().take(4).skip_while(|&c| c == ' ');
            if !matches!(prefix.next(), Some('`' | '~' | ':')) {
                continue;
            }
            let bounded;
            let row = if let Some(row) = row.as_str() {
                row
            } else {
                bounded = row.chars().take(256).collect::<String>();
                &bounded
            };
            let delimiter = fence_delimiter(row)
                .map(|(marker, length, rest)| (marker, length, 0, rest))
                .or_else(|| {
                    directive_delimiter(row)
                        .map(|(indent, length, label)| (b':', length, indent, label))
                });
            let Some((marker, length, indent, rest)) = delimiter else {
                continue;
            };
            match current {
                Some(fence)
                    if fence.marker == marker
                        && (marker != b':'
                            || (indent == fence.indent && length == fence.length))
                        && length >= fence.length
                        && rest.trim().is_empty() =>
                {
                    current = None
                }
                Some(_) => continue,
                None if marker == b'`' && rest.contains('`') => continue,
                None => {
                    let label = rest
                        .trim()
                        .split_ascii_whitespace()
                        .next()
                        .unwrap_or_default();
                    if marker == b':' && label != "native" {
                        continue;
                    }
                    current = Some(Fence {
                        marker,
                        length,
                        indent,
                        mode: if marker == b':' {
                            Mode::Data
                        } else {
                            Mode::from_label(label)
                        },
                    });
                }
            }
            self.states.push((self.next + line + 1, current));
        }
        self.next = end;
        end < through
    }

    pub fn row(&self, line: usize) -> RowMode {
        if self.mode != Mode::Markdown || line >= self.next {
            return RowMode::Lex(self.mode);
        }
        let i = self.states.partition_point(|state| state.0 <= line);
        let fence = i.checked_sub(1).and_then(|prior| self.states[prior].1);
        if let Some(&(next, after)) = self.states.get(i)
            && next == line + 1
        {
            if after.or(fence).is_some_and(|region| region.marker == b':') {
                return RowMode::Lex(Mode::Markdown);
            }
            return RowMode::Fence;
        }
        RowMode::Lex(fence.map_or(Mode::Markdown, |fence| fence.mode))
    }

    pub fn fence_open(&self, line: usize) -> bool {
        let i = self.states.partition_point(|state| state.0 <= line);
        self.states.get(i).is_some_and(|&(applies, state)| {
            applies == line + 1 && state.is_some_and(|fence| fence.marker != b':')
        })
    }

    pub fn indexed_code_fence_partner(&self, line: usize) -> Option<usize> {
        if self.row(line) != RowMode::Fence {
            return None;
        }
        let event = self.states.partition_point(|state| state.0 <= line);
        let other = if self.states[event].1.is_some() {
            event + 1
        } else {
            event.checked_sub(1)?
        };
        self.states.get(other).map(|state| state.0 - 1)
    }

    pub fn knows(&self, line: usize) -> bool {
        self.mode != Mode::Markdown || line < self.next
    }
}

pub(super) fn fence_delimiter(row: &str) -> Option<(u8, usize, &str)> {
    let trimmed = row.trim_start_matches(' ');
    if row.len() - trimmed.len() > 3 {
        return None;
    }
    let marker = *trimmed.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let length = trimmed.bytes().take_while(|&b| b == marker).count();
    (length >= 3).then(|| (marker, length, &trimmed[length..]))
}

pub(super) fn directive_delimiter(row: &str) -> Option<(usize, usize, &str)> {
    let trimmed = row.trim_start_matches(' ');
    let indent = row.len() - trimmed.len();
    let width = trimmed.bytes().take_while(|&byte| byte == b':').count();
    let rest = &trimmed[width..];
    let label = rest.trim();
    (indent <= 3 && width >= 3 && (label.is_empty() || rest.starts_with([' ', '\t'])))
        .then_some((indent, width, label))
}

pub(super) fn highlights(mode: RowMode, text: &str) -> Vec<(Range<usize>, Tone)> {
    match mode {
        RowMode::Fence => vec![(0..text.len(), Tone::Marker)],
        RowMode::Lex(Mode::Markdown) => markdown(text),
        RowMode::Lex(Mode::Plain) => Vec::new(),
        RowMode::Lex(mode) => code(mode, text),
    }
}

fn markdown(text: &str) -> Vec<(Range<usize>, Tone)> {
    let trimmed = text.trim_start_matches([' ', '\t']);
    let indent = text.len() - trimmed.len();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with([' ', '\t']) {
        return vec![(indent..text.len(), Tone::Heading)];
    }
    if trimmed.starts_with("<!--") {
        return vec![(indent..text.len(), Tone::Comment)];
    }
    if let Some((indent, width, label)) = directive_delimiter(text) {
        let mut spans = vec![(indent..indent + width, Tone::Marker)];
        let start = text.len() - text[indent + width..].trim_start().len();
        let command_end = label.bytes().take_while(u8::is_ascii_alphabetic).count();
        if command_end > 0 {
            spans.push((start..start + command_end, Tone::Keyword));
            let params = &label[command_end..];
            let params_at = start + command_end;
            spans.extend(
                code(Mode::Data, params)
                    .into_iter()
                    .map(|(r, tone)| (params_at + r.start..params_at + r.end, tone)),
            );
        }
        return spans;
    }
    if ["---", "==="]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return vec![(indent..text.len(), Tone::Marker)];
    }
    let mut spans = Vec::new();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let list_prefix = if ["- ", "+ ", "* "]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        1
    } else if digits > 0
        && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") "))
    {
        digits + 1
    } else {
        0
    };
    if list_prefix > 0 {
        spans.push((indent..indent + list_prefix, Tone::Marker));
    }
    let mut i = indent + list_prefix;
    let mut links_possible = true;
    while i < text.len() {
        let tail = &text[i..];
        let c = tail.chars().next().unwrap();
        let width = c.len_utf8();
        if c == '\\' {
            let next = &tail[width..];
            let letters = next.bytes().take_while(u8::is_ascii_alphabetic).count();
            if letters > 0 && next[letters..].starts_with(['{', '[']) {
                spans.push((i..i + width + letters, Tone::Keyword));
                i += width + letters;
            } else {
                i += width + next.chars().next().map_or(0, char::len_utf8);
            }
            continue;
        }
        let run = match c {
            '`' | '*' | '_' | '$' | '~' => {
                let len = tail.bytes().take_while(|&b| b == c as u8).count();
                let (delimiter, rest) = tail.split_at(len);
                if let Some(closing) = rest.find(delimiter) {
                    let tone = if matches!(c, '`' | '$') {
                        Tone::String
                    } else {
                        Tone::Keyword
                    };
                    Some((2 * len + closing, tone))
                } else {
                    i += len;
                    continue;
                }
            }
            '[' if links_possible => {
                let link = tail.find("](").and_then(|close| {
                    tail[close + 2..]
                        .find(')')
                        .map(|end| (close + 3 + end, Tone::String))
                });
                links_possible = link.is_some();
                link
            }
            '|' | '>' => Some((width, Tone::Marker)),
            _ => None,
        };
        if let Some((length, tone)) = run {
            spans.push((i..i + length, tone));
            i += length;
        } else {
            i += width;
        }
    }
    spans
}

fn code(mode: Mode, text: &str) -> Vec<(Range<usize>, Tone)> {
    let mut spans = Vec::new();
    let mut i = 0;
    let mut tag = false;
    while i < text.len() {
        let tail = &text[i..];
        let c = tail.chars().next().unwrap();
        if (mode == Mode::HashCode && c == '#')
            || (mode != Mode::Web && (tail.starts_with("//") || tail.starts_with("/*")))
            || (mode == Mode::Web && tail.starts_with("<!--"))
        {
            spans.push((i..text.len(), Tone::Comment));
            break;
        }
        let (length, tone) = match c {
            '"' | '\'' | '`' => {
                let mut length = 1;
                let mut escaped = false;
                for next in tail[1..].chars() {
                    length += next.len_utf8();
                    if next == c && !escaped {
                        break;
                    }
                    escaped = next == '\\' && !escaped;
                }
                (length, Tone::String)
            }
            '<' | '>' if mode == Mode::Web => {
                tag = c == '<';
                (1, Tone::Marker)
            }
            '0'..='9' if mode != Mode::Web || tag => {
                let length = tail
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
                    .count();
                (length, Tone::Number)
            }
            c if c.is_alphabetic() || c == '_' => {
                let length: usize = tail
                    .chars()
                    .take_while(|&c| c.is_alphanumeric() || c == '_')
                    .map(char::len_utf8)
                    .sum();
                let word = &tail[..length];
                let tone = if (mode == Mode::Web && tag) || is_keyword(word) {
                    Tone::Keyword
                } else {
                    Tone::Plain
                };
                (length, tone)
            }
            '{' | '}' | '[' | ']' | '(' | ')' | ':' | '=' => (1, Tone::Marker),
            _ => (c.len_utf8(), Tone::Plain),
        };
        if tone != Tone::Plain {
            spans.push((i..i + length, tone));
        }
        i += length;
    }
    spans
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "and"
            | "as"
            | "async"
            | "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "def"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "fn"
            | "for"
            | "from"
            | "func"
            | "function"
            | "if"
            | "impl"
            | "import"
            | "in"
            | "interface"
            | "let"
            | "match"
            | "mod"
            | "mut"
            | "new"
            | "nil"
            | "None"
            | "not"
            | "null"
            | "or"
            | "package"
            | "pass"
            | "pub"
            | "raise"
            | "return"
            | "self"
            | "static"
            | "struct"
            | "switch"
            | "this"
            | "throw"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "use"
            | "var"
            | "void"
            | "where"
            | "while"
            | "with"
            | "yield"
            | "True"
            | "False"
    )
}

#[cfg(test)]
mod tests {
    use ropey::Rope;

    use super::{Mode, RowMode, Syntax, Tone, highlights};

    #[test]
    fn fenced_highlighting_tracks_edits_before_the_viewport() {
        let text = format!("~~~python\n{}return 42\n~~~\n# 标题", "\n".repeat(15_000));
        let mut rope = Rope::from_str(&text);
        let mut syntax = Syntax::new();
        assert!(syntax.advance(&rope, rope.len_lines()));
        assert!(!syntax.advance(&rope, rope.len_lines()));
        assert!(matches!(syntax.row(15_001), RowMode::Lex(Mode::HashCode)));
        assert!(matches!(syntax.row(15_002), RowMode::Fence));
        assert_eq!(
            highlights(syntax.row(15_001), "return 42"),
            vec![(0..6, Tone::Keyword), (7..9, Tone::Number)]
        );

        rope.remove(0..3);
        syntax.invalidate_from(0);
        while syntax.advance(&rope, rope.len_lines()) {}
        assert!(matches!(syntax.row(15_001), RowMode::Lex(Mode::Markdown)));
    }
}
