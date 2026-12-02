//! Layout and appearance styles. Lengths are logical pixels.

use cpui_render::Color;

use crate::theme::Theme;

/// A length in logical pixels.
///
/// # Examples
///
/// ```
/// use cpui::Style;
///
/// let style = Style::row().gap(8).p(12.5);
/// assert_eq!((style.gap, style.padding.left), (8.0, 12.5));
/// ```
pub trait Length: Copy {
    /// Converts to logical pixels.
    fn px(self) -> f32;
}

impl Length for f32 {
    fn px(self) -> f32 {
        self
    }
}

impl Length for f64 {
    fn px(self) -> f32 {
        self as f32
    }
}

impl Length for i32 {
    fn px(self) -> f32 {
        self as f32
    }
}

impl Length for u32 {
    fn px(self) -> f32 {
        self as f32
    }
}

impl Length for usize {
    fn px(self) -> f32 {
        self as f32
    }
}

/// A sizing rule along one direction.
///
/// # Examples
///
/// ```
/// # use cpui::Sizing;
/// # cpui::doctest::show(move |ui| {
/// ui.row().w_fill().gap(8).children(|ui| {
///     ui.column().w(120).children(|ui| {
///         ui.text("Fixed 120");
///     });
///     ui.column().w(Sizing::Percent(0.25)).children(|ui| {
///         ui.text("A quarter");
///     });
///     ui.column().w(Sizing::Grow(2.0)).children(|ui| {
///         ui.text("The rest");
///     });
/// });
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sizing {
    /// Just fits the content.
    Fit,
    /// Fits the content, then takes a weighted share of the parent's remaining space.
    Grow(f32),
    /// A fixed size.
    Fixed(f32),
    /// A fraction (0–1) of the parent's content area.
    Percent(f32),
}

impl Sizing {
    /// Same as [`Sizing::Grow`] with weight 1.
    ///
    /// A parent sized to its content (the default) has no remaining space to give.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Sizing;
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().children(|ui| {
    ///     ui.column().w(Sizing::FILL).children(|ui| {
    ///         ui.text("Takes the remaining width");
    ///     });
    ///     ui.button("OK");
    /// });
    /// # });
    /// ```
    pub const FILL: Sizing = Sizing::Grow(1.0);
}

/// A plain length is a fixed size.
impl<L: Length> From<L> for Sizing {
    fn from(length: L) -> Sizing {
        Sizing::Fixed(length.px())
    }
}

/// A layout direction.
///
/// # Examples
///
/// ```
/// use cpui::{Direction, Style};
///
/// assert_eq!(Style::row().direction, Direction::Row);
/// assert_eq!(Style::column().direction, Direction::Column);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Left to right.
    Row,
    /// Top to bottom.
    Column,
    /// On top of each other.
    ///
    /// Children align individually, later ones on top. Fits the largest child.
    Stack,
}

/// Alignment of children along or across the layout direction.
///
/// `Between` applies only along it, and `Stretch` and `Baseline` only across it. Elsewhere they
/// act as `Start`. Across it, `Around` and `Evenly` center.
///
/// # Examples
///
/// ```
/// # use cpui::{Align, Style};
/// let toolbar = Style::row().justify_between();
/// assert_eq!((toolbar.main, toolbar.cross), (Align::Between, Align::Center));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Start.
    Start,
    /// Center.
    Center,
    /// End.
    End,
    /// Free space between the children, none at the ends.
    Between,
    /// Fills the cross size.
    Stretch,
    /// In a row, aligns first text baselines. A child without text aligns its bottom edge.
    Baseline,
    /// Equal space on both sides of each child, so the ends get half.
    Around,
    /// Equal space between the children and at both ends.
    Evenly,
}

/// Four side distances in logical pixels.
///
/// # Examples
///
/// ```
/// use cpui::{Edges, Style};
///
/// let padding = Edges {
///     top: 24.0,
///     ..Edges::xy(16, 8)
/// };
/// let page = Style::column().padding(padding);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges {
    /// Left.
    pub left: f32,
    /// Right.
    pub right: f32,
    /// Top.
    pub top: f32,
    /// Bottom.
    pub bottom: f32,
}

