use crate::{Format, ty};
use base64::{Engine, engine::general_purpose::STANDARD};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use serde_json::Value;
use std::{collections::BTreeMap, ops::Range};

pub fn inline_image_data(value: &str) -> Option<Result<(&'static str, Vec<u8>), &'static str>> {
    if !value
        .get(..11)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:image/"))
    {
        return None;
    }
    Some(decode_image_data(value))
}

fn decode_image_data(value: &str) -> Result<(&'static str, Vec<u8>), &'static str> {
    const MAX_IMAGE: usize = 32 * 1024 * 1024;
    let (header, body) = value.split_once(',').ok_or("图片数据地址无效")?;
    if body.len() > MAX_IMAGE * 4 {
        return Err("图片数据过大");
    }
    let mut header = header[5..].split(';');
    let extension = match header.next().unwrap_or("").to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "image/avif" => "avif",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        _ => return Err("图片数据类型不受支持"),
    };
    let encoded = header.any(|part| part.eq_ignore_ascii_case("base64"));
    let body = body.as_bytes();
    let mut bytes = Vec::with_capacity(body.len());
    let mut offset = 0;
    while offset < body.len() {
        let byte = body[offset];
        if byte == b'%' {
            let hex = body
                .get(offset + 1..offset + 3)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or("图片转义序列无效")?;
            bytes.push(hex);
            offset += 3;
        } else {
            if !encoded || !byte.is_ascii_whitespace() {
                bytes.push(byte);
            }
            offset += 1;
        }
    }
    if encoded {
        let size = bytes.len().saturating_add(3) / 4 * 3;
        if size > MAX_IMAGE + 2 {
            return Err("图片数据过大");
        }
        bytes = STANDARD.decode(bytes).map_err(|_| "图片 Base64 数据无效")?;
    }
    if bytes.is_empty() || bytes.len() > MAX_IMAGE {
        return Err("图片数据为空或过大");
    }
    Ok((extension, bytes))
}

pub fn might_contain_pending_images(source: &str) -> bool {
    let bytes = source.as_bytes();
    [b"data:image/".as_slice(), b".noteboard-assets"]
        .iter()
        .any(|needle| {
            bytes
                .windows(needle.len())
                .any(|part| part.eq_ignore_ascii_case(needle))
        })
}

/// Rewrite only semantic image destinations. Other source and NB record bytes
/// retain their original formatting and line endings.
pub fn rewrite<E>(
    format: Format,
    source: &str,
    mut resolve: impl FnMut(&str) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    if !might_contain_pending_images(source) {
        return Ok(None);
    }
    if format == Format::NoteBoard {
        return native(source, &mut resolve);
    }
    let mut edits = Vec::new();
    for (start, (end, style)) in markdown_ranges(source) {
        let value = &source[start..end];
        let decoded;
        let value = if matches!(style, Style::Html(_)) && value.contains('&') {
            decoded = html_entities(value);
            &decoded
        } else {
            value
        };
        if let Some(after) = resolve(value)? {
            let after = match style {
                Style::Html(quoted) => {
                    let value = after
                        .replace('&', "&amp;")
                        .replace('"', "&quot;")
                        .replace('\'', "&#39;");
                    if quoted {
                        value
                    } else {
                        format!("\"{value}\"")
                    }
                }
                Style::Bare
                    if after.bytes().any(|b| {
                        b.is_ascii_whitespace() || matches!(b, b'<' | b'>' | b'(' | b')')
                    }) =>
                {
                    format!("<{after}>")
                }
                _ => after,
            };
            edits.push((start..end, after));
        }
    }
    Ok(apply(source, edits))
}

fn apply(source: &str, edits: Vec<(Range<usize>, String)>) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    let mut result = String::new();
    let mut consumed = 0;
    for (range, value) in edits {
        result.push_str(&source[consumed..range.start]);
        result.push_str(&value);
        consumed = range.end;
    }
    result.push_str(&source[consumed..]);
    Some(result)
}

