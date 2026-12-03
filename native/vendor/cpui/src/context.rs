//! Interface state and the frame pipeline. Reused buffers keep a settled interface allocation-free.

mod damage;
mod focus;
mod pointer;
mod settings;
mod text;
pub(crate) mod touch;

use crate::platform::Instant;
use std::sync::Arc;

use cpui_render::{Color, FontSet, Rect, Renderer};

use crate::access::Access;
use crate::action::{ActionKey, Keymap};
use crate::app::{App, Appearance, Options, Waker};
use crate::edit::Cursor;
use crate::element::{Cmd, Content};
use crate::file_dialog::FileDialog;
use crate::id::{Id, IdMap, IdSet};
use crate::inertia::Inertia;
use crate::input::{CursorIcon, Input, Key, KeySet};
use crate::layout::{NONE, Tree};
use crate::locale::Locale;
use crate::offscreen::Offscreen;
use crate::paint::paint;
use crate::style::{Direction, Style};
use crate::theme::Theme;
use crate::ui::Ui;
use crate::ui::tree::TreeLine;
use crate::window::Window;
use crate::wrap::Wrapped;

/// A multiline input's lines, what they were wrapped from, and the frame it was last seen.
pub(crate) type KeptLines = (Wrapped, Vec<(usize, usize)>, u64);

/// Maximum build passes per frame.
const MAX_PASSES: u32 = 4;

/// The focused widget that takes input method text. The candidate window opens at `caret`, relative
/// to the content box of `node`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ImeTarget {
    pub(crate) id: Id,
    pub(crate) node: u32,
    pub(crate) caret: Rect,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ScrollState {
    /// Scrolled distance along the scroll axis, in logical pixels.
    pub(crate) offset: f32,
    /// Visible length in the previous frame.
    pub(crate) viewport: f32,
    /// Content length in the previous frame.
    pub(crate) extent: f32,
    pub(crate) frame: Rect,
    /// While dragging the scrollbar: press position relative to the thumb start.
    pub(crate) grab: f32,
    pub(crate) horizontal: bool,
    pub(crate) focus_offscreen: bool,
    /// The last pass that declared it.
    seen: u64,
}

/// The result of a frame, which the window layer applies.
///
/// # Examples
///
/// ```
/// use cpui::{Context, Offscreen, Theme};
///
/// # fn main() -> Result<(), cpui::Error> {
/// let mut target = Offscreen::new(200.0, 100.0, 1.0)?;
/// let mut ctx = Context::new(Theme::light());
/// # struct Hello;
/// # impl cpui::App for Hello {
/// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
/// #         ui.text("Hello");
/// #     }
/// # }
/// # let mut app = Hello;
/// let output = ctx.frame(&mut target, &mut app);
/// assert!(output.drawn);
/// assert!(!output.quit);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FrameOutput {
    /// Drawn and presented. If false, all buffers were busy: redraw at the next refresh.
    pub drawn: bool,
    /// Draw the next frame right away.
    pub repaint: bool,
    /// A widget that takes text has focus: enable the input method and, on mobile, the keyboard.
    pub ime: bool,
    /// Input method candidate window area, in logical pixels.
    pub ime_area: Option<Rect>,
    /// Damaged area in square logical pixels, excluding buffer rotation redraws.
    pub damaged: f32,
    /// Time of a timed redraw.
    pub wake: Option<Instant>,
    /// Pointer shape.
    pub cursor: CursorIcon,
    /// Copied or cut text for the system clipboard.
    pub clipboard: Option<String>,
    /// Requested window title.
    pub title: Option<String>,
    /// Requested full screen state.
    pub fullscreen: Option<bool>,
    /// Quit the application.
    pub quit: bool,
    /// File dialog to open. Return the result with the same id in
    /// [`Input::file_dialog`](crate::Input::file_dialog).
    pub file_dialog: Option<(Id, FileDialog)>,
    /// Windows to open. Bring already open ones to the front.
    pub open_windows: Vec<(Window, Options)>,
    /// Close this window.
    pub close_window: bool,
    pub(crate) applied_fonts: Option<FontSet>,
}

/// Interface state kept between frames.
///
/// It needs no window: tests drive it with an [`Offscreen`].
///
/// # Examples
///
/// ```
/// use cpui::{App, Context, Offscreen, Theme, Ui};
///
/// struct Counter(u32);
///
/// impl App for Counter {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         if ui.button("Add one").clicked() {
///             self.0 += 1;
///         }
///     }
/// }
///
/// # fn main() -> Result<(), cpui::Error> {
/// let mut target = Offscreen::new(200.0, 100.0, 1.0)?;
/// let mut ctx = Context::new(Theme::light());
/// let mut app = Counter(0);
/// ctx.frame(&mut target, &mut app);
///
/// // Press on the button, then release.
/// ctx.input.pointer = Some((10.0, 10.0));
/// ctx.input.pressed = true;
/// ctx.frame(&mut target, &mut app);
/// ctx.input.released = true;
/// ctx.frame(&mut target, &mut app);
/// assert_eq!(app.0, 1);
/// # Ok(())
/// # }
/// ```
pub struct Context {
    pub(crate) theme: Theme,
    pub(crate) locale: Locale,
    /// Light and dark.
    themes: [Theme; 2],
    appearance: Appearance,
    system_dark: bool,
    /// Colors fading from one theme to another: from, to, and how far, 0–1.
    theme_fade: Option<(Theme, Theme, f32)>,
    /// Input for the next frame, written by the window layer.
    pub input: Input,