impl Edges {
    /// Returns edges with the same distance on all four sides.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Edges, Style};
    ///
    /// let style = Style::column().padding(Edges::all(16));
    /// assert_eq!(style.padding.left, 16.0);
    /// ```
    pub fn all(v: impl Length) -> Edges {
        let v = v.px();
        Edges {
            left: v,
            right: v,
            top: v,
            bottom: v,
        }
    }

    /// Returns edges with `x` on the left and right and `y` on the top and bottom.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Edges;
    ///
    /// let edges = Edges::xy(16, 8);
    /// assert_eq!((edges.left, edges.top), (16.0, 8.0));
    /// ```
    pub fn xy(x: impl Length, y: impl Length) -> Edges {
        let (x, y) = (x.px(), y.px());
        Edges {
            left: x,
            right: x,
            top: y,
            bottom: y,
        }
    }
}

/// A shadow, in logical pixels.
///
/// # Examples
///
/// ```
/// # use cpui::{Shadow, Style};
/// # cpui::doctest::show(move |ui| {
/// let color = ui.theme().shadow;
/// let panel = Style::column().p(12).shadow(12, 4, color);
/// let shadow = Shadow {
///     blur: 12.0,
///     offset: 4.0,
///     color,
/// };
/// assert_eq!(panel.shadow, Some(shadow));
/// ui.container(panel).children(|ui| {
///     ui.text("A raised panel");
/// });
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    /// Spread distance.
    pub blur: f32,
    /// Downward offset.
    pub offset: f32,
    /// Color.
    pub color: Color,
}

/// A node style, reusable with [`Ui::container`](crate::Ui::container).
///
/// [`Ui::row`](crate::Ui::row) and other containers take the same methods. New versions may add
/// fields, so end struct literals with `..Style::default()`.
///
/// # Examples
///
/// ```
/// # use cpui::{Style, Theme};
/// fn toolbar(t: &Theme) -> Style {
///     Style::row()
///         .w_fill()
///         .px(16)
///         .py(8)
///         .gap(8)
///         .bg(t.surface)
///         .border(1, t.border)
///         .rounded(t.radius)
/// }
/// # cpui::doctest::show(move |ui| {
/// let t = ui.theme();
/// ui.container(toolbar(&t)).children(|ui| {
///     ui.text("File");
///     ui.spacer();
///     ui.button("New");
/// });
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// Layout direction.
    pub direction: Direction,
    /// Width rule.
    pub width: Sizing,
    /// Height rule.
    pub height: Sizing,
    /// Minimum width, including padding. Wins over `max_width`.
    pub min_width: f32,
    /// Maximum width, including padding. Infinite by default.
    pub max_width: f32,
    /// Minimum height, including padding. Wins over `max_height`.
    pub min_height: f32,
    /// Maximum height, including padding. Infinite by default.
    pub max_height: f32,
    /// Padding.
    pub padding: Edges,
    /// Spacing between adjacent children.
    pub gap: f32,
    /// Alignment along the layout direction.
    pub main: Align,
    /// Alignment across the layout direction.
    pub cross: Align,
    /// Background color.
    pub background: Option<Color>,
    /// Corner radius.
    pub radius: f32,
    /// Border width and color.
    pub border: Option<(f32, Color)>,
    /// Whether children are clipped to the node.
    ///
    /// For sizing, see [`overflow_hidden`](Style::overflow_hidden).
    pub clip: bool,
    /// Shadow.
    pub shadow: Option<Shadow>,
    /// Focus ring outside the border: width and color.
    pub ring: Option<(f32, Color)>,
    /// Subtree opacity, 0–1.
    pub opacity: f32,
    /// Whether a row wraps when full. Lines are `gap_y`, or else `gap`, apart.
    pub wrap: bool,
    /// Minimum column width of a wrapping row. 0 keeps each child's own width.
    pub column_min: f32,
    /// Overrides the container's cross alignment. Vertical in a [stack](Direction::Stack).
    pub align_self: Option<Align>,
    /// Horizontal alignment in a [stack](Direction::Stack). Ignored elsewhere.
    pub justify_self: Option<Align>,
    /// Width to height ratio, applied to a side that would otherwise fit the content.
    pub aspect_ratio: Option<f32>,
    /// Horizontal gap, overriding `gap`.
    pub gap_x: Option<f32>,
    /// Vertical gap, overriding `gap`.
    pub gap_y: Option<f32>,
    /// Priority for keeping width in a narrow row, 0 by default. The lowest narrow first.
    pub layout_priority: f32,
    /// Grid column count. 0 leaves it to `column_min`.
    pub columns: u32,
    /// Grid columns spanned, capped at the column count. 1 by default.
    pub col_span: u32,
    /// Rightward and downward shift that does not move the space taken.
    pub offset: (f32, f32),
}

