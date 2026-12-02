//! Application entry point, window options and [`run`].

mod runner;
mod touch;
mod view;

use std::sync::Arc;

use cpui_render::{FontSet, FontSpec, Frame, Rect};
use winit::event_loop::EventLoop;

use crate::action::Keymap;
use crate::locale::Locale;
use crate::style::Length;
use crate::theme::Theme;
use crate::ui::{Bitmap, Ui};
use crate::window::Window;
use runner::Runner;

/// An application.
///
/// # Examples
///
/// ```
/// use cpui::{App, Ui, Window};
///
/// struct Editor {
///     dirty: bool,
///     confirming: bool,
/// }
///
/// impl App for Editor {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         ui.checkbox(&mut self.dirty, "Unsaved changes");
///         if std::mem::take(&mut self.confirming) {
///             ui.open_dialog("discard");
///         }
///         let discard = ui
///             .alert_dialog("discard", "Discard changes?")
///             .confirm("Discard")
///             .danger();
///         if discard.confirmed() {
///             self.dirty = false;
///             ui.quit();
///         }
///     }
///
///     fn close_requested(&mut self, _window: Window) -> bool {
///         self.confirming = self.dirty;
///         !self.dirty
///     }
/// }
/// # cpui::doctest::run(Editor { dirty: false, confirming: false });
/// ```
pub trait App: 'static {
    /// Declares the interface of this frame.
    fn ui(&mut self, ui: &mut Ui<'_>);

    /// Paints a [`Ui::custom`] area.
    fn paint(&mut self, tag: u32, frame: &mut Frame<'_>, rect: Rect) {
        let _ = (tag, frame, rect);
    }

    /// Called when the user closes a window; false keeps it open. The app exits after the last.
    ///
    /// On macOS, quitting with the Quit menu item, Command + Q or the Dock asks each open window in
    /// turn, and the app exits only if all agree; one that refuses keeps every window open. A
    /// logout, restart or shutdown quits without asking.
    fn close_requested(&mut self, window: Window) -> bool {
        let _ = window;
        true
    }
}

/// Requests redraws from any thread, such as when background work finishes. See [`Ui::waker`].
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
/// use std::sync::atomic::{AtomicBool, Ordering};
///
/// use cpui::Waker;
///
/// let woken = Arc::new(AtomicBool::new(false));
/// let flag = woken.clone();
/// let waker = Waker::new(move || flag.store(true, Ordering::Relaxed));
/// std::thread::spawn(move || waker.wake()).join().unwrap();
/// assert!(woken.load(Ordering::Relaxed));
/// ```
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// Creates a waker that calls `wake`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Waker;
    ///
    /// let waker = Waker::new(|| println!("redraw requested"));
    /// waker.wake();
    /// ```
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Waker {
        Waker(Arc::new(wake))
    }

    /// Requests a redraw.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Start").clicked() {
    ///     let waker = ui.waker();
    ///     std::thread::spawn(move || {
    ///         // Request a redraw once the computation is done.
    ///         waker.wake();
    ///     });
    /// }
    /// # });
    /// ```
    pub fn wake(&self) {
        (self.0)();
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Waker")
    }
}

/// Light, dark or system appearance.
///
/// # Examples
///
/// ```
/// use cpui::{Appearance, Options};
///
/// let options = Options::new("Reader").appearance(Appearance::Light);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    /// System.
    #[default]
    System,
    /// Light.
    Light,
    /// Dark.
    Dark,
}

