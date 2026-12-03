//! Containers and their style methods.

use cpui_render::Color;

use super::{Kind, Response, Ui};
use crate::element::Content;
use crate::layout::Place;
use crate::style::{Edges, Length, Look, Sizing, Style};

#[derive(Debug, Clone, Copy)]
enum Mode {
    Plain,
    Scroll { focus_offscreen: bool },
    Overlay(Place),
}

/// A container being declared: chain style methods, then call [`children`](Container::children).
///
/// Dropped without `children`, it is placed empty.
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.row().w_fill().px(16).py(8).gap(8).children(|ui| {
///     ui.heading("Files");
///     ui.spacer();
///     ui.button("New").primary();
/// });
/// # });
/// ```
pub struct Container<'u, 'a> {
    ui: &'u mut Ui<'a>,
    style: Style,
    mode: Mode,
    disabled: bool,
    text_color: Option<Color>,
    text_size: Option<f32>,
    /// Looks for hover, press and focus within.
    hover: Look,
    active: Look,
    focus: Look,
    placed: bool,
}

/// Generates methods forwarding to [`Style`].
macro_rules! styled {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => $example:literal;)*) => {
        $(
            #[doc = concat!("Same as [`Style::", stringify!($name), "`].")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("# cpui::doctest::show(move |ui| {\nui.row()", $example, ".children(|ui| {\n    ui.text(\"Content\");\n});\n# });")]
            /// ```
            pub fn $name(mut self, $($arg: $ty),*) -> Self {
                self.style = self.style.$name($($arg),*);
                self
            }
        )*
    };
}

impl<'u, 'a> Container<'u, 'a> {
    fn new(ui: &'u mut Ui<'a>, style: Style, mode: Mode) -> Container<'u, 'a> {
        Container {
            ui,
            style,
            mode,
            disabled: false,
            text_color: None,
            text_size: None,
            hover: Look::default(),
            active: Look::default(),
            focus: Look::default(),
            placed: false,
        }
    }

    styled! {
        w(width: impl Into<Sizing>) => ".w(240)";
        h(height: impl Into<Sizing>) => ".h(48)";
        size(width: impl Into<Sizing>, height: impl Into<Sizing>) => ".size(240, 48)";
        w_fill() => ".w_fill()";
        h_fill() => ".h_fill()";
        fill() => ".fill()";
        min_w(size: impl Length) => ".min_w(200)";
        max_w(size: impl Length) => ".max_w(320)";
        min_h(size: impl Length) => ".min_h(48)";
        max_h(size: impl Length) => ".max_h(240)";
        p(padding: impl Length) => ".p(16)";
        px(padding: impl Length) => ".px(16)";
        py(padding: impl Length) => ".py(8)";
        pt(padding: impl Length) => ".pt(8)";
        pr(padding: impl Length) => ".pr(8)";
        pb(padding: impl Length) => ".pb(8)";
        pl(padding: impl Length) => ".pl(8)";
        padding(padding: Edges) => ".padding(cpui::Edges::xy(16, 8))";
        gap(gap: impl Length) => ".gap(8)";
        justify_start() => ".justify_start()";
        justify_center() => ".w_fill().justify_center()";
        justify_end() => ".w_fill().justify_end()";
        justify_between() => ".w_fill().justify_between()";
        justify_around() => ".w_fill().justify_around()";
        justify_evenly() => ".w_fill().justify_evenly()";
        items_baseline() => ".items_baseline()";
        self_start() => ".self_start()";
        self_center() => ".self_center()";
        self_end() => ".self_end()";
        self_stretch() => ".self_stretch()";
        justify_self_start() => ".justify_self_start()";
        justify_self_center() => ".justify_self_center()";
        justify_self_end() => ".justify_self_end()";
        aspect_ratio(ratio: f32) => ".w(160).aspect_ratio(16.0 / 9.0)";
        gap_x(gap: impl Length) => ".flex_wrap().gap_x(6)";
        gap_y(gap: impl Length) => ".flex_wrap().gap_y(12)";
        layout_priority(priority: f32) => ".layout_priority(1.0)";
        col_span(columns: u32) => ".col_span(2)";
        offset(x: impl Length, y: impl Length) => ".offset(4, -4)";
        items_start() => ".items_start()";
        items_center() => ".items_center()";
        items_end() => ".items_end()";
        items_stretch() => ".items_stretch()";
        center() => ".size(200, 80).center()";
        flex_row() => ".flex_row()";
        flex_col() => ".flex_col()";
        flex_wrap() => ".flex_wrap().gap(4)";
        bg(color: Color) => ".bg(cpui::Color::hex(0xf4f4f5))";
        rounded(radius: impl Length) => ".rounded(6)";
        border(width: impl Length, color: Color) => ".border(1, cpui::Color::hex(0xe4e4e7))";
        overflow_hidden() => ".w(80).overflow_hidden()";
        shadow(blur: impl Length, offset: impl Length, color: Color) => ".shadow(12, 2, cpui::Color::hex(0x000000).alpha(0.1))";
        ring(width: impl Length, color: Color) => ".ring(3, cpui::Color::hex(0x2563eb).alpha(0.3))";
        opacity(opacity: f32) => ".opacity(0.5)";
    }