    pub(crate) tree: Tree,
    pub(crate) elements: Vec<Content>,
    pub(crate) strings: String,
    pub(crate) clips: Vec<Rect>,
    /// Layer of each node: 0 is the base, each overlay subtree adds one in declaration order.
    pub(crate) layers: Vec<u16>,
    pub(crate) top_layer: u16,
    /// The layer each layer was declared in (the base maps to itself).
    layer_parents: Vec<u16>,
    /// Open popups closable with Escape (panel or dialog backdrop), this pass.
    closers: Vec<Id>,
    /// Topmost closable popup of the previous pass, the only one that gets Escape.
    escape_target: Option<Id>,
    /// Since when the pointer has hovered the current widget.
    pub(crate) hot_since: Option<Instant>,
    /// The installed translations' revision this context last followed.
    #[cfg(feature = "i18n")]
    translations_seen: u64,
    /// When a tooltip was last showing: the next one soon after needs no wait.
    pub(crate) tooltip_at: Option<Instant>,
    /// Whether the hovered widget was pressed: its tooltip stays hidden until the pointer
    /// leaves it, so that it does not cover the popup the press opened.
    pub(crate) tooltip_pressed: bool,
    /// Earliest timed redraw.
    pub(crate) wake: Option<Instant>,
    /// Widgets with an open menu or panel, and the frame last seen.
    pub(crate) popups: IdMap<Id, u64>,
    /// Containers whose available width was queried this frame.
    pub(crate) measured: Vec<(Id, u32)>,
    /// Containers that build only the rows near their visible part: id, node, and the range of
    /// their height built. A pass whose visible part leaves that range is rebuilt.
    pub(crate) culled: Vec<(Id, u32, f32, f32)>,
    /// Their content width after the last layout, and the frame last queried.
    pub(crate) widths: IdMap<Id, (f32, u64)>,
    /// Context menus: position and frame last seen.
    pub(crate) menus: IdMap<Id, ((f32, f32), u64)>,
    /// Open dialogs and the frame last declared.
    pub(crate) dialogs: IdMap<Id, u64>,
    /// Of each open dialog: the focus before it showed, and whether its ring was visible.
    pub(crate) dialog_focus: IdMap<Id, (Option<Id>, bool)>,
    pub(crate) toggles: IdMap<Id, (bool, u64)>,
    pub(crate) forms: IdMap<Id, (f32, u64)>,
    /// State of `Ui::local`.
    pub(crate) locals: IdMap<Id, (Box<dyn std::any::Any>, u64)>,
    pub(crate) cursor: CursorIcon,
    /// Widget clicked with the secondary button.
    pub(crate) secondary: Option<Id>,
    /// Consecutive click count (2 for a double click).
    pub(crate) clicks: u32,
    last_press: Option<(Instant, (f32, f32))>,
    pub(crate) clipboard: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) quit: bool,
    pub(crate) fullscreen: Option<bool>,
    pub(crate) window_fullscreen: bool,
    pub(crate) file_dialog: Option<(Id, FileDialog)>,
    pub(crate) window: Window,
    pub(crate) windows: Vec<Window>,
    pub(crate) open_windows: Vec<(Window, Options)>,
    pub(crate) close_window: bool,
    pub(crate) waker: Waker,
    /// Interactive widgets of this frame.
    pub(crate) widgets: Vec<(Id, u32)>,
    /// Labels with selectable text.
    pub(crate) selectables: Vec<(Id, u32)>,
    /// Selection in a label, in byte positions.
    pub(crate) text_selection: Option<(Id, Cursor)>,
    pub(crate) editables: Vec<Id>,
    /// Touch selection handles and edit menu.
    pub(crate) touch: touch::TouchSelection,
    /// In declaration order.
    pub(crate) menu_items: Vec<(Id, u32)>,
    /// Tree rows in display order. Arrow keys use the previous pass's.
    pub(crate) tree_lines: Vec<TreeLine>,
    pub(crate) last_tree_lines: Vec<TreeLine>,
    /// Widgets that handle drags themselves: dragging on them does not scroll.
    pub(crate) grabbers: Vec<Id>,
    pub(crate) scrollers: Vec<(Id, u32)>,
    /// Canvas nodes declared to fill themselves with an opaque color.
    pub(crate) opaque: Vec<u32>,
    pub(crate) cmds: Vec<Cmd>,
    /// Byte ranges in `strings` of wrapped text lines.
    pub(crate) lines: Vec<(u32, u32)>,
    /// Keys used this frame, checked for duplicates in debug builds.
    keys: IdSet<Id>,
    warned: IdSet<Id>,

    /// Previous frame: visible rect and layer of each widget, in declaration order.
    hits: Vec<(Id, Rect, u16)>,
    /// Previous frame: visible and full rects.
    rects: IdMap<Id, (Rect, Rect)>,
    /// Previous frame: vertical scroll areas.
    scroll_hits: Vec<(Id, Rect, u16)>,
    /// Previous frame: horizontal scroll areas.
    scroll_hits_x: Vec<(Id, Rect, u16)>,
    pub(crate) scroll: IdMap<Id, ScrollState>,
    inertia: Inertia,
    /// Input selection, scroll offset and frame last used.
    pub(crate) carets: IdMap<Id, (Cursor, (f32, f32), u64)>,
    /// Lines of multiline inputs, with the text they were wrapped from, and the frame last seen.
    pub(crate) wraps: IdMap<Id, KeptLines>,
    /// Text being edited in number inputs.
    pub(crate) edits: IdMap<Id, (String, u64)>,
    /// Byte ranges of input lines in `strings`, see `Content::Input`.
    pub(crate) input_lines: Vec<(u32, u32)>,
    /// Scratch: byte ranges of lines in an input's text.
    pub(crate) scratch_lines: Vec<(usize, usize)>,

    pub(crate) hot: Option<Id>,
    /// Topmost vertical and horizontal scroll areas under the pointer.
    pub(crate) hot_scroll: [Option<Id>; 2],
    pub(crate) active: Option<Id>,
    pub(crate) clicked: Option<Id>,
    pub(crate) focus: Option<Id>,
    pub(crate) focus_claimed: bool,
    /// Focus did not come from the pointer, or the usable area changed: scroll it into view.
    pub(crate) reveal_focus: bool,
    /// Focus came from the keyboard: show the focus ring.
    pub(crate) focus_visible: bool,
    /// Widget just focused with Tab; an input selects all.
    pub(crate) tabbed: Option<Id>,
    pub(crate) focusables: Vec<(Id, u32)>,
    /// Modal backdrop node. Focus stays in its layer and above.
    pub(crate) modal: Option<u32>,
    /// See [`Context::accessibility`].
    pub(crate) access: Vec<Access>,
    /// Physical per logical pixel, for accessibility coordinates.
    pub(crate) scale: f32,
    /// Click requested by assistive technology, applied next frame.
    pub(crate) access_click: Option<Id>,
    /// Input text set by assistive technology.
    pub(crate) access_value: Option<(Id, String)>,
    pub(crate) ime: Option<ImeTarget>,
    pub(crate) repaint: bool,
    /// This pass handled input that may change app state: build again.
    settle: bool,
    /// This pass relied on unknown or stale layout: build again.
    pub(crate) relayout: bool,
    /// Window size of the last pass; a change invalidates widget positions.
    built_size: Option<(f32, f32)>,
    last_pointer: Option<(f32, f32)>,

    /// Rects drawn along with the background fill.
    pub(crate) base: Vec<(Rect, Color)>,
    /// Nodes whose background is in `base`.
    pub(crate) based: Vec<bool>,
    /// The subtree may still add to `base`.
    chain: Vec<bool>,
    background: Option<Color>,

    /// Paint rect and content hash of each node, compared to find damage.
    paints: Vec<(Rect, u64)>,
    painted: Vec<(Rect, u64)>,
    /// A change of theme or window size redraws everything.
    painted_with: Option<(Theme, (f32, f32))>,
    font_revision: Option<u64>,
    pub(crate) pending_fonts: Option<FontSet>,
    /// Window edge insets (such as the iOS safe area), used as root padding.
    pub(crate) insets: crate::style::Edges,
    pub(crate) toasts: Vec<crate::ui::toast::Entry>,
    pub(crate) toast_position: crate::ui::toast::ToastPosition,
    /// Pass count. Also varies the hash of always-redrawn custom areas.
    pub(crate) frames: u64,
    /// Effective opacity of each node.
    pub(crate) opacities: Vec<f32>,
    /// Transitions and the frame each was last used.
    anims: IdMap<(Id, u8), (Transition, u64)>,
    /// Keys handled by the focused widget and open popups in the previous pass.
    handled: KeySet,
    handling: KeySet,
    keymap: Arc<Keymap>,
    /// Actions true in this pass.
    pub(crate) triggered: Vec<ActionKey>,
    /// Actions true in the next pass.
    pub(crate) triggering: Vec<ActionKey>,
    /// Actions disabled in the previous pass.
    actions_off: Vec<ActionKey>,
    pub(crate) actions_set: Vec<(ActionKey, bool)>,
    pub(crate) modal_before: bool,
    /// A widget's focus request waiting for the modal layer to allow it.
    pub(crate) deferred_focus: Option<Id>,
    /// A dismissing dialog restored focus before the next pass removes its scrim.
    pub(crate) modal_focus_restored: bool,
    last_time: Option<Instant>,
    /// Origin of continuous animations.
    pub(crate) epoch: Instant,
    /// Seconds since the previous frame, in the first pass; 0 in later passes.
    dt: f32,
    /// Seconds since the previous frame, in every pass.
    frame_dt: f32,
}

