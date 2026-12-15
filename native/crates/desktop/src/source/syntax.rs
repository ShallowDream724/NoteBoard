use std::{borrow::Cow, ops::Range};

use ropey::Rope;

mod detect;
mod grammar;
mod lex;

pub(super) use grammar::syntax_set;

const DELIMITER_LIMIT: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Plain,
    Markdown,
    Data,
    Yaml,
    Web,
    Css,
    JavaScript,
    Python,
    Swift,
    Kotlin,
    Dart,
    Config,
    PowerShell,
    Dockerfile,
    Mermaid,
    PlantUml,
    Grammar(usize),
}

impl Mode {
    pub fn from_label(label: &str) -> Self {
        match label.to_ascii_lowercase().as_str() {
            "md" | "mdx" | "markdown" | "nb" | "noteboard" => Self::Markdown,
            "text" | "txt" | "plain" | "plaintext" | "chunwenben" | "wb" | "csv" | "tsv" | "" => {
                Self::Plain
            }
            "html" | "htm" | "xhtml" | "xml" | "svg" | "vue" | "svelte" => Self::Web,
            "json" | "jsonc" | "json5" => Self::Data,
            "yaml" | "yml" | "infographic" | "info" | "ig" => Self::Yaml,
            "css" | "scss" | "less" | "style" => Self::Css,
            "javascript" | "js" | "jsx" | "node" | "react" | "typescript" | "ts" | "tsx" => {
                Self::JavaScript
            }
            "py" | "python" | "python3" | "py3" => Self::Python,
            "swift" => Self::Swift,
            "kotlin" | "kt" | "kts" => Self::Kotlin,
            "dart" => Self::Dart,
            "toml" | "ini" | "cfg" | "conf" => Self::Config,
            "powershell" | "ps" | "ps1" | "pwsh" => Self::PowerShell,
            "dockerfile" | "docker" => Self::Dockerfile,
            "mermaid" | "mmd" => Self::Mermaid,
            "plantuml" | "puml" | "uml" => Self::PlantUml,
            other => grammar::mode(other),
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
    Builtin,
    String,
    Number,
    Comment,
    Property,
    Selector,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FenceLanguage {
    Declared(Mode),
    Inferred(Option<Mode>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Fence {
    marker: u8,
    length: usize,
    indent: usize,
    language: FenceLanguage,
}

impl Fence {
    fn mode(self) -> Mode {
        match self.language {
            FenceLanguage::Declared(mode) | FenceLanguage::Inferred(Some(mode)) => mode,
            FenceLanguage::Inferred(None) => Mode::Plain,
        }
    }

    fn closes(self, marker: u8, length: usize, indent: usize, rest: &str) -> bool {
        self.marker == marker
            && (marker != b':' || (indent == self.indent && length == self.length))
            && length >= self.length
            && rest.trim().is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowMode {
    Lex(Mode),
    Fence,
}

pub(super) struct Syntax {
    mode: Mode,
    pub(super) notes: Option<super::annotations::Index>,
    /// Each entry applies to the rows after the delimiter row.
    states: Vec<(usize, Option<Fence>)>,
    next: usize,
}

impl Syntax {
    pub fn new() -> Self {
        Self {
            mode: Mode::Markdown,
            notes: None,
            states: Vec::new(),
            next: 0,
        }
    }

    pub fn set_language(&mut self, label: &str) {
        let nb = matches!(label, "nb" | "noteboard");
        if nb != self.notes.is_some() {
            self.notes = nb.then(Default::default);
            self.invalidate_from(0);
        }
        self.set_mode(Mode::from_label(label));
    }

    pub(super) fn infer_snippet(&mut self, sample: &str) {
        self.set_mode(if sample.len() <= 5000 { detect::infer(sample) } else { Mode::Plain });
    }

    fn set_mode(&mut self, mode: Mode) {
        if mode != self.mode {
            self.mode = mode;
            self.invalidate_from(0);
        }
    }

    pub fn invalidate_from(&mut self, line: usize) {
        if let Some(notes) = &mut self.notes {
            notes.invalidate(line);
        }
        self.next = self.next.min(line);
        self.states
            .truncate(self.states.partition_point(|state| state.0 <= self.next));
        if let Some((_, Some(fence))) = self.states.last_mut()
            && matches!(fence.language, FenceLanguage::Inferred(_))
        {
            fence.language = FenceLanguage::Inferred(None);
        }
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
            if let Some(notes) = &mut self.notes {
                let math = current.is_some_and(|f| matches!(f.marker, b'$' | b'['));
                if (math || current.is_none()) && row.len_bytes() <= DELIMITER_LIMIT {
                    let marker = match Cow::from(row).trim_end() {
                        "$$" => Some(b'$'),
                        "\\[" if !math => Some(b'['),
                        "\\]" if math => Some(b'['),
                        _ => None,
                    };
                    if let Some(marker) = marker && current.is_none_or(|f| f.marker == marker) {
                        current = (!math).then_some(Fence {
                            marker, length: 2, indent: 0, language: FenceLanguage::Declared(Mode::Plain)
                        });
                        self.states.push((self.next + line + 1, current));
                        continue;
                    }
                }
                if current.is_none() {
                    notes.scan(self.next + line, row);
                }
            }
            let mut prefix = row.chars().take(4).skip_while(|&c| c == ' ');
            if !matches!(prefix.next(), Some('`' | '~' | ':')) {
                continue;
            }
            if row.len_bytes() > DELIMITER_LIMIT {
                continue;
            }
            let row = Cow::from(row);
            let delimiter = fence_delimiter(&row)
                .map(|(marker, length, rest)| (marker, length, 0, rest))
                .or_else(|| {
                    directive_delimiter(&row)
                        .map(|(indent, length, label)| (b':', length, indent, label))
                });
            let Some((marker, length, indent, rest)) = delimiter else {
                continue;
            };
            match current {
                Some(fence) if fence.closes(marker, length, indent, rest) => current = None,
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
                        language: if marker == b':' {
                            FenceLanguage::Declared(Mode::Data)
                        } else if label.is_empty() {
                            FenceLanguage::Inferred(None)
                        } else {
                            FenceLanguage::Declared(Mode::from_label(label))
                        },
                    });
                }
            }
            self.states.push((self.next + line + 1, current));
        }
        self.next = end;
        end < through
    }

    /// Only examine unnamed fences which intersect a painted logical line.
    pub fn prepare_row(&mut self, line: usize, text: &Rope) -> RowMode {
        if self.mode == Mode::Markdown && line < self.next {
            let event = self.states.partition_point(|state| state.0 <= line);
            if let Some(opening) = event.checked_sub(1)
                && let (start, Some(mut fence)) = self.states[opening]
                && line
                    < self
                        .states
                        .get(event)
                        .map_or(self.next, |state| state.0 - 1)
                && fence.language == FenceLanguage::Inferred(None)
            {
                let mode = detect::fence(text, start, fence);
                fence.language = FenceLanguage::Inferred(Some(mode));
                self.states[opening].1 = Some(fence);
            }
        }
        self.row(line)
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
        RowMode::Lex(fence.map_or(Mode::Markdown, Fence::mode))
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

    pub fn prose(&self, line: usize) -> bool {
        if !self.knows(line) || !matches!(self.row(line), RowMode::Lex(Mode::Markdown)) {
            return false;
        }
        let i = self.states.partition_point(|s| s.0 <= line);
        i == 0 || self.states[i - 1].1.is_none()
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
        RowMode::Lex(Mode::Grammar(index)) => grammar::highlights(index, text),
        RowMode::Lex(mode) => lex::code(mode, text),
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
                lex::code(Mode::Data, params)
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
        assert!(matches!(syntax.row(15_001), RowMode::Lex(Mode::Python)));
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

    #[test]
    fn source_fence_inference_stays_local_and_respects_explicit_language() {
        let mut rope = Rope::from_str(concat!(
            "```\ndef run():\n    return 42\n```\n",
            "```text\ndef run():\n```\n",
            "~~~rust\nfn main() {}\n~~~\n",
            "~~~\n<div class=\"panel\">标题</div>\n~~~\n",
        ));
        let mut syntax = Syntax::new();
        syntax.advance(&rope, rope.len_lines());
        assert!(matches!(syntax.row(1), RowMode::Lex(Mode::Plain)));
        assert!(matches!(
            syntax.prepare_row(1, &rope),
            RowMode::Lex(Mode::Python)
        ));
        assert!(matches!(syntax.row(2), RowMode::Lex(Mode::Python)));
        assert!(matches!(
            syntax.prepare_row(5, &rope),
            RowMode::Lex(Mode::Plain)
        ));
        assert!(matches!(
            syntax.prepare_row(8, &rope),
            RowMode::Lex(Mode::Grammar(_))
        ));
        assert!(matches!(syntax.row(11), RowMode::Lex(Mode::Plain)));
        assert!(matches!(
            syntax.prepare_row(11, &rope),
            RowMode::Lex(Mode::Web)
        ));

        let start = rope.line_to_char(1);
        rope.remove(start..rope.line_to_char(2));
        rope.insert(start, "const run = 42;\n");
        syntax.invalidate_from(1);
        syntax.advance(&rope, rope.len_lines());
        assert!(matches!(
            syntax.prepare_row(1, &rope),
            RowMode::Lex(Mode::JavaScript)
        ));
        assert!(matches!(syntax.row(3), RowMode::Fence));
    }

    #[test]
    fn source_fence_inference_leaves_ambiguous_and_oversized_payloads_plain() {
        let oversized = format!("def run():\n    print('{}')\n", "甲".repeat(100_000));
        for sample in [
            "普通文本\n",
            "\n",
            "[1]\n",
            "{}\n",
            "def run():\nfn run() { }\n",
            &oversized,
        ] {
            let rope = Rope::from_str(&format!("```\n{sample}```\n"));
            let mut syntax = Syntax::new();
            syntax.advance(&rope, rope.len_lines());
            assert!(matches!(
                syntax.prepare_row(1, &rope),
                RowMode::Lex(Mode::Plain)
            ));
        }
    }

    #[test]
    fn source_language_roles_cover_programming_and_diagram_tokens() {
        for (language, source, expected) in [
            (
                "infographic",
                "fill-color: \"#7292a0\" # 值",
                vec![
                    ("fill-color", Tone::Property),
                    ("\"#7292a0\"", Tone::String),
                    ("# 值", Tone::Comment),
                ],
            ),
            (
                "infographic",
                r#"{"title": "例子", "items": [1]}"#,
                vec![
                    ("\"title\"", Tone::Property),
                    ("\"例子\"", Tone::String),
                    ("1", Tone::Number),
                ],
            ),
            (
                "mermaid",
                "flowchart LR; A --> B[\"末尾\"] %% 注释",
                vec![
                    ("flowchart", Tone::Keyword),
                    ("LR", Tone::Keyword),
                    ("-->", Tone::Keyword),
                    ("%% 注释", Tone::Comment),
                ],
            ),
            (
                "plantuml",
                "@startuml A --> B ' 注释",
                vec![
                    ("@startuml", Tone::Keyword),
                    ("-->", Tone::Keyword),
                    ("' 注释", Tone::Comment),
                ],
            ),
            (
                "html",
                "<div class=\"panel\">if</div>",
                vec![
                    ("div", Tone::Keyword),
                    ("class", Tone::Property),
                    ("\"panel\"", Tone::String),
                ],
            ),
            (
                "css",
                ".panel { --size: 4px; display: grid; }",
                vec![
                    (".panel", Tone::Selector),
                    ("--size", Tone::Property),
                    ("4px", Tone::Number),
                    ("grid", Tone::String),
                ],
            ),
            (
                "javascript",
                "const title = \"标题\";",
                vec![("const", Tone::Keyword), ("\"标题\"", Tone::String)],
            ),
            (
                "python",
                "def run(): # 注释",
                vec![("def", Tone::Keyword), ("# 注释", Tone::Comment)],
            ),
            (
                "json",
                "{\"active\": true}",
                vec![("\"active\"", Tone::Property), ("true", Tone::Keyword)],
            ),
            ("rust", "fn main() {}", vec![("fn", Tone::Keyword)]),
            ("kotlin", "fun run() = 3", vec![("fun", Tone::Keyword)]),
            (
                "toml",
                "window-size = 4",
                vec![("window-size", Tone::Property), ("4", Tone::Number)],
            ),
            (
                "powershell",
                "Write-Host $env:Path",
                vec![
                    ("Write-Host", Tone::Selector),
                    ("$env:Path", Tone::Property),
                ],
            ),
            (
                "dockerfile",
                "COPY --from=base src dest",
                vec![("COPY", Tone::Keyword)],
            ),
        ] {
            let spans = highlights(RowMode::Lex(Mode::from_label(language)), source);
            let actual = spans
                .iter()
                .map(|(bytes, tone)| (&source[bytes.clone()], *tone))
                .collect::<Vec<_>>();
            for token in expected {
                assert!(
                    actual.contains(&token),
                    "{language}: missing {token:?} in {actual:?}"
                );
            }
        }
    }
}
