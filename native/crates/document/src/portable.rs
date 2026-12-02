use crate::{Document, EditError, attr, children, markdown, set_children, ty};
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write as _, path::Path};

impl Document {
    /// The linked Markdown sidecar contains portable Markdown and standard HTML
    /// where GFM cannot represent the structure. The NB tree remains authoritative.
    pub fn portable_markdown(&self, reference_root: Option<&Path>) -> Result<String, EditError> {
        let blocks = self.block_slice();
        let mut export = Export {
            reference_root,
            ids: HashMap::new(),
            notes: vec![],
            bodies: HashMap::new(),
        };
        for block in blocks {
            let node = block
                .node
                .as_ref()
                .ok_or_else(|| EditError(block.text.clone()))?;
            if ty(node) == "annotationStore" {
                for body in children(node) {
                    let id = attr(body, "id");
                    if id.is_empty() || export.bodies.insert(id, body).is_some() {
                        return Err(EditError(
                            "补充说明 ID 缺失或重复，无法同步 Markdown。".into(),
                        ));
                    }
                }
            } else {
                export.index_notes(node);
            }
        }
        let mut output = Vec::new();
        for block in blocks {
            for node in export.project(block.node.as_ref().unwrap()) {
                output.push(render(&node));
            }
        }
        if !export.notes.is_empty() {
            output.push("## 补充说明".into());
            for id in &export.notes {
                let body = export.bodies.get(id).ok_or_else(|| {
                    EditError(format!("补充说明 {id} 缺少正文，无法同步 Markdown。"))
                })?;
                output.push(format!("**\\[{}\\]**", export.ids[id]));
                for child in children(body) {
                    output.extend(export.project(child).iter().map(render));
                }
            }
        }
        Ok(output.join("\n\n"))
    }
}

struct Export<'a> {
    reference_root: Option<&'a Path>,
    ids: HashMap<&'a str, usize>,
    notes: Vec<&'a str>,
    bodies: HashMap<&'a str, &'a Value>,
}

impl<'a> Export<'a> {
    fn index_notes(&mut self, node: &'a Value) {
        for id in [reference(node), attr(node, "annotationId")] {
            if !id.is_empty() && !self.ids.contains_key(id) {
                self.notes.push(id);
                self.ids.insert(id, self.notes.len());
            }
        }
        for child in children(node) {
            self.index_notes(child);
        }
    }

    fn marker(&self, id: &str) -> Option<Value> {
        self.ids.get(id).map(|n| markdown::text(&format!("[{n}]")))
    }

    fn project(&self, node: &Value) -> Vec<Value> {
        let kind = ty(node);
        if matches!(
            kind,
            "annotationStore" | "annotationBody" | "documentPresentation"
        ) {
            return vec![];
        }
        let mut content = vec![];
        for (index, child) in children(node).iter().enumerate() {
            content.extend(self.project(child));
            let reference = reference(child);
            let next = children(node).get(index + 1).map_or("", self::reference);
            if reference != next {
                content.extend(self.marker(reference));
            }
        }
        let mut result = match kind {
            "authoringRaw" => vec![markdown::node("codeBlock", content)],
            "nativeError" => vec![markdown::node(
                "codeBlock",
                vec![markdown::text(attr(node, "raw"))],
            )],
            "disclosure" => {
                let title = attr(node, "title");
                let heading = json!({"type":"text", "text":if title.is_empty() { "折叠内容" } else { title }, "marks":[{"type":"bold"}]});
                let mut blocks = vec![markdown::node("paragraph", vec![heading])];
                blocks.extend(content);
                blocks
            }
            "githubAlert" => vec![markdown::node("blockquote", content)],
            "imageCollection" => vec![self.image_grid(node, content)],
            "imageSlot" => vec![markdown::node("tableCell", content)],
            "text" | "paragraph" | "heading" | "hardBreak" | "horizontalRule" | "blockquote"
            | "bulletList" | "orderedList" | "taskList" | "listItem" | "taskItem" | "table"
            | "tableRow" | "tableCell" | "tableHeader" | "image" | "mathInline" | "mathBlock"
            | "codeBlock" | "mermaidBlock" | "plantumlBlock" | "infographicBlock" => {
                let mut clean = node.clone();
                let fields: &[&str] = match kind {
                    "heading" => &["level"],
                    "orderedList" => &["start"],
                    "taskItem" => &["checked"],
                    "tableCell" | "tableHeader" => &["colspan", "rowspan"],
                    "image" => &["alt", "title", "src"],
                    "mathInline" | "mathBlock" => &["latex"],
                    "codeBlock" => &["language"],
                    "mermaidBlock" | "plantumlBlock" | "infographicBlock" => &["code"],
                    _ => &[],
                };
                if kind == "image" {
                    if let Some(src) = clean["attrs"]["src"]
                        .as_str()
                        .and_then(|src| self.rebase(src))
                    {
                        clean["attrs"]["src"] = src.into();
                    }
                } else if matches!(kind, "tableCell" | "tableHeader") {
                    // Unit spans need no explicit presentation attributes.
                    if let Some(attrs) = clean.get_mut("attrs").and_then(Value::as_object_mut) {
                        attrs.retain(|k, v| {
                            !matches!(&**k, "colspan" | "rowspan")
                                || v.as_u64().is_some_and(|span| span > 1)
                        });
                    }
                }
                if let Some(attrs) = clean.get_mut("attrs").and_then(Value::as_object_mut) {
                    attrs.retain(|key, value| fields.contains(&key.as_str()) && !value.is_null());
                    if attrs.is_empty() {
                        clean.as_object_mut().unwrap().remove("attrs");
                    }
                }
                if let Some(marks) = clean.get_mut("marks").and_then(Value::as_array_mut) {
                    marks.retain(|m| {
                        matches!(ty(m), "bold" | "italic" | "strike" | "code" | "link")
                    });
                    for mark in marks {
                        if ty(mark) == "link" {
                            let href = attr(mark, "href");
                            let url = self.rebase(href).unwrap_or_else(|| href.to_owned());
                            *mark = json!({"type":"link","attrs":{"href":url}});
                        }
                    }
                }
                if matches!(kind, "paragraph" | "heading") {
                    content.extend(self.marker(attr(node, "annotationId")));
                }
                set_children(&mut clean, content);
                vec![clean]
            }
            _ => vec![markdown::node(
                "codeBlock",
                vec![markdown::text(&node.to_string())],
            )],
        };
        if matches!(kind, "image" | "table") {
            let mut parts: Vec<_> = node["attrs"]["captionContent"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|n| self.project(n))
                .collect();
            let caption = attr(node, "caption");
            if parts.is_empty() && !caption.is_empty() {
                parts.push(markdown::text(caption));
            }
            if !parts.is_empty() {
                result.push(markdown::node("paragraph", parts));
            }
        }
        if !matches!(kind, "paragraph" | "heading")
            && let Some(marker) = self.marker(attr(node, "annotationId"))
        {
            result.push(markdown::node("paragraph", vec![marker]));
        }
        result
    }

