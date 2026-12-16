use crate::{DirectoryEntry, fsops::import::is_live_stash, natural_compare};
use std::{
    collections::VecDeque,
    fs::{self, DirEntry},
    io,
    path::{Path, PathBuf},
};

pub const MAX_WORKSPACE_ENTRIES: usize = 8_000;
const MAX_DIRECTORIES: usize = 256;
const MAX_DEPTH: usize = 24;

pub struct WorkspaceFiles {
    pub paths: Vec<PathBuf>,
    pub limited: bool,
}

pub struct FolderMenu {
    pub entries: Vec<DirectoryEntry>,
}

pub fn workspace_files(
    root: &Path,
    show_hidden: bool,
    still_needed: impl Fn() -> bool,
) -> io::Result<WorkspaceFiles> {
    collect_files(root, show_hidden, MAX_WORKSPACE_ENTRIES, still_needed)
}

fn collect_files(
    root: &Path,
    show_hidden: bool,
    mut remaining: usize,
    still_needed: impl Fn() -> bool,
) -> io::Result<WorkspaceFiles> {
    if !root.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "工作区路径必须是绝对路径",
        ));
    }
    let mut directories = VecDeque::from([(root.to_path_buf(), 0)]);
    let mut scheduled = 1;
    let mut result = WorkspaceFiles {
        paths: Vec::new(),
        limited: false,
    };
    while let Some((directory, depth)) = directories.pop_front() {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if depth == 0 => return Err(error),
            Err(_) => continue,
        };
        for entry in entries {
            if !still_needed() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if remaining == 0 {
                result.limited = true;
                return Ok(result);
            }
            remaining -= 1;
            let Ok(entry) = entry else { continue };
            let Some(item) = navigable(entry, show_hidden) else {
                continue;
            };
            if !item.is_dir {
                result.paths.push(item.path);
            } else if depth >= MAX_DEPTH || scheduled >= MAX_DIRECTORIES {
                result.limited = true;
            } else {
                directories.push_back((item.path, depth + 1));
                scheduled += 1;
            }
        }
    }
    Ok(result)
}

pub fn folder_menu(
    path: &Path,
    show_hidden: bool,
    still_needed: impl Fn() -> bool,
) -> io::Result<FolderMenu> {
    if !still_needed() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(path)? {
        if !still_needed() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some(item) = navigable(entry?, show_hidden) {
            entries.push(item);
        }
    }
    if !still_needed() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| natural_compare(&a.name, &b.name))
    });
    Ok(FolderMenu { entries })
}

fn navigable(entry: DirEntry, show_hidden: bool) -> Option<DirectoryEntry> {
    let name = entry.file_name();
    let path = entry.path();
    if name.eq_ignore_ascii_case(".git")
        || (!show_hidden && name.to_string_lossy().starts_with('.'))
        || is_live_stash(&path)
    {
        return None;
    }
    let metadata = entry.metadata().ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Do not descend into junctions or list an alias of a file outside the workspace.
        let attributes = metadata.file_attributes();
        if attributes & 0x400 != 0 || !show_hidden && attributes & 0x2 != 0 {
            return None;
        }
    }
    if metadata.is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return None;
    }
    Some(DirectoryEntry {
        path,
        name: name.to_string_lossy().into_owned(),
        is_dir: metadata.is_dir(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_nested_files_with_visibility_and_entry_budget() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("nested")).unwrap();
        fs::create_dir(root.path().join(".git")).unwrap();
        for path in ["root.md", "nested/page.md", ".notes.md", ".git/index"] {
            fs::write(root.path().join(path), "").unwrap();
        }
        let files =
            |show_hidden, budget| collect_files(root.path(), show_hidden, budget, || true).unwrap();
        let visible = files(false, 16);
        assert_eq!(visible.paths.len(), 2);
        assert!(visible.paths.iter().any(|path| path.ends_with("page.md")));
        assert!(!visible.limited);
        assert_eq!(files(true, 16).paths.len(), 3);
        let partial = files(false, 1);
        assert!(partial.limited);
        assert!(partial.paths.len() <= 1);
    }

    #[test]
    fn limits_directory_traversal_and_browse_to_current_folder() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..(MAX_DIRECTORIES + 20) {
            let folder = root.path().join(format!("notes{index}"));
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("entry.md"), "").unwrap();
        }
        let found = workspace_files(root.path(), false, || true).unwrap();
        assert_eq!(found.paths.len(), MAX_DIRECTORIES - 1);
        assert!(found.limited);
        let menu = folder_menu(root.path(), false, || true).unwrap();
        assert_eq!(menu.entries.len(), MAX_DIRECTORIES + 20);
        assert!(menu.entries.iter().all(|entry| entry.is_dir));
        assert_eq!(menu.entries[2].name, "notes2");
        assert_eq!(
            workspace_files(root.path(), false, || false)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn folder_menu_lists_every_direct_child_in_natural_order() {
        let root = tempfile::tempdir().unwrap();
        for name in ["notes10", "notes2", ".git"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        for index in 0..=MAX_WORKSPACE_ENTRIES {
            fs::write(root.path().join(format!("page{index}.md")), "").unwrap();
        }
        fs::write(root.path().join(".private.md"), "").unwrap();
        fs::write(root.path().join("notes2/nested.md"), "").unwrap();

        let menu = folder_menu(root.path(), false, || true).unwrap();
        assert_eq!(menu.entries.len(), MAX_WORKSPACE_ENTRIES + 3);
        assert_eq!(menu.entries[0].name, "notes2");
        assert_eq!(menu.entries[1].name, "notes10");
        assert_eq!(menu.entries[12].name, "page10.md");
        assert_eq!(
            menu.entries.last().unwrap().name,
            format!("page{MAX_WORKSPACE_ENTRIES}.md")
        );
        let show_hidden = folder_menu(root.path(), true, || true).unwrap();
        assert_eq!(show_hidden.entries.len(), menu.entries.len() + 1);
        assert_eq!(show_hidden.entries[2].name, ".private.md");
    }

    #[test]
    fn folder_menu_cancels_an_in_progress_scan() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("page1.md"), "").unwrap();
        fs::write(root.path().join("page2.md"), "").unwrap();
        let checks = std::cell::Cell::new(0);
        let menu = folder_menu(root.path(), false, || {
            checks.set(checks.get() + 1);
            checks.get() < 3
        });
        assert_eq!(menu.err().unwrap().kind(), io::ErrorKind::Interrupted);
    }
}
