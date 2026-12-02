//! Undo and redo a verified import while retaining the same on-disk object.
use super::{
    copy_entry::{CopyProof, fingerprint_tree, ordinary},
    guarded_rename,
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

struct StashedImport {
    directory: PathBuf,
    directory_identity: String,
    copy: PathBuf,
}

pub struct ImportRecord {
    path: PathBuf,
    parent_identity: String,
    proof: CopyProof,
    stashed: Option<StashedImport>,
}

static LIVE_STASHES: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
const STASH_PREFIX: &str = ".noteboard-import-recovery-";

fn key(path: &str) -> String {
    path.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub fn is_live_stash(path: &Path) -> bool {
    if !path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with(STASH_PREFIX))
    {
        return false;
    }
    let identity = LIVE_STASHES
        .lock()
        .ok()
        .and_then(|entries| entries.get(&key(&path.to_string_lossy())).cloned());
    identity.is_some_and(|expected| {
        guarded_rename::identity(path).is_some_and(|identity| identity == expected)
    })
}

impl ImportRecord {
    pub fn new(path: PathBuf, proof: CopyProof) -> Option<Self> {
        let parent = path.parent()?;
        ordinary(parent).ok()?.is_dir().then_some(())?;
        let parent_identity = guarded_rename::identity(parent)?;
        Some(Self {
            path,
            parent_identity,
            proof,
            stashed: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn check_parent(&self) -> Result<&Path, String> {
        let parent = self.path.parent().ok_or("无法确定导入位置")?;
        if ordinary(parent).is_ok_and(|metadata| metadata.is_dir())
            && guarded_rename::identity(parent).as_deref() == Some(self.parent_identity.as_str())
        {
            return Ok(parent);
        }
        Err("导入位置的文件夹已移动或被替换。".into())
    }

    fn matches_copy(&self, copy: &Path) -> bool {
        fingerprint_tree(copy).is_ok_and(|actual| actual == self.proof)
    }

    pub fn move_copy(&self, from: &Path, to: &Path) -> Result<(), String> {
        self.check_parent()?;
        guarded_rename::rename(from, to, Some(&self.proof.root_identity))?;
        Ok(())
    }

    pub fn undo(
        &mut self,
        relocate: impl FnOnce(&Self, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.stashed.is_some() {
            return Err("此导入副本已暂存。".into());
        }
        let parent = self.check_parent()?;
        let directory = tempfile::Builder::new()
            .prefix(STASH_PREFIX)
            .tempdir_in(parent)
            .map_err(|error| format!("无法创建导入暂存位置：{error}"))?;
        let directory_identity =
            guarded_rename::identity(directory.path()).ok_or("无法确认导入暂存位置")?;
        let copy = directory
            .path()
            .join(self.path.file_name().ok_or("无效的导入名称")?);
        // Keep the directory before moving data. TempDir's recursive cleanup
        // must never run on a directory once it can contain user data.
        let stashed = StashedImport {
            directory: directory.keep(),
            directory_identity,
            copy,
        };
        stashed.hide_while_tracked();
        if let Err(error) = relocate(self, &stashed.copy) {
            stashed.remove_empty();
            return Err(error);
        }
        if self.matches_copy(&stashed.copy) {
            self.stashed = Some(stashed);
            return Ok(());
        }
        if self.move_copy(&stashed.copy, &self.path).is_ok() {
            stashed.remove_empty();
            return Err("导入副本或其内容已改变，已保留在原位置。".into());
        }
        let message = format!(
            "导入副本已改变且原位置无法恢复，文件已保留在“{}”。",
            stashed.copy.display()
        );
        stashed.stop_hiding();
        self.stashed = Some(stashed);
        Err(message)
    }

    pub fn redo(
        &mut self,
        relocate: impl FnOnce(&Self, &Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let stashed = self.stashed.as_ref().ok_or("此导入副本已在工作区。")?;
        if !stashed.directory_matches() || !self.matches_copy(&stashed.copy) {
            stashed.stop_hiding();
            return Err(format!(
                "暂存副本已改变或不可读取，已保留暂存位置“{}”。",
                stashed.directory.display()
            ));
        }
        relocate(self, &stashed.copy)?;
        if let Some(stashed) = self.stashed.take() {
            stashed.remove_empty();
        }
        Ok(())
    }

    pub fn recycle_released_copy(&self) {
        let Some(stashed) = &self.stashed else {
            return;
        };
        if self.check_parent().is_ok()
            && stashed.directory_matches()
            && fs::read_dir(&stashed.directory).is_ok_and(|mut entries| {
                entries
                    .next()
                    .is_some_and(|entry| entry.is_ok_and(|entry| entry.path() == stashed.copy))
                    && entries.next().is_none()
            })
            && self.matches_copy(&stashed.copy)
        {
            // Recycle the containing folder so the OS can restore it with the
            // copied item, even after the window's undo history is discarded.
            if let Err(error) = trash::delete(&stashed.directory) {
                eprintln!(
                    "导入暂存副本已保留在 {}：{}",
                    stashed.directory.display(),
                    error
                );
            }
        }
    }
}

impl StashedImport {
    fn hide_while_tracked(&self) {
        if let Ok(mut entries) = LIVE_STASHES.lock() {
            entries.insert(
                key(&self.directory.to_string_lossy()),
                self.directory_identity.clone(),
            );
        }
    }

    fn stop_hiding(&self) {
        if let Ok(mut entries) = LIVE_STASHES.lock() {
            let path = key(&self.directory.to_string_lossy());
            if entries.get(&path) == Some(&self.directory_identity) {
                entries.remove(&path);
            }
        }
    }

    fn directory_matches(&self) -> bool {
        ordinary(&self.directory).is_ok_and(|metadata| metadata.is_dir())
            && guarded_rename::identity(&self.directory).as_deref()
                == Some(self.directory_identity.as_str())
    }

    fn remove_empty(&self) {
        if self.directory_matches() {
            let _ = fs::remove_dir(&self.directory);
        }
    }
}

impl Drop for StashedImport {
    fn drop(&mut self) {
        self.stop_hiding();
    }
}
