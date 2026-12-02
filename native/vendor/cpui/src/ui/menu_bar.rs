//! In-window menu bar.

use std::fmt::Display;
use std::ops::Range;

use super::menu::MENU_MIN_WIDTH;
use super::{Kind, Ui};
use crate::element::Content;
use crate::input::{Key, KeySet};
use crate::layout::Place;
use crate::style::Style;

#[derive(Debug, Clone, Copy, Default)]
struct BarState {
    /// Index of the open menu.
    open: Option<usize>,
    /// Menu count of the last pass, for wrapping with Left and Right.
    count: usize,
    /// Title under the pointer last pass; switching happens only when it moves to another.
    hovered: Option<usize>,
    /// Disabled menus of the last pass, one bit each, which Left and Right skip.
    disabled: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BarScope {
    index: usize,
    /// The menu open at the end of this pass.
    open: Option<usize>,
    /// Titles under the pointer, last pass and this one.
    hovered_before: Option<usize>,
    hovered: Option<usize>,
    disabled: u64,
}

/// A menu bar made by [`Ui::menu_bar`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.menu_bar().children(|ui| {
///     ui.menu("File").children(|ui| {
///         ui.menu_item("New");
///         ui.menu_item("Open…");
///     });
///     ui.menu("Help").children(|ui| {
///         ui.menu_item("About");
///     });
/// });
/// # });
/// ```
#[must_use = "a menu bar is declared by `children`"]
pub struct MenuBar<'u, 'a> {
    ui: &'u mut Ui<'a>,
}

/// A menu in a [`MenuBar`], made by [`Ui::menu`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.menu_bar().children(|ui| {
///     ui.menu("Edit").children(|ui| {
///         ui.menu_item("Undo");
///         ui.menu_separator();
///         ui.menu_item("Select All");
///     });
/// });
/// # });
/// ```
#[must_use = "a menu is declared by `children`"]
pub struct Menu<'u, 'a> {
    ui: &'u mut Ui<'a>,
    title: Range<u32>,
}

impl<'a> Ui<'a> {
    /// A full-width menu bar, usually the first row. [`MenuBar::children`] declares its menus
    /// with [`Ui::menu`].
    ///
    /// Clicking a title opens its menu. While one is open, hovering another title switches to it,
    /// and Left and Right move between menus, passing over disabled ones. Choosing an item, Escape
    /// or an outside press closes it. A focused title opens with Space, Enter or Down, and Up and
    /// Down move between items.
    ///
    /// Items with an [`action`](crate::Element::action) show its key, which works even while the
    /// menu is closed.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::actions! { enum Command { Save = "save", Quit = "quit" } }
    /// # cpui::doctest::show(move |ui| {
    /// ui.menu_bar().children(|ui| {
    ///     ui.menu("File").children(|ui| {
    ///         ui.menu_item("Save").action(Command::Save);
    ///         ui.menu_separator();
    ///         ui.menu_item("Quit").action(Command::Quit);
    ///     });
    /// });
    /// if ui.action(Command::Save) {
    ///     // Save, from the menu or the key.
    /// }
    /// # });
    /// ```
    pub fn menu_bar(&mut self) -> MenuBar<'_, 'a> {
        MenuBar { ui: self }
    }

    /// A menu in the current [menu bar](Ui::menu_bar). [`Menu::children`] declares its items with
    /// [`Ui::menu_item`], [`Ui::menu_separator`] and [`Ui::menu_label`].
    ///
    /// # Panics
    ///
    /// In debug builds, when declared outside [`MenuBar::children`].
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut wrap = true;
    /// # cpui::doctest::show(move |ui| {
    /// ui.menu_bar().children(|ui| {
    ///     ui.menu("View").children(|ui| {
    ///         if ui.menu_item(if wrap { "Don't Wrap" } else { "Wrap Lines" }).clicked() {
    ///             wrap = !wrap;
    ///         }
    ///     });
    /// });
    /// # });
    /// ```
    pub fn menu(&mut self, title: impl Display) -> Menu<'_, 'a> {
        let title = self.push_text(title);
        Menu { ui: self, title }
    }
}

impl<'a> MenuBar<'_, 'a> {
    /// Places the menu bar with the menus declared by `f`, and returns the result of `f`.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().fill().children(|ui| {
    ///     ui.menu_bar().children(|ui| {
    ///         ui.menu("File").children(|ui| {
    ///             ui.menu_item("Close Window");
    ///         });
    ///     });
    ///     ui.column().fill().p(16).children(|ui| {
    ///         ui.text("Content");
    ///     });
    /// });
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let ui = self.ui;
        let t = ui.ctx.theme;
        let id = ui.next_id(Kind::Container);
        let mut state = ui.local(id, BarState::default);
        // Left and Right cycle menus. `count` is nonzero while one is open.
        if let Some(mut open) = state.open {
            ui.ctx.claim_keys(KeySet::of(&[Key::Left, Key::Right]));
            let count = state.count;
            // The nearest enabled menu that way; if there is none, the open one stays.
            let next = |from: usize, back: bool| {
                (1..count)
                    .map(|n| {
                        if back {
                            (from + count - n) % count
                        } else {
                            (from + n) % count
                        }
                    })
                    .find(|&i| i >= 64 || state.disabled & (1 << i) == 0)
                    .unwrap_or(from)
            };
            for key in &ui.ctx.input.keys {
                match key {
                    Key::Left => open = next(open, true),
                    Key::Right => open = next(open, false),
                    _ => {}
                }
            }
            state.open = Some(open);
        }
        let node = ui.open(Style::column().w_fill().bg(t.background), Content::Box);
        ui.describe(id, node, accesskit::Role::MenuBar);
        ui.open(Style::row().w_fill().gap(2).px(4).py(2), Content::Box);
        let scope = BarScope {
            index: 0,
            open: state.open,
            hovered_before: state.hovered,
            hovered: None,
            disabled: 0,
        };
        let outer = ui.menu_bar.replace(scope);
        let result = ui.nested(id, f);
        let scope = std::mem::replace(&mut ui.menu_bar, outer).unwrap_or(scope);
        ui.ctx.tree.close();
        let line = Style::default().w_fill().h(1).bg(t.border);
        ui.leaf(line, (0.0, 0.0), Content::Box);
        ui.ctx.tree.close();
        let state = BarState {
            open: scope.open.filter(|&i| i < scope.index),
            count: scope.index,
            hovered: scope.hovered,
            disabled: scope.disabled,
        };
        ui.local_mut(id, BarState::default, |s| *s = state);
        result
    }
}

