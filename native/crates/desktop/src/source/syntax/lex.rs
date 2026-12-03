use std::ops::Range;

use super::{Mode, Tone};

type Spans = Vec<(Range<usize>, Tone)>;

pub(super) fn code(mode: Mode, text: &str) -> Spans {
    match mode {
        Mode::Web => markup(text),
        Mode::Css => css(text),
        _ => words(mode, text),
    }
}

fn words(mode: Mode, text: &str) -> Spans {
    let mut spans = Vec::new();
    let mut at = 0;
    let first_word = text.len() - text.trim_start().len();
    let mut declaration = false;
    let data = matches!(mode, Mode::Data | Mode::Yaml | Mode::Config);
    let diagrams = matches!(mode, Mode::Mermaid | Mode::PlantUml);
    let slash_comments = matches!(
        mode,
        Mode::JavaScript | Mode::Data | Mode::Swift | Mode::Kotlin | Mode::Dart
    );
    while at < text.len() {
        let tail = &text[at..];
        let c = tail.chars().next().unwrap();
        let comment = match mode {
            Mode::Python | Mode::PowerShell | Mode::Dockerfile => c == '#',
            Mode::Config => matches!(c, '#' | ';'),
            Mode::Yaml => c == '#' && (at == 0 || text.as_bytes()[at - 1].is_ascii_whitespace()),
            Mode::Mermaid => tail.starts_with("%%") && !tail.starts_with("%%{"),
            Mode::PlantUml => c == '\'' || tail.starts_with("/'"),
            _ if slash_comments => tail.starts_with("//"),
            _ => false,
        };
        if comment {
            spans.push((at..text.len(), Tone::Comment));
            break;
        }
        let special = match mode {
            _ if slash_comments && tail.starts_with("/*") => {
                Some((through(tail, 2, "*/"), Tone::Comment))
            }
            Mode::PowerShell if c == '$' => {
                Some((1 + name_bytes(&tail[1..], "_:"), Tone::Property))
            }
            Mode::PowerShell if tail.starts_with("<#") => {
                Some((through(tail, 2, "#>"), Tone::Comment))
            }
            Mode::Config if c == '[' && at == first_word => {
                Some((through(tail, 1, "]"), Tone::Selector))
            }
            Mode::Mermaid | Mode::PlantUml => diagram_token(mode, tail),
            Mode::Yaml if matches!(c, '&' | '*' | '!') => {
                Some((1 + name_bytes(&tail[1..], "-!."), Tone::Property))
            }
            Mode::Yaml if tail.starts_with("---") || tail.starts_with("...") => {
                Some((3, Tone::Marker))
            }
            Mode::Python if c == '@' => Some((1 + name_bytes(&tail[1..], "."), Tone::Property)),
            _ => None,
        };
        let (length, tone) = special.unwrap_or_else(|| match c {
            '"' | '\'' | '`' => {
                let len = quoted(tail, c);
                let role = if field_name(mode, &tail[len..], true) {
                    Tone::Property
                } else {
                    Tone::String
                };
                (len, role)
            }
            c if c.is_ascii_digit()
                || (data && c == '-' && tail.as_bytes().get(1).is_some_and(u8::is_ascii_digit)) =>
            {
                (number_bytes(tail), Tone::Number)
            }
            c if c.is_alphabetic() || c == '_' || (mode == Mode::JavaScript && c == '$') => {
                let punctuation = if matches!(
                    mode,
                    Mode::Yaml | Mode::Mermaid | Mode::Config | Mode::PowerShell
                ) {
                    "-_"
                } else {
                    "_$"
                };
                let len = name_bytes(tail, punctuation);
                let word = &tail[..len];
                let role = if declaration {
                    Tone::Selector
                } else if mode == Mode::Python && matches!(word, "len" | "print" | "sum" | "int" | "float" | "str" | "list" | "dict" | "set" | "tuple" | "range" | "min" | "max" | "enumerate" | "zip" | "sorted" | "abs" | "open" | "bool" | "type" | "isinstance") && tail[len..].trim_start().starts_with('(') {
                    Tone::Builtin
                } else if field_name(mode, &tail[len..], false) {
                    Tone::Property
                } else if keyword(mode, word) && (mode != Mode::Dockerfile || at == first_word) {
                    Tone::Keyword
                } else if mode == Mode::PowerShell && word.contains('-') {
                    Tone::Selector
                } else {
                    Tone::Plain
                };
                (len, role)
            }
            '~' if mode == Mode::Yaml => (1, Tone::Keyword),
            '|' | '>' if mode == Mode::Yaml => (1, Tone::Marker),
            '{' | '}' | '[' | ']' | '(' | ')' | ':' | ',' | '=' | ';' => (1, Tone::Marker),
            '|' | '<' | '>' if diagrams => (1, Tone::Marker),
            _ => (c.len_utf8(), Tone::Plain),
        });
        if !c.is_whitespace() {
            declaration = matches!((mode, &tail[..length]),
                (Mode::Python, "def" | "class") | (Mode::JavaScript, "function" | "class"));
        }
        push(&mut spans, at, length, tone);
        at += length;
    }
    spans
}

