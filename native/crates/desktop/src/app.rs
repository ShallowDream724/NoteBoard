use crate::{
    format::{FileFormat, FileKind},
    image_sources::ImageItem,
    linked_save::{self, LinkState, LinkedIssue, LinkedSaved, LinkedUpdate},
    palette::ThemeName,
    recovery::{Recovery, Reopen, Revision as RecoveryRevision},
    session::{SavedTab, Session, View},
    tab::{OpenedTab, Tab, TabContent, TabId, default_view},
    tree::Tree,
};
use cpui::{FileDialog, Ui, Waker};
use noteboard_workspace::{
    DirectoryEntry, Encoding, TextFile, file_key, list_directory_with_hidden,
    native_bundle::{RecoveryDiagnostic, coordinator},
    open_text, open_text_with_encoding,
    read::FileReadError,
};
use std::{
    collections::{HashMap, HashSet},
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

mod closing;
pub(crate) mod document_images;
#[cfg(windows)]
pub(crate) mod image_edit;
#[cfg(windows)]
pub(crate) mod export;
mod files;
pub(crate) mod file_drop;
pub(crate) mod home;
pub(crate) mod path_picker;
pub(crate) mod panes;
#[cfg(all(windows, test))]
#[path = "instance_app_tests.rs"]
mod instance_app_tests;
#[cfg(test)]
mod large_text_tests;
mod linked;
mod external;
pub(crate) use external::{ConflictTarget, path_key, same_path};
mod source_status;
pub(crate) mod windows;
pub(crate) use files::{EntryNameIntent, MOVE_FOLDER, RenameInput};
pub(crate) use source_status::EncodingAction;

pub(crate) const OPEN_FILES: &str = "open-files";
pub(crate) const OPEN_FOLDER: &str = "open-folder";
pub(crate) const SAVE_FILE: &str = "save-file";
pub(crate) const CLOSE_DIALOG: &str = "confirm-close";
pub(crate) const MIN_SIDEBAR_WIDTH: f32 = 180.0;
pub(crate) const MAX_SIDEBAR_WIDTH: f32 = 480.0;

pub(crate) struct Desktop {
    startup_paths: Option<Vec<PathBuf>>,
    startup_showcase: bool,
    #[cfg(all(test, windows))]
    instance: Option<crate::instance::Inbox>,
    window: Option<windows::Connection>,
    next_id: TabId,
    persist_session: bool,
    pub(super) recovery: Recovery,
    work: Sender<(Work, Waker)>,
    image_work: std::sync::OnceLock<Sender<(Work, Waker)>>,
    output: Sender<Completed>,
    completed: Receiver<Completed>,
    pub theme: ThemeName,
    pub preferences: crate::preferences::Preferences,
    pub caret_tip: crate::caret::Tip,
    pub navigation: crate::navigation::Navigator,
    pub home: home::Home,
    pub favorites: crate::favorites::Manager,
    pub reference: crate::reference::ReferencePane,
    pub panes: panes::Panes,
    soft_wrap: bool,
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
    pub tree: Tree,
    pub files: files::Files,
    pub drops: file_drop::Drops,
    pub sidebar_hidden: bool,
    pub sidebar_width: f32,
    pub status: Option<(String, bool)>,
    // A failed rich edit is only relevant to the document revision that rejected it.
    edit_issue: Option<(TabId, u64)>,
    pub focus_editor: bool,
    pub search: Search,
    pub line_input: Option<String>,
    pub focus_line_input: bool,
    pub pending_close: Option<closing::CloseReview>,
    closing_after_save: Option<closing::ClosingSave>,
    staging_close: Option<closing::StagingClose>,
    window_review: Vec<closing::DirtyDocument>,
    pub quitting: bool,
    pub saving: HashSet<TabId>,
    save_targets: HashMap<TabId, PathBuf>,
    save_revisions: HashMap<TabId, RecoveryRevision>,
    linked_saves: HashMap<TabId, TabId>,
    linked_issues: HashMap<TabId, LinkedIssue>,
    linked_prompt: Option<TabId>,
    observed_link_update: HashMap<TabId, LinkState>,
    external: external::External,
    pub save_dialog: Option<TabId>,
    save_dialog_encoding: Option<Encoding>,
    save_dialog_create_only: bool,
    pub source_formats: source_status::SourceFormats,
    #[cfg(windows)]
    pub html: crate::platform::HtmlPreview,
    #[cfg(windows)]
    pub web_menu_open: bool,
    #[cfg(windows)]
    pub specialties: crate::specialty::SpecialtyViews,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum CloseTarget {
    Tab(TabId),
    Window,
}

#[derive(Default)]
pub(crate) struct Search {
    pub open: bool,
    pub replace: bool,
    pub query: String,
    pub replacement: String,
    pub focus: bool,
    pub focused: bool,
    found: Option<(TabId, u64, Range<usize>, String)>,
}

enum Work {
    Recover,
    Read(ReadRequest),
    LayoutMarkdown(TabId, u64, ropey::Rope),
    Redecode(source_status::DecodeRequest),
    Directory(u64, Vec<PathBuf>, bool),
    Save(TabId, TextFile, String, Option<Encoding>, Option<LinkState>, Option<TextFile>, String),
    SaveAs(
        TabId,
        PathBuf,
        bool,
        String,
        Option<Encoding>,
        Option<PathBuf>,
        Option<LinkState>,
        String,
    ),
    Files(files::FileTask),
    ReadDropImages(file_drop::ImageDrop, Vec<ImageItem>, PathBuf),
}

struct ReadRequest {
    id: TabId,
    path: PathBuf,
    kind: FileKind,
    encoding: Option<Encoding>,
    threshold: u64,
    maximum: u64,
    inspect_link: bool,
    reopen: Option<Reopen>,
}

enum Completed {
    Recovery(Result<Vec<RecoveryDiagnostic>, String>),
    Read(ReadRequest, Result<(OpenedTab, io::Result<Option<LinkedUpdate>>), FileReadError>),
    LayoutMarkdown(TabId, u64, noteboard_document::Document),
    Redecode(source_status::DecodeRequest, io::Result<(TextFile, String)>),
    Directory(u64, PathBuf, io::Result<Vec<DirectoryEntry>>),
    Save(TabId, TextFile, Option<Encoding>, io::Result<Option<LinkedSaved>>),
    SaveAs(TabId, Option<Encoding>, io::Result<(TextFile, Option<LinkedSaved>)>),
    Files(files::FileResult),
    DownloadingImages,
    DropImages(file_drop::ImageDrop, Result<Vec<serde_json::Value>, String>),
}

impl Work {
    fn worker(output: Sender<Completed>) -> Sender<(Self, Waker)> {
        let (work, requests) = channel::<(Self, Waker)>();
        std::thread::spawn(move || {
            while let Ok((request, waker)) = requests.recv() {
                request.complete(&output, &waker);
            }
        });
        work
    }

    fn complete(self, output: &Sender<Completed>, waker: &Waker) {
        let result = match self {
            Self::Recover => Completed::Recovery(coordinator().recover()),
            Self::Read(request) => {
                let mut linked = Ok(None);
                if let Some(reopen) = &request.reopen {
                    let result = OpenedTab::read_recovery(
                        reopen, request.kind, request.threshold, request.maximum,
                    );
                    let result = Completed::Read(request, result.map(|opened| (opened, linked)));
                    if output.send(result).is_ok() {
                        waker.wake();
                    }
                    return;
                }
                let result = coordinator()
                    .ensure_recovered_before_read()
                    .map_err(FileReadError::Io)
                    .and_then(|_| OpenedTab::read(
                        &request.path, request.kind, request.encoding, request.threshold, Some(request.maximum),
                        |file, source| {
                            if request.inspect_link {
                                linked = linked_save::inspect(&file.path, source);
                            }
                        },
                    ));
                Completed::Read(request, result.map(|opened| (opened, linked)))
            }
            Self::LayoutMarkdown(id, revision, source) => {
                let document =
                    noteboard_document::Document::from_markdown_source(source.to_string());
                let _ = document.block_slice();
                Completed::LayoutMarkdown(id, revision, document)
            }
            Self::Redecode(request) => {
                let result = coordinator()
                    .ensure_recovered_before_read()
                    .map_err(io::Error::other)
                    .and_then(|_| open_text_with_encoding(&request.path, request.encoding));
                Completed::Redecode(request, result)
            }
            Self::Directory(generation, paths, show_hidden) => {
                for path in paths {
                    let listing = list_directory_with_hidden(&path, show_hidden);
                    if output
                        .send(Completed::Directory(generation, path, listing))
                        .is_err()
                    {
                        return;
                    }
                    waker.wake();
                }
                return;
            }
            Self::Save(id, original, source, encoding, state, approved, image_folder) => {
                let mut file = approved.unwrap_or_else(|| original.clone());
                let result = (|| {
                    let kind = FileFormat::for_path(&file.path).kind;
                    let prepared = kind.note().map(|format| document_images::prepare(format, &source, &file.path, &image_folder)).transpose()?.flatten();
                    let source = prepared.as_ref().map_or(source.as_str(), |prepared| prepared.content.as_str());
                    if kind == FileKind::NoteBoard
                        && let Some(paired) =
                            linked_save::save(&mut file, source, &[], state.as_ref(), false)?
                    {
                        return Ok(LinkedSaved::add_images(Some(paired), prepared));
                    }
                    let encoding = encoding.unwrap_or_else(|| file.encoding());
                    file.save_as_encoding(source, encoding)?;
                    Ok(LinkedSaved::add_images(None, prepared))
                })();
                Completed::Save(id, if result.is_ok() { file } else { original }, encoding, result)
            }
            Self::SaveAs(id, path, overwrite, source, encoding, owner, state, image_folder) => {
                let result = (|| {
                    let kind = FileFormat::for_path(&path).kind;
                    if kind == FileKind::NoteBoard && let Some(paired) =
                        linked_save::save_as(owner.as_deref(), &path, overwrite, &source, &[], state.as_ref(), &image_folder)?
                    {
                        return Ok((paired.0, Some(paired.1)));
                    }
                    let prepared = if kind == FileKind::Markdown {
                        document_images::prepare(noteboard_document::Format::Markdown, &source, &path, &image_folder)?
                    } else { None };
                    let source = prepared.as_ref().map_or(source.as_str(), |prepared| prepared.content.as_str());
                    let file = if overwrite {
                        let (mut file, _) = open_text(&path)?;
                        let encoding = encoding.unwrap_or_else(|| file.encoding());
                        file.save_as_encoding(source, encoding)?;
                        file
                    } else {
                        TextFile::create_new_as_encoding(
                            &path,
                            source,
                            encoding.unwrap_or(Encoding::Utf8),
                        )?
                    };
                    Ok((file, LinkedSaved::add_images(None, prepared)))
                })();
                Completed::SaveAs(id, encoding, result)
            }
            Self::Files(task) => {
                let Some(result) = task.complete() else {
                    return;
                };
                Completed::Files(result)
            }
            Self::ReadDropImages(target, items, directory) => {
                // Announce the batch when it starts, after earlier placements have completed.
                if items.iter().any(|item| matches!(item, ImageItem::Remote(_))) {
                    if output.send(Completed::DownloadingImages).is_err() {
                        return;
                    }
                    waker.wake();
                }
                Completed::DropImages(target, file_drop::read_images(items, &directory))
            }
        };
        if output.send(result).is_ok() {
            waker.wake();
        }
    }
}

impl Desktop {
    pub fn new(paths: Vec<PathBuf>, restore: bool) -> Self {
        let release = crate::release::startup(restore, paths.is_empty());
        let mut preferences = crate::preferences::Preferences::load();
        preferences.configure_updates(restore);
        let should_restore = restore && preferences.values().file.restore_session;
        let soft_wrap = preferences.values().editor.soft_wrap;
        let (mut session, mut status) = match should_restore.then(Session::load) {
            Some(Ok(session)) => (session, None),
            Some(Err(error)) => (
                Session::default(),
                Some((format!("无法恢复工作区：{error}"), true)),
            ),
            None => (Session::default(), None),
        };
        let mut recovery = if restore {
            match Recovery::open(&mut session) {
                Ok((recovery, errors)) => {
                    if errors != 0 {
                        status = Some((format!("{errors} 份恢复暂存无法读取，文件已保留。"), true));
                    }
                    recovery
                }
                Err(error) => {
                    status = Some((format!("无法打开恢复暂存：{error}"), true));
                    Recovery::default()
                }
            }
        } else {
            Recovery::default()
        };
        let mut next_id = 1;
        let mut active = None;
        let mut seen = HashSet::new();
        let tabs: Vec<_> = session
            .tabs
            .into_iter()
            .filter(|saved| seen.insert(saved.path.clone()))
            .map(|saved| {
                let id = next_id;
                next_id += 1;
                if Some(&saved.path) == session.active.as_ref() {
                    active = Some(id);
                }
                let original = recovery.claim(id, &saved.path);
                let managed = crate::recovery::managed(&saved.path);
                let mut tab = Tab::named(id, saved);
                if managed && let Some(draft) = &mut tab.restored_draft {
                    draft.original = original;
                    tab.title = format!("恢复 · {}", tab.title);
                }
                tab
            })
            .collect();
        let active = active.or_else(|| {
            session
                .active
                .as_ref()
                .and_then(|_| tabs.last().map(|tab| tab.id))
        });
        let (output, completed) = channel();
        let startup_showcase = !cfg!(test) && restore && paths.is_empty() && tabs.is_empty()
            && !release.upgraded()
            && session.root.is_none() && preferences.values().revision == 0
            && crate::rich::first_run_showcase();
        let mut desktop = Self {
            startup_paths: Some(paths),
            startup_showcase,
            #[cfg(all(test, windows))]
            instance: None,
            window: None,
            next_id,
            persist_session: restore,
            recovery,
            work: Work::worker(output.clone()),
            image_work: Default::default(),
            output,
            completed,
            theme: session.theme,
            preferences,
            caret_tip: crate::caret::Tip::default(),
            navigation: crate::navigation::Navigator::new(restore),
            home: home::Home::new(restore),
            favorites: crate::favorites::Manager::default(),
            reference: crate::reference::ReferencePane::default(),
            panes: panes::Panes::default(),
            soft_wrap,
            tabs,
            active,
            tree: Tree::new(session.root, session.expanded),
            files: files::Files::default(),
            drops: file_drop::Drops::default(),
            sidebar_hidden: session.sidebar_hidden,
            sidebar_width: session
                .sidebar_width
                .unwrap_or(260.0)
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
            status,
            edit_issue: None,
            focus_editor: false,
            search: Search::default(),
            line_input: None,
            focus_line_input: false,
            pending_close: None,
            closing_after_save: None,
            staging_close: None,
            window_review: Vec::new(),
            quitting: false,
            saving: HashSet::new(),
            save_targets: HashMap::new(),
            save_revisions: HashMap::new(),
            linked_saves: HashMap::new(),
            linked_issues: HashMap::new(),
            linked_prompt: None,
            observed_link_update: HashMap::new(),
            external: external::External::new(),
            save_dialog: None,
            save_dialog_encoding: None,
            save_dialog_create_only: false,
            source_formats: source_status::SourceFormats::default(),
            #[cfg(windows)]
            html: crate::platform::HtmlPreview::default(),
            #[cfg(windows)]
            web_menu_open: false,
            #[cfg(windows)]
            specialties: crate::specialty::SpecialtyViews::default(),
        };
        if release.show() {
            desktop.open_release();
        }
        desktop
    }

    pub(crate) fn open_release(&mut self) {
        let id = self.next_tab_id();
        self.tabs.push(Tab::release(id, crate::release::Page::new(self.active)));
        self.active = Some(id);
    }

    pub(crate) fn session_active_tab(&self) -> Option<&Tab> {
        let tab = self.active_tab()?;
        match &tab.content {
            TabContent::Release(page) => self.tab(page.previous?),
            _ => Some(tab),
        }
    }

    pub fn begin_frame(&mut self, ui: &mut Ui<'_>) {
        self.synchronize_panes();
        self.continue_pane_close(ui);
        self.update_editor_preferences();
        for completion in self.recovery.poll() {
            self.finish_recovery_write(completion, ui);
        }
        #[cfg(windows)]
        {
            let was_closing = self.specialties.closing_window;
            let ended = self.specialties.poll();
            for (id, path) in std::mem::take(&mut self.specialties.saved_paths) {
                if FileFormat::for_path(&path).kind == FileKind::Specialty
                    && let Some(tab) = self.tab_mut(id)
                    && tab.path.as_ref() != Some(&path)
                {
                    tab.relocate(path.clone());
                    self.navigation.remember(&path);
                    self.refresh_tree(ui);
                }
            }
            for (id, export) in ended {
                let preview_active = self.active == Some(id);
                let image = self.specialties.images.get(&id).cloned();
                let document_image = self.specialties.document_images.remove(&id);
                let expected = self.specialties.waiting_for == Some(id);
                let keep = (expected && self.specialties.closing_window || self.update_committing())
                    && self.tab(id).is_some_and(|tab| tab.path.is_some());
                if keep {
                    self.specialties.forget(id);
                } else if !self.specialties.errors.contains_key(&id) || expected {
                    self.close_unchecked(CloseTarget::Tab(id), ui);
                }
                if expected {
                    self.specialties.waiting_for = None;
                }
                if let Some(export) = export
                    && !was_closing
                {
                    let open = preview_active && crate::platform::is_foreground_window();
                    self.finish_export(export, open, ui);
                }
                if let Some(document_image) = document_image
                    && self.finish_document_image(document_image, ui)
                    && self.specialties.closing_window
                {
                    self.specialties.closing_window = false;
                    self.request_close(CloseTarget::Window, ui);
                }
                if let Some(path) = image
                    && !self.specialties.closing_window
                {
                    for tab in &mut self.tabs {
                        if tab.path.as_ref() == Some(&path)
                            && let Some(preview) = &mut tab.preview
                        {
                            preview.suspend();
                        }
                    }
                    self.refresh_tree(ui);
                }
            }
            if self.specialties.closing_window
                && self.specialties.waiting_for.is_none()
                && let Some(id) = self.specialties.first(self.active)
            {
                self.activate(id, ui);
                match self.specialties.request_close(id) {
                    Ok(true) => self.specialties.waiting_for = Some(id),
                    Ok(false) => self.close_unchecked(CloseTarget::Tab(id), ui),
                    Err(error) => {
                        self.specialties.closing_window = false;
                        self.report(error, true);
                    }
                }
            }
            if self.specialties.closing_window && !self.specialties.any() {
                self.quitting = true;
            }
            if was_closing && !self.specialties.closing_window {
                self.recovery.reset_retention();
                self.preferences.cancel_update_close();
            }
        }
        if let Some(paths) = self.startup_paths.take() {
            self.queue(Work::Recover, ui);
            self.refresh_tree(ui);
            self.open_paths(paths, ui);
            if let Some(id) = self.active {
                self.activate(id, ui);
            }
        }
        while let Ok(completed) = self.completed.try_recv() {
            match completed {
                Completed::Recovery(Ok(diagnostics)) => {
                    if let Some(diagnostic) = diagnostics.first() {
                        self.report(diagnostic.message.clone(), true);
                    } else if std::mem::take(&mut self.startup_showcase)
                        && self.tabs.is_empty() && self.active.is_none()
                    {
                        self.open_showcase(ui);
                    }
                }
                Completed::Recovery(Err(error)) => {
                    self.report(format!("无法恢复配对保存：{error}"), true)
                }
                Completed::Read(request, result) => {
                    self.finish_open_read(request, result);
                }
                Completed::LayoutMarkdown(id, revision, document) => {
                    if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                        loaded.finish_markdown_layout(revision, document);
                    }
                }
                Completed::Redecode(request, result) => self.finish_redecode(request, result),
                Completed::Directory(generation, path, entries) => {
                    if let Err(error) = self.tree.update(generation, &path, entries) {
                        self.report(format!("无法读取 {}：{error}", display_path(&path)), true);
                    }
                }
                Completed::Save(id, file, encoding, result) => {
                    if let Some(tab) = self.tab_mut(id) {
                        if result.is_ok() && encoding.is_some() {
                            tab.preferred_encoding = Some(file.encoding());
                        }
                        if let Some(loaded) = tab.ready_mut() {
                            loaded.file = Some(file);
                        }
                    }
                    self.finish_save(id, result, ui);
                }
                Completed::SaveAs(id, encoding, result) => match result {
                    Ok((mut file, linked)) => {
                        let path = file_key(&file.path).unwrap_or_else(|_| file.path.clone());
                        if let Some(tab) = self.tab_mut(id) {
                            if encoding.is_some() || tab.preferred_encoding.is_some() {
                                tab.preferred_encoding = Some(file.encoding());
                            }
                            file.path = path.clone();
                            tab.rename_from_save(path, file);
                        }
                        self.refresh_tree(ui);
                        self.finish_save(id, Ok(linked), ui);
                    }
                    Err(error) => self.finish_save(id, Err(error), ui),
                },
                Completed::Files(result) => self.finish_file_task(result, ui),
                Completed::DownloadingImages => self.report(file_drop::DOWNLOADING, false),
                Completed::DropImages(target, images) => self.finish_image_drop(target, images, ui),
            }
        }
        if let Some(id) = self.active
            && let Some(tab) = self.tab_mut(id).filter(|tab| tab.view == View::Note)
            && let Some((revision, source)) = tab.ready_mut().and_then(|loaded| loaded.request_markdown_layout())
        {
            self.queue(Work::LayoutMarkdown(id, revision, source), ui);
        }

        self.poll_external(ui);
        if let Some(paths) = ui.file_dialog_result(OPEN_FILES) {
            self.open_paths(paths.to_vec(), ui);
        }
        if let Some([folder]) = ui.file_dialog_result(OPEN_FOLDER) {
            self.open_folder(folder.clone(), ui);
        }
        if let Some(result) = ui.file_dialog_result(MOVE_FOLDER) {
            self.finish_move_prompt(result.first().cloned(), ui);
        }
        if let Some(paths) = ui.file_dialog_result(SAVE_FILE)
            && let Some(id) = self.save_dialog.take()
        {
            let encoding = self.save_dialog_encoding.take();
            let create_only = std::mem::take(&mut self.save_dialog_create_only);
            let target = paths.first().cloned();
            if let Some(path) = target {
                if !self.external_copy_selected(id, &path, ui)
                    && !self.save_text_to(id, Some(path), encoding, create_only, ui) {
                    self.cancel_close_save();
                }
            } else {
                self.cancel_external_copy(id);
                self.cancel_close_save();
            }
        }
        #[cfg(all(test, windows))]
        self.receive_file_launches(ui);
    }

    #[cfg(all(test, windows))]
    pub(crate) fn attach_instance(&mut self, inbox: crate::instance::Inbox) {
        self.instance = Some(inbox);
    }

    #[cfg(all(test, windows))]
    fn receive_file_launches(&mut self, ui: &mut Ui<'_>) {
        let Some(inbox) = &self.instance else {
            return;
        };
        #[cfg(windows)]
        inbox.remember_window();
        let ready = !self.files.busy
            && !self.quitting
            && self.pending_close.is_none()
            && self.save_dialog.is_none();
        let requests = inbox.take(ui.waker(), ready);
        if requests.is_empty() {
            return;
        }
        if let Some(hwnd) = crate::platform::window_handle() {
            crate::instance::raise_window(hwnd);
        }
        for paths in requests {
            self.open_paths(paths, ui);
        }
    }

    fn queue(&self, work: Work, ui: &Ui<'_>) {
        // A slow download must not hold up a save or opening another document.
        let queue = match &work {
            Work::ReadDropImages(..) => self.image_work.get_or_init(|| Work::worker(self.output.clone())),
            _ => &self.work,
        };
        let _ = queue.send((work, ui.waker()));
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.tab(id))
    }

    pub fn report(&mut self, message: impl Into<String>, error: bool) {
        self.edit_issue = None;
        self.status = Some((message.into(), error));
    }

    pub(crate) fn report_edit_issue(&mut self, id: TabId, message: String) {
        self.report(message, true);
        self.edit_issue = self.tab(id).and_then(Tab::ready).map(|tab| (id, tab.source.revision()));
    }

    pub(crate) fn clear_stale_edit_issue(&mut self) {
        if let Some((id, rev)) = self.edit_issue
            && (self.active != Some(id)
                || self.tab(id).and_then(Tab::ready).is_none_or(|tab| tab.source.revision() != rev))
        {
            self.status = None;
            self.edit_issue = None;
        }
    }

    pub fn prompt_files(&self, ui: &mut Ui<'_>, directory: &Path) {
        let dialog = FileDialog::open_files().title("打开文件").directory(directory);
        ui.show_file_dialog(OPEN_FILES, dialog);
    }

    pub fn prompt_folder(&self, ui: &mut Ui<'_>) {
        let mut dialog = FileDialog::open_folder().title("打开工作文件夹");
        if let Some(root) = &self.tree.root {
            dialog = dialog.directory(root);
        }
        ui.show_file_dialog(OPEN_FOLDER, dialog);
    }

    pub(crate) fn open_paths(&mut self, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        let mut last = None;
        for path in paths {
            if path.is_dir() {
                self.open_folder(path, ui);
            } else if let Some(id) = self.register_file(&path) {
                last = Some(id);
            }
        }
        if let Some(id) = last {
            self.ensure_open_file_root(id, ui);
            self.activate(id, ui);
        }
    }

    fn ensure_open_file_root(&mut self, id: TabId, ui: &mut Ui<'_>) {
        if self.tree.root.is_none()
            && let Some(parent) = self.tab(id).and_then(|tab| tab.path.as_deref()).and_then(Path::parent)
        {
            self.open_folder(parent.to_owned(), ui);
        }
    }

    pub(crate) fn browse_explorer_directory(&mut self, path: PathBuf, ui: &Ui<'_>) {
        if self.files.busy {
            return;
        }
        self.tree.reset(path);
        self.files.replace_selection(None);
        self.files.rename = None;
        self.refresh_tree(ui);
    }

    fn open_folder(&mut self, path: PathBuf, ui: &Ui<'_>) {
        if self.files.busy {
            self.report("正在处理文件操作。", false);
            return;
        }
        match file_key(&path) {
            Ok(canonical) => {
                if self.tree.root.as_ref() != Some(&canonical) {
                    self.remember_workspace();
                }
                self.home.opened_workspace(&canonical);
                self.tree.reset(canonical);
                self.files.replace_selection(None);
                self.sidebar_hidden = false;
                self.refresh_tree(ui);
            }
            Err(error) => self.report(format!("无法打开文件夹：{error}"), true),
        }
    }

    fn register_file(&mut self, path: &Path) -> Option<TabId> {
        if self.files.busy {
            self.report("正在处理文件操作。", false);
            return None;
        }
        let path = match file_key(path) {
            Ok(path) => path,
            Err(error) => {
                self.report(format!("无法打开 {}：{error}", display_path(path)), true);
                return None;
            }
        };
        if self.window.as_ref().is_some_and(|window| window.raise_owner(&path)) {
            return None;
        }
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| tab.path.as_ref() == Some(&path))
        {
            return Some(tab.id);
        }
        if let Some((&id, _)) = self
            .save_targets
            .iter()
            .find(|(_, target)| **target == path)
        {
            return Some(id);
        }
        let id = self.next_tab_id();
        let kind = FileFormat::for_path(&path).kind;
        self.tabs.push(Tab::named(
            id,
            SavedTab {
                path,
                view: self.open_view(kind),
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            },
        ));
        Some(id)
    }

    pub fn open_file(&mut self, path: &Path, ui: &Ui<'_>) {
        if let Some(id) = self.register_file(path) {
            self.activate(id, ui);
        }
    }

    pub(crate) fn open_comparison(&mut self, ui: &Ui<'_>) {
        let comparison = crate::text_diff::Comparison::new(self.preferences.values().editor.soft_wrap);
        self.push_comparison("文本对比".into(), comparison, ui);
    }

    pub(crate) fn open_external_text_comparison(
        &mut self,
        target: ConflictTarget,
        title: &str,
        disk: ropey::Rope,
        current: ropey::Rope,
        ui: &Ui<'_>,
    ) {
        let comparison = crate::text_diff::Comparison::frozen(
            target, self.external_comparison_path(target), disk, current,
            self.preferences.values().editor.soft_wrap,
        );
        if let Some(tab) = self.tabs.iter_mut().find(|tab|
            matches!(&tab.content, TabContent::Comparison(c) if c.external_target() == Some(target)))
        {
            let id = tab.id;
            tab.content = TabContent::Comparison(Box::new(comparison));
            self.activate(id, ui);
        } else {
            self.push_comparison(format!("查看变化 · {title}"), comparison, ui);
        }
    }

    fn push_comparison(&mut self, title: String, comparison: crate::text_diff::Comparison, ui: &Ui<'_>) {
        let id = self.next_tab_id();
        self.tabs.push(Tab::comparison(id, title, comparison));
        self.activate(id, ui);
    }

    pub fn activate(&mut self, id: TabId, ui: &Ui<'_>) {
        self.synchronize_panes();
        self.activate_in_group(self.activation_group(id), id, ui);
    }

    pub(crate) fn activate_in_group(&mut self, group: panes::GroupId, id: TabId, ui: &Ui<'_>) {
        if self.tab(id).is_none() {
            return;
        }
        #[cfg(windows)]
        if self.specialties.closing_window
            && self
                .specialties
                .waiting_for
                .is_some_and(|pending| pending != id)
        {
            self.specialties.closing_window = false;
            self.specialties.waiting_for = None;
        }
        let switching_group = self.panes.active != group;
        if self.active != Some(id) || switching_group {
            if !self.prepare_pane_change() {
                return;
            }
            let previous = self.active;
            if let Some(TabContent::Release(page)) = self.tab_mut(id).map(|tab| &mut tab.content) {
                page.previous = previous;
            }
            self.suspend_active_preview();
            self.search.found = None;
            if switching_group {
                self.search = Search::default();
            }
            self.status = None;
            let path = self.tab(id).and_then(|tab| tab.path.clone());
            if path != self.files.selected || self.files.multiple() {
                self.files.replace_selection(path.filter(|path| {
                    self.tree.root.as_ref().is_some_and(|root| path.starts_with(root))
                }));
                if let Some(path) = &self.files.selected {
                    if !self.tree.rows.iter().any(|row| &row.path == path) {
                        self.tree.reveal(path);
                        self.refresh_tree(ui);
                    }
                    self.tree.locate = Some(path.clone());
                }
            }
        }
        self.select_pane_tab(group, id);
        self.active = Some(id);
        self.focus_editor = !self.search.open;
        if self
            .tab(id)
            .is_some_and(|tab| tab.preview.is_none() && matches!(tab.content, TabContent::Dormant))
        {
            self.load_tab(id, None, ui);
        }
    }

    pub fn activate_next(&mut self, reverse: bool, ui: &Ui<'_>) {
        let group = self.panes.active;
        let tabs = self.panes.tabs(group);
        if let Some(index) = tabs.iter().position(|id| Some(*id) == self.active) {
            let count = tabs.len();
            let offset = if reverse { count - 1 } else { 1 };
            self.activate_in_group(group, tabs[(index + offset) % count], ui);
        } else if let Some(id) = if reverse { tabs.last() } else { tabs.first() }.copied() {
            self.activate_in_group(group, id, ui);
        }
    }

    pub fn show_home(&mut self) {
        if let Some(id) = self.active && !self.commit_editor_input(id) {
            return;
        }
        self.remember_workspace();
        self.suspend_active_preview();
        self.active = None;
        self.search = Search::default();
        self.status = None;
        self.focus_editor = false;
    }

    pub fn open_reference(&mut self, id: TabId, ui: &Ui<'_>) {
        let Some(tab) = self
            .tab(id)
            .filter(|tab| crate::reference::ReferencePane::supports(tab))
        else {
            return;
        };
        let needs_read = tab.preview.is_none() && matches!(tab.content, TabContent::Dormant);
        self.reference.open(id);
        if needs_read {
            self.load_tab(id, None, ui);
        }
    }

    fn suspend_active_preview(&mut self) {
        if let Some(previous) = self.active.and_then(|id| self.tab_mut(id)) {
            if let Some(preview) = &mut previous.preview {
                preview.suspend();
            }
            if let Some(delimited) = &mut previous.delimited {
                delimited.suspend();
            }
            if let Some(diagram) = previous.ready_mut().and_then(|loaded| loaded.diagram.as_mut()) {
                diagram.suspend();
            }
        }
    }

    fn update_editor_preferences(&mut self) {
        let soft_wrap = self.preferences.values().editor.soft_wrap;
        if soft_wrap != self.soft_wrap {
            self.soft_wrap = soft_wrap;
            for loaded in self.tabs.iter_mut().filter_map(Tab::ready_mut) {
                loaded.source.set_soft_wrap(soft_wrap);
                if let Some(block) = &mut loaded.block {
                    block.source.set_soft_wrap(soft_wrap);
                }
            }
        }
    }

    pub fn load_tab(&mut self, id: TabId, encoding: Option<Encoding>, ui: &Ui<'_>) {
        self.load_tab_bounded(id, encoding, None, ui);
    }

    pub fn approve_large_file(&mut self, id: TabId, ui: &Ui<'_>) {
        if let Some(TabContent::LargeFile { size, encoding }) = self.tab(id).map(|tab| &tab.content) {
            self.load_tab_bounded(id, *encoding, Some(*size), ui);
        }
    }

    fn load_tab_bounded(&mut self, id: TabId, encoding: Option<Encoding>, approved: Option<u64>, ui: &Ui<'_>) {
        if self.files.busy {
            return;
        }
        let threshold = self.large_file_threshold();
        let reopen = self.tab(id).filter(|tab| tab.restored_draft.is_some())
            .and_then(|_| self.recovery.reopen(id));
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.parked || tab.format.kind == FileKind::Specialty {
            return;
        }
        if let (Some(draft), Some(reopen)) = (&mut tab.restored_draft, &reopen) {
            draft.source = reopen.body.clone();
        }
        let Some(path) = tab.path.clone().or_else(|| {
            tab.restored_draft
                .as_ref()
                .map(|draft| draft.source.clone())
        }) else {
            return;
        };
        if encoding.is_none()
            && let Some(preview) = crate::file_preview::FilePreview::open(&path)
        {
            tab.preview = Some(preview);
        } else if tab.format.kind != FileKind::External {
            let request = ReadRequest {
                id, path,
                kind: tab.format.kind,
                // Managed snapshots use their own UTF-8 reader. A legacy staging
                // file keeps its own detected encoding and original save preference.
                encoding: encoding.or(if tab.restored_draft.is_none() { tab.preferred_encoding } else { None }),
                threshold,
                maximum: approved.unwrap_or(threshold).max(threshold),
                inspect_link: tab.restored_draft.is_none(),
                reopen,
            };
            tab.content = TabContent::Loading;
            self.queue(Work::Read(request), ui);
        }
    }

    fn large_file_threshold(&self) -> u64 {
        let configured = self.preferences.values().file.large_file_confirm_mb;
        u64::from(if configured == 0 { 50 } else { configured }) * 1024 * 1024
    }

    fn finish_open_read(
        &mut self,
        request: ReadRequest,
        result: Result<(OpenedTab, io::Result<Option<LinkedUpdate>>), FileReadError>,
    ) {
        let id = request.id;
        if !self.tab(id).is_some_and(|tab| {
            !tab.parked && tab.format.kind == request.kind
                && matches!(tab.content, TabContent::Loading)
                && tab.path.as_ref().or_else(|| tab.restored_draft.as_ref().map(|draft| &draft.source))
                    == Some(&request.path)
        }) {
            return;
        }
        let soft_wrap = self.soft_wrap;
        self.preferences.forget_autosave(id);
        self.clear_link_issue(id);
        self.observed_link_update.remove(&id);
        let tab = self.tab_mut(id).expect("read request still owns tab");
        match result {
            Ok((opened, linked)) => {
                if tab.restored_draft.is_none() {
                    tab.preferred_encoding = request.encoding;
                }
                tab.install(opened);
                if let Some(loaded) = tab.ready_mut() {
                    loaded.source.set_soft_wrap(soft_wrap);
                    if let Some(ending) = request.reopen.as_ref().and_then(|reopen| reopen.ending) {
                        loaded.source.convert_line_ending(ending);
                    }
                }
                if self.active == Some(id) {
                    self.focus_editor = !self.files.focused;
                }
                self.finish_linked_open(id, linked);
            }
            Err(FileReadError::SizeLimitExceeded { size }) => {
                tab.content = TabContent::LargeFile { size, encoding: request.encoding };
            }
            Err(error) => tab.content = TabContent::Failed(error.to_string()),
        }
    }

    fn open_view(&self, kind: FileKind) -> View {
        if kind.note().is_some() && self.preferences.values().editor.default_view_mode == "source" {
            View::Source
        } else {
            default_view(kind)
        }
    }

    pub fn new_tab(&mut self, kind: FileKind, ui: &Ui<'_>) {
        let id = self.next_tab_id();
        let mut tab = Tab::draft(id, FileFormat::draft(kind));
        tab.view = self.open_view(kind);
        if let Some(loaded) = tab.ready_mut() {
            loaded.source.set_soft_wrap(self.soft_wrap);
        }
        self.tabs.push(tab);
        self.activate(id, ui);
    }

    #[cfg(windows)]
    pub(crate) fn edit_image(&mut self, id: TabId, ui: &Ui<'_>) {
        if self.files.busy || self.saving.contains(&id) {
            return;
        }
        let Some(tab) = self.tab(id).filter(|tab| {
            tab.preview
                .as_ref()
                .is_some_and(|preview| preview.can_edit_image())
        }) else {
            return;
        };
        let Some(path) = tab.path.clone() else { return };
        if let Some(existing) = self
            .specialties
            .images
            .iter()
            .find_map(|(&id, image)| (image == &path).then_some(id))
        {
            self.activate(existing, ui);
            return;
        }
        let title = tab.title.clone();
        let frame = tab.preview.as_ref().and_then(|image| image.image_frame());
        let editor_id = self.next_tab_id();
        self.tabs.push(Tab::image_editor(editor_id, &title));
        self.specialties.stage_image(editor_id, frame);
        self.specialties.images.insert(editor_id, path);
        self.activate(editor_id, ui);
    }

    pub fn toggle_folder(&mut self, path: PathBuf, ui: &Ui<'_>) {
        if self.tree.toggle(&path) {
            self.queue(Work::Directory(self.tree.generation, vec![path], self.tree.show_hidden), ui);
        }
    }

    pub fn refresh_tree(&self, ui: &Ui<'_>) {
        let paths = self.tree.paths();
        if !paths.is_empty() {
            self.queue(Work::Directory(self.tree.generation, paths, self.tree.show_hidden), ui);
        }
    }

    pub fn set_view(&mut self, view: View) {
        let Some(id) = self.active else { return };
        if self.saving.contains(&id) || !self.commit_editor_input(id) {
            return;
        }
        let Some(tab) = self.tab_mut(id) else { return };
        let previous_view = tab.view;
        if previous_view == View::Delimited
            && view != View::Delimited
            && let Some(preview) = &mut tab.delimited
        {
            preview.suspend();
        }
        if let Some(loaded) = tab.ready_mut()
            && let Some(note) = &mut loaded.note
        {
            match (previous_view, view) {
                (View::Source, View::Note) => note.view.align_mode(loaded.source.mode_position()),
                (View::Note, View::Source) => {
                    if let Some(at) = note.view.mode_position(&note.document) {
                        loaded.source.align_mode(at);
                    }
                }
                _ => {}
            }
        }
        tab.view = view;
        self.focus_editor = view == View::Source || (previous_view == View::Source && view == View::Note);
        if view != View::Source {
            self.search.open = false;
        }
    }

    pub fn toggle_view(&mut self) {
        if let Some(id) = self.active
            && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
            && let Some(diagram) = &mut loaded.diagram
        {
            let mode = diagram.mode.next();
            self.set_diagram_control(id, crate::diagram_editor::Control::Mode(mode));
            return;
        }
        if let Some(id) = self.active
            && let Some(preview) = self.tab_mut(id).and_then(|tab| tab.preview.as_mut())
            && preview.toggle_svg_source()
        {
            return;
        }
        if let Some(tab) = self.active_tab() {
            match (tab.view, default_view(tab.format.kind)) {
                (View::Source, view) if view != View::Source => self.set_view(view),
                (View::Note | View::Html | View::Delimited, _) => self.set_view(View::Source),
                _ => {}
            }
        }
    }

    pub fn save(&mut self, id: TabId, target: Option<PathBuf>, ui: &mut Ui<'_>) -> bool {
        self.commit_editor_input(id) && self.save_committed_revision(id, target, ui)
    }

    pub(crate) fn save_committed_revision(&mut self, id: TabId, target: Option<PathBuf>, ui: &mut Ui<'_>) -> bool {
        if self.tab(id).is_some_and(Tab::pending_annotation) {
            self.report("请先保存或取消说明草稿。", false);
            return false;
        }
        self.save_text_with_encoding(id, target, None, ui)
    }

    fn commit_editor_input(&mut self, id: TabId) -> bool {
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {return true;};
        if let Err(error) = loaded.finish_block_edit() {
            self.report(error, true);
            return false;
        }
        if let Some(action) = loaded.note.as_ref().and_then(|note| note.view.finish_numbering_preview(note.document.revision()))
            && let Err(error) = crate::rich::handle_rich_action(loaded, action)
        {
            self.report(error, true);
            return false;
        }
        true
    }

    fn save_text_with_encoding(
        &mut self,
        id: TabId,
        target: Option<PathBuf>,
        encoding: Option<Encoding>,
        ui: &mut Ui<'_>,
    ) -> bool {
        self.save_text_to(id, target, encoding, false, ui)
    }

    fn save_text_to(
        &mut self,
        id: TabId,
        target: Option<PathBuf>,
        mut encoding: Option<Encoding>,
        create_only: bool,
        ui: &mut Ui<'_>,
    ) -> bool {
        if self.files.busy || self.saving.contains(&id) {
            return false;
        }
        let Some(tab) = self.tab(id) else {
            return false;
        };
        if tab.parked {
            return false;
        }
        if tab.restored_draft.is_some() && encoding.is_none() {
            encoding = tab.preferred_encoding;
        }
        if tab.format.kind == FileKind::NoteBoard {
            if encoding.is_some_and(|encoding| encoding != Encoding::Utf8) {
                self.report("NoteBoard 文档以 UTF-8 保存。", true);
                return false;
            }
            encoding = Some(Encoding::Utf8);
        }
        let deleted = self.external.is_deleted(id);
        let protect_original = deleted || create_only;
        let mut target = target.filter(|target| protect_original || tab.path.as_deref() != Some(target));
        if let Some(path) = &mut target {
            let original_kind = tab.format.kind;
            if path.extension().is_none() && original_kind != FileKind::Source {
                let extension = if original_kind == FileKind::Delimited {
                    Path::new(&tab.title)
                        .extension()
                        .unwrap_or_else(|| original_kind.extension().as_ref())
                } else {
                    original_kind.extension().as_ref()
                };
                path.set_extension(extension);
            }
            *path = match tab.path.as_ref().filter(|origin| {
                protect_original && external::same_path(path, origin)
            }) {
                Some(origin) => origin.clone(),
                None => file_key(path).unwrap_or_else(|_| path.clone()),
            };
            if self
                .tabs
                .iter()
                .filter_map(|tab| tab.restored_draft.as_ref())
                .any(|draft| {
                    file_key(&draft.source).unwrap_or_else(|_| draft.source.clone()) == *path
                })
            {
                self.report("请选择保存恢复文档的目标文件。", true);
                return false;
            }
            let next_kind = FileFormat::for_path(path).kind;
            if (original_kind == FileKind::NoteBoard) != (next_kind == FileKind::NoteBoard)
                || next_kind == FileKind::External
            {
                self.report("请选择与当前文档格式兼容的文件名。", true);
                return false;
            }
            if self
                .tabs
                .iter()
                .any(|tab| tab.id != id && tab.path.as_ref() == Some(path))
            {
                self.report("该文件已在另一个标签打开。", true);
                return false;
            }
            if self.save_targets.values().any(|target| target == path) {
                self.report("此路径已有保存操作在进行。", true);
                return false;
            }
            if self.window.as_ref().is_some_and(|window| window.owned_elsewhere(path, false)) {
                self.report("该文件已在另一个窗口打开。", true);
                return false;
            }
        }
        if !protect_original && target
            .as_ref()
            .is_some_and(|path| Some(path) == tab.path.as_ref())
        {
            target = None;
        }
        if target.is_none() && (tab.path.is_none() || deleted) {
            return self.prompt_save_as_encoded(id, encoding, ui);
        }
        if target.is_none() && (self.external.blocks_save(id) || self.linked_issues.contains_key(&id)) {
            if !self.review_external_conflict(id, ui) {
                self.report("文件已被外部修改，请先查看变化。", true);
            }
            return false;
        }
        let title = tab.title.clone();
        let recreate = protect_original && target.as_ref() == tab.path.as_ref();
        let owner = tab
            .resource_path()
            .map(Path::to_owned)
            .filter(|_| tab.format.kind == FileKind::NoteBoard);
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
            return false;
        };
        let source = match loaded.save_text() {
            Ok(source) => source,
            Err(error) => {
                loaded.save_error = Some(error.clone());
                self.report(format!("无法保存 {title}：{error}"), true);
                return false;
            }
        };
        let state = loaded.source.link_state().cloned().or_else(|| {
            self.observed_link_update.get(&id).and_then(LinkState::undone)
        });
        let associated = match owner
            .as_deref()
            .filter(|_| state != Some(LinkState::Unlinked))
            .map(|path| linked_save::linked_path(path, &source))
            .transpose()
        {
            Ok(path) => path.flatten(),
            Err(error) => {
                self.report(format!("无法保存 {title}：{error}"), true);
                return false;
            }
        };
        if associated.as_ref().is_some_and(|path| {
            self.window.as_ref().is_some_and(|window| window.owned_elsewhere(path, false))
        }) {
            self.report("关联 Markdown 正在其他窗口打开。", true);
            return false;
        }
        let sibling = self.tabs.iter().find(|tab| {
            tab.id != id
                && associated
                    .as_ref()
                    .is_some_and(|path| tab.path.as_ref() == Some(path))
        });
        if sibling.is_some_and(|tab| {
            tab.dirty() || self.saving.contains(&tab.id)
                || tab.ready().is_some_and(|loaded| loaded.source.is_composing())
        }) {
            self.report(
                "关联 Markdown 有未保存的修改或正在保存，请先处理该标签。",
                true,
            );
            return false;
        }
        let sibling = sibling.map(|tab| tab.id);
        let image_folder = self.preferences.values().file.image_dir_name.clone();
        let work = if let Some(path) = target {
            let overwrite = !recreate && path.is_file();
            self.save_targets.insert(id, path.clone());
            Work::SaveAs(id, path, overwrite, source, encoding, owner, state, image_folder)
        } else if let Some(file) = self
            .tab_mut(id)
            .and_then(Tab::ready_mut)
            .and_then(|loaded| loaded.file.take())
        {
            let approved = self.external.overwrite(id);
            Work::Save(id, file, source, encoding, state, approved, image_folder)
        } else {
            return false;
        };
        if let Some(revision) = self.tab(id).and_then(RecoveryRevision::of) {
            self.save_revisions.insert(id, revision);
        }
        self.saving.insert(id);
        if let Some(sibling) = sibling {
            self.saving.insert(sibling);
            self.linked_saves.insert(id, sibling);
        }
        self.status = None;
        self.queue(work, ui);
        true
    }

    pub fn prompt_save_as(&mut self, id: TabId, ui: &mut Ui<'_>) -> bool {
        self.prompt_save_as_encoded(id, None, ui)
    }

    fn prompt_save_as_encoded(
        &mut self,
        id: TabId,
        encoding: Option<Encoding>,
        ui: &mut Ui<'_>,
    ) -> bool {
        if self.files.busy || self.saving.contains(&id) || self.save_dialog.is_some() {
            return false;
        }
        let Some(tab) = self
            .tab(id)
            .filter(|tab| !tab.parked && tab.ready().is_some())
        else {
            return false;
        };
        let mut dialog = FileDialog::save_file()
            .title("另存为")
            .file_name(&tab.title);
        dialog = match tab.format.kind {
            FileKind::NoteBoard => dialog.filter("NoteBoard", &["nb", "nbdoc"]),
            FileKind::Markdown => dialog.filter("Markdown", &["md", "markdown"]),
            FileKind::Html => dialog.filter("HTML", &["html", "htm"]),
            FileKind::Delimited => dialog.filter("CSV / TSV", &["csv", "tsv", "tab"]),
            _ => dialog,
        };
        if let Some(parent) = tab
            .path
            .as_deref()
            .and_then(Path::parent)
            .or(self.tree.root.as_deref())
        {
            dialog = dialog.directory(parent);
        }
        self.save_dialog = Some(id);
        self.save_dialog_encoding = encoding;
        self.save_dialog_create_only = self.external.is_deleted(id);
        ui.show_file_dialog(SAVE_FILE, dialog);
        true
    }

    fn finish_save(&mut self, id: TabId, result: io::Result<Option<LinkedSaved>>, ui: &mut Ui<'_>) {
        self.saving.remove(&id);
        self.save_targets.remove(&id);
        if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
            loaded.save_error = result.as_ref().err().map(ToString::to_string);
        }
        let saved = self.save_revisions.remove(&id);
        let unchanged = saved.is_none_or(|revision| {
            self.tab(id).and_then(RecoveryRevision::of) == Some(revision)
        });
        if let Some(sibling) = self.linked_saves.remove(&id) {
            self.saving.remove(&sibling);
        }
        match result {
            Ok(mut linked) => {
                self.external.saved(id);
                self.clear_link_issue(id);
                self.observed_link_update.remove(&id);
                if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                    loaded.linked_path = linked.as_ref().and_then(|saved| saved.markdown_path.clone());
                }
                let mut merged_blocks = 0;
                if unchanged && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                    if let Some(saved) = &mut linked {
                        if let Some(rebase) = saved.rebase.take() {
                            loaded.source.adopt_rebased_source(rebase);
                        }
                        loaded.source.adopt_saved_images(&saved.images);
                    }
                    if let Some(update) = linked.as_mut().and_then(|saved| saved.update.take()) {
                        merged_blocks = update.changed_blocks;
                        loaded.source.apply_linked_update(update);
                    }
                    if let (Some(linked), Some(note)) = (&linked, &mut loaded.note) {
                        note.document.adopt_saved_disk(&linked.native_disk);
                    }
                    loaded.mark_saved();
                }
                if !unchanged && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                    // The disk now holds the earlier save. Even an undo to the
                    // former baseline must remain dirty against that write.
                    loaded.source.invalidate_saved_snapshot();
                }
                let cleanup_error = if unchanged {
                    self.recovery.close(id, false).err()
                } else {
                    None
                };
                if let Some(path) = linked.and_then(|saved| saved.markdown_path)
                    && let Some(sibling) = self
                        .tabs
                        .iter()
                        .find(|tab| {
                            tab.id != id
                                && tab.path.as_ref() == Some(&path)
                                && tab.ready().is_some()
                                && !tab.dirty()
                                && !self.saving.contains(&tab.id)
                        })
                        .map(|tab| tab.id)
                {
                    self.external.refresh_saved_peer(sibling);
                }
                if let Some(error) = cleanup_error {
                    self.report(format!("已保存，无法清理恢复副本：{error}"), true);
                } else if !unchanged {
                    self.report("已保存先前版本，当前修改仍待保存。", false);
                } else if merged_blocks > 0 {
                    self.report(format!("已合并并保存关联 Markdown 的 {merged_blocks} 处修改。"), false);
                } else {
                    self.report("已保存", false);
                }
                if !self.resume_close_save(id, ui) && self.active == Some(id) {
                    self.focus_editor = true;
                }
            }
            Err(error) => {
                self.external.save_failed(id, &error);
                let name = self.tab(id).map_or("", |tab| tab.title.as_str());
                self.report(format!("无法保存 {name}：{error}"), true);
                self.observe_link_error(id, &error);
                self.cancel_close_save();
            }
        }
    }

    fn close_unchecked(&mut self, target: CloseTarget, ui: &Ui<'_>) {
        match target {
            CloseTarget::Tab(id) => {
                #[cfg(windows)]
                let print_origin = {
                    let origin = self.specialties.prints.get(&id).map(|print| print.origin);
                    match self.specialties.request_close(id) {
                        Ok(true) => {
                            if origin.is_none() {
                                self.activate(id, ui);
                            }
                            return;
                        }
                        Err(error) => {
                            self.report(error, true);
                            return;
                        }
                        Ok(false) => self.specialties.forget(id),
                    }
                    origin.filter(|origin| self.panes.tabs(self.panes.active).contains(origin))
                };
                #[cfg(not(windows))]
                let print_origin: Option<TabId> = None;
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    let tab = self.tabs.remove(index);
                    self.external.forget(id);
                    let unread = tab.restored_draft.is_some() && tab.ready().is_none();
                    if let Err(error) = self.recovery.close(id, unread) {
                        self.report(format!("无法清理恢复副本：{error}"), true);
                    }
                    self.clear_link_issue(id);
                    self.observed_link_update.remove(&id);
                    self.reference.forget(id);
                    self.panes.forget(id);
                    self.preferences.forget_autosave(id);
                    if self.active == Some(id) {
                        self.active = None;
                        let next = match tab.content {
                            TabContent::Release(page) => page.previous,
                            _ => print_origin.or_else(|| self.panes.selected(self.panes.active))
                                .or_else(|| self.tabs.get(index).or_else(|| self.tabs.last()).map(|tab| tab.id)),
                        };
                        if let Some(next) = next {
                            self.activate(next, ui);
                        }
                    }
                }
            }
            CloseTarget::Window => {
                #[cfg(windows)]
                if self.specialties.any() {
                    self.specialties.closing_window = true;
                    ui.waker().wake();
                    return;
                }
                self.quitting = true;
            }
        }
    }

    pub fn write_session(&mut self) {
        self.remember_workspace();
        for tab in &self.tabs {
            let unread = tab.restored_draft.is_some() && tab.ready().is_none();
            if let Err(error) = self.recovery.close(tab.id, unread) {
                eprintln!("无法清理恢复副本：{error}");
            }
        }
        if !self.persist_session || !self.preferences.values().file.restore_session {
            return;
        }
        let session = Session {
            root: self.tree.root.clone(),
            expanded: self.tree.paths(),
            tabs: self.tabs.iter().filter_map(Tab::saved_tab).collect(),
            active: self
                .session_active_tab()
                .filter(|tab| !tab.parked)
                .and_then(Tab::session_path),
            theme: self.theme,
            sidebar_hidden: self.sidebar_hidden,
            sidebar_width: Some(self.sidebar_width),
        };
        if let Err(error) = session.save() {
            eprintln!("无法保存 NoteBoard 工作区状态：{error}");
        }
    }

    pub fn editor_history(&mut self, redo: bool) {
        let Some(id) = self.active else { return };
        if self.saving.contains(&id) {
            return;
        }
        if let Some(loaded) = self
            .tab_mut(id)
            .filter(|tab| !tab.parked)
            .and_then(Tab::ready_mut)
        {
            loaded.replay_editor_history(redo);
        }
    }

    pub fn open_search(&mut self, replace: bool) {
        if !replace
            && let Some(id) = self.active
            && let Some(note) = self
                .tab_mut(id)
                .filter(|tab| tab.view == View::Note && !tab.parked)
                .and_then(Tab::ready_mut)
                .and_then(|loaded| loaded.note.as_mut())
        {
            note.view.open_find();
            return;
        }
        if self
            .active_tab()
            .is_some_and(|tab| !tab.parked && tab.ready().is_some())
        {
            self.set_view(View::Source);
            if let Some(diagram) = self.active.and_then(|id| self.tab_mut(id)).and_then(Tab::ready_mut)
                .and_then(|loaded| loaded.diagram.as_deref_mut()) {
                diagram.reveal_source();
            }
            self.search.open = true;
            self.search.replace = replace;
            self.search.focus = true;
            self.focus_editor = false;
        }
    }

    pub fn open_line_input(&mut self) {
        if let Some(tab) = self.active_tab().filter(|tab| tab.view == View::Source)
            && let Some(loaded) = tab.ready()
        {
            self.line_input = Some(loaded.source.position().0.to_string());
            self.focus_line_input = true;
        }
    }

    pub fn go_to_line(&mut self, line: usize) {
        if let Some(id) = self.active
            && let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
        {
            if let Some(diagram) = &mut loaded.diagram { diagram.reveal_source(); }
            loaded.source.goto_line(line.max(1));
            self.focus_editor = true;
        }
    }

    pub(crate) fn set_diagram_control(&mut self, id: TabId, control: crate::diagram_editor::Control) {
        if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
            && let Some(diagram) = &mut loaded.diagram
        {
            diagram.apply(control, &mut loaded.source);
            self.focus_editor = diagram.mode != crate::diagram_editor::Mode::Preview;
            if !self.focus_editor { self.search.open = false; }
        }
    }

    pub fn find(&mut self, backwards: bool) -> bool {
        let Some(id) = self.active else { return false };
        let query = self.search.query.clone();
        if query.is_empty() {
            return false;
        }
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
            return false;
        };
        if loaded.source.find(&query, backwards) {
            let found = (
                id,
                loaded.source.revision(),
                loaded.source.selection(),
                query,
            );
            self.search.found = Some(found);
            self.status = None;
            true
        } else {
            self.search.found = None;
            self.report("未找到匹配项", false);
            false
        }
    }

    pub fn replace_one(&mut self) {
        let Some(id) = self.active else { return };
        if self.saving.contains(&id) {
            return;
        }
        let Some((found_id, revision, range, query)) = self.search.found.take() else {
            self.find(false);
            return;
        };
        let replacement = self.search.replacement.clone();
        let same_query = self.search.query == query;
        if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut)
            && same_query
            && found_id == id
            && revision == loaded.source.revision()
            && loaded.source.selection() == range
        {
            loaded.source.replace(range, &replacement);
        }
        self.find(false);
    }

    pub fn replace_all(&mut self) {
        let Some(id) = self.active else { return };
        if !self.can_edit_source_format(id, true) {
            return;
        }
        let query = self.search.query.clone();
        let replacement = self.search.replacement.clone();
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else { return };
        let count = loaded.source.replace_all(&query, &replacement);
        self.search.found = None;
        if count == 0 {
            self.report("未找到匹配项", false);
        } else {
            self.report(format!("已替换 {count} 处"), false);
        }
    }
}

pub(crate) fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