/// Window options. Fields may be added: use the methods or `..Options::default()`.
///
/// # Examples
///
/// ```
/// use cpui::{Appearance, Color, FontSpec, Options, Theme};
///
/// let accent = Color::hex(0x16a34a);
/// let options = Options::new("Notes")
///     .size(960, 640)
///     .min_size(480, 320)
///     .appearance(Appearance::Dark)
///     .themes(
///         Theme::light().with_accent(accent),
///         Theme::dark().with_accent(accent),
///     )
///     .font(FontSpec::Name("Menlo".into()));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Content size in logical pixels.
    pub size: (f32, f32),
    /// Position in logical pixels, `None` for the system default.
    pub position: Option<(f32, f32)>,
    /// Minimum content size in logical pixels.
    pub min_size: Option<(f32, f32)>,
    /// User resizable.
    pub resizable: bool,
    /// Start in full screen.
    pub fullscreen: bool,
    /// Title bar and taskbar icon (Windows, Linux). macOS uses the app bundle's.
    pub icon: Option<Bitmap>,
    /// Appearance.
    pub appearance: Appearance,
    /// Light and dark themes.
    pub themes: (Theme, Theme),
    /// The fonts and their weights; what is left empty uses the platform's.
    pub fonts: FontSet,
    /// Key bindings, shared by all windows. Only the main window's are used.
    pub keymap: Keymap,
    /// Built-in text, such as alert dialog buttons.
    pub locale: Locale,
    /// `id` of the page's `<canvas>` to draw into (web only). See [`Options::canvas`].
    #[cfg(target_arch = "wasm32")]
    pub canvas: Option<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            title: "CPUI".into(),
            size: (800.0, 600.0),
            position: None,
            min_size: None,
            resizable: true,
            fullscreen: false,
            icon: None,
            appearance: Appearance::System,
            themes: (Theme::light(), Theme::dark()),
            fonts: FontSet::default(),
            keymap: Keymap::new(),
            locale: Locale::en(),
            #[cfg(target_arch = "wasm32")]
            canvas: None,
        }
    }
}

impl Options {
    /// Creates default options with `title`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("Notes");
    /// assert_eq!(options.title, "Notes");
    /// ```
    pub fn new(title: impl Into<String>) -> Options {
        Options {
            title: title.into(),
            ..Options::default()
        }
    }

    /// Draws into the page's `<canvas>` with this `id` (web only).
    ///
    /// The page sizes the canvas with CSS and the window follows it. Without this, the window
    /// uses `<canvas id="cpui">`; if the canvas is missing, one of the size in [`Options::size`]
    /// is appended to the page. Give each window of [`Ui::open_window`] its own canvas. A canvas
    /// named here gets the keyboard focus when clicked, not when its window opens.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use cpui::Options;
    ///
    /// // <canvas id="preview" style="width: 100%; height: 320px"></canvas>
    /// let options = Options::new("Preview").canvas("preview");
    /// ```
    #[cfg(target_arch = "wasm32")]
    #[must_use]
    pub fn canvas(mut self, id: impl Into<String>) -> Options {
        self.canvas = Some(id.into());
        self
    }

    /// Sets the content size in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("Notes").size(960, 640);
    /// assert_eq!(options.size, (960.0, 640.0));
    /// ```
    #[must_use]
    pub fn size(mut self, width: impl Length, height: impl Length) -> Options {
        self.size = (width.px(), height.px());
        self
    }

    /// Sets the window position in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("Notes").position(120, 80);
    /// assert_eq!(options.position, Some((120.0, 80.0)));
    /// ```
    #[must_use]
    pub fn position(mut self, x: impl Length, y: impl Length) -> Options {
        self.position = Some((x.px(), y.px()));
        self
    }

    /// Sets the minimum content size in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("Notes").min_size(480, 320);
    /// assert_eq!(options.min_size, Some((480.0, 320.0)));
    /// ```
    #[must_use]
    pub fn min_size(mut self, width: impl Length, height: impl Length) -> Options {
        self.min_size = Some((width.px(), height.px()));
        self
    }

    /// Sets whether the user can resize.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("About").size(360, 240).resizable(false);
    /// assert!(!options.resizable);
    /// ```
    #[must_use]
    pub fn resizable(mut self, resizable: bool) -> Options {
        self.resizable = resizable;
        self
    }