impl Default for Style {
    fn default() -> Style {
        Style {
            direction: Direction::Column,
            width: Sizing::Fit,
            height: Sizing::Fit,
            min_width: 0.0,
            max_width: f32::INFINITY,
            min_height: 0.0,
            max_height: f32::INFINITY,
            padding: Edges::default(),
            gap: 0.0,
            main: Align::Start,
            cross: Align::Start,
            background: None,
            radius: 0.0,
            border: None,
            clip: false,
            shadow: None,
            ring: None,
            opacity: 1.0,
            wrap: false,
            column_min: 0.0,
            align_self: None,
            justify_self: None,
            aspect_ratio: None,
            gap_x: None,
            gap_y: None,
            layout_priority: 0.0,
            columns: 0,
            col_span: 1,
            offset: (0.0, 0.0),
        }
    }
}

impl Style {
    /// Returns a row, its children centered vertically.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::row();
    /// assert_eq!(style.cross, cpui::Align::Center);
    /// ```
    pub fn row() -> Style {
        Style {
            direction: Direction::Row,
            cross: Align::Center,
            ..Style::default()
        }
    }

    /// Returns a [stack](Direction::Stack), aligned top left by default.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Direction, Style};
    ///
    /// let style = Style::stack().center();
    /// assert_eq!(style.direction, Direction::Stack);
    /// ```
    pub fn stack() -> Style {
        Style {
            direction: Direction::Stack,
            ..Style::default()
        }
    }

    /// Horizontal and vertical gaps.
    pub(crate) fn gaps(&self) -> (f32, f32) {
        (
            self.gap_x.unwrap_or(self.gap),
            self.gap_y.unwrap_or(self.gap),
        )
    }

    /// Gap along the layout direction.
    pub(crate) fn main_gap(&self) -> f32 {
        match self.direction {
            Direction::Row => self.gaps().0,
            Direction::Column => self.gaps().1,
            Direction::Stack => 0.0,
        }
    }

    /// Returns a full-width grid of `columns` equal columns, filled row by row.
    ///
    /// [`col_span`](Style::col_span) makes a child take several columns.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::grid_cols(3).gap(8);
    /// assert_eq!((style.columns, style.wrap), (3, true));
    /// ```
    pub fn grid_cols(columns: u32) -> Style {
        Style {
            direction: Direction::Row,
            width: Sizing::FILL,
            wrap: true,
            columns: columns.max(1),
            ..Style::default()
        }
    }

    /// Returns a column, aligned top left.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().direction, cpui::Direction::Column);
    /// ```
    pub fn column() -> Style {
        Style::default()
    }

    /// Returns a full-width grid of as many equal columns as fit, each at least `column_min` wide.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::grid(160).gap(12);
    /// assert!(style.wrap);
    /// ```
    pub fn grid(column_min: impl Length) -> Style {
        Style {
            direction: Direction::Row,
            width: Sizing::FILL,
            wrap: true,
            column_min: column_min.px().max(1.0),
            ..Style::default()
        }
    }

    /// Sets the width rule.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().w(240).width, cpui::Sizing::Fixed(240.0));
    /// ```
    pub fn w(mut self, width: impl Into<Sizing>) -> Style {
        self.width = width.into();
        self
    }

    /// Sets the height rule.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().h(32).height, cpui::Sizing::Fixed(32.0));
    /// ```
    pub fn h(mut self, height: impl Into<Sizing>) -> Style {
        self.height = height.into();
        self
    }

    /// Sets the width and height rules.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::column().size(120, 80);
    /// assert_eq!(style.height, cpui::Sizing::Fixed(80.0));
    /// ```
    pub fn size(mut self, width: impl Into<Sizing>, height: impl Into<Sizing>) -> Style {
        (self.width, self.height) = (width.into(), height.into());
        self
    }

