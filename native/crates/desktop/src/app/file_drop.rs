use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use cpui::{CursorIcon, DropEffect, Rect, Ui};
use serde_json::{Value, json};

use crate::{session::View, tab::TabId};
use crate::rich::placement::{Origin, Via};
use noteboard_document::{PlaceSource, PlaceTarget};

use super::{Desktop, Work};

const MAX_PATHS: usize = 256;
const FOLDER_HOVER_DELAY: Duration = Duration::from_millis(650);
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
pub(crate) type Point = (f32, f32);

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(crate) struct Layout {
    pub titlebar: Option<Rect>,
    pub home: Option<Rect>,
    pub note: Option<(TabId, Rect)>,
    pub explorer: Option<Explorer>,
    pub blocked: bool,
}

pub(crate) struct Explorer {
    pub root: PathBuf,
    pub rect: Rect,
    pub rows: Vec<Row>,
    pub scrollbar: Option<Rect>,
}

pub(crate) struct Row {
    pub path: PathBuf,
    pub folder: bool,
    pub rect: Rect,
}

#[derive(Clone)]
pub(crate) enum Destination {
    Open,
    Folder { root: PathBuf, directory: PathBuf },
    Note(TabId),
    Unavailable,
}

impl Layout {
    fn hover_destination(&self, at: Point, paths: &[PathBuf]) -> Destination {
        if paths.is_empty() || paths.len() > MAX_PATHS {
            return Destination::Unavailable;
        }
        match self.destination(at) {
            Destination::Note(_) if !all_images(paths) => Destination::Unavailable,
            destination => destination,
        }
    }

    pub fn destination(&self, at: Point) -> Destination {
        if self.blocked {
            return Destination::Unavailable;
        }
        if let Some(tree) = &self.explorer
            && contains(tree.rect, at)
        {
            if tree
                .scrollbar
                .is_some_and(|scrollbar| contains(scrollbar, at))
            {
                return Destination::Unavailable;
            }
            let directory = tree
                .rows
                .iter()
                .find(|row| contains(row.rect, at))
                .and_then(|row| {
                    if row.folder {
                        Some(row.path.as_path())
                    } else {
                        row.path.parent()
                    }
                })
                .unwrap_or(&tree.root);
            return Destination::Folder {
                root: tree.root.clone(),
                directory: directory.to_path_buf(),
            };
        }
        if [self.titlebar, self.home]
            .into_iter()
            .flatten()
            .any(|rect| contains(rect, at))
        {
            return Destination::Open;
        }
        if let Some((id, rect)) = self.note
            && contains(rect, at)
        {
            return Destination::Note(id);
        }
        Destination::Unavailable
    }
}

impl Explorer {
    fn edge_scroll(&self, at: Point, scroll: f32, content_height: f32) -> Option<f32> {
        let view = self.scrollbar?;
        if !contains(self.rect, at) || at.1 < view.y || at.1 > view.bottom() {
            return None;
        }
        let delta = if at.1 < view.y + 22.0 {
            -7.0
        } else if at.1 > view.bottom() - 22.0 {
            7.0
        } else {
            return None;
        };
        Some((scroll + delta).clamp(0.0, (content_height - view.h).max(0.0)))
    }
}

fn contains(rect: Rect, (x, y): Point) -> bool {
    rect.x <= x && x < rect.right() && rect.y <= y && y < rect.bottom()
}

#[derive(Default)]
pub(crate) struct Drops {
    external_hover: Option<PathBuf>,
    /// The note showing where dragged images would land.
    placing: Option<TabId>,
    gesture: Option<Gesture>,
    internal_hover: Option<PathBuf>,
    spring: Option<(PathBuf, Instant)>,
    temporary_folders: Vec<PathBuf>,
    pending_folder: Option<PathBuf>,
    #[cfg(test)]
    pub image_staging: Option<PathBuf>,
}

