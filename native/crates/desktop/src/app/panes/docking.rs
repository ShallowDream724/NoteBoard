use std::path::PathBuf;

use cpui::{Place, Rect, Response, Style, Ui};

use super::{Desktop, DragTab, GroupId, Layout, Panes, Side, SplitTarget};
use crate::{shell::HEADER, tab::TabId};

pub(crate) const PANE_DIVIDER: f32 = 4.;
const MIN_PANE: f32 = 160.;
const EDITOR_EDGE: f32 = 12.;

pub(crate) struct TabStripDrop {
    pub area: Response,
    pub track: Option<Rect>,
    pub tabs: Vec<(TabId, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) enum Dock {
    Split(SplitTarget, Side),
    Into {
        group: GroupId,
        before: Option<TabId>,
        marker: Option<Rect>,
    },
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
        Dock::Into {
            group,
            before: slot.and_then(|(before, _)| before),
            marker: slot.map(|(_, x)| Rect::new(x, area.y + 4., 3., area.h - 8.)),
        }
    }
}

fn split_lengths(total: f32, ratio: f32) -> (f32, f32, f32) {
    let available = (total - PANE_DIVIDER).max(2.);
    let min = MIN_PANE.min(available * 0.33);
    (available, min, (available * ratio).clamp(min, available - min))
}

impl Panes {
    pub fn split_lengths(&self, id: u64, total: f32) -> (f32, f32, f32) {
        split_lengths(total, self.ratios.get(&id).copied().unwrap_or(0.5))
    }

    pub(in crate::app) fn dock_at(&self, (x, y): (f32, f32), image_in_note: bool) -> Option<Dock> {
        if let Some((&group, strip)) = self
            .tab_strips
            .iter()
            .find(|(_, strip)| strip.area.rect().contains(x, y))
        {
            return Some(strip.dock_at(group, x));
        }
        if !self.tabs(self.active).is_empty()
            && let Some(area) = self.layout_area.map(|area| area.rect())
            && area.contains(x, y)
            && let Some(side) = [
                (x - area.x, Side::Left),
                (area.right() - x, Side::Right),
                (y - area.y, Side::Top),
                (area.bottom() - y, Side::Bottom),
            ]
            .into_iter()
            .filter(|(distance, _)| *distance < EDITOR_EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, side)| side)
        {
            return Some(Dock::Split(SplitTarget::Editor, side));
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
        match side {
            Some(side) => Some(Dock::Split(SplitTarget::Group(group), side)),
            None if image_in_note => None,
            None => Some(Dock::Into { group, before: None, marker: None }),
        }
    }

    pub(super) fn projected_rect(&self, dock: Dock, moving: &[DragTab]) -> Option<Rect> {
        let mut layout = self.layout.clone();
        let (group, new_ratio) = match dock {
            Dock::Split(target, side) => {
                if !layout.insert(target, self.next, side) {
                    return None;
                }
                (self.next, self.new_split_ratio(target, side))
            }
            Dock::Into { group, .. } => (group, 0.5),
        };
        if !moving.is_empty() {
            for (&from, source) in &self.groups {
                if from != group
                    && !source.tabs.is_empty()
                    && source.tabs.iter().all(|&id| moving.contains(&DragTab(from, id)))
                {
                    layout = layout.without(from)?;
                }
            }
        }
        let root = self.layout_area?.rect();
        let mut rect = self.project_group(&layout, group, root, true, new_ratio)?;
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
        new_ratio: f32,
    ) -> Option<Rect> {
        match layout {
            Layout::Group(id) => (*id == group).then_some(rect),
            Layout::Split {
                id,
                vertical,
                first,
                second,
            } => {
                let lengths = |total| {
                    if *id == self.next {
                        split_lengths(total, new_ratio)
                    } else {
                        self.split_lengths(*id, total)
                    }
                };
                let (before, after) = if *vertical {
                    let header = if top { HEADER } else { 0. };
                    let (available, min, first_len) = lengths(rect.h + header);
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
                    let (available, _, first_len) = lengths(rect.w);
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
                self.project_group(first, group, before, top, new_ratio)
                    .or_else(|| self.project_group(second, group, after, top && !vertical, new_ratio))
            }
        }
    }
}

impl Desktop {
    pub(in crate::app) fn preview_dock(&self, dock: Dock, moving: &[DragTab], ui: &mut Ui<'_>) {
        let Some(rect) = self.panes.projected_rect(dock, moving) else {
            return;
        };
        let palette = self.theme.palette();
        let inset = 3.;
        if rect.w > 2. * inset && rect.h > 2. * inset {
            ui.decorative_overlay(
                Place::At(rect.x + inset, rect.y + inset),
                Style::column()
                    .size(rect.w - 2. * inset, rect.h - 2. * inset)
                    .rounded(10.)
                    .border(2., palette.accent_strong)
                    .bg(palette.accent.alpha(0.24)),
            );
        }
        if let Dock::Into { marker: Some(marker), .. } = dock {
            ui.decorative_overlay(
                Place::At(marker.x, marker.y),
                Style::column()
                    .size(marker.w, marker.h)
                    .rounded(1.)
                    .bg(palette.accent_strong),
            );
        }
    }

