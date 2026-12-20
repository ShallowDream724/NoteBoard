use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use cpui::{CursorIcon, DropEffect, Rect, Ui};
use serde_json::Value;

use crate::image_sources::{
    ImageItem, MAX_ITEMS as MAX_PATHS, all_images, hover_count, image_items, image_name,
};
use crate::rich::placement::{Origin, PlacementAnchor, Via};
use crate::{session::View, tab::TabId};
use noteboard_document::{PlaceSource, PlaceTarget};

use super::{Desktop, Work, panes::Dock};

mod read;
pub(super) use read::read_images;

const FOLDER_HOVER_DELAY: Duration = Duration::from_millis(650);
pub(super) const DOWNLOADING: &str = "正在下载图片…";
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
enum Destination {
    Open,
    Pane(Dock),
    Folder { root: PathBuf, directory: PathBuf },
    Note(TabId),
    Unavailable,
}

impl Layout {
    fn hover_destination(destination: Destination, paths: &[PathBuf], images: usize) -> Destination {
        match destination {
            Destination::Note(_) if images == 0 || images > MAX_PATHS => Destination::Unavailable,
            Destination::Open | Destination::Pane(_) | Destination::Folder { .. }
                if paths.is_empty() || paths.len() > MAX_PATHS =>
            {
                Destination::Unavailable
            }
            destination => destination,
        }
    }

