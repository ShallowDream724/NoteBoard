//! Block forms shared with the declarative authoring language. Unsupported
//! parameter combinations fall back to the full authored source.
use crate::{children, markdown::node, ty};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(super) fn parse(
    label: &str,
    parent: &str,
    body: impl FnOnce(&str) -> Option<Vec<Value>>,
) -> Option<Value> {
    let (name, args) = label.split_once(char::is_whitespace).unwrap_or((label, ""));
    let name = alignment(name).unwrap_or(name);
    let keys: &[&str] = match name {
        "left" | "center" | "right" => &["indent"],
        "bg" => &["bg"],
        "blur" | "blank" => &[],
        "document" => &["table-style"],
        "ordered" => &["style", "numbering", "start"],
        "fold" => &["title", "open"],
        "annotation" => &["id"],
        "explain" => &["ref"],
        "note" | "tip" | "important" | "warning" | "caution" => &["title", "icon", "bg", "border"],
        "table" => &["size", "align", "widths", "header", "layout", "head-rows", "cell-align"],
        "row" if parent == "table" => &["height"],
        "cell" if parent == "row" => &["header", "colspan", "rowspan", "bg", "align", "valign"],
        "pic" => &["grid", "align", "width", "caption-style"],
        "slide" => &["align", "width", "print-cols"],
        _ => return None,
    };
    let params = parameters(args, name, keys)?;
    let body_name = match params.get("layout").map(String::as_str) {
        Some("grid") if name == "table" => "tableGrid",
        Some(_) => return None,
        None => name,
    };
    let mut c = body(body_name)?;
    match name {
        "blank" if c.is_empty() => Some(node("paragraph", vec![])),
        "document" if c.is_empty() => {
            let style = params.get("table-style")?;
            crate::TableStyle::from_attr(style)?;
            Some(json!({"type":"documentPresentation","attrs":{"tableStyle":style}}))
        }
        "ordered" if c.len() == 1 && ty(&c[0]) == "orderedList" => {
            let mut list = c.pop()?;
            if let Some(style) = params.get("style") {
                if crate::NumberingStyle::from_attr(style).as_attr() != style {
                    return None;
                }
                list["attrs"]["numberStyle"] = style.clone().into();
            }
            if let Some(mode) = params.get("numbering") {
                if !matches!(mode.as_str(), "continue" | "restart") {
                    return None;
                }
                list["attrs"]["numbering"] = mode.clone().into();
            }
            if let Some(start) = params.get("start") {
                list["attrs"]["start"] = start.parse::<u64>().ok().filter(|&n| n > 0)?.into();
            }
            Some(list)
        }
        "left" | "center" | "right" | "bg" | "blur" if c.len() == 1 => {
            let mut child = c.pop()?;
            let kind = ty(&child).to_owned();
            if !matches!(kind.as_str(), "paragraph" | "heading" | "mathBlock") && name != "blur" {
                return None;
            }
            if matches!(
                kind.as_str(),
                "authoringRaw" | "annotationStore" | "nativeError"
            ) || kind.starts_with('_')
            {
                return None;
            }
            match name {
                "bg" => {
                    let key = if kind == "mathBlock" {
                        "background"
                    } else {
                        "blockBackground"
                    };
                    child["attrs"][key] = color(params.get("bg")?)?.into();
                }
                "blur" => child["attrs"]["concealed"] = true.into(),
                _ => {
                    if let Some(level) = params.get("indent") {
                        let indent: u8 = level.parse().ok()?;
                        if indent > 8 || kind == "mathBlock" {
                            return None;
                        }
                        child["attrs"]["indent"] = indent.into();
                    }
                    child["attrs"]["textAlign"] = name.into();
                }
            }
            Some(child)
        }
        "annotation" | "explain" => {
            let key = if name == "annotation" { "id" } else { "ref" };
            let id = params.get(key);
            if (name == "annotation" && id.is_none())
                || id.is_some_and(|s| !crate::annotations::valid_id(s))
            {
                return None;
            }
            if c.is_empty() {
                c.push(node("paragraph", vec![]));
            }
            let mut n = node(
                if name == "annotation" {
                    "_authorDefinition"
                } else {
                    "_authorExplain"
                },
                c,
            );
            if let Some(id) = id {
                n["attrs"][key] = id.clone().into();
            }
            Some(n)
        }
        "fold" => {
            let title = params.get("title")?;
            if title.trim().is_empty() {
                return None;
            }
            let open = match params.get("open").map(String::as_str) {
                Some("true") => true,
                None | Some("false") => false,
                _ => return None,
            };
            if c.is_empty() {
                c.push(node("paragraph", vec![]));
            }
            Some(json!({"type":"disclosure","attrs":{"title":title,"open":open},"content":c}))
        }
        "note" | "tip" | "important" | "warning" | "caution" => {
            if c.is_empty() {
                c.push(node("paragraph", vec![]));
            }
            let mut n = node("githubAlert", c);
            let mut attrs = json!({"kind":name});
            for (key, field) in [
                ("title", "title"),
                ("icon", "icon"),
                ("bg", "backgroundColor"),
                ("border", "borderColor"),
            ] {
                if let Some(v) = params.get(key) {
                    attrs[field] = if matches!(key, "bg" | "border") {
                        color(v)?.into()
                    } else {
                        v.clone().into()
                    };
                }
            }
            n["attrs"] = attrs;
            Some(n)
        }
        "cell" => crate::table::source::cell(&params, c),
        "row" => crate::table::source::row(&params, c),
        "table" => {
            let size = params
                .get("size")
                .map(|v| dimensions(v))
                .unwrap_or(Some((0, 0)))?;
            if c.is_empty() && size != (0, 0) {
                let rows = (0..size.0)
                    .map(|i| {
                        node(
                            "tableRow",
                            vec![
                                node(
                                    if i == 0 { "tableHeader" } else { "tableCell" },
                                    vec![node("paragraph", vec![])]
                                );
                                size.1
                            ],
                        )
                    })
                    .collect();
                c.push(node("table", rows));
            }
            let row_count = c.iter().take_while(|n| ty(n) == "tableRow").count();
            if row_count > 0 {
                let rows = c.drain(..row_count).collect();
                c.insert(0, node("table", rows));
            }
            crate::table::source::table(&params, size, captioned(c, "table")?, row_count > 0)
        }
        "pic" | "slide" => {
            let align = alignment(params.get("align").map_or("center", String::as_str))?;
            let width = params.get("width").map_or("100%", String::as_str);
            let percent = width.strip_suffix('%')?.parse::<f64>().ok()?;
            if !(0.0 < percent && percent <= 100.0) {
                return None;
            }
            if name == "pic" && !params.contains_key("grid") {
                let mut image = captioned(c, "image")?;
                image["attrs"]["align"] = align.into();
                image["attrs"]["width"] = width.into();
                if let Some(style) = params.get("caption-style") {
                    if style != "figure" {
                        return None;
                    }
                    image["attrs"]["captionStyle"] = style.clone().into();
                }
                return Some(image);
            }
            let (capacity, columns) = if name == "pic" {
                let (r, c) = dimensions(params.get("grid")?)?;
                if c > 32 || r * c > 1024 {
                    return None;
                }
                (Some(r * c), c)
            } else {
                let cols = params
                    .get("print-cols")
                    .map_or(Some(2), |c| c.parse::<usize>().ok())?;
                if !(1..=32).contains(&cols) {
                    return None;
                }
                (None, cols)
            };
            if c.len() > 2 || params.contains_key("caption-style") {
                return None;
            }
            let caption = (c.len() == 2).then(|| c.pop().unwrap());
            let mut slots = vec![];
            if let Some(list) = c.first() {
                if !matches!(ty(list), "orderedList" | "bulletList") {
                    return None;
                }
                for item in children(list) {
                    slots.push(slot(item)?);
                }
            }
            let count = capacity.unwrap_or(slots.len().max(1));
            if slots.len() > count || count > 1024 {
                return None;
            }
            slots.resize_with(count, || node("imageSlot", vec![]));
            let collection = json!({"type":"imageCollection","attrs":{"layout":if name=="pic" {"grid"}else{"carousel"},"columns":columns,"align":align,"width":width},"content":slots});
            match caption {
                Some(caption) => captioned(vec![collection, caption], "imageCollection"),
                None => Some(collection),
            }
        }
        _ => None,
    }
}

