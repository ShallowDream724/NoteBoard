//! Observe documents and their local resources through one directory watcher.
mod watch;

use super::{
    Desktop, FileKind, FileReadError, OpenedTab, Tab, TabId, coordinator, linked_save,
};
use crate::recovery::Revision;
use cpui::{Ui, Waker};
use noteboard_workspace::{Encoding, TextFile};
use ropey::Rope;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime},
};
use watch::{Clock, DirectoryWatch, Notifications};

const STATUS: &str = "已从磁盘更新";
const MISSING_GRACE: Duration = Duration::from_millis(450);
const RETRY_LIMIT: Duration = Duration::from_secs(2);

enum Request {
    Watch(BTreeSet<PathBuf>, bool, Waker),
    Read(Probe, Waker),
    Resolve(Resolution, Waker),
    Copy(CopyRequest, Waker),
}

struct Probe {
    tab: TabId,
    opened_at: TextFile,
    revision: Revision,
    kind: FileKind,
    encoding: Option<Encoding>,
    threshold: u64,
    limit: u64,
    check_link: bool,
    reload: Option<TextFile>,
    adopt_link: Option<TextFile>,
}

struct Completion {
    probe: Probe,
    result: Result<OpenedTab, Issue>,
    native_source: Option<Rope>,
    linked: io::Result<Option<linked_save::LinkObservation>>,
}

enum Issue {
    Modified(DiskSnapshot),
    Deleted,
    TooLarge { size: u64 },
    Unreadable(String),
    Unstable,
}

struct DiskSnapshot {
    version: TextFile,
    source: Rope,
}

#[derive(Clone)]
struct Reviewed {
    version: TextFile,
    revision: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ConflictTarget {
    Document(TabId),
    LinkedMarkdown(TabId),
}

impl ConflictTarget {
    fn tab(self) -> TabId {
        match self {
            Self::Document(id) | Self::LinkedMarkdown(id) => id,
        }
    }
}

enum Outcome {
    Probe(Completion),
    Resolved(Resolution, io::Result<()>),
    Copied(CopyRequest, io::Result<()>),
}

#[derive(Clone, Copy)]
enum Choice {
    Adopt,
    Overwrite,
}

struct Resolution {
    target: ConflictTarget,
    reviewed: Reviewed,
    choice: Choice,
    backup: Rope,
    owner: TextFile,
}

struct CopyRequest {
    target: ConflictTarget,
    reviewed: Reviewed,
    path: PathBuf,
    owner: PathBuf,
    kind: FileKind,
    source: String,
    encoding: Encoding,
    image_folder: String,
}

pub(crate) struct External {
    requests: Sender<Request>,
    completed: Receiver<Outcome>,
    notifications: Arc<Mutex<Notifications>>,
    watching: BTreeSet<PathBuf>,
    watch_reset: Option<Instant>,
    focused: bool,
    changed: HashMap<TabId, Clock>,
    paired_refresh: HashSet<TabId>,
    retrying: HashMap<TabId, Instant>,
    image_events: HashMap<String, Clock>,
    images: crate::rich::ImageDependencies,
    pending: Option<(TabId, bool)>,
    issues: HashMap<TabId, Issue>,
    linked_conflicts: HashMap<TabId, DiskSnapshot>,
    reviewed: HashMap<ConflictTarget, Reviewed>,
    staged_overwrite: Option<(TabId, TextFile)>,
    copy_dialog: Option<ConflictTarget>,
    resolving: Option<ConflictTarget>,
    dismiss: HashSet<ConflictTarget>,
    notice_until: Option<Instant>,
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
            watch_reset: None,
            focused: false,
            changed: HashMap::new(),
            paired_refresh: HashSet::new(),
            retrying: HashMap::new(),
            image_events: HashMap::new(),
            images: Default::default(),
            pending: None,
            issues: HashMap::new(),
            linked_conflicts: HashMap::new(),
            reviewed: HashMap::new(),
            staged_overwrite: None,
            copy_dialog: None,
            resolving: None,
            dismiss: HashSet::new(),
            notice_until: None,
        }
    }

    pub fn forget(&mut self, id: TabId) {
        self.changed.remove(&id);
        self.paired_refresh.remove(&id);
        self.retrying.remove(&id);
        self.saved(id);
    }

    pub fn saved(&mut self, id: TabId) {
        self.issues.remove(&id);
        self.linked_conflicts.remove(&id);
        self.reviewed.retain(|target, _| target.tab() != id);
        self.dismiss.retain(|target| target.tab() != id);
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
            || self.linked_conflicts.contains_key(&id)
            || self.changed.contains_key(&id)
            || self.pending.is_some_and(|(tab, _)| tab == id)
    }

    pub fn blocks_save(&self, id: TabId) -> bool {
        let unresolved = self.issues.contains_key(&id)
            && !self.is_deleted(id)
            && self
                .staged_overwrite
                .as_ref()
                .is_none_or(|(tab, _)| *tab != id);
        let explicit = self.pending == Some((id, true))
            || self.resolving.is_some_and(|target| target.tab() == id);
        unresolved || explicit || self.linked_conflicts.contains_key(&id)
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
        ) || error.get_ref().is_some_and(|error| error.is::<linked_save::LinkedIssue>()) {
            self.recheck(id);
        }
    }

    pub(super) fn recheck(&mut self, id: TabId) {
        self.changed.entry(id).or_insert_with(|| Clock::new(Instant::now()));
    }

    pub(super) fn refresh_saved_peer(&mut self, id: TabId) {
        self.paired_refresh.insert(id);
        self.recheck(id);
    }
}

