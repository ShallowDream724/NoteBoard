//! Lucide and disclosure glyphs shared by the window chrome and rich editor.
//! Lucide attribution is in `public/licenses/lucide-icons.txt`.
use cpui::{Bitmap, Color};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) enum Glyph {
    FileOutput,
    ChevronsRight,
    ArrowLeft,
    Bookmark,
    BookmarkPlus,
    Undo2,
    Redo2,
    Link2,
    Image,
    List,
    SquareCheck,
    EyeOff,
    CircleHelp,
    ExternalLink,
    Ellipsis,
    SquarePlus,
    Heading,
    Pilcrow,
    Heading1,
    Heading2,
    Heading3,
    Heading4,
    Heading5,
    Heading6,
    OrderedList,
    ListRestart,
    WrapText,
    Info,
    Lightbulb,
    MessageSquareWarning,
    TriangleAlert,
    Flame,
    CircleCheck,
    Quote,
    Clock,
    CodeXml,
    Paperclip,
    Target,
    Palette,
    Shuffle,
    RotateCcw,
    Pencil,
    ChevronRight,
    PanelTopClose,
    Columns2,
    Rows2,
    Grid2X2,
    Grid3X2,
    GalleryHorizontalEnd,
    ArrowLeftRight,
    Replace,
    Table,
    Calendar,
    Sigma,
    Workflow,
    BarChart3,
    InlineFormula,
    BlockFormula,
    Minus,
    ListTree,
    CircleAlert,
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Code,
    RemoveFormatting,
    AlignLeft,
    AlignCenter,
    AlignJustify,
    AlignRight,
    ArrowUpToLine,
    AlignVerticalJustifyCenter,
    ArrowDownToLine,
    PaintBucket,
    Columns3,
    Rows3,
    Merge,
    Split,
    Plus,
    Grid3X3,
    Trash2,
    ThreeLine,
    HeaderRow,
    HeaderColumn,
}

