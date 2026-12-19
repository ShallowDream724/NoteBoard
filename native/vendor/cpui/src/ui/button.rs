//! Buttons.

use std::fmt::Display;
use std::ops::Range;

use super::{Element, IconSource, Kind, Response, Size, Ui, Widget};
use crate::Color;
use crate::action::{Action, ActionKey};
use crate::element::Content;
use crate::input::{KeySet, Shortcut};
use crate::style::{Sizing, Style};

/// The look of a button.
///
/// # Examples
///
/// ```
/// # use cpui::ButtonVariant;
/// # let destructive = true;
/// # cpui::doctest::show(move |ui| {
/// let variant = if destructive {
///     ButtonVariant::Danger
/// } else {
///     ButtonVariant::Primary
/// };
/// ui.button("Apply").variant(variant);
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// The main action: accent background.
    Primary,
    /// An ordinary action: [`Theme::secondary`](crate::Theme::secondary) background.
    #[default]
    Secondary,
    /// A transparent button with a border.
    Outline,
    /// No background until hovered.
    Ghost,
    /// A destructive action: red background.
    Danger,
    /// Accent text without a background.
    Link,
}

/// A button made by [`Ui::button`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # cpui::doctest::show(move |ui| {
/// ui.button("Save").primary().w_fill();
/// ui.button("Cancel").outline().small();
/// ui.button("Delete").icon(IconName::Trash).danger().disabled(true);
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Button {
    text: Range<u32>,
    width: Sizing,
    variant: ButtonVariant,
    size: Size,
    icon: Option<IconSource>,
    icon_end: Option<IconSource>,
    menu_chevron: bool,
    icon_only: bool,
    loading: bool,
    focusable_when_disabled: bool,
    metrics: Option<ButtonMetrics>,
    weight: crate::FontWeight,
    font: crate::FontKind,
    colors: Option<ButtonColors>,
    /// The action triggered on click and its first key.
    action: Option<(ActionKey, Option<Shortcut>)>,
}

#[derive(Debug, Clone, Copy)]
struct ButtonMetrics {
    height: f32,
    padding: f32,
    radius: f32,
    text_size: f32,
    icon_size: f32,
}

#[derive(Debug, Clone, Copy)]
struct ButtonColors {
    background: Color,
    hover: Color,
    pressed: Color,
    foreground: Color,
    hover_foreground: Color,
}

impl<'a> Ui<'a> {
    /// A button showing `text`. It is neutral unless a variant such as
    /// [`primary`](Element::primary) is set.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut count = 0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Add one").clicked() {
    ///     count += 1;
    /// }
    /// ui.text(format_args!("Clicked {count} times"));
    /// # });
    /// ```
    pub fn button(&mut self, text: impl Display) -> Element<'_, 'a, Button> {
        let text = self.push_text(text);
        self.button_from(text)
    }

    pub(crate) fn button_from(&mut self, text: Range<u32>) -> Element<'_, 'a, Button> {
        let button = Button {
            text,
            width: Sizing::Fit,
            variant: ButtonVariant::default(),
            size: Size::Medium,
            icon: None,
            icon_end: None,
            menu_chevron: false,
            icon_only: false,
            loading: false,
            focusable_when_disabled: false,
            metrics: None,
            weight: crate::FontWeight::NORMAL,
            font: crate::FontKind::Ui,
            colors: None,
            action: None,
        };
        Element::new(self, button)
    }
}

impl Element<'_, '_, Button> {
    /// Chooses the font weight of the button label.
    pub fn font_weight(self, weight: crate::FontWeight) -> Self {
        self.with(|b| b.weight = weight)
    }

    /// Chooses the font of the button label: the interface font unless a label shows the
    /// user's own text in another, as a title written in a document's font does.
    pub fn font(self, kind: crate::FontKind) -> Self {
        self.with(|b| b.font = kind)
    }

    /// Sets the control's logical-pixel height, horizontal padding, radius and glyph sizes.
    /// An icon-only button with custom metrics accepts a fixed width via [`Self::w`].
    pub fn metrics(
        self,
        height: f32,
        padding: f32,
        radius: f32,
        text_size: f32,
        icon_size: f32,
    ) -> Self {
        self.with(|b| {
            b.metrics = Some(ButtonMetrics {
                height,
                padding,
                radius,
                text_size,
                icon_size,
            })
        })
    }

    /// Sets the idle, hover and pressed backgrounds, and the idle and hover foregrounds.
    pub fn colors(
        self,
        background: Color,
        hover: Color,
        pressed: Color,
        foreground: Color,
        hover_foreground: Color,
    ) -> Self {
        self.with(|b| {
            b.colors = Some(ButtonColors {
                background,
                hover,
                pressed,
                foreground,
                hover_foreground,
            })
        })
    }

    /// The look.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::ButtonVariant;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Cancel").variant(ButtonVariant::Ghost);
    /// # });
    /// ```
    pub fn variant(self, variant: ButtonVariant) -> Self {
        self.with(|b| b.variant = variant)
    }

