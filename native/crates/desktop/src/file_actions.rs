use noteboard_workspace::{
    file_key,
    fsops::{
        copy_entry::{contains_directory, copy_entry_with_proof, ordinary},
        guarded_rename::{identity, rename_document},
        import::ImportRecord,
        recycle::TrashRecord,
    },
};
use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct FileHistory {
    undo: Vec<Batch>,
    redo: Vec<Batch>,
    last_edit: u64,
}

pub(crate) struct Batch {
    pub root: PathBuf,
    pub order: u64,
    pub action: Action,
    pub entries: Vec<Receipt>,
}

pub(crate) enum Receipt {
    Move(Moved),
    Copy(ImportRecord),
    Trash(TrashRecord),
}

pub(crate) struct Moved {
    from: PathBuf,
    to: PathBuf,
    source_parent: String,
    target_parent: String,
    identity: String,
}

pub(crate) enum Plan {
    Trash {
        path: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    Copy {
        from: PathBuf,
        directory: PathBuf,
    },
    Create {
        root: PathBuf,
        name: String,
        folder: bool,
    },
}

pub(crate) enum Effect {
    Move { from: PathBuf, to: PathBuf },
    Park(PathBuf),
    Restore(PathBuf),
    Copy(PathBuf),
    Create { path: PathBuf, folder: bool },
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Rename,
    Move,
    Copy,
    Create,
    Trash,
}

pub(crate) struct Change {
    pub effect: Effect,
    pub receipt: Option<Receipt>,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub done: Vec<Change>,
    pub pending: Vec<Receipt>,
    pub failures: Vec<String>,
}

impl FileHistory {
    pub fn latest(&self, root: &Path, redo: bool) -> Option<&Batch> {
        let stack = if redo { &self.redo } else { &self.undo };
        stack.iter().rfind(|entry| entry.root == root)
    }

    pub fn take(&mut self, root: &Path, redo: bool) -> Option<Batch> {
        let stack = if redo { &mut self.redo } else { &mut self.undo };
        let index = stack.iter().rposition(|entry| entry.root == root)?;
        Some(stack.remove(index))
    }

    pub fn can_restore(&self, root: &Path, path: &Path) -> bool {
        self.redo
            .iter()
            .filter(|batch| batch.root == root)
            .any(|batch| {
                batch.entries.iter().any(|entry| {
                    entry
                        .import_path()
                        .is_some_and(|import| path.starts_with(import))
                })
            })
    }

    pub fn can_restore_trash(&self, root: &Path, path: &Path) -> bool {
        self.undo
            .iter()
            .filter(|batch| batch.root == root)
            .any(|batch| {
                batch.entries.iter().any(|entry| {
                    entry
                        .trash_path()
                        .is_some_and(|deleted| path.starts_with(deleted))
                })
            })
    }

    pub fn edited(&mut self, order: u64) -> Vec<Receipt> {
        self.last_edit = self.last_edit.max(order);
        self.redo
            .extract_if(.., |entry| entry.order < self.last_edit)
            .flat_map(|entry| entry.entries)
            .collect()
    }

    pub fn push(&mut self, batch: Batch, redo: bool) -> Vec<Receipt> {
        if batch.entries.is_empty() {
            return Vec::new();
        }
        if redo && batch.order < self.last_edit {
            return batch.entries;
        }
        let stack = if redo { &mut self.redo } else { &mut self.undo };
        let at = stack.partition_point(|entry| entry.order < batch.order);
        stack.insert(at, batch);
        if stack.len() > 50 {
            return stack.remove(0).entries;
        }
        Vec::new()
    }
}

impl Drop for FileHistory {
    fn drop(&mut self) {
        for entry in self
            .undo
            .drain(..)
            .chain(self.redo.drain(..))
            .flat_map(|batch| batch.entries)
        {
            entry.recycle();
        }
    }
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rename => "重命名",
            Self::Move => "移动",
            Self::Copy => "粘贴",
            Self::Create => "新建",
            Self::Trash => "删除",
        }
    }
}

