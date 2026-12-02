//! Single-selection trees with WAI-ARIA tree view keyboard behavior.

use std::fmt::Display;
use std::hash::Hash;
use std::ops::Range;

use super::collapsible::REVEAL;
use super::{IconName, Response, Ui};
use crate::element::Content;
use crate::id::Id;
use crate::input::{Key, KeySet};
use crate::style::Style;

/// Width of the column the arrow is in, in logical pixels; leaves keep it so labels align.
const ARROW: f32 = 14.0;
/// How far each level is indented.
const INDENT: f32 = 16.0;
/// Space between the row's fill and its content, on each side.
const PAD: f32 = 6.0;

/// A row recorded in one pass for keyboard handling in the next.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeLine {
    pub(crate) tree: Id,
    pub(crate) item: Id,
    /// `None` at the top level.
    pub(crate) parent: Option<Id>,
    pub(crate) branch: bool,
    pub(crate) open: bool,
    pub(crate) selected: bool,
}

const NAVIGATION_KEYS: KeySet = KeySet::of(&[
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Home,
    Key::End,
]);

/// A tree being declared, created by [`Ui::tree`].
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # let mut selected = None;
/// # cpui::doctest::show(move |ui| {
/// ui.tree(&mut selected).children(|tree| {
///     tree.item("src", "src").icon(IconName::Folder).children(|tree| {
///         tree.item("src/main.rs", "main.rs").icon(IconName::File).show();
///     });
///     tree.item("README.md", "README.md").icon(IconName::File).show();
/// });
/// # });
/// ```
#[must_use = "a tree is declared by `children`"]
pub struct Tree<'u, 'a, T> {
    ui: &'u mut Ui<'a>,
    selected: &'u mut Option<T>,
}

impl<'a> Ui<'a> {
    /// A hierarchical list of expandable items, with the selection bound to `selected`.
    ///
    /// [`Tree::children`] declares top-level [`TreeUi::item`]s. Values identify items, preserving
    /// expansion across insertion, removal and reordering. Every item is declared, but only the
    /// rows near the visible part of the tree are built and drawn.
    ///
    /// A click selects; the arrow or a double click toggles. The tree is one Tab stop. Focused, Up
    /// and Down select, Right expands or enters the first child, Left collapses or goes to the
    /// parent, Home and End go to the ends, and Enter activates.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut selected = Some(2);
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     tree.item(1, "Inbox").icon(IconName::Mail).show();
    ///     tree.item(2, "Projects").default_open(true).children(|tree| {
    ///         tree.item(3, "CPUI").show();
    ///         tree.item(4, "Website").show();
    ///     });
    /// });
    /// # });
    /// ```
    pub fn tree<'u, T: PartialEq + Hash>(
        &'u mut self,
        selected: &'u mut Option<T>,
    ) -> Tree<'u, 'a, T> {
        Tree { ui: self, selected }
    }
}

impl<'a, T: PartialEq + Hash> Tree<'_, 'a, T> {
    /// Places the tree; `f` declares its top-level items.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.scroll().h(200).children(|ui| {
    ///     ui.tree(&mut selected).children(|tree| {
    ///         for i in 0..20 {
    ///             tree.item(i, format_args!("Item {i}")).show();
    ///         }
    ///     });
    /// });
    /// # });
    /// ```
    pub fn children(self, f: impl FnOnce(&mut TreeUi<'_, 'a, T>)) {
        let Tree { ui, selected } = self;
        let id = ui.next_id(super::Kind::Container);
        let focus = ui.tree_navigation(id);
        let has_selected = (ui.ctx.last_tree_lines.iter()).any(|l| l.tree == id && l.selected);
        // The keyboard is in the tree: focus is on one of its rows.
        let focus_now = ui.ctx.focus;
        let focused =
            (ui.ctx.last_tree_lines.iter()).any(|l| l.tree == id && Some(l.item) == focus_now);
        let node = ui.open(Style::column().w_fill(), Content::Box);
        ui.describe(id, node, accesskit::Role::Tree);
        let window = ui.cull_window(id);
        ui.nested(id, |ui| {
            let mut tree = TreeUi {
                ui,
                selected,
                tree: id,
                parent: None,
                depth: 0,
                focus,
                has_selected,
                focused,
                first: true,
                closing: false,
                y: 0.0,
                window,
                skipped: 0.0,
            };
            f(&mut tree);
            tree.flush();
        });
        ui.ctx.tree.close();
        ui.ctx.culled.push((id, node, window.0, window.1));
    }
}

