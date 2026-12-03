use noteboard_workspace::DirectoryEntry;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

pub(crate) struct Tree {
    pub root: Option<PathBuf>,
    pub rows: Vec<TreeRow>,
    directories: BTreeMap<PathBuf, Option<Vec<DirectoryEntry>>>,
    pub generation: u64,
    pub show_hidden: bool,
    pub scroll: f32,
    pub locate: Option<PathBuf>,
    pub focus_request: Option<PathBuf>,
    pub keyboard_focus: bool,
}

pub(crate) struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: u16,
    pub is_dir: bool,
    pub expanded: bool,
}

impl Tree {
    pub fn new(root: Option<PathBuf>, expanded: Vec<PathBuf>) -> Self {
        let mut directories = BTreeMap::new();
        if let Some(root) = &root {
            directories.insert(root.clone(), None);
            directories.extend(
                expanded
                    .into_iter()
                    .filter(|path| path.starts_with(root))
                    .map(|path| (path, None)),
            );
        }
        Self {
            root,
            rows: Vec::new(),
            directories,
            generation: 0,
            show_hidden: false,
            scroll: 0.0,
            locate: None,
            focus_request: None,
            keyboard_focus: false,
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.directories.keys().cloned().collect()
    }

    pub fn reset(&mut self, root: PathBuf) {
        let generation = self.generation.wrapping_add(1);
        let show_hidden = self.show_hidden;
        *self = Self::new(Some(root), Vec::new());
        self.generation = generation;
        self.show_hidden = show_hidden;
    }

    pub fn reload(&mut self, relocations: &[(PathBuf, PathBuf)], removed: &[PathBuf]) {
        let generation = self.generation.wrapping_add(1);
        let show_hidden = self.show_hidden;
        let locate = self.locate.take();
        let expanded = self
            .paths()
            .into_iter()
            .filter_map(|mut path| {
                for (from, to) in relocations {
                    if let Ok(relative) = path.strip_prefix(from) {
                        path = if relative.as_os_str().is_empty() {
                            to.clone()
                        } else {
                            to.join(relative)
                        };
                    }
                }
                (!removed.iter().any(|removed| path.starts_with(removed))).then_some(path)
            })
            .collect();
        *self = Self::new(self.root.clone(), expanded);
        self.generation = generation;
        self.show_hidden = show_hidden;
        self.locate = locate;
    }

    pub fn toggle(&mut self, path: &Path) -> bool {
        if self.directories.remove(path).is_some() {
            self.directories
                .retain(|directory, _| !directory.starts_with(path));
            self.rebuild();
            return false;
        }
        self.directories.insert(path.to_owned(), None);
        self.rebuild();
        true
    }

    pub fn is_expanded(&self, path: &Path) -> bool {
        self.directories.contains_key(path)
    }

    pub fn reveal(&mut self, path: &Path) {
        if let Some(root) = &self.root {
            let start = if path.is_dir() {
                Some(path)
            } else {
                path.parent()
            };
            for directory in start
                .into_iter()
                .flat_map(Path::ancestors)
                .take_while(|dir| dir.starts_with(root))
            {
                self.directories
                    .entry(directory.to_path_buf())
                    .or_insert(None);
            }
            self.rebuild();
        }
    }

    pub fn update(
        &mut self,
        generation: u64,
        path: &Path,
        entries: io::Result<Vec<DirectoryEntry>>,
    ) -> Result<(), String> {
        if generation != self.generation {
            return Ok(());
        }
        let Some(directory) = self.directories.get_mut(path) else {
            return Ok(());
        };
        *directory = Some(entries.map_err(|error| error.to_string())?);
        self.rebuild();
        Ok(())
    }

    fn rebuild(&mut self) {
        fn visit(
            map: &BTreeMap<PathBuf, Option<Vec<DirectoryEntry>>>,
            path: &Path,
            depth: u16,
            rows: &mut Vec<TreeRow>,
        ) {
            if let Some(Some(entries)) = map.get(path) {
                for entry in entries {
                    let expanded = entry.is_dir && map.contains_key(&entry.path);
                    rows.push(TreeRow {
                        path: entry.path.clone(),
                        name: entry.name.clone(),
                        depth,
                        is_dir: entry.is_dir,
                        expanded,
                    });
                    if expanded {
                        visit(map, &entry.path, depth.saturating_add(1), rows);
                    }
                }
            }
        }
        self.rows.clear();
        if let Some(root) = &self.root {
            visit(&self.directories, root, 0, &mut self.rows);
        }
    }
}
