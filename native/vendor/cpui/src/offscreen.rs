//! Drawing into memory without a window.

use cpui_render::{Color, Renderer, Snapshot};

use crate::app::Error;

/// An in-memory target of `width` × `height` logical pixels at `scale`.
///
/// Draw with [`Context::frame`](crate::Context::frame), read with [`Offscreen::snapshot`].
///
/// # Examples
///
/// ```
/// use cpui::{Context, Offscreen, Theme};
///
/// # fn main() -> Result<(), cpui::Error> {
/// # struct Hello;
/// # impl cpui::App for Hello {
/// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
/// #         ui.text("Hello");
/// #     }
/// # }
/// # let mut app = Hello;
/// let mut target = Offscreen::new(200.0, 100.0, 2.0)?;
/// let mut ctx = Context::new(Theme::dark());
/// ctx.frame(&mut target, &mut app);
///
/// let snapshot = target.snapshot();
/// assert_eq!((snapshot.width, snapshot.height), (400, 200));
/// assert_eq!(snapshot.pixels.len(), 400 * 200);
/// # Ok(())
/// # }
/// ```
pub struct Offscreen {
    pub(crate) renderer: Renderer,
}

impl Offscreen {
    /// Creates a target using the platform's default fonts.
    ///
    /// # Errors
    ///
    /// Returns an error when no usable font can be found.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Offscreen;
    ///
    /// # fn main() -> Result<(), cpui::Error> {
    /// let target = Offscreen::new(320.0, 240.0, 2.0)?;
    /// // The size is converted to physical pixels by the scale factor.
    /// assert_eq!(target.snapshot().width, 640);
    /// # Ok(())
    /// # }
    /// ```
    pub fn new(width: f32, height: f32, scale: f32) -> Result<Offscreen, Error> {
        let renderer = Renderer::offscreen(width, height, scale, Color::hex(0xffffff));
        renderer
            .map(|renderer| Offscreen { renderer })
            .map_err(|e| Error(e.to_string()))
    }

    /// Returns the most recently completed frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// let snapshot = target.snapshot();
    /// assert_eq!((snapshot.width, snapshot.height), (200, 100));
    /// // Each pixel is 0xAARRGGBB; the top-left corner is the white background.
    /// assert_eq!(snapshot.pixels[0] & 0x00ff_ffff, 0xffffff);
    /// # Ok(())
    /// # }
    /// ```
    pub fn snapshot(&self) -> &Snapshot {
        static EMPTY: Snapshot = Snapshot {
            pixels: Vec::new(),
            width: 0,
            height: 0,
        };
        self.renderer.snapshot().unwrap_or(&EMPTY)
    }

    /// Redraws all of the next frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// target.invalidate();
    /// let output = ctx.frame(&mut target, &mut app);
    /// assert!(output.drawn);
    /// # Ok(())
    /// # }
    /// ```
    pub fn invalidate(&mut self) {
        self.renderer.invalidate();
    }

    /// Limits drawing threads: 1 disables parallel drawing, 0 (default) decides by redrawn area.
    /// Like [`Self::new`] with the given fonts, so that what is drawn does not depend on the
    /// machine's fonts.
    #[doc(hidden)]
    #[allow(clippy::missing_errors_doc)]
    pub fn with_fonts(
        width: f32,
        height: f32,
        scale: f32,
        fonts: &cpui_render::FontSet,
    ) -> Result<Offscreen, Error> {
        let background = Color::hex(0xffffff);
        let renderer = Renderer::offscreen_with(width, height, scale, background, fonts);
        renderer
            .map(|renderer| Offscreen { renderer })
            .map_err(|e| Error(e.to_string()))
    }

    /// Hints glyphs or not, whatever the platform's default (off on macOS, on elsewhere).
    #[doc(hidden)]
    #[must_use]
    pub fn with_hinting(self, hinting: bool) -> Offscreen {
        let renderer = self.renderer.with_hinting(hinting);
        Offscreen { renderer }
    }

    #[doc(hidden)]
    #[must_use]
    pub fn with_threads(self, threads: usize) -> Offscreen {
        let renderer = self.renderer.with_threads(threads);
        Offscreen { renderer }
    }

    /// Cycles through `buffers` images, like a window's buffers, to test partial redraws.
    #[doc(hidden)]
    #[must_use]
    pub fn with_buffers(self, buffers: usize) -> Offscreen {
        let renderer = self.renderer.with_buffers(buffers);
        Offscreen { renderer }
    }
}
