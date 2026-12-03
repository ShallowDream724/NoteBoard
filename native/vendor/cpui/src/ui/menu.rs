//! The menu row shared by context menus, menu bar menus, popovers and select lists.

use std::fmt::Display;
use std::ops::Range;

use super::{Element, IconName, Kind, Response, Ui, Widget};
use crate::action::{Action, ActionKey};
use crate::element::Content;
use crate::input::{KeySet, Shortcut};
use crate::layout::{FLOAT_GAP, Place};
use crate::style::Style;

/// A menu item, declared with [`Ui::menu_item`] and set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::{IconName, Shortcut};
/// # cpui::doctest::show(move |ui| {
/// let target = ui.button("report.txt").ghost().response();
/// ui.context_menu(&target).children(|ui| {
///     ui.menu_item("Copy").icon(IconName::Copy).shortcut(Shortcut::command('c'));
///     ui.menu_separator();
///     ui.menu_item("Delete").icon(IconName::Trash).danger();
/// });
/// # });
/// ```
#[derive(Debug, Clone, Default)]
pub struct MenuItem {
    row: MenuRow,
}

#[derive(Debug, Clone, Default)]
pub(super) struct MenuRow {
    pub(super) text: Range<u32>,
    /// Whether a select option is current; `None` for menu items.
    pub(super) checked: Option<bool>,
    /// Whether an item that is switched on and off is on; `None` for the others.
    pub(super) toggled: Option<bool>,
    /// A second, quieter line under the text.
    pub(super) description: Option<Range<u32>>,
    pub(super) icon: Option<IconName>,
    pub(super) shortcut: Option<Shortcut>,
    pub(super) danger: bool,
    pub(super) danger_on_hover: bool,
    pub(super) action: Option<ActionKey>,
}

/// The least width of a menu, in logical pixels.
pub(super) const MENU_MIN_WIDTH: f32 = 192.0;
/// Space kept between an item's text and its shortcut, beyond the row's gap.
const SHORTCUT_GAP: f32 = 16.0;
/// Size of the check at the end of a chosen row.
const CHECK: (f32, f32) = (10.0, 8.0);

/// The check at the end of a chosen or switched-on row, in the accent color.
pub(super) fn check_mark(ui: &mut Ui<'_>) {
    let (w, h) = CHECK;
    ui.canvas(w, h).paint(|p| {
        let c = p.theme().accent;
        p.line((1.0, 4.0), (4.0, 7.0), 1.5, c);
        p.line((4.0, 7.0), (9.0, 1.0), 1.5, c);
    });
}

impl<'a> Ui<'a> {
    /// Accept a custom control in the currently declared menu, as a menu item would.
    pub fn accept_menu_choice(&mut self) {
        self.chosen = true;
    }

    /// A menu item for [`Ui::context_menu`] and [`Ui::popover`]. The up and down arrows move
    /// between items and Enter chooses one. Choosing an item closes the menu.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("report.txt").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     if ui.menu_item("Open").clicked() {
    ///         // Open the file.
    ///     }
    /// });
    /// # });
    /// ```
    pub fn menu_item(&mut self, text: impl Display) -> Element<'_, 'a, MenuItem> {
        let text = self.push_text(text);
        let row = MenuRow {
            text,
            ..MenuRow::default()
        };
        Element::new(self, MenuItem { row })
    }

    /// A line between groups of menu items.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("photo.png").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_item("Open");
    ///     ui.menu_separator();
    ///     ui.menu_item("Delete").danger();
    /// });
    /// # });
    /// ```
    pub fn menu_separator(&mut self) {
        let padding = if self.menu_row_height.is_some() { 5 } else { 4 };
        self.open(Style::column().w_fill().py(padding), Content::Box);
        self.separator();
        self.ctx.tree.close();
    }

    /// A small heading over a group of menu items.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("photo.png").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_label("Share");
    ///     ui.menu_item("Copy link");
    /// });
    /// # });
    /// ```
    pub fn menu_label(&mut self, text: impl Display) {
        let style = Style::row()
            .w_fill()
            .px(crate::style::ITEM_PADDING)
            .pt(6)
            .pb(4);
        self.open(style, Content::Box);
        self.text(text).text_sm().muted().font_medium().truncate();
        self.ctx.tree.close();
    }

