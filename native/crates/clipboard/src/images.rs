use noteboard_document::image_assets::{inline_image_data, visit};
use noteboard_workspace::{image_assets::stage_bytes, state_directory};
use serde_json::Value;
use std::{collections::HashMap, io};

pub(crate) fn stage_inline(nodes: &mut [Value]) -> io::Result<()> {
    let mut root = None;
    stage_inline_at(nodes, || {
        if root.is_none() {
            root = Some(state_directory()?.join("crash-drafts"));
        }
        Ok(root.clone().unwrap())
    })
}

fn stage_inline_at(
    nodes: &mut [Value],
    mut root: impl FnMut() -> io::Result<std::path::PathBuf>,
) -> io::Result<()> {
    let mut staged = HashMap::<String, String>::new();
    let mut resolve = |source: &str| -> io::Result<Option<String>> {
        if let Some(path) = staged.get(source) {
            return Ok(Some(path.clone()));
        }
        let Some(data) = inline_image_data(source) else {
            return Ok(None);
        };
        let (extension, bytes) = data.map_err(io::Error::other)?;
        let path = stage_bytes(&root()?, extension, &bytes).map_err(io::Error::other)?;
        staged.insert(source.into(), path.clone());
        Ok(Some(path))
    };
    for node in nodes {
        visit(node, &mut resolve)?;
    }
    Ok(())
}

#[cfg(windows)]
use noteboard_workspace::win_clipboard::ClipboardImage;

#[cfg(windows)]
pub(crate) fn stage_bitmap(image: ClipboardImage) -> io::Result<String> {
    stage_bitmap_at(image, &state_directory()?.join("crash-drafts"))
}

#[cfg(windows)]
fn stage_bitmap_at(image: ClipboardImage, root: &std::path::Path) -> io::Result<String> {
    use image::{
        ImageDecoder, ImageEncoder, ImageReader, Limits,
        codecs::{bmp::BmpDecoder, png::PngEncoder},
    };
    use std::io::Cursor;

    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let bytes = match image {
        ClipboardImage::Png(bytes) => {
            let mut reader = ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Png);
            reader.limits(limits);
            let _ = reader.into_decoder().map_err(io::Error::other)?;
            bytes
        }
        ClipboardImage::Dib(dib) => {
            let mut decoder = if let Some(offset) =
                dib_v4_pixel_offset(&dib).filter(|offset| *offset as usize <= dib.len())
            {
                // V4/V5 carry their bit masks in the header itself. The
                // decoder's headerless mode skips three additional masks.
                let mut bmp = Vec::with_capacity(dib.len() + 14);
                bmp.extend_from_slice(b"BM");
                bmp.extend_from_slice(&((dib.len() + 14) as u32).to_le_bytes());
                bmp.extend_from_slice(&[0; 4]);
                bmp.extend_from_slice(&(offset + 14).to_le_bytes());
                bmp.extend_from_slice(&dib);
                BmpDecoder::new(Cursor::new(bmp))
            } else {
                BmpDecoder::new_without_file_header(Cursor::new(dib))
            }
            .map_err(io::Error::other)?;
            decoder.set_limits(limits).map_err(io::Error::other)?;
            let (width, height) = decoder.dimensions();
            if u64::from(width) * u64::from(height) > 32 * 1024 * 1024 {
                return Err(io::Error::other("剪贴板图片像素过多"));
            }
            let photo = image::DynamicImage::from_decoder(decoder)
                .map_err(io::Error::other)?
                .into_rgba8();
            let mut png = Vec::new();
            PngEncoder::new(&mut png)
                .write_image(
                    photo.as_raw(),
                    width,
                    height,
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(io::Error::other)?;
            png
        }
    };
    stage_bytes(root, "png", &bytes).map_err(io::Error::other)
}

#[cfg(windows)]
fn dib_v4_pixel_offset(dib: &[u8]) -> Option<u32> {
    let field = |at| {
        dib.get(at..at + 4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let header = field(0)?;
    if !matches!(header, 108 | 124) || field(16)? != 3 {
        return None;
    }
    let offset = header.checked_add(field(32)?.checked_mul(4)?)?;
    if header == 124 && field(112)? == offset {
        offset.checked_add(field(116)?)
    } else {
        Some(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasting_html_images_writes_durable_paths_and_deduplicates_equal_bytes() {
        let staging = tempfile::tempdir().unwrap();
        let mut nodes = crate::import_html(
            b"<img src='data:image/png;base64,YWJj'><img src='data:image/png;base64,YWJj'>",
        )
        .unwrap();
        stage_inline_at(&mut nodes, || Ok(staging.path().to_owned())).unwrap();
        let text = serde_json::to_string(&nodes).unwrap();
        assert!(!text.contains("data:image/"));
        let images = staging
            .path()
            .join(noteboard_workspace::image_assets::RECOVERY_DIRECTORY);
        let entries = std::fs::read_dir(images)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(std::fs::read(entries[0].path()).unwrap(), b"abc");
    }

    #[cfg(windows)]
    #[test]
    fn windows_dibv5_clipboard_image_keeps_alpha_in_a_png_asset() {
        let staging = tempfile::tempdir().unwrap();
        let mut dib = vec![0; 128];
        for (start, value) in [
            (0, 124u32),
            (4, 1),
            (8, u32::MAX),
            (16, 3),
            (20, 4),
            (40, 0x00ff0000),
            (44, 0x0000ff00),
            (48, 0x000000ff),
            (52, 0xff000000),
        ] {
            dib[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[124..128].copy_from_slice(&[33, 64, 96, 128]);
        let path = stage_bitmap_at(ClipboardImage::Dib(dib), staging.path()).unwrap();
        let decoded = image::open(path).unwrap().into_rgba8();
        assert_eq!(decoded.get_pixel(0, 0).0, [96, 64, 33, 128]);
    }
}