impl Context {
    /// Creates interface state with the theme `theme`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Context, Theme};
    ///
    /// let ctx = Context::new(Theme::dark());
    /// assert!(ctx.theme().is_dark());
    /// ```
    pub fn new(theme: Theme) -> Context {
        Context {
            theme,
            locale: Locale::en(),
            themes: [theme; 2],
            appearance: Appearance::System,
            system_dark: false,
            theme_fade: None,
            input: Input::default(),
            tree: Tree::default(),
            elements: Vec::new(),
            strings: String::new(),
            clips: Vec::new(),
            layers: Vec::new(),
            top_layer: 0,
            layer_parents: Vec::new(),
            closers: Vec::new(),
            escape_target: None,
            hot_since: None,
            #[cfg(feature = "i18n")]
            translations_seen: 0,
            tooltip_pressed: false,
            tooltip_at: None,
            wake: None,
            popups: IdMap::default(),
            measured: Vec::new(),
            culled: Vec::new(),
            widths: IdMap::default(),
            dialogs: IdMap::default(),
            dialog_focus: IdMap::default(),
            toggles: IdMap::default(),
            forms: IdMap::default(),
            locals: IdMap::default(),
            menus: IdMap::default(),
            cursor: CursorIcon::Default,
            secondary: None,
            clicks: 0,
            last_press: None,
            clipboard: None,
            title: None,
            quit: false,
            fullscreen: None,
            window_fullscreen: false,
            file_dialog: None,
            window: Window::MAIN,
            windows: vec![Window::MAIN],
            open_windows: Vec::new(),
            close_window: false,
            waker: Waker::new(|| {}),
            widgets: Vec::new(),
            selectables: Vec::new(),
            text_selection: None,
            editables: Vec::new(),
            touch: touch::TouchSelection::default(),
            menu_items: Vec::new(),
            tree_lines: Vec::new(),
            last_tree_lines: Vec::new(),
            grabbers: Vec::new(),
            scrollers: Vec::new(),
            opaque: Vec::new(),
            cmds: Vec::new(),
            lines: Vec::new(),
            keys: IdSet::default(),
            warned: IdSet::default(),
            hits: Vec::new(),
            rects: IdMap::default(),
            scroll_hits: Vec::new(),
            scroll_hits_x: Vec::new(),
            scroll: IdMap::default(),
            inertia: Inertia::default(),
            carets: IdMap::default(),
            wraps: IdMap::default(),
            edits: IdMap::default(),
            input_lines: Vec::new(),
            scratch_lines: Vec::new(),
            hot: None,
            hot_scroll: [None; 2],
            active: None,
            clicked: None,
            focus: None,
            focus_claimed: false,
            reveal_focus: false,
            focus_visible: false,
            tabbed: None,
            focusables: Vec::new(),
            modal: None,
            access: Vec::new(),
            scale: 1.0,
            access_click: None,
            access_value: None,
            ime: None,
            repaint: false,
            settle: false,
            relayout: false,
            built_size: None,
            last_pointer: None,
            base: Vec::new(),
            based: Vec::new(),
            chain: Vec::new(),
            background: None,
            paints: Vec::new(),
            painted: Vec::new(),
            painted_with: None,
            font_revision: None,
            pending_fonts: None,
            insets: crate::style::Edges::default(),
            toasts: Vec::new(),
            toast_position: Default::default(),
            frames: 0,
            opacities: Vec::new(),
            anims: IdMap::default(),
            handled: KeySet::default(),
            handling: KeySet::default(),
            keymap: Arc::default(),
            triggered: Vec::new(),
            triggering: Vec::new(),
            actions_off: Vec::new(),
            actions_set: Vec::new(),
            modal_before: false,
            deferred_focus: None,
            modal_focus_restored: false,
            last_time: None,
            epoch: Instant::now(),
            dt: 0.0,
            frame_dt: 0.0,
        }
    }

