//! Widget responses, the [`Widget`] trait and [`Element`], which places widgets.

use std::fmt::Display;
use std::ops::Range;

use cpui_render::Rect;

use super::{Kind, Ui};
use crate::id::Id;
use crate::input::Shortcut;
use crate::style::Align;

/// A widget's interaction result.
///
/// # Examples
///
/// ```
/// # use cpui::CursorIcon;
/// # cpui::doctest::show(move |ui| {
/// let save = ui.button("Save").response();
/// if save.hovered() {
///     ui.set_cursor(CursorIcon::Pointer);
/// }
/// if save.clicked() {
///     // Save.
/// }
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Response {
    pub(crate) id: Id,
    pub(crate) last_rect: Rect,
    pub(crate) hovered: bool,
    pub(crate) pressed: bool,
    pub(crate) clicked: bool,
    pub(crate) double_clicked: bool,
    pub(crate) secondary_clicked: bool,
    pub(crate) focused: bool,
    /// Strength of the focus ring, 0 to 1: it fades in while focus is visible.
    pub(crate) ring: f32,
    pub(crate) changed: bool,
    pub(crate) submitted: bool,
}

impl Response {
    /// The widget's id.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let a = ui.button("A").response();
    /// let b = ui.button("B").response();
    /// assert_ne!(a.id(), b.id());
    /// # });
    /// ```
    pub fn id(&self) -> Id {
        self.id
    }

    /// The widget's rectangle from last frame's layout, empty in the first frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Place;
    /// # cpui::doctest::show(move |ui| {
    /// let help = ui.button("Help").response();
    /// ui.overlay(Place::Below(help.rect())).children(|ui| {
    ///     ui.text("Shown below the button");
    /// });
    /// # });
    /// ```
    pub fn rect(&self) -> Rect {
        self.last_rect
    }

    /// The widget has keyboard focus.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut name = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// let input = ui.text_input(&mut name).response();
    /// if input.focused() {
    ///     ui.text("Press Enter to save").muted();
    /// }
    /// # });
    /// ```
    pub fn focused(&self) -> bool {
        self.focused
    }

    /// How strongly a [focusable canvas](crate::Canvas::focusable) shows its focus ring, from 0
    /// to 1: above 0 only while it has focus from the keyboard, fading in. Built-in widgets draw
    /// their own ring and report 0. For a ring inside the drawing, or with
    /// [`Style::focus_ring`](crate::Style::focus_ring) on a box around it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let dial = ui.canvas(40, 40).focusable().paint(|_| {});
    /// assert!((0.0..=1.0).contains(&dial.focus_ring()));
    /// # });
    /// ```
    pub fn focus_ring(&self) -> f32 {
        self.ring
    }

    /// The pointer is over the widget.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::CursorIcon;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Open").hovered() {
    ///     ui.set_cursor(CursorIcon::Pointer);
    /// }
    /// # });
    /// ```
    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// The primary button is held after a press on the widget.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let held = ui.button("Hold").response().pressed();
    /// ui.text(if held { "Held" } else { "Released" });
    /// # });
    /// ```
    pub fn pressed(&self) -> bool {
        self.pressed
    }

    /// A click completed this frame.
    ///
    /// Space or Enter on a focused button or menu item also counts.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut count = 0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Add").response().clicked() {
    ///     count += 1;
    /// }
    /// # });
    /// ```
    pub fn clicked(&self) -> bool {
        self.clicked
    }

    /// This frame's click is a double click.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("report.txt").ghost().response().double_clicked() {
    ///     // Open the file.
    /// }
    /// # });
    /// ```
    pub fn double_clicked(&self) -> bool {
        self.double_clicked
    }

    /// The secondary (right) button was pressed on the widget this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("photo.png").ghost().response().secondary_clicked() {
    ///     // Select the item before its context menu opens.
    /// }
    /// # });
    /// ```
    pub fn secondary_clicked(&self) -> bool {
        self.secondary_clicked
    }

    /// The widget's value changed this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.text_input(&mut query).response().changed() {
    ///     // Search again.
    /// }
    /// # });
    /// ```
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Enter was pressed in a single-line text input.
    ///
    /// A tree item also reports it on a double click or Enter.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut message = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.text_input(&mut message).response().submitted() {
    ///     message.clear();
    /// }
    /// # });
    /// ```
    pub fn submitted(&self) -> bool {
        self.submitted
    }

