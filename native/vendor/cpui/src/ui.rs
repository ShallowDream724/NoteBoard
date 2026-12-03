//! Immediate-mode interface building.
//!
//! Widget positions come from the previous frame's layout, which is why interaction results are
//! known at declaration. A widget id derives from its parent, kind and index among that kind.
//! Lists that change need [`Ui::key`].

mod accordion;
mod avatar;
mod button;
mod calendar;
mod canvas;
mod checkbox;
mod collapsible;
mod color_picker;
mod combobox;
mod container;
mod feedback;
mod form;
mod icon;
mod image;
mod list;
mod menu;
mod menu_bar;
mod number;
mod painter;
mod popup;
mod popup_button;
mod radio;
mod resizable;
mod scroll;
mod select;
mod sidebar;
mod slider;
mod switch;
mod table;
mod tabs;
mod text;
mod text_input;
pub(crate) mod toast;
mod toggle;
mod toggle_group;
mod touch_select;
pub(crate) mod tree;
mod widget;

pub use accordion::{Accordion, AccordionItem, AccordionUi};
pub use avatar::{Avatar, AvatarGroup};
pub use button::{Button, ButtonVariant};
pub use calendar::{Calendar, CalendarRange, DatePicker, DateRangePicker};
pub use canvas::{Canvas, Ime};
pub use checkbox::Checkbox;
pub use collapsible::Collapsible;
pub use color_picker::ColorPicker;
pub use combobox::Combobox;
pub use container::Container;
pub use feedback::{Alert, Badge, Empty, Kbd, Spinner, Tone};
pub use form::{Field, Form};
pub(crate) use icon::Shapes;
pub use icon::{Icon, IconCategory, IconName};
#[cfg(any(feature = "png", feature = "jpeg"))]
pub use image::ImageError;
pub use image::{Bitmap, Image};
pub use list::List;
pub use menu::MenuItem;
pub use menu_bar::{Menu, MenuBar};
pub use number::{Num, NumberInput};
pub use painter::{CustomOptions, Painter};
pub use popup::{AlertDialog, ContextMenu, Dialog, Drawer, DropdownMenu, Popover, Sheet};
pub use radio::Radio;
pub use resizable::{Resizable, ResizableSecond};
pub use select::Select;
pub use sidebar::SidebarItem;
pub use slider::{Progress, RangeSlider, Slider};
pub use switch::Switch;
pub use table::{Sort, SortDirection, Table, TableColumn, TableResponse, TableRow};
pub use tabs::Tabs;
pub use text::Text;
pub use text_input::TextInput;
pub use toast::{Toast, ToastPosition};
pub use toggle::Toggle;
pub use toggle_group::{ToggleGroup, ToggleGroupUi, ToggleItem};
pub use tree::{Tree, TreeItem, TreeUi};
pub use widget::{Element, Response, Widget};

use std::fmt::{Display, Write as _};
use std::hash::Hash;
use std::ops::Range;

use cpui_render::{Color, Font, Renderer};

use accesskit::Role;

use crate::access::Access;
use crate::app::{Appearance, Waker};
use crate::context::Context;
use crate::element::Content;
use crate::id::Id;
use crate::input::{CursorIcon, Key, KeySet, Shortcut};
use crate::layout::{NONE, Place};
use crate::style::{Align, Sizing, Style};
use crate::theme::Theme;

/// Widget kinds, part of derived ids.
#[derive(Debug, Clone, Copy)]
enum Kind {
    Container,
    Text,
    Button,
    Check,
    Input,
    Canvas,
    Custom,
    Scroll,
    List,
    Spacer,
    Switch,
    Separator,
    Overlay,
    Select,
    Tabs,
    Image,
    Radio,
    Collapse,
    Number,
    Table,
    Row,
    Icon,
    Badge,
    Field,
    Widget,
    Accordion,
}

const KINDS: usize = 26;

/// The animation slot of the focus ring, apart from those widgets use for themselves.
const RING_SLOT: u8 = u8::MAX;

/// Control sizes, mapped to the theme's control heights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl Size {
    pub(crate) fn height(self, t: &Theme) -> f32 {
        match self {
            Size::Small => t.control_height_sm,
            Size::Medium => t.control_height,
            Size::Large => t.control_height_lg,
        }
    }

    pub(crate) fn font(self, t: &Theme) -> f32 {
        match self {
            Size::Small => t.font_size_sm,
            Size::Medium => t.font_size,
            Size::Large => t.font_size + 1.0,
        }
    }

    /// Horizontal padding, derived from the theme spacing.
    pub(crate) fn padding(self, t: &Theme) -> f32 {
        match self {
            Size::Small => t.spacing * 1.25,
            Size::Medium => t.spacing * 1.75,
            Size::Large => t.spacing * 2.25,
        }
    }
}