    /// The main action: accent background.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Save").primary();
    /// # });
    /// ```
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    /// A transparent button with a border.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Export").outline();
    /// # });
    /// ```
    pub fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }

    /// No background until hovered.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("More").ghost();
    /// # });
    /// ```
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// A destructive action.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Delete account").danger();
    /// # });
    /// ```
    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    /// Accent text without a background.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().children(|ui| {
    ///     ui.text("No account yet?");
    ///     ui.button("Sign up").link();
    /// });
    /// # });
    /// ```
    pub fn link(self) -> Self {
        self.variant(ButtonVariant::Link)
    }

    /// The small size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Edit").outline().small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|b| b.size = Size::Small)
    }

    /// The large size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Get started").primary().large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|b| b.size = Size::Large)
    }

    /// The size of the widget this button belongs to.
    pub(crate) fn control_size(self, size: Size) -> Self {
        self.with(|b| b.size = size)
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("OK").w(120);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|b| b.width = width)
    }

    /// Takes the remaining width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).children(|ui| {
    ///     ui.button("Sign in").primary().w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    /// Shows the icon `icon` before the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("New").icon(IconName::Plus).primary();
    /// ui.button("Delete").icon(IconName::Trash).danger();
    /// # });
    /// ```
    pub fn icon(self, icon: impl Into<IconSource>) -> Self {
        self.with(|b| b.icon = Some(icon.into()))
    }

    /// Shows the icon `icon` after the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Next").icon_end(IconName::ChevronRight);
    /// # });
    /// ```
    pub fn icon_end(self, icon: impl Into<IconSource>) -> Self {
        self.with(|b| {
            b.icon_end = Some(icon.into());
            b.menu_chevron = false;
        })
    }

    /// Show an arrow that follows the button's dropdown or popover, including
    /// hover, keyboard activation and dismissal. With `icon_only` it is centered.
    pub fn menu_chevron(self) -> Self {
        self.with(|b| {
            b.icon_end = None;
            b.menu_chevron = true;
        })
    }

    /// Shows only the icon; the text stays the accessible name. Without an icon the text shows.
    ///
    /// Add a [`tooltip`](Element::tooltip): debug builds check for one.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Refresh").icon(IconName::Refresh).ghost().icon_only().tooltip("Refresh");
    /// # });
    /// ```
    pub fn icon_only(self) -> Self {
        self.with(|b| b.icon_only = true)
    }

    /// While `loading`, shows a spinner in place of the icon and ignores clicks.
    ///
    /// # Examples
    ///
    /// ```
    /// # let saving = true;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Save").primary().loading(saving);
    /// # });
    /// ```
    pub fn loading(self, loading: bool) -> Self {
        self.with(|b| b.loading = loading).disabled(loading)
    }

    /// Keeps this button focusable while disabled, without allowing activation. Use this when
    /// the user needs to find an unavailable action and read its explanation. A tooltip still
    /// shows on keyboard focus, and [`tab_stop(false)`](Element::tab_stop) still skips it.
    /// A disabled enclosing container still prevents focus.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Stop reading")
    ///     .disabled(true)
    ///     .focusable_when_disabled(true)
    ///     .tooltip("Nothing is playing");
    /// # });
    /// ```
    pub fn focusable_when_disabled(self, on: bool) -> Self {
        self.with(|button| button.focusable_when_disabled = on)
    }

    /// Triggers `action` on click; handle it in [`Ui::action`], together with the action's keys.
    /// The button is disabled while the action is ([`Ui::set_action_enabled`]).
    ///
    /// The tooltip shows the action's first key, using the button's text if it has none. A later
    /// [`tooltip`](Element::tooltip) replaces both.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// cpui::actions! {
    ///     enum Command {
    ///         Rescan = "rescan",
    ///     }
    /// }
    ///
    /// # cpui::doctest::show(move |ui| {
    /// if ui.action(Command::Rescan) {
    ///     // Scan again.
    /// }
    /// ui.button("Rescan").icon(IconName::Refresh).action(Command::Rescan);
    /// # });
    /// ```
    pub fn action<A: Action>(mut self, action: A) -> Self {
        let action = ActionKey::of(action);
        let key = self.ui.ctx.keymap().first_key(action);
        let enabled = self.ui.ctx.action_enabled(action);
        if key.is_some() && self.tooltip.is_none() {
            self.tooltip = Some(self.spec().text.clone());
        }
        self.tooltip_key = key;
        self.with(|b| b.action = Some((action, key)))
            .disabled(!enabled)
    }
}

