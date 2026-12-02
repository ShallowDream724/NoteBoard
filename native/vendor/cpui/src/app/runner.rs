//! Windows and the event loop: turns system events into [`Input`](crate::Input) and draws on
//! demand. Each window has its own interface state; the app and glyph cache are shared.

use std::path::PathBuf;
use std::sync::Arc;

use cpui_render::{FontSet, Renderer};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::WindowId;

use super::view::{Shared, Style, Surface, View};
use super::{App, Error, Options};
use crate::action::Keymap;
use crate::id::Id;
use crate::input::CursorIcon;
use crate::platform::{self, Instant, MOBILE, Native};
use crate::window::Window;

#[derive(Debug)]
pub(super) enum Event {
    Access(accesskit_winit::Event),
    Wake,
    /// The system appearance changed (from the desktop portal on Linux and other Unix desktops).
    Appearance,
    /// A file dialog closed: window, the request that opened it, and the selected paths.
    FileDialog(Window, Arc<Id>, Option<Vec<PathBuf>>),
    /// The user quit the application (macOS).
    Quit,
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Event {
        Event::Access(event)
    }
}

pub(super) struct Runner<A: App> {
    app: A,
    /// The main window stays first until closed.
    views: Vec<View>,
    shared: Shared,
    /// The main window's fonts. Later renderers share the first one's.
    fonts: FontSet,
    /// Shared by all windows; a change in one is synced to the others.
    style: Style,
    /// Synced like `style`.
    keymap: Arc<Keymap>,
    /// Unread in a browser, where `run` returns before the loop starts.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) error: Option<Error>,
}

impl<A: App> Runner<A> {
    /// Windows and renderers are created once the event loop runs.
    pub(super) fn new(mut options: Options, app: A, proxy: EventLoopProxy<Event>) -> Self {
        let shared = Shared {
            proxy,
            trace: std::env::var_os("CPUI_TRACE").is_some(),
            started: Instant::now(),
        };
        let style = (
            options.themes.0,
            options.themes.1,
            options.appearance,
            options.locale,
        );
        let fonts = std::mem::take(&mut options.fonts);
        let keymap = Arc::new(std::mem::take(&mut options.keymap));
        let mut main = View::new(Window::MAIN, options, style, &shared);
        main.ctx.share_keymap(Arc::clone(&keymap));
        Runner {
            app,
            views: vec![main],
            shared,
            fonts,
            style,
            keymap,
            error: None,
        }
    }

    fn find(&self, id: WindowId) -> Option<usize> {
        (self.views.iter()).position(|v| v.window().is_some_and(|w| w.id() == id))
    }

    fn redraw_all(&self) {
        self.views.iter().for_each(View::redraw);
    }

    fn sync_windows(&mut self) {
        let open: Vec<Window> = self.views.iter().map(|v| v.key).collect();
        for view in &mut self.views {
            view.ctx.set_windows(view.key, &open);
        }
    }