impl Desktop {
    pub(crate) fn external_tab_notice(&self, id: TabId) -> Option<(&'static str, bool)> {
        self.external.issues.get(&id).and_then(|issue| Some(match issue {
            Issue::Modified(_) => ("文件有外部更新", false),
            Issue::Deleted => ("原文件已移除", true),
            Issue::TooLarge { .. } => ("外部更新需要确认读取", false),
            Issue::Unreadable(_) => ("无法读取原文件", true),
            Issue::Unstable => return None,
        })).or_else(|| self.external.linked_conflicts.contains_key(&id).then_some(("关联 Markdown 已从外部更新", false)))
    }

    fn external_review_stale(&self, target: ConflictTarget, current: &TextFile) -> bool {
        self.external.reviewed.get(&target).is_some_and(|reviewed| {
            !reviewed.version.same_saved_version(current)
                || self.tab(target.tab()).and_then(Revision::of) != Some(reviewed.revision)
        })
    }

    fn external_snapshot(&self, target: ConflictTarget) -> Option<&DiskSnapshot> {
        match target {
            ConflictTarget::Document(id) => match self.external.issues.get(&id) {
                Some(Issue::Modified(disk)) => Some(disk),
                _ => None,
            },
            ConflictTarget::LinkedMarkdown(id) => self.external.linked_conflicts.get(&id),
        }
    }

    pub(crate) fn external_comparison_path(&self, target: ConflictTarget) -> Option<PathBuf> {
        self.external_snapshot(target).map(|disk| disk.version.path.clone())
    }

    fn prepare_external_comparison(&mut self, target: ConflictTarget) -> Result<(String, Rope, Rope), String> {
        let disk = self.external_snapshot(target).ok_or("文件有新变化，请重新查看。")?;
        let disk_source = disk.source.clone();
        let version = disk.version.clone();
        let tab = self.tab_mut(target.tab()).ok_or("原标签已关闭。")?;
        let title = if matches!(target, ConflictTarget::LinkedMarkdown(_)) {
            version.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
        } else {
            tab.title.clone()
        };
        let owner = tab.path.clone();
        let native = tab.format.kind == FileKind::NoteBoard;
        let loaded = tab.ready_mut().ok_or("原标签尚未打开。")?;
        let current = if matches!(target, ConflictTarget::LinkedMarkdown(_)) {
            let owner = owner.ok_or("无法定位当前 NB 文件。")?;
            Rope::from_str(&linked_save::portable_source(&owner, &loaded.save_text()?, &version.path)?)
        } else if native {
            Rope::from_str(&loaded.save_text()?)
        } else {
            loaded.source.text_rope().clone()
        };
        let revision = Revision::of(tab).ok_or("原标签尚未打开。")?;
        self.external
            .reviewed
            .insert(target, Reviewed { version, revision });
        Ok((title, disk_source, current))
    }

    pub(super) fn poll_external(&mut self, ui: &mut Ui<'_>) {
        let now = Instant::now();
        if let Some(until) = self.external.notice_until {
            if until <= now {
                if self.status.as_ref().is_some_and(|(message, _)| message == STATUS) {
                    self.status = None;
                }
                self.external.notice_until = None;
            } else {
                ui.request_repaint_after(until - now);
            }
        }
        let focus_gained = ui.window_focused() && !self.external.focused;
        self.external.focused = ui.window_focused();
        let mut desired = self.external.images.sync(&self.tabs);
        for tab in self.tabs.iter().filter(|tab| watchable(tab)) {
            for path in watched_paths(tab) {
                if let Some(parent) = path.parent() {
                    desired.insert(parent.to_owned());
                }
            }
        }
        let events = self
            .external
            .notifications
            .lock()
            .ok()
            .map(|mut inbox| std::mem::take(&mut *inbox))
            .unwrap_or_default();
        let lost_watch = !events.paths.is_empty() && desired.iter().any(|directory| {
            watch::affects(&events.paths, directory)
        });
        if lost_watch {
            self.external.watch_reset = Some(now + watch::QUIET);
        }
        if events.watch_error && self.external.watch_reset.is_none() {
            self.external.watch_reset = Some(now + Duration::from_secs(3));
        }
        let reset = focus_gained || self.external.watch_reset.is_some_and(|due| due <= now);
        if reset || self.external.watching != desired {
            self.external.watch_reset = None;
            self.external.watching = desired.clone();
            let _ = self.external.requests.send(Request::Watch(desired, reset, ui.waker()));
        }
        if let Some(due) = self.external.watch_reset {
            ui.request_repaint_after(due.saturating_duration_since(now));
        }
        for tab in self.tabs.iter().filter(|tab| watchable(tab) && tab.ready().is_some()) {
            let exact = watched_paths(tab).any(|path| watch::affects(&events.paths, path));
            if exact || events.rescan || focus_gained {
                self.external.changed.entry(tab.id).and_modify(|clock| {
                    if exact { clock.last = now; }
                }).or_insert(Clock::new(now));
            }
        }
        for (path, clock) in events.paths {
            self.external.image_events.entry(path)
                .and_modify(|prior| prior.last = clock.last)
                .or_insert(clock);
        }
        if self.external.image_events.len() > 4096 {
            self.external.image_events.clear();
            self.external.images.check(&HashSet::new(), true, ui);
            self.check_file_image_previews(&HashSet::new(), true);
        } else {
            let (paths, due) = watch::drain_quiet(&mut self.external.image_events, now);
            self.external.images.check(&paths, events.rescan || focus_gained, ui);
            self.check_file_image_previews(&paths, events.rescan || focus_gained);
            if let Some(due) = due {
                ui.request_repaint_after(due.saturating_duration_since(now));
            }
        }
        while let Ok(result) = self.external.completed.try_recv() {
            match result {
                Outcome::Probe(probe) => self.finish_external_probe(probe, ui),
                Outcome::Resolved(resolution, result) => self.finish_external_resolution(resolution, result, ui),
                Outcome::Copied(copy, result) => self.finish_external_copy(copy, result, ui),
            }
        }
        let mut visible = self.visible_tab_ids();
        let compared = visible.iter().filter_map(|id| {
            match &self.tab(*id)?.content {
                crate::tab::TabContent::Comparison(comparison) => comparison.external_target().map(ConflictTarget::tab),
                _ => None,
            }
        }).collect::<Vec<_>>();
        visible.extend(compared);
        visible.extend(self.external.paired_refresh.iter().copied());
        for id in visible {
            if let Some(clock) = self.external.changed.get(&id).copied() {
                if clock.deadline() > now {
                    ui.request_repaint_after(clock.deadline() - now);
                } else if self.try_external_probe(id, None, ui) {
                    self.external.changed.remove(&id);
                    break;
                }
            }
        }
    }