impl Widget for Button {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Button);
        let disabled = ui.disabled;
        let focus_only = disabled && !ui.disabled_by_parent && self.focusable_when_disabled;
        let mut response = ui.respond_with_focus(id, !disabled || focus_only);
        let (focused, ring) = if focus_only {
            ui.focus_state(id, KeySet::ACTIVATE)
        } else {
            ui.take_focus(id, KeySet::ACTIVATE)
        };
        if !disabled && ui.activated(focused) {
            response.activate();
        }
        if response.clicked
            && let Some((action, _)) = self.action
        {
            ui.ctx.trigger(action);
        }
        let t = ui.ctx.theme;
        let hover = ui
            .ctx
            .animate(id, 0, if response.hovered { 1.0 } else { 0.0 });
        let clear = t.muted.alpha(0.0);
        // (background, hover, pressed, text, border).
        let (bg, over, down, text, border) = match self.variant {
            ButtonVariant::Primary => (
                t.accent,
                t.accent_hover,
                t.accent_active,
                t.accent_foreground,
                None,
            ),
            ButtonVariant::Danger => (
                t.danger,
                t.danger_hover,
                t.danger_active,
                t.danger_foreground,
                None,
            ),
            ButtonVariant::Secondary => (
                t.secondary,
                t.secondary.mix(t.secondary_foreground, 0.05),
                t.secondary.mix(t.secondary_foreground, 0.1),
                t.secondary_foreground,
                None,
            ),
            ButtonVariant::Outline => (
                t.surface,
                t.muted,
                t.muted.mix(t.foreground, 0.06),
                t.foreground,
                Some(t.border_strong),
            ),
            ButtonVariant::Ghost => (
                clear,
                t.muted,
                t.muted.mix(t.foreground, 0.06),
                t.foreground,
                None,
            ),
            ButtonVariant::Link => (
                clear,
                clear,
                clear,
                t.accent.mix(t.accent_hover, hover),
                None,
            ),
        };
        let (bg, over, down, text, border) =
            self.colors
                .map_or((bg, over, down, text, border), |colors| {
                    (
                        colors.background,
                        colors.hover,
                        colors.pressed,
                        colors.foreground.mix(colors.hover_foreground, hover),
                        border,
                    )
                });
        let background = if response.pressed {
            down
        } else {
            bg.mix(over, hover)
        };
        let (height, px, size) = (
            self.size.height(&t),
            self.size.padding(&t),
            self.size.font(&t),
        );
        let px = if self.variant == ButtonVariant::Link {
            2.0
        } else {
            px
        };
        let metrics = self.metrics.unwrap_or(ButtonMetrics {
            height,
            padding: px,
            radius: t.radius,
            text_size: size,
            icon_size: size + 2.0,
        });
        let mut style = Style::row()
            .w(self.width)
            .h(metrics.height)
            .px(metrics.padding)
            .rounded(metrics.radius)
            .bg(background)
            .center();
        if let Some(border) = border {
            style = style.border(1, border);
        }
        style = style.dimmed(&t, disabled && !self.loading);
        style = style.focus_ring(&t, ring);
        let icon_size = metrics.icon_size;
        let icon = if self.loading { None } else { self.icon };
        let has_icon = self.loading || icon.is_some() || self.menu_chevron && self.icon_only;
        let icon_only = self.icon_only && has_icon;
        debug_assert!(
            !icon_only || ui.tooltip_pending,
            "an icon-only button needs a tooltip"
        );
        if icon_only {
            if self.metrics.is_none() || self.width == Sizing::Fit {
                style = style.w(metrics.height);
            }
            style = style.p(0);
        } else if has_icon || self.icon_end.is_some() || self.menu_chevron {
            style = style.gap(t.spacing * 0.75);
        }
        let node = ui.open(style, Content::Box);
        ui.interactive(id, node);
        if focus_only {
            ui.widget(id, node, true);
            ui.ctx.focusables.push((id, node));
        }
        if self.loading {
            ui.spinner_leaf(icon_size, text);
        } else if let Some(icon) = icon.filter(|_| !icon_only || !self.menu_chevron) {
            ui.icon_slot(&icon, icon_size, text);
        }
        if !icon_only {
            ui.text_node(super::TextSpec {
                text: self.text.clone(),
                font: crate::Font::new(self.font, metrics.text_size).weight(self.weight),
                color: text,
                wrap: false,
                line_clamp: None,
                shrink: false,
                line_height: None,
                align: crate::Align::Start,
                width: Sizing::Fit,
            });
            if let Some(icon) = self.icon_end {
                ui.icon_slot(&icon, icon_size, text);
            }
        }
        if self.menu_chevron && !(self.loading && icon_only) {
            let turn = ui.menu_turn(&response);
            ui.nested(id, |ui| {
                ui.canvas(icon_size, icon_size).decorative().paint(|p| {
                    p.menu_arrow(crate::Rect::new(0., 0., icon_size, icon_size), text, turn);
                });
            });
        }
        ui.ctx.tree.close();
        let access = ui.describe(id, node, accesskit::Role::Button);
        (access.label, access.disabled) = (self.text, disabled);
        access.focus_only = focus_only;
        access.shortcut = self.action.and_then(|(_, key)| key);
        response
    }
}
