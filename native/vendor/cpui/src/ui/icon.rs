//! Icons from the `cpui-icons` set, drawn as strokes.

use cpui_render::{Color, Rect, Stroke};

use super::{Element, Kind, Response, Ui, Widget};
use crate::element::{Cmd, Content};
use crate::style::{Length, Style};

/// The name of an icon, from the [`cpui_icons`] crate.
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # cpui::doctest::show(move |ui| {
/// ui.row().gap(8).children(|ui| {
///     ui.icon(IconName::Folder);
///     ui.text("Documents");
/// });
/// # });
/// ```
pub use cpui_icons::IconName;

/// A group of related icons, from the [`cpui_icons`] crate, where it is named `Category`.
///
/// # Examples
///
/// ```
/// # use cpui::{IconCategory, IconName};
/// # cpui::doctest::show(move |ui| {
/// for &icon in IconName::ALL.iter().filter(|i| i.category() == IconCategory::Arrows) {
///     ui.icon(icon);
/// }
/// # });
/// ```
pub use cpui_icons::Category as IconCategory;

/// An icon, declared with [`Ui::icon`] and set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # cpui::doctest::show(move |ui| {
/// let danger = ui.theme().danger;
/// ui.icon(IconName::Warning).size(20).text_color(danger);
/// # });
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Icon {
    name: IconName,
    size: f32,
    color: Color,
}

impl Element<'_, '_, Icon> {
    /// The side length in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.icon(IconName::Folder).size(32);
    /// # });
    /// ```
    pub fn size(self, size: impl Length) -> Self {
        self.with(|i| i.size = size.px())
    }

    /// The color.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// let muted = ui.theme().muted_foreground;
    /// ui.icon(IconName::Info).text_color(muted);
    /// # });
    /// ```
    pub fn text_color(self, color: Color) -> Self {
        self.with(|i| i.color = color)
    }
}

impl Widget for Icon {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Icon);
        let response = ui.respond(id);
        let node = ui.icon_leaf(self.name, self.size, self.color);
        ui.ctx.widgets.push((id, node));
        response
    }
}

impl<'a> Ui<'a> {
    /// An icon in the text color, 2 logical pixels larger than the font size. Color and size
    /// follow the settings of its containers.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.icon(IconName::Info).tooltip("Takes effect once saved");
    /// # });
    /// ```
    pub fn icon(&mut self, name: IconName) -> Element<'_, 'a, Icon> {
        let theme = &self.ctx.theme;
        let icon = Icon {
            name,
            size: self.text_size.unwrap_or(theme.font_size) + 2.0,
            color: self.text_color.unwrap_or(theme.foreground),
        };
        Element::new(self, icon)
    }

    /// An icon node that ignores the pointer.
    pub(super) fn icon_leaf(&mut self, name: IconName, size: f32, color: Color) -> u32 {
        let start = self.ctx.cmds.len() as u32;
        let rect = Rect::new(0.0, 0.0, size, size);
        self.ctx.cmds.push(Cmd::Icon { name, rect, color });
        let cmds = start..self.ctx.cmds.len() as u32;
        let style = Style::default().w(size).h(size);
        let element = Content::Drawing {
            cmds,
            size: (size, size),
        };
        self.leaf(style, (0.0, 0.0), element)
    }
}

/// An icon's strokes in logical pixels, for the painter.
pub(crate) struct Shapes {
    items: [Stroke; 40],
    len: usize,
    width: f32,
}

impl Shapes {
    /// The strokes of `name`, scaled from the icon grid to `rect`.
    pub(crate) fn of(name: IconName, rect: Rect) -> Shapes {
        let unit = rect.w / cpui_icons::GRID;
        let at = |(x, y): (f32, f32)| (rect.x + x * unit, rect.y + y * unit);
        let mut shapes = Shapes {
            items: [Stroke::Line(0.0, 0.0, 0.0, 0.0); 40],
            len: 0,
            width: cpui_icons::STROKE_WIDTH * unit,
        };
        for (slot, shape) in shapes.items.iter_mut().zip(&name.shapes()) {
            *slot = match *shape {
                cpui_icons::Shape::Line { from, to } => {
                    let ((x0, y0), (x1, y1)) = (at(from), at(to));
                    Stroke::Line(x0, y0, x1, y1)
                }
                cpui_icons::Shape::Circle { center, radius } => {
                    let (x, y) = at(center);
                    Stroke::Circle(x, y, radius * unit)
                }
                cpui_icons::Shape::Arc {
                    center,
                    radius,
                    start,
                    end,
                } => {
                    let (x, y) = at(center);
                    Stroke::Arc(x, y, radius * unit, start.to_radians(), end.to_radians())
                }
            };
            shapes.len += 1;
        }
        shapes
    }

    pub(crate) fn as_slice(&self) -> &[Stroke] {
        &self.items[..self.len]
    }

    /// The stroke width in logical pixels.
    pub(crate) fn width(&self) -> f32 {
        self.width
    }
}
