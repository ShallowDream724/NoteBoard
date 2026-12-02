//! Combobox: a select whose field is a text input that filters the options.

use std::fmt::Display;
use std::ops::Range;

use super::collapsible::REVEAL;
use super::menu::check_mark;
use super::select::{CHEVRON, chevron, widest};
use super::{Element, IconName, Kind, Response, Size, Ui, Widget};
use crate::element::Content;
use crate::input::{Key, KeySet};
use crate::layout::Place;
use crate::style::{Sizing, Style};

/// Maximum list height in logical pixels; more scrolls.
const LIST_MAX: f32 = 240.0;
/// Padding around the list, in logical pixels.
const PAD: f32 = 4.0;
/// Space between chosen options, and around them in the field, in logical pixels.
const CHIP_GAP: f32 = 4.0;
/// The least width the text takes beside the chosen options before it wraps under them.
const INPUT_MIN: f32 = 48.0;
/// Width of a field of several options, unless set.
const MULTI_WIDTH: f32 = 240.0;

/// A combobox, declared with [`Ui::combobox`] or [`Ui::multi_combobox`] and set up through
/// [`Element`].
///
/// # Examples
///
/// ```
/// # let mut city = "";
/// # cpui::doctest::show(move |ui| {
/// let cities = [("ber", "Berlin"), ("lis", "Lisbon"), ("osl", "Oslo")];
/// ui.combobox(&mut city, &cities).placeholder("Select a city").w(200);
/// # });
/// ```
#[derive(Debug)]
pub struct Combobox<'v, V, T> {
    value: Chosen<'v, V>,
    options: &'v [(V, T)],
    placeholder: Range<u32>,
    width: Option<Sizing>,
    size: Size,
}

/// What the application keeps: one value, or several in the order they were chosen.
#[derive(Debug)]
enum Chosen<'v, V> {
    One(&'v mut V),
    Many(&'v mut Vec<V>),
}

#[derive(Debug, Default)]
struct State {
    /// The text in the field: what the user typed, or the chosen option until they type.
    query: String,
    /// The user typed since the list opened, and the text filters the options.
    typed: bool,
    /// Highlighted index among the matches.
    active: usize,
    /// Last pointer position: the highlight follows the pointer only when it moves.
    pointer: Option<(f32, f32)>,
    /// The highlight still needs scrolling into view.
    reveal: bool,
    /// The matching options as (option index, text), and the lowercase query and option text
    /// they are found with: kept between frames so that filtering does not allocate.
    matches: Vec<(usize, Range<u32>)>,
    needle: String,
    lower: String,
}

impl<'a> Ui<'a> {
    /// A select you can type in. The field shows the option whose value equals `value`; clicking
    /// it, or typing in it, lists the options under it, and what is typed filters them,
    /// ignoring case. Up and Down move through the matches, Enter chooses one, and Escape closes
    /// the list and puts the chosen option back in the field.
    ///
    /// Each option is a value and the text shown for it. When no option equals `value`, the
    /// [placeholder](Element::placeholder) is shown.
    ///
    /// Prefer [`Ui::select`] for a handful of options.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut zone = "utc";
    /// # cpui::doctest::show(move |ui| {
    /// let zones = [("utc", "UTC"), ("cet", "Central European Time"), ("jst", "Japan Standard Time")];
    /// if ui.combobox(&mut zone, &zones).changed() {
    ///     // Apply the time zone.
    /// }
    /// # });
    /// ```
    pub fn combobox<'u, V: PartialEq + Clone, T: Display>(
        &'u mut self,
        value: &'u mut V,
        options: &'u [(V, T)],
    ) -> Element<'u, 'a, Combobox<'u, V, T>> {
        self.combobox_of(Chosen::One(value), options)
    }

    /// A combobox for several options. The chosen ones are shown in the field, each with a
    /// button that removes it, and `values` holds their values in the order they were chosen.
    /// Choosing an option again removes it, the list stays open, and Backspace in the empty
    /// field removes the last one.
    ///
    /// The field is 240 wide unless you set a [width](Element::w), and grows taller as the
    /// options wrap.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut tags = vec!["bug"];
    /// # cpui::doctest::show(move |ui| {
    /// let all = [("bug", "Bug"), ("docs", "Documentation"), ("perf", "Performance")];
    /// if ui.multi_combobox(&mut tags, &all).placeholder("Add labels").changed() {
    ///     // Save the labels.
    /// }
    /// # });
    /// ```
    pub fn multi_combobox<'u, V: PartialEq + Clone, T: Display>(
        &'u mut self,
        values: &'u mut Vec<V>,
        options: &'u [(V, T)],
    ) -> Element<'u, 'a, Combobox<'u, V, T>> {
        self.combobox_of(Chosen::Many(values), options)
    }

    fn combobox_of<'u, V: PartialEq + Clone, T: Display>(
        &'u mut self,
        value: Chosen<'u, V>,
        options: &'u [(V, T)],
    ) -> Element<'u, 'a, Combobox<'u, V, T>> {
        let combobox = Combobox {
            value,
            options,
            placeholder: 0..0,
            width: None,
            size: Size::Medium,
        };
        Element::new(self, combobox)
    }
}