    /// Takes the remaining width ([`Sizing::FILL`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().w_fill().width, cpui::Sizing::FILL);
    /// ```
    pub fn w_fill(self) -> Style {
        self.w(Sizing::FILL)
    }

    /// Takes the remaining height.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().h_fill().height, cpui::Sizing::FILL);
    /// ```
    pub fn h_fill(self) -> Style {
        self.h(Sizing::FILL)
    }

    /// Takes the remaining width and height.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::column().fill();
    /// assert_eq!((style.width, style.height), (cpui::Sizing::FILL, cpui::Sizing::FILL));
    /// ```
    pub fn fill(self) -> Style {
        self.w_fill().h_fill()
    }

    /// Sets the minimum width, which overrides the width rule and content.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::column().w_fill().min_w(200);
    /// assert_eq!(style.min_width, 200.0);
    /// ```
    pub fn min_w(mut self, size: impl Length) -> Style {
        self.min_width = size.px();
        self
    }

    /// Sets the maximum width, wrapping text to it. [`min_w`](Style::min_w) wins.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let bubble = Style::column().max_w(320);
    /// assert_eq!(bubble.max_width, 320.0);
    /// ```
    pub fn max_w(mut self, size: impl Length) -> Style {
        self.max_width = size.px();
        self
    }

    /// Sets the minimum height, which overrides the height rule and content.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().min_h(120).min_height, 120.0);
    /// ```
    pub fn min_h(mut self, size: impl Length) -> Style {
        self.min_height = size.px();
        self
    }

    /// Sets the maximum height. [`min_h`](Style::min_h) wins over it.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().max_h(400).max_height, 400.0);
    /// ```
    pub fn max_h(mut self, size: impl Length) -> Style {
        self.max_height = size.px();
        self
    }

    /// Sets all padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().p(12).padding, cpui::Edges::all(12));
    /// ```
    pub fn p(mut self, padding: impl Length) -> Style {
        self.padding = Edges::all(padding);
        self
    }

    /// Sets the horizontal padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::row().px(16);
    /// assert_eq!((style.padding.left, style.padding.top), (16.0, 0.0));
    /// ```
    pub fn px(mut self, padding: impl Length) -> Style {
        (self.padding.left, self.padding.right) = (padding.px(), padding.px());
        self
    }

    /// Sets the vertical padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::row().py(8);
    /// assert_eq!((style.padding.left, style.padding.top), (0.0, 8.0));
    /// ```
    pub fn py(mut self, padding: impl Length) -> Style {
        (self.padding.top, self.padding.bottom) = (padding.px(), padding.px());
        self
    }

    /// Sets the top padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().pt(4).padding.top, 4.0);
    /// ```
    pub fn pt(mut self, padding: impl Length) -> Style {
        self.padding.top = padding.px();
        self
    }

    /// Sets the right padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().pr(4).padding.right, 4.0);
    /// ```
    pub fn pr(mut self, padding: impl Length) -> Style {
        self.padding.right = padding.px();
        self
    }

    /// Sets the bottom padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().pb(4).padding.bottom, 4.0);
    /// ```
    pub fn pb(mut self, padding: impl Length) -> Style {
        self.padding.bottom = padding.px();
        self
    }

    /// Sets the left padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().pl(4).padding.left, 4.0);
    /// ```
    pub fn pl(mut self, padding: impl Length) -> Style {
        self.padding.left = padding.px();
        self
    }

    /// Sets each side's padding.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// use cpui::Edges;
    ///
    /// let style = Style::column().padding(Edges {
    ///     top: 24.0,
    ///     ..Edges::xy(16, 8)
    /// });
    /// assert_eq!((style.padding.top, style.padding.bottom), (24.0, 8.0));
    /// ```
    pub fn padding(mut self, padding: Edges) -> Style {
        self.padding = padding;
        self
    }

    /// Sets the spacing between children and between wrapped lines.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().gap(12).gap, 12.0);
    /// ```
    pub fn gap(mut self, gap: impl Length) -> Style {
        self.gap = gap.px();
        self
    }