struct Gesture {
    root: PathBuf,
    sources: Vec<PathBuf>,
    start: Point,
    moved: bool,
}

impl Gesture {
    fn move_target(
        &self,
        layout: &Layout,
        at: Point,
        current_root: Option<&Path>,
    ) -> Option<PathBuf> {
        let Destination::Folder { root, directory } = layout.destination(at) else {
            return None;
        };
        (root == self.root
            && current_root == Some(root.as_path())
            && !self
                .sources
                .iter()
                .any(|source| directory.starts_with(source))
            && self
                .sources
                .iter()
                .any(|source| source.parent() != Some(directory.as_path())))
        .then_some(directory)
    }
}

impl Drops {
    fn image_staging(&self) -> Result<PathBuf, String> {
        #[cfg(test)]
        if let Some(directory) = &self.image_staging {
            return Ok(directory.clone());
        }
        noteboard_workspace::state_directory()
            .map(|directory| directory.join("crash-drafts"))
            .map_err(|error| error.to_string())
    }

    pub fn start_move(&mut self, root: &Path, sources: Vec<PathBuf>, at: Point) {
        self.gesture = (!sources.is_empty()).then(|| Gesture {
            root: root.to_owned(),
            sources,
            start: at,
            moved: false,
        });
    }

    pub fn dragging(&self, pointer: Option<Point>) -> bool {
        self.gesture
            .as_ref()
            .is_some_and(|drag| drag.moved || pointer.is_some_and(|at| distant(drag.start, at)))
    }

    pub fn folder_hover(&self) -> Option<PathBuf> {
        self.external_hover
            .as_ref()
            .or(self.internal_hover.as_ref())
            .cloned()
    }

    pub fn hover_path_hint(&self) -> Option<(String, bool)> {
        let path = self.folder_hover()?;
        let verb = if self.external_hover.is_none() {
            "移动到"
        } else {
            "复制到"
        };
        Some((format!("{verb} {}", super::display_path(&path)), false))
    }

    fn hover_point(&self, external: Option<Point>, pointer: Option<Point>) -> Option<Point> {
        if let Some(at) = external {
            return self.external_hover.is_some().then_some(at);
        }
        pointer.filter(|_| self.dragging(pointer))
    }
}

fn distant(a: Point, b: Point) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) >= 5.0
}

pub(super) struct ImageDrop {
    id: TabId,
    revision: u64,
    target: PlaceTarget,
}

impl Desktop {
    pub(crate) fn route_file_drops(&mut self, ui: &mut Ui<'_>, layout: Layout) {
        self.route_external_hover(ui, &layout);
        self.route_internal_move(ui, &layout);
        self.scroll_drop_tree(ui, &layout);
        if !layout.blocked {
            // Native drops have their own release point. Winit and offscreen input only
            // provide the legacy paths and pointer. Never consume both representations.
            let (at, paths) = match (ui.dropped_info(), ui.dropped_data()) {
                (Some(info), Some(data)) => (Some(info.at), data.files.as_slice()),
                _ => (ui.pointer(), ui.dropped_files()),
            };
            if !paths.is_empty() {
                if let Some(at) = at {
                    self.finish_file_drop(at, paths.to_vec(), layout.destination(at), ui);
                } else {
                    self.report("请将文件拖到顶部标签栏或主页打开。", false);
                }
            }
        }
        self.advance_drop_folders(ui, layout.blocked);
    }

    fn route_external_hover(&mut self, ui: &mut Ui<'_>, layout: &Layout) {
        let mut folder = None;
        let mut placing = None;
        if let Some(hover) = ui.drop_hover() {
            let destination = layout.hover_destination(hover.at, ui.drop_hover_paths());
            let accepted = match destination {
                Destination::Open => !self.files.busy,
                Destination::Folder { root, directory }
                    if self
                        .can_change_files(ui)
                        .is_ok_and(|current| current == root) =>
                {
                    folder = Some(directory);
                    true
                }
                Destination::Note(id) => {
                    placing = Some(id);
                    let count = ui.drop_hover_paths().len();
                    self.note_placement(id, hover.at, count, ui).is_some()
                }
                _ => false,
            };
            ui.set_drop_effect(if accepted {
                DropEffect::Copy
            } else {
                DropEffect::None
            });
        }
        if self.drops.gesture.is_none() {
            self.end_placement(placing);
        }
        // The tree and status bar were already painted when the layout became available.
        if self.drops.external_hover != folder {
            self.drops.external_hover = folder;
            ui.request_repaint();
        }
    }

