use std::{
    collections::BTreeMap,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use cpui::Waker;
use ropey::{Rope, RopeSlice};

const LONG_LINE: usize = 400;
const SCAN_BATCH: usize = 2048;
const MAX_SOURCE: usize = 192 * 1024;
const MAX_BREAKS: usize = 2500;

pub(super) fn eligible(line: RopeSlice<'_>) -> bool {
    let units = line.len_utf16_cu();
    if units < LONG_LINE || units >= LONG_LINE + 2 {
        return units >= LONG_LINE;
    }
    let end = line.len_chars();
    let endings = (end - 2..end)
        .rev()
        .take_while(|&i| matches!(line.char(i), '\r' | '\n'))
        .count();
    units - endings >= LONG_LINE
}

#[derive(Clone, Copy)]
pub(super) struct Break {
    pub byte: usize,
    pub columns: u8,
}

type Plan = BTreeMap<usize, Vec<Break>>;

#[derive(Default)]
pub(super) struct Reading {
    next: usize,
    first_long: Option<usize>,
    active: bool,
    epoch: u64,
    plan: Plan,
    pending: Option<Receiver<Plan>>,
}

impl Reading {
    pub fn available(&self) -> bool {
        self.first_long.is_some()
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn structured(&self) -> bool {
        !self.plan.is_empty()
    }

    pub fn breaks(&self, line: usize) -> &[Break] {
        self.plan.get(&line).map_or(&[], Vec::as_slice)
    }

    pub fn scan(&mut self, text: &Rope) -> bool {
        let Some(mut end) = self.next.checked_add(SCAN_BATCH) else {
            return false;
        };
        end = end.min(text.len_lines());
        if self.first_long.is_some() || self.next >= end || text.len_utf16_cu() < LONG_LINE {
            return false;
        }
        self.first_long = text
            .lines_at(self.next)
            .take(end - self.next)
            .position(eligible)
            .map(|offset| self.next + offset);
        self.next = end;
        self.first_long.is_some() || end < text.len_lines()
    }

    pub fn invalidate(&mut self, first: usize, text: &Rope) -> bool {
        let was_reading = self.active;
        self.stop();
        self.next = self.next.min(first);
        if self
            .first_long
            .is_some_and(|line| line > first || (line == first && !text.get_line(line).is_some_and(eligible)))
        {
            self.first_long = None;
        }
        was_reading
    }

    pub fn stop(&mut self) {
        if self.active {
            self.active = false;
            self.epoch += 1;
            self.plan.clear();
            self.pending = None;
        }
    }

    pub fn start(
        &mut self,
        text: &Rope,
        language: &str,
        caret_line: usize,
        waker: Waker,
    ) -> Option<usize> {
        let mut target = self.first_long?;
        if eligible(text.line(caret_line)) {
            target = caret_line;
        }
        self.active = true;
        self.epoch += 1;
        if let Some(kind) = Kind::for_language(language)
            && text.len_bytes() <= MAX_SOURCE
        {
            let snapshot = text.clone();
            let (send, receive) = channel();
            if std::thread::Builder::new()
                .name("noteboard-source-reading".into())
                .spawn(move || {
                    if send
                        .send(structure(&snapshot, kind).unwrap_or_default())
                        .is_ok()
                    {
                        waker.wake();
                    }
                })
                .is_ok()
            {
                self.pending = Some(receive);
            }
        }
        Some(target)
    }

    pub fn complete(&mut self) -> bool {
        match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(plan)) => {
                self.pending = None;
                if !plan.is_empty() {
                    self.plan = plan;
                    self.epoch += 1;
                    return true;
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.pending = None,
            _ => {}
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Script,
    Json,
    Css,
}

impl Kind {
    fn for_language(language: &str) -> Option<Self> {
        match language {
            "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" => Some(Self::Script),
            "json" => Some(Self::Json),
            "css" => Some(Self::Css),
            _ => None,
        }
    }
}

fn structure(text: &Rope, kind: Kind) -> Option<Plan> {
    if kind == Kind::Json {
        super::diagnostics::parse_json(&text.to_string()).ok()?;
    }
    let mut plan = BTreeMap::new();
    let mut remaining = MAX_BREAKS;
    for (number, line) in text.lines().enumerate().filter(|(_, line)| eligible(*line)) {
        let line = std::borrow::Cow::from(line);
        let breaks = line_breaks(line.trim_end_matches(['\r', '\n']), kind)?;
        remaining = remaining.checked_sub(breaks.len())?;
        if !breaks.is_empty() {
            plan.insert(number, breaks);
        }
    }
    Some(plan)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupKind {
    Top,
    Block,
    List,
    Paren,
}

struct Group {
    kind: GroupKind,
    close: u8,
    start: usize,
    end: usize,
    depth: usize,
}

fn line_breaks(text: &str, kind: Kind) -> Option<Vec<Break>> {
    let mut groups = vec![Group {
        kind: GroupKind::Top,
        close: 0,
        start: 0,
        end: text.len(),
        depth: 0,
    }];
    let mut open = vec![0];
    let mut marks = Vec::new();
    let mut at = 0;
    let mut expression = true;
    let mut last = 0;
    let mut after_block = false;
    let mut prior_keyword = "";
    let bytes = text.as_bytes();
    while let Some(&byte) = bytes.get(at) {
        if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let group = *open.last()?;
        let depth = groups[group].depth;
        let mut mark = |byte, depth: usize, group| {
            marks.push((
                Break {
                    byte,
                    columns: (2 * depth.min(12)) as u8,
                },
                group,
            ));
        };
        let tail = &text[at..];
        if after_block && (kind == Kind::Css || statement(tail)) && !matches!(byte, b'}' | b';') {
            mark(at, depth, group);
        }
        after_block = false;
        if tail.starts_with("/*") && kind != Kind::Json {
            at += 4 + tail[2..].find("*/")?;
            continue;
        }
        if kind == Kind::Script && tail.starts_with("//") {
            break;
        }
        if kind == Kind::Script
            && byte == b'<'
            && expression
            && bytes
                .get(at + 1)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'>')
        {
            // JSX needs a grammar with explicit element and text nodes.
            return None;
        }
        let start = at;
        match byte {
            b'`' if kind == Kind::Script => {
                at = template(bytes, at, 32)?;
                expression = false;
            }
            b'"' | b'\'' => {
                at = quoted(bytes, at, byte, false)?;
                expression = false;
            }
            b'/' if kind == Kind::Script && expression => {
                at = quoted(bytes, at, b'/', true)?;
                expression = false;
            }
            b'/' if kind == Kind::Script && last == b')' => return None,
            b'{' | b'[' | b'(' => {
                let bracket = match byte {
                    b'(' => GroupKind::Paren,
                    b'[' if kind == Kind::Css => GroupKind::Paren,
                    b'[' => GroupKind::List,
                    b'{' if kind == Kind::Json
                        || (kind == Kind::Script
                            && (b"=,:([".contains(&last) || prior_keyword == "return")) =>
                    {
                        GroupKind::List
                    }
                    _ => GroupKind::Block,
                };
                let close = match byte {
                    b'{' => b'}',
                    b'[' => b']',
                    _ => b')',
                };
                let next = groups.len();
                let child_depth = depth + usize::from(bracket != GroupKind::Paren);
                groups.push(Group {
                    kind: bracket,
                    close,
                    start: at,
                    end: 0,
                    depth: child_depth,
                });
                open.push(next);
                at += 1;
                if bracket != GroupKind::Paren {
                    mark(skip_space(bytes, at), child_depth, next);
                }
                expression = true;
            }
            b'}' | b']' | b')' => {
                let closed = &mut groups[group];
                if closed.close != byte {
                    return None;
                }
                if closed.kind != GroupKind::Paren {
                    mark(at, depth.saturating_sub(1), group);
                }
                closed.end = at + 1;
                after_block = closed.kind == GroupKind::Block;
                expression = after_block;
                open.pop();
                at += 1;
            }
            b';' if groups[group].kind != GroupKind::Paren => {
                at += 1;
                mark(skip_space(bytes, at), depth, group);
                expression = true;
            }
            b',' if kind == Kind::Json
                || (kind == Kind::Script && groups[group].kind == GroupKind::List) =>
            {
                at += 1;
                mark(skip_space(bytes, at), depth, group);
                expression = true;
            }
            b'\\' if kind == Kind::Css => {
                at += 1 + text[at + 1..].chars().next()?.len_utf8();
            }
            byte if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') => {
                at += tail
                    .bytes()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'))
                    .count();
                prior_keyword = &text[start..at];
                expression = matches!(
                    prior_keyword,
                    "return"
                        | "throw"
                        | "yield"
                        | "case"
                        | "typeof"
                        | "void"
                        | "delete"
                        | "in"
                        | "of"
                );
                last = b'w';
                continue;
            }
            b'+' | b'-' if bytes.get(at + 1) == Some(&byte) => {
                at += 2;
            }
            _ => {
                at += tail.chars().next()?.len_utf8();
                expression = b"=,:;!?+-*/%&|^~<>".contains(&byte);
            }
        }
        prior_keyword = "";
        last = byte;
        if marks.len() > MAX_BREAKS * 2 || open.len() > 128 {
            return None;
        }
    }
    if open.len() != 1 {
        return None;
    }
    let mut result = Vec::<Break>::new();
    for (mark, group) in marks {
        let group = &groups[group];
        let length = group.end - group.start;
        let allowed = match (kind, group.kind) {
            (Kind::Script, GroupKind::List) => length >= 60,
            (Kind::Script, GroupKind::Block) => length >= 12,
            (_, GroupKind::List | GroupKind::Block) => length > 2,
            _ => true,
        };
        if allowed && mark.byte < text.len() && result.last().is_none_or(|b| b.byte < mark.byte) {
            result.push(mark);
        }
    }
    (result.len() <= MAX_BREAKS).then_some(result)
}

fn statement(text: &str) -> bool {
    [
        "const", "let", "var", "function", "class", "return", "if", "for", "while", "switch",
        "try", "export", "import",
    ]
    .iter()
    .any(|word| {
        text.strip_prefix(word).is_some_and(|tail| {
            tail.starts_with(|c: char| c.is_whitespace() || c == '(' || c == '{')
        })
    })
}

fn skip_space(bytes: &[u8], at: usize) -> usize {
    at + bytes[at..]
        .iter()
        .take_while(|c| c.is_ascii_whitespace())
        .count()
}

fn quoted(bytes: &[u8], mut at: usize, quote: u8, regex: bool) -> Option<usize> {
    at += 1;
    let mut in_class = false;
    while let Some(&byte) = bytes.get(at) {
        at += 1;
        if byte == b'\\' {
            at += 1;
        } else if byte == quote && !in_class {
            return Some(at);
        } else if regex && matches!(byte, b'[' | b']') {
            in_class = byte == b'[';
        }
    }
    None
}

fn template(bytes: &[u8], mut at: usize, nested: usize) -> Option<usize> {
    let nested = nested.checked_sub(1)?;
    at += 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'`' => return Some(at + 1),
            b'\\' => at += 2,
            b'$' if bytes.get(at + 1) == Some(&b'{') => {
                at = interpolation(bytes, at + 2, nested)?;
            }
            _ => at += 1,
        }
    }
    None
}

fn interpolation(bytes: &[u8], mut at: usize, nested: usize) -> Option<usize> {
    let mut depth = 1;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' | b'\'' => at = quoted(bytes, at, byte, false)?,
            b'`' => at = template(bytes, at, nested)?,
            b'/' => return None, // Ambiguous division or regular expression.
            b'{' => {
                depth += 1;
                at += 1;
            }
            b'}' => {
                depth -= 1;
                at += 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => at += 1,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_edits_reindex_the_first_long_line_even_when_the_old_index_is_still_long() {
        let long = "x".repeat(LONG_LINE);
        let original = Rope::from_str(&format!("a\nb\n{long}\n{long}"));
        let mut reading = Reading::default();
        reading.scan(&original);
        assert_eq!(reading.first_long, Some(2));
        let mut changed = original;
        changed.remove(0..2);
        reading.invalidate(0, &changed);
        reading.scan(&changed);
        assert_eq!(reading.first_long, Some(1));
    }

    #[test]
    fn long_line_reading_respects_token_boundaries_in_scripts_data_and_styles() {
        for (kind, text, opaque, next) in [
            (
                Kind::Script,
                "const x=/[;{}]/;const y=';{}';for(let i=0;i<4;i++){console.log(i);run(i);}",
                "/[;{}]/",
                "const y",
            ),
            (
                Kind::Json,
                r#"{"items":["值;{}",123,456],"done":true}"#,
                "\"值;{}\"",
                "\"done\"",
            ),
            (
                Kind::Css,
                "a{background:url(data:image/png;base64,abc);color:blue;}b{color:red;}",
                "url(data:image/png;base64,abc)",
                "color:blue",
            ),
        ] {
            let breaks = line_breaks(text, kind).unwrap();
            let start = text.find(opaque).unwrap();
            assert!(
                breaks
                    .iter()
                    .all(|mark| mark.byte <= start || mark.byte >= start + opaque.len())
            );
            assert!(
                breaks
                    .iter()
                    .any(|mark| mark.byte == text.find(next).unwrap())
            );
            assert!(breaks.iter().any(|mark| mark.columns == 2));
            assert!(breaks.windows(2).all(|pair| pair[0].byte < pair[1].byte));
        }
        assert!(line_breaks("const x = <p>w;orld</p>;", Kind::Script).is_none());
        let template = "const x=`before ${m(`nested;${name}`)}`;const y=2;";
        let breaks = line_breaks(template, Kind::Script).unwrap();
        assert_eq!(breaks.len(), 1);
        assert_eq!(breaks[0].byte, template.find("const y").unwrap());
    }

    #[test]
    fn long_line_reading_falls_back_for_large_sources_and_utf16_threshold() {
        assert!(!eligible(
            Rope::from_str(&format!("{}\r\n", "a".repeat(399))).line(0)
        ));
        assert!(eligible(
            Rope::from_str(&format!("{}\r\n", "😊".repeat(200))).line(0)
        ));
        let rope = Rope::from_str(&"let a = 3;".repeat(330_000));
        let mut reading = Reading::default();
        assert!(reading.scan(&rope));
        assert_eq!(
            reading.start(&rope, "javascript", 0, Waker::new(|| {})),
            Some(0)
        );
        assert!(reading.active());
        assert!(reading.pending.is_none());
        assert!(!reading.structured());
        assert!(reading.invalidate(0, &rope));
        assert!(!reading.active());
    }
}
