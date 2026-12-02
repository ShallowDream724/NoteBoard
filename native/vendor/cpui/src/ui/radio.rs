use std::fmt::Display;
use std::ops::Range;

use super::{Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::id::Id;
use crate::input::{Key, KeySet};
use crate::style::Style;

/// The keys that move within a radio group, and with `ENDS` within a toggle group.
const ARROWS: KeySet = KeySet::of(&[Key::Up, Key::Down, Key::Left, Key::Right]);
const ENDS: KeySet = ARROWS.union(KeySet::of(&[Key::Home, Key::End]));

/// What a radio group knows of its radios, for arrow keys and its one Tab stop. Radios are
/// declared one by one, so it learns their order as they are, and moves by last pass's.
#[derive(Debug, Default)]
struct Group {
    /// The pass `items` belongs to.
    pass: u64,
    /// Enabled radios in declaration order, this pass so far and the previous one.
    items: Vec<Id>,
    last: Vec<Id>,
    /// An enabled radio was selected, this pass so far and the previous one.
    selected: bool,
    was_selected: bool,
    /// The radio the arrow keys moved to this pass, selected when declared.
    target: Option<Id>,
}

impl Ui<'_> {
    /// Moves focus among `items`, last pass's enabled members of a group, while one has it:
    /// arrows step back and forward, wrapping, and with `ends` Home and End go to the ends.
    /// Returns the item it moved to.
    pub(super) fn roving_focus(&mut self, items: &[Id], ends: bool) -> Option<Id> {
        let ctx = &mut *self.ctx;
        let mut at = items.iter().position(|&id| Some(id) == ctx.focus)?;
        ctx.claim_keys(if ends { ENDS } else { ARROWS });
        let (n, start) = (items.len(), at);
        for &key in &ctx.input.keys {
            at = match key {
                Key::Up | Key::Left => (at + n - 1) % n,
                Key::Down | Key::Right => (at + 1) % n,
                Key::Home if ends => 0,
                Key::End if ends => n - 1,
                _ => continue,
            };
        }
        if at == start {
            return None;
        }
        (ctx.focus, ctx.focus_visible, ctx.reveal_focus) = (Some(items[at]), true, true);
        Some(items[at])
    }
}

/// A radio button, declared with [`Ui::radio`].
///
/// # Examples
///
/// ```
/// # #[derive(PartialEq)]
/// # enum Size { Small, Large }
/// # let mut size = Size::Small;
/// # cpui::doctest::show(move |ui| {
/// ui.radio(&mut size, Size::Large, "Large").disabled(true);
/// # });
/// ```
#[derive(Debug)]
pub struct Radio<'v, V> {
    current: &'v mut V,
    value: V,
    text: Range<u32>,
}

impl<'a> Ui<'a> {
    /// A radio button that sets `current` to `value` when clicked, selected while they are equal.
    ///
    /// Buttons sharing `current` form a group, told apart by where `current` is stored, so keep
    /// it in one place across frames, such as a field of the app. The group is one Tab stop: the
    /// selected button, or the first without a selection. Up and Left select the previous
    /// button, Down and Right the next, wrapping at the ends and skipping disabled ones.
    ///
    /// # Examples
    ///
    /// ```
    /// #[derive(PartialEq, Clone, Copy)]
    /// enum Quality {
    ///     Low,
    ///     High,
    /// }
    /// # let mut quality = Quality::Low;
    /// # cpui::doctest::show(move |ui| {
    /// ui.radio(&mut quality, Quality::Low, "Low");
    /// ui.radio(&mut quality, Quality::High, "High");
    /// # });
    /// ```
    pub fn radio<'u, V: PartialEq>(
        &'u mut self,
        current: &'u mut V,
        value: V,
        text: impl Display,
    ) -> Element<'u, 'a, Radio<'u, V>> {
        let text = self.push_text(text);
        Element::new(
            self,
            Radio {
                current,
                value,
                text,
            },
        )
    }
}

impl<V: PartialEq> Widget for Radio<'_, V> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Radio);
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        // The type too, as a struct and its first field share an address.
        let address = std::ptr::from_ref::<V>(self.current).addr();
        let key = Id::ROOT.with(("radio-group", address, std::any::type_name::<V>()));
        let pass = ui.ctx.frames;
        let mut group = match ui.ctx.locals.remove(&key) {
            Some((kept, _)) => kept.downcast::<Group>().unwrap_or_default(),
            None => Box::default(),
        };
        // The group's first radio this pass handles the keys, before any target is declared.
        if group.pass != pass {
            group.pass = pass;
            std::mem::swap(&mut group.items, &mut group.last);
            group.items.clear();
            group.was_selected = std::mem::take(&mut group.selected);
            group.target = ui.roving_focus(&group.last, false);
        }
        let (focused, ring) = ui.take_focus(id, KeySet::ACTIVATE);
        let mut selected = *self.current == self.value;
        let target = group.target == Some(id) && !disabled;
        if (response.clicked || ui.activated(focused) || target) && !selected {
            *self.current = self.value;
            (selected, response.changed) = (true, true);
        }
        let theme = ui.ctx.theme;
        let on = ui.ctx.animate(id, 0, if selected { 1.0 } else { 0.0 });
        let hover = ui.ctx.fade(id, 1, response.hovered && !disabled, 1.0);
        let size = theme.font_size + 2.0;
        let style = Style::row().gap(8).dimmed(&theme, disabled);
        let node = ui.open(style, Content::Box);
        if !disabled {
            ui.ctx.widgets.push((id, node));
            let first = !group.was_selected && group.target.is_none() && group.items.is_empty();
            if focused || selected || first {
                ui.focus_order(id, node);
            }
            group.items.push(id);
            group.selected |= selected;
        }
        ui.ctx.locals.insert(key, (group as Box<dyn std::any::Any>, pass));
        ui.leaf(
            // The ring goes around the circle, not the label.
            Style::default().w(size).h(size).rounded(size / 2.0).focus_ring(&theme, ring),
            (0.0, 0.0),
            Content::Radio { on, hover },
        );
        ui.text_leaf_range(self.text.clone(), theme.font_size, theme.foreground, false);
        ui.ctx.tree.close();
        let access = ui.describe(id, node, accesskit::Role::RadioButton);
        (access.label, access.toggled) = (self.text, Some(selected));
        access.disabled = disabled;
        response
    }
}
