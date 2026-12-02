use std::{fmt::Write as _, io};

use serde_json::Value;
use url::Url;

use super::structured::{MAX_BYTES, attr, children, kind};

pub(super) fn html_format(nodes: &[Value], base: Option<&Url>) -> io::Result<Vec<u8>> {
    let mut body = String::new();
    for node in nodes {
        render(node, &mut body, base);
        if body.len() > MAX_BYTES {
            return Err(io::Error::other("剪贴板 HTML 过大，请分段复制。"));
        }
    }
    let prefix = "<html><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let header = |html_start, html_end, fragment_start, fragment_end| {
        format!(
            "Version:0.9\r\nStartHTML:{html_start:010}\r\nEndHTML:{html_end:010}\r\nStartFragment:{fragment_start:010}\r\nEndFragment:{fragment_end:010}\r\n"
        )
    };
    let html_start = header(0, 0, 0, 0).len();
    let fragment_start = html_start + prefix.len();
    let fragment_end = fragment_start + body.len();
    let html_end = fragment_end + suffix.len();
    if html_end >= MAX_BYTES {
        return Err(io::Error::other("剪贴板 HTML 过大，请分段复制。"));
    }
    let mut output = header(html_start, html_end, fragment_start, fragment_end);
    output.push_str(prefix);
    output.push_str(&body);
    output.push_str(suffix);
    output.push('\0');
    Ok(output.into_bytes())
}

fn render(node: &Value, output: &mut String, base: Option<&Url>) {
    let node_type = kind(node);
    if matches!(
        node_type,
        "annotationStore" | "annotationBody" | "documentPresentation"
    ) {
        return;
    }
    let heading;
    let tag = match node_type {
        "paragraph" => "p",
        "heading" => {
            heading = format!(
                "h{}",
                node["attrs"]["level"].as_u64().unwrap_or(1).clamp(1, 6)
            );
            &heading
        }
        "blockquote" | "githubAlert" => "blockquote",
        "disclosure" => "details",
        "unorderedList" | "bulletList" | "taskList" => "ul",
        "orderedList" => "ol",
        "listItem" | "taskItem" => "li",
        "table" => "table",
        "tableRow" => "tr",
        "tableCell" => "td",
        "tableHeader" => "th",
        "codeBlock" | "mathBlock" | "mermaidBlock" | "plantumlBlock" | "infographicBlock"
        | "nativeError" => "pre",
        "mathInline" => "span",
        "text" => {
            render_text(node, output);
            return;
        }
        "image" => {
            render_image(node, output, base);
            return;
        }
        "hardBreak" => {
            output.push_str("<br>");
            return;
        }
        "horizontalRule" => {
            output.push_str("<hr>");
            return;
        }
        _ => "div",
    };
    let _ = write!(output, "<{tag}");
    for prop in ["rowspan", "colspan", "start"] {
        if let Some(number) = node["attrs"][prop].as_u64() {
            let _ = write!(output, " {prop}=\"{number}\"");
        }
    }
    output.push('>');
    match node_type {
        "disclosure" => {
            output.push_str("<summary>");
            escaped(output, attr(node, "title"));
            output.push_str("</summary>");
        }
        "mathInline" | "mathBlock" => {
            let delimiter = if node_type == "mathBlock" { "$$" } else { "$" };
            output.push_str(delimiter);
            escaped(output, attr(node, "latex"));
            output.push_str(delimiter);
        }
        "nativeError" => escaped(output, attr(node, "raw")),
        "mermaidBlock" | "plantumlBlock" | "infographicBlock" => {
            escaped(output, attr(node, "code"))
        }
        "taskItem" => output.push_str(if node["attrs"]["checked"] == true {
            "[x] "
        } else {
            "[ ] "
        }),
        "table" if !attr(node, "caption").is_empty() => {
            output.push_str("<caption>");
            escaped(output, attr(node, "caption"));
            output.push_str("</caption>");
        }
        _ => {}
    }
    for child in children(node) {
        render(child, output, base);
    }
    let _ = write!(output, "</{tag}>");
}

fn render_text(node: &Value, output: &mut String) {
    let mut closing = Vec::new();
    for mark in node["marks"].as_array().into_iter().flatten() {
        let tag = match kind(mark) {
            "bold" => "strong",
            "italic" => "em",
            "underline" => "u",
            "strike" => "s",
            "subscript" => "sub",
            "superscript" => "sup",
            "code" => "code",
            "link" if safe_url(attr(mark, "href"), false) => {
                output.push_str("<a href=\"");
                escaped(output, attr(mark, "href"));
                output.push_str("\">");
                closing.push("a");
                continue;
            }
            "textColor" | "highlight" if safe_color(attr(mark, "color")) => {
                let property = if kind(mark) == "textColor" {
                    "color"
                } else {
                    "background-color"
                };
                let _ = write!(
                    output,
                    "<span style=\"{property}:{}\">",
                    attr(mark, "color")
                );
                closing.push("span");
                continue;
            }
            _ => continue,
        };
        let _ = write!(output, "<{tag}>");
        closing.push(tag);
    }
    escaped(output, node["text"].as_str().unwrap_or(""));
    for tag in closing.into_iter().rev() {
        let _ = write!(output, "</{tag}>");
    }
}

fn render_image(node: &Value, output: &mut String, base: Option<&Url>) {
    let src = attr(node, "src");
    let resolved = base.and_then(|base| base.join(src).ok());
    let src = resolved.as_ref().map_or(src, Url::as_str);
    if !safe_url(src, true) {
        escaped(output, attr(node, "alt"));
        return;
    }
    output.push_str("<img src=\"");
    escaped(output, src);
    output.push_str("\" alt=\"");
    escaped(output, attr(node, "alt"));
    output.push_str("\">");
}

fn safe_url(raw: &str, image: bool) -> bool {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return false;
    }
    match Url::parse(raw) {
        Ok(url) => match url.scheme() {
            "http" | "https" | "file" => true,
            "mailto" | "tel" => !image,
            "data" => {
                image
                    && [
                        "data:image/png;",
                        "data:image/jpeg;",
                        "data:image/gif;",
                        "data:image/webp;",
                        "data:image/bmp;",
                    ]
                    .iter()
                    .any(|prefix| raw.starts_with(prefix))
            }
            _ => false,
        },
        Err(url::ParseError::RelativeUrlWithoutBase) => !raw.starts_with("//"),
        Err(_) => false,
    }
}

fn safe_color(raw: &str) -> bool {
    raw.strip_prefix('#').is_some_and(|value| {
        matches!(value.len(), 3 | 4 | 6 | 8) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn escaped(output: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\0' => output.push('\u{fffd}'),
            _ => output.push(ch),
        }
    }
}
