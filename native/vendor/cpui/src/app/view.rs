//! One window of the app: interface state, the system window and renderer, and event and output
//! syncing. See `runner` for multiple windows.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cpui_render::{Rect, Renderer};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::EventLoopProxy;
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};
use winit::window::{Fullscreen, Theme as WinitTheme, Window as WinitWindow};

use super::runner::Event;
use super::touch::Touch;
use super::{App, Appearance, Options, Waker};
use crate::context::{Context, FrameOutput};
use crate::id::Id;
use crate::input::{CursorIcon, Key, KeyCode, Shortcut};
use crate::locale::Locale;
use crate::platform::{self, Instant, MOBILE, Native};
use crate::theme::Theme;
use crate::window::Window;

/// Logical pixels per wheel line.
const LINE_SCROLL: f32 = 40.0;

/// Android: interval for re-reading the insets.
#[cfg(target_os = "android")]
const INSETS_POLL: Duration = Duration::from_millis(250);

/// Android: keeps re-reading after the input method closes, to cover the keyboard animation.
#[cfg(target_os = "android")]
const INSETS_SETTLE: Duration = Duration::from_secs(1);

fn winit_cursor(cursor: CursorIcon) -> winit::window::CursorIcon {
    use winit::window::CursorIcon as W;
    match cursor {
        CursorIcon::Default => W::Default,
        CursorIcon::Pointer => W::Pointer,
        CursorIcon::Text => W::Text,
        CursorIcon::Grab => W::Grab,
        CursorIcon::Grabbing => W::Grabbing,
        CursorIcon::ResizeHorizontal => W::EwResize,
        CursorIcon::ResizeVertical => W::NsResize,
        CursorIcon::NotAllowed => W::NotAllowed,
    }
}

/// Title bar theme; `None` follows the system.
fn window_theme(appearance: Appearance) -> Option<WinitTheme> {
    match appearance {
        // winit does not know the system appearance on Linux (X11 treats `None` as dark; Wayland
        // blocks querying the portal at window creation), and on Windows a window created without
        // a theme has the system's title bar restored over a theme set later: pass the value read.
        Appearance::System => platform::system_dark_hint().map(|dark| match dark {
            true => WinitTheme::Dark,
            false => WinitTheme::Light,
        }),
        Appearance::Light => Some(WinitTheme::Light),
        Appearance::Dark => Some(WinitTheme::Dark),
    }
}

/// Light theme, dark theme, appearance and locale.
pub(super) type Style = (Theme, Theme, Appearance, Locale);

pub(super) struct Shared {
    pub(super) proxy: EventLoopProxy<Event>,
    /// Set by `CPUI_TRACE`: log events and frames to stderr to find needless redraws.
    pub(super) trace: bool,
    /// Origin of startup logs.
    pub(super) started: Instant,
}

impl Shared {
    pub(super) fn mark(&self, step: &str) {
        if self.trace {
            let ms = self.started.elapsed().as_secs_f64() * 1000.0;
            eprintln!("cpui: {step} at {ms:.1} ms");
        }
    }
}

/// Destroyed on mobile suspend and rebuilt on resume.
pub(super) struct Surface {
    pub(super) window: Arc<WinitWindow>,
    pub(super) renderer: Renderer,
    pub(super) native: Native,
    pub(super) access: accesskit_winit::Adapter,
}

