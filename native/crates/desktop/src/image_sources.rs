//! Choose one representation of a drop or paste. No file or network I/O happens here.

use std::path::{Path, PathBuf};

use cpui::{DropKinds, HtmlFragment, TransferData};
use image::ImageFormat;
use quick_xml::{Reader, events::Event};
use reqwest::Url;

use crate::image_io::decode_data_url;

pub(crate) const MAX_IMAGE_BYTES: usize = 32 << 20;
pub(crate) const MAX_ITEMS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImageItem {
    File(PathBuf),
    Bytes { name: String, bytes: Vec<u8> },
    Remote(Url),
}

pub(crate) fn image_name(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    [
        "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif", "ico",
    ]
    .iter()
    .any(|kind| ext.eq_ignore_ascii_case(kind))
}

pub(crate) fn all_images(paths: &[PathBuf]) -> bool {
    !paths.is_empty() && paths.iter().all(|path| image_name(path))
}

/// Hover is metadata only. HTML alone commonly represents selected text, and a URL
/// cannot be distinguished from a plain web link until the source releases it.
pub(crate) fn hover_count(kinds: DropKinds, paths: &[PathBuf], names: &[String]) -> usize {
    if paths.iter().any(|path| image_name(path)) {
        return if paths.len() <= MAX_ITEMS && all_images(paths) {
            paths.len()
        } else {
            0
        };
    }
    if kinds.files && !names.is_empty() {
        let count = names
            .iter()
            .filter(|name| image_name(Path::new(name)))
            .count();
        if count > 0 {
            return count;
        }
    }
    usize::from(kinds.images || kinds.url)
}

/// Prefer complete originals to browser-generated previews. Never insert a second copy
/// from a less preferred representation of the same selection.
pub(crate) fn image_items(data: &TransferData) -> Vec<ImageItem> {
    if data.files.iter().any(|path| image_name(path)) {
        // Preserve the existing all-or-nothing rule for a mixed selection from Explorer.
        // A browser's shortcut or temporary file alone can still have a bitmap alternative.
        if !all_images(&data.files) {
            return Vec::new();
        }
        return data.files.iter().cloned().map(ImageItem::File).collect();
    }
    let originals: Vec<_> = data
        .virtual_files
        .iter()
        .filter(|file| image_format(&file.bytes).is_some())
        .map(|file| ImageItem::Bytes {
            name: file.name.clone(),
            bytes: file.bytes.clone(),
        })
        .collect();
    if !originals.is_empty() {
        return originals;
    }
    if let Some(image) = &data.image {
        return vec![ImageItem::Bytes {
            name: String::new(),
            bytes: image.png().to_vec(),
        }];
    }
    if let Some(html) = &data.html {
        let pictures = html_images(html);
        if !pictures.is_empty() {
            return pictures;
        }
    }
    data.url
        .as_deref()
        .and_then(|s| Url::parse(s.trim()).ok())
        .filter(|url| image_name(Path::new(url.path())))
        .and_then(url_item)
        .into_iter()
        .collect()
}

fn url_item(url: Url) -> Option<ImageItem> {
    match url.scheme() {
        "http" | "https" => Some(ImageItem::Remote(url)),
        "file" if url.host_str().is_none() => url.to_file_path().ok().map(ImageItem::File),
        _ => None,
    }
}

fn html_images(html: &HtmlFragment) -> Vec<ImageItem> {
    let base = html
        .source_url
        .as_deref()
        .and_then(|url| Url::parse(url).ok());
    let document = dom_query::Document::fragment(html.fragment.as_str());
    let mut items = Vec::new();
    for node in document.select("img[src]").iter() {
        let Some(src) = node.attr("src") else {
            continue;
        };
        let src = src.trim();
        if src.is_empty() {
            continue;
        }
        let item = if src
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            decode_data_url(src, MAX_IMAGE_BYTES)
                .ok()
                .filter(|bytes| image_format(bytes).is_some())
                .map(|bytes| ImageItem::Bytes {
                    name: node
                        .attr("alt")
                        .map(|alt| alt.to_string())
                        .unwrap_or_default(),
                    bytes,
                })
        } else {
            Url::options()
                .base_url(base.as_ref())
                .parse(src)
                .ok()
                .and_then(url_item)
        };
        if let Some(item) = item {
            items.push(item);
            if items.len() > MAX_ITEMS {
                break;
            }
        }
    }
    items
}

/// Return a canonical extension supported by the workspace's image store. For XML,
/// inspect the actual root element, never a nested SVG logo on an HTML error page.
pub(crate) fn image_format(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Some("png"),
        Ok(ImageFormat::Jpeg) => Some("jpg"),
        Ok(ImageFormat::Gif) => Some("gif"),
        Ok(ImageFormat::WebP) => Some("webp"),
        Ok(ImageFormat::Bmp) => Some("bmp"),
        Ok(ImageFormat::Avif) => Some("avif"),
        Ok(ImageFormat::Ico) => Some("ico"),
        Err(_) => {
            let mut reader = Reader::from_reader(bytes);
            reader.config_mut().trim_text(true);
            loop {
                match reader.read_event().ok()? {
                    Event::Decl(_) | Event::Comment(_) | Event::DocType(_) | Event::PI(_) => {}
                    Event::Start(tag) | Event::Empty(tag) => {
                        return (tag.local_name().as_ref() == "svg").then_some("svg");
                    }
                    _ => return None,
                }
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
