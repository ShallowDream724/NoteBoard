use std::{borrow::Cow, sync::LazyLock};

use regex::{Regex, RegexSet};
use ropey::Rope;

use super::{DELIMITER_LIMIT, Fence, Mode, fence_delimiter};

const SAMPLE_LIMIT: usize = 5_000;

pub(super) fn fence(text: &Rope, start: usize, fence: Fence) -> Mode {
    let mut sample = String::new();
    for row in text.lines_at(start) {
        if row.len_bytes() > (SAMPLE_LIMIT - sample.len()).max(DELIMITER_LIMIT) {
            return Mode::Plain;
        }
        let row = Cow::from(row);
        if row.len() <= DELIMITER_LIMIT
            && fence_delimiter(&row)
                .is_some_and(|(marker, count, rest)| fence.closes(marker, count, 0, rest))
        {
            break;
        }
        if row.len() > SAMPLE_LIMIT - sample.len() {
            return Mode::Plain;
        }
        sample.push_str(&row);
    }
    infer(&sample)
}

const HINTS: &[(&str, &str)] = &[
    (
        "python",
        r"(?m)^ *(?:(?:async +)?def +\w+\([^\n]*\)(?: *->[^\n:]+)? *:|class +\w+(?:\([^\n]*\))? *:|from +[.\w]+ +import +[\w*(]|import +[\w.]+ +as +\w+)",
    ),
    (
        "typescript",
        r"(?m)^ *(?:(?:export +)?type +\w+(?:<[^\n>]*>)? *=|(?:const|let|var) +[$\w]+ *: *[\w\[{][^=\n]*=)",
    ),
    (
        "go",
        r"(?m)^ *(?:package +main\s|func +(?:\([^\n]*\) +)?\w+\()",
    ),
    (
        "rust",
        r"(?m)^ *(?:(?:pub +)?(?:async +)?fn +\w+\(|use +(?:std|crate|super)::)",
    ),
    (
        "cpp",
        r"(?m)^ *(?:# *include *<(?:iostream|vector|string)>|(?:using +namespace +)?std::)",
    ),
    (
        "c",
        r"(?m)^ *# *include *<(?:stdio|stdlib|stdint|string)\.h>",
    ),
    (
        "java",
        r"(?m)^ *(?:import +java\.[\w.*]+;|public +static +void +main\(|System\.out\.print)",
    ),
    ("php", r"^<\?php\b"),
    (
        "sql",
        r"(?im)^ *(?:SELECT\s+(?:\*|DISTINCT\b)[^;]*?\s+FROM\s+\w|SELECT\s+[^;]+?\s+FROM\s+\w+\s*(?:WHERE\b|;)|INSERT\s+INTO\s+\w[^;]+?\s+VALUES\s*\(|CREATE\s+TABLE\s+\w+\s*\()",
    ),
    (
        "css",
        r"(?m)^ *(?:[.#:]?[\w-]+|\*)\s*\{\s*[\w-]+\s*:[^;{}]+;",
    ),
    (
        "mermaid",
        r"(?i)^(?:(?:flowchart|graph) +(?:TB|TD|BT|RL|LR)|sequenceDiagram|classDiagram|stateDiagram(?:-v2)?|erDiagram|journey|gantt)[ \t]*(?:\r?\n|$)",
    ),
    ("plantuml", r"(?i)^@start(?:uml|mindmap|wbs|gantt|salt)\b"),
];

static SIGNATURES: LazyLock<RegexSet> =
    LazyLock::new(|| RegexSet::new(HINTS.iter().map(|&(_, pattern)| pattern)).unwrap());
static SHEBANG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#![^\r\n]*[ /\t](python3?|node|bash|sh|zsh)(?:\s|$)").unwrap());
static JAVASCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^ *(?:(?:export +)?(?:const|let|var) +[$\w]+ *=|(?:export +)?(?:async +)?function +\w+\([^\n]*\) *\{|console\.(?:log|warn|error)\()").unwrap()
});

pub(super) fn infer(sample: &str) -> Mode {
    let source = sample.trim();
    if source.is_empty() {
        return Mode::Plain;
    }
    if let Some(shebang) = SHEBANG.captures(source) {
        return Mode::from_label(&shebang[1]);
    }
    if source.starts_with(['{', '['])
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(source)
        && match value {
            serde_json::Value::Object(fields) => !fields.is_empty(),
            serde_json::Value::Array(values) => {
                values.len() > 1
                    || values
                        .first()
                        .is_some_and(|v| v.is_object() || v.is_array())
            }
            _ => false,
        }
    {
        return Mode::Data;
    }
    if is_markup(source) {
        return Mode::Web;
    }
    let matches = SIGNATURES.matches(source);
    let javascript = JAVASCRIPT.is_match(source);
    let mut candidates = matches.iter();
    if let Some(index) = candidates.next() {
        let label = HINTS[index].0;
        return if candidates.next().is_none() && (!javascript || label == "typescript") {
            Mode::from_label(label)
        } else {
            Mode::Plain
        };
    }
    if javascript {
        return Mode::JavaScript;
    }
    Mode::Plain
}

fn is_markup(source: &str) -> bool {
    if source
        .get(..14)
        .is_some_and(|s| s.eq_ignore_ascii_case("<!doctype html"))
        || source.starts_with("<?xml ")
    {
        return true;
    }
    let Some(opening) = source.strip_prefix('<') else {
        return false;
    };
    if !opening.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let name_len = opening
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || b"_:.-".contains(b))
        .count();
    let (name, rest) = opening.split_at(name_len);
    if rest.ends_with("/>") && !rest.contains('<') {
        return true;
    }
    source.rsplit_once("</").is_some_and(|(_, tail)| {
        tail.strip_suffix('>')
            .is_some_and(|tail| tail.trim_end().eq_ignore_ascii_case(name))
    })
}
