use dom_query::{Document, NodeRef};
use serde_json::{Value, json};
use std::{borrow::Cow, io};
use url::Url;

const MAX_NODES: usize = 1_000_000;
const MAX_SCHEMA_DEPTH: usize = 48;
const MAX_CELLS: usize = 100_000;

fn attr(node: NodeRef<'_>, k: &str) -> String {
    node.attr(k).map(|s| s.to_string()).unwrap_or_default()
}

fn target(raw: &str, base: Option<&Url>, image: bool) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return None;
    }
    if s.starts_with('#') && !image {
        return Some(s.into());
    }
    if let Ok(u) = Url::parse(s) {
        return match u.scheme() {
            "https" | "http" => Some(s.into()),
            "mailto" | "tel" if !image => Some(s.into()),
            "data" if image => {
                let (mime, data) = s.split_once(',')?;
                let valid = [
                    "data:image/png;base64",
                    "data:image/jpeg;base64",
                    "data:image/bmp;base64",
                    "data:image/webp;base64",
                    "data:image/gif;base64",
                ]
                .iter()
                .any(|m| mime.eq_ignore_ascii_case(m));
                (valid
                    && !data.is_empty()
                    && data
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)))
                .then(|| s.into())
            }
            _ => None,
        };
    }
    if let Some(base) = base {
        let resolved = base.join(s).ok()?;
        return matches!(resolved.scheme(), "https" | "http").then(|| resolved.into());
    }
    (!s.contains('\\') && !s.starts_with("//")).then(|| s.into())
}

struct Frame {
    kind: &'static str,
    attrs: Value,
    blocks: Vec<Value>,
    inline: Vec<Value>,
}
fn container(kind: &str, items: Vec<Value>) -> Value {
    if items.is_empty() {
        json!({"type":kind})
    } else {
        json!({"type":kind,"content":items})
    }
}
impl Frame {
    fn new(kind: &'static str, attrs: Value) -> Self {
        Self {
            kind,
            attrs,
            blocks: vec![],
            inline: vec![],
        }
    }
    fn text(&mut self, text: &str, marks: &[Value]) {
        let mut folded = String::with_capacity(text.len());
        let mut space = self.inline.is_empty()
            || self.inline.last().is_some_and(|v| {
                v["type"] == "hardBreak" || v["text"].as_str().is_some_and(|s| s.ends_with(' '))
            });
        for ch in text.chars() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{000c}') {
                if !space {
                    folded.push(' ');
                }
                space = true;
            } else {
                space = false;
                folded.push(ch);
            }
        }
        if folded.is_empty() {
            return;
        }
        if let Some(last) = self.inline.last_mut() {
            let same = last
                .get("marks")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
                == marks;
            if same && let Some(Value::String(s)) = last.get_mut("text") {
                s.push_str(&folded);
                return;
            }
        }
        let mut value = json!({"type":"text","text":folded});
        if !marks.is_empty() {
            value["marks"] = marks.into();
        }
        self.inline.push(value);
    }
    fn flush(&mut self) {
        if let Some(last) = self.inline.last_mut()
            && let Some(Value::String(s)) = last.get_mut("text")
            && s.ends_with(' ')
        {
            s.pop();
            if s.is_empty() {
                self.inline.pop();
            }
        }
        if !self.inline.is_empty() {
            self.blocks
                .push(container("paragraph", std::mem::take(&mut self.inline)));
        }
    }
    fn block(&mut self, block: Value) {
        self.flush();
        self.blocks.push(block);
    }
    fn finish(mut self) -> Vec<Value> {
        self.flush();
        match self.kind {
            "root" => return self.blocks,
            "paragraph" | "heading" => {
                if self.blocks.is_empty() {
                    self.blocks.push(container("paragraph", vec![]));
                }
                if self.kind == "heading" && self.blocks[0]["type"] == "paragraph" {
                    self.blocks[0]["type"] = self.kind.into();
                    self.blocks[0]["attrs"] = self.attrs;
                }
                return self.blocks;
            }
            "bulletList" | "orderedList" => self.blocks.retain(|v| v["type"] == "listItem"),
            "table" => self.blocks.retain(|v| v["type"] == "tableRow"),
            "tableRow" => self
                .blocks
                .retain(|v| v["type"] == "tableCell" || v["type"] == "tableHeader"),
            "listItem" | "tableHeader" | "tableCell" | "blockquote" if self.blocks.is_empty() => {
                self.blocks.push(container("paragraph", vec![]))
            }
            _ => (),
        }
        if self.kind == "listItem" && self.blocks[0]["type"] != "paragraph" {
            self.blocks.insert(0, container("paragraph", vec![]));
        }
        if self.blocks.is_empty() {
            return vec![];
        }
        let mut value = container(self.kind, self.blocks);
        if !self.attrs.is_null() {
            value["attrs"] = self.attrs;
        }
        vec![value]
    }
}