    /// Marks the value as changed. For custom widgets.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut on = false;
    /// # cpui::doctest::show(move |ui| {
    /// let mut response = ui.canvas(20, 20).paint(|_| {});
    /// if response.clicked() {
    ///     on = !on;
    ///     response.mark_changed();
    /// }
    /// # });
    /// ```
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }
}

/// A widget that [`Ui::add`] can place.
///
/// # Examples
///
/// ```
/// use cpui::{Response, Ui, Widget};
///
/// struct Tag(&'static str);
///
/// impl Widget for Tag {
///     fn show(self, ui: &mut Ui<'_>) -> Response {
///         ui.button(self.0).outline().small().response()
///     }
/// }
///
/// # cpui::doctest::show(|ui| {
/// ui.add(Tag("Draft")).tooltip("Not published yet");
/// # });
/// ```
pub trait Widget {
    /// Declares the widget and returns its response.
    fn show(self, ui: &mut Ui<'_>) -> Response;
}

/// A widget being declared, returned by the widget methods of [`Ui`].
///
/// Chain settings; reading a result such as [`clicked`](Element::clicked), or ending the statement,
/// places it.
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # let mut name = String::new();
/// # cpui::doctest::show(move |ui| {
/// ui.text("Placed when the statement ends").muted();
/// if ui.button("Save").primary().disabled(name.is_empty()).clicked() {
///     // Save.
/// }
/// ui.button("Refresh").icon(IconName::Refresh).icon_only().tooltip("Refresh");
/// # });
/// ```
pub struct Element<'u, 'a, W: Widget> {
    pub(crate) ui: &'u mut Ui<'a>,
    widget: Option<W>,
    disabled: bool,
    /// A range of `strings`.
    pub(super) tooltip: Option<Range<u32>>,
    /// The shortcut shown after the tooltip.
    pub(super) tooltip_key: Option<Shortcut>,
    /// The accessible name, a range of `strings`.
    label: Option<Range<u32>>,
    /// What assistive technology is told the widget is and holds, where set.
    role: Option<accesskit::Role>,
    value: Option<Range<u32>>,
    range: Option<(f64, f64, f64, Option<f64>)>,
    /// Declared under its own id, so ids and `Ui::local` keys inside differ between instances.
    scoped: bool,
    /// Cross-axis alignment, and horizontal alignment in a stack.
    align_self: Option<Align>,
    justify_self: Option<Align>,
    /// Layout priority, grid column span and offset.
    layout_priority: Option<f32>,
    col_span: Option<u32>,
    offset: Option<(f32, f32)>,
}

impl<'u, 'a, W: Widget> Element<'u, 'a, W> {
    pub(crate) fn new(ui: &'u mut Ui<'a>, widget: W) -> Element<'u, 'a, W> {
        Element {
            ui,
            widget: Some(widget),
            disabled: false,
            tooltip: None,
            tooltip_key: None,
            label: None,
            role: None,
            value: None,
            range: None,
            scoped: false,
            align_self: None,
            justify_self: None,
            layout_priority: None,
            col_span: None,
            offset: None,
        }
    }

    pub(crate) fn scoped(ui: &'u mut Ui<'a>, widget: W) -> Element<'u, 'a, W> {
        let mut element = Element::new(ui, widget);
        element.scoped = true;
        element
    }

    pub(crate) fn spec(&mut self) -> &mut W {
        self.widget.as_mut().expect("an element is placed once")
    }

    /// Changes the widget being declared. This is how a widget defined outside CPUI gets settings
    /// that chain like the built-in ones, through a trait on its element.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Element, Response, Ui, Widget};
    ///
    /// struct Stars {
    ///     count: u32,
    /// }
    ///
    /// impl Widget for Stars {
    ///     fn show(self, ui: &mut Ui<'_>) -> Response {
    ///         ui.text("★".repeat(self.count as usize)).response()
    ///     }
    /// }
    ///
    /// trait StarsExt {
    ///     fn count(self, count: u32) -> Self;
    /// }
    ///
    /// impl StarsExt for Element<'_, '_, Stars> {
    ///     fn count(self, count: u32) -> Self {
    ///         self.with(|stars| stars.count = count)
    ///     }
    /// }
    ///
    /// # cpui::doctest::show(|ui| {
    /// ui.add(Stars { count: 3 }).count(5);
    /// # });
    /// ```
    pub fn with(mut self, f: impl FnOnce(&mut W)) -> Self {
        f(self.spec());
        self
    }

