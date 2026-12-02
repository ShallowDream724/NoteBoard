use cpui::{Appearance, Color, Theme};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ThemeName {
    #[default]
    ChenGuang,
    HuPo,
    MoYe,
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub bg: Color,
    pub sidebar: Color,
    pub titlebar: Color,
    pub statusbar: Color,
    pub tree_ink: Color,
    pub tree_muted: Color,
    pub tree_hover: Color,
    pub tree_selected: Color,
    pub bar: Color,
    pub paper: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub border: Color,
    pub hover: Color,
    pub selected: Color,
    pub dark: bool,
    pub amber: bool,
}

impl ThemeName {
    pub fn appearance(self) -> Appearance {
        if self == Self::MoYe {
            Appearance::Dark
        } else {
            Appearance::Light
        }
    }

    pub fn palette(self) -> Palette {
        let [
            bg,
            sidebar,
            bar,
            paper,
            ink,
            muted,
            accent,
            border,
            hover,
            selected,
        ] = match self {
            Self::ChenGuang => [
                0xf8fafc, 0xffffff, 0xf1f5f9, 0xffffff, 0x1e293b, 0x64748b, 0x2563eb, 0xe2e8f0,
                0xeaf0f7, 0xdbeafe,
            ],
            Self::HuPo => [
                0xefeee9, 0xf5f4ef, 0xeae7dc, 0xfaf9f5, 0x141413, 0x6b6860, 0xa34d2e, 0xe2dfd3,
                0xefeee9, 0xfee8dd,
            ],
            Self::MoYe => [
                0x151f30, 0x1e293b, 0x1e293b, 0x0f172a, 0xc6cfdd, 0x9ba8ba, 0x60a5fa, 0x334155,
                0x334155, 0x263f61,
            ],
        }
        .map(Color::hex);
        // Matches the titlebar tint and explorer/status tokens in the desktop stylesheet.
        let [
            titlebar,
            statusbar,
            tree_ink,
            tree_muted,
            tree_hover,
            tree_selected,
        ] = match self {
            Self::ChenGuang => [0xdce9fd, 0xffffff, 0x334155, 0x94a3b8, 0xf9fafb, 0xe5e7eb],
            Self::HuPo => [0xf4e2d9, 0xfaf9f5, 0x141413, 0x9b978f, 0xefeee9, 0xe2dfd3],
            Self::MoYe => [0x2a3f5d, 0x1e293b, 0xc6cfdd, 0x8996aa, 0x334155, 0x475569],
        }
        .map(Color::hex);
        Palette {
            bg,
            sidebar,
            titlebar,
            statusbar,
            tree_ink,
            tree_muted,
            tree_hover,
            tree_selected,
            bar,
            paper,
            ink,
            muted,
            accent,
            border,
            hover,
            selected,
            dark: self == Self::MoYe,
            amber: self == Self::HuPo,
        }
    }

    pub fn theme(self) -> Theme {
        let palette = self.palette();
        let mut theme = if palette.dark {
            Theme::dark()
        } else {
            Theme::light()
        }
        .with_accent(palette.accent)
        .with_font_size(14)
        .with_radius(6);
        theme.background = palette.paper;
        theme.foreground = palette.ink;
        theme.surface = palette.paper;
        theme.muted = palette.hover;
        theme.muted_foreground = palette.muted;
        theme.border = palette.border;
        theme.border_strong = palette.muted.alpha(0.48);
        theme.secondary = palette.hover;
        theme.secondary_foreground = palette.ink;
        theme.selection = palette.selected;
        theme
    }
}
