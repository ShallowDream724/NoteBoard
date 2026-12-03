//! Lucide and disclosure glyphs shared with the released rich editor.
//! Lucide attribution is in `public/licenses/lucide-icons.txt`.
use cpui::{Bitmap, Color};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Glyph {
    OrderedList,
    ListRestart,
    WrapText,
    Expanded,
    Collapsed,
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Code,
    RemoveFormatting,
    AlignLeft,
    AlignCenter,
    AlignRight,
    PaintBucket,
    Columns3,
    Rows3,
    Merge,
    Split,
    Plus,
    Grid3X3,
    Trash2,
    ChevronDown,
    ThreeLine,
    HeaderRow,
    HeaderColumn,
}

impl Glyph {
    fn paths(self) -> &'static str {
        match self {
            Self::ListRestart => r#"<path d="M21 6H3M7 12H3M7 18H3M12 18a5 5 0 0 0 9-3 4.5 4.5 0 0 0-4.5-4.5c-1.33 0-2.54.54-3.41 1.41L11 14M11 10v4h4"/>"#,
            Self::OrderedList => r#"<path d="M2.8 4.4 4.6 3v7M2.8 10h3.8M2.2 15.5c.15-1.15 1.1-1.85 2.25-1.85 1.35 0 2.3.85 2.3 2 0 .8-.45 1.4-1.3 2.1L2.4 21h4.5" stroke-width="1.55"/><path d="M11 6.5h10M11 17.5h10" stroke-width="1.8"/>"#,
            Self::WrapText => r#"<path d="M3 6h18M3 12h15a3 3 0 1 1 0 6h-4m2-2-2 2 2 2M3 18h7"/>"#,
            Self::Expanded => r#"<path d="M21 6 12 18 3 6Z" fill="currentColor" stroke="none"/>"#,
            Self::Collapsed => r#"<path d="M6 3 18 12 6 21Z" fill="currentColor" stroke="none"/>"#,
            Self::Bold => {
                r#"<path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/>"#
            }
            Self::Italic => {
                r#"<line x1="19" x2="10" y1="4" y2="4"/><line x1="14" x2="5" y1="20" y2="20"/><line x1="15" x2="9" y1="4" y2="20"/>"#
            }
            Self::Underline => {
                r#"<path d="M6 4v6a6 6 0 0 0 12 0V4"/><line x1="4" x2="20" y1="20" y2="20"/>"#
            }
            Self::Strikethrough => {
                r#"<path d="M16 4H9a3 3 0 0 0-2.83 4"/><path d="M14 12a4 4 0 0 1 0 8H6"/><line x1="4" x2="20" y1="12" y2="12"/>"#
            }
            Self::Code => {
                r#"<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>"#
            }
            Self::RemoveFormatting => {
                r#"<path d="M4 7V4h16v3"/><path d="M5 20h6"/><path d="M13 4 8 20"/><path d="m15 15 5 5"/><path d="m20 15-5 5"/>"#
            }
            Self::AlignLeft => r#"<path d="M15 12H3"/><path d="M17 18H3"/><path d="M21 6H3"/>"#,
            Self::AlignCenter => r#"<path d="M17 12H7"/><path d="M19 18H5"/><path d="M21 6H3"/>"#,
            Self::AlignRight => r#"<path d="M21 12H9"/><path d="M21 18H7"/><path d="M21 6H3"/>"#,
            Self::PaintBucket => {
                r#"<path d="m19 11-8-8-8.6 8.6a2 2 0 0 0 0 2.8l5.2 5.2c.8.8 2 .8 2.8 0L19 11Z"/><path d="m5 2 5 5"/><path d="M2 13h15"/><path d="M22 20a2 2 0 1 1-4 0c0-1.6 1.7-2.4 2-4 .3 1.6 2 2.4 2 4Z"/>"#
            }
            Self::Columns3 => {
                r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/><path d="M15 3v18"/>"#
            }
            Self::Rows3 => {
                r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M21 9H3"/><path d="M21 15H3"/>"#
            }
            Self::Merge => {
                r#"<path d="m8 6 4-4 4 4"/><path d="M12 2v10.3a4 4 0 0 1-1.172 2.872L4 22"/><path d="m20 22-5-5"/>"#
            }
            Self::Split => {
                r#"<path d="M16 3h5v5"/><path d="M8 3H3v5"/><path d="M12 22v-8.3a4 4 0 0 0-1.172-2.872L3 3"/><path d="m15 9 6-6"/>"#
            }
            Self::Plus => r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#,
            Self::Grid3X3 => {
                r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="M3 15h18"/><path d="M9 3v18"/><path d="M15 3v18"/>"#
            }
            Self::Trash2 => {
                r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>"#
            }
            Self::ChevronDown => r#"<path d="m6 9 6 6 6-6"/>"#,
            Self::ThreeLine => r#"<path d="M3 4h18M3 10h18M3 20h18"/>"#,
            Self::HeaderRow => {
                r#"<rect x="3" y="3" width="18" height="18" rx="2"/><rect x="3" y="3" width="18" height="6" fill="currentColor" fill-opacity=".25"/><path d="M3 9h18M9 3v18M15 3v18"/>"#
            }
            Self::HeaderColumn => {
                r#"<rect x="3" y="3" width="18" height="18" rx="2"/><rect x="3" y="3" width="6" height="18" fill="currentColor" fill-opacity=".25"/><path d="M9 3v18M3 9h18M3 15h18"/>"#
            }
        }
    }

    pub(super) fn bitmap(self, color: Color) -> Bitmap {
        type Icons = HashMap<(Glyph, [u8; 4]), Bitmap>;
        static ICONS: OnceLock<Mutex<Icons>> = OnceLock::new();
        let rgba =
            [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.0).round() as u8);
        let mut icons = ICONS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap();
        icons.entry((self, rgba)).or_insert_with(|| {
            let [r, g, b, a] = rgba;
            let color = format!("#{r:02x}{g:02x}{b:02x}");
            let opacity = f32::from(a) / 255.0;
            let paths = self.paths();
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"
                    fill="none" color="{color}" stroke="{color}" stroke-width="2"
                    stroke-opacity="{opacity}" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
            );
            let rendered = noteboard_render::rasterize_svg_at_scale(svg, 3.0).expect("built-in table glyph");
            Bitmap::from_rgba(rendered.width, rendered.height, rendered.rgba).expect("table glyph bitmap")
        }).clone()
    }
}