    fn try_external_probe(&mut self, id: TabId, reload: Option<TextFile>, ui: &Ui<'_>) -> bool {
        self.queue_external_probe(id, reload, None, None, ui)
    }

    fn start_linked_adoption(&mut self, id: TabId, sidecar: TextFile, ui: &Ui<'_>) {
        if self.linked_peer_busy(id, &sidecar.path) {
            self.report("请先处理关联 Markdown 标签中未保存的修改。", false);
            return;
        }
        if !self.queue_external_probe(id, None, Some(sidecar), None, ui) {
            self.report("请稍后重新查看关联文件。", false);
        }
    }

    fn queue_external_probe(
        &mut self, id: TabId, reload: Option<TextFile>, adopt_link: Option<TextFile>, approved_size: Option<u64>, ui: &Ui<'_>,
    ) -> bool {
        if self.saving.contains(&id) || self.external.pending.is_some() || self.files.busy || self.save_dialog == Some(id) {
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
        let Some(revision) = Revision::of(tab) else { return false };
        let threshold = self.large_file_threshold();
        let approved_size = approved_size.or_else(|| reload.as_ref().map(TextFile::raw_len));
        let request = Probe {
            tab: id,
            opened_at: file.clone(),
            revision,
            kind: tab.format.kind,
            encoding: tab.preferred_encoding,
            threshold,
            limit: threshold.max(file.raw_len()).max(approved_size.unwrap_or_default()),
            check_link: tab.format.kind == FileKind::NoteBoard,
            reload,
            adopt_link,
        };
        let explicit = request.reload.is_some() || request.adopt_link.is_some() || approved_size.is_some();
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
        if self.saving.contains(&id) || self.files.busy {
            self.external.recheck(id);
            return;
        }
        let Some(tab) = self.tab(id).filter(|tab| watched(tab)) else { return };
        let Some(loaded) = tab.ready() else { return };
        if self.external.changed.contains_key(&id) {
            // An exact later notification supersedes the in-flight read.
            if probe.reload.is_some() {
                self.report("文件又发生了变化，请重新查看。", true);
            }
            return;
        }
        if tab.preferred_encoding != probe.encoding
            || loaded
                .file
                .as_ref()
                .is_none_or(|file| !file.same_saved_version(&probe.opened_at))
        {
            if self.external.paired_refresh.contains(&id) {
                self.external.recheck(id);
            }
            return;
        }
        let opened = match completed.result {
            Ok(opened) => opened,
            Err(issue) => {
                let now = Instant::now();
                let first = *self.external.retrying.entry(id).or_insert(now);
                let grace = match issue {
                    Issue::Deleted => MISSING_GRACE,
                    Issue::TooLarge { .. } => Duration::ZERO,
                    _ => RETRY_LIMIT,
                };
                if now.duration_since(first) < grace || matches!(issue, Issue::Unstable) {
                    self.external.changed.insert(id, Clock::new(now));
                    return;
                }
                self.external.retrying.remove(&id);
                self.external.paired_refresh.remove(&id);
                self.external.issues.insert(id, issue);
                return;
            }
        };
        let changed = !probe.opened_at.same_saved_version(opened.file_version());
        let pending_input = editor_input_pending(tab, self.active == Some(id), ui);
        let dirty = tab.dirty();
        let same_revision = Revision::of(tab) == Some(probe.revision);
        let applicable = probe.reload.as_ref().is_none_or(|expected| {
            expected.same_saved_version(opened.file_version()) && same_revision
        });
        if let Some(expected) = probe.adopt_link {
            if changed || pending_input || !same_revision {
                self.external.changed.insert(id, Clock::new(Instant::now()));
                self.report("文件或编辑内容又发生了变化，请重新查看。", true);
                return;
            }
            match completed.linked {
                Ok(Some(observation)) if expected.same_saved_version(&observation.sidecar.file)
                    && observation.update.is_ok() => {
                    if self.linked_peer_busy(id, &observation.sidecar.file.path) {
                        self.remember_link_conflict(id, observation.sidecar);
                        self.report("请先处理关联 Markdown 标签中未保存的修改。", false);
                    } else {
                        let installed = self.install_external_version(id, opened);
                        if self.finish_linked_open(id, observation.update) && installed {
                            self.flash_external_update(ui);
                        }
                    }
                }
                _ => {
                    self.external.changed.insert(id, Clock::new(Instant::now()));
                    self.report("关联 Markdown 又发生了变化，请重新查看。", true);
                }
            }
            return;
        }
        if pending_input && (!dirty || probe.reload.is_some()) {
            self.external.changed.insert(id, Clock::new(Instant::now()));
            if probe.reload.is_some() {
                self.report("当前输入已保留，请完成编辑后重新查看。", true);
            }
            return;
        }
        self.external.retrying.remove(&id);
        self.external.paired_refresh.remove(&id);
        let protect_current = dirty || self.external.is_deleted(id);
        if (changed || probe.reload.is_some()) && (!applicable || (probe.reload.is_none() && protect_current)) {
            let version = opened.file_version().clone();
            let source = completed
                .native_source
                .unwrap_or_else(|| opened.source_snapshot().clone());
            self.external
                .issues
                .insert(id, Issue::Modified(DiskSnapshot { version, source }));
            if probe.reload.is_some() {
                self.report(
                    "重新读取期间文件或编辑内容发生了变化，已保留当前编辑。",
                    true,
                );
            }
            return;
        }
        if changed || probe.reload.is_some() {
            if self.install_external_version(id, opened) {
                self.flash_external_update(ui);
            }
            self.reconcile_external_link(id, None, completed.linked, false, ui);
            return;
        }
        self.external.issues.remove(&id);
        self.reconcile_external_link(id, Some(opened), completed.linked, dirty, ui);
    }

    fn install_external_version(&mut self, id: TabId, opened: OpenedTab) -> bool {
        let soft_wrap = self.soft_wrap;
        if let Some(tab) = self.tab_mut(id) {
            tab.install_external(opened, soft_wrap);
        }
        self.clear_link_issue(id);
        self.observed_link_update.remove(&id);
        self.external.saved(id);
        if let Err(error) = self.recovery.close(id, false) {
            self.report(format!("已重新加载，无法清理恢复副本：{error}"), true);
            false
        } else {
            true
        }
    }

    fn flash_external_update(&mut self, ui: &mut Ui<'_>) {
        let duration = Duration::from_secs(3);
        self.report(STATUS, false);
        self.external.notice_until = Some(Instant::now() + duration);
        ui.request_repaint_after(duration);
    }

    fn reconcile_external_link(
        &mut self,
        id: TabId,
        opened: Option<OpenedTab>,
        observed: io::Result<Option<linked_save::LinkObservation>>,
        dirty: bool,
        ui: &mut Ui<'_>,
    ) {
        let observation = match observed {
            Ok(Some(observation)) => observation,
            Ok(None) => return,
            Err(error) => {
                self.observe_link_error(id, &error);
                return;
            }
        };
        let prior = self.observed_link_update.get(&id);
        if (observation.matches_baseline && prior.is_none()) || observation.update.as_ref().is_ok_and(|update| {
            update.as_ref().is_some_and(|update| prior == Some(&update.state))
        }) {
            self.external.linked_conflicts.remove(&id);
            self.clear_link_issue(id);
            return;
        }
        if dirty || observation.update.is_err() || self.linked_peer_busy(id, &observation.sidecar.file.path) {
            self.remember_link_conflict(id, observation.sidecar);
            return;
        }
        let installed = opened.is_none_or(|opened| self.install_external_version(id, opened));
        if self.finish_linked_open(id, observation.update) && installed {
            self.flash_external_update(ui);
        }
    }

    fn remember_link_conflict(&mut self, id: TabId, sidecar: linked_save::Sidecar) {
        self.external.linked_conflicts.insert(id, DiskSnapshot {
            version: sidecar.file,
            source: Rope::from_str(&sidecar.text),
        });
    }

    fn current_conflict(&self, id: TabId) -> Option<ConflictTarget> {
        [ConflictTarget::Document(id), ConflictTarget::LinkedMarkdown(id)]
            .into_iter().find(|target| self.external_snapshot(*target).is_some())
    }

    fn external_waiting(&self, id: TabId) -> bool {
        self.external.pending.is_some_and(|(tab, _)| tab == id)
            || self.external.changed.contains_key(&id)
            || self.external.resolving.is_some()
            || self.saving.contains(&id)
            || self.files.busy
    }

    pub(super) fn review_external_conflict(&mut self, id: TabId, ui: &mut Ui<'_>) -> bool {
        if matches!(self.external.issues.get(&id), Some(Issue::TooLarge { .. })) {
            self.report("文件已增大，可在文件上方确认读取外部更新。", false);
            return true;
        }
        let Some(target) = self.current_conflict(id) else {
            if self.linked_issues.contains_key(&id) {
                if self.external_waiting(id) {
                    self.report("正在检查关联 Markdown 的变化。", false);
                } else {
                    self.linked_prompt = Some(id);
                }
                return true;
            }
            return false;
        };
        self.external.dismiss.remove(&target);
        self.show_external_comparison(target, ui);
        true
    }

    fn show_external_comparison(&mut self, target: ConflictTarget, ui: &mut Ui<'_>) {
        let id = target.tab();
        if self.external_waiting(id) {
            self.report("正在检查外部更新。", false);
            return;
        }
        if self.tab(id).is_some_and(|tab| editor_input_pending(tab, self.active == Some(id), ui)) {
            self.report("请先完成当前输入。", false);
            return;
        }
        match self.prepare_external_comparison(target) {
            Ok((title, disk, current)) => self.open_external_text_comparison(target, &title, disk, current, ui),
            Err(error) => self.report(error, true),
        }
    }

    pub(crate) fn external_banner(&mut self, ui: &mut Ui<'_>, id: TabId) -> f32 {
        let link_error = self.linked_issues.contains_key(&id);
        let large = match self.external.issues.get(&id) {
            Some(Issue::TooLarge { size }) => Some(*size),
            _ => None,
        };
        let target = if large.is_none() { self.current_conflict(id) } else { None };
        if target.is_some_and(|target| self.external.dismiss.contains(&target)) {
            return 0.;
        }
        let size_message = large.map(|size| format!("文件已增大到 {:.1} MB，确认后读取外部更新。", size as f64 / (1024. * 1024.)));
        let message = match (target, self.external.issues.get(&id)) {
            (Some(ConflictTarget::Document(_)), _) => "文件有外部更新，你可以继续编辑。",
            (Some(ConflictTarget::LinkedMarkdown(_)), _) => "关联 Markdown 已更新，你的 NB 内容仍在这里。",
            (_, Some(Issue::Deleted)) => "原文件已移除，可以另存当前内容。",
            (_, Some(Issue::TooLarge { .. })) => size_message.as_deref().unwrap_or_default(),
            (_, Some(Issue::Unreadable(message))) => message,
            (_, _) if link_error => "暂时无法同步关联 Markdown，当前 NB 内容仍在这里。",
            _ => return 0.,
        };
        let waiting = self.external_waiting(id);
        let mut take_action = false;
        let mut defer = false;
        ui.row().w_fill().h(38.).px(12.).gap(8.).items_center().children(|ui| {
            ui.text(message).w_fill().truncate();
            let label = if target.is_some() { "查看变化" } else if large.is_some() { "读取大文件" } else if link_error { "处理关联" } else { "另存为" };
            take_action = ui.button(label).outline().small().disabled(waiting).clicked();
            if target.is_some() {
                defer = ui.button("稍后处理").ghost().small().clicked();
            }
        });
        if let Some(target) = target {
            if take_action {
                self.show_external_comparison(target, ui);
            } else if defer {
                self.external.dismiss.insert(target);
            }
        } else if take_action {
            if let Some(size) = large {
                self.queue_external_probe(id, None, None, Some(size), ui);
            } else if link_error {
                self.linked_prompt = Some(id);
            } else {
                self.prompt_save_as(id, ui);
            }
        }
        38.
    }

    fn current_external_review(&self, target: ConflictTarget) -> Option<Reviewed> {
        let disk = self.external_snapshot(target)?;
        if self.external_waiting(target.tab()) || self.external_review_stale(target, &disk.version) {
            return None;
        }
        self.external.reviewed.get(&target).cloned()
    }

    pub(crate) fn external_compare_actions(&mut self, ui: &mut Ui<'_>, target: ConflictTarget) {
        let review = self.current_external_review(target);
        let waiting = self.external_waiting(target.tab());
        let blocked_peer = match target {
            ConflictTarget::LinkedMarkdown(id) => self.external_snapshot(target)
                .filter(|disk| self.linked_peer_busy(id, &disk.version.path))
                .map(|disk| disk.version.path.clone()),
            ConflictTarget::Document(_) => None,
        };
        let mut keep = false;
        let mut refresh = false;
        let mut open_peer = false;
        let mut choice = None;
        ui.row().w_fill().h(38.).px(12.).gap(8.).items_center().children(|ui| {
            if review.is_some() {
                keep = ui.button("保留两份").tooltip("原文件保留外部更新，当前编辑另存为新文件。").primary().small().clicked();
                if blocked_peer.is_some() {
                    ui.text("关联标签有待保存的编辑").w_fill().truncate();
                    open_peer = ui.button("查看关联标签").outline().small().clicked();
                    return;
                }
                if ui.button("采用外部更新").tooltip("载入文件中的新内容，当前编辑留作恢复副本。").outline().small().clicked() {
                    choice = Some(Choice::Adopt);
                }
                let label = if matches!(target, ConflictTarget::LinkedMarkdown(_)) {
                    "用当前 NB 内容覆盖关联 Markdown"
                } else {
                    "用当前编辑内容覆盖文件"
                };
                if ui.button(label).tooltip("保存当前编辑，文件里的外部更新留作恢复副本。").outline().small().clicked() {
                    choice = Some(Choice::Overwrite);
                }
            } else if self.external_snapshot(target).is_some() {
                ui.text("文件或编辑内容有新变化").w_fill().truncate();
                refresh = ui.button("重新查看变化").outline().small().disabled(waiting).clicked();
            } else {
                ui.text("外部变化已处理").muted();
            }
        });
        if open_peer && let Some(path) = blocked_peer {
            self.open_file(&path, ui);
        } else if refresh {
            self.show_external_comparison(target, ui);
        } else if keep && self.prompt_save_as(target.tab(), ui) {
            self.external.copy_dialog = Some(target);
        } else if let (Some(reviewed), Some(choice)) = (review, choice) {
            if let Err(error) = self.start_external_resolution(target, reviewed, choice, ui) {
                self.report(error, true);
            }
        }
    }

    fn start_external_resolution(
        &mut self, target: ConflictTarget, reviewed: Reviewed, choice: Choice, ui: &mut Ui<'_>,
    ) -> Result<(), String> {
        if self.external_input_pending(target.tab(), ui) {
            return Err("请先完成当前输入和批注。".into());
        }
        let copied_disk = self.external_snapshot(target).ok_or("外部变化已处理。")?.source.clone();
        let tab = self.tab_mut(target.tab()).ok_or("原标签已关闭。")?;
        let loaded = tab.ready_mut().ok_or("原标签尚未打开。")?;
        let owner = loaded.file.clone().ok_or("无法定位原文件。")?;
        let backup = match choice {
            Choice::Adopt => Rope::from_str(&loaded.save_text()?),
            Choice::Overwrite => copied_disk,
        };
        let resolution = Resolution { target, reviewed, choice, backup, owner };
        self.external.requests.send(Request::Resolve(resolution, ui.waker()))
            .map_err(|_| "外部文件检查后台已退出。")?;
        self.external.resolving = Some(target);
        Ok(())
    }

    pub(super) fn cancel_external_copy(&mut self, id: TabId) {
        if self.external.copy_dialog.is_some_and(|target| target.tab() == id) {
            self.external.copy_dialog = None;
        }
    }

    pub(super) fn external_copy_selected(&mut self, id: TabId, path: &Path, ui: &Ui<'_>) -> bool {
        let Some(target) = self.external.copy_dialog.take().filter(|target| target.tab() == id) else { return false };
        let result = self.schedule_external_copy(target, path.to_owned(), ui);
        if let Err(error) = result {
            self.report(error, true);
        }
        true
    }

    fn schedule_external_copy(&mut self, target: ConflictTarget, mut path: PathBuf, ui: &Ui<'_>) -> Result<(), String> {
        if self.external_input_pending(target.tab(), ui) {
            return Err("请先完成当前输入和批注。".into());
        }
        let reviewed = self.current_external_review(target).ok_or("内容已变化，请重新查看。")?;
        let tab = self.tab_mut(target.tab()).ok_or("原标签已关闭。")?;
        let kind = tab.format.kind;
        let owner = tab.path.clone().ok_or("无法定位原文件。")?;
        if path.extension().is_none() && kind != FileKind::Source {
            path.set_extension(kind.extension());
        }
        if super::FileFormat::for_path(&path).kind != kind || same_path(&owner, &path) {
            return Err("请选择扩展名一致的新文件。".into());
        }
        let loaded = tab.ready_mut().ok_or("原标签尚未打开。")?;
        let encoding = loaded.file.as_ref().map_or(Encoding::Utf8, TextFile::encoding);
        let source = loaded.save_text()?;
        let image_folder = self.preferences.values().file.image_dir_name.clone();
        let copy = CopyRequest { target, reviewed, owner, path, kind, source, encoding, image_folder };
        self.external.requests.send(Request::Copy(copy, ui.waker())).map_err(|_| "另存后台已退出。")?;
        self.external.resolving = Some(target);
        Ok(())
    }

    fn finish_external_copy(&mut self, request: CopyRequest, result: io::Result<()>, ui: &mut Ui<'_>) {
        self.external.resolving = None;
        if let Err(error) = result {
            self.report(format!("无法保留第二份文件：{error}"), true);
            return;
        }
        if !self.external_input_pending(request.target.tab(), ui) && self.current_external_review(request.target).is_some_and(|review| {
            review.revision == request.reviewed.revision && review.version.same_saved_version(&request.reviewed.version)
        }) {
            let id = request.target.tab();
            if matches!(request.target, ConflictTarget::Document(_)) {
                self.try_external_probe(id, Some(request.reviewed.version), ui);
            } else {
                self.start_linked_adoption(id, request.reviewed.version, ui);
            }
        }
        self.open_file(&request.path, ui);
    }

    fn finish_external_resolution(
        &mut self, resolution: Resolution, result: io::Result<()>, ui: &mut Ui<'_>,
    ) {
        let Resolution { target, reviewed, choice, owner: _, backup: _ } = resolution;
        self.external.resolving = None;
        let id = target.tab();
        if let Err(error) = result {
            self.external.changed.entry(id).or_insert(Clock::new(Instant::now()));
            self.report(format!("保留版本或校验文件失败：{error}"), true);
            return;
        }
        if self.external_input_pending(id, ui) || self.current_external_review(target).is_none_or(|current| {
            current.revision != reviewed.revision || !current.version.same_saved_version(&reviewed.version)
        }) {
            self.report("文件或编辑内容又发生了变化，请重新查看。", true);
            return;
        }
        match (target, choice) {
            (ConflictTarget::Document(_), Choice::Adopt) => {
                if self.try_external_probe(id, Some(reviewed.version), ui) {
                    self.activate(id, ui);
                }
            }
            (ConflictTarget::Document(_), Choice::Overwrite) => {
                self.external.staged_overwrite = Some((id, reviewed.version));
                if self.save(id, None, ui) {
                    self.activate(id, ui);
                } else {
                    self.external.staged_overwrite = None;
                }
            }
            (ConflictTarget::LinkedMarkdown(_), Choice::Adopt) => {
                self.start_linked_adoption(id, reviewed.version, ui);
            }
            (ConflictTarget::LinkedMarkdown(_), Choice::Overwrite) => {
                if self.linked_peer_busy(id, &reviewed.version.path) {
                    self.report("请先处理关联 Markdown 标签中未保存的修改。", false);
                    return;
                }
                let Some(disk) = self.external.linked_conflicts.remove(&id) else { return };
                self.confirm_linked_overwrite(id, reviewed.version, &disk.source);
                self.clear_link_issue(id);
                if self.save(id, None, ui) {
                    self.activate(id, ui);
                } else {
                    self.external.linked_conflicts.insert(id, disk);
                }
            }
        }
    }

    fn external_input_pending(&self, id: TabId, ui: &Ui<'_>) -> bool {
        self.tab(id).is_some_and(|tab| editor_input_pending(tab, self.active == Some(id), ui))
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

fn watched_paths(tab: &Tab) -> impl Iterator<Item = &Path> {
    tab.path.as_deref().into_iter().chain(tab.ready().and_then(|loaded| loaded.linked_path.as_deref()))
}

fn editor_input_pending(tab: &Tab, focused: bool, ui: &Ui<'_>) -> bool {
    let input = ui.input();
    tab.pending_annotation() || (focused && (!input.preedit.is_empty() || !input.text.is_empty()))
        || tab.ready().is_some_and(|loaded| {
            loaded.source.is_composing()
                || loaded.block.as_ref().is_some_and(|block| block.source.is_composing() || !block.source.is_saved())
                || loaded.pending_source_edit()
                || loaded.note.as_ref().is_some_and(|note| note.view.external_input_pending() || note.view.annotation_open(ui))
        })
}

fn work(receive: Receiver<Request>, output: Sender<Outcome>, inbox: Arc<Mutex<Notifications>>) {
    let mut watcher = DirectoryWatch::default();
    while let Ok(request) = receive.recv() {
        let (outcome, waker) = match request {
            Request::Watch(directories, reset, waker) => {
                let (registered, failed) = watcher.update(directories, reset, &inbox, &waker);
                if (registered || failed)
                    && let Ok(mut pending) = inbox.lock()
                {
                    // Close the gap between the first read and watch registration.
                    pending.rescan = true;
                    pending.watch_error |= failed;
                    waker.wake();
                }
                continue;
            }
            Request::Read(probe, waker) => (Outcome::Probe(read_probe(probe)), waker),
            Request::Resolve(resolution, waker) => {
                let result = preserve_version(&resolution);
                (Outcome::Resolved(resolution, result), waker)
            }
            Request::Copy(copy, waker) => {
                let result = write_conflict_copy(&copy);
                (Outcome::Copied(copy, result), waker)
            }
        };
        if output.send(outcome).is_err() {
            break;
        }
        waker.wake();
    }
}

fn read_probe(probe: Probe) -> Completion {
    let mut linked = Ok(None);
    let mut native_source = None;
    let mut unstable_sidecar = false;
    let path = &probe.opened_at.path;
    let initial = file_stamp(path);
    let result = coordinator().ensure_recovered_before_read()
        .map_err(FileReadError::Io)
        .and_then(|_| OpenedTab::read(path, probe.kind, probe.encoding, probe.threshold, Some(probe.limit), |file, source| {
            if probe.reload.is_some() || !probe.opened_at.same_saved_version(file) {
                native_source = Some(Rope::from_str(source));
            }
            if probe.check_link {
                let sidecar = linked_save::linked_path(&file.path, source).ok().flatten();
                let initial = sidecar.as_ref().map(|path| file_stamp(path));
                linked = linked_save::observe(&file.path, source);
                unstable_sidecar = sidecar.as_ref().map(|path| file_stamp(path)) != initial;
                if let (Some(approved), Ok(Some(observation))) = (&probe.adopt_link, &mut linked)
                    && approved.same_saved_version(&observation.sidecar.file)
                    && observation.update.as_ref().is_err()
                {
                    observation.update = linked_save::adopt_sidecar(&file.path, source, &observation.sidecar).map(Some);
                }
            }
        }))
        .map_err(|error| match error {
            FileReadError::SizeLimitExceeded { size } => Issue::TooLarge { size },
            FileReadError::ChangedDuringRead => Issue::Unstable,
            _ if path.metadata().is_err_and(|error| error.kind() == io::ErrorKind::NotFound) => Issue::Deleted,
            _ => Issue::Unreadable(format!("无法读取原文件：{error}")),
        });
    let result = if file_stamp(path) != initial || unstable_sidecar {
        Err(Issue::Unstable)
    } else {
        result
    };
    Completion { probe, result, native_source, linked }
}

fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = path.metadata().ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

fn preserve_version(resolution: &Resolution) -> io::Result<()> {
    let Resolution { target, reviewed, choice, backup, owner } = resolution;
    verify_reviewed_version(&reviewed.version)?;
    if matches!(target, ConflictTarget::LinkedMarkdown(_)) {
        verify_reviewed_version(owner)?;
    }
    let original = match choice {
        Choice::Adopt => &owner.path,
        Choice::Overwrite => &reviewed.version.path,
    };
    let archive = noteboard_workspace::state_directory()?.join("conflict-versions");
    fs::create_dir_all(&archive)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let directory = archive.join(format!("{now}-{}", std::process::id()));
    fs::create_dir(&directory)?;
    let data = directory.join(original.file_name().ok_or_else(|| io::Error::other("无法取得原文件名。"))?);
    let mut text = std::fs::OpenOptions::new().write(true).create_new(true).open(data)?;
    backup.write_to(&mut text)?;
    text.sync_all()?;
    let origin = directory.join(".original-path");
    let mut record = std::fs::OpenOptions::new().write(true).create_new(true).open(origin)?;
    use io::Write as _;
    write!(record, "{}", original.display())?;
    record.sync_all()?;
    Ok(())
}

fn verify_reviewed_version(expected: &TextFile) -> io::Result<()> {
    let (current, _) = noteboard_workspace::open_text_bounded(
        &expected.path, Some(expected.encoding()), Some(expected.raw_len()),
    ).map_err(|error| io::Error::other(error.to_string()))?;
    if expected.same_saved_version(&current) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "文件有新变化，请重新查看。"))
    }
}