impl Glyph {
    fn paths(self) -> &'static str {
        match self {
            Self::Pilcrow => r#"<path d="M13 4v16M17 4v16M19 4H9a4.5 4.5 0 0 0 0 9h4"/>"#,
            Self::AlignJustify => r#"<path d="M3 6h18M3 12h18M3 18h18"/>"#,
            Self::FileOutput => {
                r#"<path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M4 7V4a2 2 0 0 1 2-2 2 2 0 0 0-2 2"/><path d="M4.063 20.999a2 2 0 0 0 2 1L18 22a2 2 0 0 0 2-2V7l-5-5H6"/><path d="m5 11-3 3"/><path d="m5 17-3-3h10"/>"#
            }
            Self::ChevronsRight => {
                r#"<path d="m6 17 5-5-5-5"></path><path d="m13 17 5-5-5-5"></path>"#
            }
            Self::ArrowLeft => r#"<path d="m12 19-7-7 7-7"></path><path d="M19 12H5"></path>"#,
            Self::Bookmark => {
                r#"<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"></path>"#
            }
            Self::BookmarkPlus => {
                r#"<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"></path><line x1="12" x2="12" y1="7" y2="13"></line><line x1="15" x2="9" y1="10" y2="10"></line>"#
            }
            Self::Undo2 => {
                r#"<path d="M9 14 4 9l5-5"></path><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"></path>"#
            }
            Self::Redo2 => {
                r#"<path d="m15 14 5-5-5-5"></path><path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"></path>"#
            }
            Self::Link2 => {
                r#"<path d="M9 17H7A5 5 0 0 1 7 7h2"></path><path d="M15 7h2a5 5 0 1 1 0 10h-2"></path><line x1="8" x2="16" y1="12" y2="12"></line>"#
            }
            Self::Image => {
                r#"<rect width="18" height="18" x="3" y="3" rx="2" ry="2"></rect><circle cx="9" cy="9" r="2"></circle><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"></path>"#
            }
            Self::List => {
                r#"<path d="M3 12h.01"></path><path d="M3 18h.01"></path><path d="M3 6h.01"></path><path d="M8 12h13"></path><path d="M8 18h13"></path><path d="M8 6h13"></path>"#
            }
            Self::SquareCheck => {
                r#"<path d="M21 10.5V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h12.5"/><path d="m9 11 3 3L22 4"/>"#
            }
            Self::EyeOff => {
                r#"<path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"></path><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"></path><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"></path><path d="m2 2 20 20"></path>"#
            }
            Self::CircleHelp => {
                r#"<circle cx="12" cy="12" r="10"></circle><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"></path><path d="M12 17h.01"></path>"#
            }
            Self::ExternalLink => {
                r#"<path d="M15 3h6v6"></path><path d="M10 14 21 3"></path><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path>"#
            }
            Self::Ellipsis => {
                r#"<circle cx="12" cy="12" r="1"></circle><circle cx="19" cy="12" r="1"></circle><circle cx="5" cy="12" r="1"></circle>"#
            }
            Self::SquarePlus => {
                r#"<rect width="18" height="18" x="3" y="3" rx="2"></rect><path d="M8 12h8"></path><path d="M12 8v8"></path>"#
            }
            Self::Heading => {
                r#"<path d="M6 12h12"></path><path d="M6 20V4"></path><path d="M18 20V4"></path>"#
            }
            Self::Heading1 => {
                r#"<path d="M4 12h8"></path><path d="M4 18V6"></path><path d="M12 18V6"></path><path d="m17 12 3-2v8"></path>"#
            }
            Self::Heading2 => {
                r#"<path d="M4 12h8"></path><path d="M4 18V6"></path><path d="M12 18V6"></path><path d="M21 18h-4c0-4 4-3 4-6 0-1.5-2-2.5-4-1"></path>"#
            }
            Self::Heading3 => {
                r#"<path d="M4 12h8"></path><path d="M4 18V6"></path><path d="M12 18V6"></path><path d="M17.5 10.5c1.7-1 3.5 0 3.5 1.5a2 2 0 0 1-2 2"></path><path d="M17 17.5c2 1.5 4 .3 4-1.5a2 2 0 0 0-2-2"></path>"#
            }
            Self::Heading4 => {
                r#"<path d="M12 18V6"></path><path d="M17 10v3a1 1 0 0 0 1 1h3"></path><path d="M21 10v8"></path><path d="M4 12h8"></path><path d="M4 18V6"></path>"#
            }
            Self::Heading5 => {
                r#"<path d="M4 12h8"></path><path d="M4 18V6"></path><path d="M12 18V6"></path><path d="M17 13v-3h4"></path><path d="M17 17.7c.4.2.8.3 1.3.3 1.5 0 2.7-1.1 2.7-2.5S19.8 13 18.3 13H17"></path>"#
            }
            Self::Heading6 => {
                r#"<path d="M4 12h8"></path><path d="M4 18V6"></path><path d="M12 18V6"></path><circle cx="19" cy="16" r="2"></circle><path d="M20 10c-2 2-3 3.5-3 6"></path>"#
            }
            Self::ListRestart => {
                r#"<path d="M21 6H3M7 12H3M7 18H3M12 18a5 5 0 0 0 9-3 4.5 4.5 0 0 0-4.5-4.5c-1.33 0-2.54.54-3.41 1.41L11 14M11 10v4h4"/>"#
            }
            Self::OrderedList => {
                r#"<path d="M2.8 4.4 4.6 3v7M2.8 10h3.8M2.2 15.5c.15-1.15 1.1-1.85 2.25-1.85 1.35 0 2.3.85 2.3 2 0 .8-.45 1.4-1.3 2.1L2.4 21h4.5" stroke-width="1.55"/><path d="M11 6.5h10M11 17.5h10" stroke-width="1.8"/>"#
            }
            Self::WrapText => r#"<path d="M3 6h18M3 12h15a3 3 0 1 1 0 6h-4m2-2-2 2 2 2M3 18h7"/>"#,
            // Same paths as alertPresentation.ts and calloutPresentation.ts in Web 1.0.5.
            Self::Info => r#"<path d="M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 11v6M12 7h.01"/>"#,
            Self::Lightbulb => r#"<path d="M9 18h6M10 22h4M9 14a6 6 0 1 1 6 0c-1 .7-1 1.7-1 4h-4c0-2.3 0-3.3-1-4Z"/>"#,
            Self::MessageSquareWarning => r#"<path d="M21 15V4a1 1 0 0 0-1-1H4a1 1 0 0 0-1 1v12a1 1 0 0 0 1 1h4v4l5-4h7a1 1 0 0 0 1-1ZM12 7v5M12 14h.01"/>"#,
            Self::TriangleAlert => r#"<path d="m10.3 3.9-8.6 14.4a2 2 0 0 0 1.7 3h17.2a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0ZM12 9v4M12 17h.01"/>"#,
            Self::Flame => r#"<path d="M12 22c4.4 0 7-3.2 7-7 0-2.8-1.7-4.8-3-6-.2 2.2-1.2 3.5-2.3 4.2C14 9.7 12.8 6 9 2c.3 3.3-1.3 5.8-3.1 8.2C4.7 11.8 5 13.4 5 15c0 3.8 2.6 7 7 7Z"/>"#,
            Self::CircleCheck => r#"<path d="M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM8 12l3 3 5-6"/>"#,
            Self::Quote => r#"<path d="M3 5h7v7a7 7 0 0 1-7 7v-3a4 4 0 0 0 4-4H3ZM14 5h7v7a7 7 0 0 1-7 7v-3a4 4 0 0 0 4-4h-4Z"/>"#,
            Self::Clock => r#"<path d="M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 6v6l4 2"/>"#,
            Self::CodeXml => r#"<path d="m8 7-5 5 5 5m8-10 5 5-5 5m-3-13-2 16"/>"#,
            Self::Paperclip => r#"<path d="m21 11-9 9a6 6 0 0 1-8.5-8.5l10-10a4 4 0 0 1 5.7 5.7l-10 10a2 2 0 0 1-2.8-2.8L16 5"/>"#,
            Self::Target => r#"<path d="M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM18 12a6 6 0 1 1-12 0 6 6 0 0 1 12 0ZM14 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z"/>"#,
            Self::Palette => r#"<circle cx="13.5" cy="6.5" r=".5"/><circle cx="17.5" cy="10.5" r=".5"/><circle cx="8.5" cy="7.5" r=".5"/><circle cx="6.5" cy="12.5" r=".5"/><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.926 0 1.648-.746 1.648-1.688 0-.437-.18-.835-.437-1.125-.29-.289-.438-.652-.438-1.125a1.64 1.64 0 0 1 1.668-1.668h1.996c3.051 0 5.555-2.503 5.555-5.554C21.965 6.012 17.461 2 12 2z"/>"#,
            Self::Shuffle => r#"<path d="M2 18h1.4c1.3 0 2.5-.6 3.3-1.7l6.1-8.6c.7-1.1 2-1.7 3.3-1.7H22"/><path d="m18 2 4 4-4 4"/><path d="M2 6h1.9c1.5 0 2.9.9 3.6 2.2"/><path d="M22 18h-5.9c-1.3 0-2.6-.7-3.3-1.8l-.5-.8"/><path d="m18 14 4 4-4 4"/>"#,
            Self::RotateCcw => r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#,
            Self::Pencil => r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#,
            Self::ChevronRight => r#"<path d="m9 18 6-6-6-6"/>"#,
            Self::PanelTopClose => r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="m9 16 3-3 3 3"/>"#,
            // ImageGridIcon.tsx uses the actual row and column divisions of each template.
            Self::Columns2 => r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M12 3v18"/>"#,
            Self::Rows2 => r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M3 12h18"/>"#,
            Self::Grid2X2 => r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M12 3v18M3 12h18"/>"#,
            Self::Grid3X2 => r#"<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 3v18M15 3v18M3 12h18"/>"#,
            Self::GalleryHorizontalEnd => r#"<path d="M2 7v10"/><path d="M6 5v14"/><rect width="12" height="18" x="10" y="3" rx="2"/>"#,
            Self::ArrowLeftRight => r#"<path d="M8 3 4 7l4 4"/><path d="M4 7h16"/><path d="m16 21 4-4-4-4"/><path d="M20 17H4"/>"#,
            Self::Replace => r#"<path d="M14 4a1 1 0 0 1 1-1"/><path d="M15 10a1 1 0 0 1-1-1"/><path d="M21 4a1 1 0 0 0-1-1"/><path d="M21 9a1 1 0 0 1-1 1"/><path d="m3 7 3 3 3-3"/><path d="M6 10V5a2 2 0 0 1 2-2h2"/><rect x="3" y="14" width="7" height="7" rx="1"/>"#,
            Self::Table => r#"<path d="M12 3v18"/><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M3 9h18"/><path d="M3 15h18"/>"#,
            Self::Calendar => r#"<path d="M8 2v4"/><path d="M16 2v4"/><rect width="18" height="18" x="3" y="4" rx="2"/><path d="M3 10h18"/>"#,
            Self::Sigma => r#"<path d="M18 7V5a1 1 0 0 0-1-1H6.5a.5.5 0 0 0-.4.8l4.5 6a2 2 0 0 1 0 2.4l-4.5 6a.5.5 0 0 0 .4.8H17a1 1 0 0 0 1-1v-2"/>"#,
            Self::Workflow => r#"<rect width="8" height="8" x="3" y="3" rx="2"/><path d="M7 11v4a2 2 0 0 0 2 2h4"/><rect width="8" height="8" x="13" y="13" rx="2"/>"#,
            Self::BarChart3 => r#"<path d="M3 3v16a2 2 0 0 0 2 2h16"/><path d="M18 17V9"/><path d="M13 17V5"/><path d="M8 17v-3"/>"#,
            // Match FormulaIcons.tsx, including the surrounding text and line placement.
            Self::InlineFormula => r#"<path d="M2 9h4M2 15h4M18 9h4M18 15h4M9 8l6 8M15 8l-6 8" stroke-width="1.7"/>"#,
            Self::BlockFormula => r#"<path d="M3 3h18M3 21h18M15 7H9l4 5-4 5h6" stroke-width="1.7"/>"#,
            Self::Minus => r#"<path d="M5 12h14"/>"#,
            Self::ListTree => r#"<path d="M21 12h-8"/><path d="M21 6H8"/><path d="M21 18h-8"/><path d="M3 6v4c0 1.1.9 2 2 2h3"/><path d="M3 10v6c0 1.1.9 2 2 2h3"/>"#,
            Self::CircleAlert => r#"<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>"#,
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
            Self::ArrowUpToLine => r#"<path d="M5 3h14"/><path d="m18 13-6-6-6 6"/><path d="M12 7v14"/>"#,
            Self::AlignVerticalJustifyCenter => r#"<rect width="14" height="6" x="5" y="16" rx="2"/><rect width="10" height="6" x="7" y="2" rx="2"/><path d="M2 12h20"/>"#,
            Self::ArrowDownToLine => r#"<path d="M12 17V3"/><path d="m6 11 6 6 6-6"/><path d="M19 21H5"/>"#,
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
        self.stroked_bitmap(color, 20)
    }

    /// Lucide's original stroke width in tenths of a viewBox unit.
    pub(super) fn stroked_bitmap(self, color: Color, weight: u8) -> Bitmap {
        type Icons = HashMap<(Glyph, [u8; 4], u8), Bitmap>;
        static ICONS: OnceLock<Mutex<Icons>> = OnceLock::new();
        let rgba =
            [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.0).round() as u8);
        let mut icons = ICONS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap();
        icons.entry((self, rgba, weight)).or_insert_with(|| {
            let [r, g, b, a] = rgba;
            let color = format!("#{r:02x}{g:02x}{b:02x}");
            let opacity = f32::from(a) / 255.0;
            let paths = self.paths();
            let stroke = f32::from(weight) / 10.;
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"
                    fill="none" color="{color}" stroke="{color}" stroke-width="{stroke}"
                    stroke-opacity="{opacity}" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
            );
            let rendered = noteboard_render::rasterize_svg_at_scale(svg, 3.0).expect("built-in glyph");
            Bitmap::from_rgba(rendered.width, rendered.height, rendered.rgba).expect("glyph bitmap")
        }).clone()
    }
}
