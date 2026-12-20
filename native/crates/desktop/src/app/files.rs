mod selection;

use super::{Desktop, Work, display_path};
use crate::{
    file_actions::{self, Action, Batch, Changes, Effect, FileHistory, Plan, Receipt},
    format::{FileFormat, FileKind},
    history::next_order,
    tab::{Tab, TabContent, TabId},
};
use cpui::{FileDialog, Ui};
use noteboard_workspace::{file_key, fsops::copy_entry::contains_directory};
use std::path::{Path, PathBuf};

pub(crate) const MOVE_FOLDER: &str = "move-file-folder";

#[derive(Default)]
pub(crate) struct Files {
    history: FileHistory,
    clipboard: Option<(Vec<PathBuf>, bool)>,
    move_from: Option<Vec<PathBuf>>,
    pub trash_review: Option<Vec<PathBuf>>,
    pub selected: Option<PathBuf>,
    selection: selection::Selection,
    pub focused: bool,
    pub rename: Option<RenameInput>,
    pub busy: bool,
}

pub(crate) struct RenameInput {
    pub from: PathBuf,
    pub intent: EntryNameIntent,
    pub name: String,
    pub focus: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum EntryNameIntent {
    Rename,
    CreateFile,
    CreateFolder,
}

impl EntryNameIntent {
    pub fn title(self) -> &'static str {
        match self {
            Self::Rename => "重命名",
            Self::CreateFile => "新建文件",
            Self::CreateFolder => "新建文件夹",
        }
    }
}

pub(super) enum FileTask {
    Perform {
        batch: Batch,
        plans: Vec<Plan>,
        cut: Option<Cut>,
    },
    Replay {
        batch: Batch,
        redo: bool,
        order: u64,
    },
    Recycle(Vec<Receipt>),
}

pub(super) struct FileResult {
    batch: Batch,
    changes: Changes,
    replay: Option<(bool, u64)>,
    cut: Option<Cut>,
}

pub(super) enum Cut {
    Local,
    #[cfg(windows)]
    System(usize, u32),
}

impl FileTask {
    pub fn complete(self) -> Option<FileResult> {
        match self {
            Self::Perform { batch, plans, cut } => {
                let changes = file_actions::execute(&batch.root, plans);
                Some(FileResult {
                    batch,
                    changes,
                    cut,
                    replay: None,
                })
            }
            Self::Replay {
                mut batch,
                redo,
                order,
            } => {
                let changes = file_actions::replay(std::mem::take(&mut batch.entries), redo);
                Some(FileResult {
                    batch,
                    changes,
                    cut: None,
                    replay: Some((redo, order)),
                })
            }
            Self::Recycle(receipts) => {
                for entry in receipts {
                    entry.recycle();
                }
                None
            }
        }
    }
}

impl Desktop {
    pub fn locate_active_file(&mut self, ui: &Ui<'_>) {
        let Some(path) = self.active_tab().and_then(|tab| tab.path.clone()) else {
            return;
        };
        if self
            .tree
            .root
            .as_ref()
            .is_none_or(|root| !path.starts_with(root))
        {
            let Some(parent) = path.parent() else { return };
            self.tree.reset(parent.to_path_buf());
        }
        self.tree.reveal(&path);
        self.tree.locate = Some(path.clone());
        self.select_file(path);
        self.refresh_tree(ui);
    }

    pub fn start_create_entry(&mut self, directory: PathBuf, folder: bool) {
        if !self.files.busy {
            self.files.rename = Some(RenameInput {
                from: directory,
                intent: if folder {
                    EntryNameIntent::CreateFolder
                } else {
                    EntryNameIntent::CreateFile
                },
                name: String::new(),
                focus: true,
                error: None,
            });
        }
    }

    pub fn submit_entry_name(&mut self, input: &RenameInput, ui: &Ui<'_>) -> Result<(), String> {
        match input.intent {
            EntryNameIntent::Rename => self.rename_file(input.from.clone(), &input.name, ui),
            intent => {
                let name = file_actions::entry_name(input.name.trim())?.to_string();
                self.submit_file_task(
                    Action::Create,
                    vec![Plan::Create {
                        root: input.from.clone(),
                        name,
                        folder: matches!(intent, EntryNameIntent::CreateFolder),
                    }],
                    None,
                    ui,
                )
            }
        }
    }