    /// True in the next pass.
    pub(crate) fn trigger(&mut self, action: ActionKey) {
        if !self.triggering.contains(&action) {
            self.triggering.push(action);
        }
    }

    /// Uses this pass's declaration, else the previous one's.
    pub(crate) fn action_enabled(&self, action: ActionKey) -> bool {
        match self.actions_set.iter().rfind(|(a, _)| *a == action) {
            Some(&(_, on)) => on,
            None => !self.actions_off.contains(&action),
        }
    }

    /// Builds, lays out and draws a frame on the offscreen target `target`.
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
    /// let output = ctx.frame(&mut target, &mut app);
    /// assert!(output.drawn);
    /// assert!(!output.quit);
    /// # Ok(())
    /// # }
    /// ```
    pub fn frame<A: App>(&mut self, target: &mut Offscreen, app: &mut A) -> FrameOutput {
        self.draw(&mut target.renderer, app)
    }

    pub(crate) fn draw<A: App>(&mut self, renderer: &mut Renderer, app: &mut A) -> FrameOutput {
        let applied_fonts = self.pending_fonts.take().and_then(|fonts| {
            match renderer.set_fonts(&fonts) {
                Ok(()) => Some(fonts),
                Err(error) => {
                    eprintln!("cpui: cannot replace fonts: {error}");
                    None
                }
            }
        });
        let revision = renderer.font_system().revision();
        if self.font_revision != Some(revision) {
            // Another window may have changed the shared font system since we drew.
            renderer.set_font_system(renderer.font_system().clone());
            self.font_revision = Some(revision);
            self.painted_with = None;
        }
        self.scale = renderer.scale();
        self.begin();
        let mut ime_area = self.pass(renderer, app);
        // Rebuild until stable. A clicked action is true only in the next pass, so three is common.
        let mut passes = 1;
        while self.unsettled() && passes < MAX_PASSES {
            self.input.end_frame();
            self.resume();
            ime_area = self.pass(renderer, app);
            passes += 1;
        }
        // Not stable at the limit, or a theme still fading: continue next frame.
        self.repaint |= self.unsettled() || self.theme_fade.is_some();
        if self.background != Some(self.theme.background) {
            renderer.set_background(self.theme.background);
            self.background = Some(self.theme.background);
        }
        self.declare_hints(renderer);
        let damaged = self.declare_damage(renderer);
        let drawn = renderer.draw(|frame| paint(self, frame, app));
        if drawn {
            std::mem::swap(&mut self.paints, &mut self.painted);
            self.painted_with = Some((self.theme, renderer.logical_size()));
        }
        let ime = self.ime.is_some();
        let output = FrameOutput {
            drawn,
            repaint: self.repaint || self.pending_fonts.is_some(),
            ime,
            ime_area,
            damaged,
            wake: self.wake,
            cursor: self.cursor,
            clipboard: self.clipboard.take(),
            title: self.title.take(),
            fullscreen: self.fullscreen.take(),
            quit: std::mem::take(&mut self.quit),
            file_dialog: self.file_dialog.take(),
            open_windows: std::mem::take(&mut self.open_windows),
            close_window: std::mem::take(&mut self.close_window),
            applied_fonts,
        };
        self.input.end_frame();
        output
    }