    /// Places children at the start (default).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_start().main, cpui::Align::Start);
    /// ```
    pub fn justify_start(mut self) -> Style {
        self.main = Align::Start;
        self
    }

    /// Centers children along the layout direction.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_center().main, cpui::Align::Center);
    /// ```
    pub fn justify_center(mut self) -> Style {
        self.main = Align::Center;
        self
    }

    /// Places children at the end.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_end().main, cpui::Align::End);
    /// ```
    pub fn justify_end(mut self) -> Style {
        self.main = Align::End;
        self
    }

    /// Spreads free space between children ([`Align::Between`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_between().main, cpui::Align::Between);
    /// ```
    pub fn justify_between(mut self) -> Style {
        self.main = Align::Between;
        self
    }

    /// Spreads free space around children ([`Align::Around`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_around().main, cpui::Align::Around);
    /// ```
    pub fn justify_around(mut self) -> Style {
        self.main = Align::Around;
        self
    }

    /// Spreads free space evenly ([`Align::Evenly`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().justify_evenly().main, cpui::Align::Evenly);
    /// ```
    pub fn justify_evenly(mut self) -> Style {
        self.main = Align::Evenly;
        self
    }

    /// Aligns text baselines in a row ([`Align::Baseline`]).
    ///
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().items_baseline().cross, cpui::Align::Baseline);
    /// ```
    pub fn items_baseline(mut self) -> Style {
        self.cross = Align::Baseline;
        self
    }

    /// Aligns itself to the start across the layout (top in a stack).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().self_start().align_self, Some(Align::Start));
    /// ```
    pub fn self_start(mut self) -> Style {
        self.align_self = Some(Align::Start);
        self
    }

    /// Centers itself across the layout (vertically in a stack).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().self_center().align_self, Some(Align::Center));
    /// ```
    pub fn self_center(mut self) -> Style {
        self.align_self = Some(Align::Center);
        self
    }

    /// Aligns itself to the end across the layout (bottom in a stack).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().self_end().align_self, Some(Align::End));
    /// ```
    pub fn self_end(mut self) -> Style {
        self.align_self = Some(Align::End);
        self
    }

    /// Stretches itself across the layout (vertically in a stack) if its size there is not fixed.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().self_stretch().align_self, Some(Align::Stretch));
    /// ```
    pub fn self_stretch(mut self) -> Style {
        self.align_self = Some(Align::Stretch);
        self
    }

    /// Aligns itself left in a stack. Ignored elsewhere.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().justify_self_start().justify_self, Some(Align::Start));
    /// ```
    pub fn justify_self_start(mut self) -> Style {
        self.justify_self = Some(Align::Start);
        self
    }

    /// Centers itself horizontally in a stack. Ignored elsewhere.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().justify_self_center().justify_self, Some(Align::Center));
    /// ```
    pub fn justify_self_center(mut self) -> Style {
        self.justify_self = Some(Align::Center);
        self
    }

    /// Aligns itself right in a stack. Ignored elsewhere.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Align, Style};
    ///
    /// assert_eq!(Style::row().justify_self_end().justify_self, Some(Align::End));
    /// ```
    pub fn justify_self_end(mut self) -> Style {
        self.justify_self = Some(Align::End);
        self
    }

    /// Sets the horizontal gap, overriding `gap`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// // Tags 6 apart, lines 12 apart.
    /// let tags = Style::row().flex_wrap().gap_x(6).gap_y(12);
    /// assert_eq!((tags.gap_x, tags.gap_y), (Some(6.0), Some(12.0)));
    /// ```
    pub fn gap_x(mut self, gap: impl Length) -> Style {
        self.gap_x = Some(gap.px());
        self
    }

    /// Sets the vertical gap, overriding `gap`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::grid_cols(2).gap(8).gap_y(16).gap_y, Some(16.0));
    /// ```
    pub fn gap_y(mut self, gap: impl Length) -> Style {
        self.gap_y = Some(gap.px());
        self
    }

    /// Sets the priority for keeping width when a row is too narrow.
    ///
    /// Only wrappable or truncatable content narrows, lowest priority first.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().layout_priority(1.0).layout_priority, 1.0);
    /// ```
    pub fn layout_priority(mut self, priority: f32) -> Style {
        self.layout_priority = priority;
        self
    }

    /// Spans `columns` columns of its [grid](Style::grid_cols).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().col_span(2).col_span, 2);
    /// ```
    pub fn col_span(mut self, columns: u32) -> Style {
        self.col_span = columns.max(1);
        self
    }

    /// Shifts the element right and down, or back with negative values. Nothing else moves.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().offset(4, -4).offset, (4.0, -4.0));
    /// ```
    pub fn offset(mut self, x: impl Length, y: impl Length) -> Style {
        self.offset = (x.px(), y.px());
        self
    }

    /// Sets the width to height ratio.
    ///
    /// Applies to a content-sized side, given a width or a fixed height. A ratio that is not
    /// positive is ignored.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// // A 16:9 area as wide as its container.
    /// let video = Style::column().w_fill().aspect_ratio(16.0 / 9.0);
    /// assert_eq!(video.aspect_ratio, Some(16.0 / 9.0));
    /// ```
    pub fn aspect_ratio(mut self, ratio: f32) -> Style {
        self.aspect_ratio = Some(ratio);
        self
    }

    /// Aligns children to the start across the layout (default for columns).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().items_start().cross, cpui::Align::Start);
    /// ```
    pub fn items_start(mut self) -> Style {
        self.cross = Align::Start;
        self
    }

    /// Centers children across the layout (default for rows).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().items_center().cross, cpui::Align::Center);
    /// ```
    pub fn items_center(mut self) -> Style {
        self.cross = Align::Center;
        self
    }

    /// Aligns children to the end across the layout.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().items_end().cross, cpui::Align::End);
    /// ```
    pub fn items_end(mut self) -> Style {
        self.cross = Align::End;
        self
    }

    /// Stretches children across the layout unless their size there is fixed.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().items_stretch().cross, cpui::Align::Stretch);
    /// ```
    pub fn items_stretch(mut self) -> Style {
        self.cross = Align::Stretch;
        self
    }

    /// Centers children both ways.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let style = Style::column().center();
    /// assert_eq!((style.main, style.cross), (cpui::Align::Center, cpui::Align::Center));
    /// ```
    pub fn center(self) -> Style {
        self.justify_center().items_center()
    }

    /// Lays out horizontally.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().flex_row().direction, cpui::Direction::Row);
    /// ```
    pub fn flex_row(mut self) -> Style {
        self.direction = Direction::Row;
        self
    }

    /// Lays out vertically.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().flex_col().direction, cpui::Direction::Column);
    /// ```
    pub fn flex_col(mut self) -> Style {
        self.direction = Direction::Column;
        self
    }

    /// Wraps a full row.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert!(Style::row().flex_wrap().wrap);
    /// ```
    pub fn flex_wrap(mut self) -> Style {
        self.wrap = true;
        self
    }

    /// Sets the background color.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// use cpui::Color;
    ///
    /// let style = Style::row().bg(Color::hex(0xf4f4f5));
    /// assert!(style.background.is_some());
    /// ```
    pub fn bg(mut self, color: Color) -> Style {
        self.background = Some(color);
        self
    }

    /// Sets the corner radius. Above half the height, the ends are fully round.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::row().rounded(6).radius, 6.0);
    /// ```
    pub fn rounded(mut self, radius: impl Length) -> Style {
        self.radius = radius.px();
        self
    }

    /// Sets a border drawn inside the edges.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// use cpui::Color;
    ///
    /// let style = Style::column().border(1, Color::hex(0xe4e4e7));
    /// assert_eq!(style.border.map(|(w, _)| w), Some(1.0));
    /// ```
    pub fn border(mut self, width: impl Length, color: Color) -> Style {
        self.border = Some((width.px(), color));
        self
    }

    /// Clips children beyond the node's bounds.
    ///
    /// Along its layout direction the node then no longer grows with its content. Give it a size,
    /// let it grow, or set a maximum size, up to which it fits its content. With none of these it
    /// shrinks to its padding there.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert!(Style::row().overflow_hidden().clip);
    /// ```
    pub fn overflow_hidden(mut self) -> Style {
        self.clip = true;
        self
    }

    /// Sets a shadow.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// use cpui::Color;
    ///
    /// let style = Style::column().shadow(12, 2, Color::hex(0x000000).alpha(0.1));
    /// assert!(style.shadow.is_some());
    /// ```
    pub fn shadow(mut self, blur: impl Length, offset: impl Length, color: Color) -> Style {
        self.shadow = Some(Shadow {
            blur: blur.px(),
            offset: offset.px(),
            color,
        });
        self
    }

    /// Sets the focus ring outside the border.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// use cpui::Color;
    ///
    /// let style = Style::row().ring(3, Color::hex(0x2563eb).alpha(0.3));
    /// assert!(style.ring.is_some());
    /// ```
    pub fn ring(mut self, width: impl Length, color: Color) -> Style {
        self.ring = Some((width.px(), color));
        self
    }

    /// Sets the subtree opacity (0–1).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// assert_eq!(Style::column().opacity(0.5).opacity, 0.5);
    /// ```
    pub fn opacity(mut self, opacity: f32) -> Style {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Applies `f` when `condition` is true.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let selected = true;
    /// let style = Style::row().when(selected, |s| s.p(4));
    /// assert_eq!(style.padding.left, 4.0);
    /// ```
    pub fn when(self, condition: bool, f: impl FnOnce(Style) -> Style) -> Style {
        if condition { f(self) } else { self }
    }

    /// Applies `f` if there is a value.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Style;
    ///
    /// let width: Option<f32> = Some(200.0);
    /// let style = Style::column().when_some(width, |s, w| s.w(w));
    /// assert_eq!(style.width, cpui::Sizing::Fixed(200.0));
    /// ```
    pub fn when_some<T>(self, value: Option<T>, f: impl FnOnce(Style, T) -> Style) -> Style {
        match value {
            Some(v) => f(self, v),
            None => self,
        }
    }

    /// How far shadow and ring extend past the node.
    pub(crate) fn outset(&self) -> f32 {
        let shadow = self.shadow.map_or(0.0, |s| s.blur + s.offset.abs());
        let ring = self.ring.map_or(0.0, |(w, _)| w);
        shadow.max(ring)
    }
}