    /// Sets whether to start in full screen.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Options;
    ///
    /// let options = Options::new("Presentation").fullscreen(true);
    /// assert!(options.fullscreen);
    /// ```
    #[must_use]
    pub fn fullscreen(mut self, fullscreen: bool) -> Options {
        self.fullscreen = fullscreen;
        self
    }

    /// Sets the window icon. See [`Options::icon`].
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Bitmap, Options};
    ///
    /// let blue = [37_u8, 99, 235, 255].repeat(16 * 16);
    /// let icon = Bitmap::from_rgba(16, 16, blue).unwrap();
    /// let options = Options::new("Notes").icon(icon);
    /// assert!(options.icon.is_some());
    /// ```
    #[must_use]
    pub fn icon(mut self, icon: Bitmap) -> Options {
        self.icon = Some(icon);
        self
    }

    /// Sets the appearance.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Appearance, Options};
    ///
    /// let options = Options::new("Reader").appearance(Appearance::Dark);
    /// assert_eq!(options.appearance, Appearance::Dark);
    /// ```
    #[must_use]
    pub fn appearance(mut self, appearance: Appearance) -> Options {
        self.appearance = appearance;
        self
    }

    /// Sets one theme for both light and dark appearance.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Color, Options, Theme};
    ///
    /// let brand = Theme::light().with_accent(Color::hex(0x16a34a));
    /// let options = Options::new("Notes").theme(brand);
    /// assert_eq!(options.themes, (brand, brand));
    /// ```
    #[must_use]
    pub fn theme(self, theme: Theme) -> Options {
        self.themes(theme, theme)
    }

    /// Sets the light and dark themes.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Color, Options, Theme};
    ///
    /// let accent = Color::hex(0x16a34a);
    /// let light = Theme::light().with_accent(accent);
    /// let dark = Theme::dark().with_accent(accent);
    /// let options = Options::new("Notes").themes(light, dark);
    /// assert!(options.themes.1.is_dark());
    /// ```
    #[must_use]
    pub fn themes(mut self, light: Theme, dark: Theme) -> Options {
        self.themes = (light, dark);
        self
    }

    /// Sets the [`Keymap`]. Only the main window's is used.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Keymap, Options};
    ///
    /// cpui::actions! {
    ///     enum Command {
    ///         Save = "save",
    ///     }
    /// }
    ///
    /// let options = Options::new("Notes").keymap(Keymap::new().bind("mod-s", Command::Save));
    /// assert_eq!(options.keymap.keys(Command::Save).count(), 1);
    /// ```
    #[must_use]
    pub fn keymap(mut self, keymap: Keymap) -> Options {
        self.keymap = keymap;
        self
    }

    /// Sets the built-in [`Locale`] text.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Locale, Options};
    ///
    /// let options = Options::new("笔记").locale(Locale::zh_cn());
    /// assert_eq!(options.locale.ok, "确定");
    /// ```
    #[must_use]
    pub fn locale(mut self, locale: Locale) -> Options {
        self.locale = locale;
        self
    }

    /// Appends a fallback font.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSpec, Options};
    ///
    /// let options = Options::new("Editor")
    ///     .font(FontSpec::Name("Menlo".into()))
    ///     .font(FontSpec::Path("fonts/Custom.ttf".into()));
    /// assert_eq!(options.fonts.ui.len(), 2);
    /// ```
    #[must_use]
    pub fn font(mut self, font: FontSpec) -> Options {
        self.fonts.ui.push(font);
        self
    }

    /// Appends a font for monospaced text; the first that opens is used and the rest cover the
    /// characters it lacks.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSpec, Options};
    ///
    /// let options = Options::new("Editor").mono_font(FontSpec::Name("Menlo".into()));
    /// assert_eq!(options.fonts.mono.len(), 1);
    /// ```
    #[must_use]
    pub fn mono_font(mut self, font: FontSpec) -> Options {
        self.fonts.mono.push(font);
        self
    }

    /// Sets all the fonts: the interface and monospaced lists, their weights, and the stacks
    /// of the app's own kinds of text.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{FontSet, FontSpec, FontStack, FontWeight, FontWeights, Options};
    ///
    /// let mut fonts = FontSet::default();
    /// fonts.weights = FontWeights::uniform(FontWeight(450));
    /// let body = fonts.add(FontStack::proportional(vec![FontSpec::Name("Georgia".into())]));
    /// let options = Options::new("Reader").fonts(fonts);
    /// assert_eq!(options.fonts.stacks.len(), 1);
    /// # let _ = body;
    /// ```
    #[must_use]
    pub fn fonts(mut self, fonts: FontSet) -> Options {
        self.fonts = fonts;
        self
    }
}

