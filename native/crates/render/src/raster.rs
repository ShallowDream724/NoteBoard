use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};

use crate::{RenderError, RenderedImage, checkpoint};

const MAX_SVG_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIDE: f32 = 4096.0;
const MAX_PIXELS: f32 = 8.0 * 1024.0 * 1024.0;

static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

/// Rasterize an SVG preview. External image references are ignored.
pub fn rasterize_svg(svg: String) -> Result<RenderedImage, RenderError> {
    rasterize_svg_at_scale(svg, 1.0)
}

/// Rasterize at the requested pixel density, retaining the intrinsic layout size.
pub fn rasterize_svg_at_scale(svg: String, pixel_scale: f32) -> Result<RenderedImage, RenderError> {
    rasterize(svg, pixel_scale, &|| false)
}

pub(crate) fn rasterize(
    svg: String,
    pixel_scale: f32,
    cancelled: &impl Fn() -> bool,
) -> Result<RenderedImage, RenderError> {
    checkpoint(cancelled)?;
    let tree = parse_svg(&svg)?;
    checkpoint(cancelled)?;
    let size = tree.size();
    // Reserve enough pixels for rounding both dimensions up to integers.
    let area = MAX_PIXELS - 2.0 * MAX_SIDE;
    let limit = (MAX_SIDE / size.width())
        .min(MAX_SIDE / size.height())
        .min((area / size.width() / size.height()).sqrt());
    let base = limit.min(1.0);
    let pixel_scale = if pixel_scale.is_finite() {
        pixel_scale.clamp(1.0, 4.0)
    } else {
        1.0
    };
    let scale = (base * pixel_scale).min(limit);
    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or(RenderError::Limit("预览图像尺寸无效"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    checkpoint(cancelled)?;
    let mut rgba = pixmap.take();
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    Ok(RenderedImage {
        svg,
        width,
        height,
        logical_width: (size.width() * base).ceil(),
        logical_height: (size.height() * base).ceil(),
        rgba,
    })
}

/// Serialize a self-contained static vector image using the same content as the preview.
pub fn export_svg(svg: &str) -> Result<String, RenderError> {
    let tree = parse_svg(svg)?;
    let output = tree.to_string(&usvg::WriteOptions::default());
    if output.len() > MAX_SVG_BYTES {
        return Err(RenderError::Limit("SVG 导出结果过大"));
    }
    Ok(output)
}

fn parse_svg(svg: &str) -> Result<usvg::Tree, RenderError> {
    if svg.len() > MAX_SVG_BYTES {
        return Err(RenderError::Limit("排版结果过大"));
    }
    let mut options = usvg::Options {
        font_family: "sans-serif".into(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|mime, data, _| {
                // Only embedded PNGs with bounded IHDR dimensions reach the decoder.
                let header = data.get(..24)?;
                if mime != "image/png" || !header.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
                    return None;
                }
                let width = u32::from_be_bytes(header[16..20].try_into().ok()?);
                let height = u32::from_be_bytes(header[20..24].try_into().ok()?);
                if width == 0 || height == 0 || width > 2048 || height > 2048 {
                    return None;
                }
                Some(usvg::ImageKind::PNG(data))
            }),
        },
        ..usvg::Options::default()
    };
    if svg.contains("<text") {
        options.fontdb = Arc::clone(FONTS.get_or_init(|| {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            if cfg!(windows) {
                fonts.set_sans_serif_family("Arial");
            }
            Arc::new(fonts)
        }));
    }
    usvg::Tree::from_str(svg, &options).map_err(|error| RenderError::Svg(error.to_string()))
}
