use crate::{directives, markdown, positions, ty};
use base64::{
    Engine as _,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde_json::{Value, json};
use std::{borrow::Cow, ops::Range};

pub(super) const YELLOW_HIGHLIGHT: &str = "#fef08a";

pub(super) struct Command {
    pub(super) range: Range<usize>,
    name: String,
    parameter: String,
    groups: Vec<Range<usize>>,
}
pub(super) fn escaped(s: &[u8], mut p: usize) -> bool {
    let end = p;
    while p > 0 && s[p - 1] == b'\\' {
        p -= 1;
    }
    (end - p) % 2 == 1
}
fn close_group(source: &str, start: usize) -> Option<usize> {
    let s = source.as_bytes();
    let (open, close) = match s.get(start)? {
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 1usize;
    let mut p = start + 1;
    while p < s.len() {
        if s[p] == b'\n'
            && source
                .get(p + 1..)?
                .trim_start_matches(['\r', ' ', '\t'])
                .starts_with('\n')
        {
            return None;
        }
        if escaped(s, p) {
            p += 1;
            continue;
        }
        if matches!(s[p], b'\x60' | b'$') {
            let token = s[p];
            let width = s[p..].iter().take_while(|&&b| b == token).count();
            let mut q = p + width;
            let mut done = false;
            while q < s.len() && s[q] != b'\n' {
                if s[q] != token || escaped(s, q) {
                    q += 1;
                    continue;
                }
                let count = s[q..].iter().take_while(|&&b| b == token).count();
                q += count;
                if count == width {
                    p = q;
                    done = true;
                    break;
                }
            }
            if done {
                continue;
            }
        }
        if s[p] == b']' && s.get(p + 1) == Some(&b'(') && close != b']' {
            let mut q = p + 2;
            let mut d = 1usize;
            while q < s.len() && s[q] != b'\n' {
                if !escaped(s, q) {
                    if s[q] == b'(' {
                        d += 1;
                    } else if s[q] == b')' {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                }
                q += 1;
            }
            if d == 0 {
                p = q + 1;
                continue;
            }
        }
        if s[p] == open {
            depth += 1;
        }
        if s[p] == close {
            depth -= 1;
            if depth == 0 {
                return Some(p);
            }
        }
        p += 1;
    }
    None
}

fn command(s: &str, start: usize) -> Option<Command> {
    let raw = s.as_bytes();
    if raw.get(start) != Some(&b'\\') || escaped(raw, start) {
        return None;
    }
    let mut p = start + 1;
    if raw.get(p) == Some(&b'(') {
        let body = p + 1;
        p = body;
        while p + 1 < raw.len() && raw[p] != b'\n' {
            if raw[p] == b'\\' && raw[p + 1] == b')' && !escaped(raw, p) {
                return Some(Command {
                    range: start..p + 2,
                    name: "math".into(),
                    parameter: String::new(),
                    groups: std::iter::once(body..p).collect(),
                });
            }
            p += 1;
        }
        return None;
    }
    while raw.get(p).is_some_and(u8::is_ascii_alphabetic) {
        p += 1;
    }
    if p == start + 1 || !matches!(raw.get(p), Some(b'[' | b'{')) {
        return None;
    }
    let name = s[start + 1..p].to_ascii_lowercase();
    let parameter = if raw[p] == b'[' {
        let close = close_group(s, p)?;
        let v = s[p + 1..close].trim();
        p = close + 1;
        v
    } else {
        ""
    };
    let count = if name == "note" && parameter.is_empty() {
        2
    } else {
        1
    };
    let mut groups = vec![];
    for _ in 0..count {
        while matches!(raw.get(p), Some(b' ' | b'\t')) {
            p += 1;
        }
        if raw.get(p) != Some(&b'{') {
            return None;
        }
        let close = close_group(s, p)?;
        groups.push(p + 1..close);
        p = close + 1;
    }
    Some(Command {
        range: start..p,
        name,
        parameter: parameter.into(),
        groups,
    })
}

pub(super) fn local_note_body(source: &str) -> Option<Range<usize>> {
    let cmd = command(source, 0)?;
    if cmd.name != "note" || cmd.range.end != source.len() {
        return None;
    }
    cmd.groups.get(1).cloned()
}

pub(super) fn prepare(source: &str, options: Options) -> (Cow<'_, str>, Vec<Command>) {
    if !source.contains('\\') && !source.contains("==") {
        return (Cow::Borrowed(source), vec![]);
    }
    let mut allowed = vec![];
    let mut code = false;
    let mut top_end = 0;
    for (e, r) in Parser::new_ext(source, options).into_offset_iter() {
        if r.start >= top_end {
            top_end = r.end;
        }
        match e {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(pulldown_cmark::TagEnd::CodeBlock) => code = false,
            Event::Text(_) if !code => allowed.push((r, top_end)),
            _ => {}
        }
    }
    let mut commands: Vec<Command> = vec![];
    let mut highlight = None;
    let mut p = 0;
    let mut slot = 0;
    while let Some(at) = source[p..].find(['\\', '=']) {
        let start = p + at;
        p = start + 1;
        while slot < allowed.len() && allowed[slot].0.end <= start {
            slot += 1;
        }
        if slot == allowed.len() {
            break;
        }
        // CommonMark can exclude the slash of an escaped parenthesis from
        // its text event. Such syntax still starts an inline TeX expression.
        let (r, end) = &allowed[slot];
        if source.as_bytes()[start] == b'=' {
            let Some(next) = paired_equals(source, start, r) else { continue };
            p = next;
            if let Some((open, block_end, first_nested)) = highlight.take() {
                let payload = open + 2..start;
                let body = &source[payload.clone()];
                let comparison = source[..open].ends_with(ascii_operand)
                    && source[next..].starts_with(ascii_operand)
                    && body.chars().all(ascii_operand);
                if block_end == *end && !comparison && !body.is_empty() && !body.ends_with(char::is_whitespace)
                    && !body.contains(['\n', '\r', '|'])
                {
                    // The body is parsed recursively, with its original byte positions.
                    commands.truncate(first_nested);
                    commands.push(Command {
                        range: open..next, name: "bg".into(), parameter: YELLOW_HIGHLIGHT.into(),
                        groups: std::iter::once(payload).collect(),
                    });
                    continue;
                }
            }
            if source[next..].starts_with(|c: char| !c.is_whitespace()) {
                highlight = Some((start, *end, commands.len()));
            }
            continue;
        }
        if r.contains(&start) || (r.start == start + 1 && source[p..].starts_with('(')) {
            if let Some(c) = command(&source[..*end], start) {
                p = c.range.end;
                commands.push(c);
            } else if !escaped(source.as_bytes(), start) {
                let name = source[p..]
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                if name > 0 && matches!(source.as_bytes().get(p + name), Some(b'{' | b'[')) {
                    // An incomplete command consumes the remaining paragraph.
                    // Resume at its boundary instead of rescanning every brace.
                    p = source[start..*end]
                        .split_inclusive('\n')
                        .scan(start, |at, line| {
                            let begin = *at;
                            *at += line.len();
                            Some((begin, line))
                        })
                        .skip(1)
                        .find(|(_, line)| line.trim().is_empty())
                        .map_or(*end, |(p, _)| p);
                    let end = start + source[start..p].trim_end_matches(['\r', '\n']).len();
                    commands.push(Command {
                        range: start..end,
                        name: String::new(),
                        parameter: String::new(),
                        groups: vec![],
                    });
                }
            }
        }
    }
    if commands.is_empty() {
        return (Cow::Borrowed(source), commands);
    }
    let mut masked = source.as_bytes().to_vec();
    for c in &commands {
        masked[c.range.clone()].fill(b'x');
    }
    (
        Cow::Owned(String::from_utf8(masked).expect("complete UTF-8 command ranges")),
        commands,
    )
}

pub(super) fn ascii_operand(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

// Only literal text events are eligible. Fences, inline code, formulas and link
// destinations stay opaque and runs of three or more equals signs stay literal.
fn paired_equals(source: &str, start: usize, text: &Range<usize>) -> Option<usize> {
    let bytes = source.as_bytes();
    (text.contains(&start) && start + 2 <= text.end
        && bytes.get(start + 1) == Some(&b'=')
        && bytes.get(start + 2) != Some(&b'=')
        && (start == 0 || bytes[start - 1] != b'=')
        && !escaped(bytes, start))
        .then_some(start + 2)
}

pub(super) fn expand_text(
    source: &str,
    local: &str,
    base: usize,
    range: Range<usize>,
    value: &str,
    commands: &[Command],
    depth: usize,
) -> Vec<Value> {
    let first = commands.partition_point(|c| c.range.end <= range.start);
    let mut p = range.start;
    let mut nodes = vec![];
    for c in commands[first..]
        .iter()
        .take_while(|c| c.range.start < range.end)
    {
        if c.range.start < p || c.range.end > range.end {
            continue;
        }
        if p < c.range.start {
            let r = base + p..base + c.range.start;
            nodes.push(positions::tracked(markdown::text(&source[r.clone()]), r));
        }
        let raw = &local[c.range.clone()];
        let groups: Vec<_> = c
            .groups
            .iter()
            .map(|r| base + r.start..base + r.end)
            .collect();
        let literal = || {
            positions::tracked(
                json!({"type":"text","text":raw,"marks":[{"type":"authoringLiteral"}]}),
                base + c.range.start..base + c.range.end,
            )
        };
        if let Some(v) = expand(source, c, &groups, depth, raw) {
            nodes.extend(v);
        } else {
            nodes.push(literal());
        }
        p = c.range.end;
    }
    if p == range.start {
        return vec![positions::tracked(
            markdown::text(value),
            base + range.start..base + range.end,
        )];
    }
    if p < range.end {
        let r = base + p..base + range.end;
        nodes.push(positions::tracked(markdown::text(&source[r.clone()]), r));
    }
    nodes
}

fn expand(
    source: &str,
    c: &Command,
    groups: &[Range<usize>],
    depth: usize,
    raw: &str,
) -> Option<Vec<Value>> {
    if depth >= 32 || groups.is_empty() {
        return None;
    }
    let arg = &c.parameter;
    if matches!(c.name.as_str(), "code" | "text") && arg.is_empty() {
        let r = groups[0].clone();
        let mut body = source[r.clone()].chars();
        let mut value = String::new();
        while let Some(ch) = body.next() {
            value.push(if ch == '\\' {
                match body.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    c @ ('\\' | '{' | '}' | '`' | '$' | '|') => c,
                    _ => return None,
                }
            } else {
                ch
            });
        }
        if value.is_empty() {
            return None;
        }
        let mut node = markdown::text(&value);
        if c.name == "code" {
            node["marks"] = json!([{"type":"code"}]);
        }
        return Some(vec![positions::tracked(node, r)]);
    }
    if c.name == "native" {
        if arg
            .split_once('=')
            .is_none_or(|(k, v)| k.trim() != "version" || v.trim() != "1")
        {
            return None;
        }
        let data = &source[groups[0].clone()];
        let decoded = URL_SAFE_NO_PAD
            .decode(data)
            .or_else(|_| URL_SAFE.decode(data))
            .ok()?;
        let n: Value = serde_json::from_slice(&decoded).ok()?;
        if !crate::native::has_shape(&n) || !matches!(ty(&n), "text" | "hardBreak" | "mathInline") {
            return None;
        }
        return Some(vec![positions::tracked(n, groups[0].clone())]);
    }
    if c.name == "math" {
        let r = groups[0].clone();
        return Some(vec![positions::tracked(
            json!({"type":"mathInline","attrs":{"latex":&source[r.clone()],"delimiter":"\\("}}),
            r,
        )]);
    }
    let arg_value = |name: &str| {
        arg.split_once('=')
            .map(|(k, v)| (k.trim() == name).then(|| v.trim()))
            .unwrap_or(Some(arg))
    };
    let mark = match c.name.as_str() {
        "b" | "bold" if arg.is_empty() => json!({"type":"bold"}),
        "i" | "italic" if arg.is_empty() => json!({"type":"italic"}),
        "s" | "strike" if arg.is_empty() => json!({"type":"strike"}),
        "u" | "underline" if arg.is_empty() => json!({"type":"underline"}),
        "blur" if arg.is_empty() => json!({"type":"conceal"}),
        "sub" if arg.is_empty() => json!({"type":"subscript"}),
        "sup" if arg.is_empty() => json!({"type":"superscript"}),
        "color" | "bg" => {
            json!({"type":if c.name=="color" {"textColor"}else{"highlight"},"attrs":{"color":directives::color(arg_value(&c.name)?)?}})
        }
        "note" => Value::Null,
        _ => return None,
    };
    let mut anchor = markdown::parse_inline(source, groups[0].clone(), depth + 1)?;
    if mark.is_null() {
        let id = if arg.is_empty() {
            None
        } else {
            let (k, v) = arg.split_once('=')?;
            let v = v.trim();
            if k.trim() != "ref" || !crate::annotations::valid_id(v) {
                return None;
            }
            Some(v)
        };
        if anchor.is_empty() || contains_interaction(&anchor) {
            return None;
        }
        let body = if let Some(r) = groups.get(1) {
            let body = markdown::parse_inline(source, r.clone(), depth + 1)?;
            if body.is_empty() || contains_interaction(&body) {
                return None;
            }
            Some(body)
        } else {
            None
        };
        let start = groups[0].start - (c.groups[0].start - c.range.start);
        return Some(vec![positions::tracked(
            json!({"type":"_authorNote","attrs":{"ref":id,"raw":raw},"content":anchor,"body":body}),
            start..start + raw.len(),
        )]);
    }
    for n in &mut anchor {
        let marks = n
            .as_object_mut()?
            .entry("marks")
            .or_insert_with(|| json!([]))
            .as_array_mut()?;
        if !marks.contains(&mark) {
            marks.insert(0, mark.clone());
        }
    }
    Some(anchor)
}
fn contains_interaction(nodes: &[Value]) -> bool {
    nodes.iter().any(|n| {
        ty(n) == "_authorNote"
            || n["marks"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|m| matches!(ty(m), "link" | "annotationReference"))
    })
}