enum Event<'a> {
    Enter(NodeRef<'a>),
    Exit {
        marks: usize,
        frame: bool,
        boundary: bool,
    },
}

fn boundary(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "article"
            | "section"
            | "aside"
            | "header"
            | "footer"
            | "main"
            | "address"
            | "figure"
            | "figcaption"
            | "dd"
            | "dt"
    )
}

fn add_mark(marks: &mut Vec<Value>, mark: Value) {
    if marks.iter().all(|old| old["type"] != mark["type"]) {
        marks.push(mark);
    }
}

fn formula(n: NodeRef<'_>, tag: &str, fuel: &mut usize) -> Option<Value> {
    let class = n.attr("class");
    let class_has = |name| {
        class
            .as_ref()
            .is_some_and(|c| c.split_ascii_whitespace().any(|s| s == name))
    };
    let display = n.attr("data-math-block").is_some()
        || class_has("katex-display")
        || attr(n, "display") == "block";
    let script_type = (tag == "script").then(|| attr(n, "type").to_ascii_lowercase());
    let script = script_type
        .as_ref()
        .is_some_and(|s| s.split(';').next().unwrap_or("").trim() == "math/tex");
    let own = n.attr("data-math-inline").is_some() || n.attr("data-math-block").is_some();
    if !own && !script && tag != "math" && !class_has("katex") && !class_has("katex-display") {
        return None;
    }
    let latex = if own {
        n.attr("latex").or_else(|| n.attr("data-latex"))?
    } else if script {
        n.text()
    } else {
        let mut found = None;
        for child in n.descendants_it() {
            *fuel = fuel.checked_sub(1)?;
            if child.node_name().as_deref() == Some("annotation")
                && matches!(
                    attr(child, "encoding").trim().to_ascii_lowercase().as_str(),
                    "application/x-tex" | "application/x-latex"
                )
            {
                found = Some(child.text());
                break;
            }
        }
        found?
    };
    let block = display || script_type.is_some_and(|s| s.replace(' ', "").contains("mode=display"));
    Some(
        json!({"type":if block {"mathBlock"} else {"mathInline"},"attrs":{"latex":latex.as_ref()}}),
    )
}

// Keep the structural ancestors of a selected fragment, e.g. a selection starting
// inside an anchor, an ordered list, or part of a table row. The arena traversal is
// iterative so presentation wrappers do not consume the application call stack.
fn prune_selection(root: NodeRef<'_>) -> io::Result<()> {
    let mut walk = vec![(root, false)];
    let mut keep = Vec::new();
    let mut inside = false;
    let mut count = 0;
    while let Some((n, end)) = walk.pop() {
        if end {
            let retained = keep.pop().unwrap();
            if retained {
                if let Some(p) = keep.last_mut() {
                    *p = true;
                }
            } else if n.id != root.id {
                n.remove_from_parent();
            }
            continue;
        }
        count += 1;
        if count > MAX_NODES {
            return Err(io::Error::other("剪贴板包含过多 HTML 节点。"));
        }
        if n.is_comment() {
            n.query(|v| {
                if let dom_query::NodeData::Comment { contents } = &v.data {
                    match contents.trim() {
                        "StartFragment" => inside = true,
                        "EndFragment" => inside = false,
                        _ => (),
                    }
                }
            });
            n.remove_from_parent();
            continue;
        }
        keep.push(inside);
        walk.push((n, true));
        walk.extend(n.children_it(true).map(|c| (c, false)));
    }
    Ok(())
}