    pub(in crate::app) fn docking_file_tabs(&self, paths: &[PathBuf], dock: Dock) -> Vec<DragTab> {
        let mut moving = Vec::new();
        for tab in &self.tabs {
            // Explorer paths and open file paths already share the workspace's
            // spelling. Keep disk lookups on release so dragging stays responsive.
            if tab.path.as_ref().is_some_and(|path| paths.contains(path))
                || self.save_targets.get(&tab.id).is_some_and(|path| paths.contains(path))
            {
                if matches!(dock, Dock::Into { group, .. } if self.panes.tabs(group).contains(&tab.id)) {
                    continue;
                }
                moving.push(DragTab(self.panes.group_for(tab.id), tab.id));
            }
        }
        moving
    }

    pub(in crate::app) fn route_tab_drops(&mut self, ui: &mut Ui<'_>) {
        let Some(point) = ui.pointer() else { return };
        let Some(dock) = self.panes.dock_at(point, false) else {
            return;
        };
        let response = match dock {
            Dock::Into { group, .. } => self
                .panes
                .tab_strips
                .get(&group)
                .map(|strip| strip.area)
                .filter(|area| area.rect().contains(point.0, point.1))
                .or(self.panes.layout_area),
            Dock::Split(..) => self.panes.layout_area,
        };
        let Some(response) = response else { return };
        let target = ui.drop_target::<DragTab>(&response);
        let Some(drag) = target.payload().copied() else {
            return;
        };
        let accepted = match dock {
            Dock::Split(target, _) => self.can_split_tab_at(drag, target, false),
            Dock::Into { group, before, marker } => {
                self.panes.tabs(drag.0).contains(&drag.1)
                    && (drag.0 != group || (marker.is_some() && before != Some(drag.1)))
            }
        };
        if !accepted {
            return;
        }
        if let Some(drag) = ui.drop_target::<DragTab>(&response).drop() {
            match dock {
                Dock::Split(target, side) => self.split_tab_at(drag, target, side, false, ui),
                Dock::Into { group, before, .. } => self.move_tab_into(drag, group, before, ui),
            }
        } else {
            self.preview_dock(dock, &[drag], ui);
        }
    }

    pub(in crate::app) fn open_paths_at(
        &mut self,
        paths: Vec<PathBuf>,
        dock: Dock,
        ui: &mut Ui<'_>,
    ) {
        if self.files.busy
            || matches!(dock, Dock::Into { group, .. } | Dock::Split(SplitTarget::Group(group), _)
                if !self.panes.groups.contains_key(&group))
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
        let (group, before) = match dock {
            Dock::Split(target, side) => (self.panes.insert_group(target, side), None),
            Dock::Into { group, before, .. } => (group, before),
        };
        for id in ids {
            let from = self.panes.group_for(id);
            if self.panes.tabs(from).contains(&id) {
                if !self.panes.tabs(group).contains(&id) {
                    self.relocate_pane_tab(DragTab(from, id), group, before);
                }
            } else {
                self.panes
                    .groups
                    .get_mut(&group)
                    .unwrap()
                    .insert(id, before);
            }
        }
        self.ensure_open_file_root(last, ui);
        self.activate_in_group(group, last, ui);
        ui.request_repaint();
    }
}