    /// Returns the input method candidate area.
    fn pass<A: App>(&mut self, renderer: &Renderer, app: &mut A) -> Option<Rect> {
        self.frames += 1;
        self.handled = std::mem::take(&mut self.handling);
        std::mem::swap(&mut self.triggered, &mut self.triggering);
        self.triggering.clear();
        // Delivered actions may change widgets declared before them.
        self.settle |= !self.triggered.is_empty();
        self.actions_off.clear();
        let off = self.actions_set.iter().filter(|(_, on)| !on);
        self.actions_off.extend(off.map(|&(action, _)| action));
        self.actions_set.clear();
        let size = renderer.logical_size();
        self.relayout |= self.built_size != Some(size);
        self.built_size = Some(size);
        self.build(renderer, app);
        self.tree.layout_widths();
        self.wrap_texts(renderer);
        self.tree.layout_heights();
        let ime_area = self.after_layout();
        self.select_text(renderer);
        self.touch_end_pass();
        ime_area
    }

    fn unsettled(&self) -> bool {
        self.settle || self.relayout || self.hover_changed() || !self.triggering.is_empty()
    }

    /// Later passes: input is consumed, hover is recomputed, transitions do not advance.
    fn resume(&mut self) {
        let hot = self.topmost(&self.hits).map(|(id, _)| id);
        if hot != self.hot {
            self.hot_since = self.last_time;
            self.tooltip_pressed = false;
        }
        self.hot = hot;
        self.hot_scroll = self.scrollers_under_pointer();
        self.dt = 0.0;
        self.wake = None;
        self.cursor = CursorIcon::Default;
        self.clicked = None;
        self.secondary = None;
        self.focus_claimed = false;
        self.ime = None;
        self.repaint = self.inertia.active();
        (self.settle, self.relayout) = (false, false);
    }