fn dimensions(s: &str) -> Option<(usize, usize)> {
    let (r, c) = s.split_once(['x', '*', '×'])?;
    let (r, c) = (r.parse::<usize>().ok()?, c.parse::<usize>().ok()?);
    (r > 0 && c > 0 && r.checked_mul(c)? <= 10000).then_some((r, c))
}

pub(crate) fn alignment(s: &str) -> Option<&'static str> {
    match s.to_ascii_lowercase().as_str() {
        "left" | "l" => Some("left"),
        "center" | "m" | "middle" | "centre" => Some("center"),
        "right" | "r" => Some("right"),
        _ => None,
    }
}

/// Normalize a declaration color for both the renderer and live authoring previews.
pub fn color(s: &str) -> Option<String> {
    let normalized = s.trim().to_ascii_lowercase();
    let s = normalized.as_str();
    if let Some(rgb) = match s {
        "black" => Some("#000000"),
        "white" => Some("#ffffff"),
        "gray" | "grey" => Some("#808080"),
        "red" => Some("#ff0000"),
        "green" => Some("#008000"),
        "blue" => Some("#0000ff"),
        "yellow" => Some("#ffff00"),
        "orange" => Some("#ffa500"),
        "purple" => Some("#800080"),
        "teal" => Some("#008080"),
        _ => None,
    } {
        return Some(rgb.into());
    }
    if let Some(rgb) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<_> = rgb.split(',').map(str::trim).collect();
        if parts.len() != if s.starts_with("rgba(") { 4 } else { 3 } {
            return None;
        }
        let mut out = String::from("#");
        for v in &parts[..3] {
            out.push_str(&format!("{:02x}", v.parse::<u8>().ok()?));
        }
        if let Some(v) = parts.get(3) {
            let a = v.parse::<f64>().ok()?;
            if !(0.0..=1.0).contains(&a) {
                return None;
            }
            out.push_str(&format!("{:02x}", (a * 255.0).round() as u8));
        }
        return Some(out);
    }
    let hex = s.strip_prefix('#')?;
    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 | 8 => Some(s.to_ascii_lowercase()),
        3 | 4 => Some(format!(
            "#{}",
            hex.chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_lowercase()
        )),
        _ => None,
    }
}

