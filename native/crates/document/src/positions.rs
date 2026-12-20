use crate::{Block, Document, attr, children, ty};
use serde_json::{Value, json};
use std::ops::Range;

const SOURCE: &str = "\0noteboard-source";
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticAnchor {
    pub block_index: usize,
    pub path: Vec<usize>,
    pub byte_in_value: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Span {
    path: Vec<usize>,
    source: Range<usize>,
    value_len: usize,
    // Only escaped JSON strings or transformed tokens need an offset table.
    points: Vec<(usize, usize)>,
}

pub(crate) fn tracked(mut n: Value, range: Range<usize>) -> Value {
    n[SOURCE] = json!([range.start, range.end]);
    n
}

pub(crate) fn tracked_range(n: &Value) -> Option<Range<usize>> {
    let marker = n.get(SOURCE)?.as_array()?;
    Some(marker.first()?.as_u64()? as usize..marker.get(1)?.as_u64()? as usize)
}

pub(crate) fn offset(n: &mut Value, base: usize) {
    if let Some(a) = n.get_mut(SOURCE).and_then(Value::as_array_mut) {
        for p in a.iter_mut().take(2) {
            if let Some(v) = p.as_u64() {
                *p = (v + base as u64).into();
            }
        }
    }
    for c in n
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        offset(c, base);
    }
    for c in n
        .get_mut("body")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        offset(c, base);
    }
}

pub(crate) fn untrack(n: &mut Value) {
    if let Some(o) = n.as_object_mut() {
        o.remove(SOURCE);
    }
    for c in n
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        untrack(c);
    }
}

fn value(n: &Value) -> Option<&str> {
    match ty(n) {
        "text" => n["text"].as_str(),
        "hardBreak" => Some("\n"),
        "paragraph" | "heading" if children(n).is_empty() => Some(""),
        "mathInline" | "mathBlock" => Some(attr(n, "latex")),
        "mermaidBlock" | "plantumlBlock" | "infographicBlock" => Some(attr(n, "code")),
        "image" => Some(attr(n, "alt")),
        _ => None,
    }
}

pub(crate) fn collect(source: &str, block: &mut Block) {
    let Some(n) = &mut block.node else {
        return;
    };
    gather(
        source,
        n,
        &mut vec![],
        &mut block.spans,
        &mut block.annotation_ranges,
    );
    block.spans.sort_by_key(|s| s.source.start);
}

fn gather(
    source: &str,
    n: &mut Value,
    path: &mut Vec<usize>,
    spans: &mut Vec<Span>,
    annotation_ranges: &mut Vec<(usize, Range<usize>)>,
) {
    if ty(n) == "annotationBody"
        && let (Some(&index), Some(range)) = (path.first(), tracked_range(n))
    {
        annotation_ranges.push((index, range));
    }
    let marker = n.as_object_mut().and_then(|m| m.remove(SOURCE));
    if let Some(a) = marker.as_ref().and_then(Value::as_array)
        && let (Some(start), Some(end), Some(val)) = (
            a.first().and_then(Value::as_u64),
            a.get(1).and_then(Value::as_u64),
            value(n),
        )
        && let Some(raw) = source.get(start as usize..end as usize)
    {
        let offset = start as usize;
        let (range, points) = if a.get(2) == Some(&Value::Bool(true)) {
            let range = offset + 1..end as usize - 1;
            let points = if &source[range.clone()] == val {
                vec![]
            } else {
                json_points(&source[range.clone()], range.start)
            };
            (range, points)
        } else if let Some(at) = raw.find(val) {
            (offset + at..offset + at + val.len(), vec![])
        } else {
            (
                offset..end as usize,
                vec![(0, offset), (val.len(), end as usize)],
            )
        };
        spans.push(Span {
            path: path.clone(),
            source: range,
            value_len: val.len(),
            points,
        });
    }
    let first_body = crate::list_item_body_start(n);
    for (i, c) in n
        .get_mut("content")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .enumerate()
    {
        if i < first_body {
            untrack(c);
            continue;
        }
        path.push(i);
        gather(source, c, path, spans, annotation_ranges);
        path.pop();
    }
}