fn native<E>(
    source: &str,
    resolve: &mut impl FnMut(&str) -> Result<Option<String>, E>,
) -> Result<Option<String>, E> {
    let mut edits = Vec::new();
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let end = offset + line.len();
        if let Some(body) = line
            .trim_end_matches(['\r', '\n'])
            .strip_prefix("@block ")
            .or_else(|| line.trim_end_matches(['\r', '\n']).strip_prefix("@child "))
            && might_contain_pending_images(body)
            && let Ok(mut node) = serde_json::from_str::<Value>(body)
            && visit(&mut node, resolve)?
        {
            edits.push((offset + 7..offset + 7 + body.len(), node.to_string()));
        }
        offset = end;
    }
    if !edits.is_empty()
        && let Some(first_end) = source.find('\n')
    {
        let start = first_end + 1;
        let line = source[start..].lines().next().unwrap_or("");
        if let Some(body) = line.strip_prefix("@meta ")
            && let Ok(mut meta) = serde_json::from_str::<Value>(body)
            && meta["authoring"]["version"].as_u64() == Some(1)
            && let Some(meta) = meta.as_object_mut()
        {
            meta.remove("authoring");
            edits.insert(
                0,
                (
                    start + 6..start + line.len(),
                    Value::Object(std::mem::take(meta)).to_string(),
                ),
            );
        }
    }
    Ok(apply(source, edits))
}

pub fn visit<E>(
    node: &mut Value,
    resolve: &mut impl FnMut(&str) -> Result<Option<String>, E>,
) -> Result<bool, E> {
    let mut changed = false;
    if ty(node) == "image"
        && let Some(src) = node.get_mut("attrs").and_then(|attrs| attrs.get_mut("src"))
        && let Some(before) = src.as_str()
        && let Some(after) = resolve(before)?
    {
        *src = after.into();
        changed = true;
    }
    if let Some(contents) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in contents {
            changed |= visit(child, resolve)?;
        }
    }
    if let Some(caption) = node
        .get_mut("attrs")
        .and_then(|attrs| attrs.get_mut("captionContent"))
        .and_then(Value::as_array_mut)
    {
        for child in caption {
            changed |= visit(child, resolve)?;
        }
    }
    Ok(changed)
}

#[derive(Clone, Copy)]
enum Style {
    Bare,
    Angled,
    Html(bool),
}

type Destinations = BTreeMap<usize, (usize, Style)>;

fn markdown_ranges(source: &str) -> Destinations {
    let mut events = Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_MATH | Options::ENABLE_GFM,
    )
    .into_offset_iter();
    let mut destinations = BTreeMap::new();
    let mut html_block = None;
    let mut inline_raw = None;
    while let Some((event, range)) = events.next() {
        match event {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            }) if inline_raw.is_none() => {
                let within = if link_type == LinkType::Inline {
                    range
                } else {
                    let Some(definition) = events.reference_definitions().get(&id) else {
                        continue;
                    };
                    definition.span.clone()
                };
                if let Some(start) =
                    (dest_url.as_ptr() as usize).checked_sub(source.as_ptr() as usize)
                    && start >= within.start
                    && start + dest_url.len() <= within.end
                {
                    let style = if source.as_bytes().get(start.wrapping_sub(1)) == Some(&b'<') {
                        Style::Angled
                    } else {
                        Style::Bare
                    };
                    destinations.insert(start, (start + dest_url.len(), style));
                } else if let Some((start, end, style)) =
                    escaped_destination(source, within, link_type, &dest_url)
                {
                    destinations.insert(start, (end, style));
                }
            }
            Event::Start(Tag::HtmlBlock) if inline_raw.is_none() => html_block = Some(range),
            Event::End(pulldown_cmark::TagEnd::HtmlBlock) => {
                if let Some(block) = html_block.take() {
                    collect_html(source, block, &mut destinations);
                }
            }
            Event::InlineHtml(html) if html_block.is_none() => {
                let (tag, closing) = inline_html_tag(&html);
                if inline_raw.is_some() {
                    if closing && inline_raw == tag {
                        inline_raw = None;
                    }
                } else if tag.is_some() && !closing {
                    inline_raw = tag;
                } else {
                    collect_html(source, range, &mut destinations);
                }
            }
            _ => {}
        }
    }
    destinations
}

fn inline_html_tag(html: &str) -> (Option<&'static str>, bool) {
    let name = html.strip_prefix('<').unwrap_or("");
    let closing = name.starts_with('/');
    let name = name.trim_start_matches('/');
    let name = name
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .next()
        .unwrap_or("");
    (
        ["script", "style", "pre", "textarea"]
            .into_iter()
            .find(|tag| tag.eq_ignore_ascii_case(name)),
        closing,
    )
}

