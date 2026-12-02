//! Observe open files by directory notification. Only the active changed file
//! is read; dormant changes are checked when their tabs are revisited.
use super::{
    Desktop, FileKind, FileReadError, LinkedUpdate, OpenedTab, Tab, TabId, coordinator, linked_save,
};
use cpui::{Ui, Waker};
use noteboard_workspace::{Encoding, TextFile};
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
};

#[derive(Default)]
struct Notifications {
    paths: HashSet<String>,
    rescan: bool,
}

enum Request {
    Watch(BTreeSet<PathBuf>, Waker),
    Read(Probe, Waker),
}

struct Probe {
    tab: TabId,
    opened_at: TextFile,
    revision: u64,
    kind: FileKind,
    encoding: Option<Encoding>,
    threshold: u64,
    limit: u64,
    check_link: bool,
    reload: Option<TextFile>,
}

struct Completion {
    probe: Probe,
    result: Result<(OpenedTab, io::Result<Option<LinkedUpdate>>), Issue>,
}

enum Issue {
    Modified(TextFile),
    Deleted,
    Unreadable(String),
}

pub(crate) struct External {
    requests: Sender<Request>,
    completed: Receiver<Completion>,
    notifications: Arc<Mutex<Notifications>>,
    watching: BTreeSet<PathBuf>,
    changed: HashSet<TabId>,
    pending: Option<(TabId, bool)>,
    issues: HashMap<TabId, Issue>,
    staged_overwrite: Option<(TabId, TextFile)>,
}

impl External {
    pub fn new() -> Self {
        let (requests, receive) = mpsc::channel();
        let (output, completed) = mpsc::channel();
        let notifications = Arc::new(Mutex::new(Notifications::default()));
        let inbox = notifications.clone();
        std::thread::spawn(move || work(receive, output, inbox));
        Self {
            requests,
            completed,
            notifications,
            watching: BTreeSet::new(),
            changed: HashSet::new(),
            pending: None,
            issues: HashMap::new(),
            staged_overwrite: None,
        }
    }

    pub fn forget(&mut self, id: TabId) {
        self.changed.remove(&id);
        self.saved(id);
    }

    pub fn saved(&mut self, id: TabId) {
        self.issues.remove(&id);
        if self
            .staged_overwrite
            .as_ref()
            .is_some_and(|(pending, _)| *pending == id)
        {
            self.staged_overwrite = None;
        }
    }

    pub fn is_deleted(&self, id: TabId) -> bool {
        matches!(self.issues.get(&id), Some(Issue::Deleted))
    }

    pub(super) fn transfer_blocked(&self, id: TabId) -> bool {
        self.issues.contains_key(&id)
            || self.changed.contains(&id)
            || self.pending.is_some_and(|(tab, _)| tab == id)
    }

    pub fn blocks_save(&self, id: TabId) -> bool {
        let unresolved = self.issues.contains_key(&id)
            && !self.is_deleted(id)
            && self
                .staged_overwrite
                .as_ref()
                .is_none_or(|(tab, _)| *tab != id);
        unresolved || self.pending == Some((id, true))
    }

    pub fn overwrite(&mut self, id: TabId) -> Option<TextFile> {
        if self
            .staged_overwrite
            .as_ref()
            .is_some_and(|(tab, _)| *tab == id)
        {
            self.staged_overwrite.take().map(|(_, version)| version)
        } else {
            None
        }
    }

    pub fn save_failed(&mut self, id: TabId, error: &io::Error) {
        if matches!(
            error.kind(),
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound
        ) {
            self.changed.insert(id);
        }
    }
}

impl Desktop {
    pub(super) fn poll_external(&mut self, ui: &mut Ui<'_>) {
        let desired: BTreeSet<_> = self
            .tabs
            .iter()
            .filter(|tab| watchable(tab))
            .filter_map(|tab| tab.path.as_deref()?.parent().map(Path::to_path_buf))
            .collect();
        if self.external.watching != desired {
            self.external.watching = desired.clone();
            let _ = self
                .external
                .requests
                .send(Request::Watch(desired, ui.waker()));
        }
        let events = self
            .external
            .notifications
            .lock()
            .ok()
            .map(|mut inbox| std::mem::take(&mut *inbox));
        if let Some(events) = events {
            for tab in &self.tabs {
                if watchable(tab)
                    && (events.rescan
                        || tab
                            .path
                            .as_ref()
                            .is_some_and(|path| events.paths.contains(&path_key(path))))
                {
                    self.external.changed.insert(tab.id);
                }
            }
        }
        while let Ok(result) = self.external.completed.try_recv() {
            self.finish_external_probe(result, ui);
        }
        if let Some(id) = self.active
            && self.external.changed.contains(&id)
            && self.try_external_probe(id, None, ui)
        {
            self.external.changed.remove(&id);
        }
    }