fn json_points(s: &str, base: usize) -> Vec<(usize, usize)> {
    let mut out = vec![(0, base)];
    let mut i = 0;
    let mut v = 0;
    while i < s.len() {
        let n = if s.as_bytes()[i] != b'\\' {
            s[i..].chars().next().unwrap().len_utf8()
        } else if s.as_bytes().get(i + 1) == Some(&b'u') {
            let high = s
                .get(i + 2..i + 6)
                .and_then(|v| u16::from_str_radix(v, 16).ok())
                .unwrap_or(0);
            if (0xd800..=0xdbff).contains(&high) {
                12
            } else {
                6
            }
        } else {
            2
        };
        let Some(token) = s.get(i..i + n) else {
            break;
        };
        let bytes = if token.starts_with('\\') {
            serde_json::from_str::<String>(&format!("\"{token}\"")).map_or(0, |s| s.len())
        } else {
            n
        };
        i += n;
        v += bytes;
        out.push((v, base + i));
    }
    out
}

impl Span {
    fn to_source(&self, v: usize) -> Option<usize> {
        if v > self.value_len {
            return None;
        }
        if self.points.is_empty() {
            return Some(self.source.start + v);
        }
        let i = self.points.binary_search_by_key(&v, |p| p.0).ok()?;
        Some(self.points[i].1)
    }
    fn to_value(&self, s: usize) -> usize {
        let p = s.clamp(self.source.start, self.source.end);
        if self.points.is_empty() {
            return p - self.source.start;
        }
        let i = self.points.partition_point(|v| v.1 <= p).saturating_sub(1);
        self.points[i].0
    }
}

impl Block {
    /// Map a source byte to a text/TeX/diagram leaf, snapping markup to the
    /// nearest semantic boundary. Equal text in another node has a distinct path.
    pub fn semantic_anchor_at(&self, byte: usize) -> Option<(Vec<usize>, usize)> {
        if !self.range.contains(&byte)
            && byte != self.range.end
            && !self.spans.iter().any(|s| s.source.contains(&byte))
        {
            return None;
        }
        let i = self.spans.partition_point(|s| s.source.end < byte);
        let next = self.spans.get(i);
        let previous = i.checked_sub(1).and_then(|i| self.spans.get(i));
        let nearest = match (previous, next) {
            (Some(a), Some(b))
                if byte.saturating_sub(a.source.end) < b.source.start.saturating_sub(byte) =>
            {
                a
            }
            (_, Some(b)) => b,
            (Some(a), None) => a,
            _ => return Some((vec![], 0)),
        };
        Some((nearest.path.clone(), nearest.to_value(byte)))
    }
    pub fn source_byte_at(&self, path: &[usize], value_byte: usize) -> Option<usize> {
        if path.is_empty() && value_byte == 0 && self.spans.is_empty() {
            return Some(self.range.start);
        }
        let mut n = self.node.as_ref()?;
        for &i in path {
            n = children(n).get(i)?;
        }
        if !value(n)?.is_char_boundary(value_byte) {
            return None;
        }
        self.spans
            .iter()
            .find(|s| s.path == path)?
            .to_source(value_byte)
    }
}
impl Document {
    pub fn semantic_anchor_at(&self, byte: usize) -> Option<SemanticAnchor> {
        if !self.source().is_char_boundary(byte) {
            return None;
        }
        let blocks = self.block_slice();
        // Annotation bodies can occupy source inside the owning paragraph.
        let located = blocks.iter().enumerate().find(|(_, b)| {
            matches!(&b.kind,crate::BlockKind::Native(s) if s=="annotationStore")
                && b.spans.iter().any(|s| s.source.contains(&byte))
        });
        let (i, b) = if let Some(pair) = located {
            pair
        } else {
            let i = blocks
                .partition_point(|b| {
                    b.range.end < byte || b.range.end == byte && b.range.is_empty() && !b.is_blank_line()
                })
                .min(blocks.len().checked_sub(1)?);
            (i, &blocks[i])
        };
        let (path, byte_in_value) = b.semantic_anchor_at(if located.is_some() {
            byte
        } else {
            byte.clamp(b.range.start, b.range.end)
        })?;
        Some(SemanticAnchor {
            block_index: i,
            path,
            byte_in_value,
        })
    }
    pub fn source_byte_at(&self, a: &SemanticAnchor) -> Option<usize> {
        self.block_slice()
            .get(a.block_index)?
            .source_byte_at(&a.path, a.byte_in_value)
    }
}

