use super::{Desktop, Files};
use crate::tree::TreeRow;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

// Keep the lead item separate so ordinary single selection needs no set or
// full-tree traversal. The anchor stays fixed while a Shift range changes.
#[derive(Default)]
pub(super) struct Selection {
    others: HashSet<PathBuf>,
    anchor: Option<PathBuf>,
}

impl Files {
    pub fn replace_selection(&mut self, path: Option<PathBuf>) {
        self.selection = Selection::default();
        self.selected = path;
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.selected.as_deref() == Some(path) || self.selection.others.contains(path)
    }

    pub fn multiple(&self) -> bool {
        !self.selection.others.is_empty()
    }

    pub fn selection_count(&self) -> usize {
        self.selection.others.len() + usize::from(self.selected.is_some())
    }

    fn lead(&mut self, path: PathBuf) {
        self.selection.others.remove(&path);
        if let Some(old) = self.selected.replace(path)
            && self.selected.as_ref() != Some(&old)
        {
            self.selection.others.insert(old);
        }
    }
}

impl Desktop {
    pub fn pick_tree_row(&mut self, path: PathBuf, range: bool, additive: bool) {
        let Some(root) = self.tree.root.as_ref() else {
            return;
        };
        let rows = &self.tree.rows;
        let files = &mut self.files;
        files.focused = true;
        if files.selected.as_ref() == Some(root) {
            files.selected = None;
        }
        if range {
            let anchor = files.selection.anchor.as_ref().or(files.selected.as_ref());
            let end = rows.iter().position(|row| row.path == path);
            let start = anchor.and_then(|p| rows.iter().position(|row| &row.path == p));
            let (Some(start), Some(end)) = (start, end) else {
                files.replace_selection(Some(path));
                return;
            };
            if !additive {
                files.replace_selection(None);
            }
            files.selection.anchor = Some(rows[start].path.clone());
            files.lead(path);
            files.selection.others.extend(
                rows[start.min(end)..=start.max(end)]
                    .iter()
                    .filter(|r| Some(&r.path) != files.selected.as_ref())
                    .map(|r| r.path.clone()),
            );
        } else if additive {
            files.selection.anchor = Some(path.clone());
            if files.selected.as_ref() == Some(&path) {
                let next = rows
                    .iter()
                    .find(|row| files.selection.others.contains(&row.path));
                if let Some(row) = next {
                    files.selection.others.remove(&row.path);
                    files.selected = Some(row.path.clone());
                } else {
                    files.replace_selection(Some(root.clone()));
                }
            } else if !files.selection.others.remove(&path) {
                files.lead(path);
            }
        } else {
            files.replace_selection(Some(path));
        }
    }

    pub fn select_all_rows(&mut self) {
        let Some(first) = self.tree.rows.first() else {
            return;
        };
        self.files.replace_selection(Some(first.path.clone()));
        self.files
            .selection
            .others
            .extend(self.tree.rows.iter().skip(1).map(|r| r.path.clone()));
        self.files.focused = true;
    }

    /// Preserve tree order for text and file operations, even when the user
    /// selected out of order. A selected directory already includes its children
    /// for filesystem operations, but text copy should list every selected row.
    pub fn selected_rows(&self) -> impl Iterator<Item = &TreeRow> {
        self.tree
            .rows
            .iter()
            .filter(|row| self.files.contains(&row.path))
    }

    pub fn file_targets(&self, path: &Path) -> Vec<PathBuf> {
        let Some(root) = self.tree.root.as_ref() else {
            return Vec::new();
        };
        if path == root || !path.starts_with(root) {
            return Vec::new();
        }
        if !self.files.multiple() || !self.files.contains(path) {
            return vec![path.to_path_buf()];
        }
        let mut directory: Option<&Path> = None;
        let mut paths = Vec::with_capacity(self.files.selection_count());
        for row in self.selected_rows() {
            if directory.is_some_and(|parent| row.path.starts_with(parent)) {
                continue;
            }
            directory = row.is_dir.then_some(&row.path);
            paths.push(row.path.clone());
        }
        paths
    }
}
