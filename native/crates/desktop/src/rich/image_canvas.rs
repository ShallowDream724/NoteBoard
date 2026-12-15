use std::path::{Path, PathBuf};

use super::assets::{self, Key};

// Share the already decoded frame while the editor starts. Never initiate
// another fetch, decode, or copy of a large inline image for this transition.
pub(crate) fn cached_frame(
    ui: &cpui::Ui<'_>,
    src: &std::sync::Arc<str>,
    owner: Option<&Path>,
) -> Option<cpui::Bitmap> {
    let key = if src.starts_with("data:") {
        Key::Data(src.clone())
    } else {
        Key::photo(src, owner).ok()?
    };
    match assets::request(ui, key, false) {
        assets::Preview::Ready(image) => Some(image.bitmap.clone()),
        _ => None,
    }
}

pub(crate) fn prepare_source(
    src: &str,
    owner: Option<&Path>,
    scratch: &Path,
) -> Result<PathBuf, String> {
    let source = Key::photo(src, owner)?;
    if let Key::File(path) = &source {
        let path = noteboard_workspace::file_key(path).map_err(|error| error.to_string())?;
        if matches!(
            path.extension()
                .and_then(|part| part.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some(
                "png"
                    | "apng"
                    | "jpeg"
                    | "jpg"
                    | "jpe"
                    | "jfif"
                    | "gif"
                    | "webp"
                    | "bmp"
                    | "dib"
                    | "ico"
                    | "cur"
                    | "avif"
                    | "tif"
                    | "tiff"
                    | "svg"
            )
        ) {
            return Ok(path);
        }
    }
    let bytes = assets::editor_photo_bytes(&source)?;
    let extension = image::guess_format(&bytes)
        .ok()
        .and_then(|kind| kind.extensions_str().first().copied())
        .or_else(|| {
            let text = std::str::from_utf8(&bytes)
                .ok()?
                .trim_start_matches('\u{feff}')
                .trim_start();
            (text.starts_with("<svg") || text.starts_with("<?xml") && text.contains("<svg"))
                .then_some("svg")
        })
        .ok_or("无法识别图片格式")?;
    let input = scratch.join(format!("原图片.{extension}"));
    std::fs::write(&input, bytes).map_err(|error| error.to_string())?;
    Ok(input)
}