fn markup(text: &str) -> Spans {
    let mut spans = Vec::new();
    let mut at = 0;
    let mut tag = false;
    let mut name = false;
    while at < text.len() {
        let tail = &text[at..];
        let c = tail.chars().next().unwrap();
        let (length, tone) = match c {
            '<' if tail.starts_with("<!--") => (through(tail, 4, "-->"), Tone::Comment),
            '<' => {
                tag = true;
                name = true;
                (1, Tone::Marker)
            }
            '>' if tag => {
                tag = false;
                (1, Tone::Marker)
            }
            '/' | '?' | '!' | '=' if tag => (1, Tone::Marker),
            '"' | '\'' if tag => (quoted(tail, c), Tone::String),
            c if tag && c.is_alphanumeric() => {
                let length = name_bytes(tail, "_:-.");
                let tone = if std::mem::take(&mut name) {
                    Tone::Keyword
                } else {
                    Tone::Property
                };
                (length, tone)
            }
            _ => (c.len_utf8(), Tone::Plain),
        };
        push(&mut spans, at, length, tone);
        at += length;
    }
    spans
}

fn css(text: &str) -> Spans {
    let mut spans = Vec::new();
    let mut at = 0;
    let rule = text
        .split_once('{')
        .is_some_and(|(head, _)| !head.contains([';', '"', '\'']));
    let mut selector = rule || text.trim_start().starts_with(['.', '#', '[', ':', '@']);
    let mut values = false;
    while at < text.len() {
        let tail = &text[at..];
        let c = tail.chars().next().unwrap();
        let (length, tone) = match c {
            '/' if tail.starts_with("/*") => (through(tail, 2, "*/"), Tone::Comment),
            '"' | '\'' => (quoted(tail, c), Tone::String),
            '{' => {
                selector = false;
                values = false;
                (1, Tone::Marker)
            }
            '}' | ';' => {
                selector = c == '}';
                values = false;
                (1, Tone::Marker)
            }
            ':' if !selector => {
                values = true;
                (1, Tone::Marker)
            }
            '@' | '!' => (1 + name_bytes(&tail[1..], "-_"), Tone::Keyword),
            '.' | '#' | ':' if selector => (1 + name_bytes(&tail[1..], "-_"), Tone::Selector),
            '#' if values => (1 + name_bytes(&tail[1..], ""), Tone::Number),
            c if c.is_ascii_digit() => (number_bytes(tail), Tone::Number),
            c if c.is_alphabetic() || matches!(c, '-' | '_') => {
                let length = name_bytes(tail, "-_");
                let tone = if selector {
                    Tone::Selector
                } else if before_colon(&tail[length..]) || tail.starts_with("--") {
                    Tone::Property
                } else if values {
                    Tone::String
                } else {
                    Tone::Plain
                };
                (length, tone)
            }
            '*' | '&' if selector => (1, Tone::Selector),
            '(' | ')' | '[' | ']' | ',' | '>' | '+' | '~' => (1, Tone::Marker),
            _ => (c.len_utf8(), Tone::Plain),
        };
        push(&mut spans, at, length, tone);
        at += length;
    }
    spans
}

