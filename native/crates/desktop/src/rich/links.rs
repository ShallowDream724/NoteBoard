use super::{attr, children, kind, text_of};
use noteboard_document::{Document, SemanticAnchor};
use percent_encoding::percent_decode_str;
use reqwest::Url;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub(crate) enum Target {
    External(Url),
    Anchor(String),
    File(PathBuf),
}

pub(super) fn valid_href(href: &str) -> bool {
    !href.is_empty()
        && !href.chars().any(char::is_control)
        && (Path::new(href).is_absolute()
            || Url::parse(href).map_or(true, |url| allowed_scheme(&url)))
}

fn allowed_scheme(url: &Url) -> bool {
    matches!(
        url.scheme(),
        "http" | "https" | "mailto" | "ftp" | "tel" | "file"
    )
}

pub(crate) fn target(href: &str, directory: Option<&Path>) -> Result<Target, String> {
    let href = href.trim();
    if !valid_href(href) {
        return Err("链接地址无效。".into());
    }
    if let Some(fragment) = href.strip_prefix('#') {
        let decoded = percent_decode_str(fragment).decode_utf8_lossy();
        return Ok(Target::Anchor(decoded.into_owned()));
    }
    if !Path::new(href).is_absolute()
        && let Ok(url) = Url::parse(href)
    {
        return if url.scheme() == "file" {
            let path = url
                .to_file_path()
                .map_err(|()| "无法解析文件链接。".to_owned())?;
            Ok(Target::File(path))
        } else {
            Ok(Target::External(url))
        };
    }
    let decoded = percent_decode_str(href)
        .decode_utf8()
        .unwrap_or_else(|_| href.into());
    let path = Path::new(decoded.as_ref());
    if path.is_absolute() {
        Ok(Target::File(path.to_owned()))
    } else if let Some(directory) = directory {
        Ok(Target::File(directory.join(path)))
    } else {
        Err("请先保存文档或打开工作区，再访问相对路径链接。".into())
    }
}

pub(crate) fn anchor(document: &Document, name: &str) -> Option<usize> {
    if name.is_empty() {
        return Some(0);
    }
    let mut seen = HashMap::new();
    for (block_index, block) in document.block_slice().iter().enumerate() {
        let Some(root) = &block.node else { continue };
        let Some(path) = locate(root, name, &mut seen, &mut Vec::new()) else {
            continue;
        };
        let offset = document
            .source_byte_at(&SemanticAnchor {
                block_index,
                path,
                byte_in_value: 0,
            })
            .unwrap_or(block.range.start);
        return Some(offset);
    }
    None
}

fn locate(
    node: &Value,
    name: &str,
    seen: &mut HashMap<String, usize>,
    path: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    let mut matches = attr(node, "id") == name;
    if kind(node) == "heading" {
        let label = text_of(node);
        let (label, explicit) = label
            .strip_suffix('}')
            .and_then(|label| label.rsplit_once(" {#"))
            .map_or((label.as_str(), None), |(label, id)| (label, Some(id)));
        let slug = heading_slug(label);
        let count = seen.entry(slug.clone()).or_default();
        matches |= explicit == Some(name)
            || if *count == 0 {
                slug == name || label == name
            } else {
                format!("{slug}-{count}") == name
            };
        *count += 1;
    }
    if matches {
        let mut target = path.clone();
        if kind(node) == "heading" && !children(node).is_empty() {
            target.push(0);
        }
        return Some(target);
    }
    for (index, child) in children(node).iter().enumerate() {
        path.push(index);
        let result = locate(child, name, seen, path);
        path.pop();
        if result.is_some() {
            return result;
        }
    }
    None
}

fn heading_slug(label: &str) -> String {
    label
        .trim()
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
                Some(ch)
            } else if ch.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn open_external(url: &Url) {
    #[cfg(target_os = "windows")]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("rundll32.exe");
        command
            .creation_flags(0x08000000)
            .arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    if let Ok(mut child) = command.arg(url.as_str()).spawn() {
        let _ = std::thread::Builder::new()
            .name("note-link".into())
            .spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noteboard_document::Format;

    #[test]
    fn links_resolve_encoded_and_literal_names_inside_the_document_directory() {
        let directory = std::env::temp_dir().join("工作区");
        let wanted = directory.join("中文 笔记.md");
        for href in ["中文 笔记.md", "%E4%B8%AD%E6%96%87%20%E7%AC%94%E8%AE%B0.md"] {
            let Target::File(resolved) = target(href, Some(&directory)).unwrap() else {
                panic!("expected a note path");
            };
            assert_eq!(resolved, wanted);
        }
        let uri = Url::from_file_path(&wanted).unwrap();
        let Target::File(resolved) = target(uri.as_str(), None).unwrap() else {
            panic!("file URL must open within the app");
        };
        assert_eq!(resolved, wanted);
        assert!(target("javascript:alert(1)", Some(&directory)).is_err());
    }

    #[test]
    fn links_find_chinese_heading_duplicates_and_explicit_fragments() {
        let source = "# 设置 说明\n\n# 设置 说明\n\n# 使用方式 {#用法}\n";
        let document = Document::open(Format::Markdown, source);
        let Target::Anchor(name) = target("#%E8%AE%BE%E7%BD%AE-%E8%AF%B4%E6%98%8E", None).unwrap()
        else {
            panic!("expected a fragment");
        };
        assert_eq!(anchor(&document, &name), source.find("设置 说明"));
        assert_eq!(anchor(&document, "设置-说明-1"), source.rfind("设置 说明"));
        assert_eq!(anchor(&document, "用法"), source.find("使用方式"));
    }
}
