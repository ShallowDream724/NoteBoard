//! The drawing style of a Mermaid diagram, kept in its own source as front matter, so that the
//! editor, export and any other Mermaid renderer draw it the same way:
//!
//! ```text
//! ---
//! config:
//!   look: handDrawn
//! ---
//! flowchart LR
//! ```
//!
//! A diagram without a `look` uses the rounded style, which NoteBoard renders by default.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    Rounded,
    Classic,
    HandDrawn,
}

impl Look {
    pub(super) const ALL: [Look; 3] = [Look::Rounded, Look::Classic, Look::HandDrawn];

    pub(super) fn label(self) -> &'static str {
        match self {
            Look::Rounded => "圆角",
            Look::Classic => "经典",
            Look::HandDrawn => "手绘",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Look::Rounded => "默认，圆角与柔和配色",
            Look::Classic => "直角方框",
            Look::HandDrawn => "草图笔触",
        }
    }

    /// The value Mermaid reads, or `None` for the default.
    fn value(self) -> Option<&'static str> {
        match self {
            Look::Rounded => None,
            Look::Classic => Some("classic"),
            Look::HandDrawn => Some("handDrawn"),
        }
    }

    fn parse(value: &str) -> Look {
        match value.trim().trim_matches(['"', '\'']) {
            "classic" => Look::Classic,
            "handDrawn" => Look::HandDrawn,
            _ => Look::Rounded,
        }
    }
}

/// The front matter's lines and the byte where the diagram itself starts.
fn front_matter(source: &str) -> Option<(Vec<&str>, usize)> {
    let first = source.split_inclusive('\n').next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let mut at = first.len();
    let mut lines = Vec::new();
    for line in source[at..].split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == "---" {
            return Some((lines, at));
        }
        lines.push(line.trim_end_matches(['\r', '\n']));
    }
    None
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The `config:` line, the indentation of its keys and how many lines they span.
fn config_block(lines: &[&str]) -> Option<(usize, usize, usize)> {
    let config = lines.iter().position(|line| line.trim_end() == "config:")?;
    let base = indent(lines[config]);
    let span = lines[config + 1..]
        .iter()
        .take_while(|line| line.trim().is_empty() || indent(line) > base)
        .count();
    let child = lines[config + 1..config + 1 + span]
        .iter()
        .find(|line| !line.trim().is_empty())
        .map_or(base + 2, |line| indent(line));
    Some((config, child, span))
}

/// The `look` key directly under `config:`, as (line index, value).
fn look_line<'a>(lines: &[&'a str]) -> Option<(usize, &'a str)> {
    let (config, child, span) = config_block(lines)?;
    (config + 1..config + 1 + span)
        .find(|&i| indent(lines[i]) == child && lines[i].trim_start().starts_with("look:"))
        .map(|i| (i, lines[i].trim_start()["look:".len()..].trim()))
}

pub(super) fn look_of(source: &str) -> Look {
    front_matter(source)
        .and_then(|(lines, _)| look_line(&lines).map(|(_, value)| Look::parse(value)))
        .unwrap_or(Look::Rounded)
}

/// `source` drawn in `look`. The default leaves no trace: an emptied `config:` and empty front
/// matter are removed, so switching back restores the original text.
pub(super) fn with_look(source: &str, look: Look) -> String {
    let newline = if source.contains("\r\n") { "\r\n" } else { "\n" };
    let Some((mut lines, body)) = front_matter(source) else {
        return match look.value() {
            None => source.to_owned(),
            Some(value) => {
                format!("---{newline}config:{newline}  look: {value}{newline}---{newline}{source}")
            }
        };
    };
    let entry;
    match (look_line(&lines), look.value()) {
        (Some((index, _)), Some(value)) => {
            entry = format!("{}look: {value}", &lines[index][..indent(lines[index])]);
            lines[index] = &entry;
        }
        (Some((index, _)), None) => {
            lines.remove(index);
            if let Some((config, _, span)) = config_block(&lines)
                && lines[config + 1..config + 1 + span].iter().all(|line| line.trim().is_empty())
            {
                lines.remove(config);
            }
        }
        (None, Some(value)) => match config_block(&lines) {
            Some((config, child, _)) => {
                entry = format!("{}look: {value}", " ".repeat(child));
                lines.insert(config + 1, &entry);
            }
            None => {
                entry = format!("  look: {value}");
                lines.push("config:");
                lines.push(&entry);
            }
        },
        (None, None) => return source.to_owned(),
    }
    let rest = &source[body..];
    if lines.iter().all(|line| line.trim().is_empty()) {
        return rest.to_owned();
    }
    let mut out = format!("---{newline}");
    for line in lines {
        out.push_str(line);
        out.push_str(newline);
    }
    out.push_str("---");
    out.push_str(newline);
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: &str = "flowchart LR\n  A --> B\n";

    #[test]
    fn a_look_round_trips_through_front_matter() {
        assert_eq!(look_of(PLAIN), Look::Rounded);
        let drawn = with_look(PLAIN, Look::HandDrawn);
        assert_eq!(drawn, "---\nconfig:\n  look: handDrawn\n---\nflowchart LR\n  A --> B\n");
        assert_eq!(look_of(&drawn), Look::HandDrawn);
        let classic = with_look(&drawn, Look::Classic);
        assert_eq!(look_of(&classic), Look::Classic);
        assert_eq!(classic.matches("look:").count(), 1);
        assert_eq!(with_look(&classic, Look::Rounded), PLAIN);
        assert_eq!(with_look(PLAIN, Look::Rounded), PLAIN);
    }

    #[test]
    fn other_front_matter_and_line_endings_are_kept() {
        let titled = "---\ntitle: 流程\nconfig:\n    theme: forest\n---\nflowchart LR\n";
        let drawn = with_look(titled, Look::HandDrawn);
        assert_eq!(
            drawn,
            "---\ntitle: 流程\nconfig:\n    look: handDrawn\n    theme: forest\n---\nflowchart LR\n"
        );
        assert_eq!(look_of(&drawn), Look::HandDrawn);
        assert_eq!(with_look(&drawn, Look::Rounded), titled);

        let only_title = "---\ntitle: 流程\n---\nflowchart LR\n";
        let classic = with_look(only_title, Look::Classic);
        assert_eq!(classic, "---\ntitle: 流程\nconfig:\n  look: classic\n---\nflowchart LR\n");
        assert_eq!(with_look(&classic, Look::Rounded), only_title);

        let windows = "flowchart LR\r\n  A --> B\r\n";
        let drawn = with_look(windows, Look::Classic);
        assert!(drawn.starts_with("---\r\nconfig:\r\n  look: classic\r\n---\r\n"));
        assert_eq!(with_look(&drawn, Look::Rounded), windows);
    }

    #[test]
    fn an_unclosed_or_foreign_header_is_not_front_matter() {
        let unclosed = "---\nflowchart LR\n";
        assert_eq!(look_of(unclosed), Look::Rounded);
        assert!(with_look(unclosed, Look::Classic).ends_with(unclosed));
        let elsewhere = "---\nconfig:\n  themeVariables:\n    look: x\n  look: \"handDrawn\"\n---\nA\n";
        assert_eq!(look_of(elsewhere), Look::HandDrawn);
    }
}