    fn route_internal_move(&mut self, ui: &mut Ui<'_>, layout: &Layout) {
        if layout.blocked
            || ui.input().cancel
            || ui.key_pressed(cpui::Key::Escape)
            || self.files.busy
        {
            self.drops.gesture = None;
            if self.drops.internal_hover.take().is_some() {
                ui.request_repaint();
            }
            return;
        }
        let Some(drag) = &mut self.drops.gesture else {
            return;
        };
        let pointer = ui.pointer();
        if let Some(at) = pointer {
            drag.moved |= distant(drag.start, at);
        }
        let destination = pointer
            .filter(|_| drag.moved)
            .and_then(|at| drag.move_target(layout, at, self.tree.root.as_deref()));
        // Images dragged from the sidebar onto the note are copied into it.
        let note = pointer
            .filter(|_| drag.moved && all_images(&drag.sources))
            .and_then(|at| match layout.destination(at) {
                Destination::Note(id) => Some((id, at)),
                _ => None,
            });
        let count = drag.sources.len();
        let placement = note.and_then(|(id, at)| self.note_placement(id, at, count, ui));
        self.end_placement(note.map(|(id, _)| id));
        let hover = if ui.input().released || !ui.input().down {
            let Some(drag) = self.drops.gesture.take() else { return };
            self.end_placement(None);
            if ui.input().released
                && let (Some((id, at)), Some(_)) = (note, &placement)
            {
                self.begin_image_drop(id, at, drag.sources, ui);
            } else if ui.input().released
                && let Some(directory) = destination
            {
                if let Err(error) = self.move_files(drag.sources, &directory, None, ui) {
                    self.report(error, true);
                } else {
                    self.drops.pending_folder = Some(directory);
                }
            }
            None
        } else {
            if self.drops.gesture.as_ref().is_some_and(|drag| drag.moved) {
                ui.set_drag_cursor(if placement.is_some() {
                    CursorIcon::Copy
                } else if destination.is_some() {
                    CursorIcon::Move
                } else {
                    CursorIcon::NotAllowed
                });
            }
            destination
        };
        if self.drops.internal_hover != hover {
            self.drops.internal_hover = hover;
            ui.request_repaint();
        }
    }

    fn finish_file_drop(
        &mut self,
        at: Point,
        paths: Vec<PathBuf>,
        destination: Destination,
        ui: &mut Ui<'_>,
    ) {
        if paths.len() > MAX_PATHS {
            self.report("一次最多拖入 256 项，请分批拖入。", true);
            return;
        }
        match destination {
            Destination::Open => self.open_paths(paths, ui),
            Destination::Folder { root, directory } if self.tree.root.as_ref() == Some(&root) => {
                if let Err(error) = self.copy_files(paths, &directory, ui) {
                    self.report(error, true);
                } else {
                    self.drops.pending_folder = Some(directory);
                }
            }
            Destination::Note(id) => self.begin_image_drop(id, at, paths, ui),
            _ => self.report("请将文件拖到顶部标签栏或主页打开。", false),
        }
    }

