//! Owns the CPUI windows and delivers file activations to their owning editor.
use super::{Desktop, Tab, TabContent, TabId};
use crate::{format::FileKind, instance::Inbox, tree::Tree};
use cpui::{App, Options, Ui, Waker, Window};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicI32, Ordering},
    },
    time::{Duration, Instant},
};

mod update_close;
use update_close::{UpdateReview, WindowUpdate};

#[derive(Clone, Copy)]
enum Open {
    Empty,
    Transfer(TabId),
}

#[derive(Default)]
struct Route {
    paths: HashMap<PathBuf, TabId>,
    launches: VecDeque<Vec<PathBuf>>,
    activate: Option<TabId>,
    raise: Option<Window>,
    open: Option<Open>,
    waker: Option<Waker>,
    closed: bool,
    opened: bool,
    update: WindowUpdate,
    #[cfg(windows)]
    native: Option<isize>,
}

struct Registry {
    routes: HashMap<Window, Route>,
    next_tab: TabId,
    inbox: Option<Inbox>,
    dispatch: Window,
    update_requested: Option<Window>,
}

#[derive(Clone)]
pub(super) struct Connection {
    id: Window,
    registry: Rc<RefCell<Registry>>,
}

impl Connection {
    pub(super) fn next_tab(&self) -> TabId {
        let mut registry = self.registry.borrow_mut();
        let id = registry.next_tab;
        registry.next_tab += 1;
        id
    }

    pub(super) fn raise_owner(&self, path: &Path) -> bool {
        let mut registry = self.registry.borrow_mut();
        let Some((id, route)) = registry
            .routes
            .iter_mut()
            .find(|(id, route)| **id != self.id && !route.closed && route.paths.contains_key(path))
        else {
            return false;
        };
        let id = *id;
        route.activate = route.paths.get(path).copied();
        #[cfg(windows)]
        let hwnd = route.native;
        if let Some(waker) = &route.waker {
            waker.wake();
        }
        registry
            .routes
            .get_mut(&self.id)
            .expect("registered window")
            .raise = Some(id);
        drop(registry);
        #[cfg(windows)]
        if let Some(hwnd) = hwnd {
            crate::instance::raise_window(hwnd);
        }
        true
    }

    pub(super) fn owned_elsewhere(&self, path: &Path, children: bool) -> bool {
        self.registry.borrow().routes.iter().any(|(id, route)| {
            *id != self.id
                && !route.closed
                && route
                    .paths
                    .keys()
                    .any(|owned| owned == path || children && owned.starts_with(path))
        })
    }

    pub(super) fn last_window(&self) -> bool {
        self.registry
            .borrow()
            .routes
            .values()
            .filter(|route| route.opened && !route.closed)
            .count()
            == 1
    }

    pub(super) fn can_close(&self) -> bool {
        let registry = self.registry.borrow();
        let route = &registry.routes[&self.id];
        if !route.launches.is_empty() || route.activate.is_some() {
            return false;
        }
        drop(registry);
        !self.last_window()
            || self
                .registry
                .borrow()
                .inbox
                .as_ref()
                .is_none_or(Inbox::close_when_idle)
    }

    fn closed(&self) {
        self.registry
            .borrow_mut()
            .routes
            .get_mut(&self.id)
            .expect("registered window")
            .closed = true;
    }

    fn request(&self, open: Open) {
        self.registry
            .borrow_mut()
            .routes
            .get_mut(&self.id)
            .expect("registered window")
            .open = Some(open);
    }
}

struct Opening {
    title: String,
    transfer: Option<(Window, TabId)>,
    from: Window,
    deadline: Instant,
}

pub(crate) struct Windows {
    desktop: HashMap<Window, (String, Desktop)>,
    opening: HashMap<Window, Opening>,
    registry: Rc<RefCell<Registry>>,
    serial: u64,
    options: Options,
    exit_signal: Arc<AtomicI32>,
    settings: noteboard_settings::Settings,
    recent: VecDeque<PathBuf>,
    update_review: Option<UpdateReview>,
}