/// Appearance fields an interaction state changes from the base style.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Look {
    background: Option<Option<Color>>,
    border: Option<Option<(f32, Color)>>,
    radius: Option<f32>,
    shadow: Option<Option<Shadow>>,
    ring: Option<Option<(f32, Color)>>,
    opacity: Option<f32>,
}

impl Look {
    pub(crate) fn diff(base: &Style, changed: &Style) -> Look {
        Look {
            background: (changed.background != base.background).then_some(changed.background),
            border: (changed.border != base.border).then_some(changed.border),
            radius: (changed.radius != base.radius).then_some(changed.radius),
            shadow: (changed.shadow != base.shadow).then_some(changed.shadow),
            ring: (changed.ring != base.ring).then_some(changed.ring),
            opacity: (changed.opacity != base.opacity).then_some(changed.opacity),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        *self == Look::default()
    }

    /// Blends from `base` to this look at `t` (0–1).
    pub(crate) fn blend(&self, base: Style, t: f32) -> Style {
        if t <= 0.0 {
            return base;
        }
        let mut style = base;
        if let Some(to) = self.background {
            style.background = blend_color(base.background, to, t);
        }
        if let Some(to) = self.border {
            style.border = blend_line(base.border, to, t);
        }
        if let Some(to) = self.radius {
            style.radius = base.radius + (to - base.radius) * t;
        }
        if let Some(to) = self.shadow {
            let from = base.shadow.map(|s| (s.blur, s.offset, s.color));
            let to = to.map(|s| (s.blur, s.offset, s.color));
            style.shadow = blend_pair(from, to, t).map(|(blur, offset, color)| Shadow {
                blur,
                offset,
                color,
            });
        }
        if let Some(to) = self.ring {
            style.ring = blend_line(base.ring, to, t);
        }
        if let Some(to) = self.opacity {
            style.opacity = base.opacity + (to - base.opacity) * t;
        }
        style
    }
}

/// Width of the focus ring, in logical pixels.
const FOCUS_RING: f32 = 3.0;

/// Horizontal padding of a row, in logical pixels.
pub(crate) const ITEM_PADDING: f32 = 8.0;

impl Style {
    /// Adds the theme's focus ring at strength `t` from 0 to 1, as every focusable widget shows
    /// it. The ring follows the corner radius. Give it the strength from
    /// [`Response::focus_ring`](crate::Response::focus_ring), which fades in.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Style, Theme};
    ///
    /// let theme = Theme::light();
    /// let style = Style::row().rounded(theme.radius).focus_ring(&theme, 1.0);
    /// assert!(style.ring.is_some());
    /// assert!(Style::row().focus_ring(&theme, 0.0).ring.is_none());
    /// ```
    pub fn focus_ring(self, theme: &Theme, t: f32) -> Style {
        if t <= 0.0 {
            return self;
        }
        self.ring(FOCUS_RING, theme.ring.alpha(theme.ring.a * t))
    }

