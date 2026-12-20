use super::table::markdown_compat as table_markdown;
use super::{Block, attr, children, display, ty};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag};
use serde_json::{Value, json};
use std::{fmt::Write as _, ops::Range};

#[path = "media_source.rs"]
pub(crate) mod media_source;

pub(crate) const LIST_BOUNDARY: &str = "<!-- noteboard-list-boundary -->";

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
    parse_with(source, None)
}

pub(super) fn parse_with(source: &str, preserved: Option<&super::native::Preserved>) -> Vec<Block> {
    parse_document(source, preserved, None)
}

pub(super) fn parse_for_native_save(
    source: &str,
    preserved: &super::native::Preserved,
) -> Result<Vec<Block>, super::EditError> {
    let marker = super::native::Preserved::ID_PREFIX;
    if !source.contains(marker) {
        return Ok(parse_with(source, Some(preserved)));
    }
    let tracked = std::cell::RefCell::new(Vec::<Range<usize>>::new());
    let remember = |range: Range<usize>, _: &Value, legacy: bool| {
        if !legacy {
            tracked.borrow_mut().push(range);
        }
    };
    let blocks = parse_document(source, Some(preserved), Some(&remember));
    let mut tracked = tracked.into_inner();
    tracked.sort_unstable_by_key(|r| r.start);
    for (at, _) in source.match_indices(marker) {
        let Some(id) = source.get(at..at + super::native::Preserved::ID_LEN) else { continue };
        if !preserved.contains(id) {
            continue;
        }
        let i = tracked.partition_point(|r| r.end <= at);
        if tracked.get(i).is_none_or(|r| !r.contains(&at)) {
            return Err(super::EditError(format!(
                "源码字节 {at} 的保留内容已脱离原块，请撤销此次改动或修正围栏。"
            )));
        }
    }
    Ok(blocks)
}

fn parse_document(
    source: &str,
    preserved: Option<&super::native::Preserved>,
    visit: Option<PreservationVisitor<'_>>,
) -> Vec<Block> {
    let mut blocks = parse_at(source, 0, "", preserved, 0, visit);
    if preserved.is_none() {
        restore_empty_paragraphs(source, &mut blocks);
    }
    crate::annotations::resolve(source, &mut blocks);
    for b in &mut blocks {
        crate::positions::collect(source, b);
    }
    blocks
}

impl Block {
    pub(crate) fn is_blank_line(&self) -> bool {
        self.range.is_empty() && self.kind == crate::BlockKind::Paragraph
    }
}

/// Projection joins top-level blocks with two line endings. A plain empty
/// paragraph occupies a zero-width slot between such separators. Inspect only
/// gaps between parsed blocks, never blank lines inside a fence or list.
fn restore_empty_paragraphs(source: &str, blocks: &mut Vec<Block>) {
    let mut extra = Vec::new();
    let mut left = 0;
    for i in 0..=blocks.len() {
        let right = blocks.get(i).map_or(source.len(), |block| block.range.start);
        if let Some(gap) = source.get(left..right)
            && gap.len() >= 2
            && gap.bytes().all(|b| matches!(b, b'\n' | b'\r'))
        {
            let mut at = left;
            for (pair, (end, _)) in gap.match_indices('\n').skip(1).step_by(2).enumerate() {
                if i == 0 || pair > 0 {
                    extra.push((i, at));
                }
                at = left + end + 1;
            }
            if i == blocks.len() && at > left {
                extra.push((i, at));
            }
        }
        if let Some(block) = blocks.get(i) {
            left = block.edit_range().end;
        }
    }
    if extra.is_empty() {
        return;
    }
    let mut result = Vec::with_capacity(blocks.len() + extra.len());
    let mut raw = blocks.drain(..);
    let mut consumed = 0;
    for (index, at) in extra {
        result.extend(raw.by_ref().take(index - consumed));
        consumed = index;
        result.push(display(at..at, node("paragraph", vec![])));
    }
    result.extend(raw);
    *blocks = result;
}