    fn image_grid(&self, node: &Value, mut cells: Vec<Value>) -> Value {
        let columns = node["attrs"]["columns"].as_u64().unwrap_or(2).clamp(1, 16) as usize;
        let remainder = cells.len() % columns;
        if remainder > 0 {
            cells.resize_with(cells.len() + columns - remainder, || {
                markdown::node("tableCell", vec![])
            });
        }
        let rows = cells
            .chunks(columns)
            .map(|row| markdown::node("tableRow", row.to_vec()))
            .collect();
        markdown::node("table", rows)
    }

    fn rebase(&self, reference: &str) -> Option<String> {
        let directory = self.reference_root?;
        if reference.is_empty()
            || reference.starts_with(['/', '\\', '#'])
            || reference
                .split('/')
                .next()
                .is_some_and(|part| part.contains(':'))
        {
            return None;
        }
        Some(
            directory
                .join(reference)
                .to_string_lossy()
                .replace('\\', "/"),
        )
    }
}

fn reference(node: &Value) -> &str {
    node["marks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| ty(m) == "annotationReference")
        .map_or("", |m| attr(m, "id"))
}

fn render(node: &Value) -> String {
    let authored = markdown::project(node);
    if !authored.starts_with("::: native version=1\n") {
        return authored;
    }
    let mut html = String::new();
    render_html(node, &mut html);
    html
}

fn render_html(node: &Value, html: &mut String) {
    let kind = ty(node);
    let heading = format!(
        "h{}",
        node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6)
    );
    let tag = match kind {
        "paragraph" => "p",
        "heading" => &heading,
        "blockquote" => "blockquote",
        "bulletList" | "taskList" => "ul",
        "orderedList" => "ol",
        "listItem" | "taskItem" => "li",
        "table" => "table",
        "tableRow" => "tr",
        "tableCell" => "td",
        "tableHeader" => "th",
        "codeBlock" | "mathBlock" | "mermaidBlock" | "plantumlBlock" | "infographicBlock" => "pre",
        "mathInline" => "span",
        "text" => {
            let mut tags = Vec::new();
            for mark in node["marks"].as_array().into_iter().flatten() {
                let tag = match ty(mark) {
                    "bold" => "strong",
                    "italic" => "em",
                    "strike" => "s",
                    "code" => "code",
                    "link" => "a",
                    _ => continue,
                };
                html.push('<');
                html.push_str(tag);
                if tag == "a" {
                    write!(html, " href=\"{}\"", escape(attr(mark, "href"))).unwrap();
                }
                html.push('>');
                tags.push(tag);
            }
            html.push_str(&escape(node["text"].as_str().unwrap_or("")));
            for tag in tags.into_iter().rev() {
                write!(html, "</{tag}>").unwrap();
            }
            return;
        }
        "image" => {
            write!(
                html,
                "<img src=\"{}\" alt=\"{}\">",
                escape(attr(node, "src")),
                escape(attr(node, "alt"))
            )
            .unwrap();
            return;
        }
        "horizontalRule" => {
            html.push_str("<hr>");
            return;
        }
        "hardBreak" => {
            html.push_str("<br>");
            return;
        }
        _ => "div",
    };
    write!(html, "<{tag}").unwrap();
    for field in ["colspan", "rowspan", "start"] {
        if let Some(value) = node["attrs"][field].as_u64() {
            write!(html, " {field}=\"{value}\"").unwrap();
        }
    }
    html.push('>');
    match kind {
        "mathInline" => write!(html, "${}$", escape(attr(node, "latex"))).unwrap(),
        "mathBlock" => write!(html, "$$\n{}\n$$", escape(attr(node, "latex"))).unwrap(),
        "mermaidBlock" | "plantumlBlock" | "infographicBlock" => {
            write!(html, "<code>{}</code>", escape(attr(node, "code"))).unwrap();
        }
        "taskItem" => {
            html.push_str(if node["attrs"]["checked"] == true {
                "[x] "
            } else {
                "[ ] "
            });
        }
        _ => {}
    }
    for child in children(node) {
        render_html(child, html);
    }
    write!(html, "</{tag}>").unwrap();
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