impl Ui<'_> {
    /// Handles navigation keys using last pass's rows. Returns the item focus moved to.
    fn tree_navigation(&mut self, tree: Id) -> Option<Id> {
        let ctx = &mut *self.ctx;
        let mut at = (ctx.last_tree_lines.iter())
            .position(|l| l.tree == tree && Some(l.item) == ctx.focus)?;
        ctx.claim_keys(NAVIGATION_KEYS);
        let lines = &ctx.last_tree_lines;
        // Last pass declared exactly the visible rows, in display order.
        let ours = |i: &usize| lines[*i].tree == tree;
        let (mut focus, mut toggle) = (None, None);
        for &key in &ctx.input.keys {
            let line = lines[at];
            let next = || (at + 1..lines.len()).find(ours);
            let target = match key {
                Key::Down => next(),
                Key::Up => (0..at).rev().find(ours),
                Key::Home => (0..lines.len()).find(ours),
                Key::End => (0..lines.len()).rev().find(ours),
                Key::Right if line.branch && !line.open => {
                    toggle = Some((line.item, true));
                    None
                }
                // An open branch without children keeps the focus.
                Key::Right if line.branch => next().filter(|&i| lines[i].parent == Some(line.item)),
                Key::Left if line.branch && line.open => {
                    toggle = Some((line.item, false));
                    None
                }
                Key::Left => line
                    .parent
                    .and_then(|p| (0..at).rev().find(|&i| ours(&i) && lines[i].item == p)),
                _ => None,
            };
            if let Some(target) = target {
                at = target;
                focus = Some(lines[target].item);
            }
        }
        if let Some(focus) = focus {
            ctx.focus = Some(focus);
            ctx.focus_visible = true;
            ctx.reveal_focus = true;
        }
        if let Some((item, open)) = toggle {
            let frame = ctx.frames;
            ctx.toggles.insert(item, (open, frame));
        }
        focus
    }
}

/// Declares items, passed to [`Tree::children`] and [`TreeItem::children`].
///
/// # Examples
///
/// ```
/// # let mut selected = None;
/// # cpui::doctest::show(move |ui| {
/// ui.tree(&mut selected).children(|tree| {
///     let notes = tree.item("notes", "Notes").show();
///     tree.ui().context_menu(&notes).children(|ui| {
///         ui.menu_item("Rename");
///     });
/// });
/// # });
/// ```
pub struct TreeUi<'t, 'a, T> {
    ui: &'t mut Ui<'a>,
    selected: &'t mut Option<T>,
    tree: Id,
    parent: Option<Id>,
    depth: usize,
    /// The item reached by keyboard, selected when declared.
    focus: Option<Id>,
    /// An item was selected last pass.
    has_selected: bool,
    /// Focus is on one of the tree's items.
    focused: bool,
    /// The next item is the tree's first.
    first: bool,
    /// The items are inside a branch that is closing: shown, but out of keyboard reach.
    closing: bool,
    /// Top of the next row in the tree's height.
    y: f32,
    /// Rows outside this range of the tree's height are not built but leave their space.
    window: (f32, f32),
    /// Height of the rows not built since the last one built.
    skipped: f32,
}

impl<T> TreeUi<'_, '_, T> {
    /// Places the space of the rows not built.
    fn flush(&mut self) {
        let h = std::mem::take(&mut self.skipped);
        if h > 0.0 {
            self.ui.leaf(Style::default().w_fill().h(h), (0.0, 0.0), Content::Box);
        }
    }
}

impl<'t, 'a, T: PartialEq + Hash> TreeUi<'t, 'a, T> {
    /// An item with `value`, unique within the tree, shown as `label`.
    ///
    /// It is selected when `selected` holds its value.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     if tree.item(7, "Trash").icon(IconName::Trash).show().submitted() {
    ///         // Double-clicked, or Enter pressed: open the trash.
    ///     }
    /// });
    /// # });
    /// ```
    pub fn item<'u>(&'u mut self, value: T, label: impl Display) -> TreeItem<'u, 't, 'a, T> {
        let label = self.ui.push_text(label);
        TreeItem {
            tree: self,
            value,
            label,
            icon: None,
            default_open: false,
        }
    }

    /// Returns the tree's [`Ui`], for item popups such as context menus.
    ///
    /// Do not declare other widgets between items with it.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     let item = tree.item(1, "Report.pdf").show();
    ///     tree.ui().context_menu(&item).children(|ui| {
    ///         ui.menu_item("Delete").danger();
    ///     });
    /// });
    /// # });
    /// ```
    pub fn ui(&mut self) -> &mut Ui<'a> {
        self.ui
    }
}