pub(super) struct View {
    pub(super) key: Window,
    pub(super) options: Options,
    pub(super) ctx: Context,
    pub(super) surface: Option<Surface>,
    /// Cursor last sent to the window.
    pub(super) cursor: CursorIcon,
    dialog_open: Option<Arc<Id>>,
    /// Appearance last sent to the window.
    pub(super) appearance: Appearance,
    pub(super) modifiers: ModifiersState,
    /// Shown after the first frame.
    pub(super) shown: bool,
    /// Continuous drawing requested.
    pub(super) animating: bool,
    pub(super) wake: Option<Instant>,
    pub(super) last_frame: Instant,
    /// IME state last sent to the window.
    pub(super) ime: Option<bool>,
    /// Candidate window area last sent, with the scale it was sent at: Windows and X11 turn it into
    /// pixels at once, so a new scale must send it again. Forgotten when the IME is switched, the
    /// window gains focus or the IME starts, as the input method may have moved it.
    pub(super) ime_area: Option<(Rect, f64)>,
    /// IME target of the previous frame.
    pub(super) ime_target: Option<Id>,
    pub(super) touch: Touch,
    /// A finger just lifted: clear the pointer after this frame, as touch has no hover.
    pub(super) lifted: bool,
    /// Zero size because minimized (Windows, which sends no `WindowEvent::Occluded`). Neither draw
    /// nor lay out then, or scroll positions would change.
    minimized: bool,
    /// Android: last IME state change and last inset read.
    #[cfg(target_os = "android")]
    pub(super) insets_polled: (Instant, Instant),
    /// Android: whether system bar icons are set for the dark theme.
    #[cfg(target_os = "android")]
    pub(super) bars_dark: Option<bool>,
    /// Got input that may change app state: redraw the other windows too.
    pub(super) touched: bool,
}

impl View {
    /// The system window is created later.
    pub(super) fn new(key: Window, options: Options, style: Style, shared: &Shared) -> View {
        let (light, dark, appearance, locale) = style;
        let mut ctx = Context::new(light);
        ctx.set_themes(light, dark);
        ctx.set_appearance(appearance);
        ctx.set_locale(locale);
        let wake = shared.proxy.clone();
        ctx.set_waker(Waker::new(move || {
            let _ = wake.send_event(Event::Wake);
        }));
        View {
            key,
            options,
            ctx,
            surface: None,
            cursor: CursorIcon::Default,
            dialog_open: None,
            appearance,
            modifiers: ModifiersState::empty(),
            shown: false,
            animating: false,
            wake: None,
            last_frame: Instant::now(),
            ime: None,
            ime_area: None,
            ime_target: None,
            touch: Touch::default(),
            lifted: false,
            minimized: false,
            touched: false,
            #[cfg(target_os = "android")]
            insets_polled: (Instant::now(), Instant::now()),
            #[cfg(target_os = "android")]
            bars_dark: None,
        }
    }

    pub(super) fn window(&self) -> Option<&Arc<WinitWindow>> {
        self.surface.as_ref().map(|s| &s.window)
    }

    pub(super) fn redraw(&self) {
        if let Some(window) = self.window() {
            window.request_redraw();
        }
    }

    /// Re-reads the appearance and updates the title bar.
    pub(super) fn system_appearance_changed(&mut self) {
        let Some(window) = self.window().cloned() else {
            return;
        };
        self.ctx.set_system_dark(platform::system_dark(&window));
        window.set_theme(window_theme(self.appearance));
        window.request_redraw();
    }

    pub(super) fn has_frame_clock(&self) -> bool {
        (self.surface.as_ref()).is_some_and(|s| s.native.has_frame_clock())
    }