/// Why running failed.
///
/// # Examples
///
/// ```
/// use cpui::Offscreen;
///
/// if let Err(error) = Offscreen::new(200.0, 100.0, 1.0) {
///     eprintln!("cannot create the drawing target: {error}");
/// }
/// ```
#[derive(Debug)]
pub struct Error(pub(crate) String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// Opens the main window and runs `app` until all windows close or [`Ui::quit`] is called.
///
/// # Errors
///
/// If the event loop, window or renderer cannot be created, for example without a font.
///
/// # Examples
///
/// ```no_run
/// use cpui::{App, Options, Ui};
///
/// struct Hello;
///
/// impl App for Hello {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         ui.heading("Hello");
///     }
/// }
///
/// fn main() -> Result<(), cpui::Error> {
///     cpui::run(Options::new("Hello").size(480, 320), Hello)
/// }
/// ```
#[cfg(not(target_os = "android"))]
pub fn run(options: Options, app: impl App) -> Result<(), Error> {
    let event_loop = EventLoop::<runner::Event>::with_user_event()
        .build()
        .map_err(|e| Error(e.to_string()))?;
    drive(event_loop, options, app)
}

/// The Android application handle.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

/// Runs `app` on Android until the activity ends.
///
/// `android` comes from `android_main`. Suspending releases the window but keeps interface state.
///
/// # Errors
///
/// If the event loop, window or renderer cannot be created, for example without a font.
///
/// # Examples
///
/// ```no_run
/// use cpui::{AndroidApp, App, Options, Ui};
///
/// struct Hello;
///
/// impl App for Hello {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         ui.heading("Hello");
///     }
/// }
///
/// #[unsafe(no_mangle)]
/// fn android_main(android: AndroidApp) {
///     cpui::run(android, Options::new("Hello"), Hello).unwrap();
/// }
/// ```
#[cfg(target_os = "android")]
pub fn run(android: AndroidApp, options: Options, app: impl App) -> Result<(), Error> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    crate::platform::android::set_app(&android);
    let event_loop = EventLoop::<runner::Event>::with_user_event()
        .with_android_app(android)
        .build()
        .map_err(|e| Error(e.to_string()))?;
    drive(event_loop, options, app)
}

#[cfg(not(target_arch = "wasm32"))]
fn drive(
    event_loop: EventLoop<runner::Event>,
    options: Options,
    app: impl App,
) -> Result<(), Error> {
    let mut runner = Runner::new(options, app, event_loop.create_proxy());
    event_loop.run_app(&mut runner).map_err(|e| Error(e.to_string()))?;
    runner.error.map_or(Ok(()), Err)
}

/// The browser owns the event loop, so this returns once the app is scheduled.
#[cfg(target_arch = "wasm32")]
fn drive(
    event_loop: EventLoop<runner::Event>,
    options: Options,
    app: impl App,
) -> Result<(), Error> {
    use winit::platform::web::EventLoopExtWebSys;
    crate::platform::web::log_panics();
    let runner = Runner::new(options, app, event_loop.create_proxy());
    event_loop.spawn_app(runner);
    Ok(())
}