/// A tree item being declared, created by [`TreeUi::item`].
///
/// Place it with [`show`](TreeItem::show), or [`children`](TreeItem::children) if it has any.
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # let mut selected = None;
/// # cpui::doctest::show(move |ui| {
/// ui.tree(&mut selected).children(|tree| {
///     tree.item("docs", "docs").icon(IconName::Folder).children(|tree| {
///         tree.item("docs/guide.md", "guide.md").show();
///     });
/// });
/// # });
/// ```
#[must_use = "a tree item is placed by `show` or `children`"]
pub struct TreeItem<'u, 't, 'a, T> {
    tree: &'u mut TreeUi<'t, 'a, T>,
    value: T,
    label: Range<u32>,
    icon: Option<IconName>,
    default_open: bool,
}

impl<'a, T: PartialEq + Hash> TreeItem<'_, '_, 'a, T> {
    /// An icon before the label.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     tree.item(1, "photo.png").icon(IconName::Image).show();
    /// });
    /// # });
    /// ```
    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Starts expanded when first shown.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     tree.item(1, "Favorites").default_open(true).children(|tree| {
    ///         tree.item(2, "Desktop").show();
    ///     });
    /// });
    /// # });
    /// ```
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Places an item without children.
    ///
    /// [`changed`](Response::changed) reports selection, [`submitted`](Response::submitted) double
    /// click or Enter, [`secondary_clicked`](Response::secondary_clicked) a context menu.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut selected = None;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tree(&mut selected).children(|tree| {
    ///     if tree.item(1, "notes.txt").show().changed() {
    ///         // Show a preview of the selected file.
    ///     }
    /// });
    /// # });
    /// ```
    pub fn show(self) -> Response {
        self.place(None::<fn(&mut TreeUi<'_, 'a, T>)>)
    }

    /// Places an item whose children `f` declares while expanded. Responds as [`show`](Self::show).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut selected = None;
    /// # let folders = [("Music", 3), ("Video", 2)];
    /// # cpui::doctest::show(move |ui| {
    /// // Items are told apart by (folder, track); a folder itself has no track.
    /// ui.tree(&mut selected).children(|tree| {
    ///     for (f, (name, count)) in folders.into_iter().enumerate() {
    ///         tree.item((f, None), name).children(|tree| {
    ///             for t in 0..count {
    ///                 tree.item((f, Some(t)), format_args!("Track {}", t + 1)).show();
    ///             }
    ///         });
    ///     }
    /// });
    /// # });
    /// ```
    pub fn children(self, f: impl FnOnce(&mut TreeUi<'_, 'a, T>)) -> Response {
        self.place(Some(f))
    }

    fn place(self, children: Option<impl FnOnce(&mut TreeUi<'_, 'a, T>)>) -> Response {
        let TreeItem {
            tree,
            value,
            label,
            icon,
            default_open,
        } = self;
        let branch = children.is_some();
        let first = std::mem::replace(&mut tree.first, false);
        let ui = &mut *tree.ui;
        let t = ui.ctx.theme;
        let id = ui.parent.with(("tree-item", &value));
        ui.ctx.check_key(id);
        let frame = ui.ctx.frames;
        let mut open = branch && {
            let entry = ui.ctx.toggles.entry(id).or_insert((default_open, frame));
            entry.1 = frame;
            entry.0
        };
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        let (focused, ring) = ui.take_focus(id, KeySet::ACTIVATE);
        let keys = &ui.ctx.input.keys;
        let (space, enter) = (
            focused && keys.contains(&Key::Space),
            focused && keys.contains(&Key::Enter),
        );
        let mut selected = tree.selected.as_ref() == Some(&value);
        let chosen = response.clicked || space || (tree.focus == Some(id) && !disabled);
        if chosen && !selected {
            *tree.selected = Some(value);
            (selected, response.changed) = (true, true);
        }
        let activated = response.double_clicked || enter;
        response.submitted = activated;
        let mut toggle = branch && activated;
        let turn = match branch {
            true => ui.ctx.animate_slower(id, 1, f32::from(open), REVEAL),
            false => 0.0,
        };
        // The tree's one Tab stop is the selected item, or the first without a selection.
        let tab_stop = !tree.closing && (selected || focused || (first && !tree.has_selected));
        // Rows far from view are only counted, except the ones focus is on or moves to.
        let top = tree.y;
        tree.y += t.row_height;
        let near = top + t.row_height > tree.window.0 && top < tree.window.1;
        if !(near || tab_stop || tree.focus == Some(id)) {
            tree.skipped += t.row_height;
        } else {
            tree.flush();
            let ui = &mut *tree.ui;
            let hover = (ui.ctx).animate(id, 0, if response.hovered { 1.0 } else { 0.0 });
            // The selected row is tinted with the accent while the tree has the keyboard, and
            // half as much while it does not; the pointer shows the plain fill of a row.
            let on = ui.ctx.animate(id, 2, f32::from(selected));
            let held = ui.ctx.animate(id, 3, f32::from(tree.focused));
            let tint = t.accent.alpha(0.08 + 0.08 * held);
            let fill = t.muted.alpha(hover).mix(tint, on);
            // The fill stops a pixel short above and below, so that rows read apart; the guides
            // run the whole height, and join from row to row.
            let style = Style::stack().w_fill().h(t.row_height).dimmed(&t, disabled);
            let node = ui.open(style, Content::Box);
            if !disabled {
                ui.ctx.widgets.push((id, node));
                if tab_stop {
                    ui.focus_order(id, node);
                }
            }
            let pill = Style::default()
                .w_fill()
                .h(t.row_height - 2.0)
                .offset(0, 1)
                .rounded(t.radius_sm)
                .bg(fill)
                .focus_ring(&t, ring);
            ui.leaf(pill, (0.0, 0.0), Content::Box);
            ui.open(Style::row().w_fill().h_fill().pl(PAD).pr(PAD), Content::Box);
            ui.nested(id, |ui| {
                // A line down from each open ancestor's arrow.
                for _ in 0..tree.depth {
                    let guide =
                        Style::row().w(INDENT).self_stretch().items_stretch().pl(ARROW / 2.0);
                    ui.open(guide, Content::Box);
                    ui.leaf(Style::default().w(1).bg(t.border), (0.0, 0.0), Content::Box);
                    ui.ctx.tree.close();
                }
                if branch {
                    toggle |= ui.tree_arrow(turn).clicked;
                } else {
                    ui.leaf(Style::default().w(ARROW), (0.0, 0.0), Content::Box);
                }
                if let Some(icon) = icon {
                    ui.icon_leaf(icon, t.font_size + 2.0, t.muted_foreground);
                    ui.leaf(Style::default().w(6), (0.0, 0.0), Content::Box);
                }
                ui.text_from(label.clone()).truncate();
            });
            ui.ctx.tree.close();
            ui.ctx.tree.close();
            let access = ui.describe(id, node, accesskit::Role::TreeItem);
            access.label = label;
            access.selected = Some(selected);
            access.level = Some(tree.depth);
            access.disabled = disabled;
        }
        let ui = &mut *tree.ui;
        if toggle {
            open = !open;
            ui.ctx.toggles.insert(id, (open, frame));
        }
        if let Some(access) = (ui.ctx.access.last_mut()).filter(|a| a.id == id) {
            access.expanded = branch.then_some(open);
        }
        let line = TreeLine {
            tree: tree.tree,
            item: id,
            parent: tree.parent,
            branch,
            open,
            selected,
        };
        if !tree.closing {
            ui.ctx.tree_lines.push(line);
        }
        // The children are declared while open, and until they have closed. On the way they
        // are clipped to last frame's height times the progress, so the rows below slide.
        if let Some(f) = children.filter(|_| open || turn > 0.0) {
            tree.flush();
            let body = Style::column().w_fill();
            let body_id = id.with("children");
            // A moving body shows its last height times the progress, as `begin_reveal` clips.
            let shown = tree.ui.ctx.full_rect_of(body_id).map_or(0.0, |r| r.h) * turn;
            let moving = tree.ui.begin_reveal(body_id, turn, body);
            let start = tree.y;
            let outer = (
                tree.parent.replace(id),
                tree.depth,
                tree.closing,
                tree.window,
            );
            tree.depth += 1;
            tree.closing |= !open;
            if moving {
                tree.window.1 = tree.window.1.min(start + shown);
            }
            let saved = (tree.ui.parent, tree.ui.counts);
            (tree.ui.parent, tree.ui.counts) = (id, [0; super::KINDS]);
            f(tree);
            tree.flush();
            (tree.ui.parent, tree.ui.counts) = saved;
            (tree.parent, tree.depth, tree.closing, tree.window) = outer;
            if moving {
                tree.y = start + shown;
            }
            tree.ui.end_reveal(moving);
        }
        response
    }
}

impl Ui<'_> {
    /// The arrow of a folder: a small one, pointing right at `turn` 0 and down at 1.
    fn tree_arrow(&mut self, turn: f32) -> Response {
        self.canvas(ARROW, ARROW).paint(|p| {
            let (sin, cos) = (turn * std::f32::consts::FRAC_PI_2).sin_cos();
            let c = ARROW / 2.0;
            let at = |x: f32, y: f32| (c + x * cos - y * sin, c + x * sin + y * cos);
            let color = p.theme().muted_foreground.alpha(0.7);
            p.line(at(-1.5, -3.0), at(1.5, 0.0), 1.25, color);
            p.line(at(1.5, 0.0), at(-1.5, 3.0), 1.25, color);
        })
    }
}
