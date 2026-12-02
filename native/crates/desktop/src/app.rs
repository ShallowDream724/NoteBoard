use crate::{
    format::{FileFormat, FileKind},
    linked_save::{self, LinkedSaved},
    palette::ThemeName,
    session::{SavedTab, Session, View},
    tab::{Tab, TabContent, TabId, default_view},
    tree::Tree,
};
use cpui::{FileDialog, Ui, Waker};
use noteboard_workspace::{
    DirectoryEntry, Encoding, TextFile, file_key, list_directory,
    native_bundle::{RecoveryDiagnostic, coordinator},
    open_text, open_text_with_encoding,
};
use std::{
    collections::{HashMap, HashSet},
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

mod files;
#[cfg(all(windows, test))]
#[path = "instance_app_tests.rs"]
mod instance_app_tests;
mod source_status;
pub(crate) use files::{MOVE_FOLDER, RenameInput};
pub(crate) use source_status::EncodingAction;

pub(crate) const OPEN_FILES: &str = "open-files";
pub(crate) const OPEN_FOLDER: &str = "open-folder";
pub(crate) const SAVE_FILE: &str = "save-file";
pub(crate) const CLOSE_DIALOG: &str = "confirm-close";
const MIN_SIDEBAR_WIDTH: f32 = 168.0;
const MAX_SIDEBAR_WIDTH: f32 = 420.0;

pub(crate) struct Desktop {
    startup_paths: Option<Vec<PathBuf>>,
    instance: Option<crate::instance::Inbox>,
    next_id: TabId,
    persist_session: bool,
    work: Sender<(Work, Waker)>,
    completed: Receiver<Completed>,
    pub theme: ThemeName,
    pub preferences: crate::preferences::Preferences,
    pub reference: crate::reference::ReferencePane,
    soft_wrap: bool,
    pub tabs: Vec<Tab>,
    pub active: Option<TabId>,
    pub tree: Tree,
    pub files: files::Files,
    pub sidebar_hidden: bool,
    pub sidebar_width: f32,
    pub status: Option<(String, bool)>,
    pub focus_editor: bool,
    pub search: Search,
    pub line_input: Option<String>,
    pub focus_line_input: bool,
    pub pending_close: Option<CloseTarget>,
    closing_after_save: Option<CloseTarget>,
    pub quitting: bool,
    pub saving: HashSet<TabId>,
    save_targets: HashMap<TabId, PathBuf>,
    linked_saves: HashMap<TabId, TabId>,
    pub save_dialog: Option<TabId>,
    save_dialog_encoding: Option<Encoding>,
    pub source_formats: source_status::SourceFormats,
    #[cfg(windows)]
    pub html: crate::platform::HtmlPreview,
    #[cfg(windows)]
    pub specialties: crate::specialty::SpecialtyViews,
}

#[derive(Clone, Copy)]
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
    Read(TabId, PathBuf, Option<Encoding>),
    Redecode(source_status::DecodeRequest),
    Directory(u64, Vec<PathBuf>),
    Save(TabId, TextFile, String, Option<Encoding>),
    SaveAs(
        TabId,
        PathBuf,
        bool,
        String,
        Option<Encoding>,
        Option<PathBuf>,
    ),
    Files(files::FileTask),
}

enum Completed {
    Recovery(Result<Vec<RecoveryDiagnostic>, String>),
    Read(TabId, io::Result<(TextFile, String)>),
    Redecode(source_status::DecodeRequest, io::Result<(TextFile, String)>),
    Directory(u64, PathBuf, io::Result<Vec<DirectoryEntry>>),
    Save(TabId, TextFile, io::Result<Option<LinkedSaved>>),
    SaveAs(TabId, io::Result<(TextFile, Option<LinkedSaved>)>),
    Files(files::FileResult),
}