fn write_conflict_copy(request: &CopyRequest) -> io::Result<()> {
    if request.path.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "第二份文件需要使用新文件名。"));
    }
    let source = request.kind.note().map(|format| linked_save::detached_copy(
        format, &request.owner, &request.path, &request.source, &request.image_folder,
    )).transpose()?;
    TextFile::create_new_as_encoding(&request.path, source.as_deref().unwrap_or(&request.source), request.encoding)?;
    Ok(())
}

pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

pub(crate) fn path_key(path: &Path) -> String {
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
        banner: Option<TabId>,
    }

    impl App for FinishProbe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(result) = self.completion.take() {
                self.desktop.finish_external_probe(result, ui);
            }
            if let Some(id) = self.banner {
                self.desktop.external_banner(ui, id);
            }
        }
    }

    #[test]
    fn external_notification_during_save_survives_completion_and_keeps_the_read_limit() {
        use crate::{palette::ThemeName, session::{SavedTab, View}};
        struct Poll(Desktop);
        impl App for Poll {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.poll_external(ui);
            }
        }

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("source.txt");
        fs::write(&path, "old").unwrap();
        let (file, text) = noteboard_workspace::open_text(&path).unwrap();
        let id = 8;
        let mut tab = Tab::named(id, SavedTab {
            path: file.path.clone(), view: View::Source, caret: 0, encoding: None,
            restored_draft: None, legacy_utf16: None,
        });
        tab.finish_open(file.clone(), text);
        let revision = Revision::of(&tab).unwrap();
        tab.ready_mut().unwrap().file = None;
        let mut app = Poll(Desktop::new(Vec::new(), false));
        app.0.tabs.push(tab);
        app.0.active = Some(id);
        app.0.saving.insert(id);
        let new = "external version";
        fs::write(&path, new).unwrap();
        app.0.external.notifications.lock().unwrap().paths.insert(path_key(&path), Clock::new(Instant::now()));
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 420., 1.).unwrap();
        context.frame(&mut target, &mut app);
        app.0.saving.remove(&id);
        app.0.external.saved(id);
        app.0.tab_mut(id).unwrap().ready_mut().unwrap().file = Some(file.clone());
        assert!(app.0.external.changed.contains_key(&id));

        let mut probe = Probe {
            tab: id, opened_at: file, revision, kind: FileKind::Source, encoding: None,
            threshold: 6, limit: 6, check_link: false, reload: None, adopt_link: None,
        };
        let result = read_probe(probe);
        assert!(matches!(result.result, Err(Issue::TooLarge { size }) if size == new.len() as u64));
        probe = result.probe;
        probe.limit = new.len() as u64;
        let result = read_probe(probe);
        assert!(result.result.is_ok_and(|opened| opened.source_snapshot().to_string() == new));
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
            banner: None,
        };
        for (new_edit, new_disk) in [(true, false), (false, true)] {
            let app = &mut frame.desktop;
            let revision = Revision::of(app.tab(id).unwrap()).unwrap();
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
                adopt_link: None,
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
                result: Ok(opened),
                native_source: None,
                linked: Ok(None),
            };
            frame.completion = Some(completion);
            context.frame(&mut target, &mut frame);
            let app = &frame.desktop;
            let tab = app.tab(id).unwrap();
            assert!(tab.dirty());
            assert_eq!(tab.ready().unwrap().source.text(), "new local");
            assert!(
                matches!(app.external.issues.get(&id), Some(Issue::Modified(disk))
                    if disk.version.same_saved_version(&version))
            );
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "newer disk");
    }

    #[test]
    fn external_comparison_freezes_the_observed_disk_and_invalidates_an_older_review() {
        use crate::{
            palette::ThemeName,
            session::{SavedTab, View},
        };
        use noteboard_workspace::open_text;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("conflict.txt");
        let id = 91;
        fs::write(&path, "opened").unwrap();
        let (original, source) = open_text(&path).unwrap();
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
        tab.finish_open(original.clone(), source);
        let loaded = tab.ready_mut().unwrap();
        loaded.source.replace(0..6, "当前草稿\r\n");
        let mut app = Desktop::new(Vec::new(), false);
        app.tabs.push(tab);
        app.active = Some(id);
        let mut harness = FinishProbe {
            desktop: app,
            completion: None,
            banner: Some(id),
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(640., 420., 1.).unwrap();

        for text in ["observed\r\ndisk", "newer disk"] {
            fs::write(&path, text).unwrap();
            let revision = Revision::of(harness.desktop.tab(id).unwrap()).unwrap();
            let probe = Probe {
                tab: id,
                opened_at: original.clone(),
                revision,
                kind: FileKind::Source,
                encoding: None,
                threshold: 4096,
                limit: 4096,
                check_link: false,
                reload: None,
                adopt_link: None,
            };
            let opened =
                OpenedTab::read(&path, probe.kind, None, 4096, Some(4096), |_, _| {}).unwrap();
            let disk_version = opened.file_version().clone();
            harness.completion = Some(Completion {
                probe,
                result: Ok(opened),
                native_source: None,
                linked: Ok(None),
            });
            context.frame(&mut target, &mut harness);
            if text.starts_with("observed") {
                fs::write(&path, "changed before opening comparison").unwrap();
            } else {
                assert!(harness.desktop.external_review_stale(ConflictTarget::Document(id), &disk_version));
            }
            let (_, disk, draft) = harness.desktop.prepare_external_comparison(ConflictTarget::Document(id)).unwrap();
            assert_eq!(disk.to_string(), text);
            assert_eq!(draft.to_string(), "当前草稿\r\n");
            assert!(!harness.desktop.external_review_stale(ConflictTarget::Document(id), &disk_version));
            let loaded = harness.desktop.tab(id).unwrap().ready().unwrap();
            assert!(!loaded.source.is_saved());
            assert_eq!(Revision::of(harness.desktop.tab(id).unwrap()), Some(revision));
            if text.starts_with("observed") {
                let accessible = context.accessibility();
                let bounds = accessible
                    .nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.label() == Some("查看变化")
                            && node.role() == cpui::accesskit::Role::Button)
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .unwrap();
                context.input.pointer = Some((
                    ((bounds.x0 + bounds.x1) / 2.0) as f32,
                    ((bounds.y0 + bounds.y1) / 2.0) as f32,
                ));
                context.input.pressed = true;
                context.input.down = true;
                context.frame(&mut target, &mut harness);
                context.input.released = true;
                context.input.down = false;
                context.frame(&mut target, &mut harness);
                assert!(matches!(
                    harness.desktop.active_tab().unwrap().content,
                    crate::tab::TabContent::Comparison(_)
                ));
                assert_eq!(
                    harness
                        .desktop
                        .tab(id)
                        .unwrap()
                        .ready()
                        .unwrap()
                        .source
                        .text(),
                    "当前草稿\r\n"
                );
            }
        }
    }
}