    pub fn select_file(&mut self, path: PathBuf) {
        self.files.replace_selection(Some(path));
        self.files.focused = true;
    }

    pub fn start_rename(&mut self, path: PathBuf) {
        if self.files.busy
            || !self
                .tree
                .root
                .as_ref()
                .is_some_and(|root| root != &path && contains_directory(root, &path))
        {
            return;
        }
        self.open_rename_input(path);
    }

    pub(crate) fn can_rename_tab(&self, tab: &Tab) -> bool {
        tab.path.is_some() && !tab.parked && tab.format.kind != FileKind::Specialty
            && !matches!(tab.content, TabContent::Loading)
            && !self.files.busy && self.saving.is_empty() && self.save_dialog.is_none() && !self.quitting
    }

    pub(crate) fn start_tab_rename(&mut self, id: TabId) {
        if let Some(path) = self.tab(id).filter(|tab| self.can_rename_tab(tab)).and_then(|tab| tab.path.clone()) {
            self.open_rename_input(path);
        }
    }

    fn open_rename_input(&mut self, path: PathBuf) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.files.rename = Some(RenameInput {
            from: path,
            intent: EntryNameIntent::Rename,
            name,
            focus: true,
            error: None,
        });
    }

    pub fn rename_file(&mut self, from: PathBuf, name: &str, ui: &Ui<'_>) -> Result<(), String> {
        let to = file_actions::rename_target(&from, name)?;
        if from != to {
            let plans = vec![Plan::Move { from: from.clone(), to }];
            if let Some(tab) = self.tabs.iter().find(|tab| tab.path.as_ref() == Some(&from)) {
                self.check_file_operation_ready(ui)?;
                if !self.can_rename_tab(tab) {
                    return Err("请先关闭此文件的编辑器。".into());
                }
                let root = self.tree.root.as_ref().filter(|root| contains_directory(root, &from))
                    .map(PathBuf::as_path).or_else(|| from.parent())
                    .ok_or_else(|| "无法定位文件的上级目录。".to_owned())?.to_path_buf();
                self.queue_file_task(root, Action::Rename, plans, None, ui)?;
            } else {
                self.submit_file_task(Action::Rename, plans, None, ui)?;
            }
        }
        Ok(())
    }

    pub fn prompt_move(&mut self, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        if self.files.busy || self.files.move_from.is_some() {
            return;
        }
        let Some(root) = &self.tree.root else { return };
        if paths.is_empty() || paths.contains(root) {
            return;
        }
        self.files.move_from = Some(paths);
        ui.show_file_dialog(
            MOVE_FOLDER,
            FileDialog::open_folder()
                .directory(root)
                .title("移动到工作区文件夹"),
        );
    }

    pub fn move_dialog_open(&self) -> bool {
        self.files.move_from.is_some()
    }

    pub(super) fn finish_move_prompt(&mut self, directory: Option<PathBuf>, ui: &Ui<'_>) {
        let path = self.files.move_from.take();
        if let (Some(from), Some(directory)) = (path, directory)
            && let Err(error) = self.move_files(from, &directory, None, ui)
        {
            self.report(error, true);
        }
    }

    pub fn copy_explorer_text(&mut self, text: String, notice: &str, ui: &mut Ui<'_>) {
        self.files.clipboard = None;
        ui.copy_text(text);
        self.report(notice, false);
    }

    pub fn file_clipboard(&mut self, paths: Vec<PathBuf>, cut: bool) {
        if self.files.busy
            || paths.is_empty()
            || self
                .tree
                .root
                .as_ref()
                .is_none_or(|root| paths.contains(root))
        {
            return;
        }
        let verb = if cut { "剪切" } else { "复制" };
        let notice = format!("已{verb} {} 项", paths.len());
        #[cfg(windows)]
        if let Some(owner) = crate::platform::window_handle() {
            use noteboard_workspace::file_clipboard;
            let names: Vec<_> = paths.iter().map(|p| display_path(p)).collect();
            if let Err(error) = file_clipboard::write(owner as usize, &names, cut) {
                self.report(error, true);
                return;
            }
            self.files.clipboard = None;
            self.report(notice, false);
            return;
        }
        self.files.clipboard = Some((paths, cut));
        self.report(notice, false);
    }

    pub fn can_paste_files(&self) -> bool {
        #[cfg(windows)]
        if crate::platform::window_handle().is_some() {
            return noteboard_workspace::file_clipboard::has_files();
        }
        self.files.clipboard.is_some()
    }

    pub fn paste_files(&mut self, selected: Option<&Path>, ui: &Ui<'_>) {
        if self.files.busy {
            return;
        }
        let Some(directory) = selected
            .and_then(|path| {
                if path.is_dir() {
                    Some(path)
                } else {
                    path.parent()
                }
            })
            .filter(|path| {
                self.tree
                    .root
                    .as_ref()
                    .is_some_and(|root| contains_directory(root, path))
            })
            .or(self.tree.root.as_deref())
            .map(Path::to_path_buf)
        else {
            return;
        };
        let result = self.paste_into(&directory, ui);
        if let Err(error) = result {
            self.report(error, true);
        }
    }

    fn paste_into(&mut self, directory: &Path, ui: &Ui<'_>) -> Result<(), String> {
        #[cfg(windows)]
        if let Some(owner) = crate::platform::window_handle() {
            let owner = owner as usize;
            let Some(clipboard) = noteboard_workspace::file_clipboard::read(owner)? else {
                return Err("剪贴板中没有文件。".into());
            };
            let paths = clipboard.paths.into_iter().map(PathBuf::from).collect();
            if clipboard.cut {
                return self.move_files(
                    paths,
                    directory,
                    Some(Cut::System(owner, clipboard.sequence)),
                    ui,
                );
            }
            return self.copy_files(paths, directory, ui);
        }
        let (paths, cut) = self.files.clipboard.clone().ok_or("剪贴板中没有文件。")?;
        if cut {
            self.move_files(paths, directory, Some(Cut::Local), ui)
        } else {
            self.copy_files(paths, directory, ui)
        }
    }

    pub(super) fn move_files(
        &mut self,
        paths: Vec<PathBuf>,
        directory: &Path,
        cut: Option<Cut>,
        ui: &Ui<'_>,
    ) -> Result<(), String> {
        let directory = file_key(directory).map_err(|e| e.to_string())?;
        let plans: Vec<_> = paths
            .into_iter()
            .filter(|from| from.parent() != Some(directory.as_path()))
            .map(|from| {
                let name = from.file_name().ok_or("无效的文件名。")?;
                let to = directory.join(name);
                Ok(Plan::Move { from, to })
            })
            .collect::<Result<_, String>>()?;
        if plans.is_empty() {
            return Ok(());
        }
        self.submit_file_task(Action::Move, plans, cut, ui)
    }

    pub(super) fn copy_files(
        &mut self,
        paths: Vec<PathBuf>,
        directory: &Path,
        ui: &Ui<'_>,
    ) -> Result<(), String> {
        let plans = paths
            .into_iter()
            .map(|from| Plan::Copy {
                from,
                directory: directory.to_path_buf(),
            })
            .collect();
        self.submit_file_task(Action::Copy, plans, None, ui)
    }

    pub(super) fn can_change_files(&self, ui: &Ui<'_>) -> Result<PathBuf, String> {
        self.check_file_operation_ready(ui)?;
        self.tree.root.clone().ok_or_else(|| "请先打开工作区文件夹。".into())
    }

    fn check_file_operation_ready(&self, ui: &Ui<'_>) -> Result<(), String> {
        if self.files.busy || !self.saving.is_empty() || self.save_dialog.is_some() || self.quitting
        {
            return Err("请等待当前文件操作完成。".into());
        }
        if ui.is_dialog_open(super::CLOSE_DIALOG) {
            return Err("请先处理当前对话框。".into());
        }
        Ok(())
    }

    pub fn trash_files(&mut self, paths: Vec<PathBuf>, ui: &Ui<'_>) -> Result<(), String> {
        let plans = paths.into_iter().map(|path| Plan::Trash { path }).collect();
        self.submit_file_task(Action::Trash, plans, None, ui)
    }

    pub(crate) fn check_trash(&self, path: &Path) -> Result<(), String> {
        if self
            .tree
            .root
            .as_deref()
            .is_none_or(|root| path == root || !path.starts_with(root))
        {
            return Err("只能移除当前工作区内的项目。".into());
        }
        if self
            .window
            .as_ref()
            .is_some_and(|window| window.owned_elsewhere(path, true))
        {
            return Err("请先关闭其他窗口中涉及的文件。".into());
        }
        for tab in &self.tabs {
            if tab.path.as_deref().is_none_or(|p| !p.starts_with(path)) {
                continue;
            }
            if tab.dirty() || tab.pending_annotation() {
                return Err(format!("请先保存「{}」的修改。", tab.title));
            }
            if tab.parked || tab.format.kind == FileKind::Specialty {
                return Err(format!("请先关闭「{}」。", tab.title));
            }
        }
        Ok(())
    }

    fn submit_file_task(
        &mut self,
        action: Action,
        plans: Vec<Plan>,
        cut: Option<Cut>,
        ui: &Ui<'_>,
    ) -> Result<(), String> {
        let root = self.can_change_files(ui)?;
        self.queue_file_task(root, action, plans, cut, ui)
    }

    fn queue_file_task(
        &mut self,
        root: PathBuf,
        action: Action,
        plans: Vec<Plan>,
        cut: Option<Cut>,
        ui: &Ui<'_>,
    ) -> Result<(), String> {
        for plan in &plans {
            if let Plan::Move { from, to } = plan {
                let from = file_key(from).map_err(|error| error.to_string())?;
                self.check_file_move(&from, to)?;
            } else if let Plan::Trash { path } = plan {
                self.check_trash(path)?;
            }
        }
        self.files.busy = true;
        self.report(format!("正在{}文件…", action.label()), false);
        let batch = Batch {
            root,
            action,
            order: next_order(),
            entries: Vec::new(),
        };
        self.queue(Work::Files(FileTask::Perform { batch, plans, cut }), ui);
        Ok(())
    }

    fn check_file_move(&self, from: &Path, to: &Path) -> Result<(), String> {
        if self.window.as_ref().is_some_and(|window| {
            window.owned_elsewhere(from, true) || window.owned_elsewhere(to, true)
        }) {
            return Err("请先关闭其他窗口中涉及的文件。".into());
        }
        for tab in &self.tabs {
            let Some(path) = &tab.path else { continue };
            let Some(target) = relocated_path(path, from, to) else {
                continue;
            };
            if tab.parked {
                continue;
            }
            if tab.format.kind == FileKind::Specialty {
                return Err(format!("请先关闭 {}。", tab.title));
            }
            if tab.dirty() && tab.format.kind != FileFormat::for_path(&target).kind {
                return Err(format!("请先保存 {} 后再更改文件格式。", tab.title));
            }
            if self
                .tabs
                .iter()
                .any(|other| other.id != tab.id && other.path.as_ref() == Some(&target))
            {
                return Err("目标路径已有打开的文档。".into());
            }
        }
        Ok(())
    }

    pub fn has_file_history(&self, redo: bool) -> bool {
        self.tree
            .root
            .as_ref()
            .is_some_and(|root| self.files.history.latest(root, redo).is_some())
    }

    pub fn can_restore_import(&self, path: &Path) -> bool {
        self.tree
            .root
            .as_ref()
            .is_some_and(|root| self.files.history.can_restore(root, path))
    }

    pub fn can_restore_trash(&self, path: &Path) -> bool {
        self.tree
            .root
            .as_ref()
            .is_some_and(|root| self.files.history.can_restore_trash(root, path))
    }

    pub fn observe_editor_history(&mut self, ui: &Ui<'_>) {
        if let Some(order) = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let loaded = tab.ready()?;
                loaded
                    .source
                    .last_edit_order()
                    .into_iter()
                    .chain(
                        loaded
                            .block
                            .as_ref()
                            .and_then(|block| block.source.last_edit_order()),
                    )
                    .max()
            })
            .max()
        {
            let released = self.files.history.edited(order);
            self.recycle_receipts(released, ui);
        }
    }

    pub(crate) fn can_replay_history_for(&self, id: TabId, redo: bool) -> bool {
        let editor = self.tab(id).filter(|tab| !tab.parked).and_then(|tab| {
            let loaded = tab.ready()?;
            loaded
                .block
                .as_ref()
                .map_or(&loaded.source, |block| &block.source)
                .history_order(redo)
        });
        let file = self
            .tree
            .root
            .as_ref()
            .and_then(|root| self.files.history.latest(root, redo));
        !self.files.busy && (editor.is_some() || file.is_some())
    }

    pub fn history(&mut self, redo: bool, ui: &Ui<'_>) {
        if let Some(tab) = self.active.and_then(|id| self.tab_mut(id))
            && let crate::tab::TabContent::Comparison(comparison) = &mut tab.content
        {
            comparison.history(redo);
            ui.waker().wake();
            return;
        }
        if self.files.busy {
            return;
        }
        self.observe_editor_history(ui);
        let editor_order = self.active_tab().filter(|tab| !tab.parked).and_then(|tab| {
            let loaded = tab.ready()?;
            loaded
                .block
                .as_ref()
                .map_or(&loaded.source, |block| &block.source)
                .history_order(redo)
        });
        let file_order = self
            .tree
            .root
            .as_ref()
            .and_then(|root| self.files.history.latest(root, redo))
            .map(|batch| batch.order);
        if file_order > editor_order {
            self.file_history(redo, ui);
        } else {
            self.editor_history(redo);
        }
    }

    pub fn file_history(&mut self, redo: bool, ui: &Ui<'_>) {
        self.observe_editor_history(ui);
        let result = self.replay_file_task(redo, ui);
        if let Err(error) = result {
            self.report(error, true);
        }
    }

    fn replay_file_task(&mut self, redo: bool, ui: &Ui<'_>) -> Result<(), String> {
        let root = self.can_change_files(ui)?;
        let Some(latest) = self.files.history.latest(&root, redo) else {
            return Ok(());
        };
        for entry in &latest.entries {
            if let Some((from, to)) = entry.move_paths(redo) {
                self.check_file_move(from, to)?;
            } else if redo && let Some(path) = entry.trash_path() {
                self.check_trash(path)?;
            } else if !redo && let Some(path) = entry.import_path() {
                for tab in &self.tabs {
                    if tab.path.as_ref().is_some_and(|tab| tab.starts_with(path))
                        && (tab.dirty() || tab.format.kind == FileKind::Specialty)
                    {
                        return Err(format!("请保存并关闭 {} 后再撤销粘贴。", tab.title));
                    }
                }
            }
        }
        let batch = self
            .files
            .history
            .take(&root, redo)
            .expect("checked latest file history");
        self.files.busy = true;
        let order = next_order();
        self.queue(Work::Files(FileTask::Replay { batch, redo, order }), ui);
        Ok(())
    }

    pub(super) fn finish_file_task(&mut self, result: FileResult, ui: &mut Ui<'_>) {
        let FileResult {
            mut batch,
            mut changes,
            replay,
            cut,
        } = result;
        self.files.busy = false;
        let total = changes.done.len();
        self.finish_drop_folders(total > 0);
        let untracked = changes
            .done
            .iter()
            .filter(|change| {
                change.receipt.is_none() && !matches!(change.effect, Effect::Create { .. })
            })
            .count();
        let action = batch.action;
        let heading = format!(
            "{}{}",
            replay.map_or("", |(redo, _)| if redo { "重做" } else { "撤销" }),
            action.label(),
        );
        let mut moved = Vec::new();
        let mut removed = Vec::new();
        if total > 0 {
            self.files.replace_selection(None);
        }
        for change in &changes.done {
            match &change.effect {
                Effect::Move { from, to } => {
                    for tab in &mut self.tabs {
                        if let Some(target) = tab
                            .path
                            .as_deref()
                            .and_then(|path| relocated_path(path, from, to))
                        {
                            tab.relocate(target);
                        }
                    }
                    self.files.selected = self
                        .tree
                        .root
                        .as_ref()
                        .filter(|root| contains_directory(root, to))
                        .map(|_| to.clone());
                    moved.push((from.clone(), to.clone()));
                }
                Effect::Park(path) => {
                    for tab in &mut self.tabs {
                        if tab.path.as_ref().is_some_and(|tab| tab.starts_with(path)) {
                            tab.parked = true;
                            if let Some(preview) = &mut tab.preview {
                                preview.suspend();
                            }
                            if let Some(preview) = &mut tab.delimited {
                                preview.suspend();
                            }
                        }
                    }
                    self.files.selected = path.parent().map(Path::to_path_buf);
                    removed.push(path.clone());
                }
                Effect::Restore(path) => {
                    for tab in &mut self.tabs {
                        if tab.path.as_ref().is_some_and(|tab| tab.starts_with(path)) {
                            tab.parked = false;
                        }
                    }
                    self.files.selected = Some(path.clone());
                }
                Effect::Copy(path) => self.files.selected = Some(path.clone()),
                Effect::Create { path, folder } => {
                    self.files.selected = Some(path.clone());
                    self.tree.reveal(path);
                    self.tree.locate = Some(path.clone());
                    if !folder {
                        self.open_file(path, ui);
                    }
                }
            }
        }
        if total > 0 {
            self.search.found = None;
            self.tree.reload(&moved, &removed);
            self.refresh_tree(ui);
        }

        let mut changed: Vec<_> = changes
            .done
            .drain(..)
            .filter_map(|change| change.receipt)
            .collect();
        let released = if let Some((redo, order)) = replay {
            if !redo {
                changed.reverse();
            }
            batch.entries = changes.pending;
            let opposite = Batch {
                root: batch.root.clone(),
                action,
                order,
                entries: changed,
            };
            let mut released = self.files.history.push(batch, redo);
            released.extend(self.files.history.push(opposite, !redo));
            released
        } else if total > 0 {
            batch.entries = changed;
            let mut released = self.files.history.edited(batch.order);
            released.extend(self.files.history.push(batch, false));
            released
        } else {
            Vec::new()
        };
        self.recycle_receipts(released, ui);
        if total > 0 && changes.failures.is_empty() {
            match cut {
                Some(Cut::Local) => self.files.clipboard = None,
                #[cfg(windows)]
                Some(Cut::System(owner, sequence)) => {
                    if let Err(error) =
                        noteboard_workspace::file_clipboard::consume_cut(owner, sequence)
                    {
                        changes.failures.push(error);
                    }
                }
                None => {}
            }
        }
        let mut status = if total == 0 {
            format!("无法{heading}")
        } else {
            format!("已{heading} {total} 项")
        };
        if untracked > 0 {
            status.push_str(&format!("，{untracked} 项无法撤销"));
        }
        if let Some(error) = changes.failures.first() {
            status.push_str("。");
            status.push_str(error);
        }
        self.report(status, !changes.failures.is_empty());
        if let Some(id) = self.active
            && self.tab(id).is_some_and(|tab| {
                !tab.parked
                    && tab.preview.is_none()
                    && matches!(tab.content, crate::tab::TabContent::Dormant)
            })
        {
            self.load_tab(id, None, ui);
        }
    }

    fn recycle_receipts(&self, receipts: Vec<Receipt>, ui: &Ui<'_>) {
        if !receipts.is_empty() {
            self.queue(Work::Files(FileTask::Recycle(receipts)), ui);
        }
    }
}

fn relocated_path(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix(from).ok()?;
    Some(if relative.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(relative)
    })
}