    fn begin(&mut self) {
        // The framework's text follows the installed translations' language.
        #[cfg(feature = "i18n")]
        if let Some(locale) = crate::i18n::locale_since(&mut self.translations_seen) {
            self.set_locale(locale);
        }
        let now = self.input.time.unwrap_or_else(Instant::now);
        // While transitions run, they advance by the time between frames, at most a 15 Hz
        // frame. After an idle spell, such as before a click, by one 60 Hz frame, so that a
        // transition starts at its beginning.
        let longest = if self.repaint { 1.0 / 15.0 } else { 1.0 / 60.0 };
        self.dt = self.last_time.map_or(0.0, |t| {
            now.saturating_duration_since(t).as_secs_f32().min(longest)
        });
        self.frame_dt = self.dt;
        self.last_time = Some(now);
        let top = self.topmost(&self.hits);
        let hot = top.map(|(id, _)| id);
        if hot != self.hot || self.hot_since.is_none() {
            self.hot_since = Some(now);
        }
        if hot != self.hot {
            self.tooltip_pressed = false;
        }
        self.tooltip_pressed |= hot.is_some() && self.input.pressed;
        self.hot = hot;
        self.hot_scroll = self.scrollers_under_pointer();
        self.wake = None;
        self.cursor = CursorIcon::Default;
        self.clicked = None;
        self.secondary = self.hot.filter(|_| self.input.secondary);
        self.touch_begin();
        self.focus_claimed = false;
        self.ime = None;
        self.repaint = false;
        self.relayout = false;
        self.fade_theme();
        let input = &self.input;
        let dragged = input.down && input.pointer != self.last_pointer;
        self.settle = input.pressed
            || input.secondary
            || input.released
            || input.cancel
            || dragged
            || !input.keys.is_empty()
            || !input.text.is_empty()
            || !input.shortcuts.is_empty()
            || !input.dropped.is_empty()
            || input.file_dialog.is_some()
            || self.access_click.is_some()
            || self.access_value.is_some();
        self.last_pointer = input.pointer;
        // Press and release in one frame: release first if still held, else it is a full click.
        let release_first = input.pressed && input.released && input.down;
        if release_first {
            self.release();
        }
        if self.input.pressed {
            self.count_click(now);
            // A press that stops a fling is not a click.
            let caught = self.inertia.catch();
            self.active = self.hot.filter(|_| !caught);
        }
        if self.input.cancel {
            self.active = None;
        }
        if self.input.released && !release_first {
            self.release();
        }
        if let Some(id) = self.access_click.take() {
            self.clicked = Some(id);
        }
        self.route_scroll(top, now);
        if self.input.released {
            self.inertia.release(now);
        }
        if let Some((id, delta)) = self.inertia.step(self.dt) {
            match self.scroll.get_mut(&id) {
                Some(state) => state.offset += delta,
                None => self.inertia.stop(id),
            }
        }
        self.repaint |= self.inertia.active();
    }

    fn build<A: App>(&mut self, renderer: &Renderer, app: &mut A) {
        self.tree.clear();
        self.elements.clear();
        self.strings.clear();
        self.widgets.clear();
        self.selectables.clear();
        self.editables.clear();
        self.menu_items.clear();
        self.measured.clear();
        self.culled.clear();
        self.closers.clear();
        std::mem::swap(&mut self.tree_lines, &mut self.last_tree_lines);
        self.tree_lines.clear();
        self.grabbers.clear();
        self.scrollers.clear();
        self.opaque.clear();
        self.cmds.clear();
        self.input_lines.clear();
        self.focusables.clear();
        self.modal_before = self.modal.is_some();
        self.modal = None;
        self.access.clear();
        self.keys.clear();
        let (w, h) = renderer.logical_size();
        self.tree.open(Style::column().w(w).h(h).padding(self.insets));
        self.elements.push(Content::Box);
        app.ui(&mut Ui::new(self, renderer));
        Ui::new(self, renderer).toasts();
        Ui::new(self, renderer).touch_selection();
        if self.input.pressed && !self.focus_claimed {
            self.focus = None;
        }
    }