impl Windows {
    pub(crate) fn new(mut desktop: Desktop, options: Options, inbox: Option<Inbox>) -> Self {
        let registry = Rc::new(RefCell::new(Registry {
            routes: HashMap::from([(
                Window::MAIN,
                Route {
                    opened: true,
                    ..Route::default()
                },
            )]),
            next_tab: desktop.next_id,
            inbox,
            dispatch: Window::MAIN,
            update_requested: None,
        }));
        desktop.window = Some(Connection {
            id: Window::MAIN,
            registry: Rc::clone(&registry),
        });
        let exit_signal = desktop.preferences.exit_signal();
        let settings = desktop.preferences.values().clone();
        let recent = std::mem::take(&mut desktop.navigation.recent);
        let mut app = Self {
            desktop: HashMap::from([(Window::MAIN, (options.title.clone(), desktop))]),
            opening: HashMap::new(),
            registry,
            serial: 1,
            options,
            exit_signal,
            settings,
            recent,
            update_review: None,
        };
        app.publish_paths(Window::MAIN);
        app
    }

    fn publish_paths(&mut self, id: Window) {
        let desktop = &self.desktop[&id].1;
        let mut registry = self.registry.borrow_mut();
        let route = registry.routes.get_mut(&id).expect("registered window");
        route.paths.clear();
        route.paths.extend(
            desktop
                .tabs
                .iter()
                .filter_map(|tab| tab.path.as_ref().map(|path| (path.clone(), tab.id))),
        );
        route.paths.extend(
            desktop
                .save_targets
                .iter()
                .map(|(tab, path)| (path.clone(), *tab)),
        );
    }

    fn begin_open(&mut self, from: Window, request: Open, ui: &mut Ui<'_>) {
        self.serial += 1;
        let id = Window::named(("noteboard-document-window", self.serial));
        let title = format!("{} · {}", self.options.title, self.serial);
        let transfer = match request {
            Open::Empty => None,
            Open::Transfer(id) => Some((from, id)),
        };
        let timeout = Duration::from_secs(1);
        self.opening.insert(
            id,
            Opening {
                title: title.clone(),
                transfer,
                from,
                deadline: Instant::now() + timeout,
            },
        );
        self.registry
            .borrow_mut()
            .routes
            .insert(id, Route::default());
        let mut options = self.options.clone();
        options.title = title;
        ui.open_window(id, options);
        let waker = ui.waker();
        std::thread::spawn(move || {
            std::thread::sleep(timeout);
            waker.wake();
        });
    }

    fn finish_open(&mut self, id: Window, opening: Opening, ui: &mut Ui<'_>) {
        let base = self
            .desktop
            .get(&opening.from)
            .or_else(|| self.desktop.values().next())
            .map(|(_, desktop)| desktop);
        let mut desktop = Desktop::new(Vec::new(), false);
        desktop.startup_paths = None;
        if let Some(base) = base {
            desktop.persist_session = base.persist_session;
            desktop.preferences.share_updates_with(&base.preferences);
            desktop.theme = base.theme;
            desktop.navigation = crate::navigation::Navigator::new(base.persist_session);
            desktop.home = super::home::Home::new(base.persist_session);
            desktop.recovery = base.recovery.secondary().unwrap_or_else(|error| {
                desktop.report(format!("无法打开恢复暂存：{error}"), true);
                Default::default()
            });
        }
        desktop.window = Some(Connection {
            id,
            registry: Rc::clone(&self.registry),
        });
        if let Some((from, tab)) = opening.transfer
            && let Some((_, source)) = self.desktop.get_mut(&from)
        {
            if source.can_separate(tab)
                && (!source.recovery.available() || desktop.recovery.available())
            {
                let tab = source.take_separated(tab, &mut desktop);
                desktop.tree = Tree::new(source.tree.root.clone(), source.tree.paths());
                desktop.refresh_tree(ui);
                let tab_id = tab.id;
                desktop.tabs.push(tab);
                desktop.activate(tab_id, ui);
            } else {
                source.report("文档仍在处理，标签保留在原窗口。", false);
            }
            self.publish_paths(from);
            if let Some(waker) = &self.registry.borrow().routes[&from].waker {
                waker.wake();
            }
        }
        self.desktop.insert(id, (opening.title, desktop));
        self.registry
            .borrow_mut()
            .routes
            .get_mut(&id)
            .expect("registered window")
            .opened = true;
        self.publish_paths(id);
    }