impl<'a> Menu<'_, 'a> {
    /// Places the title; `f` declares the items while open. Returns the result of `f`, or `None`
    /// while closed.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.menu_bar().children(|ui| {
    ///     let chosen = ui.menu("Sort").children(|ui| {
    ///         if ui.menu_item("By Name").clicked() {
    ///             return Some("name");
    ///         }
    ///         ui.menu_item("By Date").clicked().then_some("date")
    ///     });
    ///     if let Some(Some(order)) = chosen {
    ///         // Sort by `order`.
    ///     }
    /// });
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> Option<R> {
        let ui = self.ui;
        let Some(mut scope) = ui.menu_bar else {
            debug_assert!(false, "`Ui::menu` belongs inside `MenuBar::children`");
            return None;
        };
        let index = scope.index;
        scope.index += 1;
        let t = ui.ctx.theme;
        let id = ui.next_id(Kind::Button);
        let disabled = ui.disabled;
        if disabled && index < 64 {
            scope.disabled |= 1 << index;
        }
        let response = ui.respond(id);
        let keys = KeySet::of(&[Key::Space, Key::Enter, Key::Down]);
        let (focused, ring) = ui.take_focus(id, keys);
        let down = focused && ui.ctx.input.keys.contains(&Key::Down);
        let was_open = scope.open == Some(index);
        // Not while the button is held: a click on another title would switch to it, then close it.
        let entered = response.hovered && !ui.ctx.input.down && scope.hovered_before != Some(index);
        if response.hovered {
            scope.hovered = Some(index);
        }
        if response.clicked || ui.activated(focused) {
            scope.open = if was_open { None } else { Some(index) };
        } else if down || (entered && scope.open.is_some()) {
            scope.open = Some(index);
        }
        let mut open = scope.open == Some(index);
        let hover = if response.hovered { 1.0 } else { 0.0 };
        let lit = (ui.ctx).animate(id, 0, if open { 1.0 } else { hover });
        let mut style = Style::row()
            .h(t.control_height_sm)
            .px(crate::style::ITEM_PADDING)
            .rounded(t.radius_sm)
            .bg(t.muted.alpha(lit));
        style = style.focus_ring(&t, ring);
        style = style.dimmed(&t, disabled);
        let node = ui.open(style, Content::Box);
        ui.interactive(id, node);
        ui.nested(id, |ui| {
            ui.text_leaf_range(self.title.clone(), t.font_size, t.foreground, false);
        });
        ui.ctx.tree.close();
        let access = ui.describe(id, node, accesskit::Role::MenuItem);
        (access.label, access.expanded) = (self.title, Some(open));
        access.disabled = disabled;
        let mut result = None;
        // Distinct ids per menu keep focus and hover from carrying to another menu.
        ui.nested(id, |ui| {
            if open {
                let panel = ui.peek_id(Kind::Overlay);
                // A click handles the own title; another title closes this menu and opens on release.
                if !response.clicked && ui.dismissed(panel, response.last_rect) {
                    scope.open = None;
                    open = false;
                    // No press means Escape: focus returns to the title.
                    if !ui.ctx.input.pressed {
                        ui.ctx.focus = Some(id);
                        ui.ctx.focus_visible = true;
                    }
                }
            }
            if !open {
                return;
            }
            ui.ctx.claim_keys(KeySet::of(&[Key::Up, Key::Down]));
            let place = Place::Below(response.last_rect);
            let style = |s: Style| s.min_w(MENU_MIN_WIDTH);
            let outer = ui.menu_bar.take();
            let (value, chosen) = ui.menu_panel(place, style, accesskit::Role::Menu, f);
            ui.menu_bar = outer;
            if chosen {
                scope.open = None;
                ui.ctx.focus = None;
            }
            result = Some(value);
        });
        ui.menu_bar = Some(scope);
        result
    }
}