    fn try_external_probe(&mut self, id: TabId, reload: Option<TextFile>, ui: &Ui<'_>) -> bool {
        if self.saving.contains(&id) || self.external.pending.is_some() || self.files.busy {
            return false;
        }
        let Some(tab) = self.tab(id).filter(|tab| watched(tab)) else {
            return false;
        };
        let Some(loaded) = tab.ready() else {
            return false;
        };
        let Some(file) = loaded.file.as_ref() else {
            return false;
        };
        let threshold = self.large_file_threshold();
        let request = Probe {
            tab: id,
            opened_at: file.clone(),
            revision: loaded.source.revision(),
            kind: tab.format.kind,
            encoding: tab.preferred_encoding,
            threshold,
            limit: threshold.max(file.raw_len()),
            check_link: reload.is_some() || !tab.dirty(),
            reload,
        };
        let explicit = request.reload.is_some();
        if self
            .external
            .requests
            .send(Request::Read(request, ui.waker()))
            .is_err()
        {
            return false;
        }
        self.external.pending = Some((id, explicit));
        true
    }

    fn finish_external_probe(&mut self, completed: Completion, ui: &mut Ui<'_>) {
        let probe = completed.probe;
        let id = probe.tab;
        self.external.pending = None;
        let Some(tab) = self.tab(id).filter(|tab| watched(tab)) else {
            return;
        };
        let Some(loaded) = tab.ready() else { return };
        if self.saving.contains(&id) || self.files.busy {
            self.external.changed.insert(id);
            return;
        }
        if tab.preferred_encoding != probe.encoding
            || loaded
                .file
                .as_ref()
                .is_none_or(|file| !file.same_saved_version(&probe.opened_at))
        {
            return;
        }
        let (opened, linked) = match completed.result {
            Ok(opened) => opened,
            Err(issue) => {
                if matches!(issue, Issue::Deleted)
                    && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
                {
                    loaded.source.set_disk_missing(true);
                }
                self.external.issues.insert(id, issue);
                return;
            }
        };
        if probe.reload.is_none() && probe.opened_at.same_saved_version(opened.file_version()) {
            if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                loaded.source.set_disk_missing(false);
            }
            self.external.issues.remove(&id);
            return;
        }
        let matches_version = probe
            .reload
            .as_ref()
            .is_none_or(|expected| expected.same_saved_version(opened.file_version()));
        let stable_editor =
            loaded.source.revision() == probe.revision && !editor_input_pending(tab, ui);
        if !matches_version || !stable_editor || (probe.reload.is_none() && tab.dirty()) {
            self.external
                .issues
                .insert(id, Issue::Modified(opened.file_version().clone()));
            if probe.reload.is_some() {
                self.report(
                    "重新读取期间文件或编辑内容发生了变化，已保留当前编辑。",
                    true,
                );
            }
            return;
        }
        let caret = loaded.source.caret();
        let soft_wrap = self.soft_wrap;
        if let Some(tab) = self.tab_mut(id) {
            tab.caret = caret;
            tab.install(opened);
            if let Some(loaded) = tab.ready_mut() {
                loaded.source.set_soft_wrap(soft_wrap);
            }
        }
        self.clear_link_issue(id);
        self.observed_link_update.remove(&id);
        self.external.issues.remove(&id);
        if let Err(error) = self.recovery.close(id, false) {
            self.report(format!("已重新加载，无法清理恢复副本：{error}"), true);
        } else {
            self.report("已从磁盘重新加载。", false);
        }
        self.finish_linked_open(id, linked);
        if probe.reload.is_some() && self.active == Some(id) {
            self.focus_editor = true;
        }
    }

    pub(crate) fn external_banner(&mut self, ui: &mut Ui<'_>, id: TabId) -> f32 {
        let Some(issue) = self.external.issues.get(&id) else {
            return 0.;
        };
        let waiting = self.external.pending.is_some() || self.saving.contains(&id);
        let message = match issue {
            Issue::Modified(_) => "磁盘文件已被外部修改。",
            Issue::Deleted => "原文件已删除，请另存当前内容。",
            Issue::Unreadable(message) => message,
        };
        let mut overwrite = false;
        let mut reload = false;
        let mut save_as = false;
        ui.row()
            .w_fill()
            .h(38.)
            .px(12.)
            .gap(8.)
            .items_center()
            .children(|ui| {
                ui.text(message).w_fill().truncate();
                match issue {
                    Issue::Modified(_) => {
                        overwrite = ui
                            .button("覆盖磁盘文件")
                            .outline()
                            .small()
                            .disabled(waiting)
                            .clicked();
                        reload = ui
                            .button(if waiting {
                                "正在检查…"
                            } else {
                                "重新加载"
                            })
                            .ghost()
                            .small()
                            .disabled(waiting)
                            .clicked();
                    }
                    _ => {
                        save_as = ui
                            .button("另存为")
                            .outline()
                            .small()
                            .disabled(waiting)
                            .clicked();
                    }
                }
            });
        if (overwrite || reload)
            && self
                .tab(id)
                .is_some_and(|tab| editor_input_pending(tab, ui))
        {
            self.report("请先完成当前编辑，再处理磁盘变化。", true);
            return 38.;
        }
        if let Issue::Modified(expected) = issue {
            let expected = expected.clone();
            if overwrite {
                self.external.staged_overwrite = Some((id, expected));
                if !self.save(id, None, ui) {
                    self.external.staged_overwrite = None;
                }
            } else if reload {
                self.try_external_probe(id, Some(expected), ui);
            }
        } else if save_as {
            self.prompt_save_as(id, ui);
        }
        38.
    }
}

