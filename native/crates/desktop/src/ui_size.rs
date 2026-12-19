//! Sizes for interface text and the controls around it.
//!
//! Interface surfaces are drawn at the default interface font size. The interface font size
//! setting scales them, and the window's text size (the system setting) scales them again.
//! [`Sizer`] applies both, so labels, the boxes around them and their measured widths agree.

use cpui::{Font, FontWeight, Theme, Ui};

/// The interface font size the layouts are drawn at.
pub(crate) const DESIGN_SIZE: f32 = 13.;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Sizer {
    theme: Theme,
    ratio: f32,
    /// How many pixels body text grew from the design size.
    more: f32,
}

impl Sizer {
    pub(crate) fn of(ui: &Ui<'_>) -> Self {
        Self::from_theme(ui.theme())
    }

    pub(crate) fn from_theme(theme: Theme) -> Self {
        let base = theme.with_text_scale(1.).font_size;
        let ratio = base / DESIGN_SIZE;
        let body = theme.text_size((DESIGN_SIZE * ratio * 2.).round() / 2.);
        Self {
            theme,
            ratio,
            // Smaller text keeps the drawn heights, so click targets never shrink.
            more: (body - DESIGN_SIZE).max(0.),
        }
    }

    /// The size to pass to `text_size`, which applies the window's text size itself.
    pub(crate) fn text(&self, px: f32) -> f32 {
        (px * self.ratio * 2.).round() / 2.
    }

    /// The drawn size of text designed at `px`, for button metrics and measuring.
    pub(crate) fn font(&self, px: f32) -> f32 {
        self.theme.text_size(self.text(px))
    }

    /// The height of a one-line control designed at `px`. As in the theme's own controls, it
    /// grows by as many pixels as body text, so the padding stays as drawn.
    pub(crate) fn len(&self, px: f32) -> f32 {
        self.rows(px, 1)
    }

    /// The height of a box designed at `px` around `lines` lines of text.
    pub(crate) fn rows(&self, px: f32, lines: u8) -> f32 {
        (px + f32::from(lines) * self.more * 1.3).round()
    }

    /// An icon designed at `px` beside text, which grows with that text.
    pub(crate) fn icon(&self, px: f32) -> f32 {
        (px * (DESIGN_SIZE + self.more) / DESIGN_SIZE).round()
    }

    /// The drawn width of `text` designed at `px`.
    pub(crate) fn width(&self, ui: &Ui<'_>, px: f32, weight: FontWeight, text: &str) -> f32 {
        ui.measure_text(Font::ui(self.font(px)).weight(weight), text)
            .ceil()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_font_size_and_system_text_size_both_apply() {
        let design = Sizer::from_theme(Theme::light().with_font_size(DESIGN_SIZE));
        assert_eq!(design.text(16.), 16.);
        assert_eq!(design.font(16.), 16.);
        assert_eq!((design.len(34.), design.icon(16.)), (34., 16.));

        let larger = Sizer::from_theme(Theme::light().with_font_size(18));
        assert_eq!(larger.text(13.), 18.);
        assert!(larger.font(16.) > 21.);
        assert_eq!(larger.len(34.), 34. + (5. * 1.3_f32).round());
        assert!(larger.rows(54., 2) > larger.len(54.));
        assert_eq!(larger.icon(13.), 18.);

        let system = Sizer::from_theme(Theme::light().with_font_size(18).with_text_scale(1.25));
        assert_eq!(system.text(13.), 18.);
        assert!(system.font(13.) > larger.font(13.));
        assert!(system.len(34.) > larger.len(34.));

        let smaller = Sizer::from_theme(Theme::light().with_font_size(12));
        assert!(smaller.text(13.) < 13.);
        assert_eq!((smaller.len(34.), smaller.icon(16.)), (34., 16.));
    }
}