fn diagram_token(mode: Mode, tail: &str) -> Option<(usize, Tone)> {
    if mode == Mode::PlantUml && tail.starts_with('@') {
        return Some((1 + name_bytes(&tail[1..], "_"), Tone::Keyword));
    }
    if mode == Mode::PlantUml && tail.starts_with('#') {
        return Some((1 + name_bytes(&tail[1..], "_"), Tone::String));
    }
    if tail.starts_with("%%{") || tail.starts_with("}%%") {
        return Some((3, Tone::Marker));
    }
    let arrows: &[&str] = if mode == Mode::Mermaid {
        &[
            "<-->", "-->>", "-.->", "--->", "===>", "--x", "--o", "-->", "==>", "->>", "->", "---",
        ]
    } else {
        &[
            "<|--", "--|>", "<-->", "<|-", "-|>", "<--", "-->", "..>", "<..", "o--", "*--", "--o",
            "--*", "->", "<-", "<<", ">>",
        ]
    };
    arrows
        .iter()
        .find(|&&arrow| tail.starts_with(arrow))
        .map(|arrow| (arrow.len(), Tone::Keyword))
}

fn keyword(mode: Mode, word: &str) -> bool {
    match mode {
        Mode::Data => matches!(word, "true" | "false" | "null"),
        Mode::Yaml | Mode::Config => contains_folded(&["true", "false", "null"], word),
        Mode::Dockerfile => contains_folded(
            &[
                "ADD",
                "ARG",
                "CMD",
                "COPY",
                "ENTRYPOINT",
                "ENV",
                "EXPOSE",
                "FROM",
                "HEALTHCHECK",
                "LABEL",
                "ONBUILD",
                "RUN",
                "SHELL",
                "STOPSIGNAL",
                "USER",
                "VOLUME",
                "WORKDIR",
            ],
            word,
        ),
        Mode::PowerShell => contains_folded(
            &[
                "begin",
                "break",
                "catch",
                "class",
                "continue",
                "data",
                "do",
                "dynamicparam",
                "else",
                "elseif",
                "end",
                "enum",
                "exit",
                "filter",
                "finally",
                "for",
                "foreach",
                "function",
                "if",
                "in",
                "param",
                "process",
                "return",
                "switch",
                "throw",
                "trap",
                "try",
                "using",
                "while",
            ],
            word,
        ),
        Mode::Swift => matches!(
            word,
            "actor"
                | "as"
                | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "continue"
                | "default"
                | "defer"
                | "do"
                | "else"
                | "enum"
                | "extension"
                | "false"
                | "for"
                | "func"
                | "guard"
                | "if"
                | "import"
                | "in"
                | "init"
                | "let"
                | "nil"
                | "private"
                | "protocol"
                | "public"
                | "return"
                | "static"
                | "struct"
                | "switch"
                | "throw"
                | "throws"
                | "true"
                | "try"
                | "typealias"
                | "var"
                | "where"
                | "while"
        ),
        Mode::Kotlin => matches!(
            word,
            "as" | "break"
                | "catch"
                | "class"
                | "companion"
                | "continue"
                | "data"
                | "do"
                | "else"
                | "false"
                | "finally"
                | "for"
                | "fun"
                | "if"
                | "import"
                | "in"
                | "interface"
                | "is"
                | "null"
                | "object"
                | "package"
                | "private"
                | "public"
                | "return"
                | "sealed"
                | "suspend"
                | "throw"
                | "true"
                | "try"
                | "typealias"
                | "val"
                | "var"
                | "when"
                | "while"
        ),
        Mode::Dart => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "default"
                | "do"
                | "else"
                | "enum"
                | "extends"
                | "false"
                | "final"
                | "finally"
                | "for"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "is"
                | "late"
                | "library"
                | "mixin"
                | "new"
                | "null"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typedef"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        ),
        Mode::JavaScript => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "null"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
                | "with"
                | "yield"
        ),
        Mode::Python => matches!(
            word,
            "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "case"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "False"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "match"
                | "None"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "self"
                | "True"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        Mode::Mermaid => matches!(
            word,
            "flowchart"
                | "graph"
                | "TB"
                | "TD"
                | "BT"
                | "RL"
                | "LR"
                | "sequenceDiagram"
                | "classDiagram"
                | "stateDiagram"
                | "stateDiagram-v2"
                | "erDiagram"
                | "gantt"
                | "journey"
                | "pie"
                | "mindmap"
                | "timeline"
                | "gitGraph"
                | "subgraph"
                | "direction"
                | "end"
                | "participant"
                | "actor"
                | "as"
                | "class"
                | "classDef"
                | "style"
                | "linkStyle"
                | "click"
                | "title"
                | "section"
                | "dateFormat"
                | "axisFormat"
                | "activate"
                | "deactivate"
                | "loop"
                | "alt"
                | "else"
                | "opt"
                | "par"
                | "and"
                | "rect"
                | "note"
                | "Note"
                | "over"
                | "of"
        ),
        Mode::PlantUml => matches!(
            word,
            "actor"
                | "agent"
                | "artifact"
                | "boundary"
                | "card"
                | "class"
                | "cloud"
                | "component"
                | "control"
                | "database"
                | "entity"
                | "enum"
                | "folder"
                | "frame"
                | "interface"
                | "node"
                | "package"
                | "participant"
                | "queue"
                | "rectangle"
                | "state"
                | "usecase"
                | "as"
                | "extends"
                | "implements"
                | "skinparam"
                | "title"
                | "legend"
                | "header"
                | "footer"
                | "note"
                | "left"
                | "right"
                | "of"
                | "end"
                | "activate"
                | "deactivate"
                | "alt"
                | "else"
                | "loop"
                | "opt"
                | "par"
                | "autonumber"
                | "hide"
                | "show"
        ),
        _ => false,
    }
}