    fn advance_drop_folders(&mut self, ui: &mut Ui<'_>, blocked: bool) {
        let hovered = (!blocked && !self.files.busy)
            .then(|| self.drops.folder_hover())
            .flatten();
        let keep = self
            .drops
            .pending_folder
            .clone()
            .or_else(|| hovered.clone());
        if self.prune_drop_folders(keep.as_deref()) {
            ui.request_repaint();
        }
        let Some(folder) = hovered else {
            self.drops.spring = None;
            return;
        };
        if self.tree.is_expanded(&folder)
            || !self
                .tree
                .rows
                .iter()
                .any(|row| row.is_dir && row.path == folder)
        {
            self.drops.spring = None;
            return;
        }
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let (tracked, since) = self
            .drops
            .spring
            .get_or_insert_with(|| (folder.clone(), now));
        if tracked != &folder {
            *tracked = folder.clone();
            *since = now;
        }
        let delay = FOLDER_HOVER_DELAY.saturating_sub(now.saturating_duration_since(*since));
        if !delay.is_zero() {
            ui.request_repaint_after(delay);
            return;
        }
        self.toggle_folder(folder.clone(), ui);
        self.drops.temporary_folders.push(folder);
        self.drops.spring = None;
        ui.request_repaint();
    }

    fn prune_drop_folders(&mut self, keep: Option<&Path>) -> bool {
        let paths = &mut self.drops.temporary_folders;
        let removed: Vec<_> = paths
            .extract_if(.., |folder| {
                keep.is_none_or(|keep| !keep.starts_with(folder))
            })
            .collect();
        let changed = !removed.is_empty();
        for folder in removed.into_iter().rev() {
            if self.tree.is_expanded(&folder) {
                self.tree.toggle(&folder);
            }
        }
        changed
    }

    pub(super) fn finish_drop_folders(&mut self, success: bool) {
        if let Some(destination) = self.drops.pending_folder.take() {
            self.prune_drop_folders(success.then_some(destination.as_path()));
            self.drops.temporary_folders.clear();
            if success {
                self.tree.reveal(&destination);
            }
        }
    }

    fn scroll_drop_tree(&mut self, ui: &mut Ui<'_>, layout: &Layout) {
        if layout.blocked || self.files.busy {
            return;
        }
        let Some(tree) = &layout.explorer else { return };
        let Some(at) = self
            .drops
            .hover_point(ui.drop_hover().map(|hover| hover.at), ui.pointer())
        else {
            return;
        };
        let row = self.preferences.values().typography.explorer_size().1 as f32;
        let height = self.tree.rows.len() as f32 * row;
        if let Some(next) = tree.edge_scroll(at, self.tree.scroll, height)
            && self.tree.scroll != next
        {
            self.tree.scroll = next;
            ui.request_repaint();
        }
    }

    /// Where `count` new images released at `at` would land in note `id`,
    /// with the preview drawn. Ends with `end_placement`.
    fn note_placement(
        &mut self,
        id: TabId,
        at: Point,
        count: usize,
        ui: &mut Ui<'_>,
    ) -> Option<ImageDrop> {
        let palette = self.theme.palette();
        let editable = self.active == Some(id) && !self.saving.contains(&id);
        let loaded = self
            .tab_mut(id)
            .filter(|tab| editable && tab.view == View::Note && !tab.parked)
            .and_then(|tab| tab.ready_mut())
            .filter(|loaded| loaded.block.is_none())?;
        let revision = loaded.source.revision();
        let note = loaded.note.as_mut()?;
        let origin = Origin::New { count };
        let plan = note.view.placement(&note.document, at, &origin, Via::Drop, palette, ui)?;
        self.drops.placing = Some(id);
        Some(ImageDrop { id, revision, target: plan.target })
    }

    /// Clear the preview unless note `keep` still shows it this frame.
    fn end_placement(&mut self, keep: Option<TabId>) {
        if let Some(id) = self.drops.placing.take_if(|id| Some(*id) != keep)
            && let Some(note) = self
                .tab_mut(id)
                .and_then(|tab| tab.ready_mut())
                .and_then(|loaded| loaded.note.as_mut())
        {
            note.view.end_placement();
        }
    }

