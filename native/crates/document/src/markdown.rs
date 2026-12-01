use super::{Block, attr, children, display, ty};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag};
use serde_json::{Value, json};
use std::ops::Range;

pub(super) fn text(s: &str) -> Value {
    json!({"type":"text","text":s})
}
pub(super) fn node(name: &str, contents: Vec<Value>) -> Value {
    let mut n = json!({"type":name});
    if !contents.is_empty() {
        n["content"] = contents.into();
    }
    n
}
pub(super) fn raw(s: &str) -> Value {
    node("authoringRaw", vec![text(s)])
}
pub(super) fn error(raw: &str, message: &str) -> Value {
    json!({"type":"nativeError","attrs":{"raw":raw,"message":message}})
}

fn plain(n: &Value) -> String {
    let mut s = String::new();
    super::visible(n, &mut s);
    s
}

fn trim_line_end(source: &str, range: Range<usize>) -> Range<usize> {
    let n = source[range.clone()].trim_end_matches(['\n', '\r']).len();
    range.start..range.start + n
}

pub(crate) fn parse(source: &str) -> Vec<Block> {
    parse_at(source, 0)
}

fn parse_at(source: &str, depth: usize) -> Vec<Block> {
    let mut result = vec![];
    let mut cursor = 0;
    let mut normal_start = 0;
    let mut code_fence: Option<(u8, usize)> = None;
    while cursor < source.len() {
        let start = cursor;
        let line = next_line(source, &mut cursor);
        let trimmed = line.trim_start_matches(' ');
        let leading = line.len() - trimmed.len();
        let mark = trimmed.as_bytes().first().copied().unwrap_or(0);
        let count = trimmed.bytes().take_while(|&c| c == mark).count();
        if let Some((c, n)) = code_fence {
            if leading <= 3 && c == mark && count >= n && trimmed[count..].trim().is_empty() {
                code_fence = None;
            }
            continue;
        }
        if leading <= 3 && matches!(mark, b'~' | b'\x60') && count >= 3 {
            code_fence = Some((mark, count));
            continue;
        }
        let fence = trimmed.bytes().take_while(|&c| c == b':').count();
        let label = trimmed[fence..].trim();
        let math_end = match line.trim_end() {
            "$$" => Some("$$"),
            "\\[" => Some("\\]"),
            _ => None,
        };
        if !(leading <= 3
            && fence >= 3
            && trimmed[fence..].starts_with([' ', '\t'])
            && !label.is_empty())
            && math_end.is_none()
        {
            continue;
        }
        if normal_start < start {
            commonmark(source, normal_start..start, &mut result);
        }
        let body = cursor;
        let mut closing = None;
        let mut nested = vec![fence];
        let mut inner_code: Option<(u8, usize)> = None;
        let mut inner_math: Option<&str> = None;
        while cursor < source.len() {
            let p = cursor;
            let l = next_line(source, &mut cursor).trim_end();
            if let Some(end) = math_end {
                if l == end {
                    closing = Some(p);
                    break;
                }
                continue;
            }
            let t = l.trim_start_matches(' ');
            let c = t.bytes().next().unwrap_or(0);
            let width = t.bytes().take_while(|&v| v == c).count();
            if let Some((code, len)) = inner_code {
                if code == c && width >= len && t[width..].trim().is_empty() {
                    inner_code = None;
                }
                continue;
            }
            if let Some(end) = inner_math {
                if t == end {
                    inner_math = None;
                }
                continue;
            }
            if matches!(c, b'~' | b'\x60') && width >= 3 {
                inner_code = Some((c, width));
                continue;
            }
            if matches!(t, "$$" | "\\[") {
                inner_math = Some(if t == "$$" { "$$" } else { "\\]" });
                continue;
            }
            if l.len() - t.len() != leading || c != b':' || width < 3 {
                continue;
            }
            if t[width..].trim().is_empty() {
                if let Some(index) = nested.iter().rposition(|&len| len == width) {
                    nested.truncate(index);
                }
                if nested.is_empty() {
                    closing = Some(p);
                    break;
                }
            } else if t[width..].starts_with([' ', '\t']) {
                nested.push(width);
            }
        }
        let range = trim_line_end(source, start..cursor);
        let contents = closing.map(|end| {
            source[body..end]
                .strip_suffix('\n')
                .unwrap_or(&source[body..end])
                .trim_end_matches('\r')
        });
        let block = if let Some(end) = math_end {
            match contents {
                Some(s) => {
                    json!({"type":"mathBlock","attrs":{"latex":s,"delimiter":if end=="$$" {"$$"} else {"\\["}}})
                }
                None => raw(&source[range.clone()]),
            }
        } else if label.split_whitespace().next() == Some("native") {
            let parsed = contents
                .filter(|_| label == "native version=1")
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .filter(super::native::has_shape);
            match parsed {
                Some(n) => n,
                None => {
                    // No backing disk frame. Saving an incomplete reserved block
                    // would turn its text into unrelated paragraphs.
                    result.push(Block {
                        kind: super::BlockKind::Error,
                        text: "原生保留块需要有效的 v1 节点 JSON 和结束围栏。".into(),
                        range,
                        node: None,
                    });
                    normal_start = cursor;
                    continue;
                }
            }
        } else {
            contents
                .filter(|_| depth < 32)
                .and_then(|s| {
                    super::directives::parse(label, || {
                        parse_at(s, depth + 1).into_iter().map(|b| b.node).collect()
                    })
                })
                .unwrap_or_else(|| raw(&source[range.clone()]))
        };
        result.push(display(range, block));
        normal_start = cursor;
    }
    if normal_start < source.len() {
        commonmark(source, normal_start..source.len(), &mut result);
    }
    result
}