    fn after_layout(&mut self) -> Option<Rect> {
        let n = self.tree.nodes.len();
        self.clips.clear();
        self.layers.clear();
        self.layer_parents.clear();
        self.layer_parents.push(0);
        self.top_layer = 0;
        for i in 0..n {
            let node = &self.tree.nodes[i];
            // Overlays escape the parent's clip and get their own layer.
            let (parent, layer) = if node.parent == NONE {
                (Rect::new(0.0, 0.0, f32::MAX, f32::MAX), 0)
            } else if node.float.is_some() {
                self.top_layer += 1;
                self.layer_parents.push(self.layers[node.parent as usize]);
                (self.tree.nodes[0].rect, self.top_layer)
            } else {
                let p = node.parent as usize;
                (self.clips[p], self.layers[p])
            };
            self.layers.push(layer);
            let clip = if node.style.clip {
                parent.intersect(node.rect)
            } else {
                parent
            };
            self.clips.push(clip);
        }
        self.opacities.clear();
        for i in 0..n {
            let node = &self.tree.nodes[i];
            let parent = if node.parent == NONE {
                1.0
            } else {
                self.opacities[node.parent as usize]
            };
            self.opacities.push(parent * node.style.opacity);
        }
        let frame = self.frames;
        self.anims.retain(|_, &mut (_, seen)| seen == frame);
        self.carets.retain(|_, &mut (_, _, seen)| seen == frame);
        self.wraps.retain(|_, &mut (_, _, seen)| seen == frame);
        self.edits.retain(|_, &mut (_, seen)| seen == frame);
        self.popups.retain(|_, seen| *seen == frame);
        self.menus.retain(|_, &mut (_, seen)| seen == frame);
        // A dialog may not be declared on the frame it opens: keep it one more.
        self.dialogs.retain(|_, seen| *seen + 1 >= frame);
        self.dialog_focus.retain(|id, _| self.dialogs.contains_key(id));
        self.toggles.retain(|_, &mut (_, seen)| seen == frame);
        self.forms.retain(|_, &mut (_, seen)| seen == frame);
        // `Drop` does the cleanup.
        self.locals.retain(|_, (_, seen)| *seen == frame);

        // Rebuild if a container's available width differs from the one used.
        let window = self.tree.nodes.first().map_or(0.0, |root| root.rect.w);
        for &(id, node) in &self.measured {
            let n = &self.tree.nodes[node as usize];
            let inner = (n.rect.w - n.style.padding.left - n.style.padding.right).max(0.0);
            let known = self.widths.insert(id, (inner, frame)).map_or(window, |(w, _)| w);
            self.relayout |= (known - inner).abs() > 0.5;
        }
        self.widths.retain(|_, &mut (_, seen)| seen == frame);

        self.hits.clear();
        self.rects.clear();
        for &(id, node) in &self.widgets {
            let full = self.tree.nodes[node as usize].rect;
            let visible = self.clips[node as usize].intersect(full);
            self.hits.push((id, visible, self.layers[node as usize]));
            self.rects.insert(id, (visible, full));
            // Canvas commands depend on the size known at build time.
            if let Content::Drawing { size, .. } = self.elements[node as usize]
                && size != (full.w, full.h)
            {
                self.relayout = true;
            }
        }
        for &(id, node, top, bottom) in &self.culled {
            let full = self.tree.nodes[node as usize].rect;
            let visible = self.clips[node as usize].intersect(full);
            self.rects.insert(id, (visible, full));
            let (from, to) = (visible.y - full.y, visible.bottom() - full.y);
            self.relayout |= visible.h > 0.0 && (from < top - 0.5 || to > bottom + 0.5);
        }
        let layer_of = |id: Id| (self.hits.iter()).find(|h| h.0 == id).map(|h| h.2);
        self.escape_target = (self.closers.iter().copied())
            .filter_map(|id| Some((layer_of(id)?, id)))
            .max_by_key(|&(layer, _)| layer)
            .map(|(_, id)| id);
        self.scroll_hits.clear();
        self.scroll_hits_x.clear();
        for &(id, node) in &self.scrollers {
            let n = &self.tree.nodes[node as usize];
            let p = n.style.padding;
            let horizontal = n.style.direction == Direction::Row;
            let viewport = if horizontal {
                n.rect.w - p.left - p.right
            } else {
                n.rect.h - p.top - p.bottom
            };
            let viewport = viewport.max(0.0);
            let max = (n.extent - viewport).max(0.0);
            let offset = n.scroll.clamp(0.0, max);
            let visible = self.clips[node as usize].intersect(n.rect);
            let state = self.scroll.entry(id).or_default();
            let resized =
                (state.viewport, state.extent, state.frame) != (viewport, n.extent, n.rect);
            *state = ScrollState {
                offset,
                viewport,
                extent: n.extent,
                frame: n.rect,
                grab: state.grab,
                horizontal,
                focus_offscreen: state.focus_offscreen,
                seen: self.frames,
            };
            if offset != n.scroll {
                self.inertia.stop(id);
            }
            self.relayout |= offset != n.scroll || (resized && max > 0.0);
            let hits = if horizontal {
                &mut self.scroll_hits_x
            } else {
                &mut self.scroll_hits
            };
            hits.push((id, visible, self.layers[node as usize]));
        }
        let inertia = &mut self.inertia;
        self.scroll.retain(|&id, state| {
            let kept = state.seen == frame;
            if !kept {
                inertia.stop(id);
            }
            kept
        });

        self.contain_modal_focus();
        self.apply_deferred_focus();
        if self.input.keys.contains(&Key::Tab) {
            self.move_focus();
        }
        self.move_in_menu();
        if std::mem::take(&mut self.reveal_focus) {
            self.reveal_focused();
        }

        let ImeTarget { node, caret, .. } = self.ime?;
        let node = &self.tree.nodes[node as usize];
        let (rect, padding) = (node.rect, node.style.padding);
        let (x, y) = (
            rect.x + padding.left + caret.x,
            rect.y + padding.top + caret.y,
        );
        Some(Rect::new(x, y, caret.w, caret.h))
    }

    /// Eases a transition (0–1) toward `target`; a new widget starts there.
    pub(crate) fn animate(&mut self, id: Id, slot: u8, target: f32) -> f32 {
        self.animate_slower(id, slot, target, 1.0)
    }

    /// Like [`Self::animate`], taking `factor` times the theme's motion.
    pub(crate) fn animate_slower(&mut self, id: Id, slot: u8, target: f32, factor: f32) -> f32 {
        let (motion, frame) = (self.theme.motion * factor, self.frames);
        let entry = (self.anims.entry((id, slot))).or_insert((Transition::at(target), frame));
        entry.1 = frame;
        // A transition set off by this frame's input in a later pass starts as if in the first,
        // in step with those that started there: one section closing as another opens.
        let starts = entry.0.to != target;
        let dt = if starts { self.frame_dt } else { self.dt };
        let shown = entry.0.step(target, dt, motion);
        if shown != target {
            self.repaint = true;
        }
        shown
    }

    /// Eases a length in logical pixels toward `target` over `factor` times the theme's motion,
    /// however far that is; a new widget starts there.
    pub(crate) fn animate_length(&mut self, id: Id, slot: u8, target: f32, factor: f32) -> f32 {
        let (seconds, frame) = (self.theme.motion * factor, self.frames);
        let entry = (self.anims.entry((id, slot))).or_insert((Transition::at(target), frame));
        entry.1 = frame;
        let starts = entry.0.to != target;
        let dt = if starts { self.frame_dt } else { self.dt };
        // The whole way in `seconds`.
        let far = (target - if starts { entry.0.shown } else { entry.0.from }).abs();
        let shown = entry.0.step(target, dt, if far > 0.0 { seconds / far } else { 0.0 });
        if shown != target {
            self.repaint = true;
        }
        shown
    }

