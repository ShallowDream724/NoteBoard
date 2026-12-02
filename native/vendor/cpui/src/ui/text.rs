use std::fmt::Display;

use accesskit::Role;
use cpui_render::{Color, Font, FontKind, FontWeight};

use super::{Element, Kind, Response, TextSpec, Ui, Widget};
use crate::id::Id;
use crate::input::CursorIcon;
use crate::style::{Align, Length, Sizing};

/// A piece of text, declared with [`Ui::text`], [`Ui::heading`] or [`Ui::title`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// let danger = ui.theme().danger;
/// ui.text("Insufficient balance").font_bold().text_color(danger);
/// ui.text("Order 20261118").mono().selectable();
/// ui.text("Shortened when it does not fit on one line").truncate().muted();
/// # });
/// ```
#[derive(Debug)]
pub struct Text {
    id: Id,
    spec: TextSpec,
    heading: bool,
    selectable: bool,
}

impl<'a> Ui<'a> {
    /// A piece of text, wrapping to its container's width in the inherited color and size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Regular text");
    /// ui.text("Secondary note").muted().text_sm();
    /// ui.text(format_args!("{} items", 12));
    /// # });
    /// ```
    pub fn text(&mut self, text: impl Display) -> Element<'_, 'a, Text> {
        let text = self.push_text(text);
        self.text_from(text)
    }

    pub(crate) fn text_from(&mut self, text: std::ops::Range<u32>) -> Element<'_, 'a, Text> {
        let id = self.next_id(Kind::Text);
        let theme = &self.ctx.theme;
        let spec = TextSpec {
            text,
            font: Font::ui(self.text_size.unwrap_or(theme.font_size)),
            color: self.text_color.unwrap_or(theme.foreground),
            wrap: !self.single_line,
            shrink: true,
            align: Align::Start,
            width: Sizing::Fit,
        };
        let text = Text {
            id,
            spec,
            heading: false,
            selectable: false,
        };
        Element::new(self, text)
    }

    /// A bold heading in the theme's heading size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.heading("Account");
    /// ui.text("Manage sign-in methods and passwords.");
    /// # });
    /// ```
    pub fn heading(&mut self, text: impl Display) -> Element<'_, 'a, Text> {
        let text = self.push_text(text);
        self.heading_from(text)
    }

    pub(crate) fn heading_from(&mut self, text: std::ops::Range<u32>) -> Element<'_, 'a, Text> {
        let size = self.ctx.theme.font_size_heading;
        self.bold_heading(text, size)
    }

    fn bold_heading(&mut self, text: std::ops::Range<u32>, size: f32) -> Element<'_, 'a, Text> {
        let color = self.ctx.theme.foreground;
        self.text_from(text)
            .text_size(size)
            .text_color(color)
            .font_bold()
            .with(|t| t.heading = true)
    }

    /// A bold title in the theme's title size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.title("Settings");
    /// # });
    /// ```
    pub fn title(&mut self, text: impl Display) -> Element<'_, 'a, Text> {
        let text = self.push_text(text);
        let size = self.ctx.theme.font_size_title;
        self.bold_heading(text, size)
    }
}

impl Element<'_, '_, Text> {
    /// The font size in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Large text").text_size(20);
    /// # });
    /// ```
    pub fn text_size(self, size: impl Length) -> Self {
        self.with(|t| t.spec.font.size = size.px())
    }

    /// The theme's small font size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("PNG and JPG only").text_sm().muted();
    /// # });
    /// ```
    pub fn text_sm(self) -> Self {
        let small = self.ui.ctx.theme.font_size_sm;
        self.text_size(small)
    }

    /// The text color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let danger = ui.theme().danger;
    /// ui.text("Incorrect password").text_color(danger);
    /// # });
    /// ```
    pub fn text_color(self, color: Color) -> Self {
        self.with(|t| t.spec.color = color)
    }

    /// The secondary text color ([`Theme::muted_foreground`](crate::Theme::muted_foreground)).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Last synced 5 minutes ago").muted();
    /// # });
    /// ```
    pub fn muted(self) -> Self {
        let muted = self.ui.ctx.theme.muted_foreground;
        self.text_color(muted)
    }

    /// The weight of the strokes, from the font's own weights; a font without a heavier one gets
    /// wider strokes.
    ///
    /// Weights are distances from the regular weight of the app's fonts, which is
    /// [`FontWeight::NORMAL`] unless [`Options::fonts`](crate::Options::fonts) sets another.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FontWeight;
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Total").font_weight(FontWeight::MEDIUM);
    /// ui.text("Total").font_weight(FontWeight(650));
    /// # });
    /// ```
    pub fn font_weight(self, weight: FontWeight) -> Self {
        self.with(|t| t.spec.font.weight = weight)
    }

