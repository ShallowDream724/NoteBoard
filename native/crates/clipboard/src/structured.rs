use std::{io, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

pub(super) const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_NODES: usize = 250_000;
const MAX_DEPTH: usize = 48;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentSlice<'a> {
    version: u8,
    content: &'a [Value],
    open_start: usize,
    open_end: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_directory: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReceivedSlice {
    version: u8,
    content: Vec<Value>,
    #[serde(default)]
    open_start: usize,
    #[serde(default)]
    open_end: usize,
    source_directory: Option<String>,
}

pub(super) fn kind(node: &Value) -> &str {
    node.get("type").and_then(Value::as_str).unwrap_or("")
}

pub(super) fn children(node: &Value) -> &[Value] {
    node.get("content")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(super) fn attr<'a>(node: &'a Value, key: &str) -> &'a str {
    node["attrs"][key].as_str().unwrap_or("")
}

pub(super) fn encode(nodes: &[Value], source_directory: Option<&Url>) -> io::Result<Vec<u8>> {
    validate(nodes)?;
    let mut visible = nodes.iter().filter(|node| kind(node) != "annotationStore");
    let first = visible.next();
    let last = visible.next_back().or(first);
    let open = |node: Option<&Value>| {
        usize::from(
            node.is_some_and(|node| matches!(kind(node), "paragraph" | "heading" | "codeBlock")),
        )
    };
    let envelope = DocumentSlice {
        version: 1,
        content: nodes,
        open_start: open(first),
        open_end: open(last),
        source_directory: source_directory
            .map(Url::as_str)
            .filter(|_| nodes.iter().any(has_relative_images)),
    };
    let mut encoded = serde_json::to_vec(&envelope)?;
    if encoded.len() >= MAX_BYTES {
        return Err(io::Error::other("剪贴板正文过大，请分段复制。"));
    }
    encoded.push(0);
    Ok(encoded)
}

pub(super) fn decode(bytes: &[u8], destination: Option<&Path>) -> io::Result<Vec<Value>> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("剪贴板正文过大，请分段粘贴。"));
    }
    let payload = bytes.split(|&byte| byte == 0).next().unwrap_or(bytes);
    let mut received: ReceivedSlice = serde_json::from_slice(payload)?;
    if received.version != 1 || received.open_start > MAX_DEPTH || received.open_end > MAX_DEPTH {
        return Err(io::Error::other("剪贴板文档片段无效。"));
    }
    validate(&received.content)?;
    if let Some(base) = received
        .source_directory
        .as_deref()
        .and_then(|raw| Url::parse(raw).ok())
        && base.scheme() == "file"
        && base.host_str().is_none()
        && directory_url(destination).as_ref() != Some(&base)
    {
        for node in &mut received.content {
            rebase_images(node, &base);
        }
    }
    Ok(received.content)
}

fn validate(nodes: &[Value]) -> io::Result<()> {
    let mut stack = vec![(nodes.iter(), 1)];
    let mut count = 0;
    while let Some((nodes, depth)) = stack.last_mut() {
        let Some(node) = nodes.next() else {
            stack.pop();
            continue;
        };
        count += 1;
        if count > MAX_NODES
            || *depth > MAX_DEPTH
            || kind(node).is_empty()
            || node
                .get("content")
                .is_some_and(|content| !content.is_array())
            || node
                .get("attrs")
                .is_some_and(|attrs| !attrs.is_object() && !attrs.is_null())
        {
            return Err(io::Error::other("剪贴板文档结构无效或超出限制。"));
        }
        let next_depth = *depth + 1;
        if !children(node).is_empty() {
            stack.push((children(node).iter(), next_depth));
        }
    }
    Ok(())
}

pub(super) fn directory_url(document: Option<&Path>) -> Option<Url> {
    Url::from_directory_path(document?.parent()?).ok()
}

fn relative(url: &str) -> bool {
    !url.is_empty() && !url.starts_with(['/', '\\', '#']) && Url::parse(url).is_err()
}

fn has_relative_images(node: &Value) -> bool {
    (kind(node) == "image" && relative(attr(node, "src")))
        || children(node).iter().any(has_relative_images)
}

fn rebase_images(node: &mut Value, directory: &Url) {
    if kind(node) == "image"
        && relative(attr(node, "src"))
        && let Ok(url) = directory.join(attr(node, "src"))
        && url.scheme() == "file"
    {
        node["attrs"]["src"] = url.as_str().into();
    }
    if let Some(content) = node.get_mut("content").and_then(Value::as_array_mut) {
        for child in content {
            rebase_images(child, directory);
        }
    }
}