    /// Creates the window and renderer of a view and draws the first frame.
    fn create(&mut self, event_loop: &ActiveEventLoop, index: usize) -> Result<(), Error> {
        let main = self.views[index].key == Window::MAIN;
        let attributes = self.views[index].attributes();
        let window = event_loop.create_window(attributes);
        let window = Arc::new(window.map_err(|e| Error(e.to_string()))?);
        if main {
            self.shared.mark("window created");
        }
        let view = &mut self.views[index];
        view.ctx.set_system_dark(platform::system_dark(&window));
        let background = view.ctx.theme().background;
        let shared = (self.views.iter()).find_map(|v| v.surface.as_ref().map(|s| &s.renderer));
        let renderer = match shared {
            Some(other) => Renderer::with_font_system(
                Arc::clone(&window),
                background,
                other.font_system().clone(),
            ),
            None => Renderer::new(Arc::clone(&window), background, &self.fonts),
        };
        let renderer = renderer.map_err(|e| Error(e.to_string()))?;
        if main {
            self.shared.mark("renderer created");
        }
        let native = Native::attach(&window);
        // Must attach before the window is first shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.shared.proxy.clone(),
        );
        if main {
            self.shared.mark("accessibility attached");
        }
        let view = &mut self.views[index];
        view.surface = Some(Surface {
            window,
            renderer,
            native,
            access,
        });
        view.sync_insets();
        if platform::DRAW_ON_CREATE {
            self.frame(event_loop, index);
        } else {
            self.views[index].redraw();
        }
        Ok(())
    }

    /// Draws a frame, then handles its requests that affect other windows or the app.
    fn frame(&mut self, event_loop: &ActiveEventLoop, index: usize) {
        let view = &mut self.views[index];
        if view.ctx.pending_fonts.as_ref() == Some(&self.fonts) {
            view.ctx.pending_fonts = None;
        }
        let Some(mut output) = view.frame(&mut self.app, &self.shared) else {
            return;
        };
        let style = (
            view.ctx.themes().0,
            view.ctx.themes().1,
            view.ctx.appearance(),
            view.ctx.locale(),
        );
        let touched = std::mem::take(&mut view.touched);
        let keymap = Arc::clone(view.ctx.shared_keymap());
        if !Arc::ptr_eq(&keymap, &self.keymap) {
            self.keymap = keymap;
            for other in &mut self.views {
                other.ctx.share_keymap(Arc::clone(&self.keymap));
            }
            self.redraw_all();
        }
        if style != self.style {
            self.style = style;
            for other in &mut self.views {
                other.ctx.set_themes(style.0, style.1);
                other.ctx.set_appearance(style.2);
                other.ctx.set_locale(style.3);
            }
            self.redraw_all();
        }
        if let Some(fonts) = output.applied_fonts.take() {
            self.fonts = fonts;
            self.redraw_all();
        }
        // Input may have changed app state that other windows show.
        if touched {
            for (i, other) in self.views.iter().enumerate() {
                if i != index {
                    other.redraw();
                }
            }
        }
        if output.quit {
            event_loop.exit();
            return;
        }
        let key = self.views[index].key;
        for (window, options) in output.open_windows {
            self.open(event_loop, window, options);
        }
        if output.close_window
            && let Some(index) = self.views.iter().position(|v| v.key == key)
        {
            self.close(event_loop, index);
        }
    }

    /// Opens a window, or raises it if already open.
    fn open(&mut self, event_loop: &ActiveEventLoop, key: Window, options: Options) {
        if let Some(view) = self.views.iter().find(|v| v.key == key) {
            if let Some(window) = view.window() {
                window.focus_window();
            }
            return;
        }
        if MOBILE {
            return;
        }
        if self.shared.trace {
            eprintln!("cpui: window opened, {} open", self.views.len() + 1);
        }
        let mut view = View::new(key, options, self.style, &self.shared);
        view.ctx.share_keymap(Arc::clone(&self.keymap));
        self.views.push(view);
        self.sync_windows();
        let index = self.views.len() - 1;
        if let Err(error) = self.create(event_loop, index) {
            eprintln!("cpui: cannot open the window: {}", error.0);
            self.views.remove(index);
            self.sync_windows();
        }
        self.redraw_all();
    }

    /// Asks each window in turn, as closing it would, and exits if all agree. One that refuses keeps
    /// the application, and the windows asked before it, open.
    fn quit_requested(&mut self, event_loop: &ActiveEventLoop) {
        for view in &self.views {
            if !self.app.close_requested(view.key) {
                view.redraw();
                return;
            }
        }
        event_loop.exit();
    }

    /// Closes a window and exits if none is left.
    fn close(&mut self, event_loop: &ActiveEventLoop, index: usize) {
        self.views.remove(index);
        if self.shared.trace {
            eprintln!("cpui: window closed, {} open", self.views.len());
        }
        if self.views.is_empty() {
            event_loop.exit();
            return;
        }
        self.sync_windows();
        self.redraw_all();
    }
}

impl<A: App> ApplicationHandler<Event> for Runner<A> {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let trace = self.shared.trace;
        match event {
            Event::Wake => self.redraw_all(),
            Event::Appearance => {
                self.views.iter_mut().for_each(View::system_appearance_changed);
            }
            Event::FileDialog(key, request, paths) => {
                if let Some(view) = self.views.iter_mut().find(|v| v.key == key) {
                    view.file_dialog_closed(&request, paths, trace);
                }
            }
            Event::Access(event) => {
                if let Some(index) = self.find(event.window_id) {
                    self.views[index].access_event(event.window_event, trace);
                }
            }
            Event::Quit => self.quit_requested(event_loop),
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        if !platform::SURFACE_LOST_ON_SUSPEND {
            return;
        }
        // The surface is going away: drop windows and renderers, keep interface state.
        for view in &mut self.views {
            view.surface = None;
            (view.shown, view.ime, view.ime_area, view.ime_target) = (false, None, None, None);
            view.cursor = CursorIcon::Default;
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.shared.mark("event loop running");
        // Read the appearance before creating windows, for the right first theme.
        let proxy = self.shared.proxy.clone();
        platform::watch_appearance(move || {
            let _ = proxy.send_event(Event::Appearance);
        });
        let proxy = self.shared.proxy.clone();
        platform::ask_before_quit(move || {
            let _ = proxy.send_event(Event::Quit);
        });
        for index in 0..self.views.len() {
            if self.views[index].surface.is_some() {
                continue;
            }
            if let Err(error) = self.create(event_loop, index) {
                // `run` has already returned in a browser.
                #[cfg(target_arch = "wasm32")]
                platform::web::error(&error.0);
                self.error = Some(error);
                event_loop.exit();
                return;
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(index) = self.find(id) else {
            return;
        };
        let trace = self.shared.trace;
        let view = &mut self.views[index];
        if let Some(surface) = &mut view.surface {
            surface.access.process_event(&surface.window, &event);
        }
        if trace && !matches!(event, WindowEvent::RedrawRequested) {
            match &event {
                WindowEvent::Touch(t) => {
                    eprintln!("cpui: event Touch {:?} {:?}", t.phase, t.location)
                }
                WindowEvent::Focused(focused) => eprintln!("cpui: event Focused {focused}"),
                WindowEvent::Occluded(occluded) => eprintln!("cpui: event Occluded {occluded}"),
                _ => {
                    let name = format!("{event:?}");
                    eprintln!(
                        "cpui: event {}",
                        name.split([' ', '(', '{']).next().unwrap_or("")
                    );
                }
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(view.key) {
                    self.close(event_loop, index);
                } else {
                    view.redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                platform::take_text(&mut view.ctx.input, trace);
                self.frame(event_loop, index);
            }
            event => view.input(event, trace),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let wake = (self.views.iter_mut()).filter_map(|view| view.poll(now)).min();
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
