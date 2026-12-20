use std::borrow::Cow;

use resvg::{tiny_skia, usvg};

use crate::{RenderError, RenderedImage, checkpoint, fonts};

const MAX_SVG_BYTES: usize = 8 * 1024 * 1024;
const MAX_SIDE: f32 = 4096.0;
const MAX_PIXELS: f32 = 8.0 * 1024.0 * 1024.0;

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
    Ok(RenderedImage {
        svg,
        width,
        height,
        logical_width: (size.width() * base).ceil(),
        logical_height: (size.height() * base).ceil(),
        rgba: straight_rgba(pixmap),
    })
}

/// Draw a visible part of a previously laid-out SVG. `region` is `[x, y, width, height]`
/// in pixels at `pixel_scale`, relative to the origin of `logical_size`. The returned
/// bitmap covers that same region at a reduced density if it exceeds the preview limits.
pub fn rasterize_svg_region(
    svg: &str,
    logical_size: (f32, f32),
    region: [u32; 4],
    pixel_scale: f32,
    cancelled: impl Fn() -> bool,
) -> Result<(u32, u32, Vec<u8>), RenderError> {
    let [x, y, width, height] = region.map(|value| value as f32);
    let (logical_width, logical_height) = logical_size;
    if width == 0.0
        || height == 0.0
        || ![pixel_scale, logical_width, logical_height]
            .into_iter()
            .all(|value| value.is_finite() && value > 0.0)
    {
        return Err(RenderError::Limit("预览图像尺寸无效"));
    }
    checkpoint(&cancelled)?;
    let tree = parse_svg(svg)?;
    checkpoint(&cancelled)?;
    let reduction = (MAX_SIDE / width)
        .min(MAX_SIDE / height)
        .min((MAX_PIXELS / width / height).sqrt())
        .min(1.0);
    let output_width = (width * reduction).floor().max(1.0) as u32;
    let output_height = (height * reduction).floor().max(1.0) as u32;
    let (sx, sy) = (output_width as f32 / width, output_height as f32 / height);
    let size = tree.size();
    let transform = tiny_skia::Transform::from_row(
        sx * pixel_scale * logical_width / size.width(),
        0.0,
        0.0,
        sy * pixel_scale * logical_height / size.height(),
        -sx * x,
        -sy * y,
    );
    let mut pixmap = tiny_skia::Pixmap::new(output_width, output_height)
        .ok_or(RenderError::Limit("预览图像尺寸无效"))?;
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    checkpoint(&cancelled)?;
    Ok((output_width, output_height, straight_rgba(pixmap)))
}

fn straight_rgba(pixmap: tiny_skia::Pixmap) -> Vec<u8> {
    let mut rgba = pixmap.take();
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    rgba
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
    let svg = if svg.contains("<text") {
        let fonts = fonts::system();
        options.font_resolver = fonts::resolver();
        let svg = fonts::split_runs(svg, &fonts);
        options.fontdb = fonts;
        svg
    } else {
        Cow::Borrowed(svg)
    };
    usvg::Tree::from_str(&svg, &options).map_err(|error| RenderError::Svg(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_resolves_vector_detail_at_high_zoom_without_rasterizing_the_whole_svg() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="2000">
            <rect x="2999.5" y="1000" width="0.5" height="2" fill="red"/>
            <rect x="3000" y="1000" width="0.5" height="2" fill="blue"/>
        </svg>"#;
        let (width, height, rgba) =
            rasterize_svg_region(svg, (4000.0, 2000.0), [59990, 20000, 20, 10], 20.0, || {
                false
            })
            .unwrap();
        assert_eq!((width, height), (20, 10));
        assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&rgba[40..44], &[0, 0, 255, 255]);
    }

    #[test]
    fn region_limits_allocation_and_checks_cancellation() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4">
            <rect width="8" height="4" fill="red"/>
        </svg>"#;
        let (w, h, rgba) =
            rasterize_svg_region(svg, (8.0, 4.0), [0, 0, 8000, 4000], 1000.0, || false).unwrap();
        assert!(w <= 4096 && h <= 4096 && w * h <= 8 * 1024 * 1024);
        assert_eq!(w, 2 * h);
        assert_eq!(&rgba[rgba.len() - 4..], &[255, 0, 0, 255]);
        assert!(matches!(
            rasterize_svg_region(svg, (8.0, 4.0), [0, 0, 8000, 4000], 1000.0, || true),
            Err(RenderError::Cancelled)
        ));
    }
}