    /// Replaces the whole style. Later methods adjust it.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Style, Theme};
    /// fn panel(t: &Theme) -> Style {
    ///     Style::column().w(280).p(16).gap(12).bg(t.muted)
    /// }
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// ui.column().style(panel(&t)).h_fill().children(|ui| {
    ///     ui.heading("Rules");
    /// });
    /// # });
    /// ```
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// The theme's [`radius_sm`](crate::Theme::radius_sm).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().px(6).bg_muted().rounded_sm().children(|ui| {
    ///     ui.text("Tag").text_sm();
    /// });
    /// # });
    /// ```
    pub fn rounded_sm(self) -> Self {
        let r = self.ui.ctx.theme.radius_sm;
        self.rounded(r)
    }

    /// The theme's control [`radius`](crate::Theme::radius).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().p(8).bordered().rounded_md().children(|ui| {
    ///     ui.text("Framed");
    /// });
    /// # });
    /// ```
    pub fn rounded_md(self) -> Self {
        let r = self.ui.ctx.theme.radius;
        self.rounded(r)
    }

    /// The theme's [`radius_lg`](crate::Theme::radius_lg).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().p(16).bg_muted().rounded_lg().children(|ui| {
    ///     ui.text("A panel");
    /// });
    /// # });
    /// ```
    pub fn rounded_lg(self) -> Self {
        let r = self.ui.ctx.theme.radius_lg;
        self.rounded(r)
    }

    /// Fully rounded ends.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().px(10).py(2).bg_muted().rounded_full().children(|ui| {
    ///     ui.text("12").text_sm();
    /// });
    /// # });
    /// ```
    pub fn rounded_full(self) -> Self {
        self.rounded(9999)
    }

    /// A 1 logical pixel border in the theme's [`border`](crate::Theme::border) color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().p(8).bordered().rounded_md().children(|ui| {
    ///     ui.text("Outlined");
    /// });
    /// # });
    /// ```
    pub fn bordered(self) -> Self {
        let c = self.ui.ctx.theme.border;
        self.border(1, c)
    }

    /// Fills with the theme's [`muted`](crate::Theme::muted) color, for quiet areas.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().p(8).bg_muted().rounded_md().children(|ui| {
    ///     ui.text("Note").muted();
    /// });
    /// # });
    /// ```
    pub fn bg_muted(self) -> Self {
        let c = self.ui.ctx.theme.muted;
        self.bg(c)
    }

    /// Fills with the theme's [`surface`](crate::Theme::surface) color, as cards and popups do.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().p(12).bg_surface().bordered().rounded_lg().children(|ui| {
    ///     ui.text("Panel");
    /// });
    /// # });
    /// ```
    pub fn bg_surface(self) -> Self {
        let c = self.ui.ctx.theme.surface;
        self.bg(c)
    }

    /// A small theme-colored shadow.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().p(8).bg_surface().rounded_md().shadow_sm().children(|ui| {
    ///     ui.text("Slightly raised");
    /// });
    /// # });
    /// ```
    pub fn shadow_sm(self) -> Self {
        let c = self.ui.ctx.theme.shadow;
        self.shadow(4, 1, c)
    }

    /// A medium theme-colored shadow, as on cards.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().p(16).bg_surface().rounded_lg().shadow_md().children(|ui| {
    ///     ui.text("Raised");
    /// });
    /// # });
    /// ```
    pub fn shadow_md(self) -> Self {
        let c = self.ui.ctx.theme.shadow;
        self.shadow(12, 2, c)
    }