    /// Disables the widget when `disabled` is true.
    ///
    /// It is dimmed, ignores pointer and keyboard, and Tab skips it.
    ///
    /// # Examples
    ///
    /// ```
    /// # let name = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Submit").primary().disabled(name.is_empty());
    /// # });
    /// ```
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled |= disabled;
        self
    }

    /// Shows `text` in a tooltip when the pointer rests on the widget.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Undo").icon(IconName::Undo).tooltip("Revert the last rename");
    /// # });
    /// ```
    pub fn tooltip(mut self, text: impl Display) -> Self {
        self.tooltip = Some(self.ui.push_text(text));
        self.tooltip_key = None;
        self
    }

    /// Names the widget for assistive technology without drawing anything.
    ///
    /// For a control whose label is separate. A control in [`Ui::field`] is already named.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut volume = 40.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(8).children(|ui| {
    ///     ui.text("Volume");
    ///     ui.slider(&mut volume, 0.0..=100.0).aria_label("Volume");
    /// });
    /// # });
    /// ```
    pub fn aria_label(mut self, text: impl Display) -> Self {
        self.label = Some(self.ui.push_text(text));
        self
    }

    /// What assistive technology is told the widget is, for a widget drawn on a
    /// [canvas](Ui::canvas) or built from others. A canvas given a role, a name or a value is
    /// described as an image unless given another role.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::accesskit::Role;
    /// # cpui::doctest::show(move |ui| {
    /// # struct Gauge;
    /// # impl cpui::Widget for Gauge {
    /// #     fn show(self, ui: &mut cpui::Ui<'_>) -> cpui::Response { ui.canvas(80, 16).paint(|_| {}) }
    /// # }
    /// ui.add(Gauge).aria_role(Role::Meter).aria_label("Disk").aria_range(0.4, 0.0, 1.0);
    /// # });
    /// ```
    pub fn aria_role(mut self, role: accesskit::Role) -> Self {
        self.role = Some(role);
        self
    }

    /// The value assistive technology reads, as text: "3 of 5 stars", "Monday 4 March".
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::accesskit::Role;
    /// # let stars = 3;
    /// # cpui::doctest::show(move |ui| {
    /// # struct Rating;
    /// # impl cpui::Widget for Rating {
    /// #     fn show(self, ui: &mut cpui::Ui<'_>) -> cpui::Response { ui.canvas(100, 20).paint(|_| {}) }
    /// # }
    /// ui.add(Rating).aria_role(Role::Slider).aria_value(format_args!("{stars} of 5 stars"));
    /// # });
    /// ```
    pub fn aria_value(mut self, text: impl Display) -> Self {
        self.value = Some(self.ui.push_text(text));
        self
    }

    /// A numeric value between `min` and `max`, for sliders, meters and progress. Assistive
    /// technology steps it with the arrow keys, so handle those while focused.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::accesskit::Role;
    /// # cpui::doctest::show(move |ui| {
    /// # struct Rating;
    /// # impl cpui::Widget for Rating {
    /// #     fn show(self, ui: &mut cpui::Ui<'_>) -> cpui::Response { ui.canvas(100, 20).paint(|_| {}) }
    /// # }
    /// ui.add(Rating).aria_role(Role::Slider).aria_label("Quality").aria_range(3.0, 0.0, 5.0);
    /// # });
    /// ```
    pub fn aria_range(mut self, value: f64, min: f64, max: f64) -> Self {
        self.range = Some((value, min, max, None));
        self
    }

    /// Aligns to the cross-axis start (top in a [stack](Ui::stack)), overriding the container.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().h(80).gap(8).children(|ui| {
    ///     ui.text("Centered like the others");
    ///     ui.button("Top").self_start();
    /// });
    /// # });
    /// ```
    pub fn self_start(mut self) -> Self {
        self.align_self = Some(Align::Start);
        self
    }

    /// Centers this widget on the cross axis (vertically in a stack).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).children(|ui| {
    ///     ui.text("Left like the others");
    ///     ui.button("Centered").self_center();
    /// });
    /// # });
    /// ```
    pub fn self_center(mut self) -> Self {
        self.align_self = Some(Align::Center);
        self
    }

