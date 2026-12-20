use std::collections::{HashMap, HashSet, VecDeque};

use cpui::{Rect, Response, Ui};

use super::{CloseTarget, Desktop};
use crate::{
    format::FileKind,
    rich::RichView,
    source::PanePosition,
    tab::{Tab, TabContent, TabId},
};

pub(crate) type GroupId = u64;

mod docking;
pub(super) use docking::Dock;
pub(crate) use docking::{PANE_DIVIDER, TabStripDrop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    pub fn before(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum SplitTarget {
    Group(GroupId),
    Editor,
}

#[derive(Clone)]
pub(crate) enum Layout {
    Group(GroupId),
    Split {
        id: u64,
        vertical: bool,
        first: Box<Self>,
        second: Box<Self>,
    },
}

impl Layout {
    fn insert(&mut self, target: SplitTarget, added: GroupId, side: Side) -> bool {
        match target {
            SplitTarget::Group(group) => self.split_group(group, added, side),
            SplitTarget::Editor => {
                self.split_here(added, side);
                true
            }
        }
    }

    fn split_here(&mut self, added: GroupId, side: Side) {
        let added_group = Self::Group(added);
        let original = std::mem::replace(self, Self::Group(added));
        let (first, second) = if side.before() {
            (added_group, original)
        } else {
            (original, added_group)
        };
        *self = Self::Split {
            id: added,
            vertical: side.vertical(),
            first: Box::new(first),
            second: Box::new(second),
        };
    }

    fn split_group(&mut self, target: GroupId, added: GroupId, side: Side) -> bool {
        match self {
            Self::Group(group) if *group == target => {
                self.split_here(added, side);
                true
            }
            Self::Group(_) => false,
            Self::Split { first, second, .. } => {
                first.split_group(target, added, side) || second.split_group(target, added, side)
            }
        }
    }

    fn without(self, group: GroupId) -> Option<Self> {
        match self {
            Self::Group(id) => (id != group).then_some(Self::Group(id)),
            Self::Split {
                id,
                vertical,
                first,
                second,
            } => match (first.without(group), second.without(group)) {
                (Some(first), Some(second)) => Some(Self::Split {
                    id,
                    vertical,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (single, None) | (None, single) => single,
            },
        }
    }

    fn groups(&self, out: &mut Vec<GroupId>) {
        match self {
            Self::Group(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.groups(out);
                second.groups(out);
            }
        }
    }

    fn divider_for(&self, group: GroupId) -> Option<u64> {
        let Self::Split { id, first, second, .. } = self else { return None };
        if [first.as_ref(), second.as_ref()].iter().any(|child| matches!(child, Self::Group(g) if *g == group)) {
            Some(*id)
        } else {
            first.divider_for(group).or_else(|| second.divider_for(group))
        }
    }
}

#[derive(Default)]
struct Group {
    tabs: Vec<TabId>,
    selected: Option<TabId>,
    pinned: HashSet<TabId>,
    toolbar_collapsed: bool,
}

impl Group {
    fn insert(&mut self, tab: TabId, before: Option<TabId>) {
        let index = before.and_then(|id| self.tabs.iter().position(|item| *item == id));
        self.tabs.insert(index.unwrap_or(self.tabs.len()), tab);
        if self.selected.is_none() {
            self.selected = Some(tab);
        }
    }

    fn remove(&mut self, tab: TabId) -> bool {
        let Some(index) = self.tabs.iter().position(|id| *id == tab) else {
            return false;
        };
        self.tabs.remove(index);
        if self.selected == Some(tab) {
            self.selected = self.tabs.get(index).or_else(|| self.tabs.last()).copied();
        }
        self.pinned.remove(&tab)
    }
}

struct AlternateView {
    source: PanePosition,
    note: Option<Box<RichView>>,
}

impl AlternateView {
    fn capture(tab: &Tab) -> Option<Self> {
        let loaded = tab.ready()?;
        let note = loaded.note.as_ref().map(|note| {
            let mut view = Box::new(RichView::new());
            view.copy_pane_reading_from(&note.view);
            view
        });
        Some(Self {
            source: loaded.source.pane_position(),
            note,
        })
    }

    fn swap(&mut self, tab: &mut Tab) {
        let Some(loaded) = tab.ready_mut() else {
            return;
        };
        let current = loaded.source.pane_position();
        loaded.source.restore_pane_position(&self.source);
        self.source = current;
        if let Some(note) = &mut loaded.note {
            let other = self.note.get_or_insert_with(|| {
                let mut view = Box::new(RichView::new());
                view.copy_pane_reading_from(&note.view);
                view
            });
            std::mem::swap(other.as_mut(), &mut note.view);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DragTab(pub GroupId, pub TabId);

#[derive(Clone, Copy)]
pub(crate) enum Batch {
    Others,
    Left,
    Right,
    Saved,
    Group,
}

pub(crate) struct Panes {
    pub layout: Layout,
    pub active: GroupId,
    pub ratios: HashMap<u64, f32>,
    pub body_rects: HashMap<GroupId, Rect>,
    pub group_rects: HashMap<GroupId, Rect>,
    pub layout_area: Option<Response>,
    pub tab_strips: HashMap<GroupId, TabStripDrop>,
    pub tab_press: Option<(DragTab, (f32, f32))>,
    pub body_blocked: bool,
    groups: HashMap<GroupId, Group>,
    next: GroupId,
    // Only documents open in multiple groups need alternate view state.
    owner: HashMap<TabId, GroupId>,
    alternates: HashMap<(GroupId, TabId), AlternateView>,
    closing: VecDeque<DragTab>,
    waiting_close: Option<TabId>,
}

impl Default for Panes {
    fn default() -> Self {
        Self {
            layout: Layout::Group(0),
            active: 0,
            ratios: HashMap::new(),
            body_rects: HashMap::new(),
            group_rects: HashMap::new(),
            layout_area: None,
            tab_strips: HashMap::new(),
            tab_press: None,
            body_blocked: false,
            groups: HashMap::from([(0, Group::default())]),
            next: 1,
            owner: HashMap::new(),
            alternates: HashMap::new(),
            closing: VecDeque::new(),
            waiting_close: None,
        }
    }
}

impl Panes {
    pub fn split(&self) -> bool {
        matches!(self.layout, Layout::Split { .. })
    }

    pub fn tabs(&self, group: GroupId) -> &[TabId] {
        self.groups.get(&group).map_or(&[], |group| &group.tabs)
    }

    pub fn selected(&self, group: GroupId) -> Option<TabId> {
        self.groups.get(&group)?.selected
    }

    pub fn toolbar_collapsed(&self, group: GroupId) -> bool {
        self.groups.get(&group).is_some_and(|g| g.toolbar_collapsed)
    }

    pub fn set_toolbar_collapsed(&mut self, group: GroupId, collapsed: bool) {
        if let Some(g) = self.groups.get_mut(&group) {
            g.toolbar_collapsed = collapsed;
        }
    }

    pub fn pinned(&self, DragTab(group, id): DragTab) -> bool {
        self.groups
            .get(&group)
            .is_some_and(|group| group.pinned.contains(&id))
    }

    pub fn toggle_pin(&mut self, DragTab(group, id): DragTab) {
        if let Some(group) = self.groups.get_mut(&group)
            && !group.pinned.remove(&id)
        {
            group.pinned.insert(id);
        }
    }

    pub fn copies(&self, id: TabId) -> usize {
        self.groups
            .values()
            .filter(|group| group.tabs.contains(&id))
            .count()
    }

    fn groups_in_order(&self) -> Vec<GroupId> {
        let mut groups = Vec::new();
        self.layout.groups(&mut groups);
        groups
    }

    fn group_for(&self, id: TabId) -> GroupId {
        if self.tabs(self.active).contains(&id) {
            self.active
        } else {
            self.groups_in_order()
                .into_iter()
                .find(|group| self.tabs(*group).contains(&id))
                .unwrap_or(self.active)
        }
    }

    fn add(&mut self, group: GroupId, id: TabId) {
        let group = self.groups.get_mut(&group).expect("open pane group");
        if !group.tabs.contains(&id) {
            group.insert(id, None);
        }
        group.selected = Some(id);
    }

    fn new_split_ratio(&self, target: SplitTarget, side: Side) -> f32 {
        match target {
            SplitTarget::Editor if self.split() => {
                if side.before() { 1. / 3. } else { 2. / 3. }
            }
            _ => 0.5,
        }
    }

    fn insert_group(&mut self, target: SplitTarget, side: Side) -> GroupId {
        let id = self.next;
        self.next += 1;
        let ratio = self.new_split_ratio(target, side);
        assert!(self.layout.insert(target, id, side));
        if ratio != 0.5 {
            self.ratios.insert(id, ratio);
        }
        self.groups.insert(id, Group::default());
        id
    }

    fn remove_empty(&mut self, group: GroupId) {
        if !self.split()
            || self
                .groups
                .get(&group)
                .is_some_and(|group| !group.tabs.is_empty())
        {
            return;
        }
        self.groups.remove(&group);
        self.body_rects.remove(&group);
        self.group_rects.remove(&group);
        self.tab_strips.remove(&group);
        if let Some(id) = self.layout.divider_for(group) {
            self.ratios.remove(&id);
        }
        self.layout = self
            .layout
            .clone()
            .without(group)
            .expect("another pane group");
        if self.active == group {
            self.active = self.groups_in_order()[0];
        }
    }

    fn move_view(&mut self, DragTab(from, id): DragTab, to: GroupId, before: Option<TabId>) {
        let pinned = self
            .groups
            .get_mut(&from)
            .expect("source pane group")
            .remove(id);
        let target = self.groups.get_mut(&to).expect("target pane group");
        target.insert(id, before);
        target.selected = Some(id);
        if pinned {
            target.pinned.insert(id);
        }
        if self.owner.get(&id) == Some(&from) {
            self.owner.insert(id, to);
        }
        if let Some(view) = self.alternates.remove(&(from, id)) {
            self.alternates.insert((to, id), view);
        }
        self.remove_empty(from);
    }

    pub fn forget(&mut self, id: TabId) {
        for group in self.groups_in_order() {
            self.groups.get_mut(&group).expect("pane group").remove(id);
            self.remove_empty(group);
        }
        self.alternates.retain(|(_, tab), _| *tab != id);
        self.owner.remove(&id);
    }

    pub fn batch_tabs(&self, DragTab(group, id): DragTab, batch: Batch) -> Vec<DragTab> {
        let tabs = self.tabs(group);
        let Some(index) = tabs.iter().position(|tab| *tab == id) else {
            return Vec::new();
        };
        tabs.iter()
            .enumerate()
            .filter_map(|(other, tab)| {
                let handle = DragTab(group, *tab);
                let included = match batch {
                    Batch::Others => other != index,
                    Batch::Left => other < index,
                    Batch::Right => other > index,
                    Batch::Saved | Batch::Group => true,
                };
                (included && !self.pinned(handle)).then_some(handle)
            })
            .collect()
    }
}

impl Desktop {
    pub(crate) fn visible_tab_ids(&self) -> Vec<TabId> {
        let mut visible = Vec::new();
        if let Some(id) = self.active {
            visible.push(id);
            for group in self.panes.groups_in_order() {
                if let Some(id) = self.panes.selected(group)
                    && !visible.contains(&id)
                {
                    visible.push(id);
                }
            }
        }
        if let Some(id) = self.reference.active()
            && !visible.contains(&id)
        {
            visible.push(id);
        }
        visible
    }

    pub(crate) fn synchronize_panes(&mut self) {
        let total: usize = self
            .panes
            .groups
            .values()
            .map(|group| group.tabs.len())
            .sum();
        if total != self.tabs.len() + self.panes.alternates.len() {
            let assigned: HashSet<_> = self
                .panes
                .groups
                .values()
                .flat_map(|group| group.tabs.iter())
                .copied()
                .collect();
            let active = self
                .panes
                .groups
                .get_mut(&self.panes.active)
                .expect("active pane group");
            for tab in &self.tabs {
                if !assigned.contains(&tab.id) {
                    active.insert(tab.id, None);
                }
            }
        }
        if let Some(id) = self.active
            && self.panes.selected(self.panes.active) != Some(id)
        {
            let group = self.panes.group_for(id);
            self.panes.active = group;
            self.panes.add(group, id);
        }
    }

    pub(super) fn activation_group(&self, id: TabId) -> GroupId {
        self.panes.group_for(id)
    }

    pub(super) fn select_pane_tab(&mut self, group: GroupId, id: TabId) {
        self.panes.add(group, id);
        self.panes.active = group;
        self.use_pane_view(group, id);
    }

    pub(crate) fn use_pane_view(&mut self, group: GroupId, id: TabId) {
        let Some(owner) = self
            .panes
            .owner
            .get(&id)
            .copied()
            .filter(|owner| *owner != group)
        else {
            return;
        };
        let Some(mut view) = self.panes.alternates.remove(&(group, id)) else {
            return;
        };
        if let Some(tab) = self.tab_mut(id) {
            view.swap(tab);
        }
        self.panes.alternates.insert((owner, id), view);
        self.panes.owner.insert(id, group);
    }

    pub(crate) fn pane_view_owner(&self, id: TabId) -> Option<GroupId> {
        self.panes.owner.get(&id).copied()
    }

    pub(crate) fn can_split_tab(
        &self,
        tab: DragTab,
        target: GroupId,
        copy: bool,
    ) -> bool {
        self.can_split_tab_at(tab, SplitTarget::Group(target), copy)
    }

    fn can_split_tab_at(
        &self,
        DragTab(group, id): DragTab,
        target: SplitTarget,
        copy: bool,
    ) -> bool {
        if !self.panes.tabs(group).contains(&id) {
            return false;
        }
        self.tab(id).is_some_and(|tab| {
            !tab.parked
                && !tab.is_release()
                && tab.format.kind != FileKind::Specialty
                && if copy {
                    matches!(
                        tab.format.kind,
                        FileKind::Markdown | FileKind::NoteBoard | FileKind::Source
                    ) && tab.ready().is_some_and(|loaded| loaded.diagram.is_none())
                } else {
                    self.panes.tabs(group).len() > 1 || match target {
                        SplitTarget::Group(target) => target != group,
                        SplitTarget::Editor => self.panes.split(),
                    }
                }
        })
    }

    pub(crate) fn split_tab(
        &mut self,
        tab: DragTab,
        target: GroupId,
        side: Side,
        copy: bool,
        ui: &mut Ui<'_>,
    ) {
        self.split_tab_at(tab, SplitTarget::Group(target), side, copy, ui);
    }

    fn split_tab_at(
        &mut self,
        tab: DragTab,
        target: SplitTarget,
        side: Side,
        copy: bool,
        ui: &mut Ui<'_>,
    ) {
        if !self.can_split_tab_at(tab, target, copy)
            || matches!(target, SplitTarget::Group(group) if !self.panes.groups.contains_key(&group))
            || !self.prepare_pane_change()
        {
            return;
        }
        let DragTab(from, id) = tab;
        let was_active = self.active == Some(id) && self.panes.active == from;
        let group = self.panes.insert_group(target, side);
        if copy {
            let owner = self.pane_view_owner(id);
            self.use_pane_view(from, id);
            if let Some(view) = self.tab(id).and_then(AlternateView::capture) {
                self.panes.alternates.insert((group, id), view);
                self.panes.owner.insert(id, from);
            }
            if let Some(owner) = owner {
                self.use_pane_view(owner, id);
            }
            self.panes.add(group, id);
        } else {
            self.panes.move_view(tab, group, None);
        }
        self.after_pane_move(id, group, was_active, ui);
    }

    pub(crate) fn move_tab_into(
        &mut self,
        tab: DragTab,
        target: GroupId,
        before: Option<TabId>,
        ui: &mut Ui<'_>,
    ) {
        let DragTab(from, id) = tab;
        if !self.panes.tabs(from).contains(&id)
            || !self.panes.groups.contains_key(&target)
            || (from == target && before == Some(id))
            || !self.prepare_pane_change()
        {
            return;
        }
        let was_active = self.active == Some(id) && self.panes.active == from;
        self.relocate_pane_tab(tab, target, before);
        self.after_pane_move(id, target, was_active, ui);
    }

    fn relocate_pane_tab(&mut self, tab: DragTab, target: GroupId, before: Option<TabId>) {
        let DragTab(from, id) = tab;
        if target != from && self.panes.tabs(target).contains(&id) {
            // Keep the destination's reading position when the same document is there already.
            self.use_pane_view(target, id);
            self.panes.alternates.remove(&(from, id));
            let pinned = self.panes.groups.get_mut(&from).unwrap().remove(id);
            if self.panes.copies(id) == 1 {
                self.panes.owner.remove(&id);
            }
            let tabs = self.panes.groups.get_mut(&target).unwrap();
            if before != Some(id) {
                let already_pinned = tabs.remove(id);
                tabs.insert(id, before);
                if already_pinned || pinned {
                    tabs.pinned.insert(id);
                }
            } else if pinned {
                tabs.pinned.insert(id);
            }
            tabs.selected = Some(id);
            self.panes.remove_empty(from);
        } else {
            self.panes.move_view(tab, target, before);
        }
    }

    fn after_pane_move(&mut self, id: TabId, to: GroupId, was_active: bool, ui: &mut Ui<'_>) {
        if was_active {
            self.activate_in_group(to, id, ui);
        } else if self.active.is_none() || self.panes.selected(self.panes.active) != self.active {
            if let Some(next) = self.panes.selected(self.panes.active) {
                self.activate_in_group(self.panes.active, next, ui);
            }
        }
        if self
            .tab(id)
            .is_some_and(|tab| tab.preview.is_none() && matches!(tab.content, TabContent::Dormant))
        {
            self.load_tab(id, None, ui);
        }
        ui.request_repaint();
    }

    pub(crate) fn prepare_pane_change(&mut self) -> bool {
        self.active.is_none_or(|id| {
            if self.tab(id).and_then(Tab::ready).is_some_and(|loaded| {
                loaded.source.is_composing()
                    || loaded
                        .block
                        .as_ref()
                        .is_some_and(|block| block.source.is_composing())
                    || loaded
                        .note
                        .as_ref()
                        .is_some_and(|note| note.view.transfer_blocked())
            }) {
                self.focus_editor = true;
                return false;
            }
            self.commit_editor_input(id)
        })
    }

    pub(crate) fn close_pane_tab(&mut self, DragTab(group, id): DragTab, ui: &mut Ui<'_>) {
        if !self.panes.tabs(group).contains(&id) {
            return;
        }
        if self.panes.copies(id) == 1 {
            self.request_close(CloseTarget::Tab(id), ui);
            return;
        }
        let active = self.panes.active == group && self.active == Some(id);
        if active && !self.prepare_pane_change() {
            return;
        }
        if self.pane_view_owner(id) == Some(group)
            && let Some(other) = self
                .panes
                .groups_in_order()
                .into_iter()
                .find(|other| *other != group && self.panes.tabs(*other).contains(&id))
        {
            self.use_pane_view(other, id);
        }
        self.panes.alternates.remove(&(group, id));
        self.panes
            .groups
            .get_mut(&group)
            .expect("pane group")
            .remove(id);
        self.panes.remove_empty(group);
        if self.panes.copies(id) == 1 {
            self.panes.owner.remove(&id);
        }
        if active {
            let next = self.panes.selected(self.panes.active);
            self.active = None;
            if let Some(next) = next {
                self.activate_in_group(self.panes.active, next, ui);
            }
        }
        ui.waker().wake();
    }

    pub(crate) fn merge_panes(&mut self, ui: &mut Ui<'_>) {
        if !self.panes.split() || !self.prepare_pane_change() {
            return;
        }
        let active = self.panes.active;
        for group in self
            .panes
            .groups_in_order()
            .into_iter()
            .filter(|group| *group != active)
        {
            for id in self.panes.tabs(group).to_vec() {
                if self.panes.tabs(active).contains(&id) {
                    self.use_pane_view(active, id);
                    if self.panes.pinned(DragTab(group, id))
                        && !self.panes.pinned(DragTab(active, id))
                    {
                        self.panes.toggle_pin(DragTab(active, id));
                    }
                    self.panes.alternates.remove(&(group, id));
                    self.panes
                        .groups
                        .get_mut(&group)
                        .expect("pane group")
                        .remove(id);
                } else {
                    self.panes.move_view(DragTab(group, id), active, None);
                }
            }
            self.panes.remove_empty(group);
        }
        self.panes.owner.clear();
        self.panes.alternates.clear();
        self.panes.ratios.clear();
        if let Some(id) = self.active {
            self.panes.add(active, id);
            self.focus_editor = !self.search.open;
        }
        ui.request_repaint();
    }

    pub(crate) fn batch_close_pane(&mut self, tab: DragTab, batch: Batch, ui: &Ui<'_>) {
        if self.panes.waiting_close.is_none() && self.panes.closing.is_empty() {
            self.panes.closing = self
                .panes
                .batch_tabs(tab, batch)
                .into_iter()
                .filter(|drag| {
                    !matches!(batch, Batch::Saved)
                        || self.tab(drag.1).is_some_and(|tab| !tab.dirty())
                })
                .collect();
        }
        ui.waker().wake();
    }

    pub(super) fn continue_pane_close(&mut self, ui: &mut Ui<'_>) {
        if self.pending_close.is_some()
            || self.staging_close.is_some()
            || self.closing_after_save.is_some()
        {
            return;
        }
        if let Some(id) = self.panes.waiting_close.take()
            && self.tab(id).is_some()
        {
            self.panes.closing.clear();
        }
        while let Some(tab) = self.panes.closing.pop_front() {
            let can_prompt = self.panes.copies(tab.1) == 1;
            self.close_pane_tab(tab, ui);
            if can_prompt && self.tab(tab.1).is_some() {
                self.panes.waiting_close = Some(tab.1);
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{format::FileFormat, palette::ThemeName};
    use cpui::{App, Context, Offscreen};

    type Operation = Box<dyn FnOnce(&mut Desktop, &mut Ui<'_>)>;

    struct Workspace {
        desktop: Desktop,
        operation: Option<Operation>,
        floating_tool: Option<Rect>,
    }

    impl App for Workspace {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.desktop.synchronize_panes();
            if let Some(operation) = self.operation.take() {
                operation(&mut self.desktop, ui);
            }
            self.desktop.ui(ui);
            if let Some(rect) = self.floating_tool {
                ui.overlay(cpui::Place::At(rect.x, rect.y))
                    .size(rect.w, rect.h)
                    .children_with_response(|_| {});
            }
        }
    }

    fn source(desktop: &mut Desktop, id: TabId) -> &mut crate::source::SourceEditor {
        &mut desktop.tab_mut(id).unwrap().ready_mut().unwrap().source
    }

    fn workspace(texts: &[&str]) -> Workspace {
        let mut desktop = Desktop::new(Vec::new(), false);
        for text in texts {
            let id = desktop.next_tab_id();
            let mut tab = Tab::draft(id, FileFormat::draft(FileKind::Source));
            tab.title = format!("pane-{id}.txt");
            tab.ready_mut().unwrap().source.replace(0..0, text);
            desktop.tabs.push(tab);
        }
        desktop.active = Some(1);
        desktop.sidebar_hidden = true;
        Workspace {
            desktop,
            operation: None,
            floating_tool: None,
        }
    }

    #[test]
    fn inactive_tab_moves_without_stealing_focus_and_each_pane_edits_its_document() {
        let mut app = workspace(&["first", "second"]);
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1000., 650., 1.).unwrap();
        app.operation = Some(Box::new(|desktop, ui| {
            desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
        }));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.desktop.active, Some(1));
        assert_eq!(app.desktop.visible_tab_ids(), [1, 2]);
        let right = app.desktop.panes.body_rects[&1];
        let left = app.desktop.panes.body_rects[&0];
        assert!(right.x >= left.right());
        let click = (right.x + right.w / 2., right.y + right.h / 2.);
        ctx.input.pointer = Some(click);
        ctx.input.scroll = 96.;
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.desktop.active, Some(1));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut target, &mut app);
        ctx.input.text.push('!');
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.desktop.active, Some(2));
        assert_eq!(source(&mut app.desktop, 1).text(), "first");
        assert_eq!(source(&mut app.desktop, 2).text(), "second!");
    }

    #[test]
    fn duplicate_views_keep_separate_selections_and_share_document_history() {
        let mut app = workspace(&["abcdef"]);
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1000., 650., 1.).unwrap();
        app.operation = Some(Box::new(|desktop, ui| {
            source(desktop, 1).select_range(1..2);
            desktop.split_tab(DragTab(0, 1), 0, Side::Bottom, true, ui);
            assert_eq!(desktop.panes.active, 1);
            assert_eq!(source(desktop, 1).selection(), 1..2);
            source(desktop, 1).select_range(4..5);
            desktop.activate_in_group(0, 1, ui);
            assert_eq!(source(desktop, 1).selection(), 1..2);
            source(desktop, 1).replace(0..0, "X");
            desktop.activate_in_group(1, 1, ui);
            assert_eq!(source(desktop, 1).text(), "Xabcdef");
            assert_eq!(source(desktop, 1).selection(), 5..6);
            desktop.editor_history(false);
            assert_eq!(source(desktop, 1).text(), "abcdef");
            desktop.close_pane_tab(DragTab(1, 1), ui);
            assert!(desktop.pending_close.is_none());
            assert!(!desktop.panes.split());
            assert_eq!(desktop.tabs.len(), 1);
        }));
        ctx.frame(&mut target, &mut app);
    }

    #[test]
    fn tab_at_outer_right_spans_stacked_panes_and_collapses_its_old_group() {
        let mut app = workspace(&["top", "move me", "bottom"]);
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1200., 720., 1.).unwrap();
        app.operation = Some(Box::new(|desktop, ui| {
            desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
            desktop.split_tab(DragTab(0, 3), 0, Side::Bottom, false, ui);
        }));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let panes = &app.desktop.panes;
        let root = panes.layout_area.unwrap().rect();
        let y = root.y + root.h / 2.;
        let edge = (root.right() - 30., y);
        assert_eq!(panes.dock_at(edge, false), Some(Dock::Split(SplitTarget::Editor, Side::Right)));
        assert_eq!(
            panes.dock_at((root.right() - 64., y), false),
            Some(Dock::Split(SplitTarget::Group(1), Side::Right)),
        );
        let divider = (panes.body_rects[&0].right() + PANE_DIVIDER / 2., y);
        assert!(matches!(panes.dock_at(divider, false), Some(Dock::Split(SplitTarget::Group(_), _))));
        let preview = panes.projected_rect(panes.dock_at(edge, false).unwrap(), &[DragTab(1, 2)]).unwrap();
        let tab = panes.tab_strips[&1].tabs[0].1;
        // Floating editor widgets must not steal drops from pane geometry.
        app.floating_tool = Some(Rect::new(edge.0 - 12., edge.1 - 16., 24., 32.));
        ctx.frame(&mut target, &mut app);
        ctx.input.pointer = Some((tab.x + 8., tab.y + tab.h / 2.));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut target, &mut app);
        ctx.input.pointer = Some(edge);
        ctx.frame(&mut target, &mut app);
        ctx.input.down = false;
        ctx.input.released = true;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let panes = &app.desktop.panes;
        assert_eq!(panes.groups_in_order(), [0, 2, 3]);
        assert_eq!(panes.tabs(3), [2]);
        let right = panes.group_rects[&3];
        assert!((right.x - preview.x).abs() < 1. && (right.w - preview.w).abs() < 1.);
        assert!((right.y - preview.y).abs() < 1. && (right.h - preview.h).abs() < 1.);
        assert!((right.bottom() - root.bottom()).abs() < 1.);
        assert_eq!(right.y, panes.group_rects[&0].y);
    }

    #[test]
    fn file_at_outer_top_opens_a_full_width_editing_row() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("dropped.txt");
        std::fs::write(&path, "dropped").unwrap();
        let mut app = workspace(&["left", "right"]);
        app.desktop.tree.root = Some(temp.path().to_owned());
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1200., 720., 1.).unwrap();
        app.operation = Some(Box::new(|desktop, ui| {
            desktop.split_tab(DragTab(0, 2), 0, Side::Right, false, ui);
        }));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let root = app.desktop.panes.layout_area.unwrap().rect();
        ctx.input.pointer = Some((root.x + root.w / 4., root.y + 30.));
        ctx.input.dropped.push(path.clone());
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let panes = &app.desktop.panes;
        assert_eq!(panes.groups_in_order(), [2, 0, 1]);
        assert_eq!(panes.active, 2);
        let tab = app.desktop.active_tab().unwrap();
        assert_eq!(tab.path, Some(noteboard_workspace::file_key(&path).unwrap()));
        let top = panes.group_rects[&2];
        assert!((top.x - root.x).abs() < 1. && (top.w - root.w).abs() < 1.);
        assert!(top.bottom() <= panes.group_rects[&0].y);
    }

    #[test]
    fn visual_duplicate_inherits_then_keeps_its_own_reading_position() {
        let mut app = workspace(&[]);
        let mut tab = Tab::draft(1, FileFormat::draft(FileKind::Markdown));
        let text: String = (0..160).map(|index| format!("Paragraph {index}\n\n")).collect();
        let source = &mut tab.ready_mut().unwrap().source;
        source.replace(0..0, &text);
        source.select_range(0..0);
        app.desktop.tabs.push(tab);
        let mut ctx = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(1200., 720., 1.).unwrap();
        let reading = |desktop: &Desktop| {
            desktop.tab(1).unwrap().ready().unwrap().note.as_ref().unwrap().view.reading_offset()
        };
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let body = app.desktop.panes.body_rects[&0];
        let initial = reading(&app.desktop);
        ctx.input.pointer = Some((body.x + body.w / 2., body.y + body.h / 2.));
        ctx.input.scroll = 900.;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let original = reading(&app.desktop);
        assert!(original > initial + 500., "initial={initial}, scrolled={original}");
        app.operation = Some(Box::new(|desktop, ui| desktop.split_tab(DragTab(0, 1), 0, Side::Right, true, ui)));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let right = reading(&app.desktop);
        assert!((right - original).abs() < 60., "original={original}, right={right}");
        let left_view = |desktop: &Desktop| {
            let view = desktop.panes.alternates[&(0, 1)].note.as_ref().unwrap();
            (view.reading_offset(), view.reading_viewport())
        };
        let (left_initial, left_body) = left_view(&app.desktop);
        assert!((left_initial - original).abs() < 60., "original={original}, left={left_initial}, right={right}");
        assert!(left_body.w > 100. && left_body.h > 100., "{left_body:?}");
        ctx.input.pointer = Some((left_body.x + left_body.w / 2., left_body.y + left_body.h / 2.));
        ctx.frame(&mut target, &mut app);
        ctx.input.scroll = 500.;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.desktop.panes.active, 1);
        assert!((reading(&app.desktop) - right).abs() < 10.);
        let (left_scrolled, _) = left_view(&app.desktop);
        assert!(left_scrolled > left_initial + 250., "left={left_initial} to {left_scrolled}, right={right}, viewport={left_body:?}");
        app.operation = Some(Box::new(|desktop, ui| desktop.activate_in_group(0, 1, ui)));
        for _ in 0..4 {
            ctx.frame(&mut target, &mut app);
        }
        let left_active = reading(&app.desktop);
        assert!((left_active - left_scrolled).abs() < 25., "left passive={left_scrolled}, left active={left_active}");
    }

    #[test]
    fn reorder_and_batch_close_stay_in_the_group_and_keep_pins() {
        let mut panes = Panes::default();
        for id in 1..=4 {
            panes.add(0, id);
        }
        let top = panes.insert_group(SplitTarget::Group(0), Side::Top);
        panes.move_view(DragTab(0, 4), top, None);
        assert_eq!(panes.groups_in_order(), [top, 0]);
        panes.move_view(DragTab(0, 3), 0, Some(1));
        assert_eq!(panes.tabs(0), [3, 1, 2]);
        panes.toggle_pin(DragTab(0, 3));
        assert_eq!(
            panes.batch_tabs(DragTab(0, 1), Batch::Others),
            [DragTab(0, 2)]
        );
        panes.forget(4);
        assert!(!panes.split());
    }
}