fn next_line<'a>(source: &'a str, pos: &mut usize) -> &'a str {
    let start = *pos;
    *pos += source[start..]
        .find('\n')
        .map_or(source.len() - start, |n| n + 1);
    source[start..*pos].trim_end_matches(['\r', '\n'])
}

struct Frame<'a> {
    tag: Tag<'a>,
    range: Range<usize>,
    children: Vec<Value>,
    checked: Option<bool>,
}

fn push_text(nodes: &mut Vec<Value>, value: Value) {
    if ty(&value) == "text" && value["text"] == "" {
        return;
    }
    nodes.push(value);
}

fn is_inline(n: &Value) -> bool {
    matches!(ty(n), "text" | "hardBreak" | "mathInline" | "image")
}

fn wrap_items(contents: Vec<Value>) -> Vec<Value> {
    let mut blocks = vec![];
    let mut inline = vec![];
    for n in contents {
        if is_inline(&n) {
            inline.push(n);
        } else {
            if !inline.is_empty() {
                blocks.push(node("paragraph", std::mem::take(&mut inline)));
            }
            blocks.push(n);
        }
    }
    if !inline.is_empty() {
        blocks.push(node("paragraph", inline));
    }
    if blocks.first().is_none_or(|n| ty(n) != "paragraph") {
        blocks.insert(0, node("paragraph", vec![]));
    }
    blocks
}

fn marked(mut children: Vec<Value>, mark: Value) -> Vec<Value> {
    for n in &mut children {
        if let Some(list) = n["marks"].as_array_mut() {
            list.insert(0, mark.clone());
        } else {
            n["marks"] = json!([&mark]);
        }
    }
    children
}

fn commonmark(source: &str, bounds: Range<usize>, blocks: &mut Vec<Block>) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut stack: Vec<Frame> = vec![];
    for (event, local) in Parser::new_ext(&source[bounds.clone()], options).into_offset_iter() {
        let range = bounds.start + local.start..bounds.start + local.end;
        let values = match event {
            Event::Start(tag) => {
                stack.push(Frame {
                    tag,
                    range,
                    children: vec![],
                    checked: None,
                });
                continue;
            }
            Event::End(_) => {
                let f = stack.pop().expect("balanced CommonMark event stream");
                let r = trim_line_end(source, f.range.clone());
                let values = finish(f, &source[r.clone()]);
                if stack.is_empty() {
                    for n in values {
                        blocks.push(display(r.clone(), n));
                    }
                    continue;
                }
                values
            }
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => vec![text(&s)],
            Event::Code(s) => marked(vec![text(&s)], json!({"type":"code"})),
            Event::InlineMath(s) => vec![json!({"type":"mathInline","attrs":{"latex":&*s}})],
            Event::DisplayMath(s) => {
                vec![json!({"type":"mathBlock","attrs":{"latex":s.trim_matches('\n')}})]
            }
            Event::SoftBreak => vec![text("\n")],
            Event::HardBreak => vec![node("hardBreak", vec![])],
            Event::Rule => vec![node("horizontalRule", vec![])],
            Event::TaskListMarker(checked) => {
                if let Some(frame) = stack.iter_mut().rev().find(|f| matches!(f.tag, Tag::Item)) {
                    frame.checked = Some(checked);
                }
                continue;
            }
            _ => vec![text(&source[range.clone()])],
        };
        if let Some(parent) = stack.last_mut() {
            for n in values {
                push_text(&mut parent.children, n);
            }
        } else {
            for n in values {
                blocks.push(display(trim_line_end(source, range.clone()), n));
            }
        }
    }
}