    /// Aligns this widget to the end of the cross axis (the bottom in a stack).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).gap(8).children(|ui| {
    ///     ui.text("A form");
    ///     ui.button("Save").primary().self_end();
    /// });
    /// # });
    /// ```
    pub fn self_end(mut self) -> Self {
        self.align_self = Some(Align::End);
        self
    }

    /// Stretches this widget on the cross axis if it has no fixed size there.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).gap(8).children(|ui| {
    ///     ui.button("As wide as its text");
    ///     ui.button("As wide as the column").self_stretch();
    /// });
    /// # });
    /// ```
    pub fn self_stretch(mut self) -> Self {
        self.align_self = Some(Align::Stretch);
        self
    }

    /// Sets the priority for keeping width when a row is too narrow.
    ///
    /// Text that can wrap or shorten narrows lowest first; the default is 0.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w(200).gap(8).children(|ui| {
    ///     // The path is shortened before the name is.
    ///     ui.text("report-final.pdf").truncate().layout_priority(1.0);
    ///     ui.text("/Users/ada/Documents/work").truncate().muted();
    /// });
    /// # });
    /// ```
    pub fn layout_priority(mut self, priority: f32) -> Self {
        self.layout_priority = Some(priority);
        self
    }

    /// Spans `columns` columns of the [grid](Ui::grid_cols).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut note = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.grid_cols(2).gap(8).children(|ui| {
    ///     ui.button("Cancel");
    ///     ui.button("Save").primary();
    ///     ui.text_input(&mut note).col_span(2);
    /// });
    /// # });
    /// ```
    pub fn col_span(mut self, columns: u32) -> Self {
        self.col_span = Some(columns.max(1));
        self
    }

    /// Draws this widget `x` right and `y` down of its layout position, moving nothing else.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.stack().children(|ui| {
    ///     ui.row().size(40, 40).rounded(20).bg_muted().children(|_| {});
    ///     // Half outside the corner.
    ///     ui.badge(3).justify_self_end().offset(6, -6);
    /// });
    /// # });
    /// ```
    pub fn offset(mut self, x: impl crate::style::Length, y: impl crate::style::Length) -> Self {
        self.offset = Some((x.px(), y.px()));
        self
    }

    /// In a [stack](Ui::stack), aligns to the left.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.stack().size(200, 80).center().children(|ui| {
    ///     ui.text("Centered");
    ///     ui.badge("Left").justify_self_start();
    /// });
    /// # });
    /// ```
    pub fn justify_self_start(mut self) -> Self {
        self.justify_self = Some(Align::Start);
        self
    }

    /// In a [stack](Ui::stack), centers horizontally.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.stack().size(200, 80).children(|ui| {
    ///     ui.badge("Top center").justify_self_center();
    /// });
    /// # });
    /// ```
    pub fn justify_self_center(mut self) -> Self {
        self.justify_self = Some(Align::Center);
        self
    }

    /// In a [stack](Ui::stack), aligns to the right.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.stack().children(|ui| {
    ///     ui.row().size(40, 40).rounded(20).bg_muted().children(|_| {});
    ///     ui.badge(3).justify_self_end();
    /// });
    /// # });
    /// ```
    pub fn justify_self_end(mut self) -> Self {
        self.justify_self = Some(Align::End);
        self
    }