    /// The border and focus ring of a control that takes a value: the border strengthens under
    /// the pointer (`hover`) and turns to the accent with focus (`focus`), the ring shows at
    /// strength `ring`, and both are in the danger color when the value is `invalid`.
    pub(crate) fn field_frame(
        self,
        theme: &Theme,
        (hover, focus, ring): (f32, f32, f32),
        invalid: bool,
    ) -> Style {
        if !invalid {
            let border = theme.border.mix(theme.border_strong, hover).mix(theme.accent, focus);
            return self.border(1, border).focus_ring(theme, ring);
        }
        let style = self.border(1, theme.danger);
        match ring > 0.0 {
            true => style.ring(FOCUS_RING, theme.danger.alpha(theme.ring.a * ring)),
            false => style,
        }
    }

    /// A row as in a menu, list, tree, sidebar or accordion: the theme's row height, which grows
    /// with larger text, a small radius, and the muted fill at strength `lit` from 0 to 1, as
    /// under the pointer.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Style, Theme};
    ///
    /// let theme = Theme::light();
    /// let hovered = Style::item(&theme, 1.0);
    /// assert_eq!(hovered.min_height, theme.row_height);
    /// ```
    pub fn item(theme: &Theme, lit: f32) -> Style {
        Style::row()
            .w_fill()
            .min_h(theme.row_height)
            .gap(8)
            .px(ITEM_PADDING)
            .rounded(theme.radius_sm)
            .bg(theme.muted.alpha(lit))
    }