    /// A menu panel at `place`, with `style` adjusting the default. Returns `f`'s result and
    /// whether an item was chosen. That choice does not count for an outer popover or menu.
    pub(super) fn menu_panel<R>(
        &mut self,
        place: Place,
        style: impl FnOnce(Style) -> Style,
        role: accesskit::Role,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> (R, bool) {
        self.menu_panel_sized(place, style, role, None, f)
    }

    pub(super) fn menu_panel_sized<R>(
        &mut self,
        place: Place,
        style: impl FnOnce(Style) -> Style,
        role: accesskit::Role,
        row_height: Option<f32>,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> (R, bool) {
        let radius = self.ctx.theme.radius;
        let style = style(self.panel_style(4.0).gap(0).rounded(radius));
        let outer = std::mem::take(&mut self.chosen);
        // Whether an item has an icon is known once the items are declared: the others then keep
        // room for one, so that every text starts at the same place.
        let key = (self.peek_id(Kind::Overlay), "icons");
        let reserve = self.local(key, || false);
        let icons = std::mem::replace(&mut self.menu_icons, (reserve, false));
        let old_height = std::mem::replace(&mut self.menu_row_height, row_height);
        let (result, id, node) = self.panel_layer(place, style, FLOAT_GAP, f);
        self.menu_row_height = old_height;
        let (_, seen) = std::mem::replace(&mut self.menu_icons, icons);
        if seen != reserve {
            self.local_mut(key, || false, |kept| *kept = seen);
            self.ctx.relayout = true;
        }
        self.describe(id, node, role);
        (result, std::mem::replace(&mut self.chosen, outer))
    }

    pub(super) fn menu_row(&mut self, row: MenuRow) -> Response {
        let ui = self;
        let id = ui.next_id(Kind::Button);
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        let t = ui.ctx.theme;
        // Arrows move focus between items; Space or Enter chooses.
        let focused = ui.ctx.focus == Some(id) && !disabled;
        if focused {
            ui.ctx.claim_keys(KeySet::ACTIVATE);
        }
        if ui.activated(focused) {
            response.clicked = true;
        }
        let lit = response.hovered || focused;
        let hover = ui.ctx.animate(id, 0, if lit { 1.0 } else { 0.0 });
        let color = if row.danger || (row.danger_on_hover && lit) {
            t.danger
        } else {
            t.foreground
        };
        let mut style = Style::item(&t, hover).dimmed(&t, disabled);
        if let Some(height) = ui.menu_row_height {
            style = style.min_h(height).px(10).gap(10).rounded(5);
        }
        if row.description.is_some() {
            // Two lines need room above and below that one line gets from the row height.
            style = style.py(6);
        }
        let node = ui.open(style, Content::Box);
        if !disabled {
            ui.ctx.widgets.push((id, node));
            ui.ctx.menu_items.push((id, node));
        }
        ui.nested(id, |ui| {
            let icon_size = t.font_size + 2.0;
            if let Some(icon) = row.icon {
                ui.menu_icons.1 = true;
                ui.icon_leaf(icon, icon_size, color);
            } else if ui.menu_icons.0 {
                ui.leaf(
                    Style::default().w(icon_size).h(icon_size),
                    (0.0, 0.0),
                    Content::Box,
                );
            }
            match row.description.clone() {
                Some(description) => {
                    ui.open(Style::column().gap(1), Content::Box);
                    ui.text_leaf_range(row.text.clone(), t.font_size, color, false);
                    let muted = t.muted_foreground;
                    ui.text_leaf_range(description, t.font_size_sm, muted, false);
                    ui.ctx.tree.close();
                }
                None => {
                    ui.text_leaf_range(row.text.clone(), t.font_size, color, false);
                }
            }
            ui.spacer();
            if let Some(shortcut) = row.shortcut {
                // Apart from the longest text.
                ui.leaf(Style::default().w(SHORTCUT_GAP), (0.0, 0.0), Content::Box);
                let muted = t.muted_foreground;
                ui.text_leaf(shortcut, t.font_size_sm, muted, false);
            }
            // An item switched off keeps the room of its check, so that nothing moves.
            let check = row.checked == Some(true) || row.toggled == Some(true);
            if check {
                check_mark(ui);
            } else if row.toggled.is_some() {
                let (w, h) = CHECK;
                ui.leaf(Style::default().w(w).h(h), (0.0, 0.0), Content::Box);
            }
        });
        ui.ctx.tree.close();
        let role = match (row.checked, row.toggled) {
            (Some(_), _) => accesskit::Role::ListBoxOption,
            (None, Some(_)) => accesskit::Role::MenuItemCheckBox,
            (None, None) => accesskit::Role::MenuItem,
        };
        let access = ui.describe(id, node, role);
        (access.label, access.selected) = (row.text, row.checked);
        access.toggled = row.toggled;
        if let Some(description) = row.description {
            access.description = description;
        }
        access.disabled = disabled;
        access.shortcut = row.shortcut;
        if response.clicked {
            // An item that is switched on and off leaves the menu open for the next one.
            ui.chosen |= row.toggled.is_none();
            if let Some(action) = row.action {
                ui.ctx.trigger(action);
            }
        }
        response
    }
}

impl Element<'_, '_, MenuItem> {
    /// Shows the danger color only under the pointer or when focused from the keyboard.
    pub fn danger_on_hover(self) -> Self {
        self.with(|item| item.row.danger_on_hover = true)
    }

    /// Shows the icon `icon` before the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("notes").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_item("Rename").icon(IconName::Edit);
    /// });
    /// # });
    /// ```
    pub fn icon(self, icon: IconName) -> Self {
        self.with(|m| m.row.icon = Some(icon))
    }

    /// Shows the keyboard shortcut of the same command at the end of the item. It does not
    /// handle the key; [`action`](Self::action) shows the bound key and handles it as well.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Shortcut;
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("notes").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_item("Save").shortcut(Shortcut::command('s'));
    /// });
    /// # });
    /// ```
    pub fn shortcut(self, shortcut: Shortcut) -> Self {
        self.with(|m| m.row.shortcut = Some(shortcut))
    }

    /// Triggers `action` when chosen, so [`Ui::action`] handles the item and the action's keys in
    /// one place. The item shows the action's first key and is disabled while the action is (see
    /// [`Ui::set_action_enabled`]).
    ///
    /// # Examples
    ///
    /// ```
    /// cpui::actions! {
    ///     enum Command {
    ///         Rename = "rename",
    ///     }
    /// }
    ///
    /// # cpui::doctest::show(move |ui| {
    /// if ui.action(Command::Rename) {
    ///     // Start renaming.
    /// }
    /// let item = ui.button("notes").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_item("Rename").action(Command::Rename);
    /// });
    /// # });
    /// ```
    pub fn action<A: Action>(self, action: A) -> Self {
        let action = ActionKey::of(action);
        let key = self.ui.ctx.keymap().first_key(action);
        let enabled = self.ui.ctx.action_enabled(action);
        self.with(|m| {
            m.row.action = Some(action);
            m.row.shortcut = m.row.shortcut.or(key);
        })
        .disabled(!enabled)
    }

    /// A second, quieter line under the text, saying what the item does.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let more = ui.button("More").response();
    /// ui.dropdown_menu(&more).children(|ui| {
    ///     ui.menu_item("New file").description("Create a new file");
    /// });
    /// # });
    /// ```
    pub fn description(self, text: impl Display) -> Self {
        let text = self.ui.push_text(text);
        self.with(|m| m.row.description = Some(text))
    }

    /// Makes the item one that is switched on and off, with a check at its end while `checked`.
    /// Choosing it leaves the menu open, so that several can be changed in a row: switch your
    /// value when it is [clicked](crate::Response::clicked).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut bold = false;
    /// # cpui::doctest::show(move |ui| {
    /// let format = ui.button("Format").response();
    /// ui.dropdown_menu(&format).children(|ui| {
    ///     if ui.menu_item("Bold").checked(bold).clicked() {
    ///         bold = !bold;
    ///     }
    /// });
    /// # });
    /// ```
    pub fn checked(self, checked: bool) -> Self {
        self.with(|m| m.row.toggled = Some(checked))
    }

    /// A destructive command: the text and icon take the danger color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let item = ui.button("notes").ghost().response();
    /// ui.context_menu(&item).children(|ui| {
    ///     ui.menu_item("Delete").danger();
    /// });
    /// # });
    /// ```
    pub fn danger(self) -> Self {
        self.with(|m| m.row.danger = true)
    }
}

impl Widget for MenuItem {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        ui.menu_row(self.row)
    }
}