fn escaped_destination(
    source: &str,
    within: Range<usize>,
    kind: LinkType,
    expected: &str,
) -> Option<(usize, usize, Style)> {
    let raw = &source[within.clone()];
    let rest = if kind == LinkType::Inline {
        raw.match_indices("](").find_map(|(at, _)| {
            let candidate = format!("![]{}", &raw[at + 1..]);
            let (event, range) = Parser::new(&candidate).into_offset_iter().nth(1)?;
            if matches!(event, Event::Start(Tag::Image { dest_url, .. }) if dest_url.as_ref() == expected)
                && range.end == candidate.len()
            {
                Some(&raw[at + 2..])
            } else { None }
        })?
    } else {
        raw.split_once("]:")?.1
    };
    let rest = rest.trim_start();
    let start = within.start + raw.len() - rest.len();
    if let Some(path) = rest.strip_prefix('<') {
        Some((start + 1, start + 1 + path.find('>')?, Style::Angled))
    } else {
        let len = rest
            .find(|ch: char| ch.is_ascii_whitespace() || ch == ')')
            .unwrap_or(rest.len());
        Some((start, start + len, Style::Bare))
    }
}

fn collect_html(source: &str, range: Range<usize>, destinations: &mut Destinations) {
    let html = &source[range.clone()];
    let bytes = html.as_bytes();
    let mut offset = 0;
    while let Some(next) = html[offset..].find('<') {
        offset += next;
        if html[offset..].starts_with("<!--") {
            offset = html[offset + 4..]
                .find("-->")
                .map_or(html.len(), |next| offset + next + 7);
            continue;
        }
        offset += 1;
        let name = offset;
        while bytes
            .get(offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'-'))
        {
            offset += 1;
        }
        let tag = &html[name..offset];
        if tag.is_empty() {
            continue;
        }
        let is_image = tag.eq_ignore_ascii_case("img");
        let mut seen_src = false;
        while offset < bytes.len() && bytes[offset] != b'>' {
            if bytes[offset].is_ascii_whitespace() || bytes[offset] == b'/' {
                offset += 1;
                continue;
            }
            let start = offset;
            while bytes.get(offset).is_some_and(|byte| {
                !byte.is_ascii_whitespace() && !matches!(byte, b'=' | b'>' | b'/')
            }) {
                offset += 1;
            }
            if start == offset {
                offset += 1;
                continue;
            }
            let attr = &html[start..offset];
            let source_attr = is_image && attr.eq_ignore_ascii_case("src") && !seen_src;
            seen_src |= source_attr;
            while bytes.get(offset).is_some_and(u8::is_ascii_whitespace) {
                offset += 1;
            }
            if bytes.get(offset) != Some(&b'=') {
                continue;
            }
            offset += 1;
            while bytes.get(offset).is_some_and(u8::is_ascii_whitespace) {
                offset += 1;
            }
            let quote = bytes
                .get(offset)
                .copied()
                .filter(|byte| matches!(byte, b'\'' | b'"'));
            offset += usize::from(quote.is_some());
            let start = offset;
            while bytes.get(offset).is_some_and(|&byte| {
                quote.map_or(!byte.is_ascii_whitespace() && byte != b'>', |quote| {
                    byte != quote
                })
            }) {
                offset += 1;
            }
            if source_attr {
                destinations.insert(
                    range.start + start,
                    (range.start + offset, Style::Html(quote.is_some())),
                );
            }
            offset += usize::from(quote.is_some() && offset < bytes.len());
        }
        if matches!(
            tag.to_ascii_lowercase().as_str(),
            "script" | "style" | "pre" | "textarea"
        ) {
            let closing = format!("</{tag}").to_ascii_lowercase();
            let tail = &html[offset..];
            offset += tail
                .to_ascii_lowercase()
                .find(&closing)
                .unwrap_or(tail.len());
        }
    }
}

