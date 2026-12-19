//! Read, validate and stage an entire placement on the image worker.

use std::{fs::File, path::Path};

use percent_encoding::percent_decode_str;
use reqwest::redirect::Policy;
use serde_json::{Value, json};

use crate::{
    image_io::{client, download, limited_read},
    image_sources::{ImageItem, MAX_IMAGE_BYTES, image_format},
};

pub(in crate::app) fn read_images(
    items: Vec<ImageItem>,
    root: &Path,
) -> Result<Vec<Value>, String> {
    let mut http = None;
    let mut remaining = MAX_IMAGE_BYTES;
    let mut images = Vec::with_capacity(items.len());
    for item in items {
        let (name, bytes) = match item {
            ImageItem::File(path) => {
                let file = File::open(&path).map_err(|e| format!("无法打开图片：{e}"))?;
                if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
                    return Err("需要可读取的图片文件。".into());
                }
                (stem(&path), limited_read(file, remaining)?)
            }
            ImageItem::Bytes { name, bytes } => (stem(Path::new(&name)), bytes),
            ImageItem::Remote(url) => {
                let http = client(&mut http, Policy::limited(5))?;
                let bytes = download(http, url.as_str(), remaining)?;
                let name = url
                    .path_segments()
                    .and_then(|mut parts| parts.next_back())
                    .unwrap_or("");
                let name = percent_decode_str(name).decode_utf8_lossy();
                (stem(Path::new(name.as_ref())), bytes)
            }
        };
        remaining = remaining
            .checked_sub(bytes.len())
            .ok_or("图片总大小超过 32 MiB。")?;
        let extension =
            image_format(&bytes).ok_or("内容不是可识别的图片，请检查图片格式或链接。")?;
        images.push((name, extension, bytes));
    }

    // Do not leave partial assets when a later item fails the type or size checks.
    images
        .into_iter()
        .map(|(name, extension, bytes)| {
            let src = noteboard_workspace::image_assets::stage_bytes(root, extension, &bytes)?;
            Ok(json!({"type":"image","attrs":{"src":src,"alt":name}}))
        })
        .collect()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
