use std::path::PathBuf;

use cpui::{Place, Rect, Response, Style, Ui};

use super::{Desktop, DragTab, GroupId, Layout, Panes, Side, SplitTarget};
use crate::{shell::HEADER, tab::TabId};

pub(crate) const PANE_DIVIDER: f32 = 4.;
const MIN_PANE: f32 = 160.;
const WORKSPACE_EDGE: f32 = 48.;
const IMAGE_EDGE: f32 = 12.;

pub(crate) struct TabStripDrop {
    pub area: Response,
    pub track: Option<Rect>,
    pub tabs: Vec<(TabId, Rect)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) enum Dock {
    Split(SplitTarget, Side),
    Merge(GroupId),
    Insert {
        group: GroupId,
        before: Option<TabId>,
        marker: Rect,
    },
}

impl TabStripDrop {
    fn dock_at(&self, group: GroupId, x: f32) -> Dock {
        let area = self.area.rect();
        let (before, x, width) = self.track.filter(|track| track.w > 0.).and_then(|track| {
            let width = 3_f32.min(track.w);
            let marker = |x: f32| x.clamp(track.x, track.right() - width);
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
                return Some((Some(*id), marker(rect.x), width));
            }
            let (index, (_, rect)) = visible.next_back()?;
            let before = (x < track.right())
                .then(|| self.tabs.get(index + 1).map(|(id, _)| *id))
                .flatten();
            Some((before, marker(rect.right()), width))
        }).unwrap_or((None, area.x, 3_f32.min(area.w)));
        let inset = 4_f32.min(area.h * 0.2);
        Dock::Insert {
            group,
            before,
            marker: Rect::new(x, area.y + inset, width, area.h - 2. * inset),
        }
    }
}

fn edge_at(rect: Rect, (x, y): (f32, f32), fraction: f32, limit: f32) -> Option<Side> {
    [
        (x - rect.x, rect.w, Side::Left),
        (rect.right() - x, rect.w, Side::Right),
        (y - rect.y, rect.h, Side::Top),
        (rect.bottom() - y, rect.h, Side::Bottom),
    ]
    .into_iter()
    .filter_map(|(distance, extent, side)| {
        let width = (extent * fraction).min(limit);
        (width > 0. && distance < width).then(|| (distance / width, side))
    })
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, side)| side)
}