    /// A large theme-colored shadow, as on popovers and dialogs.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().p(16).bg_surface().rounded_lg().shadow_lg().children(|ui| {
    ///     ui.text("Floating");
    /// });
    /// # });
    /// ```
    pub fn shadow_lg(self) -> Self {
        let c = self.ui.ctx.theme.shadow;
        self.shadow(16, 4, c)
    }

    /// The color of text and icons inside, unless they set their own.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let danger = ui.theme().danger;
    /// ui.row().gap(6).text_color(danger).children(|ui| {
    ///     ui.icon(cpui::IconName::Warning);
    ///     ui.text("Two files conflict");
    /// });
    /// # });
    /// ```
    pub fn text_color(mut self, color: Color) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Gives text and icons inside the [`muted_foreground`](crate::Theme::muted_foreground) color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(16).text_sm().muted().children(|ui| {
    ///     ui.text("Scanned in 1.2 s");
    ///     ui.text("3 items unreadable");
    /// });
    /// # });
    /// ```
    pub fn muted(self) -> Self {
        let c = self.ui.ctx.theme.muted_foreground;
        self.text_color(c)
    }

    /// Gives text inside the theme's small font size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().text_sm().children(|ui| {
    ///     ui.text("A note in the small size");
    /// });
    /// # });
    /// ```
    pub fn text_sm(self) -> Self {
        let size = self.ui.ctx.theme.font_size_sm;
        self.text_size(size)
    }

    /// The font size of text inside, in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().text_size(16).children(|ui| {
    ///     ui.text("Slightly larger text");
    /// });
    /// # });
    /// ```
    pub fn text_size(mut self, size: impl Length) -> Self {
        self.text_size = Some(size.px());
        self
    }

    /// Disables every widget inside when true: dimmed, no pointer or keyboard, skipped by Tab.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut locked = true;
    /// # let mut name = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.checkbox(&mut locked, "Locked");
    /// ui.column().gap(8).disabled(locked).children(|ui| {
    ///     ui.text_input(&mut name).placeholder("Name");
    ///     ui.button("Save");
    /// });
    /// # });
    /// ```
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled |= disabled;
        self
    }

    /// Applies `f` when `condition` is true.
    ///
    /// # Examples
    ///
    /// ```
    /// # let selected = true;
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().p(8).when(selected, |c| c.bg_muted()).children(|ui| {
    ///     ui.text("Inbox");
    /// });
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
    /// # let width: Option<f32> = Some(200.0);
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().when_some(width, |c, w| c.w(w)).children(|ui| {
    ///     ui.text("Sized when a width is given");
    /// });
    /// # });
    /// ```
    pub fn when_some<T>(self, value: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match value {
            Some(v) => f(self, v),
            None => self,
        }
    }

    /// The look while the pointer is over the container or a widget inside. `f` may change the
    /// background, border, radius, shadow, ring or opacity, eased over the theme's motion duration.
    /// Call it after the other style methods. Scroll areas and overlays ignore it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// ui.row().w_fill().p(8).rounded_md().hover(|s| s.bg(t.muted)).children(|ui| {
    ///     ui.text("Highlighted on hover");
    /// });
    /// # });
    /// ```
    pub fn hover(mut self, f: impl FnOnce(Style) -> Style) -> Self {
        self.hover = Look::diff(&self.style, &f(self.style));
        self
    }

    /// The look while the primary button is held on the container or a widget inside, on top of
    /// [`hover`](Container::hover).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// let card = ui.column().p(12).bordered().rounded_lg();
    /// card.hover(|s| s.border(1, t.border_strong)).active(|s| s.bg(t.muted)).children(|ui| {
    ///     ui.text("Pressed look");
    /// });
    /// # });
    /// ```
    pub fn active(mut self, f: impl FnOnce(Style) -> Style) -> Self {
        self.active = Look::diff(&self.style, &f(self.style));
        self
    }

    /// The look while a control inside has the keyboard focus.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// let group = ui.row().w_fill().gap(6).pl(8).bordered().rounded_md();
    /// group.focus_within(|s| s.ring(3, t.ring)).children(|ui| {
    ///     ui.icon(IconName::Search).text_color(t.muted_foreground);
    ///     ui.text_input(&mut query).placeholder("Search");
    /// });
    /// # });
    /// ```
    pub fn focus_within(mut self, f: impl FnOnce(Style) -> Style) -> Self {
        self.focus = Look::diff(&self.style, &f(self.style));
        self
    }

    /// Places the container with the children declared by `f`, and returns the result of `f`.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut count = 0;
    /// # cpui::doctest::show(move |ui| {
    /// let clicked = ui.row().gap(8).children(|ui| {
    ///     ui.text(format_args!("{count}"));
    ///     ui.button("Add").clicked()
    /// });
    /// if clicked {
    ///     count += 1;
    /// }
    /// # });
    /// ```
    pub fn children<R>(mut self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        self.place(f, false).0
    }

    /// Like [`children`](Container::children), also returning the container's interaction result.
    /// It is hovered and pressed while the pointer is over it or a widget inside. A click on a
    /// widget inside belongs to that widget.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::CursorIcon;
    /// # let mut opened = false;
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// let card = ui.card().hover(|s| s.border(1, t.border_strong));
    /// let (_, card) = card.children_with_response(|ui| {
    ///     ui.heading("Report");
    ///     ui.text("Updated today").muted();
    /// });
    /// if card.hovered() {
    ///     ui.set_cursor(CursorIcon::Pointer);
    /// }
    /// if card.clicked() {
    ///     opened = true;
    /// }
    /// # });
    /// ```
    pub fn children_with_response<R>(mut self, f: impl FnOnce(&mut Ui<'a>) -> R) -> (R, Response) {
        self.place(f, true)
    }

    /// Reads the scroll area's current offset before declaring its content. This includes
    /// scrolling from the current input and can be used to mount a window of a larger document.
    /// Returns `None` before the scroll area has been laid out.
    pub fn scroll_offset(&mut self) -> Option<f32> {
        assert!(matches!(self.mode, Mode::Scroll { .. }));
        let id = self.ui.peek_id(Kind::Scroll);
        self.ui.ctx.scroll.get(&id)?;
        Some(self.ui.scroll_state(id).offset)
    }

    /// Sets the scroll area's offset along its scroll axis. Layout clamps it to the content.
    pub fn scroll_to_offset(self, offset: f32) -> Self {
        assert!(matches!(self.mode, Mode::Scroll { .. }));
        let id = self.ui.peek_id(Kind::Scroll);
        self.ui.ctx.scroll.entry(id).or_default().offset = offset.max(0.0);
        self
    }

    /// Includes fully mounted controls beyond this scroll area's visible bounds in Tab order.
    /// Focusing a control scrolls it into view. Extra clipping inside the area is respected.
    pub fn focus_offscreen(mut self) -> Self {
        assert!(matches!(self.mode, Mode::Scroll { .. }));
        self.mode = Mode::Scroll {
            focus_offscreen: true,
        };
        self
    }

    /// The container takes the pointer if `respond` or it has an interaction look.
    fn place<R>(&mut self, f: impl FnOnce(&mut Ui<'a>) -> R, respond: bool) -> (R, Response) {
        self.placed = true;
        let ui = &mut *self.ui;
        let outer = (ui.disabled, ui.text_color, ui.text_size);
        ui.disabled |= self.disabled;
        ui.text_color = self.text_color.or(ui.text_color);
        ui.text_size = self.text_size.or(ui.text_size);
        let states = !(self.hover.is_empty() && self.active.is_empty() && self.focus.is_empty());
        let (result, response) = match self.mode {
            Mode::Plain => {
                let id = ui.next_id(Kind::Container);
                let disabled = ui.disabled;
                let mut response = ui.respond(id);
                let node = ui.open(self.style, Content::Box);
                let (widgets, focusables) = (ui.ctx.widgets.len(), ui.ctx.focusables.len());
                if (respond || states) && !disabled {
                    ui.ctx.widgets.push((id, node));
                }
                let result = ui.nested(id, f);
                ui.ctx.tree.close();
                if respond || states {
                    let live = !disabled;
                    response.hovered = live && ui.within(id, widgets, ui.ctx.hot);
                    response.pressed = live && ui.within(id, widgets, ui.ctx.active);
                }
                if states {
                    let ctx = &mut *ui.ctx;
                    let focused = ctx
                        .focus
                        .is_some_and(|f| ctx.focusables[focusables..].iter().any(|&(w, _)| w == f));
                    let on = |b: bool| if b { 1.0 } else { 0.0 };
                    let hover = ctx.animate(id, 0, on(response.hovered));
                    let active = ctx.animate(id, 1, on(response.pressed));
                    let focus = ctx.animate(id, 2, on(focused));
                    let style = self.hover.blend(self.style, hover);
                    let style = self.active.blend(style, active);
                    let style = self.focus.blend(style, focus);
                    ctx.tree.nodes[node as usize].style = style;
                }
                (result, response)
            }
            Mode::Scroll { focus_offscreen } => {
                let id = ui.peek_id(Kind::Scroll);
                ui.ctx.scroll.entry(id).or_default().focus_offscreen = focus_offscreen;
                let response = ui.respond(id);
                (ui.scroll_area(self.style, f), response)
            }
            Mode::Overlay(place) => {
                let (result, id, _) = ui.float_layer(place, self.style, true, f);
                (result, ui.respond(id))
            }
        };
        (ui.disabled, ui.text_color, ui.text_size) = outer;
        (result, response)
    }
}

impl Drop for Container<'_, '_> {
    fn drop(&mut self) {
        if !self.placed && !std::thread::panicking() {
            self.place(|_| {}, false);
        }
    }
}

impl<'a> Ui<'a> {
    /// A row, its children centered vertically.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(8).children(|ui| {
    ///     ui.text("Name");
    ///     ui.button("Edit");
    /// });
    /// # });
    /// ```
    pub fn row(&mut self) -> Container<'_, 'a> {
        Container::new(self, Style::row(), Mode::Plain)
    }

    /// A column, its children aligned left.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().gap(4).children(|ui| {
    ///     ui.text("First line");
    ///     ui.text("Second line");
    /// });
    /// # });
    /// ```
    pub fn column(&mut self) -> Container<'_, 'a> {
        Container::new(self, Style::column(), Mode::Plain)
    }

    /// A full-width grid of `columns` equal columns, filled row by row. A child spans several with
    /// `.col_span(n)`. [`Ui::grid`] instead picks the column count from the width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.grid_cols(3).gap(8).children(|ui| {
    ///     ui.card().col_span(2).children(|ui| {
    ///         ui.text("Two columns wide");
    ///     });
    ///     ui.card().children(|ui| {
    ///         ui.text("One");
    ///     });
    /// });
    /// # });
    /// ```
    pub fn grid_cols(&mut self, columns: u32) -> Container<'_, 'a> {
        Container::new(self, Style::grid_cols(columns), Mode::Plain)
    }

    /// Children on top of each other, later ones above. The stack is as large as its largest child.
    /// Children are top left unless the stack (`justify_*` horizontal, `items_*` vertical) or
    /// the child (`self_*`, `justify_self_*`) aligns them.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// // A count in the top right corner of an avatar.
    /// ui.stack().children(|ui| {
    ///     ui.row().size(40, 40).rounded(20).bg_muted().children(|_| {});
    ///     ui.badge(3).self_start().justify_self_end();
    /// });
    /// # });
    /// ```
    pub fn stack(&mut self) -> Container<'_, 'a> {
        Container::new(self, Style::stack(), Mode::Plain)
    }

    /// A row that wraps when full. Children keep their own widths.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.flow().gap(4).children(|ui| {
    ///     for tag in ["Design", "Build", "Test", "Release"] {
    ///         ui.button(tag).outline().small();
    ///     }
    /// });
    /// # });
    /// ```
    pub fn flow(&mut self) -> Container<'_, 'a> {
        Container::new(self, Style::row().flex_wrap(), Mode::Plain)
    }

    /// A grid of equal columns at least `column_min` wide, as many as fit.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.grid(160).gap(16).children(|ui| {
    ///     for name in ["Network", "Display", "Sound", "Battery"] {
    ///         ui.card().children(|ui| {
    ///             ui.heading(name);
    ///         });
    ///     }
    /// });
    /// # });
    /// ```
    pub fn grid(&mut self, column_min: impl Length) -> Container<'_, 'a> {
        Container::new(self, Style::grid(column_min), Mode::Plain)
    }

    /// A container with a reusable `style`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Style, Theme};
    /// fn badge(t: &Theme) -> Style {
    ///     Style::row().px(8).py(2).bg(t.muted).rounded(t.radius_sm)
    /// }
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// ui.container(badge(&t)).children(|ui| {
    ///     ui.text("Beta").text_sm();
    /// });
    /// # });
    /// ```
    pub fn container(&mut self, style: Style) -> Container<'_, 'a> {
        Container::new(self, style, Mode::Plain)
    }

    /// A scroll area, vertical, or horizontal after [`flex_row`](Container::flex_row). Overflow is
    /// clipped and gets a draggable scrollbar.
    ///
    /// Its size along the scroll axis does not grow with the content: fill or fix it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.scroll().w_fill().h(200).gap(4).children(|ui| {
    ///     for i in 1..=50 {
    ///         ui.text(format_args!("Line {i}"));
    ///     }
    /// });
    /// # });
    /// ```
    pub fn scroll(&mut self) -> Container<'_, 'a> {
        Container::new(
            self,
            Style::column(),
            Mode::Scroll {
                focus_offscreen: false,
            },
        )
    }

    /// A full-width column with the theme's card padding, gap, surface, border, radius and shadow.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.card().children(|ui| {
    ///     ui.heading("Storage");
    ///     ui.text("12 GB of 64 GB used");
    /// });
    /// # });
    /// ```
    pub fn card(&mut self) -> Container<'_, 'a> {
        let t = self.ctx.theme;
        let style = Style::column()
            .w_fill()
            .p(t.spacing * 2.0)
            .gap(t.spacing * 1.5)
            .bg(t.surface)
            .border(1, t.border)
            .rounded(t.radius_lg)
            .shadow(12, 2, t.shadow);
        Container::new(self, style, Mode::Plain)
    }

    /// A skeleton: a soft block that stands in for content still loading, and pulses while it
    /// waits. It is as wide as its container and one line of text high until sized, with the
    /// corners of a control; size and round it as any container.
    ///
    /// Declare it in place of the content, with about the same size, so that nothing moves when
    /// the content arrives. It redraws continuously, unless the theme has no motion.
    ///
    /// # Examples
    ///
    /// ```
    /// # let loaded: Option<&str> = None;
    /// # cpui::doctest::show(move |ui| {
    /// match loaded {
    ///     Some(name) => drop(ui.text(name)),
    ///     None => drop(ui.skeleton().w(160)),
    /// }
    /// // A round one for a picture.
    /// ui.skeleton().w(40).h(40).rounded_full();
    /// # });
    /// ```
    pub fn skeleton(&mut self) -> Container<'_, 'a> {
        let t = self.ctx.theme;
        // Between full and half strength and back, every two seconds.
        let strength = if t.motion > 0.0 {
            let elapsed = self.elapsed().as_secs_f32();
            self.ctx.repaint = true;
            0.75 + 0.25 * (elapsed * std::f32::consts::PI).cos()
        } else {
            1.0
        };
        let color = t.secondary.alpha(t.secondary.a * strength);
        let line = self.line_height(t.font_size);
        let style = Style::default().w_fill().h(line).rounded(t.radius).bg(color);
        Container::new(self, style, Mode::Plain)
    }

    /// A floating layer positioned by `place`. It takes no space, is not clipped by its container,
    /// stays inside the window, and its widgets get the pointer first.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Place;
    /// # cpui::doctest::show(move |ui| {
    /// ui.overlay(Place::At(16.0, 16.0)).p(8).bg_surface().children(|ui| {
    ///     ui.text("Above everything else");
    /// });
    /// # });
    /// ```
    ///
    /// The layer shows while you declare it. To fade it in and out, declare it for as long as an
    /// [animated](Ui::animate) value is above zero:
    ///
    /// ```
    /// # use cpui::Place;
    /// # let open = true;
    /// # cpui::doctest::show(move |ui| {
    /// let shown = ui.animate("hint", if open { 1.0 } else { 0.0 });
    /// if shown > 0.0 {
    ///     ui.overlay(Place::At(16.0, 16.0)).p(8).bg_surface().opacity(shown).children(|ui| {
    ///         ui.text("Fades in and out");
    ///     });
    /// }
    /// # });
    /// ```
    pub fn overlay(&mut self, place: Place) -> Container<'_, 'a> {
        Container::new(self, Style::column(), Mode::Overlay(place))
    }
}