    fn begin_image_drop(&mut self, id: TabId, at: Point, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        if !all_images(&paths) {
            self.report("正文支持拖入图片，其他文件请拖到顶部标签栏打开。", false);
            return;
        }
        let target = self.note_placement(id, at, paths.len(), ui);
        self.end_placement(None);
        if let Some(target) = target {
            self.read_placed_images(target, paths, ui);
        } else {
            self.report("请把图片拖到当前可编辑的正文中。", false);
        }
    }

    /// Images chosen for a known target, such as an empty cell's picker.
    pub(crate) fn place_image_files(
        &mut self,
        id: TabId,
        paths: Vec<PathBuf>,
        target: PlaceTarget,
        ui: &mut Ui<'_>,
    ) {
        let Some(revision) = self
            .tab(id)
            .and_then(|tab| tab.ready())
            .map(|loaded| loaded.source.revision())
        else {
            return;
        };
        if all_images(&paths) {
            self.read_placed_images(ImageDrop { id, revision, target }, paths, ui);
        } else {
            self.report("不支持的图片格式。", false);
        }
    }

    fn read_placed_images(&mut self, target: ImageDrop, paths: Vec<PathBuf>, ui: &mut Ui<'_>) {
        match self.drops.image_staging() {
            Ok(directory) => self.queue(Work::ReadDropImages(target, paths, directory), ui),
            Err(error) => self.report(format!("无法暂存图片：{error}"), true),
        }
    }

    pub(super) fn finish_image_drop(
        &mut self,
        target: ImageDrop,
        result: Result<Vec<Value>, String>,
        ui: &mut Ui<'_>,
    ) {
        let nodes = match result {
            Ok(nodes) => nodes,
            Err(error) => {
                self.report(format!("无法插入图片：{error}"), true);
                return;
            }
        };
        if self.active != Some(target.id)
            || self.saving.contains(&target.id)
            || self.pending_close.is_some()
            || self.quitting
            || self.preferences.is_open(ui)
        {
            self.report("图片插入已取消，目标文档发生变化。", false);
            return;
        }
        let loaded = self
            .tab_mut(target.id)
            .filter(|tab| tab.view == View::Note && !tab.parked)
            .and_then(|tab| tab.ready_mut())
            .filter(|loaded| {
                loaded.block.is_none()
                    && loaded.source.revision() == target.revision
                    && loaded
                        .note
                        .as_ref()
                        .is_some_and(|note| !note.view.dialog_open(ui))
            });
        let Some(loaded) = loaded else {
            self.report("图片插入已取消，目标文档发生变化。", false);
            return;
        };
        let action = crate::rich::RichAction::Place {
            source: PlaceSource::New(nodes),
            target: target.target,
        };
        if let Err(error) = crate::rich::handle_rich_action(loaded, action) {
            self.report(format!("无法插入图片：{error}"), true);
        }
        ui.request_repaint();
    }
}

fn all_images(paths: &[PathBuf]) -> bool {
    paths.iter().all(|path| image_extension(path).is_some())
}

fn image_extension(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "ico"
    )
    .then_some(extension)
}

pub(super) fn read_images(paths: Vec<PathBuf>, root: &Path) -> Result<Vec<Value>, String> {
    let mut remaining = MAX_IMAGE_BYTES;
    paths
        .into_iter()
        .map(|path| {
            let extension = image_extension(&path).ok_or("不支持的图片格式。")?;
            let file = File::open(&path).map_err(|e| e.to_string())?;
            if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
                return Err("需要可读取的图片文件。".into());
            }
            let mut data = Vec::new();
            file.take(remaining as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            if data.is_empty() || data.len() > remaining {
                return Err("拖入图片为空，或总大小超过 32 MiB。".into());
            }
            remaining -= data.len();
            let src = noteboard_workspace::image_assets::stage_bytes(root, &extension, &data)?;
            let name = path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            Ok(json!({"type":"image","attrs":{"src":src,"alt":name}}))
        })
        .collect()
}
