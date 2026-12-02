use super::{Destination, DestinationKind as Kind, preview};
use cpui::Waker;
use regex::Regex;
use ropey::Rope;
use std::{
    borrow::Cow,
    sync::{
        LazyLock,
        mpsc::{Receiver, TryRecvError, channel},
    },
};

const MAX_CHARS: usize = 120_000;
const MAX_SYMBOLS: usize = 1_000;
const MAX_LABEL: usize = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Language {
    JavaScript,
    Python,
    Cpp,
    Json,
    Yaml,
    Markup,
    Matlab,
    Ini,
    Toml,
}

impl Language {
    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "javascript" | "typescript" => Self::JavaScript,
            "python" => Self::Python,
            "c" | "cpp" => Self::Cpp,
            "json" => Self::Json,
            "yaml" | "infographic" => Self::Yaml,
            "html" | "xml" => Self::Markup,
            "matlab" => Self::Matlab,
            "ini" => Self::Ini,
            "toml" => Self::Toml,
            _ => return None,
        })
    }

    fn patterns(self) -> &'static [(Kind, Regex)] {
        fn compile(patterns: &[(Kind, &str)]) -> Vec<(Kind, Regex)> {
            patterns
                .iter()
                .map(|&(kind, pattern)| (kind, Regex::new(pattern).expect("symbol pattern")))
                .collect()
        }
        use Kind::*;
        type Patterns = LazyLock<Vec<(Kind, Regex)>>;
        static JS: Patterns = LazyLock::new(|| {
            compile(&[
                (
                    Function,
                    r"^\s*(?:(?:export|default|declare|async)\s+)*function\s*\*?\s*(?<name>[$_\p{XID_Start}][$_\p{XID_Continue}]*)",
                ),
                (
                    Function,
                    r"^\s*export\s+(?<name>default)\s+(?:async\s+)?function\s*\*?\s*\(",
                ),
                (
                    Function,
                    r"^\s*(?:(?:export|declare)\s+)*(?:const|let|var)\s+(?<name>[$_\p{XID_Start}][$_\p{XID_Continue}]*)[^=]*=\s*(?:async\s+)?(?:function\b|(?:\([^)]*\)|[$_\p{XID_Start}][$_\p{XID_Continue}]*)(?:\s*:[^=>]+)?\s*=>)",
                ),
                (
                    Function,
                    r"^\s*(?:(?:public|private|protected|static|async|get|set|override)\s+)*(?<name>#?[$_\p{XID_Start}][$_\p{XID_Continue}]*)\s*\([^)]*\)\s*(?::[^{}]+)?\{",
                ),
                (
                    Class,
                    r"^\s*(?:(?:export|default|declare|abstract)\s+)*class\s+(?<name>[$_\p{XID_Start}][$_\p{XID_Continue}]*)",
                ),
                (Class, r"^\s*export\s+(?<name>default)\s+class\s*\{"),
                (
                    Class,
                    r"^\s*(?:export\s+)?(?:const|let|var)\s+(?<name>[$_\p{XID_Start}][$_\p{XID_Continue}]*)\s*=\s*class\b",
                ),
                (
                    Type,
                    r"^\s*(?:(?:export|default|declare|const)\s+)*(?:enum|interface|type)\s+(?<name>[$_\p{XID_Start}][$_\p{XID_Continue}]*)",
                ),
            ])
        });
        static PYTHON: Patterns = LazyLock::new(|| {
            compile(&[
                (
                    Function,
                    r"^\s*(?:async\s+)?def\s+(?<name>[_\p{XID_Start}]\p{XID_Continue}*)\s*(?:\[|\()",
                ),
                (
                    Class,
                    r"^\s*class\s+(?<name>[_\p{XID_Start}]\p{XID_Continue}*)\s*(?:\[|\(|:)",
                ),
            ])
        });
        static CPP: Patterns = LazyLock::new(|| {
            compile(&[
                (
                    Class,
                    r"^\s*(?:class|struct|union)\s+(?<name>[A-Za-z_]\w*)\s*(?:final\s*)?(?:[:{]|$)",
                ),
                (
                    Function,
                    r"^\s*(?:[A-Za-z_][\w:<>&*]*[ \t*&]+)*(?<name>(?:[A-Za-z_]\w*::)*~?[A-Za-z_]\w*)\s*\([^;]*\)\s*(?:const\s*)?(?:noexcept\s*)?(?:\{|$)",
                ),
            ])
        });
        static JSON: Patterns =
            LazyLock::new(|| compile(&[(Key, r#"(?<name>"(?:[^"\\]|\\.)*")"#)]));
        static YAML: Patterns = LazyLock::new(|| {
            compile(&[(
                Key,
                r#"^\s*(?:-\s+)?(?<name>"(?:[^"\\]|\\.)*"|'(?:[^']|'')*'|[^#\s:'"\[\]{},][^:#]*?)\s*:(?:\s|$)"#,
            )])
        });
        static MARKUP: Patterns = LazyLock::new(|| {
            compile(&[(
                Element,
                r#"(?i)(?:^|[\s<])(?:xml:)?id\s*=\s*(?<name>"[^"]*"|'[^']*'|[^\s"'=<>]+)"#,
            )])
        });
        static MATLAB: Patterns = LazyLock::new(|| {
            compile(&[
                (
                    Function,
                    r"^\s*function\s+(?:(?:\[[^\]]*\]|\w+)\s*=\s*)?(?<name>[A-Za-z]\w*)\s*(?:\(|%|$)",
                ),
                (
                    Class,
                    r"^\s*classdef\s+(?:\([^)]*\)\s*)?(?<name>[A-Za-z]\w*)\b",
                ),
            ])
        });
        static INI: Patterns = LazyLock::new(|| {
            compile(&[(Section, r"^\s*\[\s*(?<name>[^\]]+?)\s*\]\s*(?:[;#].*)?$")])
        });
        static TOML: Patterns = LazyLock::new(|| {
            compile(&[(
                Section,
                r"^\s*(?:\[\[\s*(?<array>[^\]]+?)\s*\]\]|\[\s*(?<name>[^\]]+?)\s*\])\s*(?:#.*)?$",
            )])
        });
        match self {
            Self::JavaScript => &JS,
            Self::Python => &PYTHON,
            Self::Cpp => &CPP,
            Self::Json => &JSON,
            Self::Yaml => &YAML,
            Self::Markup => &MARKUP,
            Self::Matlab => &MATLAB,
            Self::Ini => &INI,
            Self::Toml => &TOML,
        }
    }
}

pub(crate) struct Symbols {
    pub hits: Vec<Destination>,
    pub limited: bool,
}

enum Job {
    Pending(Receiver<Symbols>),
    Ready(Symbols),
    Failed,
}

#[derive(Default)]
pub(crate) struct Index(Option<((u64, Language), Job)>);

impl Index {
    pub fn update(&mut self, version: u64, language: Language, source: &Rope, waker: Waker) {
        let key = (version, language);
        if !self.0.as_ref().is_some_and(|(indexed, _)| *indexed == key) {
            let (sender, receiver) = channel();
            let snapshot = source.clone();
            let started = std::thread::Builder::new()
                .name("document-symbols".into())
                .spawn(move || {
                    let result = collect(&snapshot, language);
                    if sender.send(result).is_ok() {
                        waker.wake();
                    }
                });
            let job = if started.is_ok() {
                Job::Pending(receiver)
            } else {
                Job::Failed
            };
            self.0 = Some((key, job));
        }
        if let Some((_, job @ Job::Pending(_))) = &mut self.0 {
            let Job::Pending(receiver) = job else {
                unreachable!()
            };
            match receiver.try_recv() {
                Ok(symbols) => *job = Job::Ready(symbols),
                Err(TryRecvError::Disconnected) => *job = Job::Failed,
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    pub fn read(&self) -> Result<Option<&Symbols>, ()> {
        match &self.0 {
            Some((_, Job::Ready(symbols))) => Ok(Some(symbols)),
            Some((_, Job::Failed)) => Err(()),
            _ => Ok(None),
        }
    }
}

fn collect(source: &Rope, language: Language) -> Symbols {
    let end = source.len_chars().min(MAX_CHARS);
    // A truncated final line can otherwise turn a partial declaration into a result.
    let limited = source.len_chars() > end;
    let line_limit = if limited {
        source.char_to_line(end)
    } else {
        source.len_lines()
    };
    let prefix = source.slice(..end);
    let mut result = Symbols {
        hits: Vec::new(),
        limited,
    };
    let mut offset = 0;
    let mut tokens = Comments::default();
    for (line, text) in prefix.lines().take(line_limit).enumerate() {
        let row: Cow<'_, str> = text.into();
        let code = tokens.code(language, row.trim_end_matches(['\r', '\n']));
        for (kind, pattern) in language.patterns() {
            for capture in pattern.captures_iter(&code) {
                let Some(name) = capture.name("name").or_else(|| capture.name("array")) else {
                    continue;
                };
                if name.len() > MAX_LABEL {
                    continue;
                }
                let name_text = name.as_str();
                if matches!(kind, Kind::Function)
                    && matches!(
                        name_text,
                        "if" | "else" | "for" | "while" | "switch" | "catch" | "with" | "return"
                    )
                {
                    continue;
                }
                let label = match language {
                    Language::Json => {
                        if !code[name.end()..].trim_start().starts_with(':') {
                            continue;
                        }
                        match serde_json::from_str::<String>(name_text) {
                            Ok(label) => label,
                            Err(_) => continue,
                        }
                    }
                    Language::Markup => format!("#{}", name_text.trim_matches(['\'', '"'])),
                    Language::Yaml => name_text.trim_matches(['\'', '"']).to_owned(),
                    _ => name_text.to_owned(),
                };
                if label.is_empty() || label == "#" {
                    continue;
                }
                if result.hits.len() == MAX_SYMBOLS {
                    result.limited = true;
                    return result;
                }
                let at = offset + name.start();
                result.hits.push(Destination {
                    kind: *kind,
                    label,
                    range: at..at,
                    line: Some(line + 1),
                    preview: preview(row.trim()),
                });
            }
        }
        offset += row.len();
    }
    result
}

#[derive(Default)]
struct Comments {
    close: Option<&'static str>,
}

impl Comments {
    fn code<'a>(&mut self, language: Language, row: &'a str) -> Cow<'a, str> {
        let delimiters: &[(&str, &str)] = match language {
            Language::JavaScript | Language::Cpp => &[("/*", "*/")],
            Language::Python => &[("\"\"\"", "\"\"\""), ("'''", "'''")],
            Language::Markup => &[("<!--", "-->")],
            Language::Matlab => &[("%{", "%}")],
            _ => return row.into(),
        };
        if language == Language::Matlab {
            let line = row.trim();
            if self.close == Some(line) {
                self.close = None;
                return "".into();
            }
            if line == "%{" {
                self.close = Some("%}");
            }
            return if self.close.is_some() {
                "".into()
            } else {
                row.into()
            };
        }
        let mut code = None;
        let mut at = 0;
        while at < row.len() {
            let rest = &row[at..];
            if let Some(close) = self.close {
                let end = rest.find(close).map(|end| at + end + close.len());
                let end_of_comment = end.unwrap_or(row.len());
                let buffer = code.get_or_insert_with(|| row.as_bytes().to_vec());
                buffer[at..end_of_comment].fill(b' ');
                at = end_of_comment;
                if end.is_some() {
                    self.close = None;
                }
                continue;
            }
            if rest.starts_with("//") && matches!(language, Language::JavaScript | Language::Cpp)
                || rest.starts_with('#') && language == Language::Python
            {
                let buffer = code.get_or_insert_with(|| row.as_bytes().to_vec());
                buffer[at..].fill(b' ');
                break;
            }
            if let Some(&(open, close)) = delimiters.iter().find(|(open, _)| rest.starts_with(open))
            {
                let buffer = code.get_or_insert_with(|| row.as_bytes().to_vec());
                buffer[at..at + open.len()].fill(b' ');
                self.close = Some(close);
                at += open.len();
                continue;
            }
            let ch = rest.chars().next().expect("nonempty line");
            at += ch.len_utf8();
            if matches!(ch, '"' | '\'' | '\x60') {
                let mut escaped = false;
                for current in row[at..].chars() {
                    at += current.len_utf8();
                    if current == ch && !escaped {
                        break;
                    }
                    escaped = !escaped && current == '\\';
                }
            }
        }
        code.map_or_else(
            || row.into(),
            |bytes| {
                String::from_utf8(bytes)
                    .expect("comments replaced at UTF-8 boundaries")
                    .into()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_declarations_and_config_keys_at_their_utf8_positions() {
        for (language, input, labels) in [
            (
                Language::Python,
                "# 测试\nclass 类型:\n    async def 运行(x):\n        return x\n",
                vec!["类型", "运行"],
            ),
            (
                Language::JavaScript,
                "/*\nfunction ignored() {}\n*/\nexport const start = (x) => x;\nclass Example {\n run() {\n if (yes) {\n",
                vec!["start", "Example", "run"],
            ),
            (
                Language::Cpp,
                "struct record {\n};\nint launch() {\n",
                vec!["record", "launch"],
            ),
            (
                Language::Json,
                "{\"键\": {\"escaped\\u00e9\": 1}}",
                vec!["键", "escapedé"],
            ),
            (
                Language::Yaml,
                "configs:\n  'other kind': true\n  # missing: 1\n",
                vec!["configs", "other kind"],
            ),
            (
                Language::Toml,
                "# test\n[[ packages ]]\n[config.core] # comment",
                vec!["packages", "config.core"],
            ),
            (Language::Ini, " [code] ; section\n", vec!["code"]),
            (
                Language::Markup,
                "<!-- <a id='fake'> -->\n<p xml:id='位置' />",
                vec!["#位置"],
            ),
            (
                Language::Matlab,
                "%{\nfunction fake()\n%}\nfunction [a, b] = run(x)\n",
                vec!["run"],
            ),
        ] {
            let index = collect(&Rope::from_str(input), language);
            assert_eq!(
                index
                    .hits
                    .iter()
                    .map(|hit| hit.label.as_str())
                    .collect::<Vec<_>>(),
                labels
            );
            for hit in &index.hits {
                assert!(input.is_char_boundary(hit.range.start));
                assert_eq!(
                    hit.line,
                    Some(
                        input[..hit.range.start].lines().count()
                            + usize::from(
                                hit.range.start == 0 || input[..hit.range.start].ends_with('\n')
                            )
                    )
                );
            }
        }
    }

    #[test]
    fn index_stops_at_a_large_document_boundary() {
        let source = format!(
            "def first(): pass\n{}\ndef hidden(): pass\n",
            "#".repeat(MAX_CHARS)
        );
        let index = collect(&Rope::from_str(&source), Language::Python);
        assert!(index.limited);
        assert_eq!(index.hits.len(), 1);
        assert_eq!(index.hits[0].label, "first");
    }
}
