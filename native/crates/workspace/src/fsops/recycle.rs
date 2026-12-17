//! A receipt owns the identifier of one recycled object, never the object.
//! Dropping history leaves deleted files in the operating system's Recycle Bin.
use super::{
    copy_entry::{CopyProof, fingerprint_tree, ordinary},
    guarded_rename::identity,
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

#[cfg(windows)]
#[path = "recycle/windows.rs"]
mod platform;

#[cfg(not(windows))]
mod platform {
    use std::{
        ffi::{OsStr, OsString},
        path::{Path, PathBuf},
    };

    pub(super) fn recycle(_: &Path, _: &str) -> Result<OsString, String> {
        Err("当前系统暂不支持移到回收站。".into())
    }
    pub(super) fn restore(_: &OsStr, _: &Path, _: &str) -> Result<PathBuf, String> {
        Err("当前系统暂不支持从回收站恢复。".into())
    }
}

pub struct TrashRecord {
    path: PathBuf,
    parent: String,
    identity: String,
    state: State,
}

enum State {
    Recycled(OsString),
    Restored(Option<CopyProof>),
}

impl TrashRecord {
    pub fn delete(root: &Path, path: &Path) -> Result<Self, String> {
        ordinary(path)?;
        let path = crate::file_key(path).map_err(|error| error.to_string())?;
        let root = crate::file_key(root).map_err(|error| error.to_string())?;
        if !path.starts_with(&root) || path == root {
            return Err("只能删除当前工作区内的项目。".into());
        }
        let parent =
            identity(path.parent().ok_or("无法确定原文件夹。")?).ok_or("无法确认原文件夹。")?;
        let identity = identity(&path).ok_or("无法确认待删除项目。")?;
        let state = State::Recycled(platform::recycle(&path, &identity)?);
        Ok(Self {
            path,
            parent,
            identity,
            state,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn check_parent(&self) -> Result<(), String> {
        let parent = self.path.parent().ok_or("无法确定原文件夹。")?;
        if !ordinary(parent).is_ok_and(|meta| meta.is_dir())
            || identity(parent).as_ref() != Some(&self.parent)
        {
            return Err("原文件夹已移动或被替换。".into());
        }
        Ok(())
    }

    pub fn undo(&mut self) -> Result<(), String> {
        self.check_parent()?;
        let State::Recycled(id) = &self.state else {
            return Err("此项目已恢复。".into());
        };
        match fs::symlink_metadata(&self.path) {
            Ok(_) => return Err("原位置已有同名项目，文件仍在回收站。".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("无法检查恢复位置：{error}")),
        }
        let actual = platform::restore(id, &self.path, &self.identity)?;
        if actual != self.path || identity(&actual).as_ref() != Some(&self.identity) {
            return Err(format!(
                "原位置有冲突，恢复的项目位于“{}”。",
                actual.display()
            ));
        }
        self.state = State::Restored(fingerprint_tree(&self.path).ok());
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), String> {
        self.check_parent()?;
        let State::Restored(Some(proof)) = &self.state else {
            return Err("无法核对已恢复的项目，已取消重做。".into());
        };
        if proof.root_identity != self.identity
            || !fingerprint_tree(&self.path).is_ok_and(|actual| actual == *proof)
        {
            return Err("已恢复的项目或其内容已改变，已取消重做。".into());
        }
        self.state = State::Recycled(platform::recycle(&self.path, &self.identity)?);
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn restores_the_exact_version_even_when_two_items_share_a_path() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::file_key(temp.path()).unwrap();
        let path = root.join("同名文件.md");
        fs::write(&path, "第一版").unwrap();
        let mut first = TrashRecord::delete(&root, &path).unwrap();
        fs::write(&path, "第二版").unwrap();
        let mut second = TrashRecord::delete(&root, &path).unwrap();
        first.undo().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "第一版");
        fs::rename(&path, root.join("第一版.md")).unwrap();
        second.undo().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "第二版");
    }

    #[test]
    fn recycle_restore_and_redo_directory() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::file_key(temp.path()).unwrap();
        let path = root.join("待恢复");
        fs::create_dir(&path).unwrap();
        let child = path.join("原稿.md");
        fs::write(&child, "原始内容").unwrap();
        let mut record = TrashRecord::delete(&root, &path).unwrap();
        assert!(!path.exists());
        fs::write(&path, "新建文件").unwrap();
        assert!(record.undo().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "新建文件");
        fs::rename(&path, root.join("其他文件")).unwrap();
        record.undo().unwrap();
        assert_eq!(fs::read_to_string(&child).unwrap(), "原始内容");
        record.redo().unwrap();
        assert!(!path.exists());
        record.undo().unwrap();
        fs::write(&child, "后续改动").unwrap();
        assert!(record.redo().is_err());
        assert_eq!(fs::read_to_string(&child).unwrap(), "后续改动");
    }
}