fn finish(f: Frame<'_>, source: &str) -> Vec<Value> {
    let mut c = f.children;
    let value = match f.tag {
        Tag::Paragraph => {
            if c.len() == 1 && matches!(ty(&c[0]), "image" | "mathBlock") {
                c.pop().unwrap()
            } else if c.iter().any(|n| matches!(ty(n), "image" | "mathBlock")) {
                raw(source)
            } else {
                node("paragraph", c)
            }
        }
        Tag::Heading { level, .. } => {
            let mut n = node("heading", c);
            n["attrs"] = json!({"level":level as u8});
            n
        }
        Tag::BlockQuote(kind) => {
            if let Some(kind) = kind {
                let mut n = node("githubAlert", c);
                n["attrs"] = json!({"kind":format!("{kind:?}").to_lowercase()});
                n
            } else {
                node("blockquote", c)
            }
        }
        Tag::CodeBlock(kind) => {
            let lang = match &kind {
                CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or(""),
                _ => "",
            };
            let mut code: String = c.iter().map(plain).collect();
            if code.ends_with('\n') {
                code.pop();
            }
            if matches!(lang, "mermaid" | "plantuml" | "infographic") {
                json!({"type":format!("{lang}Block"),"attrs":{"code":code}})
            } else {
                let mut n = node(
                    "codeBlock",
                    if code.is_empty() {
                        vec![]
                    } else {
                        vec![text(&code)]
                    },
                );
                if !lang.is_empty() {
                    n["attrs"] = json!({"language":lang});
                }
                n
            }
        }
        Tag::List(start) => {
            let tasks = c.iter().any(|i| ty(i) == "taskItem");
            if tasks && c.iter().any(|i| ty(i) != "taskItem") {
                raw(source)
            } else {
                let mut n = node(
                    if tasks {
                        "taskList"
                    } else if start.is_some() {
                        "orderedList"
                    } else {
                        "bulletList"
                    },
                    c,
                );
                if let Some(start) = start.filter(|s| *s != 1) {
                    n["attrs"] = json!({"start":start});
                }
                n
            }
        }
        Tag::Item => {
            let mut n = node(
                if f.checked.is_some() {
                    "taskItem"
                } else {
                    "listItem"
                },
                wrap_items(c),
            );
            if let Some(flag) = f.checked {
                n["attrs"] = json!({"checked":flag});
            }
            n
        }
        Tag::Table(aligns) => {
            for row in &mut c {
                for (i, cell) in row["content"]
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let align = match aligns.get(i) {
                        Some(Alignment::Left) => "left",
                        Some(Alignment::Right) => "right",
                        Some(Alignment::Center) => "center",
                        _ => continue,
                    };
                    cell["attrs"] = json!({"align":align});
                }
            }
            node("table", c)
        }
        Tag::TableHead => {
            for cell in &mut c {
                cell["type"] = "tableHeader".into();
            }
            node("tableRow", c)
        }
        Tag::TableRow => node("tableRow", c),
        Tag::TableCell => node("tableCell", vec![node("paragraph", c)]),
        Tag::Image {
            dest_url, title, ..
        } => {
            let alt: String = c.iter().map(plain).collect();
            let mut n = json!({"type":"image","attrs":{"src":&*dest_url,"alt":alt}});
            if !title.is_empty() {
                n["attrs"]["title"] = title.into_string().into();
            }
            n
        }
        Tag::Emphasis => return marked(c, json!({"type":"italic"})),
        Tag::Strong => return marked(c, json!({"type":"bold"})),
        Tag::Strikethrough => return marked(c, json!({"type":"strike"})),
        Tag::Link { dest_url, .. } => {
            return marked(c, json!({"type":"link","attrs":{"href":&*dest_url}}));
        }
        _ => raw(source),
    };
    vec![value]
}