fn before_colon(tail: &str) -> bool {
    tail.trim_start_matches([' ', '\t']).starts_with(':')
}

fn field_name(mode: Mode, tail: &str, quoted: bool) -> bool {
    match mode {
        Mode::Data if quoted => before_colon(tail),
        Mode::Yaml => before_colon(tail),
        Mode::Config => tail.trim_start_matches([' ', '\t']).starts_with('='),
        _ => false,
    }
}

fn contains_folded(words: &[&str], word: &str) -> bool {
    words
        .iter()
        .any(|candidate| word.eq_ignore_ascii_case(candidate))
}

fn name_bytes(tail: &str, punctuation: &str) -> usize {
    tail.chars()
        .take_while(|c| c.is_alphanumeric() || punctuation.contains(*c))
        .map(char::len_utf8)
        .sum()
}

fn number_bytes(tail: &str) -> usize {
    let mut previous = b'e'; // A leading sign is already confirmed by the caller.
    tail.bytes()
        .take_while(|&byte| {
            let numeric = byte.is_ascii_alphanumeric()
                || b"._%".contains(&byte)
                || (matches!(previous, b'e' | b'E') && b"+-".contains(&byte));
            previous = byte;
            numeric
        })
        .count()
}

fn quoted(tail: &str, quote: char) -> usize {
    let mut escaped = false;
    for (byte, c) in tail[quote.len_utf8()..].char_indices() {
        if c == quote && !escaped {
            return byte + quote.len_utf8() * 2;
        }
        escaped = c == '\\' && !escaped;
    }
    tail.len()
}

fn through(tail: &str, start: usize, terminator: &str) -> usize {
    tail[start..]
        .find(terminator)
        .map_or(tail.len(), |end| start + end + terminator.len())
}

fn push(spans: &mut Spans, start: usize, length: usize, tone: Tone) {
    debug_assert_ne!(length, 0);
    if tone != Tone::Plain {
        spans.push((start..start + length, tone));
    }
}
