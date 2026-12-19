//! Editable NB pictures. The enclosing projection still reparses and compares
//! the whole node, including every slot and any unrecognised attributes.
use super::{attr, children, node, project_native, text, ty};
use serde_json::Value;

/// Match the layout defaults used by both the directive reader and the viewer.
/// This runs on a comparison copy only, never on the original disk records.
pub(crate) fn normalize(n: &mut Value) {
    let image = ty(n) == "image";
    if let Some(attrs) = n.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.retain(|key, value| !match key.as_str() {
            "width" => value.is_null() || value == "100%",
            "align" => value == "center",
            "alt" if image => value.is_null() || value == "",
            "caption" => value == "",
            _ => false,
        });
    }
}

fn escape(s: &str, special: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if special.contains(ch) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn image_link(n: &Value) -> String {
    let alt = escape(attr(n, "alt"), "\\[]*_~\x60$<>&");
    let src = attr(n, "src");
    let destination = if src.contains(char::is_whitespace) || src.contains(['(', ')']) {
        format!("<{}>", escape(src, "\\<>"))
    } else {
        escape(src, "\\<>")
    };
    let title = attr(n, "title");
    if title.is_empty() {
        format!("![{alt}]({destination})")
    } else {
        format!("![{alt}]({destination} \"{}\")", escape(title, "\\\""))
    }
}

fn paragraph_source(paragraph: &Value) -> Option<String> {
    let source = project_native(paragraph);
    (!source.starts_with("::: native ")).then_some(source)
}

fn slot_source(slot: &Value) -> Option<String> {
    let (image, caption) = match children(slot) {
        [] => return Some("-".into()),
        [image] => (image, None),
        [image, caption] if ty(caption) == "paragraph" => (image, Some(caption)),
        _ => return None,
    };
    if ty(image) != "image" {
        return None;
    }
    let mut item = format!("- {}", image_link(image));
    if let Some(caption) = caption {
        item.push_str("\n  ");
        item.push_str(&paragraph_source(caption)?.replace('\n', "\n  "));
    }
    Some(item)
}

pub(crate) fn caption_paragraph(n: &Value) -> Option<Value> {
    match n["attrs"]["captionContent"].as_array() {
        Some(runs) if !runs.is_empty() => Some(node("paragraph", runs.clone())),
        _ if !attr(n, "caption").is_empty() => {
            Some(node("paragraph", vec![text(attr(n, "caption"))]))
        }
        _ => None,
    }
}

pub(super) fn project(n: &Value) -> Option<String> {
    let attrs = &n["attrs"];
    let default_width = matches!(attr(n, "width"), "" | "100%");
    let default_align = matches!(attr(n, "align"), "" | "center");
    let caption = caption_paragraph(n);
    let (mut label, mut body) = if ty(n) == "image" {
        let image = image_link(n);
        if caption.is_none()
            && default_align
            && default_width
            && attrs["captionStyle"].is_null()
        {
            return Some(image);
        }
        ("pic".to_owned(), image)
    } else {
        let slots = children(n);
        let columns = usize::try_from(attrs["columns"].as_u64()?).ok()?;
        if !(1..=32).contains(&columns) || !(1..=1024).contains(&slots.len()) {
            return None;
        }
        let label = match attr(n, "layout") {
            "grid" if slots.len().is_multiple_of(columns) => {
                format!("pic {}*{columns}", slots.len() / columns)
            }
            "carousel" => format!("slide print-cols={columns}"),
            _ => return None,
        };
        let items = slots.iter().map(slot_source).collect::<Option<Vec<_>>>()?;
        (label, items.join("\n"))
    };
    // The directive reader supplies defaults even when the old disk frame
    // omitted them. Both forms must project identically after a nearby edit.
    if !default_align || !default_width {
        label.push(' ');
        label.push_str(if default_align {
            "center"
        } else {
            attr(n, "align")
        });
    }
    if !default_width {
        label.push(' ');
        label.push_str(attr(n, "width"));
    }
    if attrs["captionStyle"] == "figure" {
        label.push_str(" caption-style=figure");
    }
    if let Some(caption) = caption {
        body.push_str("\n\n");
        body.push_str(&paragraph_source(&caption)?);
    }
    Some(format!("::: {label}\n{body}\n:::"))
}