pub(super) fn parameters(s: &str, name: &str, allowed: &[&str]) -> Option<HashMap<String, String>> {
    let mut result = HashMap::new();
    let mut token = String::new();
    let mut quoted = false;
    let mut escape = false;
    let mut brackets = 0usize;
    for ch in s.chars().chain(std::iter::once(' ')) {
        if !quoted && brackets == 0 && ch.is_whitespace() {
            if token.is_empty() {
                continue;
            }
            let (k, v) = if let Some(pair) = token.split_once('=') {
                pair
            } else if name == "annotation" {
                ("id", token.as_str())
            } else if name == "bg" {
                ("bg", token.as_str())
            } else if token.starts_with('"') {
                ("title", token.as_str())
            } else if alignment(&token).is_some() {
                ("align", token.as_str())
            } else if token == "open" {
                ("open", "true")
            } else if token.ends_with('%') {
                ("width", token.as_str())
            } else if dimensions(&token).is_some() {
                (
                    if name == "table" { "size" } else { "grid" },
                    token.as_str(),
                )
            } else {
                return None;
            };
            if !allowed.contains(&k) {
                return None;
            }
            let v = if v.starts_with('"') {
                serde_json::from_str::<String>(v).ok()?
            } else {
                v.into()
            };
            if result
                .insert(k.to_owned(), v.clone())
                .is_some_and(|prev| prev != v)
            {
                return None;
            }
            token.clear();
        } else {
            if quoted {
                if ch == '"' && !escape {
                    quoted = false;
                }
                escape = ch == '\\' && !escape;
            } else {
                match ch {
                    '"' => {
                        quoted = true;
                        escape = false;
                    }
                    '[' | '(' => brackets += 1,
                    ']' | ')' => brackets = brackets.checked_sub(1)?,
                    _ => {}
                }
            }
            token.push(ch);
        }
    }
    (!quoted && brackets == 0).then_some(result)
}

fn captioned(mut c: Vec<Value>, kind: &str) -> Option<Value> {
    if !(1..=2).contains(&c.len()) || ty(&c[0]) != kind {
        return None;
    }
    let caption = if c.len() == 2 { Some(c.pop()?) } else { None };
    let mut n = c.pop()?;
    if let Some(caption) = caption {
        if ty(&caption) != "paragraph" {
            return None;
        }
        let c = children(&caption);
        if c.iter().any(|n| !matches!(ty(n), "text" | "hardBreak")) {
            return None;
        }
        set_caption(&mut n, &caption);
    }
    Some(n)
}

pub(crate) fn set_caption(n: &mut Value, paragraph: &Value) {
    let mut plain = String::new();
    crate::visible(paragraph, &mut plain);
    n["attrs"]["caption"] = plain.into();
    let mut runs = children(paragraph).to_vec();
    for node in &mut runs {
        crate::positions::untrack(node);
    }
    n["attrs"]["captionContent"] = runs.into();
}

fn slot(item: &Value) -> Option<Value> {
    let mut images = vec![];
    let mut captions = vec![];
    for n in children(item) {
        match ty(n) {
            "image" if images.is_empty() && captions.is_empty() => images.push(n.clone()),
            "paragraph" => {
                let mut c = children(n);
                if c.first().is_some_and(|v| ty(v) == "image")
                    && images.is_empty()
                    && captions.is_empty()
                {
                    images.push(c[0].clone());
                    c = &c[1..];
                }
                if !c.is_empty() {
                    if images.is_empty() || c.iter().any(|v| !matches!(ty(v), "text" | "hardBreak"))
                    {
                        return None;
                    }
                    if !captions.is_empty() {
                        captions.push(node("hardBreak", vec![]));
                    }
                    let mut nodes = c.to_vec();
                    if ty(&nodes[0]) == "text"
                        && let Some(s) =
                            nodes[0]["text"].as_str().and_then(|s| s.strip_prefix('\n'))
                    {
                        nodes[0]["text"] = s.to_owned().into();
                    }
                    captions.extend(nodes.into_iter().filter(|v| v["text"] != ""));
                }
            }
            _ => return None,
        }
    }
    if !captions.is_empty() {
        images.push(node("paragraph", captions));
    }
    Some(node("imageSlot", images))
}
