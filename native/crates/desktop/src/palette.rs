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
    pub tree_border: Color,
    pub tree_branch: Color,
    pub bar: Color,
    pub code: Color,
    pub code_surface: Color,
    pub code_language: Color,
    pub syntax_keyword: Color,
    pub syntax_builtin: Color,
    pub syntax_string: Color,
    pub syntax_number: Color,
    pub syntax_comment: Color,
    pub syntax_attr: Color,
    pub syntax_punctuation: Color,
    pub syntax_title: Color,
    pub inline_code_bg: Color,
    pub inline_code_ink: Color,
    pub search_active: Color,
    pub paper: Color,
    pub ink: Color,
    pub muted: Color,
    pub faint: Color,
    pub heading: Color,
    pub accent: Color,
    pub accent_strong: Color,
    pub link: Color,
    pub border: Color,
    pub hover: Color,
    pub active: Color,
    pub selected: Color,
    pub save_pending: Color,
    pub save_error: Color,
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
        include!(concat!(env!("OUT_DIR"), "/noteboard_palette.rs"))
    }

    pub fn theme(self) -> Theme {
        let palette = self.palette();
        let mut theme = if palette.dark {
            Theme::dark()
        } else {
            Theme::light()
        }
        .with_accent(palette.accent_strong)
        .with_font_size(14)
        .with_radius(6);
        theme.background = palette.paper;
        theme.foreground = palette.ink;
        // The light themes pair white lettering with filled controls. MoYe's
        // light blue fill needs the darker paper ink, including on hover.
        theme.accent_foreground = if palette.dark { palette.paper } else { Color::hex(0xffffff) };
        theme.surface = palette.bar;
        theme.muted = palette.hover;
        theme.muted_foreground = palette.muted;
        theme.border = palette.border;
        theme.border_strong = palette.faint;
        theme.secondary = palette.hover;
        theme.secondary_foreground = palette.ink;
        theme.selection = palette.selected;
        // CPUI already draws a one-pixel accent border on focused fields. The
        // outside ring is a halo, not three more pixels of the same border.
        theme.ring = palette.accent_strong.alpha(if palette.dark { 0.32 } else { 0.20 });
        theme.scrim = Color::hex(0).alpha(0.45);
        theme
    }
}