impl Plan {
    pub fn execute(self, root: &Path) -> Result<Change, String> {
        match self {
            Self::Trash { path } => {
                let record = TrashRecord::delete(root, &path)?;
                Ok(Change {
                    effect: Effect::Park(record.path().to_path_buf()),
                    receipt: Some(Receipt::Trash(record)),
                })
            }
            Self::Move { from, to } => {
                let (from, to, source_parent, target_parent) = prepare_move(root, &from, &to)?;
                let id = rename_document(&from, &to, None)?;
                Ok(Change {
                    effect: Effect::Move {
                        from: from.clone(),
                        to: to.clone(),
                    },
                    receipt: id.map(|identity| {
                        Receipt::Move(Moved {
                            from,
                            to,
                            source_parent,
                            target_parent,
                            identity,
                        })
                    }),
                })
            }
            Self::Copy { from, directory } => {
                let directory = workspace_directory(root, &directory)?;
                let (path, proof) = copy_entry_with_proof(&from, &directory, true)?;
                let receipt = proof.and_then(|proof| ImportRecord::new(path.clone(), proof));
                Ok(Change {
                    effect: Effect::Copy(path),
                    receipt: receipt.map(Receipt::Copy),
                })
            }
            Self::Create {
                root: target,
                name,
                folder,
            } => {
                let directory = workspace_directory(root, &target)?;
                let path = directory.join(entry_name(&name)?);
                if folder {
                    std::fs::create_dir(&path).map_err(|error| error.to_string())?;
                } else {
                    noteboard_workspace::TextFile::create_new(&path, "")
                        .map_err(|error| error.to_string())?;
                }
                Ok(Change {
                    effect: Effect::Create { path, folder },
                    receipt: None,
                })
            }
        }
    }
}

impl Receipt {
    pub fn move_paths(&self, redo: bool) -> Option<(&Path, &Path)> {
        match self {
            Self::Move(move_) if redo => Some((&move_.from, &move_.to)),
            Self::Move(move_) => Some((&move_.to, &move_.from)),
            Self::Copy(_) | Self::Trash(_) => None,
        }
    }

    pub fn import_path(&self) -> Option<&Path> {
        match self {
            Self::Copy(record) => Some(record.path()),
            Self::Move(_) | Self::Trash(_) => None,
        }
    }

    pub fn trash_path(&self) -> Option<&Path> {
        match self {
            Self::Trash(record) => Some(record.path()),
            _ => None,
        }
    }

    pub fn replay(&mut self, redo: bool) -> Result<Effect, String> {
        if let Self::Trash(record) = self {
            return if redo {
                record.redo()?;
                Ok(Effect::Park(record.path().to_path_buf()))
            } else {
                record.undo()?;
                Ok(Effect::Restore(record.path().to_path_buf()))
            };
        }
        if let Self::Move(move_) = self {
            let (from, to) = if redo {
                (&move_.from, &move_.to)
            } else {
                (&move_.to, &move_.from)
            };
            if parent_identity(&move_.from)? != move_.source_parent
                || parent_identity(&move_.to)? != move_.target_parent
            {
                return Err("原文件夹已移动或被替换。".into());
            }
            rename_document(from, to, Some(&move_.identity))?;
            return Ok(Effect::Move {
                from: from.clone(),
                to: to.clone(),
            });
        }
        let Self::Copy(record) = self else {
            unreachable!()
        };
        if redo {
            record.redo(|record, source| record.move_copy(source, record.path()))?;
            Ok(Effect::Restore(record.path().to_path_buf()))
        } else {
            record.undo(|record, target| record.move_copy(record.path(), target))?;
            Ok(Effect::Park(record.path().to_path_buf()))
        }
    }

    pub fn recycle(self) {
        if let Self::Copy(record) = self {
            record.recycle_released_copy();
        }
    }
}

pub(crate) fn execute(root: &Path, plans: Vec<Plan>) -> Changes {
    let mut changes = Changes::default();
    let deleting = plans.iter().all(|plan| matches!(plan, Plan::Trash { .. }));
    for plan in plans {
        match plan.execute(root) {
            Ok(change) => changes.done.push(change),
            Err(error) if deleting => {
                changes.failures.push(error);
                changes.rollback_trash(false);
                changes.pending.clear();
                break;
            }
            Err(error) => changes.failures.push(error),
        }
    }
    changes
}

pub(crate) fn replay(mut entries: Vec<Receipt>, redo: bool) -> Changes {
    let mut changes = Changes::default();
    let deleting = entries
        .iter()
        .all(|entry| matches!(entry, Receipt::Trash(_)));
    if !redo {
        entries.reverse();
    }
    let mut entries = entries.into_iter();
    while let Some(mut receipt) = entries.next() {
        match receipt.replay(redo) {
            Ok(effect) => changes.done.push(Change {
                effect,
                receipt: Some(receipt),
            }),
            Err(error) => {
                changes.failures.push(error);
                if deleting {
                    changes.rollback_trash(!redo);
                    changes.pending.push(receipt);
                    changes.pending.extend(entries);
                    break;
                }
                changes.pending.push(receipt);
            }
        }
    }
    if !redo {
        changes.pending.reverse();
    }
    changes
}

impl Changes {
    // Keep history aligned with disk even if a second error prevents rollback.
    fn rollback_trash(&mut self, redo: bool) {
        let mut restored = Vec::new();
        for mut change in std::mem::take(&mut self.done).into_iter().rev() {
            let mut receipt = change.receipt.take().expect("tracked trash operation");
            match receipt.replay(redo) {
                Ok(_) => restored.push(receipt),
                Err(error) => {
                    self.failures.push(error);
                    change.receipt = Some(receipt);
                    self.done.push(change);
                }
            }
        }
        self.done.reverse();
        self.pending.extend(restored.into_iter().rev());
    }
}