    /// Weight 100 ([`FontWeight::THIN`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Hairline").font_thin();
    /// # });
    /// ```
    pub fn font_thin(self) -> Self {
        self.font_weight(FontWeight::THIN)
    }

    /// Weight 200 ([`FontWeight::EXTRA_LIGHT`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Extra light").font_extralight();
    /// # });
    /// ```
    pub fn font_extralight(self) -> Self {
        self.font_weight(FontWeight::EXTRA_LIGHT)
    }

    /// Weight 300 ([`FontWeight::LIGHT`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Light").font_light();
    /// # });
    /// ```
    pub fn font_light(self) -> Self {
        self.font_weight(FontWeight::LIGHT)
    }

    /// Weight 400 ([`FontWeight::NORMAL`]). Text is regular unless told otherwise; this undoes a
    /// heavier weight.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Regular").font_normal();
    /// # });
    /// ```
    pub fn font_normal(self) -> Self {
        self.font_weight(FontWeight::NORMAL)
    }

    /// Weight 500 ([`FontWeight::MEDIUM`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Medium").font_medium();
    /// # });
    /// ```
    pub fn font_medium(self) -> Self {
        self.font_weight(FontWeight::MEDIUM)
    }

    /// Weight 600 ([`FontWeight::SEMIBOLD`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Semibold").font_semibold();
    /// # });
    /// ```
    pub fn font_semibold(self) -> Self {
        self.font_weight(FontWeight::SEMIBOLD)
    }

    /// Weight 700 ([`FontWeight::BOLD`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Bold").font_bold();
    /// # });
    /// ```
    pub fn font_bold(self) -> Self {
        self.font_weight(FontWeight::BOLD)
    }

    /// Weight 800 ([`FontWeight::EXTRA_BOLD`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Extra bold").font_extrabold();
    /// # });
    /// ```
    pub fn font_extrabold(self) -> Self {
        self.font_weight(FontWeight::EXTRA_BOLD)
    }

    /// Weight 900 ([`FontWeight::BLACK`]).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Black").font_black();
    /// # });
    /// ```
    pub fn font_black(self) -> Self {
        self.font_weight(FontWeight::BLACK)
    }

    /// Italic.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Italic").italic();
    /// # });
    /// ```
    pub fn italic(self) -> Self {
        self.with(|t| t.spec.font.italic = true)
    }

    /// Monospaced font; short for `.font(FontKind::Mono)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("let x = 42;").mono();
    /// # });
    /// ```
    pub fn mono(self) -> Self {
        self.font(FontKind::Mono)
    }

    /// The font to draw with: a built-in kind, or a stack registered with
    /// [`Options::fonts`](crate::Options::fonts).
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::FontKind;
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("∑ aᵢ ≤ ∫ f(x) dx").font(FontKind::Math);
    /// # });
    /// ```
    pub fn font(self, font: FontKind) -> Self {
        self.with(|t| t.spec.font.kind = font)
    }

    /// The horizontal alignment of each line: start (default), center or end.
    ///
    /// It matters only when the widget is wider than its text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Align;
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).children(|ui| {
    ///     ui.text("A long paragraph, centered line by line").text_align(Align::Center);
    /// });
    /// # });
    /// ```
    pub fn text_align(self, align: Align) -> Self {
        self.with(|t| t.spec.align = align)
    }

    /// Lets the user select and copy the text.
    ///
    /// Dragging selects, a double click selects a word and a triple click everything.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Order 20261118-0042").selectable();
    /// # });
    /// ```
    pub fn selectable(self) -> Self {
        self.with(|t| t.selectable = true)
    }

    /// One line, shortened with an ellipsis when it does not fit.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w(120).children(|ui| {
    ///     ui.text("Ends with an ellipsis when it does not fit").truncate();
    /// });
    /// # });
    /// ```
    pub fn truncate(self) -> Self {
        self.with(|t| t.spec.wrap = false)
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Name").w(80);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|t| t.spec.width = width)
    }

    /// Takes the remaining width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().gap(8).children(|ui| {
    ///     ui.text("/Users/me/Documents/Projects").truncate().w_fill();
    ///     ui.button("Open");
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    pub(super) fn node(self) -> u32 {
        let node = self.ui.ctx.tree.nodes.len() as u32;
        self.response();
        node
    }
}

impl Widget for Text {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let text = self.spec.text.clone();
        let response = ui.respond(self.id);
        let node = ui.text_node(self.spec);
        if self.selectable {
            let ctx = &mut *ui.ctx;
            ctx.widgets.push((self.id, node));
            ctx.selectables.push((self.id, node));
            if ctx.hot == Some(self.id) || ctx.active == Some(self.id) {
                ctx.cursor = CursorIcon::Text;
            }
        }
        let role = if self.heading {
            Role::Heading
        } else {
            Role::Label
        };
        let access = ui.describe(self.id, node, role);
        if self.heading {
            access.label = text;
        } else {
            access.value = text;
        }
        response
    }
}
