use std::path::PathBuf;

use cpui::{Place, Rect, Response, Style, Ui};

use super::{Desktop, DragTab, GroupId, Layout, Panes, Side};
use crate::{shell::HEADER, tab::TabId};

pub(crate) const PANE_DIVIDER: f32 = 4.;
const MIN_PANE: f32 = 160.;

pub(crate) struct TabStripDrop {
    pub area: Response,
    pub track: Option<Rect>,
    pub tabs: Vec<(TabId, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) struct Dock {
    pub group: GroupId,
    pub side: Option<Side>,
    before: Option<TabId>,
    marker: Option<Rect>,
}

impl TabStripDrop {
    fn dock_at(&self, group: GroupId, x: f32) -> Dock {
        let area = self.area.rect();
        let slot = self.track.filter(|track| track.w >= 2.).and_then(|track| {
            let intersects =
                |rect: Rect| rect.w > 0. && rect.x < track.right() && rect.right() > track.x;
            let mut visible = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, (_, rect))| intersects(*rect));
            if x < track.right()
                && let Some((_, (id, rect))) = visible
                    .clone()
                    .find(|(_, (_, rect))| x < rect.x + rect.w / 2.)
            {
                return Some((Some(*id), rect.x.clamp(track.x, track.right() - 2.)));
            }
            let (index, (_, rect)) = visible.next_back()?;
            let before = (x < track.right())
                .then(|| self.tabs.get(index + 1).map(|(id, _)| *id))
                .flatten();
            Some((before, rect.right().clamp(track.x, track.right() - 2.)))
        });
        Dock {
            group,
            side: None,
            before: slot.and_then(|(before, _)| before),
            marker: slot.map(|(_, x)| Rect::new(x, area.y + 4., 3., area.h - 8.)),
        }
    }
}

impl Panes {
    pub fn split_lengths(&self, id: u64, total: f32) -> (f32, f32, f32) {
        let available = (total - PANE_DIVIDER).max(2.);
        let min = MIN_PANE.min(available * 0.33);
        let ratio = self.ratios.get(&id).copied().unwrap_or(0.5);
        (
            available,
            min,
            (available * ratio).clamp(min, available - min),
        )
    }

    pub(in crate::app) fn dock_at(&self, (x, y): (f32, f32), image_in_note: bool) -> Option<Dock> {
        if let Some((&group, strip)) = self
            .tab_strips
            .iter()
            .find(|(_, strip)| strip.area.rect().contains(x, y))
        {
            return Some(strip.dock_at(group, x));
        }
        let (&group, body) = self
            .body_rects
            .iter()
            .find(|(_, body)| body.contains(x, y))?;
        let frame = self.group_rects.get(&group).unwrap_or(body);
        let side = [
            (x - frame.x, frame.w, Side::Left),
            (frame.right() - x, frame.w, Side::Right),
            (y - body.y, body.h, Side::Top),
            (body.bottom() - y, body.h, Side::Bottom),
        ]
        .into_iter()
        .filter(|(distance, extent, _)| {
            let border = if image_in_note {
                12.
            } else {
                (extent * 0.24).min(112.)
            };
            !self.tabs(group).is_empty() && *distance < border
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, _, side)| side);
        if image_in_note && side.is_none() {
            return None;
        }
        Some(Dock {
            group,
            side,
            before: None,
            marker: None,
        })
    }

    fn projected_rect(&self, dock: Dock, moving: Option<DragTab>) -> Option<Rect> {
        let mut layout = self.layout.clone();
        let group = match dock.side {
            Some(side) => {
                layout.split(dock.group, self.next, side);
                self.next
            }
            None => dock.group,
        };
        if let Some(DragTab(from, _)) = moving
            && from != group
            && self.tabs(from).len() == 1
        {
            layout = layout.without(from)?;
        }
        let root = self.layout_area?.rect();
        let mut rect = self.project_group(&layout, group, root, true)?;
        // The top row occupies the shared header when panes are split. On merge
        // the single editor retains the same header for its document tabs.
        if (rect.y - root.y).abs() < 1. && root.y >= HEADER - 1. {
            rect.y -= HEADER;
            rect.h += HEADER;
        }
        Some(rect)
    }