    /// Fades the subtree when `disabled`, as every disabled widget looks.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Style, Theme};
    ///
    /// let theme = Theme::light();
    /// assert_eq!(Style::row().dimmed(&theme, true).opacity, theme.disabled_opacity);
    /// ```
    pub fn dimmed(self, theme: &Theme, disabled: bool) -> Style {
        match disabled {
            true => self.opacity(theme.disabled_opacity),
            false => self,
        }
    }
}

/// A missing color is the other one, fully transparent.
fn blend_color(from: Option<Color>, to: Option<Color>, t: f32) -> Option<Color> {
    let (from, to) = (from.map(|c| (0.0, 0.0, c)), to.map(|c| (0.0, 0.0, c)));
    blend_pair(from, to, t).map(|(_, _, c)| c)
}

fn blend_line(
    from: Option<(f32, Color)>,
    to: Option<(f32, Color)>,
    t: f32,
) -> Option<(f32, Color)> {
    let from = from.map(|(w, c)| (w, 0.0, c));
    let to = to.map(|(w, c)| (w, 0.0, c));
    blend_pair(from, to, t).map(|(w, _, c)| (w, c))
}

/// A missing end takes the other's values with a transparent color.
fn blend_pair(
    from: Option<(f32, f32, Color)>,
    to: Option<(f32, f32, Color)>,
    t: f32,
) -> Option<(f32, f32, Color)> {
    let lerp = |a: f32, b: f32| a + (b - a) * t;
    match (from, to) {
        (None, None) => None,
        (Some((a1, a2, a)), Some((b1, b2, b))) => Some((lerp(a1, b1), lerp(a2, b2), a.mix(b, t))),
        (None, Some((b1, b2, b))) => Some((b1, b2, b.alpha(b.a * t))),
        (Some((a1, a2, a)), None) => Some((a1, a2, a.alpha(a.a * (1.0 - t)))),
    }
}