pub(crate) fn rename_target(from: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(from.with_file_name(entry_name(name)?))
}

pub(crate) fn entry_name(name: &str) -> Result<&str, String> {
    let mut components = Path::new(name).components();
    if components.next() != Some(Component::Normal(OsStr::new(name)))
        || components.next().is_some()
        || name.contains('\0')
        || cfg!(windows)
            && (name.ends_with([' ', '.'])
                || name.chars().any(|ch| ch < ' ' || "<>:\"|?*".contains(ch)))
    {
        return Err("请输入有效的文件名。".into());
    }
    Ok(name)
}

fn workspace_directory(root: &Path, directory: &Path) -> Result<PathBuf, String> {
    let path = file_key(directory).map_err(|error| format!("无法打开目标文件夹：{error}"))?;
    if !path.is_dir() || !contains_directory(root, &path) {
        return Err("请选择当前工作区内的目标文件夹。".into());
    }
    Ok(path)
}

fn parent_identity(path: &Path) -> Result<String, String> {
    let parent = path.parent().ok_or("该位置没有上级文件夹。")?;
    if !ordinary(parent)?.is_dir() {
        return Err("上级路径已不是文件夹。".into());
    }
    identity(parent).ok_or_else(|| "无法确认上级文件夹。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn trash_batch_rolls_back_and_preserves_the_retry_order() {
        use std::fs;
        let temporary = tempfile::tempdir().unwrap();
        let root = file_key(temporary.path()).unwrap();
        let a = root.join("甲.md");
        let b = root.join("乙.md");
        fs::write(&a, "甲").unwrap();
        let plans = || {
            vec![
                Plan::Trash { path: a.clone() },
                Plan::Trash { path: b.clone() },
            ]
        };
        let failed = execute(&root, plans());
        assert!(failed.done.is_empty() && !failed.failures.is_empty());
        assert_eq!(fs::read_to_string(&a).unwrap(), "甲");

        fs::write(&b, "乙").unwrap();
        let deleted = execute(&root, plans());
        assert!(deleted.failures.is_empty(), "{:?}", deleted.failures);
        assert!(!a.exists() && !b.exists());
        let entries = deleted
            .done
            .into_iter()
            .map(|change| change.receipt.unwrap())
            .collect();
        fs::write(&a, "同名文件").unwrap();
        let failed = replay(entries, false);
        assert!(failed.done.is_empty() && !failed.failures.is_empty());
        assert_eq!(fs::read_to_string(&a).unwrap(), "同名文件");
        assert!(!b.exists());
        assert_eq!(failed.pending.len(), 2);
        assert_eq!(failed.pending[0].trash_path(), Some(a.as_path()));
        assert_eq!(failed.pending[1].trash_path(), Some(b.as_path()));
        fs::rename(&a, root.join("保留.md")).unwrap();
        let restored = replay(failed.pending, false);
        assert!(restored.failures.is_empty(), "{:?}", restored.failures);
        assert_eq!(fs::read_to_string(&a).unwrap(), "甲");
        assert_eq!(fs::read_to_string(&b).unwrap(), "乙");
    }

    #[test]
    fn creates_workspace_entries_and_keeps_existing_content() {
        let temporary = tempfile::tempdir().unwrap();
        let root = file_key(temporary.path()).unwrap();
        let create = |name: &str, folder: bool| {
            Plan::Create {
                root: root.clone(),
                name: name.to_owned(),
                folder,
            }
            .execute(&root)
        };
        create("参考", true).unwrap();
        create("原稿.txt", false).unwrap();
        let original = root.join("原稿.txt");
        std::fs::write(&original, "保留内容").unwrap();
        assert!(create("原稿.txt", false).is_err());
        assert!(create("参考", true).is_err());
        assert!(create("../越界", false).is_err());
        assert!(root.join("参考").is_dir());
        assert_eq!(std::fs::read_to_string(original).unwrap(), "保留内容");
    }
}

fn prepare_move(
    root: &Path,
    from: &Path,
    to: &Path,
) -> Result<(PathBuf, PathBuf, String, String), String> {
    let source_kind = ordinary(from)?;
    let from = file_key(from).map_err(|error| error.to_string())?;
    let parent = workspace_directory(root, to.parent().ok_or("请选择目标文件夹。")?)?;
    let to = parent.join(to.file_name().ok_or("目标文件名无效。")?);
    if from == to {
        return Err("项目已经位于目标位置。".into());
    }
    if from == root {
        return Err("无法移动当前工作区文件夹。".into());
    }
    if source_kind.is_dir() && contains_directory(&from, &parent) {
        return Err("不能把文件夹移动到它的子文件夹中。".into());
    }
    let source_parent = parent_identity(&from)?;
    let target_parent = parent_identity(&to)?;
    Ok((from, to, source_parent, target_parent))
}