pub(super) fn convert(
    html: &str,
    source_url: Option<&str>,
    marked: bool,
    plain: Option<&str>,
) -> io::Result<Vec<Value>> {
    if html
        .bytes()
        .filter(|b| *b == b'<')
        .take(2 * MAX_NODES + 1)
        .count()
        > 2 * MAX_NODES
    {
        return Err(io::Error::other("剪贴板包含过多 HTML 节点。"));
    }
    let first_tag = html
        .trim_start()
        .split([' ', '\t', '\n', '\r', '>'])
        .next()
        .unwrap_or("");
    let html = if first_tag.eq_ignore_ascii_case("<td") || first_tag.eq_ignore_ascii_case("<th") {
        Cow::Owned(format!("<table><tr>{html}</tr></table>"))
    } else if ["<tr", "<tbody", "<thead", "<tfoot"]
        .iter()
        .any(|t| first_tag.eq_ignore_ascii_case(t))
    {
        Cow::Owned(format!("<table>{html}</table>"))
    } else if first_tag.eq_ignore_ascii_case("<li") {
        Cow::Owned(format!("<ul>{html}</ul>"))
    } else {
        Cow::Borrowed(html)
    };
    let doc = if marked {
        Document::from(html.as_ref())
    } else {
        Document::fragment(html.as_ref())
    };
    if marked {
        prune_selection(doc.root())?;
    }
    if let Some(nodes) = plain.and_then(|p| crate::markdown::from_wrapper(doc.root(), p)) {
        return Ok(nodes);
    }
    let source = source_url
        .and_then(|u| Url::parse(u).ok())
        .filter(|u| matches!(u.scheme(), "https" | "http"));
    let mut frames = vec![Frame::new("root", Value::Null)];
    let mut marks = Vec::new();
    let mut pending = vec![Event::Enter(doc.root())];
    let mut visits = 0;
    let mut cell_count = 0usize;
    let mut fuel = MAX_NODES;
    while let Some(event) = pending.pop() {
        let n = match event {
            Event::Enter(n) => n,
            Event::Exit {
                marks: len,
                frame,
                boundary,
            } => {
                marks.truncate(len);
                if frame {
                    let completed = frames.pop().unwrap().finish();
                    let parent = frames.last_mut().unwrap();
                    for b in completed {
                        parent.block(b);
                    }
                } else if boundary {
                    frames.last_mut().unwrap().flush();
                }
                continue;
            }
        };
        visits += 1;
        if visits > MAX_NODES || fuel == 0 {
            return Err(io::Error::other("剪贴板包含过多 HTML 节点。"));
        }
        let parent = frames.last_mut().unwrap();
        if n.is_text() {
            parent.text(n.text().as_ref(), &marks);
            continue;
        }
        let node_name = n.node_name();
        let tag = node_name.as_deref().unwrap_or("");
        if let Some(math) = formula(n, tag, &mut fuel) {
            if math["type"] == "mathBlock" {
                parent.block(math);
            } else {
                parent.inline.push(math);
            }
            continue;
        }
        let style = n.attr("style");
        if matches!(
            tag,
            "head"
                | "meta"
                | "script"
                | "style"
                | "title"
                | "noscript"
                | "template"
                | "svg"
                | "iframe"
                | "object"
                | "button"
                | "input"
                | "nav"
        ) || n.attr("hidden").is_some()
            || style.as_ref().is_some_and(|s| {
                s.split(';').any(|decl| {
                    decl.split_once(':').is_some_and(|(k, v)| {
                        matches!(
                            (k.trim(), v.trim()),
                            ("display", "none")
                                | ("visibility", "hidden")
                                | ("content-visibility", "hidden")
                        )
                    })
                })
            })
        {
            continue;
        }
        match tag {
            "hr" => {
                parent.block(json!({"type":"horizontalRule"}));
                continue;
            }
            "br" => {
                parent.inline.push(json!({"type":"hardBreak"}));
                continue;
            }
            "img" => {
                let alt = attr(n, "alt");
                if let Some(src) = target(&attr(n, "src"), source.as_ref(), true) {
                    parent.block(json!({"type":"image","attrs":{"src":src,"alt":alt}}));
                } else {
                    parent.text(&alt, &marks);
                }
                continue;
            }
            "pre" => {
                let code_tag = n
                    .children_it(false)
                    .find(|c| c.node_name().as_deref() == Some("code"))
                    .unwrap_or(n);
                let class = attr(code_tag, "class");
                let lang = class
                    .split_ascii_whitespace()
                    .find_map(|s| s.strip_prefix("language-"))
                    .map(str::to_owned)
                    .or_else(|| code_tag.attr("data-language").map(|s| s.to_string()))
                    .unwrap_or_default();
                let text = n.text().to_string();
                if matches!(lang.as_str(), "mermaid" | "plantuml" | "infographic") {
                    parent.block(json!({"type":format!("{lang}Block"),"attrs":{"code":text}}));
                } else {
                    let mut block = container(
                        "codeBlock",
                        if text.is_empty() {
                            vec![]
                        } else {
                            vec![json!({"type":"text","text":text})]
                        },
                    );
                    if !lang.is_empty() {
                        block["attrs"] = json!({"language":lang});
                    }
                    parent.block(block);
                }
                continue;
            }
            _ => (),
        }
        let mut attrs = Value::Null;
        let kind = match tag {
            "p" => Some("paragraph"),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                attrs = json!({"level":tag.as_bytes()[1]-b'0'});
                Some("heading")
            }
            "blockquote" => Some("blockquote"),
            "ul" => Some("bulletList"),
            "ol" => {
                if let Ok(start) = attr(n, "start").parse::<u32>() {
                    attrs = json!({"start":start});
                }
                Some("orderedList")
            }
            "li" => Some("listItem"),
            "table" => Some("table"),
            "tr" => Some("tableRow"),
            "td" | "th" => {
                let span = |k| attr(n, k).parse::<usize>().unwrap_or(1).max(1);
                let (w, h) = (span("colspan"), span("rowspan"));
                cell_count = cell_count.saturating_add(w.saturating_mul(h));
                if cell_count > MAX_CELLS {
                    return Err(io::Error::other("剪贴板表格过大。"));
                }
                if w != 1 || h != 1 {
                    attrs = json!({"colspan":w,"rowspan":h});
                }
                Some(if tag == "td" {
                    "tableCell"
                } else {
                    "tableHeader"
                })
            }
            _ => None,
        };
        let old_marks = marks.len();
        match tag {
            "strong" | "b" => add_mark(&mut marks, json!({"type":"bold"})),
            "em" | "i" => add_mark(&mut marks, json!({"type":"italic"})),
            "u" => add_mark(&mut marks, json!({"type":"underline"})),
            "del" | "s" | "strike" => add_mark(&mut marks, json!({"type":"strike"})),
            "code" => add_mark(&mut marks, json!({"type":"code"})),
            "a" => {
                if let Some(href) = target(&attr(n, "href"), source.as_ref(), false) {
                    add_mark(&mut marks, json!({"type":"link","attrs":{"href":href}}));
                }
            }
            _ => (),
        }
        if let Some(k) = kind {
            parent.flush();
            if frames.len() >= MAX_SCHEMA_DEPTH {
                return Err(io::Error::other("剪贴板文档结构过深。"));
            }
            frames.push(Frame::new(k, attrs));
        } else if boundary(tag) {
            parent.flush();
        }
        pending.push(Event::Exit {
            marks: old_marks,
            frame: kind.is_some(),
            boundary: boundary(tag),
        });
        pending.extend(n.children_it(true).map(Event::Enter));
    }
    Ok(frames.pop().unwrap().finish())
}