    fn check_opening(&mut self, ui: &Ui<'_>) {
        let mut registry = self.registry.borrow_mut();
        self.opening.retain(|id, opening| {
            if ui.is_window_open(*id) {
                registry
                    .routes
                    .get_mut(id)
                    .expect("registered window")
                    .opened = true;
            } else if Instant::now() >= opening.deadline {
                registry.routes.remove(id);
                if let Some((_, desktop)) = self.desktop.get_mut(&opening.from) {
                    desktop.report("无法打开新窗口，原标签已保留。", true);
                }
                return false;
            }
            true
        });
    }

    fn dispatch(&mut self, id: Window, ui: &mut Ui<'_>) {
        let reviewing_update = self.update_review.is_some();
        let desktop = &mut self.desktop.get_mut(&id).expect("registered window").1;
        {
            let mut registry = self.registry.borrow_mut();
            let route = registry.routes.get_mut(&id).expect("registered window");
            route.waker = Some(ui.waker());
            #[cfg(windows)]
            {
                route.native = crate::platform::window_handle();
            }
        }
        let ready = desktop.startup_paths.is_none()
            && !desktop.files.busy
            && !desktop.quitting
            && desktop.pending_close.is_none()
            && desktop.save_dialog.is_none();
        let (activate, mut launches) = {
            let mut registry = self.registry.borrow_mut();
            if let Some(inbox) = registry.inbox.clone() {
                #[cfg(windows)]
                let focused = crate::platform::is_foreground_window();
                #[cfg(not(windows))]
                let focused = true;
                if focused
                    || registry
                        .routes
                        .get(&registry.dispatch)
                        .is_none_or(|route| route.closed)
                {
                    registry.dispatch = id;
                }
                if registry.dispatch == id {
                    #[cfg(windows)]
                    inbox.remember_window();
                    let incoming = inbox.take(ui.waker(), ready || reviewing_update);
                    if reviewing_update && !incoming.is_empty() {
                        desktop.preferences.cancel_update_close();
                    }
                    registry
                        .routes
                        .get_mut(&id)
                        .expect("registered window")
                        .launches
                        .extend(incoming);
                }
            }
            let route = registry.routes.get_mut(&id).expect("registered window");
            if ready && !reviewing_update {
                (route.activate.take(), std::mem::take(&mut route.launches))
            } else {
                (None, VecDeque::new())
            }
        };
        if let Some(tab) = activate.filter(|tab| desktop.tab(*tab).is_some()) {
            desktop.activate(tab, ui);
        }
        while let Some(paths) = launches.pop_front() {
            desktop.open_paths(paths, ui);
        }
        self.publish_paths(id);
    }
}

impl App for Windows {
    #[cfg(windows)]
    fn sync_native_overlays(
        &mut self,
        window: Window,
        scale: f32,
        panels: &mut dyn Iterator<Item = (cpui::Rect, f32)>,
    ) {
        if let Some((_, desktop)) = self.desktop.get_mut(&window) {
            desktop.sync_native_overlays(window, scale, panels);
        }
    }

    #[cfg(windows)]
    fn cursor_image(&self, icon: cpui::CursorIcon, side: u16) -> Option<(Vec<u8>, u16, u16)> {
        crate::cursors::image(icon, side)
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        let id = ui.window();
        if let Some(opening) = self.opening.remove(&id) {
            self.finish_open(id, opening, ui);
        }
        self.check_opening(ui);
        let Some((title, _)) = self.desktop.get(&id) else {
            return;
        };
        let title = title.clone();
        crate::platform::with_window(&title, || {
            if self.registry.borrow().routes[&id].closed {
                ui.close_window();
                return;
            }
            let desktop = &mut self.desktop.get_mut(&id).expect("registered window").1;
            if desktop.preferences.values().revision < self.settings.revision {
                desktop
                    .preferences
                    .accept_window_settings(self.settings.clone(), ui);
            }
            std::mem::swap(&mut desktop.navigation.recent, &mut self.recent);
            self.dispatch(id, ui);
            self.update_review_frame(id, ui);
            if self.registry.borrow().routes[&id].closed {
                ui.close_window();
                return;
            }
            let desktop = &mut self.desktop.get_mut(&id).expect("registered window").1;
            desktop.ui(ui);
            std::mem::swap(&mut desktop.navigation.recent, &mut self.recent);
            if desktop.preferences.values().revision > self.settings.revision {
                self.settings = desktop.preferences.values().clone();
                for (peer, route) in &self.registry.borrow().routes {
                    if *peer != id
                        && let Some(waker) = &route.waker
                    {
                        waker.wake();
                    }
                }
            }
            self.publish_paths(id);
            let (request, raise, closed) = {
                let mut registry = self.registry.borrow_mut();
                let route = registry.routes.get_mut(&id).expect("registered window");
                (route.open.take(), route.raise.take(), route.closed)
            };
            if let Some(target) = raise.filter(|target| ui.is_window_open(*target)) {
                ui.open_window(target, self.options.clone());
            }
            if let Some(request) = request.filter(|_| !closed) {
                self.begin_open(id, request, ui);
            }
            if closed {
                let signal = self.desktop[&id]
                    .1
                    .preferences
                    .exit_signal()
                    .load(Ordering::Acquire);
                if signal != 0 {
                    self.exit_signal.store(signal, Ordering::Release);
                }
            }
        });
        let mut registry = self.registry.borrow_mut();
        self.desktop.retain(|window, _| {
            *window == id || !registry.routes[window].closed || ui.is_window_open(*window)
        });
        registry.routes.retain(|window, _| {
            self.desktop.contains_key(window) || self.opening.contains_key(window)
        });
    }

