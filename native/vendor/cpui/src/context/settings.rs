//! Interface settings: theme, appearance, locale, insets, keymap, waker and windows.

use std::sync::Arc;

use cpui_render::FontSet;

use super::Context;
use crate::action::Keymap;
use crate::app::{Appearance, Waker};
use crate::locale::Locale;
use crate::theme::Theme;
use crate::window::Window;

impl Context {
    /// Replaces the fonts on the next frame. A failed load keeps the current fonts.
    pub fn set_fonts(&mut self, fonts: FontSet) {
        self.pending_fonts = Some(fonts);
    }

    /// Returns the current theme.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Theme};
    ///
    /// let ctx = Context::new(Theme::light());
    /// assert_eq!(ctx.theme().accent, Theme::light().accent);
    /// ```
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Replaces the theme with `theme` for both light and dark appearance.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_theme(Theme::dark());
    /// assert!(ctx.theme().is_dark());
    /// ```
    pub fn set_theme(&mut self, theme: Theme) {
        self.set_themes(theme, theme);
    }

    /// Sets the light and dark themes. The appearance picks one of them.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_themes(Theme::light(), Theme::dark());
    /// ctx.set_system_dark(true);
    /// assert!(ctx.theme().is_dark());
    /// ```
    pub fn set_themes(&mut self, light: Theme, dark: Theme) {
        self.themes = [light, dark];
        self.resolve_theme();
    }

    /// Sets the window of this interface and the application's open windows.
    ///
    /// New interface state belongs to [`Window::MAIN`], the only window open.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Theme, Window};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// let settings = Window::named("settings");
    /// ctx.set_windows(settings, &[Window::MAIN, settings]);
    /// ```
    pub fn set_windows(&mut self, window: Window, open: &[Window]) {
        self.window = window;
        self.windows.clear();
        self.windows.extend_from_slice(open);
    }

    /// Sets the text the framework shows by itself. See [`Locale`].
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Locale, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_locale(Locale::zh_cn());
    /// assert_eq!(ctx.locale().cancel, "取消");
    /// ```
    pub fn set_locale(&mut self, locale: Locale) {
        self.settle |= locale != self.locale;
        self.locale = locale;
    }

    /// Returns the text the framework shows by itself.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Locale, Theme};
    ///
    /// let ctx = Context::new(Theme::light());
    /// assert_eq!(ctx.locale(), Locale::en());
    /// ```
    pub fn locale(&self) -> Locale {
        self.locale
    }

    pub(crate) fn themes(&self) -> (Theme, Theme) {
        (self.themes[0], self.themes[1])
    }

    /// Returns the current appearance setting.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Appearance, Context, Theme};
    ///
    /// let ctx = Context::new(Theme::light());
    /// assert_eq!(ctx.appearance(), Appearance::System);
    /// ```
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// Sets the appearance: always light, always dark, or following the system.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Appearance, Context, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_themes(Theme::light(), Theme::dark());
    /// ctx.set_appearance(Appearance::Dark);
    /// assert!(ctx.theme().is_dark());
    /// ```
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        self.resolve_theme();
    }

    /// Sets whether the system currently uses a dark appearance.
    ///
    /// It applies when the appearance follows the system.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Appearance, Context, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_themes(Theme::light(), Theme::dark());
    /// ctx.set_system_dark(true);
    /// assert!(ctx.theme().is_dark());
    /// // A fixed light appearance does not follow the system.
    /// ctx.set_appearance(Appearance::Light);
    /// assert!(!ctx.theme().is_dark());
    /// ```
    pub fn set_system_dark(&mut self, dark: bool) {
        self.system_dark = dark;
        self.resolve_theme();
    }

    /// A change during a build triggers another pass.
    pub(super) fn resolve_theme(&mut self) {
        let dark = match self.appearance {
            Appearance::System => self.system_dark,
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        let theme = self.themes[usize::from(dark)];
        // Already there, or on the way.
        let heading = self.theme_fade.map_or(self.theme, |(_, to, _)| to);
        if theme == heading {
            return;
        }
        self.settle = true;
        // Once something is on screen, colors fade from what it shows; sizes change at once.
        let shown = self.theme;
        let recolored = theme.blend(&shown, 0.0) != shown;
        let fades = theme.motion > 0.0 && self.painted_with.is_some() && recolored;
        self.theme_fade = fades.then_some((shown, theme, 0.0));
        self.theme = if fades {
            shown.blend(&theme, 0.0)
        } else {
            theme
        };
    }

    /// Moves a theme fade on by the frame's time, over twice the theme's motion.
    pub(super) fn fade_theme(&mut self) {
        let Some((from, to, done)) = &mut self.theme_fade else {
            return;
        };
        *done += self.dt / (2.0 * to.motion);
        if *done >= 1.0 {
            self.theme = *to;
            self.theme_fade = None;
        } else {
            // Fast at first, settling at the end, as other transitions.
            let eased = 1.0 - (1.0 - *done) * (1.0 - *done);
            self.theme = from.blend(to, eased);
        }
    }

    /// Sets the clear insets at the window edges in logical pixels, such as a safe area.
    ///
    /// The background still fills the window.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Edges, Theme};
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_insets(Edges {
    ///     top: 44.0,
    ///     bottom: 34.0,
    ///     ..Edges::default()
    /// });
    /// ```
    pub fn set_insets(&mut self, insets: crate::style::Edges) {
        self.reveal_focus |= insets != self.insets && self.focus.is_some();
        self.insets = insets;
    }

    /// Returns the application's keymap. See [`Keymap`].
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Keymap, Theme};
    ///
    /// let ctx = Context::new(Theme::light());
    /// assert_eq!(ctx.keymap(), &Keymap::new());
    /// ```
    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    /// Replaces the keymap. See [`Ui::set_keymap`](crate::Ui::set_keymap).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Keymap, Theme};
    ///
    /// cpui::actions! {
    ///     enum Command {
    ///         Save = "save",
    ///     }
    /// }
    ///
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_keymap(Keymap::new().bind("mod-s", Command::Save));
    /// assert_eq!(ctx.keymap().keys(Command::Save).count(), 1);
    /// ```
    pub fn set_keymap(&mut self, keymap: Keymap) {
        if *self.keymap != keymap {
            self.keymap = Arc::new(keymap);
            self.settle = true;
        }
    }

    pub(crate) fn shared_keymap(&self) -> &Arc<Keymap> {
        &self.keymap
    }

    /// Takes another window's keymap.
    pub(crate) fn share_keymap(&mut self, keymap: Arc<Keymap>) {
        self.keymap = keymap;
    }

    /// Sets how other threads request a redraw.
    ///
    /// The window layer connects it to the event loop.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    ///
    /// use cpui::{Context, Theme, Waker};
    ///
    /// let woken = Arc::new(AtomicBool::new(false));
    /// let flag = Arc::clone(&woken);
    /// let mut ctx = Context::new(Theme::light());
    /// ctx.set_waker(Waker::new(move || flag.store(true, Ordering::Relaxed)));
    /// ```
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = waker;
    }
}