    /// Created invisible; shown after the first frame.
    pub(super) fn attributes(&self) -> winit::window::WindowAttributes {
        let options = &self.options;
        let mut attributes = WinitWindow::default_attributes()
            .with_title(options.title.clone())
            .with_resizable(options.resizable)
            .with_visible(false)
            .with_theme(window_theme(self.appearance));
        if let Some((w, h)) = options.min_size {
            attributes = attributes.with_min_inner_size(LogicalSize::new(w, h));
        }
        if options.fullscreen {
            attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let icon = options.icon.as_ref().and_then(|icon| {
            let (w, h) = icon.size();
            winit::window::Icon::from_rgba(icon.rgba().to_vec(), w, h).ok()
        });
        attributes = attributes.with_window_icon(icon);
        // Mobile windows fill the screen.
        if !MOBILE {
            let (w, h) = options.size;
            attributes = attributes.with_inner_size(LogicalSize::new(w, h));
            if let Some((x, y)) = options.position {
                attributes = attributes.with_position(LogicalPosition::new(x, y));
            }
        }
        #[cfg(target_arch = "wasm32")]
        let attributes = platform::web::attach(attributes, options.canvas.as_deref());
        attributes
    }

    /// Paths or an empty list on cancellation are read by `Ui::file_dialog_result`.
    pub(super) fn file_dialog_closed(
        &mut self,
        request: &Arc<Id>,
        paths: Option<Vec<PathBuf>>,
        trace: bool,
    ) {
        let Some(result) = finish_file_dialog(&mut self.dialog_open, request, paths) else {
            return;
        };
        if trace {
            let count = result.1.len();
            eprintln!("cpui: file dialog closed, {count} paths");
        }
        self.ctx.input.file_dialog = Some(result);
        self.touched = true;
        self.redraw();
    }

    /// Draws and presents a frame and syncs the window. `None` without a window.
    pub(super) fn frame<A: App>(&mut self, app: &mut A, shared: &Shared) -> Option<FrameOutput> {
        let trace = shared.trace;
        let startup = trace && !self.shown && self.key == Window::MAIN;
        if self.minimized {
            return None;
        }
        let View { ctx, surface, .. } = self;
        let surface = surface.as_mut()?;
        if startup {
            shared.mark("first frame started");
        }
        #[cfg(target_arch = "wasm32")]
        let started = Instant::now();
        ctx.window_fullscreen = surface.window.fullscreen().is_some();
        let mut output = ctx.draw(&mut surface.renderer, app);
        self.last_frame = Instant::now();
        #[cfg(target_arch = "wasm32")]
        platform::web::frame_drawn(started.elapsed(), output.drawn, output.damaged);
        // Build the accessibility tree only when assistive technology is active.
        if output.drawn {
            surface.access.update_if_active(|| ctx.accessibility());
        }
        // Clear the pointer after a lift and redraw to drop hover.
        let lifted = std::mem::take(&mut self.lifted);
        if lifted {
            ctx.input.pointer = None;
        }
        if trace {
            eprintln!(
                "cpui: frame drawn={} damaged={:.0} repaint={}",
                output.drawn, output.damaged, output.repaint
            );
        }
        let window = Arc::clone(&surface.window);
        if !self.shown {
            if startup {
                shared.mark("first frame drawn");
            }
            window.set_visible(true);
            self.shown = true;
            if startup {
                shared.mark("window shown");
            }
        }
        if output.cursor != self.cursor {
            window.set_cursor(winit_cursor(output.cursor));
            self.cursor = output.cursor;
            if trace {
                eprintln!("cpui: cursor {:?}", output.cursor);
            }
        }
        if let Some(title) = &output.title {
            window.set_title(title);
        }
        if let Some(fullscreen) = output.fullscreen {
            window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None)));
        }
        // One file dialog per window at a time.
        if let Some((id, dialog)) = output.file_dialog.take()
            && self.dialog_open.is_none()
        {
            let request = Arc::new(id);
            self.dialog_open = Some(Arc::clone(&request));
            if trace {
                eprintln!("cpui: file dialog {:?}", dialog.kind);
            }
            let (proxy, key) = (shared.proxy.clone(), self.key);
            let done = move |paths| {
                let _ = proxy.send_event(Event::FileDialog(key, request, paths));
            };
            platform::show_file_dialog(&window, dialog, Box::new(done));
        }
        let appearance = self.ctx.appearance();
        if appearance != self.appearance {
            self.appearance = appearance;
            window.set_theme(window_theme(appearance));
            (self.ctx).set_system_dark(platform::system_dark(&window));
            window.request_redraw();
        }
        self.sync_ime(&output, lifted, trace);
        self.animating = output.repaint || !output.drawn || lifted;
        if let Some(text) = &output.clipboard {
            platform::set_clipboard_text(text);
            if trace {
                eprintln!("cpui: clipboard set, {} chars", text.chars().count());
            }
        }
        self.wake = output.wake;
        #[cfg(target_os = "android")]
        {
            let dark = self.ctx.theme().is_dark();
            if self.bars_dark != Some(dark) {
                platform::android::set_bar_appearance(dark);
                self.bars_dark = Some(dark);
            }
        }
        // Animation frames come from the display link, or the timer in `poll`. Requesting a redraw
        // here would draw continuously.
        let animating = self.animating;
        if let Some(surface) = &mut self.surface {
            surface.native.set_animating(animating);
        }
        Some(output)
    }

    /// Enables the IME for a focused target and places the candidate window.
    pub(super) fn sync_ime(&mut self, output: &FrameOutput, lifted: bool, trace: bool) {
        let Some(window) = self.window().map(Arc::clone) else {
            return;
        };
        let changed = self.ime != Some(output.ime);
        // Focus moved between targets: reset the IME so preedit does not carry over.
        let target = self.ctx.ime.map(|target| target.id);
        let switched = output.ime && !changed && target != self.ime_target;
        self.ime_target = target;
        if switched && !self.ctx.input.preedit.is_empty() {
            self.ctx.input.preedit.clear();
            window.request_redraw();
        }
        // Android: tapping the focused input reopens a keyboard closed by the back key.
        #[cfg(target_os = "android")]
        if lifted && output.ime && !changed {
            platform::android::show_keyboard();
        }
        #[cfg(not(target_os = "android"))]
        let _ = lifted;
        if changed {
            if trace {
                eprintln!("cpui: ime allowed={}", output.ime);
            }
            self.ime = Some(output.ime);
            #[cfg(target_os = "android")]
            {
                self.insets_polled.0 = Instant::now();
            }
            self.ime_area = None;
        }
        if !output.ime {
            self.ctx.input.preedit.clear();
        }
        if platform::sync_text_field(&window, output.ime, output.ime_area, switched) {
            return;
        }
        if changed || switched {
            if trace && switched {
                eprintln!("cpui: ime reset");
            }
            if switched {
                window.set_ime_allowed(false);
                self.ime_area = None;
            }
            window.set_ime_allowed(output.ime);
        }
        if let Some(area) = output.ime_area {
            let sent = Some((area, window.scale_factor()));
            if self.ime_area != sent {
                window.set_ime_cursor_area(
                    LogicalPosition::new(area.x, area.y),
                    LogicalSize::new(area.w, area.h),
                );
                self.ime_area = sent;
            }
        }
    }

    /// Applies the mobile safe area and returns whether it changed. iOS uses winit's inner area;
    /// Android the area covered by system bars, cutouts and the keyboard.
    pub(super) fn sync_insets(&mut self) -> bool {
        let Some(window) = self.window().filter(|_| MOBILE) else {
            return false;
        };
        let scale = window.scale_factor();
        let px = |v: i64| (v.max(0) as f64 / scale) as f32;
        #[cfg(target_os = "android")]
        let sides = platform::android::insets().map(|s| s.map(i64::from));
        #[cfg(not(target_os = "android"))]
        let sides = (window.inner_position().ok()).zip(window.outer_position().ok()).map(
            |(inner, outer)| {
                let (size, full) = (window.inner_size(), window.outer_size());
                let (left, top) = (i64::from(inner.x - outer.x), i64::from(inner.y - outer.y));
                let right = i64::from(full.width) - i64::from(size.width) - left;
                let bottom = i64::from(full.height) - i64::from(size.height) - top;
                [left, top, right, bottom]
            },
        );
        let Some([left, top, right, bottom]) = sides else {
            return false;
        };
        let insets = crate::style::Edges {
            left: px(left),
            right: px(right),
            top: px(top),
            bottom: px(bottom),
        };
        let changed = self.ctx.insets != insets;
        self.ctx.set_insets(insets);
        changed
    }

    pub(super) fn access_event(&mut self, event: accesskit_winit::WindowEvent, trace: bool) {
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                if trace {
                    eprintln!("cpui: access tree requested");
                }
                self.redraw();
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                let (action, node) = (request.action, request.target_node);
                let supported = self.ctx.accessibility_action(request);
                if trace {
                    eprintln!("cpui: access {action:?} on {node:?}, supported={supported}");
                }
                if supported {
                    self.touched = true;
                    self.redraw();
                }
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                if trace {
                    eprintln!("cpui: access deactivated");
                }
            }
        }
    }

    pub(super) fn input(&mut self, event: WindowEvent, trace: bool) {
        let scale = self.window().map_or(1.0, |w| w.scale_factor());
        match event {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                // Keep the layout while minimized.
                let size = self.window().map(|window| window.inner_size());
                self.minimized = size.is_some_and(|size| size.width == 0 || size.height == 0);
                if self.minimized {
                    return;
                }
                if let Some(surface) = &mut self.surface {
                    surface.renderer.resize();
                }
                // Android configuration changes, including dark mode, arrive as scale changes.
                if let Some(window) = self.window() {
                    let dark = platform::system_dark(window);
                    self.ctx.set_system_dark(dark);
                }
                self.sync_insets();
                self.redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(scale);
                self.ctx.input.pointer = Some((p.x, p.y));
                // Pointer motion redraws only on hover change or drag.
                if self.ctx.hover_changed() || self.ctx.input.down {
                    self.redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.ctx.input.pointer = None;
                if self.ctx.hover_changed() {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let input = &mut self.ctx.input;
                input.touch = false;
                match state {
                    ElementState::Pressed => (input.pressed, input.down) = (true, true),
                    ElementState::Released => (input.released, input.down) = (true, false),
                }
                self.touched = true;
                self.redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                (self.ctx.input.secondary, self.ctx.input.touch) = (true, false);
                if trace {
                    eprintln!("cpui: secondary press at {:?}", self.ctx.input.pointer);
                }
                self.touched = true;
                self.redraw();
            }
            WindowEvent::Touch(touch) => {
                let p = touch.location.to_logical::<f32>(scale);
                let (id, at) = (touch.id, (p.x, p.y));
                self.ctx.input.touch = true;
                match touch.phase {
                    TouchPhase::Started => self.touch.start(id, at, Instant::now(), &mut self.ctx),
                    TouchPhase::Moved => self.touch.moved(id, at, &mut self.ctx.input),
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        let cancelled = touch.phase == TouchPhase::Cancelled;
                        self.lifted |= self.touch.end(id, at, cancelled, &mut self.ctx.input);
                    }
                }
                self.touched = true;
                self.redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (-x * LINE_SCROLL, -y * LINE_SCROLL),
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(scale);
                        (-p.x, -p.y)
                    }
                };
                // Shift turns wheel scrolling horizontal.
                let (x, y) = if self.modifiers.shift_key() && x == 0.0 {
                    (y, 0.0)
                } else {
                    (x, y)
                };
                self.ctx.input.scroll_x += x;
                self.ctx.input.scroll += y;
                self.redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.ctx.input.shift = self.modifiers.shift_key();
                self.ctx.input.command = if platform::apple_keys() {
                    self.modifiers.super_key()
                } else {
                    self.modifiers.control_key()
                };
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let event = platform::key_event(event);
                // On gaining focus winit reports keys still held as presses (Windows, X11), before
                // their modifiers: the Enter that closed a file dialog would act again, and the W
                // of the Ctrl + W that closed another window would be typed.
                if event.state == ElementState::Pressed && !is_synthetic {
                    self.key(&event);
                    self.touched = true;
                    self.redraw();
                }
            }
            WindowEvent::Ime(ime) => {
                match ime {
                    Ime::Preedit(text, cursor) => {
                        (self.ctx.input.preedit, self.ctx.input.preedit_cursor) = (text, cursor);
                    }
                    Ime::Commit(text) => {
                        self.ctx.input.preedit.clear();
                        self.ctx.input.text.push_str(&text);
                        self.touched = true;
                    }
                    Ime::Disabled => self.ctx.input.preedit.clear(),
                    // The IME starts, for a composition or on focus: place the candidates again,
                    // as another window may have moved them.
                    Ime::Enabled => self.ime_area = None,
                }
                self.redraw();
            }
            WindowEvent::Focused(focused) => {
                // winit 0.30 on macOS may send `Focused(true)` before the queued creation-time
                // `Focused(false)` and no `true` after it: ask the window instead.
                #[cfg(target_os = "macos")]
                let focused = self.window().map_or(focused, |window| window.has_focus());
                // Activated while a file dialog is open (taskbar, Alt+Tab): raise the dialog.
                #[cfg(windows)]
                if focused && let Some(window) = self.window() {
                    platform::raise_file_dialog(window);
                }
                if let Some(surface) = &mut self.surface {
                    surface.renderer.set_foreground(focused);
                }
                // On Windows all windows of a thread share one input context: place the
                // candidates again, as another window may have moved them.
                if focused && self.ime_area.take().is_some() {
                    self.redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                if let Some(surface) = &mut self.surface {
                    surface.renderer.set_occluded(occluded);
                }
                if !occluded {
                    self.redraw();
                }
            }
            WindowEvent::HoveredFile(_) => {
                self.ctx.input.file_hover = true;
                self.redraw();
            }
            WindowEvent::HoveredFileCancelled => {
                self.ctx.input.file_hover = false;
                self.redraw();
            }
            WindowEvent::DroppedFile(path) => {
                self.ctx.input.file_hover = false;
                self.ctx.input.dropped.push(path);
                self.touched = true;
                self.redraw();
            }
            WindowEvent::ThemeChanged(theme) => {
                self.ctx.set_system_dark(theme == WinitTheme::Dark);
                self.redraw();
            }
            _ => {}
        }
    }

    pub(super) fn key(&mut self, event: &winit::event::KeyEvent) {
        let modifiers = self.modifiers;
        let input = &mut self.ctx.input;
        let code = match &event.logical_key {
            WinitKey::Named(named) => named_key(*named).map(KeyCode::Named),
            WinitKey::Character(_) => platform::shortcut_key(event).map(|c| {
                let command = modifiers.control_key() || modifiers.super_key();
                KeyCode::Char(platform::shortcut_char(c, event.physical_key, command))
            }),
            _ => None,
        };
        let mut editing = None;
        if let Some(key) = code {
            let shortcut = Shortcut {
                mods: platform::mods(modifiers),
                key,
            };
            input.shortcuts.push(shortcut);
            editing = shortcut.editing();
            if shortcut.mods.command() && key == KeyCode::Char('v') {
                if let Some(text) = platform::clipboard_text() {
                    input.text.push_str(&text);
                }
                return;
            }
        }
        if let Some(key) = editing {
            input.keys.push(key);
            if key == Key::Space {
                input.text.push(' ');
            }
        } else if code.is_none_or(|code| matches!(code, KeyCode::Char(_)))
            && !(modifiers.control_key() || modifiers.super_key())
            && let Some(text) = &event.text
            && !text.chars().any(char::is_control)
        {
            // IME composed text arrives through `Ime::Commit`.
            input.text.push_str(text);
        }
    }

    /// Runs due timed work and returns the next wake time.
    pub(super) fn poll(&mut self, now: Instant) -> Option<Instant> {
        let mut wake: Option<Instant> = None;
        let mut at = |time: Instant| wake = Some(wake.map_or(time, |w: Instant| w.min(time)));
        // Release idle presentation buffers without waiting for a frame.
        if let Some(surface) = &mut self.surface
            && let Some(time) = surface.renderer.purgeable_at()
        {
            if now >= time {
                surface.renderer.make_idle_purgeable();
            } else {
                at(time);
            }
        }
        // The Android IME delivers text from the UI thread.
        #[cfg(target_os = "android")]
        if platform::android::text_pending() {
            self.redraw();
        }
        // Long press.
        let (held, check) = self.touch.poll(now, &mut self.ctx.input);
        if held {
            self.redraw();
        }
        if let Some(time) = check {
            at(time);
        }
        // Android does not report keyboard show or hide: poll the insets while an input is focused
        // and briefly after.
        #[cfg(target_os = "android")]
        {
            let (changed, polled) = self.insets_polled;
            if self.ime == Some(true) || now < changed + INSETS_SETTLE {
                let next = polled + INSETS_POLL;
                if now >= next {
                    self.insets_polled.1 = now;
                    if self.sync_insets() {
                        self.redraw();
                    }
                    at(now + INSETS_POLL);
                } else {
                    at(next);
                }
            }
        }
        if let Some(time) = self.wake {
            if now >= time {
                self.wake = None;
                self.redraw();
            } else {
                at(time);
            }
        }
        // A browser draws a requested redraw with its next frame, in step with the display; a
        // timer there would only add its wait to the frame's.
        #[cfg(target_arch = "wasm32")]
        if self.animating {
            self.redraw();
            return wake;
        }
        // Without a display link, animate on a timer at the refresh rate. Not while minimized:
        // frames are skipped then, so the timer would only ask for frames that draw nothing.
        if self.animating && !self.minimized && !self.has_frame_clock() {
            let rate = (self.window())
                .and_then(|w| w.current_monitor())
                .and_then(|m| m.refresh_rate_millihertz());
            let next = self.last_frame + frame_interval(rate);
            if now >= next {
                self.redraw();
            } else {
                at(next);
            }
        }
        wake
    }
}