impl<V: PartialEq + Clone, T: Display> Element<'_, '_, Combobox<'_, V, T>> {
    /// The text shown while nothing is chosen and nothing is typed.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut language = None;
    /// # cpui::doctest::show(move |ui| {
    /// let languages = [(Some("en"), "English"), (Some("fr"), "French")];
    /// ui.combobox(&mut language, &languages).placeholder("Select a language");
    /// # });
    /// ```
    pub fn placeholder(mut self, text: impl Display) -> Self {
        let range = self.ui.push_text(text);
        self.spec().placeholder = range;
        self
    }

    /// The width; a plain length is a fixed width. By default a combobox for one option is as
    /// wide as its longest option.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut font = "sans";
    /// # cpui::doctest::show(move |ui| {
    /// ui.combobox(&mut font, &[("sans", "Sans-serif"), ("mono", "Monospace")]).w(220);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|s| s.width = Some(width))
    }

    /// Takes the remaining width.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut font = "sans";
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).children(|ui| {
    ///     ui.combobox(&mut font, &[("sans", "Sans-serif"), ("mono", "Monospace")]).w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    /// The small size.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut unit = "cm";
    /// # cpui::doctest::show(move |ui| {
    /// ui.combobox(&mut unit, &[("cm", "Centimeters"), ("in", "Inches")]).small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|s| s.size = Size::Small)
    }

    /// The large size.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut unit = "cm";
    /// # cpui::doctest::show(move |ui| {
    /// ui.combobox(&mut unit, &[("cm", "Centimeters"), ("in", "Inches")]).large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|s| s.size = Size::Large)
    }
}