fn distance_to(rect: Rect, (x, y): (f32, f32)) -> f32 {
    let dx = (rect.x - x).max(x - rect.right()).max(0.);
    let dy = (rect.y - y).max(y - rect.bottom()).max(0.);
    dx * dx + dy * dy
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

    /// Handle a mouse move and release delivered in the same frame, before
    /// the toolkit has seen a held drag.
    pub fn released_tab_press(&self, ui: &Ui<'_>) -> Option<DragTab> {
        if !ui.input().released || ui.input().cancel || ui.key_pressed(cpui::Key::Escape) {
            return None;
        }
        let (tab, (start_x, start_y)) = self.tab_press?;
        let (x, y) = ui.pointer()?;
        ((x - start_x).hypot(y - start_y) >= 4.).then_some(tab)
    }

    pub(in crate::app) fn dock_at(&self, point @ (x, y): (f32, f32), image_in_note: bool) -> Option<Dock> {
        if let Some((&group, strip)) = self
            .tab_strips
            .iter()
            .filter(|(_, strip)| {
                let rect = strip.area.rect();
                rect.w > 0. && rect.h > 0. && rect.contains(x, y)
            })
            .min_by_key(|(group, _)| **group)
        {
            return Some(strip.dock_at(group, x));
        }
        let area = self.layout_area?.rect();
        if area.w <= 0. || area.h <= 0. || !area.contains(x, y) {
            return None;
        }
        let workspace_edge = if image_in_note { IMAGE_EDGE } else { WORKSPACE_EDGE };
        if !self.tabs(self.active).is_empty()
            && let Some(side) = edge_at(area, point, 0.08, workspace_edge)
        {
            return Some(Dock::Split(SplitTarget::Editor, side));
        }
        // Dividers are part of the editor drop surface. Assign them to the
        // nearest pane, breaking ties consistently at nested intersections.
        let (_, group, body) = self.group_rects
            .iter()
            .map(|(&group, &frame)| (distance_to(frame, point), group, self.body_rects.get(&group).copied().unwrap_or(frame)))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))?;
        // Keep a usable edge on wide monitors. The middle third on both axes
        // joins the group, or cancels when returning a tab to its own group.
        let pane_edge = if image_in_note { IMAGE_EDGE } else { f32::INFINITY };
        if !self.tabs(group).is_empty()
            && let Some(side) = edge_at(body, point, 1. / 3., pane_edge)
        {
            return Some(Dock::Split(SplitTarget::Group(group), side));
        }
        (!image_in_note).then_some(Dock::Merge(group))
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
            Dock::Merge(group) | Dock::Insert { group, .. } => (group, 0.5),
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
        let palette = self.theme.palette();
        if let Dock::Insert { marker, .. } = dock {
            ui.decorative_overlay(
                Place::At(marker.x, marker.y),
                Style::column()
                    .size(marker.w, marker.h)
                    .rounded(1.)
                    .bg(palette.accent_strong),
            );
            return;
        }
        let Some(rect) = self.panes.projected_rect(dock, moving) else {
            return;
        };
        if rect.w > 0. && rect.h > 0. {
            let inset = 3_f32.min(rect.w.min(rect.h) * 0.2);
            ui.decorative_overlay(
                Place::At(rect.x + inset, rect.y + inset),
                Style::column()
                    .size(rect.w - 2. * inset, rect.h - 2. * inset)
                    .rounded(10.)
                    .border(2., palette.accent_strong)
                    .bg(palette.accent.alpha(0.24)),
            );
        }
    }

    pub(in crate::app) fn docking_file_tabs(&self, paths: &[PathBuf], dock: Dock) -> Vec<DragTab> {
        if matches!(dock, Dock::Insert { .. }) {
            return Vec::new();
        }
        let mut moving = Vec::new();
        for tab in &self.tabs {
            // Explorer paths and open file paths already share the workspace's
            // spelling. Keep disk lookups on release so dragging stays responsive.
            if tab.path.as_ref().is_some_and(|path| paths.contains(path))
                || self.save_targets.get(&tab.id).is_some_and(|path| paths.contains(path))
            {
                if matches!(dock, Dock::Merge(group) if self.panes.tabs(group).contains(&tab.id)) {
                    continue;
                }
                moving.push(DragTab(self.panes.group_for(tab.id), tab.id));
            }
        }
        moving
    }

    pub(in crate::app) fn route_tab_drops(&mut self, ui: &mut Ui<'_>, blocked: bool) {
        let quick_release = self.panes.released_tab_press(ui);
        let held = ui.drag_payload::<DragTab>().copied();
        if blocked || ui.input().cancel || !ui.input().down
            || ui.key_pressed(cpui::Key::Escape) || held.is_some()
        {
            self.panes.tab_press = None;
        }
        if blocked || ui.input().cancel {
            return;
        }
        let Some(point) = ui.pointer() else { return };
        let dropped = ui.take_dropped_inside::<DragTab>().or(quick_release);
        if dropped.is_none() && ui.drag_outside_window() {
            return;
        }
        let Some(drag) = dropped.or(held) else { return };
        let Some((dock, copy)) = self.panes.dock_at(point, false)
            .and_then(|dock| self.tab_drop(drag, dock)) else {
            if held.is_some() {
                ui.set_drag_cursor(cpui::CursorIcon::NotAllowed);
            }
            return;
        };
        if dropped.is_some() {
            match dock {
                Dock::Split(target, side) => self.split_tab_at(drag, target, side, copy, ui),
                Dock::Merge(group) => self.move_tab_into(drag, group, None, ui),
                Dock::Insert { group, before, .. } => self.move_tab_into(drag, group, before, ui),
            }
        } else {
            self.preview_dock(dock, if copy { &[] } else { std::slice::from_ref(&drag) }, ui);
        }
    }

    fn tab_drop(&self, drag @ DragTab(from, id): DragTab, dock: Dock) -> Option<(Dock, bool)> {
        let tabs = self.panes.tabs(from);
        let index = tabs.iter().position(|tab| *tab == id)?;
        let valid = match dock {
            Dock::Split(target, _) => {
                // Moving the only tab to an edge of itself would immediately
                // collapse the split. Use the existing second-view operation.
                let copy = tabs.len() == 1 && match target {
                    SplitTarget::Group(group) => group == from,
                    SplitTarget::Editor => !self.panes.split(),
                };
                return self.can_split_tab_at(drag, target, copy).then_some((dock, copy));
            }
            Dock::Merge(group) => from != group,
            Dock::Insert { group, before, .. } => {
                from != group || (before != Some(id) && before != tabs.get(index + 1).copied())
            }
        };
        valid.then_some((dock, false))
    }

    pub(in crate::app) fn open_paths_at(
        &mut self,
        paths: Vec<PathBuf>,
        dock: Dock,
        ui: &mut Ui<'_>,
    ) {
        if self.files.busy
            || matches!(dock, Dock::Merge(group) | Dock::Insert { group, .. } | Dock::Split(SplitTarget::Group(group), _)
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
            Dock::Merge(group) => (group, None),
            Dock::Insert { group, before, .. } => (group, before),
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