/// A late answer can arrive after another window took the same name and opened the same dialog.
fn finish_file_dialog(
    pending: &mut Option<Arc<Id>>,
    request: &Arc<Id>,
    paths: Option<Vec<PathBuf>>,
) -> Option<(Id, Vec<PathBuf>)> {
    pending
        .take_if(|current| Arc::ptr_eq(current, request))
        .map(|id| (*id, paths.unwrap_or_default()))
}

/// Time between frames at a refresh rate in millihertz. Windows reports 0 or 1 Hz for the
/// hardware default and Wayland 0 for an unknown rate: use 60 Hz below 20 Hz.
fn frame_interval(millihertz: Option<u32>) -> Duration {
    let rate = millihertz.filter(|&mhz| mhz >= 20_000).unwrap_or(60_000);
    Duration::from_micros(1_000_000_000 / u64::from(rate))
}

fn named_key(key: NamedKey) -> Option<Key> {
    Some(match key {
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::Enter => Key::Enter,
        NamedKey::Tab => Key::Tab,
        NamedKey::Space => Key::Space,
        NamedKey::Escape => Key::Escape,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::F1 => Key::F1,
        NamedKey::F2 => Key::F2,
        NamedKey::F3 => Key::F3,
        NamedKey::F4 => Key::F4,
        NamedKey::F5 => Key::F5,
        NamedKey::F6 => Key::F6,
        NamedKey::F7 => Key::F7,
        NamedKey::F8 => Key::F8,
        NamedKey::F9 => Key::F9,
        NamedKey::F10 => Key::F10,
        NamedKey::F11 => Key::F11,
        NamedKey::F12 => Key::F12,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_dialog_cannot_consume_a_new_request_with_the_same_id() {
        let id = Id::ROOT.with("open");
        let old = Arc::new(id);
        let current = Arc::new(id);
        let mut pending = Some(Arc::clone(&current));
        assert_eq!(finish_file_dialog(&mut pending, &old, None), None);
        let selected = vec![PathBuf::from("notebook.md")];
        assert_eq!(
            finish_file_dialog(&mut pending, &current, Some(selected.clone())),
            Some((id, selected))
        );
        assert_eq!(finish_file_dialog(&mut pending, &current, None), None);
    }

    #[test]
    fn cancellation_completes_the_dialog_with_no_paths() {
        let id = Id::ROOT.with("save");
        let current = Arc::new(id);
        let mut pending = Some(Arc::clone(&current));
        assert_eq!(
            finish_file_dialog(&mut pending, &current, None),
            Some((id, vec![]))
        );
        assert!(pending.is_none());
    }

    #[test]
    fn frame_interval_falls_back_for_unknown_rates() {
        let sixty = Duration::from_micros(16_666);
        for rate in [None, Some(0), Some(1), Some(1_000)] {
            assert_eq!(frame_interval(rate), sixty);
        }
        assert_eq!(frame_interval(Some(120_000)), Duration::from_micros(8_333));
    }
}