impl<V: PartialEq + Clone, T: Display> Widget for Combobox<'_, V, T> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Combobox {
            mut value,
            options,
            placeholder,
            width,
            size,
        } = self;
        let id = ui.next_id(Kind::Select);
        let (t, disabled, frame) = (ui.ctx.theme, ui.disabled, ui.ctx.frames);
        let mut response = ui.respond(id);
        // The chosen options, measured apart from the field, whose height eases after theirs.
        let chosen_box = id.with("chosen");
        let inside = ui.respond(chosen_box);
        response.clicked |= inside.clicked;
        response.hovered |= inside.hovered;
        let anchor = response.last_rect;
        let input = ui.nested(id, |ui| ui.peek_id(Kind::Input));
        let overlay = ui.peek_id(Kind::Overlay);
        let multiple = matches!(value, Chosen::Many(_));
        let mut state = ui.local_mut((id, "combobox"), State::default, std::mem::take);
        if disabled {
            ui.ctx.popups.remove(&id);
        }
        let mut open = ui.ctx.popups.contains_key(&id);

        // A press on the field or the list keeps the text focused: the list stays open, and
        // typing goes on.
        let ctx = &mut *ui.ctx;
        let on_field = ctx.input.pointer.is_some_and(|(x, y)| anchor.contains(x, y));
        let pressed = ctx.input.pressed && !disabled;
        if pressed && ((on_field && ctx.hot.is_some()) || (open && ctx.press_inside(overlay))) {
            (ctx.focus, ctx.focus_claimed) = (Some(input), true);
        }
        let focused = ctx.focus == Some(input) && !disabled;

        // The field outside the text shows and hides the list; the text and typing show it.
        let mut opened = false;
        if !disabled && response.clicked {
            (open, opened) = (!open, !open);
        } else if !disabled && !open && ui.respond(input).clicked {
            (open, opened) = (true, true);
        }
        if open && !opened && (ui.dismissed(overlay, anchor) || !focused) {
            open = false;
        }

        // Case-insensitive filter, once the user types.
        let mut matches = std::mem::take(&mut state.matches);
        matches.clear();
        state.needle.clear();
        if state.typed {
            state.needle.extend(state.query.chars().flat_map(char::to_lowercase));
        }
        for (i, (_, label)) in options.iter().enumerate() {
            let range = ui.push_text(label);
            let text = &ui.ctx.strings[range.start as usize..range.end as usize];
            if !state.needle.is_empty() {
                state.lower.clear();
                state.lower.extend(text.chars().flat_map(char::to_lowercase));
                if !state.lower.contains(state.needle.as_str()) {
                    continue;
                }
            }
            matches.push((i, range));
        }
        let last = matches.len().saturating_sub(1);
        state.active = state.active.min(last);

        // Arrows and Enter are handled here: the input would move its caret on Up and Down.
        let mut chosen = None;
        if focused {
            let keys = [Key::Up, Key::Down, Key::Enter];
            let taken = if open { &keys[..] } else { &keys[..2] };
            for &key in &ui.ctx.input.keys {
                match key {
                    Key::Up | Key::Down if !open => (open, opened) = (true, true),
                    Key::Down => state.active = (state.active + 1).min(last),
                    Key::Up => state.active = state.active.saturating_sub(1),
                    Key::Enter if open => chosen = matches.get(state.active).map(|m| m.0),
                    // Backspace with nothing typed removes the last chosen option.
                    Key::Backspace if state.query.is_empty() => {
                        if let Chosen::Many(values) = &mut value {
                            response.changed |= values.pop().is_some();
                        }
                        continue;
                    }
                    _ => continue,
                }
                state.reveal = true;
            }
            ui.ctx.input.keys.retain(|key| !taken.contains(key));
            ui.ctx.claim_keys(KeySet::of(taken));
        }
        if opened {
            let first = match &value {
                Chosen::One(v) => options.iter().position(|(o, _)| o == *v),
                Chosen::Many(values) => options.iter().position(|(o, _)| values.contains(o)),
            };
            (state.active, state.reveal, state.typed) = (first.unwrap_or(0), true, false);
            // Typing replaces the chosen option's text.
            (ui.ctx.focus, ui.ctx.tabbed) = (Some(input), Some(input));
        }

        // The field.
        let (px, gap, font) = (size.padding(&t) * 12.0 / 14.0, 8.0, size.font(&t));
        let height = size.height(&t);
        let width = width.unwrap_or_else(|| {
            if multiple {
                return Sizing::Fixed(MULTI_WIDTH);
            }
            let widest = widest(ui, id, options.iter().map(|(_, l)| l), font);
            let widest = widest.max(ui.measure(placeholder.clone(), font));
            // The caret, the gap, the arrow and a 1 px border on each side.
            Sizing::Fixed(widest + 2.0 * px + gap + CHEVRON.0 + 4.0)
        });
        // Chosen options sit as close to the border on the left as above and below.
        let chips = matches!(&value, Chosen::Many(values) if !values.is_empty());
        let hovered = response.hovered || ui.respond(input).hovered;
        let hover = ui.ctx.animate(id, 0, if hovered { 1.0 } else { 0.0 });
        let ring = ui.ctx.animate(id, 1, if focused { 1.0 } else { 0.0 });
        // As the chosen options wrap onto another line the field grows smoothly, not at once.
        let natural = ui.ctx.full_rect_of(chosen_box).map(|r| r.h.max(height));
        let eased = natural.map(|h| (h, ui.ctx.animate_length(id, 2, h, REVEAL)));
        // Always the eased height once it is known: the frame an option is added draws the old
        // height, and the next ones ease to the new.
        let sized = match eased {
            Some((natural, shown)) if shown != natural => Style::row().h(shown).overflow_hidden(),
            Some((natural, _)) => Style::row().h(natural),
            None => Style::row().min_h(height),
        };
        let style = sized
            .w(width)
            .gap(gap)
            .pl(if chips { CHIP_GAP } else { px })
            .pr(px)
            .bg(t.surface)
            .field_frame(&t, (hover, ring, ring), ui.invalid)
            .rounded(t.radius)
            .dimmed(&t, disabled);
        let node = ui.open(style, Content::Box);
        if !disabled {
            ui.ctx.widgets.push((id, node));
        }
        // Until the user types, the field of one option shows the chosen one.
        if !state.typed || !open {
            state.typed = false;
            let label = match &value {
                Chosen::One(v) => options.iter().find(|(o, _)| o == *v).map(|(_, label)| label),
                Chosen::Many(_) => None,
            };
            let shown = label.map_or(0..0, |label| ui.push_text(label));
            let shown = &ui.ctx.strings[shown.start as usize..shown.end as usize];
            if state.query != shown {
                state.query.clear();
                state.query.push_str(shown);
            }
        }
        let mut removed = None;
        let typed = ui.nested(id, |ui| {
            let mut field = None;
            if let Chosen::Many(values) = &value {
                // Chosen options and the text wrap together, a little inside the border.
                let chip = height - 2.0 - 2.0 * CHIP_GAP;
                let wrap = Style::row().flex_wrap().w_fill().gap(CHIP_GAP).py(CHIP_GAP);
                let wrap = ui.open(wrap, Content::Box);
                if !ui.disabled {
                    ui.ctx.widgets.push((chosen_box, wrap));
                }
                for (n, v) in values.iter().enumerate() {
                    if let Some((_, label)) = options.iter().find(|(o, _)| o == v) {
                        let label = ui.push_text(label);
                        if ui.key(n, |ui| chip_of(ui, label, (chip, font))) {
                            removed = Some(n);
                        }
                    }
                }
                // Text being typed has room of its own; an empty field at rest takes no line.
                let resting = !focused && state.query.is_empty() && !values.is_empty();
                let room = if resting { 1.0 } else { INPUT_MIN };
                field = Some(Style::row().w_fill().min_w(room).h(chip));
            }
            if let Some(style) = field {
                ui.open(style, Content::Box);
            }
            let mut text = ui.text_input(&mut state.query).bare().w_fill();
            text = match size {
                Size::Small => text.small(),
                Size::Medium => text,
                Size::Large => text.large(),
            };
            let none = match &value {
                Chosen::One(_) => true,
                Chosen::Many(values) => values.is_empty(),
            };
            if none {
                text = text.placeholder_range(placeholder.clone());
            }
            let typed = text.changed();
            if field.is_some() {
                ui.ctx.tree.close();
                ui.ctx.tree.close();
            }
            chevron(ui);
            typed
        });
        ui.ctx.tree.close();
        if let (Some(n), Chosen::Many(values)) = (removed, &mut value) {
            values.remove(n);
            response.changed = true;
        }
        if typed {
            // The matches changed: show them, from the first.
            (state.typed, state.active, state.reveal) = (true, 0, true);
            open = true;
        }

        if open {
            let (pointer, moved);
            (pointer, moved) = (ui.ctx.input.pointer, ui.ctx.input.pointer != state.pointer);
            state.pointer = pointer;
            let is_chosen = |i: usize| match &value {
                Chosen::One(v) => options[i].0 == **v,
                Chosen::Many(values) => values.contains(&options[i].0),
            };
            let clicked = panel(ui, anchor, &matches, &mut state, moved, is_chosen);
            chosen = chosen.or(clicked);
        }
        if let Some(i) = chosen {
            let option = &options[i].0;
            match &mut value {
                Chosen::One(v) => {
                    response.changed |= **v != *option;
                    **v = option.clone();
                    // The list closes, and the field shows the choice.
                    open = false;
                    ui.ctx.tabbed = Some(input);
                }
                Chosen::Many(values) => {
                    // Choosing again removes it; the list stays for the next one.
                    match values.iter().position(|v| v == option) {
                        Some(at) => drop(values.remove(at)),
                        None => values.push(option.clone()),
                    }
                    response.changed = true;
                    state.query.clear();
                }
            }
            state.typed = false;
            ui.ctx.relayout = true;
        }
        match open {
            true => drop(ui.ctx.popups.insert(id, frame)),
            false => drop(ui.ctx.popups.remove(&id)),
        }
        // The input is the combobox to assistive technology.
        if let Some(access) = ui.ctx.access.iter_mut().rev().find(|a| a.id == input) {
            access.expanded = Some(open);
        }
        state.matches = matches;
        ui.local_mut((id, "combobox"), State::default, |kept| *kept = state);
        response
    }
}

