use crate::{
    platform::{preview_bounds, window_handle},
    tab::TabId,
};
use cpui::{Bitmap, Key, Rect, Ui, Waker};
use noteboard_web_surface::{
    ExportResult, PreviewBounds, PrintKind, PrintSnapshot, SpecialtySurface, UpdateCloseAction,
    UpdateCloseReply,
};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

mod standby;

#[derive(Default)]
pub(crate) struct SpecialtyViews {
    surfaces: HashMap<TabId, Child>,
    standby: standby::Slot,
    opening_image: Option<(TabId, Bitmap)>,
    pub errors: HashMap<TabId, String>,
    pub prints: HashMap<TabId, PrintRequest>,
    pub images: HashMap<TabId, PathBuf>,
    pub document_images: HashMap<TabId, crate::app::image_edit::Pending>,
    pub closing_window: bool,
    pub waiting_for: Option<TabId>,
    pub saved_paths: Vec<(TabId, PathBuf)>,
    update_close: Option<UpdateRound>,
    prepared_images: Vec<TabId>,
    presentation: Option<Presentation>,
}

pub(crate) struct PrintRequest {
    pub origin: TabId,
    pub title: String,
    pub path: Option<PathBuf>,
    pub kind: PrintKind,
    pub source: String,
}

struct Child {
    surface: SpecialtySurface,
    bounds: (i32, i32, i32, i32),
    visible: bool,
    image_deadline: Option<Instant>,
}

