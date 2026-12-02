//! Pixel decoding and paged Windows PDF rendering, independent of UI and WebView.
use std::io::{self, Read};
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub mod dib;
pub mod image_stream;
#[cfg(windows)]
pub mod pages;
#[cfg(windows)]
pub mod pdf;
#[cfg(windows)]
pub mod pdf_text;
#[cfg(windows)]
mod wic;

#[derive(Clone, Debug)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl Pixels {
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

// Match the existing per-image decoded budget and bound the transient SVG surface.
const MAX_DECODE_BYTES: u64 = 256 * 1024 * 1024;

pub fn load_image(path: &Path) -> io::Result<Pixels> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        let mut bytes = Vec::new();
        let mut input = std::fs::File::open(path)?.take(MAX_DECODE_BYTES + 1);
        input.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DECODE_BYTES {
            return Err(io::Error::other("SVG 文件过大。"));
        }
        return rasterize_svg(&bytes);
    }
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    if extension.eq_ignore_ascii_case("dib") {
        let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
        use std::io::BufRead;
        if !input.fill_buf()?.starts_with(b"BM") {
            let mut bytes = Vec::new();
            input.take(MAX_DECODE_BYTES + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_DECODE_BYTES {
                return Err(io::Error::other("DIB 文件过大。"));
            }
            return decode(dib::decoder(bytes)?);
        }
    }
    if extension.eq_ignore_ascii_case("cur") {
        return cursor(path);
    }
    #[cfg(windows)]
    if extension.eq_ignore_ascii_case("avif") {
        return wic::load(path);
    }
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    decode(reader.into_decoder().map_err(io::Error::other)?)
}

fn decode(mut decoder: impl image::ImageDecoder) -> io::Result<Pixels> {
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    decoder.set_limits(limits).map_err(io::Error::other)?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
    picture.apply_orientation(orientation);
    let rgba = picture.into_rgba8();
    Ok(Pixels {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw().into(),
    })
}

fn cursor(path: &Path) -> io::Result<Pixels> {
    // CUR and ICO share their directory and PNG/DIB payload. CUR stores a hotspot
    // in place of the ICO planes and bit-depth hints.
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_DECODE_BYTES + 1)
        .read_to_end(&mut data)?;
    if data.len() < 6 || data.len() as u64 > MAX_DECODE_BYTES || data[..4] != [0, 0, 2, 0] {
        return Err(io::Error::other("光标文件头无效。"));
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let entries = data
        .get_mut(6..6 + 16 * count)
        .ok_or_else(|| io::Error::other("光标目录不完整。"))?;
    for entry in entries.chunks_exact_mut(16) {
        entry[4..8].fill(0);
    }
    data[2] = 1;
    decode(
        image::codecs::ico::IcoDecoder::new(std::io::Cursor::new(data))
            .map_err(io::Error::other)?,
    )
}

pub(crate) fn check_size(width: u32, height: u32) -> io::Result<()> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_DECODE_BYTES / 4 {
        return Err(io::Error::other("图像尺寸超出可解码范围。"));
    }
    Ok(())
}

pub fn rasterize_svg(bytes: &[u8]) -> io::Result<Pixels> {
    // Options keep external file resolution disabled. Inline raster data works.
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    let fontdb = FONTS.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    });
    let mut options = resvg::usvg::Options {
        fontdb: Arc::clone(fontdb),
        ..Default::default()
    };
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_data(bytes, &options).map_err(io::Error::other)?;
    let size = tree.size().to_int_size();
    let (width, height) = (size.width(), size.height());
    check_size(width, height)?;
    let mut pixels = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| io::Error::other("无法分配 SVG 画布。"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixels.as_mut(),
    );
    let mut rgba = pixels.take();
    // tiny-skia produces premultiplied sRGB; the CPUI bitmap contract is straight RGBA.
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Ok(Pixels {
        width,
        height,
        rgba: rgba.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    #[test]
    fn windows_dib_and_cursor_preserve_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let pixel = Rgba([52, 104, 233, 255]);
        let bitmap = DynamicImage::ImageRgba8(RgbaImage::from_pixel(2, 2, pixel));
        for (format, name) in [
            (ImageFormat::Bmp, "位图.dib"),
            (ImageFormat::Ico, "指针.cur"),
        ] {
            let mut buffer = Cursor::new(Vec::new());
            bitmap.write_to(&mut buffer, format).unwrap();
            let mut raw = buffer.into_inner();
            let bytes = match format {
                ImageFormat::Bmp => &raw[14..],
                ImageFormat::Ico => {
                    raw[2] = 2;
                    raw[10..14].copy_from_slice(&[1, 0, 1, 0]);
                    &raw[..]
                }
                _ => unreachable!(),
            };
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let pixels = load_image(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!((pixels.width, pixels.height), (2, 2));
            assert!(pixels.rgba.chunks_exact(4).all(|rgba| rgba == pixel.0));
        }
    }
}