impl Work {
    fn complete(self, output: &Sender<Completed>, waker: &Waker) {
        let result = match self {
            Self::Recover => Completed::Recovery(coordinator().recover()),
            Self::Read(id, path, encoding) => Completed::Read(
                id,
                coordinator()
                    .ensure_recovered_before_read()
                    .map_err(io::Error::other)
                    .and_then(|_| match encoding {
                        Some(encoding) => open_text_with_encoding(&path, encoding),
                        None => open_text(&path),
                    }),
            ),
            Self::Redecode(request) => {
                let result = coordinator()
                    .ensure_recovered_before_read()
                    .map_err(io::Error::other)
                    .and_then(|_| open_text_with_encoding(&request.path, request.encoding));
                Completed::Redecode(request, result)
            }
            Self::Directory(generation, paths) => {
                for path in paths {
                    let listing = list_directory(&path);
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
            Self::Save(id, mut file, source, encoding) => {
                let result = (|| {
                    if FileFormat::for_path(&file.path).kind == FileKind::NoteBoard
                        && let Some(paired) =
                            linked_save::save(&mut file, &source, &[]).map_err(io::Error::other)?
                    {
                        return Ok(Some(paired));
                    }
                    let encoding = encoding.unwrap_or_else(|| file.encoding());
                    file.save_as_encoding(&source, encoding)?;
                    Ok(None)
                })();
                Completed::Save(id, file, result)
            }
            Self::SaveAs(id, path, overwrite, source, encoding, owner) => {
                let result = (|| {
                    if let Some(paired) =
                        linked_save::save_as(owner.as_deref(), &path, overwrite, &source, &[])
                            .map_err(io::Error::other)?
                    {
                        return Ok((paired.0, Some(paired.1)));
                    }
                    let file = if overwrite {
                        let (mut file, _) = open_text(&path)?;
                        let encoding = encoding.unwrap_or_else(|| file.encoding());
                        file.save_as_encoding(&source, encoding)?;
                        file
                    } else {
                        TextFile::create_new_as_encoding(
                            &path,
                            &source,
                            encoding.unwrap_or(Encoding::Utf8),
                        )?
                    };
                    Ok((file, None))
                })();
                Completed::SaveAs(id, result)
            }
            Self::Files(task) => {
                let Some(result) = task.complete() else {
                    return;
                };
                Completed::Files(result)
            }
        };
        if output.send(result).is_ok() {
            waker.wake();
        }
    }
}

impl Desktop {
    pub fn new(paths: Vec<PathBuf>, restore: bool) -> Self {
        let preferences = crate::preferences::Preferences::load();
        let should_restore = restore && preferences.values().file.restore_session;
        let soft_wrap = preferences.values().editor.soft_wrap;
        let (session, status) = match should_restore.then(Session::load) {
            Some(Ok(session)) => (session, None),
            Some(Err(error)) => (
                Session::default(),
                Some((format!("无法恢复工作区：{error}"), true)),
            ),
            None => (Session::default(), None),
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
                Tab::named(id, saved)
            })
            .collect();
        let active = active.or_else(|| {
            session
                .active
                .as_ref()
                .and_then(|_| tabs.last().map(|tab| tab.id))
        });
        let (work, requests) = channel::<(Work, Waker)>();
        let (output, completed) = channel();
        std::thread::spawn(move || {
            while let Ok((request, waker)) = requests.recv() {
                request.complete(&output, &waker);
            }
        });
        Self {
            startup_paths: Some(paths),
            instance: None,
            next_id,
            persist_session: restore,
            work,
            completed,
            theme: session.theme,
            preferences,
            reference: crate::reference::ReferencePane::default(),
            soft_wrap,
            tabs,
            active,
            tree: Tree::new(session.root, session.expanded),
            files: files::Files::default(),
            sidebar_hidden: session.sidebar_hidden,
            sidebar_width: session
                .sidebar_width
                .unwrap_or(232.0)
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
            status,
            focus_editor: false,
            search: Search::default(),
            line_input: None,
            focus_line_input: false,
            pending_close: None,
            closing_after_save: None,
            quitting: false,
            saving: HashSet::new(),
            save_targets: HashMap::new(),
            linked_saves: HashMap::new(),
            save_dialog: None,
            save_dialog_encoding: None,
            source_formats: source_status::SourceFormats::default(),
            #[cfg(windows)]
            html: crate::platform::HtmlPreview::default(),
            #[cfg(windows)]
            specialties: crate::specialty::SpecialtyViews::default(),
        }
    }

    pub fn begin_frame(&mut self, ui: &mut Ui<'_>) {
        self.update_editor_preferences();
        #[cfg(windows)]
        {
            let was_closing = self.specialties.closing_window;
            for id in self.specialties.poll() {
                let image = self.specialties.images.get(&id).cloned();
                let expected = self.specialties.waiting_for == Some(id);
                let keep = expected
                    && self.specialties.closing_window
                    && self.tab(id).is_some_and(|tab| tab.path.is_some());
                if keep {
                    self.specialties.forget(id);
                } else if !self.specialties.errors.contains_key(&id) || expected {
                    self.close(CloseTarget::Tab(id), ui);
                }
                if expected {
                    self.specialties.waiting_for = None;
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
                    Ok(false) => self.close(CloseTarget::Tab(id), ui),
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
                    }
                }
                Completed::Recovery(Err(error)) => {
                    self.report(format!("无法恢复配对保存：{error}"), true)
                }
                Completed::Read(id, result) => {
                    let soft_wrap = self.soft_wrap;
                    self.preferences.forget_autosave(id);
                    if let Some(tab) = self.tab_mut(id) {
                        match result {
                            Ok((file, source)) => {
                                tab.finish_open(file, source);
                                if let Some(loaded) = tab.ready_mut() {
                                    loaded.source.set_soft_wrap(soft_wrap);
                                }
                            }
                            Err(error) => tab.content = TabContent::Failed(error.to_string()),
                        }
                        if self.active == Some(id) {
                            self.focus_editor = !self.files.focused;
                        }
                    }
                }
                Completed::Redecode(request, result) => self.finish_redecode(request, result),
                Completed::Directory(generation, path, entries) => {
                    if let Err(error) = self.tree.update(generation, &path, entries) {
                        self.report(format!("无法读取 {}：{error}", display_path(&path)), true);
                    }
                }
                Completed::Save(id, file, result) => {
                    if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                        loaded.file = Some(file);
                    }
                    self.finish_save(id, result, ui);
                }
                Completed::SaveAs(id, result) => match result {
                    Ok((mut file, linked)) => {
                        let path = file_key(&file.path).unwrap_or_else(|_| file.path.clone());
                        if let Some(tab) = self.tab_mut(id) {
                            file.path = path.clone();
                            tab.rename_from_save(path, file);
                        }
                        self.refresh_tree(ui);
                        self.finish_save(id, Ok(linked), ui);
                    }
                    Err(error) => self.finish_save(id, Err(error), ui),
                },
                Completed::Files(result) => self.finish_file_task(result, ui),
            }
        }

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
            let target = paths.first().cloned();
            if let Some(path) = target {
                if !self.save_text_with_encoding(id, Some(path), encoding, ui) {
                    self.closing_after_save = None;
                }
            } else {
                self.closing_after_save = None;
            }
        }
        let dropped = ui.dropped_files().to_vec();
        if !dropped.is_empty() {
            self.open_paths(dropped, ui);
        }
        self.receive_file_launches(ui);
    }

    #[cfg(windows)]
    pub(crate) fn attach_instance(&mut self, inbox: crate::instance::Inbox) {
        self.instance = Some(inbox);
    }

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
        #[cfg(windows)]
        crate::instance::bring_to_front();
        for paths in requests {
            self.open_paths(paths, ui);
        }
    }

    pub(crate) fn prepare_instance_exit(&self) -> bool {
        self.instance
            .as_ref()
            .is_none_or(crate::instance::Inbox::close_when_idle)
    }

    fn queue(&self, work: Work, ui: &Ui<'_>) {
        let _ = self.work.send((work, ui.waker()));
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
        self.status = Some((message.into(), error));
    }

    pub fn prompt_files(&self, ui: &mut Ui<'_>) {
        let mut dialog = FileDialog::open_files().title("打开文件");
        if let Some(root) = &self.tree.root {
            dialog = dialog.directory(root);
        }
        ui.show_file_dialog(OPEN_FILES, dialog);
    }

    pub fn prompt_folder(&self, ui: &mut Ui<'_>) {
        let mut dialog = FileDialog::open_folder().title("打开工作文件夹");
        if let Some(root) = &self.tree.root {
            dialog = dialog.directory(root);
        }
        ui.show_file_dialog(OPEN_FOLDER, dialog);
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        let mut last = None;
        for path in paths {
            if path.is_dir() {
                self.open_folder(path, ui);
            } else if let Some(id) = self.register_file(&path) {
                last = Some(id);
            }
        }
        if let Some(id) = last {
            if self.tree.root.is_none()
                && let Some(parent) = self
                    .tab(id)
                    .and_then(|t| t.path.as_deref())
                    .and_then(Path::parent)
            {
                self.open_folder(parent.to_owned(), ui);
            }
            self.activate(id, ui);
        }
    }

    fn open_folder(&mut self, path: PathBuf, ui: &Ui<'_>) {
        if self.files.busy {
            self.report("正在处理文件操作。", false);
            return;
        }
        match file_key(&path) {
            Ok(canonical) => {
                self.tree.reset(canonical);
                self.files.selected = None;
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
        let id = self.next_id;
        self.next_id += 1;
        let kind = FileFormat::for_path(&path).kind;
        self.tabs.push(Tab::named(
            id,
            SavedTab {
                path,
                view: default_view(kind),
                caret: 0,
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

    pub fn activate(&mut self, id: TabId, ui: &Ui<'_>) {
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
        if self.active != Some(id) {
            self.suspend_active_preview();
            self.search.found = None;
            self.status = None;
        }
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
        if let Some(index) = self.tabs.iter().position(|tab| Some(tab.id) == self.active) {
            let count = self.tabs.len();
            let offset = if reverse { count - 1 } else { 1 };
            self.activate(self.tabs[(index + offset) % count].id, ui);
        } else if let Some(tab) = if reverse {
            self.tabs.last()
        } else {
            self.tabs.first()
        } {
            self.activate(tab.id, ui);
        }
    }

    pub fn show_home(&mut self) {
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
        if self.files.busy {
            return;
        }
        let Some(tab) = self.tab_mut(id) else { return };
        if tab.parked || tab.format.kind == FileKind::Specialty {
            return;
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
            tab.content = TabContent::Loading;
            self.queue(Work::Read(id, path, encoding), ui);
        }
    }

    pub fn new_tab(&mut self, kind: FileKind, ui: &Ui<'_>) {
        let id = self.next_id;
        self.next_id += 1;
        let mut tab = Tab::draft(id, FileFormat::draft(kind));
        if let Some(loaded) = tab.ready_mut() {
            loaded.source.set_soft_wrap(self.soft_wrap);
        }
        self.tabs.push(tab);
        self.activate(id, ui);
    }

    #[cfg(windows)]
    pub fn print(&mut self, ui: &Ui<'_>) {
        use noteboard_web_surface::PrintKind;
        let Some(id) = self.active else { return };
        if self.saving.contains(&id) {
            return;
        }
        let Some(tab) = self.tab_mut(id) else { return };
        let kind = match tab.format.kind {
            FileKind::Markdown => PrintKind::Markdown,
            FileKind::NoteBoard => PrintKind::Noteboard,
            _ => return,
        };
        let title = tab.title.clone();
        let path = tab.path.clone();
        let Some(loaded) = tab.ready_mut() else {
            return;
        };
        let source = match loaded.save_text() {
            Ok(text) => text,
            Err(error) => {
                self.report(format!("无法准备打印：{error}"), true);
                return;
            }
        };
        let print_id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::print_preview(print_id, &title));
        self.specialties.prints.insert(
            print_id,
            crate::specialty::PrintRequest {
                title,
                path,
                kind,
                source,
            },
        );
        self.activate(print_id, ui);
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
        let editor_id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab::image_editor(editor_id, &title));
        self.specialties.images.insert(editor_id, path);
        self.activate(editor_id, ui);
    }

    pub fn toggle_folder(&mut self, path: PathBuf, ui: &Ui<'_>) {
        if self.tree.toggle(&path) {
            self.queue(Work::Directory(self.tree.generation, vec![path]), ui);
        }
    }

    pub fn refresh_tree(&self, ui: &Ui<'_>) {
        let paths = self.tree.paths();
        if !paths.is_empty() {
            self.queue(Work::Directory(self.tree.generation, paths), ui);
        }
    }

    pub fn set_view(&mut self, view: View) {
        let Some(id) = self.active else { return };
        if self.saving.contains(&id) {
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
        if let Some(loaded) = tab.ready_mut() {
            loaded.apply_block();
            if previous_view == View::Source
                && view == View::Note
                && let Some(note) = &mut loaded.note
            {
                note.view.scroll_to_source(loaded.source.caret());
            }
        }
        tab.view = view;
        self.focus_editor = view == View::Source;
        if view != View::Source {
            self.search.open = false;
        }
    }

    pub fn toggle_view(&mut self) {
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
        self.save_text_with_encoding(id, target, None, ui)
    }

    fn save_text_with_encoding(
        &mut self,
        id: TabId,
        target: Option<PathBuf>,
        mut encoding: Option<Encoding>,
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
        if tab.format.kind == FileKind::NoteBoard {
            if encoding.is_some_and(|encoding| encoding != Encoding::Utf8) {
                self.report("NoteBoard 文档以 UTF-8 保存。", true);
                return false;
            }
            encoding = Some(Encoding::Utf8);
        }
        let mut target = target.filter(|target| tab.path.as_deref() != Some(target));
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
            *path = file_key(path).unwrap_or_else(|_| path.clone());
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
        }
        if target
            .as_ref()
            .is_some_and(|path| Some(path) == tab.path.as_ref())
        {
            target = None;
        }
        if target.is_none() && tab.path.is_none() {
            return self.prompt_save_as_encoded(id, encoding, ui);
        }
        let title = tab.title.clone();
        let owner = tab
            .path
            .clone()
            .filter(|_| tab.format.kind == FileKind::NoteBoard);
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else {
            return false;
        };
        let source = match loaded.save_text() {
            Ok(source) => source,
            Err(error) => {
                self.report(format!("无法保存 {title}：{error}"), true);
                return false;
            }
        };
        let associated = match owner
            .as_deref()
            .map(|path| linked_save::linked_path(path, &source))
            .transpose()
        {
            Ok(path) => path.flatten(),
            Err(error) => {
                self.report(format!("无法保存 {title}：{error}"), true);
                return false;
            }
        };
        let sibling = self.tabs.iter().find(|tab| {
            tab.id != id
                && associated
                    .as_ref()
                    .is_some_and(|path| tab.path.as_ref() == Some(path))
        });
        if sibling.is_some_and(|tab| tab.dirty() || self.saving.contains(&tab.id)) {
            self.report(
                "关联 Markdown 有未保存的修改或正在保存，请先处理该标签。",
                true,
            );
            return false;
        }
        let sibling = sibling.map(|tab| tab.id);
        let work = if let Some(path) = target {
            let overwrite = path.is_file();
            self.save_targets.insert(id, path.clone());
            Work::SaveAs(id, path, overwrite, source, encoding, owner)
        } else if let Some(file) = self
            .tab_mut(id)
            .and_then(Tab::ready_mut)
            .and_then(|loaded| loaded.file.take())
        {
            Work::Save(id, file, source, encoding)
        } else {
            return false;
        };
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
        ui.show_file_dialog(SAVE_FILE, dialog);
        true
    }

    fn finish_save(&mut self, id: TabId, result: io::Result<Option<LinkedSaved>>, ui: &mut Ui<'_>) {
        self.saving.remove(&id);
        self.save_targets.remove(&id);
        if let Some(sibling) = self.linked_saves.remove(&id) {
            self.saving.remove(&sibling);
        }
        match result {
            Ok(linked) => {
                if let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) {
                    if let (Some(linked), Some(note)) = (&linked, &mut loaded.note) {
                        note.document.adopt_saved_disk(&linked.native_disk);
                    }
                    loaded.mark_saved();
                }
                if let Some(linked) = linked
                    && let Some(sibling) = self
                        .tabs
                        .iter()
                        .find(|tab| {
                            tab.id != id
                                && tab.path.as_ref() == Some(&linked.markdown_path)
                                && tab.ready().is_some()
                                && !tab.dirty()
                                && !self.saving.contains(&tab.id)
                        })
                        .map(|tab| tab.id)
                {
                    self.load_tab(sibling, None, ui);
                }
                self.report("已保存", false);
                if let Some(target) = self.closing_after_save {
                    self.save_and_close(target, ui);
                } else if self.active == Some(id) {
                    self.focus_editor = true;
                }
            }
            Err(error) => {
                let name = self.tab(id).map_or("", |tab| tab.title.as_str());
                self.report(format!("无法保存 {name}：{error}"), true);
                self.closing_after_save = None;
            }
        }
    }

    pub fn request_close(&mut self, target: CloseTarget, ui: &Ui<'_>) {
        if self.files.busy {
            self.report("正在处理文件操作。", false);
            return;
        }
        match target {
            CloseTarget::Tab(id) if self.saving.contains(&id) || self.save_dialog == Some(id) => {
                self.report("正在保存文件。", false);
            }
            CloseTarget::Window if !self.saving.is_empty() || self.save_dialog.is_some() => {
                self.report("正在保存文件。", false);
            }
            _ if self.first_dirty(target).is_some() => self.pending_close = Some(target),
            _ => self.close(target, ui),
        }
    }

    pub fn first_dirty(&self, target: CloseTarget) -> Option<TabId> {
        match target {
            CloseTarget::Tab(id) => self.tab(id).filter(|tab| tab.dirty()).map(|tab| tab.id),
            CloseTarget::Window => self.tabs.iter().find(|tab| tab.dirty()).map(|tab| tab.id),
        }
    }

    pub fn save_and_close(&mut self, target: CloseTarget, ui: &mut Ui<'_>) {
        if let Some(id) = self.first_dirty(target) {
            self.activate(id, ui);
            self.closing_after_save = Some(target);
            if !self.save(id, None, ui) {
                self.closing_after_save = None;
            }
        } else {
            self.closing_after_save = None;
            self.close(target, ui);
        }
    }

    pub fn close(&mut self, target: CloseTarget, ui: &Ui<'_>) {
        match target {
            CloseTarget::Tab(id) => {
                #[cfg(windows)]
                match self.specialties.request_close(id) {
                    Ok(true) => {
                        self.activate(id, ui);
                        return;
                    }
                    Err(error) => {
                        self.report(error, true);
                        return;
                    }
                    Ok(false) => self.specialties.forget(id),
                }
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    self.tabs.remove(index);
                    self.reference.forget(id);
                    self.preferences.forget_autosave(id);
                    if self.active == Some(id) {
                        self.active = None;
                        if let Some(next) = self.tabs.get(index).or_else(|| self.tabs.last()) {
                            self.activate(next.id, ui);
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
        if !self.persist_session || !self.preferences.values().file.restore_session {
            return;
        }
        let session = Session {
            root: self.tree.root.clone(),
            expanded: self.tree.paths(),
            tabs: self.tabs.iter().filter_map(Tab::saved_tab).collect(),
            active: self
                .active_tab()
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
            let editor = loaded
                .block
                .as_mut()
                .map_or(&mut loaded.source, |block| &mut block.source);
            if redo {
                editor.redo();
            } else {
                editor.undo();
            }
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
            loaded.source.goto_line(line.max(1));
            self.focus_editor = true;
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
}

pub(crate) fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