    /// Applies `f` when `condition` is true.
    ///
    /// # Examples
    ///
    /// ```
    /// # let blocked = 2;
    /// # cpui::doctest::show(move |ui| {
    /// let danger = ui.theme().danger;
    /// ui.text(format_args!("{blocked} problems")).when(blocked > 0, |t| t.text_color(danger));
    /// # });
    /// ```
    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }

    /// Applies `f` to the value when there is one.
    ///
    /// # Examples
    ///
    /// ```
    /// # let width: Option<f32> = Some(120.0);
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("OK").when_some(width, |b, w| b.w(w));
    /// # });
    /// ```
    pub fn when_some<T>(self, value: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match value {
            Some(v) => f(self, v),
            None => self,
        }
    }

    /// Places the widget and returns its full interaction result.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let more = ui.button("More").response();
    /// ui.popover(&more).children(|ui| {
    ///     ui.text("Shown after clicking More");
    /// });
    /// # });
    /// ```
    pub fn response(mut self) -> Response {
        self.place()
    }

    /// Places the widget and returns whether it was clicked this frame.
    ///
    /// Space or Enter on buttons and menu items also counts.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut count = 0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Add one").clicked() {
    ///     count += 1;
    /// }
    /// # });
    /// ```
    pub fn clicked(self) -> bool {
        self.response().clicked
    }

    /// Places the widget and returns whether it was double-clicked this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("notes.txt").ghost().double_clicked() {
    ///     // Open the file.
    /// }
    /// # });
    /// ```
    pub fn double_clicked(self) -> bool {
        self.response().double_clicked
    }

    /// Places the widget and returns whether it got a secondary (right) button press this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("photo.png").ghost().secondary_clicked() {
    ///     // Select it.
    /// }
    /// # });
    /// ```
    pub fn secondary_clicked(self) -> bool {
        self.response().secondary_clicked
    }

    /// Places the widget and returns whether the pointer is over it.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::CursorIcon;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Open").hovered() {
    ///     ui.set_cursor(CursorIcon::Pointer);
    /// }
    /// # });
    /// ```
    pub fn hovered(self) -> bool {
        self.response().hovered
    }

    /// Places the widget and returns whether its value changed this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut dark = false;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.switch(&mut dark, "Dark mode").changed() {
    ///     // Apply the setting.
    /// }
    /// # });
    /// ```
    pub fn changed(self) -> bool {
        self.response().changed
    }

    /// Places the widget and returns [`Response::submitted`].
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.text_input(&mut query).placeholder("Search").submitted() {
    ///     // Search.
    /// }
    /// # });
    /// ```
    pub fn submitted(self) -> bool {
        self.response().submitted
    }

    fn place(&mut self) -> Response {
        let widget = self.widget.take().expect("an element is placed once");
        let outer = (self.ui.disabled, self.ui.tooltip_pending);
        self.ui.disabled |= self.disabled;
        // A widget's inner elements may carry its tooltip, as an icon-only button in a custom
        // widget does.
        self.ui.tooltip_pending |= self.tooltip.is_some();
        let described = self.ui.ctx.access.len();
        let first = self.ui.ctx.tree.nodes.len();
        let response = if self.scoped {
            let id = self.ui.next_id(Kind::Widget);
            self.ui.nested(id, |ui| widget.show(ui))
        } else {
            widget.show(self.ui)
        };
        (self.ui.disabled, self.ui.tooltip_pending) = outer;
        // The first node is the widget's box in the container, so layout settings go there.
        if let Some(node) = self.ui.ctx.tree.nodes.get_mut(first) {
            if self.align_self.is_some() {
                node.style.align_self = self.align_self;
            }
            if self.justify_self.is_some() {
                node.style.justify_self = self.justify_self;
            }
            if let Some(priority) = self.layout_priority {
                node.style.layout_priority = priority;
            }
            if let Some(columns) = self.col_span {
                node.style.col_span = columns;
            }
            if let Some(offset) = self.offset {
                node.style.offset = offset;
            }
        }
        self.describe(response.id, described, first);
        if let Some(text) = self.tooltip.take() {
            self.ui.tooltip_range(&response, text, self.tooltip_key);
        }
        response
    }
}

impl<W: Widget> Element<'_, '_, W> {
    /// Applies the accessibility settings to the widget's description, from index `described`
    /// of this frame's. A widget without one, such as a canvas, gets one for its first node.
    fn describe(&mut self, id: Id, described: usize, first: usize) {
        let asked = self.label.is_some()
            || self.role.is_some()
            || self.value.is_some()
            || self.range.is_some();
        if !asked {
            return;
        }
        let ctx = &mut *self.ui.ctx;
        let found = ctx.access[described..].iter().rposition(|a| a.id == id);
        let at = match found {
            Some(at) => described + at,
            None if first < ctx.tree.nodes.len() => {
                let role = self.role.unwrap_or(accesskit::Role::Image);
                ctx.access.push(crate::access::Access::new(id, first as u32, role));
                ctx.access.len() - 1
            }
            None => return,
        };
        let access = &mut ctx.access[at];
        if let Some(role) = self.role {
            access.role = role;
        }
        if let Some(label) = self.label.take() {
            access.label = label;
        }
        if let Some(value) = self.value.take() {
            access.value = value;
        }
        if let Some(range) = self.range {
            access.numeric = Some(range);
        }
    }
}

impl<W: Widget> Drop for Element<'_, '_, W> {
    fn drop(&mut self) {
        if self.widget.is_some() && !std::thread::panicking() {
            self.place();
        }
    }
}