    /// Eases toward 1 while `on` and back to 0 over `factor` times the theme's motion, keeping
    /// nothing for a value at rest at 0.
    pub(crate) fn fade(&mut self, id: Id, slot: u8, on: bool, factor: f32) -> f32 {
        if !self.anims.contains_key(&(id, slot)) {
            if !on {
                return 0.0;
            }
            // From 0, where it was at rest.
            self.anims.insert((id, slot), (Transition::at(0.0), self.frames));
        }
        let shown = self.animate_slower(id, slot, if on { 1.0 } else { 0.0 }, factor);
        if shown <= 0.0 {
            self.anims.remove(&(id, slot));
        }
        shown
    }

    pub(crate) fn now(&self) -> Instant {
        self.last_time.unwrap_or_else(Instant::now)
    }

    pub(crate) fn wake_at(&mut self, at: Instant) {
        self.wake = Some(self.wake.map_or(at, |w| w.min(at)));
    }

    /// Full rect after the previous layout.
    pub(crate) fn full_rect_of(&self, id: Id) -> Option<Rect> {
        self.rects.get(&id).map(|&(_, full)| full)
    }

    /// The previous pass's visible and full rects of `id`.
    pub(crate) fn rects_of(&self, id: Id) -> Option<(Rect, Rect)> {
        self.rects.get(&id).copied()
    }

    /// Records a key and warns once about duplicates in debug builds.
    pub(crate) fn check_key(&mut self, id: Id) {
        if cfg!(debug_assertions) && !self.keys.insert(id) && self.warned.insert(id) {
            eprintln!(
                "cpui: duplicate key under one parent ({id:?}); its items share focus, caret and scroll state"
            );
        }
    }
}

/// A value easing towards its target. Each change of target starts a new transition from where
/// the value is shown, so both directions start fast and settle slowly, and a reversal halfway
/// carries on from where it was.
#[derive(Clone, Copy)]
pub(crate) struct Transition {
    /// Where the current transition started.
    from: f32,
    to: f32,
    /// Through the current transition, 0 to 1, before easing.
    progress: f32,
    shown: f32,
}

impl Transition {
    fn at(value: f32) -> Transition {
        Transition {
            from: value,
            to: value,
            progress: 1.0,
            shown: value,
        }
    }

    /// Moves `dt` seconds towards `target` and returns the value to show. A transition across
    /// the whole range, 0 to 1, takes `motion` seconds; a shorter one takes less.
    pub(crate) fn step(&mut self, target: f32, dt: f32, motion: f32) -> f32 {
        if target != self.to {
            (self.from, self.to, self.progress) = (self.shown, target, 0.0);
        }
        let length = motion * (self.to - self.from).abs();
        self.progress = match length > 0.0 {
            true => (self.progress + dt / length).min(1.0),
            false => 1.0,
        };
        let eased = 1.0 - (1.0 - self.progress) * (1.0 - self.progress);
        self.shown = match self.progress >= 1.0 {
            true => self.to,
            false => self.from + (self.to - self.from) * eased,
        };
        self.shown
    }
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[derive(Default)]
    struct Probe {
        fonts: Option<FontSet>,
        revision: u64,
    }

    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.revision = ui.font_revision();
            if let Some(fonts) = self.fonts.take() {
                ui.set_fonts(fonts);
            }
            ui.text("Font probe");
        }
    }

    #[test]
    fn font_update_reflows_and_repaints_renderers_sharing_the_font_system() {
        let mut first = Context::new(Theme::light());
        let mut second = Context::new(Theme::light());
        let mut primary = Offscreen::new(200., 100., 1.).unwrap();
        let mut peer = Offscreen::new(200., 100., 1.).unwrap();
        peer.renderer.set_font_system(primary.renderer.font_system().clone());
        let mut probe = Probe::default();
        first.frame(&mut primary, &mut probe);
        second.frame(&mut peer, &mut probe);
        let initial = probe.revision;

        let mut fonts = FontSet::default();
        fonts.add(cpui_render::FontStack::monospaced(Vec::new()));
        probe.fonts = Some(fonts.clone());
        assert!(first.frame(&mut primary, &mut probe).repaint);
        assert_eq!(probe.revision, initial);
        let changed = first.frame(&mut primary, &mut probe);
        assert_eq!(changed.applied_fonts, Some(fonts));
        assert_ne!(probe.revision, initial);
        let applied = probe.revision;
        assert_eq!(changed.damaged, 20_000.);

        let changed = second.frame(&mut peer, &mut probe);
        assert_eq!(probe.revision, applied);
        assert_eq!(changed.damaged, 20_000.);
        assert_eq!(second.frame(&mut peer, &mut probe).damaged, 0.);
    }
}

#[cfg(test)]
mod tests;