type PreservationVisitor<'a> = &'a dyn Fn(Range<usize>, &Value, bool);

fn parse_at(
    source: &str,
    depth: usize,
    parent: &str,
    preserved: Option<&super::native::Preserved>,
    offset: usize,
    visit: Option<PreservationVisitor<'_>>,
) -> Vec<Block> {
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
        let mut block = if let Some(end) = math_end {
            match contents {
                Some(s) => crate::positions::tracked(
                    json!({"type":"mathBlock","attrs":{"latex":s,"delimiter":if end=="$$" {"$$"} else {"\\["}}}),
                    body..body + s.len(),
                ),
                None => raw(&source[range.clone()]),
            }
        } else if matches!(label.split_whitespace().next(), Some("native" | "preserved")) {
            let legacy = label.split_whitespace().next() == Some("native");
            let parsed = if legacy {
                contents
                    .filter(|_| label == "native version=1")
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .filter(super::native::has_shape)
            } else if contents == Some("") {
                label.strip_prefix("preserved id=")
                    .and_then(|id| preserved?.get(id))
            } else {
                None
            };
            match parsed {
                Some(mut n) => {
                    if let Some(visit) = visit {
                        visit(offset + range.start..offset + range.end, &n, legacy);
                    }
                    if legacy {
                        crate::positions::track_json(contents.unwrap(), body, &mut n);
                    }
                    n
                }
                None => {
                    // No backing disk frame. Saving an incomplete reserved block
                    // would turn its text into unrelated paragraphs.
                    result.push(Block {
                        kind: super::BlockKind::Error,
                        text: if legacy {
                            "原生保留块需要有效的 v1 节点 JSON 和结束围栏。"
                        } else {
                            "找不到此保留内容。请切换到原文档的可视模式，再复制对应的块。"
                        }.into(),
                        range,
                        node: None,
                        spans: vec![],
                        annotation_ranges: vec![],
                        extension_end: None,
                    });
                    normal_start = cursor;
                    continue;
                }
            }
        } else {
            let nested = std::cell::RefCell::new(Vec::new());
            let invalid = std::cell::Cell::new(None);
            let collect = |range, n: &Value, legacy| nested.borrow_mut().push((range, n.clone(), legacy));
            let interpreted = contents
                .filter(|_| depth < 32)
                .and_then(|s| {
                    super::directives::parse(label, parent, |name| {
                        let inner_visit = visit.map(|_| &collect as PreservationVisitor<'_>);
                        if name == "tableGrid" {
                            let (mut rows, caption) = crate::table::source::grid_rows(s, depth + 1)?;
                            for block in parse_at(&s[caption..], depth + 1, "table", preserved,
                                offset + body + caption, inner_visit) {
                                if block.node.is_none() {
                                    invalid.set(Some(block.text));
                                    return None;
                                }
                                let mut node = block.node?;
                                crate::positions::offset(&mut node, caption);
                                rows.push(node);
                            }
                            for node in &mut rows {
                                crate::positions::offset(node, body);
                            }
                            return Some(rows);
                        }
                        parse_at(s, depth + 1, name, preserved, offset + body,
                            inner_visit)
                            .into_iter()
                            .map(|b| {
                                if b.node.is_none() {
                                    invalid.set(Some(b.text));
                                }
                                b.node.map(|mut n| {
                                    crate::positions::offset(&mut n, body);
                                    n
                                })
                            })
                            .collect()
                    })
                })
                .map(|node| {
                    if let Some(visit) = visit {
                        for (range, n, legacy) in nested.into_inner() {
                            visit(range, &n, legacy);
                        }
                    }
                    node
                });
            if let Some(text) = invalid.into_inner() {
                result.push(Block {
                    kind: super::BlockKind::Error,
                    text,
                    range,
                    node: None,
                    spans: vec![],
                    annotation_ranges: vec![],
                    extension_end: None,
                });
                normal_start = cursor;
                continue;
            }
            interpreted.unwrap_or_else(|| raw(&source[range.clone()]))
        };
        if matches!(ty(&block), "_authorDefinition" | "_authorExplain") {
            block["attrs"]["raw"] = source[range.clone()].into();
        }
        result.push(display(range, block));
        normal_start = cursor;
    }
    if normal_start < source.len() {
        commonmark(source, normal_start..source.len(), &mut result);
    }
    result
}