fn watched(tab: &Tab) -> bool {
    watchable(tab) && tab.ready().is_some_and(|loaded| loaded.file.is_some())
}

fn watchable(tab: &Tab) -> bool {
    !tab.parked
        && tab.preview.is_none()
        && matches!(
            tab.format.kind,
            FileKind::Markdown
                | FileKind::NoteBoard
                | FileKind::Source
                | FileKind::Delimited
                | FileKind::Html
        )
}

fn editor_input_pending(tab: &Tab, ui: &Ui<'_>) -> bool {
    tab.ready().is_some_and(|loaded| {
        loaded.source.is_composing()
            || loaded.block.is_some()
            || loaded
                .note
                .as_ref()
                .is_some_and(|note| note.view.dialog_open(ui))
    })
}

fn work(receive: Receiver<Request>, output: Sender<Completion>, inbox: Arc<Mutex<Notifications>>) {
    let mut watcher = None;
    let mut watched = BTreeSet::new();
    while let Ok(request) = receive.recv() {
        match request {
            Request::Watch(directories, waker) => {
                if watcher.is_none() {
                    let inbox = inbox.clone();
                    let wake = waker.clone();
                    watcher = RecommendedWatcher::new(
                        move |event: notify::Result<Event>| {
                            let Ok(mut pending) = inbox.lock() else {
                                return;
                            };
                            let vacant = pending.paths.is_empty() && !pending.rescan;
                            match event {
                                Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
                                    pending.rescan |= event.need_rescan();
                                    for path in event.paths {
                                        if pending.paths.len() >= 4096 {
                                            pending.rescan = true;
                                            break;
                                        }
                                        pending.paths.insert(path_key(&path));
                                    }
                                }
                                Err(_) => pending.rescan = true,
                                _ => {}
                            }
                            if vacant && (!pending.paths.is_empty() || pending.rescan) {
                                wake.wake();
                            }
                        },
                        Config::default(),
                    )
                    .ok();
                }
                if let Some(watcher) = watcher.as_mut() {
                    for path in watched.difference(&directories) {
                        let _ = watcher.unwatch(path);
                    }
                    let mut added = false;
                    for path in directories.difference(&watched) {
                        added |= watcher.watch(path, RecursiveMode::NonRecursive).is_ok();
                    }
                    if added && let Ok(mut pending) = inbox.lock() {
                        // Close the gap between the first read and watch registration.
                        pending.rescan = true;
                        waker.wake();
                    }
                    watched = directories;
                }
            }
            Request::Read(probe, waker) => {
                let mut linked = Ok(None);
                let result = coordinator()
                    .ensure_recovered_before_read()
                    .map_err(FileReadError::Io)
                    .and_then(|_| {
                        OpenedTab::read(
                            &probe.opened_at.path,
                            probe.kind,
                            probe.encoding,
                            probe.threshold,
                            Some(probe.limit),
                            |file, source| {
                                if probe.check_link
                                    && !probe.opened_at.same_saved_version(file)
                                    && probe
                                        .reload
                                        .as_ref()
                                        .is_none_or(|expected| expected.same_saved_version(file))
                                {
                                    linked = linked_save::inspect(&file.path, source);
                                }
                            },
                        )
                    })
                    .map(|opened| (opened, linked))
                    .map_err(|error| {
                        if probe
                            .opened_at
                            .path
                            .metadata()
                            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
                        {
                            Issue::Deleted
                        } else {
                            Issue::Unreadable(format!("无法重新读取磁盘文件：{error}"))
                        }
                    });
                if output.send(Completion { probe, result }).is_ok() {
                    waker.wake();
                }
            }
        }
    }
}

