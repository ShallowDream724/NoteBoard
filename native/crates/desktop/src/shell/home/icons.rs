//! Lucide glyphs used by the stable WelcomeScreen.
//!
//! See `public/licenses/lucide-icons.txt` for the authors and ISC license.

use std::sync::OnceLock;

use cpui::{Bitmap, Color, Ui};
use image::{GrayImage, RgbaImage, imageops};

#[derive(Clone, Copy)]
pub(super) enum Symbol {
    Compare,
    FileSearch,
    FolderOpen,
    Star,
    Archive,
    Sparkles,
}

impl Symbol {
    fn paths(self) -> &'static str {
        match self {
            Self::Compare => {
                r#"<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/>
                <path d="M13 6h3a2 2 0 0 1 2 2v7M11 18H8a2 2 0 0 1-2-2V9"/>"#
            }
            Self::FileSearch => {
                r#"<path d="M14 2v4a2 2 0 0 0 2 2h4
                M4.268 21a2 2 0 0 0 1.727 1H18a2 2 0 0 0 2-2V7l-5-5H6a2 2 0 0 0-2 2v3
                M9 18l-1.5-1.5"/><circle cx="5" cy="14" r="3"/>"#
            }
            Self::FolderOpen => {
                r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5
                l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9
                l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#
            }
            Self::Star => {
                r#"<path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16
                l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14
                a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01
                a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795
                a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z"/>"#
            }
            Self::Archive => {
                r#"<rect width="20" height="5" x="2" y="3" rx="1"/>
                <path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8M10 12h4"/>"#
            }
            Self::Sparkles => {
                r#"<path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962
                L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5
                A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063
                a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0zM20 3v4M22 5h-4M4 17v2M5 18H3"/>"#
            }
        }
    }

    pub(super) fn show(self, ui: &mut Ui<'_>, size: f32, color: Color, theme: usize) {
        static ICONS: [[OnceLock<Bitmap>; 3]; 6] = [const { [const { OnceLock::new() }; 3] }; 6];
        let bitmap = ICONS[self as usize][theme].get_or_init(|| {
            let [r, g, b] = [color.r, color.g, color.b].map(|part| (part * 255.0).round() as u8);
            let color = format!("#{r:02x}{g:02x}{b:02x}");
            let fill = if matches!(self, Self::Star) { color.as_str() } else { "none" };
            let paths = self.paths();
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"
                    fill="{fill}" stroke="{color}" stroke-width="2" stroke-linecap="round"
                    stroke-linejoin="round">{paths}</svg>"#
            );
            let image = noteboard_render::rasterize_svg_at_scale(svg, 3.0)
                .expect("built-in home action SVG");
            Bitmap::from_rgba(image.width, image.height, image.rgba).expect("home action bitmap")
        });
        ui.image(bitmap).size(size, size);
    }
}

pub(super) const BRAND_SIZE: f32 = 64.0;
pub(super) const BRAND_WITH_SHADOW_SIZE: f32 = 136.0;

pub(super) fn brand() -> &'static Bitmap {
    static BRAND: OnceLock<Bitmap> = OnceLock::new();
    BRAND.get_or_init(|| {
        const SCALE: u32 = 2;
        let icon = crate::file_icons::logo();
        let (width, height) = icon.size();
        let original = RgbaImage::from_raw(width, height, icon.rgba().to_vec())
            .expect("built-in NoteBoard logo");
        let logo = imageops::resize(
            &original,
            BRAND_SIZE as u32 * SCALE,
            BRAND_SIZE as u32 * SCALE,
            imageops::FilterType::Lanczos3,
        );
        let edge = BRAND_WITH_SHADOW_SIZE as u32 * SCALE;
        let inset = (edge - logo.width()) / 2;
        let mut alpha = GrayImage::new(edge, edge);
        for (x, y, pixel) in logo.enumerate_pixels() {
            alpha.put_pixel(x + inset, y + inset + 4 * SCALE, image::Luma([pixel.0[3]]));
        }
        let alpha = imageops::blur(&alpha, 12.0 * SCALE as f32);
        let mut composed = RgbaImage::from_fn(edge, edge, |x, y| {
            let opacity = (f32::from(alpha.get_pixel(x, y).0[0]) * 0.12).round() as u8;
            image::Rgba([0, 0, 0, opacity])
        });
        imageops::overlay(&mut composed, &logo, i64::from(inset), i64::from(inset));
        Bitmap::from_rgba(edge, edge, composed.into_raw()).expect("home logo bitmap")
    })
}