    fn destination(&self, at: Point) -> Destination {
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
    /// Images the external drag offered on its last hover over a note.
    hover_count: usize,
    gesture: Option<Gesture>,
    internal_hover: Option<PathBuf>,
    spring: Option<(PathBuf, Instant)>,
    temporary_folders: Vec<PathBuf>,
    pending_folder: Option<PathBuf>,
    #[cfg(test)]
    pub image_staging: Option<PathBuf>,
    // CPUI's offscreen input exposes legacy releases but no OLE hover event.
    #[cfg(test)]
    pub image_hover: Option<(Point, usize)>,
    #[cfg(test)]
    pub stop_asking_requested: bool,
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

    pub(crate) fn pane_drag(&self, ui: &Ui<'_>) -> Option<bool> {
        let supported = |info: cpui::DropInfo| info.kinds.files || info.kinds.images || info.kinds.url;
        if ui.dropped_info().is_some_and(supported) || !ui.dropped_files().is_empty() {
            Some(false)
        } else if ui.drop_hover().is_some_and(supported) {
            Some(true)
        } else if self.dragging(ui.pointer()) {
            Some(ui.input().down && !ui.input().released)
        } else {
            None
        }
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
    anchor: Option<PlacementAnchor>,
    /// Show the note's confirmation card before placing.
    confirm: bool,
}

impl Desktop {
    pub(crate) fn route_file_drops(&mut self, ui: &mut Ui<'_>, layout: Layout) {
        // Resolve a release while the last hover's zone is still held, so a
        // side-by-side preview cannot turn into a replacement on release.
        self.route_tab_drops(ui, layout.blocked);
        if !layout.blocked {
            self.route_external_release(ui, &layout);
        }
        self.route_external_hover(ui, &layout);
        self.route_internal_move(ui, &layout);
        self.scroll_drop_tree(ui, &layout);
        self.advance_drop_folders(ui, layout.blocked);
    }

    fn file_destination(
        &self,
        layout: &Layout,
        at: Point,
        paths: &[PathBuf],
        images: usize,
    ) -> Destination {
        let destination = layout.destination(at);
        if layout.blocked || matches!(&destination, Destination::Folder { .. }) || paths.is_empty() {
            return destination;
        }
        // An image mixed with other files is still an image offer over the note.
        // The placement path rejects it rather than opening the entire batch as tabs.
        let image_in_note = matches!(&destination, Destination::Note(_))
            && (images != 0 || paths.iter().any(|path| image_name(path)));
        self.panes
            .dock_at(at, image_in_note)
            .map_or(destination, Destination::Pane)
    }

    fn route_external_hover(&mut self, ui: &mut Ui<'_>, layout: &Layout) {
        let mut folder = None;
        let mut placing = None;
        self.drops.hover_count = 0;
        let paths = ui.drop_hover_paths();
        let hover = ui.drop_hover().map(|hover| {
            (hover.at, hover_count(hover.kinds, paths, ui.drop_hover_names()))
        });
        #[cfg(test)]
        let hover = hover.or(self.drops.image_hover);
        if let Some((at, count)) = hover {
            let destination = self.file_destination(layout, at, paths, count);
            let destination = Layout::hover_destination(destination, paths, count);
            let accepted = match destination {
                Destination::Open => !self.files.busy,
                Destination::Pane(dock) if !self.files.busy => {
                    let moving = self.docking_file_tabs(paths, dock);
                    self.preview_dock(dock, &moving, ui);
                    true
                }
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
                    self.drops.hover_count = count;
                    self.note_placement(id, at, count, ui).is_some()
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
            self.end_placement(None);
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
        let drag = self.drops.gesture.as_ref().unwrap();
        let destination = pointer
            .filter(|_| drag.moved)
            .and_then(|at| drag.move_target(layout, at, self.tree.root.as_deref()));
        let count = drag.sources.len();
        let images = if all_images(&drag.sources) { count } else { 0 };
        let target = pointer
            .filter(|_| drag.moved)
            .map(|at| (self.file_destination(layout, at, &drag.sources, images), at));
        let (note, dock) = match target {
            Some((Destination::Note(id), at)) if images != 0 => (Some((id, at)), None),
            Some((Destination::Pane(dock), _)) => (None, Some(dock)),
            _ => (None, None),
        };
        let preview = dock
            .filter(|_| ui.input().down && !ui.input().released && count <= MAX_PATHS)
            .map(|dock| (dock, self.docking_file_tabs(&drag.sources, dock)));
        let placement = note
            .filter(|_| count <= MAX_PATHS)
            .and_then(|(id, at)| self.note_placement(id, at, count, ui));
        self.end_placement(note.map(|(id, _)| id));
        let hover = if ui.input().released || !ui.input().down {
            let Some(drag) = self.drops.gesture.take() else {
                return;
            };
            self.end_placement(None);
            if ui.input().released && (note.is_some() || dock.is_some()) && count > MAX_PATHS {
                self.report("一次最多拖入 256 项，请分批拖入。", true);
            } else if ui.input().released
                && let Some(target) = placement
            {
                // The target previewed this frame, with the zone still held.
                let items = drag.sources.into_iter().map(ImageItem::File).collect();
                self.read_placed_images(target, items, ui);
            } else if ui.input().released && let Some(dock) = dock {
                self.open_paths_at(drag.sources, dock, ui);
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
            if let Some((dock, moving)) = &preview {
                self.preview_dock(*dock, moving, ui);
            }
            if self.drops.gesture.as_ref().is_some_and(|drag| drag.moved) {
                ui.set_drag_cursor(if placement.is_some() || preview.is_some() {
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

    fn route_external_release(&mut self, ui: &mut Ui<'_>, layout: &Layout) {
        // Winit and offscreen input supply only the legacy paths and pointer.
        let legacy;
        let (at, data) = if let Some((info, data)) = ui.dropped_info().zip(ui.dropped_data()) {
            if !(info.kinds.files || info.kinds.images || info.kinds.url) {
                return;
            }
            (info.at, data)
        } else if !ui.dropped_files().is_empty() {
            let Some(at) = ui.pointer() else {
                self.report("请将文件拖到编辑窗格或主页打开。", false);
                return;
            };
            legacy = cpui::TransferData {
                files: ui.dropped_files().to_vec(),
                ..Default::default()
            };
            (at, &legacy)
        } else {
            return;
        };
        if data.files.len() > MAX_PATHS {
            self.report("一次最多拖入 256 项，请分批拖入。", true);
            return;
        }
        let images = image_items(data);
        match self.file_destination(layout, at, &data.files, images.len()) {
            Destination::Note(id) => {
                // A multi-image offer must never replace one photo, whether
                // the extra images were announced or discovered on release.
                let count = self.drops.hover_count.max(images.len());
                if images.is_empty() {
                    self.report("未找到可插入的图片，请拖入图片文件或图片直链。", false);
                } else {
                    self.begin_image_drop(id, at, images, count, ui);
                }
            }
            _ if data.files.is_empty() => {}
            Destination::Open => self.open_paths(data.files.clone(), ui),
            Destination::Pane(dock) => self.open_paths_at(data.files.clone(), dock, ui),
            Destination::Folder { root, directory } if self.tree.root.as_ref() == Some(&root) => {
                if let Err(error) = self.copy_files(data.files.clone(), &directory, ui) {
                    self.report(error, true);
                } else {
                    self.drops.pending_folder = Some(directory);
                }
            }
            _ => self.report("请将文件拖到编辑窗格或主页打开。", false),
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
        // Claim the note before resolving, so a miss can still be cleared.
        if self.drops.placing != Some(id) {
            self.end_placement(None);
            self.drops.placing = Some(id);
        }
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
        let (plan, anchor) = note
            .view
            .placement(&note.document, at, &origin, Via::Drop, palette, ui)?;
        Some(ImageDrop {
            id,
            revision,
            anchor: Some(anchor),
            target: plan.target,
            confirm: false,
        })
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

    fn begin_image_drop(
        &mut self,
        id: TabId,
        at: Point,
        items: Vec<ImageItem>,
        count: usize,
        ui: &mut Ui<'_>,
    ) {
        if items.len() > MAX_PATHS {
            self.report("一次最多拖入 256 项，请分批拖入。", true);
            return;
        }
        let target = self.note_placement(id, at, count, ui);
        self.end_placement(None);
        if let Some(target) = target {
            self.read_placed_images(target, items, ui);
        } else {
            self.report("请把图片拖到当前可编辑的正文中。", false);
        }
    }

    /// "Don't ask again" on the note's overwrite card.
    #[cfg(not(test))]
    pub(crate) fn stop_asking_before_replacing_images(&mut self, ui: &mut Ui<'_>) {
        let patch = serde_json::json!({ "editor": { "confirmImageReplace": false } });
        match noteboard_settings::patch(patch) {
            Ok(values) => self.preferences.accept_window_settings(values, ui),
            Err(error) => self.report(format!("无法保存设置：{error}"), true),
        }
    }

    // Capture the shell's ConfirmPlace request without patching APPDATA.
    #[cfg(test)]
    pub(crate) fn stop_asking_before_replacing_images(&mut self, _ui: &mut Ui<'_>) {
        self.drops.stop_asking_requested = true;
    }

    /// Paste or pick images at a target already resolved by the editor.
    pub(crate) fn place_items(
        &mut self,
        id: TabId,
        items: Vec<ImageItem>,
        target: PlaceTarget,
        confirm: bool,
        ui: &mut Ui<'_>,
    ) {
        if items.is_empty() {
            return;
        }
        if items.len() > MAX_PATHS {
            self.report("一次最多插入 256 张图片，请分批插入。", true);
            return;
        }
        let Some((revision, anchor)) = self
            .tab(id)
            .and_then(|tab| tab.ready())
            .map(|loaded| (loaded.source.revision(),
                loaded.note.as_ref().and_then(|note| note.view.media_target_anchor(&target))))
        else {
            return;
        };
        self.read_placed_images(
            ImageDrop {
                id,
                revision,
                target,
                anchor,
                confirm,
            },
            items,
            ui,
        );
    }

    fn read_placed_images(&mut self, target: ImageDrop, items: Vec<ImageItem>, ui: &mut Ui<'_>) {
        match self.drops.image_staging() {
            Ok(directory) => self.queue(Work::ReadDropImages(target, items, directory), ui),
            Err(error) => self.report(format!("无法暂存图片：{error}"), true),
        }
    }

    pub(super) fn finish_image_drop(
        &mut self,
        target: ImageDrop,
        result: Result<Vec<Value>, String>,
        ui: &mut Ui<'_>,
    ) {
        if self
            .status
            .as_ref()
            .is_some_and(|(message, _)| message == DOWNLOADING)
        {
            self.status = None;
        }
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
        if target.confirm {
            if let Some(note) = &mut loaded.note {
                note.view.confirm_placement(nodes, target.target, target.revision, ui);
            }
            ui.request_repaint();
            return;
        }
        let action = crate::rich::RichAction::Place {
            source: PlaceSource::New(nodes),
            target: target.target,
            anchor: target.anchor,
        };
        if let Err(error) = crate::rich::handle_rich_action(loaded, action) {
            self.report(format!("无法插入图片：{error}"), true);
        }
        ui.request_repaint();
    }
}