    fn close_requested(&mut self, id: Window) -> bool {
        let Some((title, desktop)) = self.desktop.get_mut(&id) else {
            return true;
        };
        crate::platform::with_window(title, || desktop.close_requested(id))
    }
}

impl Desktop {
    pub(super) fn next_tab_id(&mut self) -> TabId {
        if let Some(window) = &self.window {
            return window.next_tab();
        }
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(crate) fn open_window(&mut self) {
        if let Some(window) = &self.window {
            window.request(Open::Empty);
        }
    }

    pub(crate) fn can_separate(&self, id: TabId) -> bool {
        self.window.is_some()
            && self.panes.copies(id) < 2
            && !self.files.busy
            && !self.quitting
            && self.pending_close.is_none()
            && self.staging_close.is_none()
            && self.closing_after_save.is_none()
            && !self.saving.contains(&id)
            && self.save_dialog.is_none()
            && !self.recovery.is_writing(id)
            && !self.source_formats.is_reading(id)
            && !self.external.transfer_blocked(id)
            && !self.linked_issues.contains_key(&id)
            && self.tab(id).is_some_and(|tab| {
                !tab.parked
                    && tab.format.kind != FileKind::Specialty
                    && !tab.is_release()
                    && !matches!(tab.content, TabContent::Loading)
                    && tab.ready().is_none_or(|loaded| {
                        loaded.block.is_none()
                            && !loaded.source.transfer_blocked()
                            && !(tab.view == super::View::Note && loaded.awaiting_markdown())
                            && loaded
                                .note
                                .as_ref()
                                .is_none_or(|note| !note.view.transfer_blocked())
                    })
            })
    }

    pub(crate) fn separate_tab(&mut self, id: TabId) {
        if self.can_separate(id)
            && let Some(window) = &self.window
        {
            window.request(Open::Transfer(id));
        }
    }

    fn take_separated(&mut self, id: TabId, target: &mut Desktop) -> Tab {
        let index = self
            .tabs
            .iter()
            .position(|tab| tab.id == id)
            .expect("valid transfer");
        let mut tab = self.tabs.remove(index);
        if let Some(preview) = &mut tab.preview {
            preview.suspend();
        }
        if let Some(delimited) = &mut tab.delimited {
            delimited.suspend();
        }
        self.recovery.transfer(id, &mut target.recovery);
        self.external.forget(id);
        if let Some(issue) = self.observed_link_update.remove(&id) {
            target.observed_link_update.insert(id, issue);
        }
        self.reference.forget(id);
        self.panes.forget(id);
        self.preferences.forget_autosave(id);
        if self.active == Some(id) {
            self.active = None;
            let next = self.panes.selected(self.panes.active).or_else(|| {
                self.tabs.get(index).or_else(|| self.tabs.last()).map(|tab| tab.id)
            });
            if let Some(window) = &self.window {
                window
                    .registry
                    .borrow_mut()
                    .routes
                    .get_mut(&window.id)
                    .expect("registered window")
                    .activate = next;
            }
            self.search.found = None;
            self.focus_editor = true;
        }
        tab
    }

    pub(crate) fn managed_window(&self) -> bool {
        self.window.is_some()
    }

    pub(crate) fn last_window(&self) -> bool {
        self.window.as_ref().is_none_or(Connection::last_window)
    }

    pub(crate) fn finish_window_close(&mut self) -> bool {
        if !self.window.as_ref().is_none_or(Connection::can_close) {
            return false;
        }
        self.navigation.save_recent();
        self.write_session();
        if self.last_window() {
            self.preferences.finish_exit();
        }
        if let Some(window) = &self.window {
            window.closed();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_title_exposes_the_move_action_on_right_click() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("move.txt");
        std::fs::write(&path, "disk").unwrap();
        let mut desktop = Desktop::new(Vec::new(), false);
        let id = desktop.register_file(&path).unwrap();
        let (file, text) = noteboard_workspace::open_text_with_encoding(
            &path,
            noteboard_workspace::Encoding::Utf8,
        )
        .unwrap();
        desktop.tab_mut(id).unwrap().finish_open(file, text);
        desktop.active = Some(id);
        let mut app = Windows::new(desktop, Options::new("NoteBoard"), None);
        let mut context = cpui::Context::new(crate::palette::ThemeName::ChenGuang.theme());
        let mut surface = cpui::Offscreen::new(1100., 690., 1.).unwrap();
        context.frame(&mut surface, &mut app);
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, node)| node.value() == Some("move.txt"))
            .filter_map(|(_, node)| node.bounds())
            .min_by(|a, b| a.y0.total_cmp(&b.y0))
            .expect("tab title");
        context.input.pointer = Some((
            ((bounds.x0 + bounds.x1) / 2.) as f32,
            ((bounds.y0 + bounds.y1) / 2.) as f32,
        ));
        context.frame(&mut surface, &mut app);
        context.input.secondary = true;
        context.frame(&mut surface, &mut app);
        assert!(
            context
                .accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("移到新窗口"))
        );
    }

    #[test]
    fn a_file_keeps_one_owner_and_its_edit_history_across_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("owned.txt");
        std::fs::write(&path, "disk").unwrap();
        let path = noteboard_workspace::file_key(&path).unwrap();
        let mut desktop = Desktop::new(Vec::new(), false);
        let id = desktop.register_file(&path).unwrap();
        let (file, text) = noteboard_workspace::open_text_with_encoding(
            &path,
            noteboard_workspace::Encoding::Utf8,
        )
        .unwrap();
        let tab = desktop.tab_mut(id).unwrap();
        tab.finish_open(file, text);
        tab.ready_mut().unwrap().source.replace(0..0, "edit ");
        let mut app = Windows::new(desktop, Options::new("NoteBoard"), None);
        let other = Window::named("transfer-test");
        let mut target = Desktop::new(Vec::new(), false);
        app.registry.borrow_mut().routes.insert(
            other,
            Route {
                opened: true,
                ..Route::default()
            },
        );
        target.window = Some(Connection {
            id: other,
            registry: Rc::clone(&app.registry),
        });
        assert!(target.register_file(&path).is_none());
        assert!(target.tabs.is_empty());
        assert_eq!(
            app.registry.borrow().routes[&Window::MAIN].activate,
            Some(id)
        );
        let tab = app
            .desktop
            .get_mut(&Window::MAIN)
            .unwrap()
            .1
            .take_separated(id, &mut target);
        target.tabs.push(tab);
        app.desktop.insert(other, ("Secondary".into(), target));
        app.publish_paths(Window::MAIN);
        app.publish_paths(other);
        let source = &mut app.desktop.get_mut(&Window::MAIN).unwrap().1;
        assert!(source.tab(id).is_none());
        assert!(source.register_file(&path).is_none());
        assert_eq!(app.registry.borrow().routes[&other].activate, Some(id));
        let target = &mut app.desktop.get_mut(&other).unwrap().1;
        let tab = target.tab_mut(id).unwrap();
        assert!(tab.dirty());
        let source = &mut tab.ready_mut().unwrap().source;
        assert_eq!(source.text(), "edit disk");
        assert!(source.undo());
        assert_eq!(source.text(), "disk");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "disk");
    }
}