    fn project_group(
        &self,
        layout: &Layout,
        group: GroupId,
        rect: Rect,
        top: bool,
    ) -> Option<Rect> {
        match layout {
            Layout::Group(id) => (*id == group).then_some(rect),
            Layout::Split {
                id,
                vertical,
                first,
                second,
            } => {
                let (before, after) = if *vertical {
                    let header = if top { HEADER } else { 0. };
                    let (available, min, first_len) = self.split_lengths(*id, rect.h + header);
                    let body = (first_len - header).max((min - header).max(1.));
                    (
                        Rect::new(rect.x, rect.y, rect.w, body),
                        Rect::new(
                            rect.x,
                            rect.y + body + PANE_DIVIDER,
                            rect.w,
                            (available - header - body).max(1.),
                        ),
                    )
                } else {
                    let (available, _, first_len) = self.split_lengths(*id, rect.w);
                    (
                        Rect::new(rect.x, rect.y, first_len, rect.h),
                        Rect::new(
                            rect.x + first_len + PANE_DIVIDER,
                            rect.y,
                            available - first_len,
                            rect.h,
                        ),
                    )
                };
                self.project_group(first, group, before, top)
                    .or_else(|| self.project_group(second, group, after, top && !vertical))
            }
        }
    }
}

impl Desktop {
    pub(in crate::app) fn preview_dock(
        &self,
        dock: Dock,
        moving: Option<DragTab>,
        ui: &mut Ui<'_>,
    ) {
        let Some(rect) = self.panes.projected_rect(dock, moving) else {
            return;
        };
        let palette = self.theme.palette();
        ui.decorative_overlay(
            Place::At(rect.x, rect.y),
            Style::column()
                .size(rect.w, rect.h)
                .border(2., palette.accent_strong)
                .bg(palette.accent.alpha(0.24)),
        );
        if let Some(marker) = dock.marker {
            ui.decorative_overlay(
                Place::At(marker.x, marker.y),
                Style::column()
                    .size(marker.w, marker.h)
                    .rounded(1.)
                    .bg(palette.accent_strong),
            );
        }
    }

    pub(in crate::app) fn route_tab_drops(&mut self, ui: &mut Ui<'_>) {
        let Some(point) = ui.pointer() else { return };
        let Some(dock) = self.panes.dock_at(point, false) else {
            return;
        };
        let response = self
            .panes
            .tab_strips
            .get(&dock.group)
            .map(|strip| strip.area)
            .filter(|area| area.rect().contains(point.0, point.1))
            .or(self.panes.layout_area);
        let Some(response) = response else { return };
        let target = ui.drop_target::<DragTab>(&response);
        let Some(drag) = target.payload().copied() else {
            return;
        };
        if !self.panes.tabs(drag.0).contains(&drag.1)
            || dock.side.is_some() && !self.can_split_tab(drag, dock.group, false)
            || dock.side.is_none() && drag.0 == dock.group && dock.marker.is_none()
        {
            return;
        }
        if let Some(drag) = ui.drop_target::<DragTab>(&response).drop() {
            if let Some(side) = dock.side {
                self.split_tab(drag, dock.group, side, false, ui);
            } else {
                self.move_tab_into(drag, dock.group, dock.before, ui);
            }
        } else {
            self.preview_dock(dock, Some(drag), ui);
        }
    }

    pub(in crate::app) fn open_paths_at(
        &mut self,
        paths: Vec<PathBuf>,
        dock: Dock,
        ui: &mut Ui<'_>,
    ) {
        if self.files.busy
            || !self.panes.groups.contains_key(&dock.group)
            || !self.prepare_pane_change()
        {
            return;
        }
        let mut ids = Vec::new();
        for path in paths {
            if path.is_dir() {
                self.open_folder(path, ui);
            } else if let Some(id) = self.register_file(&path)
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        let Some(&last) = ids.last() else { return };
        let group = dock
            .side
            .map_or(dock.group, |side| self.panes.insert_group(dock.group, side));
        for id in ids {
            let from = self.panes.group_for(id);
            if self.panes.tabs(from).contains(&id) {
                if !self.panes.tabs(group).contains(&id) {
                    self.relocate_pane_tab(DragTab(from, id), group, dock.before);
                }
            } else {
                self.panes
                    .groups
                    .get_mut(&group)
                    .unwrap()
                    .insert(id, dock.before);
            }
        }
        self.ensure_open_file_root(last, ui);
        self.activate_in_group(group, last, ui);
        ui.request_repaint();
    }
}