pub(super) fn same_path(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

fn path_key(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        let normal = path.replace('/', "\\").to_lowercase();
        return if let Some(remote) = normal.strip_prefix("\\\\?\\unc\\") {
            format!("\\\\{remote}")
        } else {
            normal.trim_start_matches("\\\\?\\").to_owned()
        };
    }
    #[cfg(not(windows))]
    path.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};
    use std::fs;

    struct FinishProbe {
        desktop: Desktop,
        completion: Option<Completion>,
    }

    impl App for FinishProbe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(result) = self.completion.take() {
                self.desktop.finish_external_probe(result, ui);
            }
        }
    }

    #[test]
    fn external_reload_keeps_a_new_edit_and_requires_fresh_approval_of_a_new_disk_version() {
        use crate::{
            palette::ThemeName,
            session::{SavedTab, View},
        };
        use noteboard_workspace::open_text;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        let mut app = Desktop::new(Vec::new(), false);
        let id = 54;
        let mut tab = Tab::named(
            id,
            SavedTab {
                path: path.clone(),
                view: View::Source,
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            },
        );
        fs::write(&path, "opened").unwrap();
        let (original, text) = open_text(&path).unwrap();
        tab.finish_open(original.clone(), text);
        app.tabs.push(tab);
        app.active = Some(id);
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 420., 1.).unwrap();

        fs::write(&path, "observed disk").unwrap();
        let (observed, _) = open_text(&path).unwrap();
        app.tab_mut(id)
            .unwrap()
            .ready_mut()
            .unwrap()
            .source
            .replace(0..6, "local");
        let mut frame = FinishProbe {
            desktop: app,
            completion: None,
        };
        for (new_edit, new_disk) in [(true, false), (false, true)] {
            let app = &mut frame.desktop;
            let revision = app.tab(id).unwrap().ready().unwrap().source.revision();
            let probe = Probe {
                tab: id,
                opened_at: original.clone(),
                revision,
                kind: FileKind::Markdown,
                encoding: None,
                threshold: 4096,
                limit: 4096,
                check_link: false,
                reload: Some(observed.clone()),
            };
            if new_edit {
                app.tab_mut(id)
                    .unwrap()
                    .ready_mut()
                    .unwrap()
                    .source
                    .replace(0..0, "new ");
            }
            if new_disk {
                fs::write(&path, "newer disk").unwrap();
            }
            let opened =
                OpenedTab::read(&path, probe.kind, None, 4096, Some(4096), |_, _| {}).unwrap();
            let version = opened.file_version().clone();
            let completion = Completion {
                probe,
                result: Ok((opened, Ok(None))),
            };
            frame.completion = Some(completion);
            context.frame(&mut target, &mut frame);
            let app = &frame.desktop;
            let tab = app.tab(id).unwrap();
            assert!(tab.dirty());
            assert_eq!(tab.ready().unwrap().source.text(), "new local");
            assert!(
                matches!(app.external.issues.get(&id), Some(Issue::Modified(file)) if file.same_saved_version(&version))
            );
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "newer disk");
    }
}