/// Translate legacy authoring snapshots and projected fallback blocks at the
/// NB boundary. Scanning their parsed ranges leaves code and literal text alone.
pub(super) fn preservation_source(
    source: &str,
    preserved: &super::native::Preserved,
    hide: bool,
) -> String {
    rewrite_preservation(source, preserved, hide, None)
}

pub(super) fn upgrade_source(
    source: &str,
    preserved: &super::native::Preserved,
    blocks: &[Block],
) -> String {
    rewrite_preservation(source, preserved, true, Some(blocks))
}

fn rewrite_preservation(
    source: &str,
    preserved: &super::native::Preserved,
    hide: bool,
    upgrade: Option<&[Block]>,
) -> String {
    let edits = std::cell::RefCell::new(Vec::new());
    let readable = |n: &Value| {
        let candidate = project_native(n);
        (!candidate.contains("::: native version=1")).then_some(candidate)
    };
    let visit = |range, n: &Value, legacy| {
        if legacy == hide {
            let replacement = if hide {
                upgrade.and_then(|_| readable(n))
                    .unwrap_or_else(|| format!("::: preserved id={}\n:::", preserved.insert(n)))
            } else {
                reserve(n)
            };
            edits.borrow_mut().push((range, replacement));
        }
    };
    if source.contains(if hide { "native version=1" } else { "preserved id=" }) {
        parse_at(source, 0, "", Some(preserved), 0, Some(&visit));
    }
    let mut edits = edits.into_inner();
    if let Some(blocks) = upgrade {
        for block in blocks {
            let text = &source[block.range.clone()];
            let Some(n) = &block.node else { continue };
            if ((ty(n) == "table" && text.starts_with("<!-- noteboard-table "))
                || (ty(n) == "documentPresentation" && text.starts_with("<!-- noteboard-document ")))
                && let Some(candidate) = readable(n)
            {
                edits.push((block.range.clone(), candidate));
            }
        }
    }
    edits.sort_unstable_by_key(|(range, _)| range.start);
    let mut result = source.to_owned();
    for (range, replacement) in edits.into_iter().rev() {
        let replacement = if source[range.clone()].contains("\r\n") {
            replacement.replace('\n', "\r\n")
        } else {
            replacement
        };
        result.replace_range(range, &replacement);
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
    matches!(
        ty(n),
        "text" | "hardBreak" | "mathInline" | "image" | "_authorNote"
    )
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
    common_at(source, bounds, blocks, 0)
}

pub(crate) fn parse_inline(source: &str, bounds: Range<usize>, depth: usize) -> Option<Vec<Value>> {
    if bounds.is_empty() {
        return Some(vec![]);
    }
    let mut blocks = vec![];
    common_at(source, bounds.clone(), &mut blocks, depth);
    if blocks.len() == 1
        && let Some(n) = blocks.pop()?.node
        && ty(&n) == "paragraph"
    {
        return Some(children(&n).to_vec());
    }
    Some(vec![crate::positions::tracked(
        text(&source[bounds.clone()]),
        bounds,
    )])
}

fn common_at(source: &str, bounds: Range<usize>, blocks: &mut Vec<Block>, depth: usize) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS;
    let mut stack: Vec<Frame> = vec![];
    let original = &source[bounds.clone()];
    let (masked, commands) = crate::inline::prepare(original, options);
    for (event, local) in Parser::new_ext(&masked, options).into_offset_iter() {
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
                let table_cell = matches!(f.tag, Tag::TableCell);
                let mut values = finish(f, &source[r.clone()]);
                for n in &mut values {
                    if matches!(ty(n), "listItem" | "taskItem")
                        && let [only] = children(n)
                        && ty(only) == "paragraph" && children(only).is_empty()
                    {
                        let paragraph = &mut n["content"][0];
                        *paragraph = crate::positions::tracked(paragraph.take(), r.end..r.end);
                    } else if ty(n) == "heading" && children(n).is_empty() {
                        *n = crate::positions::tracked(n.take(), r.end..r.end);
                    } else if table_cell {
                        *n = crate::positions::tracked(n.take(), r.clone());
                    } else if matches!(ty(n), "mermaidBlock" | "plantumlBlock" | "infographicBlock")
                    {
                        if let Some(at) = source[r.clone()].find('\n') {
                            let start = r.start + at + 1;
                            *n = crate::positions::tracked(n.take(), start..r.end);
                        }
                    } else if ty(n) == "codeBlock"
                        && let Some(text) = n["content"].as_array_mut().and_then(|v| v.first_mut())
                    {
                        let start = r.start + source[r.clone()].find('\n').map_or(0, |i| i + 1);
                        *text = crate::positions::tracked(text.take(), start..r.end);
                    }
                }
                if stack.is_empty() {
                    for mut n in values {
                        let mut range = r.clone();
                        if ty(&n) == "table"
                            && let Some(previous) = blocks.last()
                            && ty(previous.node.as_ref().unwrap_or(&Value::Null)) == "authoringRaw"
                            && previous.range.end <= r.start
                            && source[previous.range.end..r.start].trim().is_empty()
                            && table_markdown::attach(
                                &source[previous.range.clone()],
                                source,
                                &mut n,
                                |markdown| table_cell_blocks(markdown, depth + 1),
                            )
                        {
                            range.start = previous.range.start;
                            blocks.pop();
                        }
                        blocks.push(display(range, n));
                    }
                    continue;
                }
                if let Some(parent) = stack.last_mut()
                    && let Some(previous) = parent.children.last()
                    && ty(previous) == "authoringRaw"
                    && let Some(table) = values.first_mut().filter(|n| ty(n) == "table")
                    && table_markdown::attach(&plain(previous), source, table, |markdown| {
                        table_cell_blocks(markdown, depth + 1)
                    })
                {
                    parent.children.pop();
                }
                values
            }
            Event::Text(s) => crate::inline::expand_text(
                source,
                original,
                bounds.start,
                local,
                &s,
                &commands,
                depth,
            ),
            Event::InlineHtml(s)
                if &*s == "<br>" && stack.iter().any(|f| matches!(f.tag, Tag::TableCell)) =>
            {
                vec![node("hardBreak", vec![])]
            }
            Event::Html(s) | Event::InlineHtml(s) => {
                vec![crate::positions::tracked(text(&s), range.clone())]
            }
            Event::Code(s) => marked(
                vec![crate::positions::tracked(text(&s), range.clone())],
                json!({"type":"code"}),
            ),
            Event::InlineMath(s) => vec![crate::positions::tracked(
                json!({"type":"mathInline","attrs":{"latex":&*s}}),
                range.clone(),
            )],
            Event::DisplayMath(s) => {
                vec![crate::positions::tracked(
                    json!({"type":"mathBlock","attrs":{"latex":s.trim_matches('\n')}}),
                    range.clone(),
                )]
            }
            Event::SoftBreak => vec![text("\n")],
            Event::HardBreak => vec![crate::positions::tracked(node("hardBreak", vec![]), range.clone())],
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

fn table_cell_blocks(source: &str, depth: usize) -> Vec<Value> {
    if depth > 32 {
        return vec![];
    }
    parse_at(source, depth, "", None, 0, None)
        .into_iter()
        .filter_map(|block| block.node)
        .map(|mut value| {
            crate::positions::untrack(&mut value);
            value
        })
        .collect()
}

fn finish(f: Frame<'_>, source: &str) -> Vec<Value> {
    let mut c = f.children;
    let value = match f.tag {
        Tag::HtmlBlock | Tag::Paragraph if source.trim() == "<br>" => node("paragraph", vec![]),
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
        Tag::HtmlBlock if source.trim() == LIST_BOUNDARY => return vec![],
        Tag::HtmlBlock => table_markdown::parse_style(source).unwrap_or_else(|| raw(source)),
        Tag::Link { dest_url, .. } => {
            return marked(c, json!({"type":"link","attrs":{"href":&*dest_url}}));
        }
        _ => raw(source),
    };
    vec![value]
}

fn command_payload(text: &str) -> std::borrow::Cow<'_, str> {
    let start = text.len() - text.trim_start_matches([' ', '\t']).len();
    let end = text.trim_end_matches([' ', '\t']).len().max(start);
    if start == 0 && end == text.len() {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut value = String::with_capacity(text.len());
    let append = |value: &mut String, edge: &str| {
        for byte in edge.bytes() {
            value.push_str(if byte == b' ' { "&#32;" } else { "&#9;" });
        }
    };
    append(&mut value, &text[..start]);
    value.push_str(&text[start..end]);
    append(&mut value, &text[end..]);
    std::borrow::Cow::Owned(value)
}

fn is_yellow_highlight(mark: &Value) -> bool {
    ty(mark) == "highlight"
        && attr(mark, "color").eq_ignore_ascii_case(crate::inline::YELLOW_HIGHLIGHT)
}

fn has_yellow_highlight(node: &Value) -> bool {
    ty(node) == "text"
        && node["marks"]
            .as_array()
            .is_some_and(|marks| marks.iter().any(is_yellow_highlight))
}

fn append_highlight(source: &mut String, body: &mut String, following: &str) {
    use crate::inline::ascii_operand;

    if body.is_empty() {
        return;
    }
    let comparison = source.ends_with(ascii_operand)
        && following.starts_with(ascii_operand)
        && body.chars().all(ascii_operand);
    source.push_str("==");
    if comparison {
        // Make an explicitly styled fragment unambiguous inside an ASCII word.
        write!(source, "&#{};{}", body.as_bytes()[0], &body[1..]).unwrap();
    } else {
        source.push_str(&command_payload(body));
    }
    source.push_str("==");
    body.clear();
}

// Code spans take their contents literally, including Markdown punctuation.
fn code_span(value: &str) -> String {
    let fence = "`".repeat(value.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1);
    let pad = if value.starts_with('`') || value.ends_with('`')
        || (value.starts_with(' ') && value.ends_with(' ') && !value.trim().is_empty())
    {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{value}{pad}{fence}")
}

fn text_payload(
    inline: &[Value],
    index: usize,
    prefix: &str,
    yellow: bool,
    nb: bool,
    precise: bool,
) -> String {
    let child = &inline[index];
    let value = child["text"].as_str().unwrap_or("");
    let marks = child["marks"].as_array().map_or(&[][..], Vec::as_slice);
    if marks.iter().any(|mark| ty(mark) == "code") {
        return if nb && precise { literal_command("code", value) } else { code_span(value) };
    }
    if nb && precise && marks.is_empty() && value.trim() != value {
        return literal_command("text", value);
    }
    let mut part = String::with_capacity(value.len());
    // Escape only a list marker at the beginning of a line, never C++ or Ctrl+S.
    if nb && marks.is_empty()
        && value.strip_prefix('+').is_some_and(|s| s.is_empty() || s.starts_with(char::is_whitespace))
        && prefix.as_bytes().iter().rev().take_while(|&&c| c != b'\n').take(4)
            .enumerate().all(|(i, &byte)| i < 3 && byte == b' ')
    {
        part.push('\\');
    }
    let special = if nb && !precise { "\\*_\x60[]$<>|~" } else { "\\*_\x60[]()$<>!|~#>-" };
    let previous = index.checked_sub(1).and_then(|i| inline.get(i));
    let next = inline.get(index + 1);
    for (offset, ch) in value.char_indices() {
        if ch == '=' {
            let first = offset == 0;
            let last = offset + 1 == value.len();
            // Literal equals touching == would create a run of three or more.
            if first && (yellow || previous.is_some_and(has_yellow_highlight))
                || last && (yellow || next.is_some_and(has_yellow_highlight))
            {
                part.push_str("&#61;");
                continue;
            }
            let paired = value[..offset].ends_with('=') || value[offset + 1..].starts_with('=')
                || first && previous.and_then(|n| n["text"].as_str()).is_some_and(|s| s.ends_with('='))
                || last && next.and_then(|n| n["text"].as_str()).is_some_and(|s| s.starts_with('='));
            if paired {
                part.push('\\');
            }
        } else if yellow && matches!(ch, '|' | '\r' | '\n') {
            write!(&mut part, "&#{};", u32::from(ch)).unwrap();
            continue;
        } else if ch == '&' && precise {
            part.push_str("&amp;");
            continue;
        } else if special.contains(ch) {
            part.push('\\');
        }
        part.push(ch);
    }
    part
}

fn literal_command(name: &str, value: &str) -> String {
    let mut source = format!("\\{name}{{");
    for ch in value.chars() {
        match ch {
            '\n' => source.push_str("\\n"),
            '\r' => source.push_str("\\r"),
            c @ ('\\' | '{' | '}' | '`' | '$' | '|') => {
                source.push('\\');
                source.push(c);
            }
            c => source.push(c),
        }
    }
    source.push('}');
    source
}

fn plain_blank(n: &Value) -> bool {
    ty(n) == "paragraph" && children(n).is_empty()
        && crate::native::equivalent(n, &node("paragraph", vec![]))
}

pub(crate) fn project(n: &Value) -> String {
    if plain_blank(n) {
        return String::new();
    }
    try_projection(n, false, false)
}

pub(crate) fn project_native(n: &Value) -> String {
    try_projection(n, true, false)
}

fn try_projection(n: &Value, nb: bool, precise_marks: bool) -> String {
    let child_source = |child: &Value| {
        // Nested Markdown parsers discard empty paragraphs at either end.
        // A standalone break keeps their position without a private record.
        if (!nb || matches!(ty(n), "blockquote" | "bulletList" | "taskList" | "orderedList"))
            && plain_blank(child)
        {
            "<br>".to_owned()
        } else {
            try_projection(child, nb, false)
        }
    };
    let layout = (nb && matches!(ty(n), "paragraph" | "heading" | "mathBlock"))
        .then(|| block_layout(n))
        .flatten();
    let candidate = match ty(n) {
        _ if nb && crate::annotations::valid_id(attr(n, "annotationId")) => {
            // Project the owner independently, then verify the complete attachment below.
            let mut owner = n.clone();
            let attrs = owner["attrs"].as_object_mut().unwrap();
            attrs.remove("annotationId");
            if attrs.is_empty() {
                owner.as_object_mut().unwrap().remove("attrs");
            }
            let source = project_native(&owner);
            if source.starts_with("::: native version=1\n") {
                return reserve(n);
            }
            format!(
                "{source}\n\n::: explain ref={}\n:::",
                attr(n, "annotationId")
            )
        }
        _ if nb && n["attrs"]["concealed"] == true => {
            let mut block = n.clone();
            block["attrs"].as_object_mut().unwrap().remove("concealed");
            format!("::: blur\n{}\n:::", project_native(&block))
        }
        _ if layout.is_some() => {
            let (label, block) = layout.unwrap();
            format!("::: {label}\n{}\n:::", project_native(&block))
        }
        "paragraph" if nb && children(n).is_empty() => "::: blank\n:::".to_owned(),
        "paragraph" | "heading" => {
            let mut s = String::new();
            if ty(n) == "heading" {
                s = "#".repeat(n["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6) as usize)
                    + " ";
            }
            let inline = children(n);
            let mut highlight_body = String::new();
            for (index, child) in inline.iter().enumerate() {
                let yellow = has_yellow_highlight(child);
                if !yellow {
                    append_highlight(
                        &mut s,
                        &mut highlight_body,
                        child["text"].as_str().unwrap_or(""),
                    );
                }
                if ty(child) == "hardBreak" {
                    s.push_str("  \n");
                    continue;
                }
                if ty(child) == "mathInline" {
                    let (open, close) = match attr(child, "delimiter") {
                        "\\(" => ("\\(", "\\)"),
                        _ => ("$", "$"),
                    };
                    s.push_str(open);
                    s.push_str(attr(child, "latex"));
                    s.push_str(close);
                    continue;
                }
                if ty(child) != "text" {
                    return reserve(n);
                }
                let marks = child["marks"].as_array().map_or(&[][..], Vec::as_slice);
                let mut part = text_payload(inline, index, &s, yellow, nb, precise_marks);
                for mark in marks.iter().rev() {
                    if is_yellow_highlight(mark) {
                        continue;
                    }
                    if let Some((cmd, arg)) = match ty(mark) {
                        "bold" if precise_marks => Some(("b", String::new())),
                        "italic" if precise_marks => Some(("i", String::new())),
                        "strike" if precise_marks => Some(("s", String::new())),
                        "underline" => Some(("u", String::new())),
                        "conceal" => Some(("blur", String::new())),
                        "subscript" => Some(("sub", String::new())),
                        "superscript" => Some(("sup", String::new())),
                        "highlight" => Some(("bg", format!("[{}]", attr(mark, "color")))),
                        "textColor" => Some(("color", format!("[{}]", attr(mark, "color")))),
                        "annotationReference" => {
                            Some(("note", format!("[ref={}]", attr(mark, "id"))))
                        }
                        _ => None,
                    } {
                        // CommonMark trims literal whitespace at the edges of a command payload.
                        part = format!("\\{cmd}{arg}{{{}}}", command_payload(&part));
                        continue;
                    }
                    let delimiter = match ty(mark) {
                        "bold" => "**",
                        "italic" => "*",
                        "strike" => "~~",
                        "code" => continue,
                        "link" => {
                            part = format!("[{part}]({})", attr(mark, "href"));
                            continue;
                        }
                        _ => return reserve(n),
                    };
                    part = format!("{delimiter}{part}{delimiter}");
                }
                if yellow {
                    // Adjacent styled leaves share one pair, so their delimiters
                    // never form a literal run of four equals signs.
                    highlight_body.push_str(&part);
                } else {
                    s.push_str(&part);
                }
            }
            append_highlight(&mut s, &mut highlight_body, "");
            s
        }
        "horizontalRule" => "---".into(),
        "annotationStore" => {
            if children(n).is_empty() {
                return reserve(n);
            }
            let mut defs = vec![];
            for body in children(n) {
                if ty(body) != "annotationBody" || !crate::annotations::valid_id(attr(body, "id")) {
                    return reserve(n);
                }
                let inner = children(body)
                    .iter()
                    .map(child_source)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                defs.push(format!("::: annotation {}\n{inner}\n:::", attr(body, "id")));
            }
            defs.join("\n\n")
        }
        "disclosure" | "githubAlert" => {
            let content = match children(n) {
                [only] if plain_blank(only) => String::new(),
                body => body.iter().map(child_source).collect::<Vec<_>>().join("\n\n"),
            };
            let mut header = if ty(n) == "disclosure" {
                format!(
                    "fold {}{}",
                    json!(attr(n, "title")),
                    if n["attrs"]["open"].as_bool().unwrap_or(true) {
                        " open"
                    } else {
                        ""
                    }
                )
            } else {
                let k = attr(n, "kind");
                if k.is_empty() {
                    "note".into()
                } else {
                    k.into()
                }
            };
            if ty(n) == "githubAlert" {
                for (field, key) in [
                    ("title", "title"),
                    ("icon", "icon"),
                    ("backgroundColor", "bg"),
                    ("borderColor", "border"),
                ] {
                    if let Some(v) = n["attrs"][field].as_str() {
                        header.push_str(&format!(" {key}={}", json!(v)));
                    }
                }
            }
            format!("::: {header}\n{content}\n:::")
        }
        "image" | "imageCollection" if nb => media_source::project(n).unwrap_or_else(|| reserve(n)),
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
                .map(child_source)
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
                let body = &children(item)[crate::list_item_body_start(item)..];
                let source = body
                    .iter()
                    .map(|child| {
                        if body.len() == 1 && plain_blank(child) {
                            String::new()
                        } else { child_source(child) }
                    })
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
            let body = rows.join("\n");
            let attrs = &n["attrs"];
            let mut params = String::new();
            if nb && ty(n) == "orderedList" {
                for (name, field) in [("style", "numberStyle"), ("numbering", "numbering")] {
                    if let Some(value) = attrs[field].as_str() {
                        params.push_str(&format!(" {name}={value}"));
                    }
                }
                if let Some(start) = attrs["start"].as_u64().filter(|&start| start == 1 || start > 999_999_999) {
                    params.push_str(&format!(" start={start}"));
                }
            }
            if params.is_empty() {
                body
            } else {
                format!("::: ordered{params}\n{body}\n:::")
            }
        }
        "table" if nb => crate::table::source::project(n, !precise_marks).unwrap_or_else(|| reserve(n)),
        "table" => table_markdown::project(n).unwrap_or_else(|| reserve(n)),
        "documentPresentation" if nb => format!("::: document table-style={}\n:::", attr(n, "tableStyle")),
        "documentPresentation" => table_markdown::project_style(n).unwrap_or_else(|| reserve(n)),
        "mathBlock" if attr(n, "delimiter") == "\\[" => format!("\\[\n{}\n\\]", attr(n, "latex")),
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
    let mut ids = std::collections::BTreeSet::new();
    crate::annotations::references(n, &mut ids);
    let blocks = if ids.is_empty() {
        parse(&candidate)
    } else {
        let defs = ids
            .iter()
            .map(|id| format!("::: annotation {id}\n正文\n:::\n\n"))
            .collect::<String>();
        parse(&(defs + &candidate))
    };
    if blocks.len() == if ids.is_empty() { 1 } else { 2 }
        && blocks
            .last()
            .unwrap()
            .node
            .as_ref()
            .is_some_and(|other| super::native::equivalent(n, other))
    {
        candidate
    } else if !precise_marks && ((nb && matches!(ty(n), "paragraph" | "heading" | "table"))
        || (matches!(ty(n), "paragraph" | "heading") && candidate.contains("=="))) {
        // CommonMark cannot close **标点：** before another CJK character.
        // Only use explicit commands when the shorter form changes the model.
        try_projection(n, nb, true)
    } else {
        reserve(n)
    }
}

fn block_layout(n: &Value) -> Option<(String, Value)> {
    let attrs = n.get("attrs")?.as_object()?;
    let bg = if ty(n) == "mathBlock" {
        "background"
    } else {
        "blockBackground"
    };
    let layout = attrs.get("textAlign").and_then(Value::as_str);
    let indent = attrs.get("indent").and_then(Value::as_u64).unwrap_or(0);
    let (label, fields): (_, &[&str]) = if let Some(color) = attrs.get(bg).and_then(Value::as_str) {
        (format!("bg {}", crate::directives::color(color)?), &[bg])
    } else if layout.is_some() || indent > 0 {
        let align = crate::directives::alignment(layout.unwrap_or("left"))?;
        let label = if indent > 0 {
            format!("{align} indent={indent}")
        } else {
            align.into()
        };
        (label, &["indent", "textAlign"])
    } else {
        return None;
    };
    let mut inner = n.clone();
    for &field in fields {
        inner["attrs"].as_object_mut()?.remove(field);
    }
    Some((label, inner))
}

pub(crate) fn reserve(n: &Value) -> String {
    format!("::: native version=1\n{}\n:::", n)
}