fn html_entities(value: &str) -> String {
    let mut result = String::new();
    let mut rest = value;
    while let Some((before, tail)) = rest.split_once('&') {
        result.push_str(before);
        let entity = tail
            .find(';')
            .filter(|at| *at <= 12)
            .map(|pos| (&tail[..pos], &tail[pos + 1..]));
        let decoded = entity.and_then(|(entity, after)| {
            let code = match entity {
                "amp" => Some('&'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|num| num.parse().ok()))
                    .and_then(char::from_u32),
            }?;
            Some((code, after))
        });
        if let Some((code, after)) = decoded {
            result.push(code);
            rest = after;
        } else {
            result.push('&');
            rest = tail;
        }
    }
    result.push_str(rest);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_an_image_preserves_other_uses_of_the_original_file() {
        let original = "![First](shared.png)\n\n![Second](shared.png)\n";
        let mut document = crate::Document::open(Format::Markdown, original);
        let index = document
            .block_slice()
            .iter()
            .position(|block| {
                block
                    .node
                    .as_ref()
                    .is_some_and(|node| crate::attr(node, "alt") == "First")
            })
            .unwrap();
        assert!(
            document
                .replace_image_source(index, &[], "elsewhere.png", "edited.png")
                .is_err()
        );
        assert_eq!(document.source(), original);
        document
            .replace_image_source(index, &[], "shared.png", "edited.png")
            .unwrap();
        assert!(document.source().contains("![First](edited.png)"));
        assert!(document.source().contains("![Second](shared.png)"));
        assert!(document.undo());
        assert_eq!(document.source(), original);
    }

    #[test]
    fn rewrites_images_without_rewriting_code_links_titles_or_other_html_attributes() {
        let data = "data:image/png;base64,YQ==";
        let source = format!(
            concat!(
                "# 保留原文\r\n\r\n",
                "![截图](<{0}> \"图注\")\r\n\r\n",
                "![参考][id]\r\n\r\n[id]: {0} \"图注二\"\r\n\r\n",
                "[普通链接]({0})\r\n\r\n",
                "`![]({0})`\r\n\r\n```markdown\r\n![]({0})\r\n```\r\n\r\n",
                "<!-- <img src='{0}'> -->\r\n\r\n",
                "<script>const tag = \"<img src='{0}'>\";</script>\r\n\r\n",
                "普通文字 <style>p::before {{content: \"<img src='{0}'>\"}}</style>\r\n\r\n",
                "<div><img title='{0}' SRC={0}></div>\r\n",
            ),
            data
        );
        let target = "./我的 图像/img.png";
        let rewritten = rewrite(Format::Markdown, &source, |found| {
            Ok::<_, ()>((found == data).then(|| target.to_owned()))
        })
        .unwrap()
        .unwrap();
        let expected = source
            .replace(
                &format!("<{data}> \"图注\""),
                &format!("<{target}> \"图注\""),
            )
            .replace(&format!("[id]: {data}"), &format!("[id]: <{target}>"))
            .replace(&format!(" SRC={data}"), &format!(" SRC=\"{target}\""));
        assert_eq!(rewritten, expected);
    }

    #[test]
    fn native_rewrites_only_image_frames_preserving_caption_marks_and_invalid_records() {
        let data = "data:image/png;base64,YQ==";
        let source = format!(
            concat!(
                "#!noteboard 1\r\n",
                "@meta {{\"authoring\":{{\"version\":1,\"source\":\"stale\"}},\"custom\":true}}\r\n",
                "@block {{ \"type\":\"codeBlock\", \"content\":[{{\"type\":\"text\",\"text\":\"{0}\"}}] }}\r\n",
                "@block {{\"type\":\"image\",\"attrs\":{{\"src\":\"{0}\",\"captionContent\":[{{\"type\":\"text\",\"text\":\"图注\",\"marks\":[{{\"type\":\"bold\"}}]}}]}}}}\r\n",
                "@block {{broken {0}\n",
            ),
            data
        );
        let rewritten = rewrite(Format::NoteBoard, &source, |found| {
            Ok::<_, ()>((found == data).then(|| "./img/test.png".into()))
        })
        .unwrap()
        .unwrap();
        assert!(rewritten.contains("@meta {\"custom\":true}\r\n"));
        assert_eq!(source.lines().nth(2), rewritten.lines().nth(2));
        assert_eq!(source.lines().last(), rewritten.lines().last());
        let frame = rewritten.lines().nth(3).unwrap().strip_prefix("@block ").unwrap();
        let node: serde_json::Value = serde_json::from_str(frame).unwrap();
        assert_eq!(node["attrs"]["src"], "./img/test.png");
        assert_eq!(node["attrs"]["captionContent"], serde_json::json!([
            { "type": "text", "text": "图注", "marks": [{ "type": "bold" }] }
        ]));
    }
}
impl crate::Document {
    /// Replace one image reference and preserve the rest of its authored block.
    pub fn replace_image_source(
        &mut self,
        index: usize,
        path: &[usize],
        expected: &str,
        source: &str,
    ) -> Result<(), crate::EditError> {
        let stale = || crate::EditError("正文中的图片位置已变化。".into());
        let block = self.block_slice().get(index).ok_or_else(stale)?;
        let mut root = block.node.clone().ok_or_else(stale)?;
        let node = crate::node_at_mut(&mut root, path).ok_or_else(stale)?;
        if crate::ty(node) != "image" || crate::attr(node, "src") != expected {
            return Err(stale());
        }
        node["attrs"]["src"] = source.into();
        crate::rich_edit::project_change(self, block.edit_range(), &[root])?.commit(self)
    }
}