pub(crate) fn project(n: &Value) -> String {
    let candidate = match ty(n) {
        "paragraph" | "heading" => {
            let mut s = String::new();
            if ty(n) == "heading" {
                s = "#".repeat(n["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as usize)
                    + " ";
            }
            for child in children(n) {
                if ty(child) == "hardBreak" {
                    s.push_str("  \n");
                    continue;
                }
                if ty(child) == "mathInline" {
                    s.push('$');
                    s.push_str(attr(child, "latex"));
                    s.push('$');
                    continue;
                }
                if ty(child) != "text" {
                    return reserve(n);
                }
                let value = child["text"].as_str().unwrap_or("");
                let mut part = String::new();
                for ch in value.chars() {
                    if ch.is_ascii_punctuation() && "\\*_\x60[]()$<>!|~#>-".contains(ch) {
                        part.push('\\');
                    }
                    part.push(ch);
                }
                for mark in child["marks"].as_array().into_iter().flatten().rev() {
                    let delimiter = match ty(mark) {
                        "bold" => "**",
                        "italic" => "*",
                        "strike" => "~~",
                        "code" => "\x60",
                        "link" => {
                            part = format!("[{part}]({})", attr(mark, "href"));
                            continue;
                        }
                        _ => return reserve(n),
                    };
                    part = format!("{delimiter}{part}{delimiter}");
                }
                s.push_str(&part);
            }
            s
        }
        "horizontalRule" => "---".into(),
        "image" => {
            let alt = attr(n, "alt").replace('\\', "\\\\").replace(']', "\\]");
            let destination = attr(n, "src")
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            let title = attr(n, "title");
            if title.is_empty() {
                format!("![{alt}]({destination})")
            } else {
                format!("![{alt}]({destination} \"{}\")", title.replace('"', "\\\""))
            }
        }
        "blockquote" => {
            let content = children(n)
                .iter()
                .map(project)
                .collect::<Vec<_>>()
                .join("\n\n");
            content
                .lines()
                .map(|s| format!("> {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
        "bulletList" | "orderedList" | "taskList" => {
            let mut rows = vec![];
            for (i, item) in children(n).iter().enumerate() {
                let source = children(item)
                    .iter()
                    .map(project)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let marker = match ty(n) {
                    "orderedList" => format!(
                        "{}. ",
                        n["attrs"]["start"]
                            .as_u64()
                            .unwrap_or(1)
                            .saturating_add(i as u64)
                    ),
                    "taskList" => format!(
                        "- [{}] ",
                        if item["attrs"]["checked"] == true {
                            "x"
                        } else {
                            " "
                        }
                    ),
                    _ => "- ".into(),
                };
                let pad = " ".repeat(marker.len());
                rows.push(marker + &source.replace('\n', &format!("\n{pad}")));
            }
            rows.join("\n")
        }
        "table" => {
            let mut rows = vec![];
            for (i, row) in children(n).iter().enumerate() {
                let mut values = vec![];
                let mut aligns = vec![];
                for cell in children(row) {
                    if children(cell).len() != 1 || ty(&children(cell)[0]) != "paragraph" {
                        return reserve(n);
                    }
                    let cell_src = project(&children(cell)[0]);
                    if cell_src.contains('\n') {
                        return reserve(n);
                    }
                    values.push(cell_src);
                    aligns.push(match attr(cell, "align") {
                        "left" => ":---",
                        "center" => ":---:",
                        "right" => "---:",
                        _ => "---",
                    });
                }
                rows.push(format!("| {} |", values.join(" | ")));
                if i == 0 {
                    rows.push(format!("| {} |", aligns.join(" | ")));
                }
            }
            rows.join("\n")
        }
        "mathBlock" => format!("$$\n{}\n$$", attr(n, "latex")),
        "codeBlock" | "mermaidBlock" | "plantumlBlock" | "infographicBlock" => {
            let lang = if ty(n) == "codeBlock" {
                attr(n, "language")
            } else {
                ty(n).trim_end_matches("Block")
            };
            let code = if ty(n) == "codeBlock" {
                plain(n)
            } else {
                attr(n, "code").into()
            };
            let width = code.split(|c| c != '\x60').map(str::len).max().unwrap_or(0) + 1;
            let fence = "\x60".repeat(width.max(3));
            format!("{fence}{lang}\n{code}\n{fence}")
        }
        _ => return reserve(n),
    };
    let blocks = parse(&candidate);
    if blocks.len() == 1
        && blocks[0]
            .node
            .as_ref()
            .is_some_and(|other| super::native::equivalent(n, other))
    {
        candidate
    } else {
        reserve(n)
    }
}

fn reserve(n: &Value) -> String {
    format!("::: native version=1\n{}\n:::", n)
}