/// A chosen option in the field, `height` tall, with a button to remove it. Returns whether the
/// button was clicked.
fn chip_of(ui: &mut Ui<'_>, label: Range<u32>, (height, font): (f32, f32)) -> bool {
    let id = ui.next_id(Kind::Button);
    let response = ui.respond(id);
    let (t, disabled) = (ui.ctx.theme, ui.disabled);
    let style = Style::row().h(height).pl(6).pr(4).gap(2).bg(t.muted).rounded(t.radius_sm);
    ui.open(style, Content::Box);
    ui.text_leaf_range(label.clone(), font - 1.0, t.foreground, false);
    let color = if response.hovered {
        t.foreground
    } else {
        t.muted_foreground
    };
    let button = ui.icon_leaf(IconName::Close, font - 2.0, color);
    if !disabled {
        ui.ctx.widgets.push((id, button));
        if response.hovered {
            ui.ctx.cursor = crate::CursorIcon::Pointer;
        }
    }
    ui.ctx.tree.close();
    let clear = ui.push_text(ui.ctx.locale().clear);
    let access = ui.describe(id, button, accesskit::Role::Button);
    (access.label, access.description, access.disabled) = (clear, label, disabled);
    response.clicked && !disabled
}

/// The matching options under the field. Returns the option clicked this frame.
fn panel(
    ui: &mut Ui<'_>,
    anchor: crate::Rect,
    matches: &[(usize, Range<u32>)],
    state: &mut State,
    moved: bool,
    is_chosen: impl Fn(usize) -> bool,
) -> Option<usize> {
    let t = ui.ctx.theme;
    let locale = ui.ctx.locale;
    let mut chosen = None;
    let style = ui.panel_style(0.0).gap(0).w(anchor.w).rounded(t.radius);
    // An option is a row tall, or its text's line if taller.
    let height = t.row_height.max(ui.line_height(t.font_size));
    let (_, overlay, node) = ui.float_layer(Place::Below(anchor), style, true, |ui| {
        let list = ui.peek_id(Kind::Scroll);
        if state.reveal
            && let Some(scroll) = ui.ctx.scroll.get_mut(&list)
            && scroll.viewport > 0.0
        {
            let top = state.active as f32 * height;
            let lowest = top + height + 2.0 * PAD - scroll.viewport;
            scroll.offset = scroll.offset.min(top).max(lowest).max(0.0);
            state.reveal = false;
        }
        let area = Style::column().w_fill().max_h(LIST_MAX).p(PAD).gap(0);
        ui.scroll_area(area, |ui| {
            if matches.is_empty() {
                ui.open(Style::row().w_fill().py(12).center(), Content::Box);
                ui.text(locale.no_results).text_sm().muted();
                ui.ctx.tree.close();
            }
            let mut rows = ui.begin_culled(list.with("rows"), height);
            for (n, (i, text)) in matches.iter().enumerate() {
                if !ui.culled_row(&mut rows, n == state.active) {
                    continue;
                }
                let row = ui.key(*i, |ui| {
                    option(ui, text.clone(), is_chosen(*i), n == state.active)
                });
                ui.set_position(n);
                if row.clicked {
                    chosen = Some(*i);
                }
                if row.hovered && moved {
                    state.active = n;
                }
            }
            ui.end_culled(rows);
        });
    });
    ui.describe(overlay, node, accesskit::Role::ListBox);
    ui.set_size(matches.len());
    chosen
}

fn option(ui: &mut Ui<'_>, text: Range<u32>, selected: bool, active: bool) -> Response {
    let id = ui.next_id(Kind::Button);
    let response = ui.respond(id);
    let t = ui.ctx.theme;
    let lit = ui.ctx.animate(id, 0, if active { 1.0 } else { 0.0 });
    let style = Style::item(&t, lit);
    let node = ui.open(style, Content::Box);
    ui.ctx.widgets.push((id, node));
    ui.text_leaf_range(text.clone(), t.font_size, t.foreground, false);
    ui.nested(id, |ui| {
        ui.spacer();
        if selected {
            check_mark(ui);
        }
    });
    ui.ctx.tree.close();
    let access = ui.describe(id, node, accesskit::Role::ListBoxOption);
    (access.label, access.selected) = (text, Some(selected));
    response
}
