use crate::{glyphs::Glyph, palette::Palette};
use cpui::{Color, Painter, Rect};
use noteboard_document::CalloutKind;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Glyph(Glyph),
    Callout(CalloutKind),
    Swatch(u32),
}

impl Icon {
    pub(super) fn command(name: &str, inline: bool) -> Self {
        if !inline && let Some(kind) = CalloutKind::from_name(name) {
            return Self::Callout(kind);
        }
        Self::Glyph(match name {
            "pic" => Glyph::Image,
            "slide" => Glyph::GalleryHorizontalEnd,
            "table" => Glyph::Table,
            "row" => Glyph::Rows2,
            "cell" => Glyph::Grid2X2,
            "fold" => Glyph::PanelTopClose,
            "left" => Glyph::AlignLeft,
            "center" => Glyph::AlignCenter,
            "right" => Glyph::AlignRight,
            "blank" => Glyph::Pilcrow,
            "blur" => Glyph::EyeOff,
            "color" => Glyph::Palette,
            "bg" => Glyph::PaintBucket,
            "annotation" => Glyph::BookmarkPlus,
            "explain" | "note" => Glyph::MessageSquareWarning,
            "b" => Glyph::Bold,
            "i" => Glyph::Italic,
            "s" => Glyph::Strikethrough,
            "u" => Glyph::Underline,
            _ => Glyph::Code,
        })
    }

    pub(super) fn argument(field: &str, value: Option<&str>) -> Self {
        let glyph = match (field, value) {
            ("align" | "cell-align", Some("left" | "l")) => Glyph::AlignLeft,
            ("align" | "cell-align", Some("right" | "r")) => Glyph::AlignRight,
            ("align", Some("justify")) => Glyph::AlignJustify,
            ("align" | "cell-align", _) => Glyph::AlignCenter,
            ("valign", Some("top")) => Glyph::ArrowUpToLine,
            ("valign", Some("bottom")) => Glyph::ArrowDownToLine,
            ("valign", _) => Glyph::AlignVerticalJustifyCenter,
            ("grid" | "size", Some(value)) => {
                return Self::grid_from_token(value).unwrap_or(Self::Glyph(Glyph::Grid2X2));
            }
            ("grid" | "size", None) => Glyph::Grid2X2,
            ("width", _) => Glyph::ArrowLeftRight,
            ("widths", Some(array)) => match array.trim_matches(['[', ']']).split(',').count() {
                1 => Glyph::Pilcrow,
                2 => Glyph::Columns2,
                _ => Glyph::Columns3,
            },
            ("print-cols", Some("3")) => Glyph::Columns3,
            ("print-cols", Some("1")) => Glyph::Pilcrow,
            ("widths" | "print-cols", _) => Glyph::Columns2,
            ("bg" | "border" | "color", Some(value)) => {
                return match value {
                    "red" => Some(0xff0000),
                    "green" => Some(0x008000),
                    _ => value
                        .strip_prefix('#')
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok()),
                }
                .map_or(Self::Glyph(Glyph::Palette), Self::Swatch);
            }
            ("bg", None) => Glyph::PaintBucket,
            ("border" | "color", None) => Glyph::Palette,
            ("ref", _) => Glyph::Link2,
            ("id", _) => Glyph::Bookmark,
            ("title", _) => Glyph::Heading,
            ("open", Some("true")) => Glyph::Rows2,
            ("open", _) => Glyph::PanelTopClose,
            ("icon", Some("⚠️")) => Glyph::TriangleAlert,
            ("icon", _) => Glyph::Lightbulb,
            ("layout", _) => Glyph::Grid3X3,
            ("header", Some("false")) | ("head-rows", Some("0")) => Glyph::Table,
            ("header" | "head-rows", _) => Glyph::HeaderRow,
            ("height", _) => Glyph::Rows2,
            ("colspan" | "rowspan", _) => Glyph::Merge,
            ("indent", _) => Glyph::WrapText,
            _ => Glyph::Code,
        };
        Self::Glyph(glyph)
    }

    pub(super) fn grid_from_token(value: &str) -> Option<Self> {
        let (rows, cols) = value.split_once(['*', '×', 'x'])?;
        Some(Self::grid(rows.parse().ok()?, cols.parse().ok()?))
    }

    fn grid(rows: u16, cols: u16) -> Self {
        Self::Glyph(match (rows, cols) {
            (1, 1) => Glyph::Image,
            (1, 2) => Glyph::Columns2,
            (1, _) => Glyph::Columns3,
            (2, 1) => Glyph::Rows2,
            (_, 1) => Glyph::Rows3,
            (2, 2) => Glyph::Grid2X2,
            (2, _) => Glyph::Grid3X2,
            _ => Glyph::Grid3X3,
        })
    }

    pub(crate) fn paint(self, p: &mut Painter<'_>, rect: Rect, palette: Palette, active: bool) {
        let (glyph, color) = match self {
            Self::Glyph(glyph) => (
                glyph,
                if active {
                    palette.accent
                } else {
                    palette.muted
                },
            ),
            Self::Callout(kind) => crate::rich::callout_menu_icon(kind, palette),
            Self::Swatch(rgb) => {
                p.rounded(rect, 3., palette.muted);
                p.rounded(
                    Rect::new(rect.x + 1., rect.y + 1., rect.w - 2., rect.h - 2.),
                    2.,
                    Color::hex(rgb),
                );
                return;
            }
        };
        p.bitmap(&glyph.bitmap(color), rect);
    }
}