// Keep the native preview in view until the image editor has painted. A
// visible child just outside its parent's clip still gets compositor frames.
// A missing notification (e.g. an older companion) must not strand the tab.
fn staged(mut bounds: PreviewBounds) -> PreviewBounds {
    bounds.x = -bounds.width - 16;
    bounds
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateClose {
    Pending,
    Approved,
    Cancelled,
}

struct UpdateRound {
    token: u32,
    pending: VecDeque<TabId>,
    approved: Vec<TabId>,
    sent: bool,
    started: Instant,
}

static NEXT_UPDATE_CLOSE: AtomicU32 = AtomicU32::new(0);

struct Presentation {
    tab: TabId,
    was_fullscreen: bool,
}

impl SpecialtyViews {
    pub fn prepare_image_editor(&mut self, ui: &mut Ui<'_>, preview: Option<(TabId, bool)>, rect: Rect, stopping: bool) {
        self.standby.update(ui, preview, rect,
            stopping || self.closing_window || self.update_close.is_some());
    }

    pub fn stage_image(&mut self, id: TabId, frame: Option<Bitmap>) {
        self.opening_image = frame.map(|bitmap| (id, bitmap));
    }

    pub fn image_loading(&self, id: TabId, ui: &mut Ui<'_>) -> bool {
        if let Some(child) = self.surfaces.get(&id) {
            let Some(deadline) = child.image_deadline else { return false };
            ui.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            return true;
        }
        self.images.contains_key(&id) || self.document_images.contains_key(&id)
    }

    pub fn opening_frame(&self, id: TabId) -> Option<&Bitmap> {
        self.opening_image.as_ref().filter(|(tab, _)| *tab == id).map(|(_, frame)| frame)
    }

    pub fn begin_update_close(&mut self) -> Result<(), String> {
        if self.closing_window || self.waiting_for.is_some() || self.update_close.is_some() {
            return Err("请先完成当前窗口的关闭操作。".into());
        }
        let mut pending: Vec<_> = self.surfaces.keys().copied().collect();
        pending.sort_unstable();
        // Keep three low bits free for the Win32 message phase on 32-bit builds.
        let token = NEXT_UPDATE_CLOSE.fetch_add(1, Ordering::Relaxed) % (u32::MAX >> 3) + 1;
        self.update_close = Some(UpdateRound {
            token,
            pending: pending.into(),
            approved: Vec::new(),
            sent: false,
            started: Instant::now(),
        });
        Ok(())
    }

    pub fn update_close_tab(&self) -> Option<TabId> {
        self.update_close.as_ref()?.pending.front().copied()
    }

    pub fn poll_update_close(&mut self) -> UpdateClose {
        let Some(round) = self.update_close.as_mut() else {
            return UpdateClose::Cancelled;
        };
        let Some(&id) = round.pending.front() else {
            return UpdateClose::Approved;
        };
        let Some(child) = self
            .surfaces
            .get(&id)
            .filter(|child| !child.surface.has_exited())
        else {
            return UpdateClose::Cancelled;
        };
        if !round.sent {
            if !child.visible || !child.surface.update_close_ready() {
                return if round.started.elapsed() < Duration::from_secs(30) {
                    UpdateClose::Pending
                } else {
                    UpdateClose::Cancelled
                };
            }
            child.surface.cancel_board_presentation();
            if child
                .surface
                .send_update_close(round.token, UpdateCloseAction::Prepare)
                .is_err()
            {
                return UpdateClose::Cancelled;
            }
            round.sent = true;
        }
        match child.surface.update_close_reply(round.token) {
            Some(UpdateCloseReply::Approved { image }) => {
                round.pending.pop_front();
                round.approved.push(id);
                if image && self.document_images.contains_key(&id) {
                    self.prepared_images.push(id);
                }
                round.sent = false;
                round.started = Instant::now();
                if round.pending.is_empty() {
                    UpdateClose::Approved
                } else {
                    UpdateClose::Pending
                }
            }
            Some(UpdateCloseReply::Cancelled) => UpdateClose::Cancelled,
            None => UpdateClose::Pending,
        }
    }

    pub fn take_prepared_images(&mut self) -> Vec<TabId> {
        std::mem::take(&mut self.prepared_images)
    }

    pub fn abort_update_close(&mut self) {
        let Some(round) = self.update_close.take() else {
            return;
        };
        for id in round
            .approved
            .into_iter()
            .chain(round.pending.front().copied().filter(|_| round.sent))
        {
            if let Some(child) = self.surfaces.get(&id) {
                let _ = child
                    .surface
                    .send_update_close(round.token, UpdateCloseAction::Abort);
            }
        }
    }

    pub fn commit_update_close(&mut self) -> Result<(), String> {
        let round = self
            .update_close
            .as_ref()
            .ok_or("专用编辑器尚未完成升级确认。")?;
        if !round.pending.is_empty() {
            return Err("请先确认所有专用编辑器。".into());
        }
        if self.surfaces.keys().any(|id| !round.approved.contains(id)) {
            return Err("升级确认期间打开了新的专用编辑器。".into());
        }
        for &id in &round.approved {
            if let Some(child) = self.surfaces.get(&id) {
                child
                    .surface
                    .send_update_close(round.token, UpdateCloseAction::Commit)?;
            }
        }
        self.update_close = None;
        Ok(())
    }

    pub fn overlay_host(&mut self, id: TabId) -> Option<noteboard_web_surface::OverlayHost<'_>> {
        self.surfaces.get_mut(&id)?.surface.overlay_host()
    }

    pub fn present(&mut self, active: Option<TabId>, visible: bool) -> bool {
        let mut cancelled = false;
        for (&id, entry) in &mut self.surfaces {
            let display = visible && Some(id) == active;
            if !display && entry.surface.board_presentation_requested() {
                cancelled |= entry.surface.cancel_board_presentation();
            }
            if entry.visible != display {
                match entry.surface.set_visible(display) {
                    Ok(()) => entry.visible = display,
                    Err(error) => {
                        self.errors.insert(id, error);
                    }
                }
            }
        }
        cancelled
    }

    pub fn sync_presentation(&mut self, active: Option<TabId>, ui: &mut Ui<'_>) -> Option<TabId> {
        let requested = active
            .and_then(|id| self.surfaces.get(&id).map(|entry| (id, entry)))
            .filter(|(_, entry)| entry.visible && entry.surface.board_presentation_requested())
            .and_then(|(id, entry)| {
                if self.closing_window || self.waiting_for.is_some() || ui.key_pressed(Key::Escape)
                {
                    entry.surface.cancel_board_presentation();
                    None
                } else {
                    Some(id)
                }
            });
        if let Some(current) = self.presentation.take() {
            if requested == Some(current.tab) {
                self.presentation = Some(current);
                return requested;
            }
            if let Some(entry) = self.surfaces.get(&current.tab) {
                entry.surface.cancel_board_presentation();
            }
            ui.set_fullscreen(current.was_fullscreen);
            ui.request_repaint();
            return None;
        }
        if let Some(tab) = requested {
            let was_fullscreen = ui.is_fullscreen();
            if !was_fullscreen {
                ui.set_fullscreen(true);
            }
            self.presentation = Some(Presentation {
                tab,
                was_fullscreen,
            });
        }
        requested
    }

    pub fn take_presentation_tab_switch(&self, active: Option<TabId>) -> Option<bool> {
        let surface = &self.surfaces.get(&active?)?.surface;
        let reverse = surface.take_board_tab_switch()?;
        (!self.closing_window
            && self.waiting_for.is_none()
            && surface.board_presentation_requested())
        .then_some(reverse)
    }

    pub fn show(
        &mut self,
        id: TabId,
        file_path: Option<&Path>,
        rect: Rect,
        visible: bool,
        waker: Waker,
    ) -> Result<(), String> {
        if self.errors.contains_key(&id) && !self.surfaces.contains_key(&id) {
            return Ok(());
        }
        let Some(hwnd) = window_handle().filter(|_| rect.w > 1.0 && rect.h > 1.0) else {
            waker.wake();
            return Ok(());
        };
        let mut bounds = preview_bounds(hwnd, rect);
        if let Some(entry) = self.surfaces.get_mut(&id) {
            if entry.image_deadline.is_some() {
                bounds = staged(bounds);
            }
            let key = rect_key(&bounds);
            if entry.bounds != key {
                entry.surface.set_bounds(bounds)?;
                entry.bounds = key;
            }
            return Ok(());
        }
        // A covered pane cannot initialize an embedded child window.
        if !visible {
            return Ok(());
        }
        let companion = std::env::var_os("NOTEBOARD_CPUI_COMPANION").map(PathBuf::from);
        let image_deadline = if self.document_images.contains_key(&id) || self.images.contains_key(&id) {
            bounds = staged(bounds);
            Some(Instant::now() + Duration::from_secs(10))
        } else {
            None
        };
        let key = rect_key(&bounds);
        let wake = move || waker.wake();
        let surface = if let Some(print) = self.prints.get(&id) {
            let snapshot = PrintSnapshot {
                title: &print.title,
                path: print.path.as_deref(),
                kind: print.kind,
                source: &print.source,
            };
            SpecialtySurface::open_print(hwnd, bounds, companion.as_deref(), snapshot, wake)?
        } else if let Some(image) = self.document_images.get_mut(&id) {
            let Some((path, reply, key)) = image.launch()? else {
                return Ok(());
            };
            if let Some(surface) = self.standby.take(bounds, path, Some((reply, key))) {
                surface
            } else {
                SpecialtySurface::open_document_image(
                    hwnd, bounds, companion.as_deref(), path, reply, key, wake,
                )?
            }
        } else if let Some(path) = self.images.get(&id) {
            if let Some(surface) = self.standby.take(bounds, path, None) {
                surface
            } else {
                SpecialtySurface::open_file(hwnd, bounds, companion.as_deref(), path, wake)?
            }
        } else if let Some(path) = file_path {
            SpecialtySurface::open_document(hwnd, bounds, companion.as_deref(), path, wake)?
        } else {
            return Err("无法定位独立编辑器的文件。".into());
        };
        surface.set_visible(true)?;
        self.surfaces.insert(
            id,
            Child {
                surface,
                bounds: key,
                visible: true,
                image_deadline,
            },
        );
        Ok(())
    }

    pub fn poll(&mut self) -> Vec<(TabId, Option<ExportResult>)> {
        let mut ended = Vec::new();
        self.surfaces.retain(|&id, entry| {
            if let Some(deadline) = entry.image_deadline
                && (entry.surface.image_painted() || Instant::now() >= deadline)
            {
                entry.image_deadline = None;
                if self.opening_image.as_ref().is_some_and(|(tab, _)| *tab == id) {
                    self.opening_image = None;
                }
            }
            if entry.surface.take_close_cancelled() && self.waiting_for == Some(id) {
                self.waiting_for = None;
                self.closing_window = false;
            }
            if let Some(error) = entry.surface.take_error() {
                self.errors.insert(id, error);
            }
            let exited = entry.surface.has_exited();
            match entry.surface.take_saved_path() {
                Ok(Some(path)) => self.saved_paths.push((id, path)),
                Ok(None) => {}
                Err(error) => eprintln!("无法读取专用文档保存路径：{error}"),
            }
            if exited {
                let _ = entry.surface.set_visible(false);
                ended.push((id, entry.surface.take_export()));
                return false;
            }
            true
        });
        ended
    }

    pub fn any(&self) -> bool {
        !self.surfaces.is_empty()
    }

    pub fn first(&self, active: Option<TabId>) -> Option<TabId> {
        active
            .filter(|id| self.surfaces.contains_key(id))
            .or_else(|| self.surfaces.keys().copied().min())
    }

    pub fn request_close(&mut self, id: TabId) -> Result<bool, String> {
        let Some(entry) = self.surfaces.get_mut(&id) else {
            return Ok(false);
        };
        entry.surface.cancel_board_presentation();
        entry.surface.request_close()?;
        Ok(true)
    }

    pub fn forget(&mut self, id: TabId) {
        if self.opening_frame(id).is_some() {
            self.opening_image = None;
        }
        self.errors.remove(&id);
        self.prints.remove(&id);
        self.images.remove(&id);
        self.document_images.remove(&id);
    }
}

fn rect_key(bounds: &PreviewBounds) -> (i32, i32, i32, i32) {
    (bounds.x, bounds.y, bounds.width, bounds.height)
}