// Read structural offsets from the author's JSON tokens. Each recursion follows
// the actual content array or attrs object and never searches for visible text.
pub(crate) fn track_json(raw: &str, base: usize, n: &mut Value) {
    let mut read = JsonRanges { s: raw, p: 0, base };
    let _ = read.object(n, false);
}
struct JsonRanges<'a> {
    s: &'a str,
    p: usize,
    base: usize,
}
impl JsonRanges<'_> {
    fn space(&mut self) {
        while self
            .s
            .as_bytes()
            .get(self.p)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.p += 1;
        }
    }
    fn eat(&mut self, b: u8) -> bool {
        self.space();
        if self.s.as_bytes().get(self.p) == Some(&b) {
            self.p += 1;
            true
        } else {
            false
        }
    }
    fn string(&mut self) -> Option<Range<usize>> {
        self.space();
        let first = self.p;
        if !self.eat(b'"') {
            return None;
        }
        while self.p < self.s.len() {
            let b = self.s.as_bytes()[self.p];
            self.p += 1;
            if b == b'"' {
                return Some(first..self.p);
            }
            if b == b'\\' {
                self.p += 1;
            }
        }
        None
    }
    fn skip(&mut self) -> Option<()> {
        self.space();
        let mut d = serde_json::Deserializer::from_str(&self.s[self.p..]).into_iter::<Value>();
        d.next()?.ok()?;
        self.p += d.byte_offset();
        Some(())
    }
    fn object(&mut self, n: &mut Value, attributes: bool) -> Option<()> {
        self.space();
        let start = self.p;
        if !self.eat(b'{') {
            return None;
        }
        loop {
            if self.eat(b'}') {
                return Some(());
            }
            let key = self.string()?;
            let key: String = serde_json::from_str(&self.s[key]).ok()?;
            if !self.eat(b':') {
                return None;
            }
            if !attributes && key == "content" && n["content"].is_array() {
                if !self.eat(b'[') {
                    return None;
                }
                for (i, c) in n["content"].as_array_mut()?.iter_mut().enumerate() {
                    if i > 0 && !self.eat(b',') {
                        return None;
                    }
                    self.object(c, false)?;
                }
                if !self.eat(b']') {
                    return None;
                }
            } else if !attributes && key == "attrs" && n["attrs"].is_object() {
                self.object(n, true)?;
            } else if (!attributes && key == "text" && ty(n) == "text")
                || (attributes
                    && matches!(
                        (ty(n), key.as_str()),
                        ("mathInline" | "mathBlock", "latex")
                            | (
                                "mermaidBlock" | "plantumlBlock" | "infographicBlock",
                                "code"
                            )
                            | ("image", "alt")
                    ))
            {
                let r = self.string()?;
                n[SOURCE] = json!([self.base + r.start, self.base + r.end, true]);
            } else {
                self.skip()?;
            }
            if self.eat(b'}') {
                if !attributes
                    && (matches!(ty(n), "annotationBody" | "hardBreak")
                        || matches!(ty(n), "heading" | "paragraph") && children(n).is_empty())
                {
                    n[SOURCE] = json!([self.base + start, self.base + self.p]);
                }
                return Some(());
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }
}