/// Content and typography of a text node.
#[derive(Debug, Clone)]
pub(crate) struct TextSpec {
    text: Range<u32>,
    font: Font,
    color: Color,
    wrap: bool,
    /// Unwrapped text may shrink and be truncated.
    shrink: bool,
    align: Align,
    width: Sizing,
}

/// The handle used to build an interface.
///
/// # Examples
///
/// ```
/// use cpui::{App, Ui};
///
/// struct Greeting {
///     name: String,
/// }
///
/// impl App for Greeting {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         ui.text_input(&mut self.name).placeholder("Name");
///         ui.text(format_args!("Hello, {}", self.name));
///     }
/// }
/// # cpui::doctest::run(Greeting { name: String::new() });
/// ```
pub struct Ui<'a> {
    pub(crate) ctx: &'a mut Context,
    pub(crate) renderer: &'a Renderer,
    parent: Id,
    counts: [u32; KINDS],
    /// In a fixed-height row, where text does not wrap by default.
    single_line: bool,
    /// In a disabled scope.
    disabled: bool,
    /// In a field with an error: controls show it in their frame.
    invalid: bool,
    text_color: Option<Color>,
    text_size: Option<f32>,
    /// Form label column: last frame's width and this frame's widest so far.
    form: Option<(f32, f32)>,
    /// The popover being built, by trigger id.
    popover: Option<Id>,
    /// The element being placed has a tooltip.
    tooltip_pending: bool,
    /// A menu item was chosen, closing its popover.
    chosen: bool,
    /// The group the avatars being declared are in.
    avatars: Option<avatar::Grouped>,
    /// In a menu: whether its items keep room for an icon, and whether one has had an icon.
    menu_icons: (bool, bool),
    menu_row_height: Option<f32>,
    pub(crate) in_modal: bool,
    menu_bar: Option<menu_bar::BarScope>,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(ctx: &'a mut Context, renderer: &'a Renderer) -> Ui<'a> {
        Ui {
            ctx,
            renderer,
            parent: Id::ROOT,
            counts: [0; KINDS],
            single_line: false,
            disabled: false,
            invalid: false,
            text_color: None,
            text_size: None,
            form: None,
            popover: None,
            tooltip_pending: false,
            chosen: false,
            avatars: None,
            menu_icons: (false, false),
            menu_row_height: None,
            in_modal: false,
            menu_bar: None,
        }
    }

    /// Returns the current theme. Read it before a setting chain, which borrows `ui`.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// ui.row().p(8).bg(t.muted).rounded(t.radius).children(|ui| {
    ///     ui.text("Important").text_color(t.accent);
    /// });
    /// # });
    /// ```
    pub fn theme(&self) -> Theme {
        self.ctx.theme
    }

    /// Sets both light and dark themes to `theme`, effective immediately.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Theme;
    /// # let mut size = 14.0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.slider(&mut size, 12.0..=20.0).changed() {
    ///     ui.set_theme(Theme::light().with_font_size(size));
    /// }
    /// # });
    /// ```
    pub fn set_theme(&mut self, theme: Theme) {
        self.ctx.set_theme(theme);
    }

    /// Sets the light and dark themes, effective immediately.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Color, Theme};
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Green").clicked() {
    ///     let accent = Color::hex(0x16a34a);
    ///     ui.set_themes(
    ///         Theme::light().with_accent(accent),
    ///         Theme::dark().with_accent(accent),
    ///     );
    /// }
    /// # });
    /// ```
    pub fn set_themes(&mut self, light: Theme, dark: Theme) {
        self.ctx.set_themes(light, dark);
    }

    /// Sets light, dark or system appearance, effective immediately.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Appearance;
    /// # let mut appearance = Appearance::System;
    /// # cpui::doctest::show(move |ui| {
    /// let options = [
    ///     (Appearance::System, "System"),
    ///     (Appearance::Light, "Light"),
    ///     (Appearance::Dark, "Dark"),
    /// ];
    /// if ui.select(&mut appearance, &options).changed() {
    ///     ui.set_appearance(appearance);
    /// }
    /// # });
    /// ```
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.ctx.set_appearance(appearance);
    }

    /// Returns the framework's own text ([`Locale`](crate::Locale)).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let locale = ui.locale();
    /// ui.text(format_args!("Buttons: {} / {}", locale.ok, locale.cancel));
    /// # });
    /// ```
    pub fn locale(&self) -> crate::Locale {
        self.ctx.locale
    }

    /// Sets the framework's own text in every window, effective immediately.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Locale;
    /// # let mut chinese = false;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.switch(&mut chinese, "中文").changed() {
    ///     ui.set_locale(if chinese { Locale::zh_cn() } else { Locale::en() });
    /// }
    /// # });
    /// ```
    pub fn set_locale(&mut self, locale: crate::Locale) {
        self.ctx.set_locale(locale);
    }

    /// Switches the installed [translations](crate::i18n::Translations) to the language that
    /// best matches `tag`, and the framework's own text with them, in every window. Returns
    /// whether a language matched.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::i18n::Translations;
    /// use cpui::t;
    ///
    /// Translations::new().add("en-US", "title = Notes").add("zh-CN", "title = 笔记").install();
    /// # cpui::doctest::show(move |ui| {
    /// for tag in cpui::i18n::languages() {
    ///     if ui.button(&tag).clicked() {
    ///         ui.set_language(&tag);
    ///     }
    /// }
    /// ui.heading(t!("title"));
    /// # });
    /// ```
    #[cfg(feature = "i18n")]
    pub fn set_language(&mut self, tag: &str) -> bool {
        let found = crate::i18n::set_language(tag);
        if let Some(locale) = crate::i18n::current_locale() {
            self.ctx.set_locale(locale);
        }
        found
    }

    /// Returns the pointer position in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if let Some((x, y)) = ui.pointer() {
    ///     ui.text(format_args!("Pointer at {x:.0}, {y:.0}"));
    /// }
    /// # });
    /// ```
    pub fn pointer(&self) -> Option<(f32, f32)> {
        self.ctx.input.pointer
    }

    /// Makes the widget behind `response` handle touch drags instead of scrolling.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Rect;
    /// # cpui::doctest::show(move |ui| {
    /// let knob = ui.canvas(120, 24).paint(|p| {
    ///     let (w, h) = p.size();
    ///     let color = p.theme().muted;
    ///     p.rounded(Rect::new(0.0, 0.0, w, h), 4.0, color);
    /// });
    /// ui.grab(&knob);
    /// # });
    /// ```
    pub fn grab(&mut self, response: &Response) {
        self.ctx.grabbers.push(response.id);
    }

    /// Focuses the widget of `response` (this or the previous frame) and scrolls it into view.
    ///
    /// Takes effect this frame. Widgets that cannot take focus, such as disabled ones, ignore it.
    /// A request outside an open modal waits until the widget is reachable.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Shortcut;
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// let search = ui.text_input(&mut query).placeholder("Search").response();
    /// if ui.shortcut_pressed(Shortcut::command('f')) {
    ///     ui.focus(&search);
    /// }
    /// # });
    /// ```
    pub fn focus(&mut self, response: &Response) {
        self.ctx.request_widget_focus(response.id);
    }

    /// A modal's scrim keeps the keyboard in the dialog as well as the pointer.
    pub(crate) fn keyboard_in_scope(&self) -> bool {
        self.in_modal || !(self.ctx.modal.is_some() || self.ctx.modal_before)
    }

    /// Writes `text` to the clipboard after this frame (the X11 clipboard on Linux).
    ///
    /// # Examples
    ///
    /// ```
    /// # let path = "/var/log/app.log";
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Copy path").clicked() {
    ///     ui.copy_text(path);
    /// }
    /// # });
    /// ```
    pub fn copy_text(&mut self, text: impl Display) {
        self.ctx.clipboard = Some(text.to_string());
    }

    /// Sets the pointer shape. Call it every frame that needs it.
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
    pub fn set_cursor(&mut self, cursor: CursorIcon) {
        self.ctx.cursor = cursor;
    }

    /// Returns a handle for requesting redraws from other threads with [`Waker::wake`].
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Load").clicked() {
    ///     let waker = ui.waker();
    ///     std::thread::spawn(move || {
    ///         // Request a redraw once the background work is done.
    ///         waker.wake();
    ///     });
    /// }
    /// # });
    /// ```
    pub fn waker(&self) -> Waker {
        self.ctx.waker.clone()
    }

    /// Closes all windows and returns from [`run`](crate::run).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Quit").clicked() {
    ///     ui.quit();
    /// }
    /// # });
    /// ```
    pub fn quit(&mut self) {
        self.ctx.quit = true;
    }

    /// Enters or leaves full screen.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut fullscreen = false;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.checkbox(&mut fullscreen, "Full screen").changed() {
    ///     ui.set_fullscreen(fullscreen);
    /// }
    /// # });
    /// ```
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.ctx.fullscreen = Some(fullscreen);
    }

    /// Returns whether this window is currently in full screen.
    pub fn is_fullscreen(&self) -> bool {
        self.ctx.window_fullscreen
    }

    /// Returns the files dropped onto the window this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut paths = Vec::new();
    /// # cpui::doctest::show(move |ui| {
    /// paths.extend_from_slice(ui.dropped_files());
    /// for path in &paths {
    ///     ui.text(path.display());
    /// }
    /// # });
    /// ```
    pub fn dropped_files(&self) -> &[std::path::PathBuf] {
        &self.ctx.input.dropped
    }

    /// Returns whether files are being dragged over the window, for a drop hint.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.files_hovering() {
    ///     ui.text("Release to add the files").muted();
    /// }
    /// # });
    /// ```
    pub fn files_hovering(&self) -> bool {
        self.ctx.input.file_hover
    }

    /// Sets the window title.
    ///
    /// # Examples
    ///
    /// ```
    /// # let name = "Untitled";
    /// # cpui::doctest::show(move |ui| {
    /// ui.set_title(format_args!("{name} — Notes"));
    /// # });
    /// ```
    pub fn set_title(&mut self, title: impl Display) {
        self.ctx.title = Some(title.to_string());
    }

    /// Returns the window content size in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let (width, _) = ui.window_size();
    /// ui.text(if width < 480.0 { "Narrow window" } else { "Wide window" });
    /// # });
    /// ```
    pub fn window_size(&self) -> (f32, f32) {
        self.renderer.logical_size()
    }

    /// Returns the time since the interface started, as of this frame. A clock for animations
    /// that also works in the browser, where `std::time::Instant` does not.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let seconds = ui.elapsed().as_secs_f32();
    /// ui.text(format_args!("Running for {seconds:.1} s"));
    /// ui.request_repaint();
    /// # });
    /// ```
    pub fn elapsed(&self) -> std::time::Duration {
        self.ctx.now().saturating_duration_since(self.ctx.epoch)
    }

    /// Keeps redrawing at the display's refresh rate after this frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let start = std::time::Instant::now();
    /// # cpui::doctest::show(move |ui| {
    /// let seconds = start.elapsed().as_secs_f32();
    /// ui.text(format_args!("Running for {seconds:.1} s"));
    /// ui.request_repaint();
    /// # });
    /// ```
    pub fn request_repaint(&mut self) {
        self.ctx.repaint = true;
    }

    /// Requests a single redraw after the delay without animating intervening frames.
    pub fn request_repaint_after(&mut self, delay: std::time::Duration) {
        self.ctx.wake_at(self.ctx.now() + delay);
    }

    /// Replaces the application's shared fonts on the next frame.
    /// A failed load preserves the current fonts.
    pub fn set_fonts(&mut self, fonts: cpui_render::FontSet) {
        self.ctx.set_fonts(fonts);
    }

    /// Revision of the fonts used to measure and draw this frame. Include it when caching geometry.
    pub fn font_revision(&self) -> u64 {
        self.renderer.font_system().revision()
    }

    /// Identifies the widgets in `f` by `key`.
    ///
    /// Keeps focus, caret and scroll with list items. Keys are unique per parent (debug-checked).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut items = vec![(1_u32, String::from("Groceries")), (2, String::from("Parcel"))];
    /// # cpui::doctest::show(move |ui| {
    /// for (id, text) in &mut items {
    ///     ui.key(*id, |ui| {
    ///         ui.text_input(text).placeholder("To do");
    ///     });
    /// }
    /// # });
    /// ```
    pub fn key<R>(&mut self, key: impl Hash, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let id = self.parent.with(("key", key));
        self.ctx.check_key(id);
        self.nested(id, f)
    }

    /// Places a custom widget. The [`Element`] takes a tooltip and disabled state.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::{Response, Ui, Widget};
    ///
    /// struct Chip(&'static str);
    ///
    /// impl Widget for Chip {
    ///     fn show(self, ui: &mut Ui<'_>) -> Response {
    ///         ui.button(self.0).outline().small().response()
    ///     }
    /// }
    /// # cpui::doctest::show(move |ui| {
    /// if ui.add(Chip("Unread")).tooltip("Show unread only").clicked() {
    ///     // Filter.
    /// }
    /// # });
    /// ```
    pub fn add<W: Widget>(&mut self, widget: W) -> Element<'_, 'a, W> {
        Element::scoped(self, widget)
    }

    /// Opens a floating layer; returns `f`'s result, the layer id and node. An `interactive` layer
    /// takes the pointer, others let it through. Text styles and list rows' single-line text are
    /// not inherited.
    pub(crate) fn float_layer<R>(
        &mut self,
        place: Place,
        style: Style,
        interactive: bool,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> (R, Id, u32) {
        let id = self.next_id(Kind::Overlay);
        let node = self.ctx.tree.open_float(style, place);
        self.ctx.elements.push(Content::Box);
        if interactive {
            self.ctx.widgets.push((id, node));
        }
        let inherited = (
            self.text_color.take(),
            self.text_size.take(),
            std::mem::take(&mut self.single_line),
        );
        let result = self.nested(id, f);
        (self.text_color, self.text_size, self.single_line) = inherited;
        self.ctx.tree.close();
        (result, id, node)
    }

    /// Draws a styled floating box without taking pointer input from the content below.
    pub fn decorative_overlay(&mut self, place: Place, style: Style) {
        self.decorative_overlay_with(place, style, |_| {});
    }

    /// Draws a styled floating box containing decorative elements such as a decorative canvas.
    pub fn decorative_overlay_with(
        &mut self,
        place: Place,
        style: Style,
        draw: impl FnOnce(&mut Ui<'a>),
    ) {
        self.float_layer(place, style, false, draw);
    }

    /// A floating panel with a scrolling body, at least `margin` from the window's top and bottom.
    /// Padding goes inside the scroll area, whose clip would otherwise cut focus rings.
    pub(crate) fn panel_layer<R>(
        &mut self,
        place: Place,
        style: Style,
        margin: f32,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> (R, Id, u32) {
        let (_, window) = self.renderer.logical_size();
        let border = style.border.map_or(0.0, |(width, _)| width);
        let body = Style::column()
            .w_fill()
            .gap(style.gap)
            .padding(style.padding)
            .max_h((window - 2.0 * margin - 2.0 * border).max(0.0));
        let panel = Style {
            gap: 0.0,
            padding: Default::default(),
            ..style
        };
        self.float_layer(place, panel, true, |ui| ui.scroll_area(body, f))
    }

    /// Returns the content width of the current container, to choose a layout by available space.
    ///
    /// A new width rebuilds within the frame. Before the first layout, the window width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w_fill().children(|ui| {
    ///     let wide = ui.available_width() >= 480.0;
    ///     let style = if wide { cpui::Style::row() } else { cpui::Style::column() };
    ///     ui.container(style.gap(12)).children(|ui| {
    ///         ui.text("Name");
    ///         ui.text("Details that sit beside the name only when there is room");
    ///     });
    /// });
    /// # });
    /// ```
    pub fn available_width(&mut self) -> f32 {
        let (id, node) = (self.parent, self.ctx.tree.current());
        let window = self.renderer.logical_size().0;
        if node == NONE {
            return window;
        }
        self.ctx.measured.push((id, node));
        self.ctx.widths.get(&id).map_or(window, |&(width, _)| width)
    }

    /// Returns the current responding container's last laid-out rectangle, if available.
    pub fn container_rect(&self) -> Option<crate::Rect> {
        self.ctx.full_rect_of(self.parent)
    }

    /// Adds space that takes the rest of the container.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().children(|ui| {
    ///     ui.text("Title");
    ///     ui.spacer();
    ///     ui.button("Close");
    /// });
    /// # });
    /// ```
    pub fn spacer(&mut self) {
        self.next_id(Kind::Spacer);
        self.leaf(Style::default().fill(), (0.0, 0.0), Content::Box);
    }

    /// Adds a full-width horizontal divider.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.text("Above");
    /// ui.separator();
    /// ui.text("Below");
    /// # });
    /// ```
    pub fn separator(&mut self) {
        self.next_id(Kind::Separator);
        let color = self.ctx.theme.border;
        self.leaf(
            Style::default().w_fill().h(1).bg(color),
            (0.0, 0.0),
            Content::Box,
        );
    }

    /// Returns a value easing towards `target` (0–1) over the theme's motion duration, per `key`.
    ///
    /// Requests redraws until it arrives.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Rect;
    /// # let mut open = false;
    /// # cpui::doctest::show(move |ui| {
    /// ui.checkbox(&mut open, "Expand");
    /// let t = ui.animate("bar", if open { 1.0 } else { 0.0 });
    /// ui.canvas(200, 8).paint(|p| {
    ///     let accent = p.theme().accent;
    ///     p.rect(Rect::new(0.0, 0.0, 200.0 * t, 8.0), accent);
    /// });
    /// # });
    /// ```
    pub fn animate(&mut self, key: impl Hash, target: f32) -> f32 {
        let id = self.parent.with(("animate", key));
        self.ctx.animate(id, 0, target)
    }

    /// Returns a copy of the state under `key`, created with `init` the first time.
    ///
    /// Kept while declared each frame. Keys are scoped to the container. See [`Ui::local_mut`].
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Ui;
    ///
    /// /// Text shown only after a click; each spoiler remembers whether it is open.
    /// fn spoiler(ui: &mut Ui<'_>, text: &str) {
    ///     ui.column().gap(4).children(|ui| {
    ///         let open = ui.local("open", || false);
    ///         if ui.button(if open { "Hide" } else { "Show" }).ghost().clicked() {
    ///             ui.local_mut("open", || false, |open| *open = !*open);
    ///         }
    ///         if open {
    ///             ui.text(text);
    ///         }
    ///     });
    /// }
    /// # cpui::doctest::show(move |ui| {
    /// spoiler(ui, "The butler did it.");
    /// spoiler(ui, "It was all a dream.");
    /// # });
    /// ```
    pub fn local<T: Clone + 'static>(&mut self, key: impl Hash, init: impl FnOnce() -> T) -> T {
        self.local_mut(key, init, |value| value.clone())
    }

    /// Calls `f` with the state under `key`, created with `init` the first time.
    ///
    /// See [`Ui::local`]. The value need not be `Clone`; it drops once no longer declared.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Rect;
    /// # cpui::doctest::show(move |ui| {
    /// // Where the current drag started, kept only while the canvas is shown.
    /// let pad = ui.canvas(200, 80).paint(|_| {});
    /// let pointer = ui.pointer();
    /// let start = ui.local_mut("drag", || None::<(f32, f32)>, |start| {
    ///     if !pad.pressed() {
    ///         *start = None;
    ///     } else if start.is_none() {
    ///         *start = pointer;
    ///     }
    ///     *start
    /// });
    /// if let (Some((x0, _)), Some((x, _))) = (start, pointer) {
    ///     ui.text(format_args!("Dragged {:.0} px", x - x0));
    /// }
    /// # });
    /// ```
    pub fn local_mut<T: 'static, R>(
        &mut self,
        key: impl Hash,
        init: impl FnOnce() -> T,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let id = self.parent.with(("local", key));
        let frame = self.ctx.frames;
        let slot = (self.ctx.locals)
            .entry(id)
            .or_insert_with(|| (Box::new(()), frame));
        slot.1 = frame;
        if let Some(value) = slot.0.downcast_mut::<T>() {
            return f(value);
        }
        // First declaration, or the key changed type.
        let mut value = Box::new(init());
        let result = f(&mut value);
        slot.0 = value;
        result
    }

    fn peek_id(&self, kind: Kind) -> Id {
        let k = kind as usize;
        self.parent.with((k as u8, self.counts[k]))
    }

    fn next_id(&mut self, kind: Kind) -> Id {
        let id = self.peek_id(kind);
        self.counts[kind as usize] += 1;
        id
    }

    fn nested<R>(&mut self, id: Id, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let saved = (self.parent, self.counts);
        (self.parent, self.counts) = (id, [0; KINDS]);
        let result = f(self);
        (self.parent, self.counts) = saved;
        result
    }

    /// Focuses on press (without a ring) and claims `keys` while focused. Returns whether it is
    /// focused, and the strength of its ring, which fades in. Also call [`Self::focus_order`] once
    /// the node exists.
    fn take_focus(&mut self, id: Id, keys: KeySet) -> (bool, f32) {
        if self.disabled {
            return (false, 0.0);
        }
        let ctx = &mut *self.ctx;
        if ctx.input.pressed && ctx.hot == Some(id) {
            ctx.focus = Some(id);
            ctx.focus_claimed = true;
            ctx.focus_visible = false;
        }
        let focused = ctx.focus == Some(id);
        if focused {
            ctx.claim_keys(keys);
        }
        let ring = ctx.fade(id, RING_SLOT, focused && ctx.focus_visible, 1.0);
        (focused, ring)
    }

    /// Registers the widget for pointer and Tab focus unless disabled.
    fn interactive(&mut self, id: Id, node: u32) {
        if !self.disabled {
            self.ctx.widgets.push((id, node));
            self.focus_order(id, node);
        }
    }

    fn describe(&mut self, id: Id, node: u32, role: Role) -> &mut Access {
        let access = &mut self.ctx.access;
        access.push(Access::new(id, node, role));
        let last = access.len() - 1;
        &mut access[last]
    }

    fn text_of(&self, node: u32) -> Range<u32> {
        match &self.ctx.elements[node as usize] {
            Content::Text { text, .. } => text.clone(),
            _ => 0..0,
        }
    }

    /// Whether `target` is `id` or an inner widget from index `widgets`.
    fn within(&self, id: Id, widgets: usize, target: Option<Id>) -> bool {
        target.is_some_and(|t| t == id || self.ctx.widgets[widgets..].iter().any(|&(w, _)| w == t))
    }

    fn focus_order(&mut self, id: Id, node: u32) {
        self.ctx.focusables.push((id, node));
    }

    fn activated(&self, focused: bool) -> bool {
        focused && (self.ctx.input.keys.iter()).any(|k| matches!(k, Key::Space | Key::Enter))
    }

    /// Moves among `len` (> 0) choices with arrow keys, stopping at the ends; no selection goes
    /// to the first. Returns the choice and whether it changed.
    fn arrow_choice(
        &self,
        (back, forward): (Key, Key),
        mut current: Option<usize>,
        len: usize,
    ) -> (Option<usize>, bool) {
        let mut changed = false;
        for &key in &self.ctx.input.keys {
            let next = match current {
                _ if key != back && key != forward => continue,
                None => 0,
                Some(i) if key == back => i.saturating_sub(1),
                Some(i) => (i + 1).min(len - 1),
            };
            changed |= Some(next) != current;
            current = Some(next);
        }
        (current, changed)
    }

    /// Returns whether `key` was pressed while the widget of `response` had focus. For a
    /// [canvas](Self::canvas) that takes [`keys`](Canvas::keys), and for any widget with keys
    /// it does not handle itself.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Key, Rect};
    /// # let mut angle = 0_i32;
    /// # cpui::doctest::show(move |ui| {
    /// let dial = ui.canvas(40, 40).keys(&[Key::Left, Key::Right]).rounded(20).paint(|p| {
    ///     let color = p.theme().muted;
    ///     p.rounded(Rect::new(0.0, 0.0, 40.0, 40.0), 20.0, color);
    /// });
    /// if ui.key_pressed_on(&dial, Key::Right) {
    ///     angle += 15;
    /// }
    /// # });
    /// ```
    pub fn key_pressed_on(&self, response: &Response, key: Key) -> bool {
        response.focused
            && self.ctx.focus == Some(response.id)
            && self.ctx.input.keys.contains(&key)
    }

    /// The text the canvas of `response` receives: typed, pasted and composed with an input
    /// method. `None` unless it [takes text](Canvas::ime) and has focus.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Sizing;
    /// # let mut note = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// let editor = ui.canvas(Sizing::FILL, 20).ime().paint(|_| {});
    /// if let Some(ime) = ui.ime_on(&editor) {
    ///     note.push_str(ime.text());
    /// }
    /// # });
    /// ```
    pub fn ime_on(&self, response: &Response) -> Option<Ime<'_>> {
        let target = self.ctx.ime?;
        (response.focused && target.id == response.id).then_some(Ime {
            input: &self.ctx.input,
        })
    }

    /// This frame's input: the pointer, the keys pressed, whether Shift is held.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Key;
    /// # let mut step = 1;
    /// # cpui::doctest::show(move |ui| {
    /// // Ten times the step with Shift.
    /// let by = if ui.input().shift { 10 * step } else { step };
    /// # let _ = by;
    /// # });
    /// ```
    pub fn input(&self) -> &crate::input::Input {
        &self.ctx.input
    }

    /// Measures the logical width of text painted with the given font.
    pub fn measure_text(&self, font: crate::Font, text: &str) -> f32 {
        self.renderer.font_system().measure(font, text)
    }

    /// Shows the tooltip `text` once the pointer rests on the widget of `response`, as
    /// [`Element::tooltip`] does. Use it when the text depends on where the pointer is, such as
    /// the value under it in a chart.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let bar = ui.canvas(200, 20).paint(|_| {});
    /// if let Some((x, _)) = ui.pointer().filter(|_| bar.hovered()) {
    ///     let percent = ((x - bar.rect().x) / bar.rect().w * 100.0).round();
    ///     ui.tooltip(&bar, format_args!("{percent}%"));
    /// }
    /// # });
    /// ```
    pub fn tooltip(&mut self, response: &Response, text: impl Display) {
        let text = self.push_text(text);
        self.tooltip_range(response, text, None);
    }

    /// Returns whether `key` was pressed and not handled by the focused widget or an open popup.
    ///
    /// Text editing keys, button Space/Enter and popup Escape are excluded in any call order.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Key;
    /// # let mut searching = true;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.key_pressed(Key::Escape) {
    ///     searching = false;
    /// }
    /// # });
    /// ```
    pub fn key_pressed(&self, key: Key) -> bool {
        self.ctx.input.keys.contains(&key) && !self.ctx.key_claimed(key)
    }

    /// Returns whether `shortcut` was pressed and not handled by the focused widget or a popup.
    ///
    /// Excludes Command + A and plain characters in a text input and Enter on a button. Prefer
    /// [actions](crate::Action) for commands with buttons or menu items.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Shortcut;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.shortcut_pressed(Shortcut::command('s')) {
    ///     // Save.
    /// }
    /// # });
    /// ```
    pub fn shortcut_pressed(&self, shortcut: Shortcut) -> bool {
        self.ctx.input.shortcuts.contains(&shortcut) && !self.ctx.shortcut_claimed(shortcut)
    }

    /// Interaction from the previous frame's position and the input so far; disabled gets none.
    fn respond(&self, id: Id) -> Response {
        let ctx = &*self.ctx;
        let live = !self.disabled;
        Response {
            id,
            last_rect: ctx.full_rect_of(id).unwrap_or_default(),
            hovered: live && ctx.hot == Some(id),
            pressed: live && ctx.active == Some(id),
            clicked: live && ctx.clicked == Some(id),
            double_clicked: live && ctx.clicked == Some(id) && ctx.clicks == 2,
            secondary_clicked: live && ctx.secondary == Some(id),
            focused: live && ctx.focus == Some(id),
            ring: 0.0,
            changed: false,
            submitted: false,
        }
    }

    fn open(&mut self, style: Style, element: Content) -> u32 {
        let node = self.ctx.tree.open(style);
        self.ctx.elements.push(element);
        node
    }

    fn leaf(&mut self, style: Style, content: (f32, f32), element: Content) -> u32 {
        let node = self.ctx.tree.leaf(style, content);
        self.ctx.elements.push(element);
        debug_assert_eq!(self.ctx.elements.len(), self.ctx.tree.nodes.len());
        debug_assert_ne!(node, NONE);
        node
    }

    /// A single-line text leaf that does not shrink.
    fn text_leaf(&mut self, text: impl Display, size: f32, color: Color, bold: bool) -> u32 {
        let text = self.push_text(text);
        self.text_leaf_range(text, size, color, bold)
    }

    fn text_leaf_range(&mut self, text: Range<u32>, size: f32, color: Color, bold: bool) -> u32 {
        self.text_node(TextSpec {
            text,
            font: match bold {
                true => Font::ui(size).bold(),
                false => Font::ui(size),
            },
            color,
            wrap: false,
            shrink: false,
            align: Align::Start,
            width: Sizing::Fit,
        })
    }

    fn text_node(&mut self, spec: TextSpec) -> u32 {
        let TextSpec {
            ref text,
            font: face,
            wrap,
            shrink,
            ..
        } = spec;
        let s = &self.ctx.strings[text.start as usize..text.end as usize];
        let width = |s: &str| self.renderer.font_system().measure(face, s);
        let m = self.renderer.font_system().metrics(face);
        let line = (m.ascent + m.descent).ceil();
        // Minimum width: the widest unbreakable unit when wrapping, the ellipsis when truncating.
        let (content, min) = if wrap {
            let (w, min) = crate::wrap::measure(s, width);
            (w.ceil(), Some(min.ceil()))
        } else {
            (
                width(s).ceil(),
                shrink.then(|| width(crate::wrap::ELLIPSIS)),
            )
        };
        let style = Style::default().w(spec.width);
        let node = match min {
            Some(min) => (self.ctx.tree).wrap_leaf(style, (content, line), min),
            None => self.ctx.tree.leaf(style, (content, line)),
        };
        // First baseline, for baseline alignment.
        self.ctx
            .tree
            .set_baseline(node, crate::paint::baseline_in(&m, line));
        self.ctx.elements.push(Content::Text {
            text: spec.text,
            font: face,
            color: spec.color,
            wrap,
            lines: 0..0,
            ellipsis: false,
            align: spec.align,
            selection: 0..0,
        });
        node
    }

    pub(super) fn push_text(&mut self, text: impl Display) -> Range<u32> {
        let start = self.ctx.strings.len() as u32;
        let _ = write!(self.ctx.strings, "{text}");
        start..self.ctx.strings.len() as u32
    }

    fn measure(&self, range: Range<u32>, size: f32) -> f32 {
        let text = &self.ctx.strings[range.start as usize..range.end as usize];
        self.renderer
            .font_system()
            .measure(Font::ui(size), text)
            .ceil()
    }

    pub(super) fn line_height(&self, size: f32) -> f32 {
        let m = self.renderer.font_system().metrics(Font::ui(size));
        (m.ascent + m.descent).ceil()
    }
}
