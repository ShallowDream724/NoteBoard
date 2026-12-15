use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use cpui::Ui;
use sha2::{Digest, Sha256};

use super::Desktop;
use crate::{
    recovery::Revision,
    tab::{Tab, TabId},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub index: usize,
    pub path: Vec<usize>,
    pub source: Arc<str>,
}

pub(crate) struct Pending {
    parent: TabId,
    target: Target,
    revision: Revision,
    directory: Arc<tempfile::TempDir>,
    key: String,
    preparation: Option<mpsc::Receiver<Result<PathBuf, String>>>,
    source: Option<PathBuf>,
    applied: Option<PathBuf>,
}

impl Pending {
    fn new(tab: &Tab, target: Target, ui: &Ui<'_>) -> Result<Self, String> {
        let revision = Revision::of(tab).ok_or("正文尚未载入")?;
        let owner = tab.resource_path().map(Path::to_owned);
        let mut digest = Sha256::new();
        digest.update(b"noteboard-document-image\0");
        if let Some(path) = &owner {
            digest.update(path.to_string_lossy().as_bytes());
        } else {
            digest.update(std::process::id().to_le_bytes());
            digest.update(tab.id.to_le_bytes());
        }
        digest.update(target.index.to_le_bytes());
        for index in &target.path {
            digest.update(index.to_le_bytes());
        }
        digest.update(target.source.as_bytes());
        let key = format!("{:x}", digest.finalize());
        let directory = Arc::new(
            tempfile::Builder::new()
                .prefix("noteboard-document-image-")
                .tempdir()
                .map_err(|error| error.to_string())?,
        );
        let work = directory.clone();
        let source = target.source.clone();
        let wake = ui.waker();
        let (send, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("NoteBoard image source".into())
            .spawn(move || {
                let path = crate::rich::image_canvas::prepare_source(
                    &source,
                    owner.as_deref(),
                    work.path(),
                );
                if send.send(path).is_ok() {
                    wake.wake();
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self {
            parent: tab.id,
            target,
            revision,
            directory,
            key,
            preparation: Some(receive),
            source: None,
            applied: None,
        })
    }

    pub(crate) fn launch(&mut self) -> Result<Option<(&Path, &Path, &str)>, String> {
        if let Some(preparation) = &self.preparation {
            match preparation.try_recv() {
                Ok(result) => {
                    self.preparation = None;
                    self.source = Some(result?);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(None),
                Err(mpsc::TryRecvError::Disconnected) => return Err("图片准备已中断".into()),
            }
        }
        Ok(self
            .source
            .as_deref()
            .map(|path| (path, self.directory.path(), self.key.as_str())))
    }

    fn result(&self) -> Result<Option<PathBuf>, String> {
        let file = match File::open(self.directory.path().join("image.json")) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let path: PathBuf =
            serde_json::from_reader(file.take(128 * 1024)).map_err(|error| error.to_string())?;
        let root = noteboard_workspace::state_directory()
            .map_err(|error| error.to_string())?
            .join(noteboard_workspace::image_assets::RECOVERY_DIRECTORY);
        let path = noteboard_workspace::file_key(&path).map_err(|error| error.to_string())?;
        let root = noteboard_workspace::file_key(&root).map_err(|error| error.to_string())?;
        if path.parent() != Some(&root)
            || !noteboard_workspace::image_assets::is_recovery_image(&path)
            || !path.is_file()
        {
            return Err("无效的文档图片输出".into());
        }
        Ok(Some(path))
    }
}

impl Desktop {
    pub(super) fn apply_update_images(&mut self, ui: &mut Ui<'_>) -> Result<(), String> {
        for id in self.specialties.take_prepared_images() {
            let mut pending = self
                .specialties
                .document_images
                .remove(&id)
                .ok_or("暂存的文档图片编辑已关闭。")?;
            let result = self.apply_prepared_image(&mut pending);
            self.specialties.document_images.insert(id, pending);
            if result? {
                self.report("图片已更新到文档。", false);
                ui.request_repaint();
            }
        }
        Ok(())
    }

    fn apply_prepared_image(&mut self, pending: &mut Pending) -> Result<bool, String> {
        let path = pending.result()?.ok_or("找不到已保存的文档图片。")?;
        if pending.applied.as_ref() == Some(&path) {
            return Ok(false);
        }
        let reference = path.to_string_lossy().replace('\\', "/");
        self.apply_document_image(pending, &reference)?;
        pending.applied = Some(path);
        pending.target.source = reference.into();
        pending.revision = self
            .tab(pending.parent)
            .and_then(Revision::of)
            .ok_or("无法定位已更新图片的正文。")?;
        Ok(true)
    }

    pub(crate) fn edit_document_image(&mut self, id: TabId, mut target: Target, ui: &Ui<'_>) {
        if self.files.busy || self.saving.contains(&id) {
            return;
        }
        let Some(loaded) = self.tab_mut(id).and_then(Tab::ready_mut) else { return };
        let mut at = noteboard_document::SemanticAnchor {
            block_index: target.index,
            path: target.path.clone(),
            byte_in_value: 0,
        };
        if let Err(error) = crate::rich::switch_block(loaded, &mut at) {
            self.report(error, true);
            return;
        }
        target.index = at.block_index;
        if let Some((&editor, _)) = self
            .specialties
            .document_images
            .iter()
            .find(|(_, edit)| edit.parent == id && edit.target == target)
        {
            self.activate(editor, ui);
            return;
        }
        let Some(tab) = self.tab(id) else { return };
        let pending = match Pending::new(tab, target, ui) {
            Ok(pending) => pending,
            Err(error) => {
                self.report(format!("无法打开图片编辑：{error}"), true);
                return;
            }
        };
        let title = tab.title.clone();
        let frame = crate::rich::image_canvas::cached_frame(ui, &pending.target.source, tab.resource_path());
        let editor = self.next_tab_id();
        self.tabs.push(Tab::image_editor(editor, &title));
        self.specialties.stage_image(editor, frame);
        self.specialties.document_images.insert(editor, pending);
        self.activate(editor, ui);
    }

    pub(super) fn finish_document_image(&mut self, pending: Pending, ui: &Ui<'_>) -> bool {
        let path = match pending.result() {
            Ok(Some(path)) if pending.applied.as_ref() == Some(&path) => return false,
            Ok(Some(path)) => path,
            Ok(None) => return false,
            Err(error) => {
                self.report(format!("无法读取编辑后的图片：{error}"), true);
                return false;
            }
        };
        let reference = path.to_string_lossy().replace('\\', "/");
        let updated = self.apply_document_image(&pending, &reference);
        match updated {
            Ok(()) => {
                self.activate(pending.parent, ui);
                self.report("图片已更新到文档。", false);
            }
            Err(error) => {
                self.open_file(&path, ui);
                self.report(
                    format!("{error} 编辑后的图片已保留于 {}。", path.display()),
                    true,
                );
            }
        }
        true
    }

    fn apply_document_image(&mut self, pending: &Pending, reference: &str) -> Result<(), String> {
        let stale = || "正文在编辑图片时已变化。".to_owned();
        let tab = self
            .tab_mut(pending.parent)
            .filter(|tab| Revision::of(tab) == Some(pending.revision))
            .ok_or_else(stale)?;
        let loaded = tab.ready_mut().ok_or_else(stale)?;
        if loaded
            .block
            .as_ref()
            .is_some_and(|block| !block.source.is_saved())
        {
            return Err(stale());
        }
        loaded.sync_note()?;
        let note = loaded.note.as_mut().ok_or_else(stale)?;
        let revision = note.document.revision();
        note.document
            .replace_image_source(
                pending.target.index,
                &pending.target.path,
                &pending.target.source,
                reference,
            )
            .map_err(|error| error.to_string())?;
        if let Some((range, text)) = note.document.take_latest_edit(revision) {
            loaded.source.replace(range, &text);
            loaded.block = None;
        }
        Ok(())
    }
}
