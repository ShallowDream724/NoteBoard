use std::fmt::Display;
use std::ops::Range;

use super::collapsible::REVEAL;
use super::{Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::input::{Key, KeySet};
use crate::style::Style;

/// A tab bar, declared with [`Ui::tabs`].
///
/// # Examples
///
/// ```
/// # let mut page = 0;
/// # cpui::doctest::show(move |ui| {
/// ui.tabs(&mut page, &[(0, "General"), (1, "Advanced")]).disabled(true);
/// # });
/// ```
#[derive(Debug)]
pub struct Tabs<'v, V, T> {
    value: &'v mut V,
    tabs: &'v [(V, T)],
    line: bool,
}

impl<'a> Ui<'a> {
    /// A tab bar choosing one of `tabs`.
    ///
    /// The tab matching `value` is selected; clicking another sets `value`. While focused, Left and
    /// Right switch tabs, and Home and End go to the first and the last. Declare the page content
    /// after it.
    ///
    /// # Examples
    ///
    /// ```
    /// #[derive(PartialEq, Clone, Copy)]
    /// enum Page {
    ///     General,
    ///     Privacy,
    /// }
    /// # let mut page = Page::General;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tabs(&mut page, &[(Page::General, "General"), (Page::Privacy, "Privacy")]);
    /// match page {
    ///     Page::General => ui.text("General settings"),
    ///     Page::Privacy => ui.text("Privacy settings"),
    /// };
    /// # });
    /// ```
    pub fn tabs<'u, V: PartialEq + Clone, T: Display>(
        &'u mut self,
        value: &'u mut V,
        tabs: &'u [(V, T)],
    ) -> Element<'u, 'a, Tabs<'u, V, T>> {
        let tabs = Tabs {
            value,
            tabs,
            line: false,
        };
        Element::new(self, tabs)
    }
}

impl<V: PartialEq + Clone, T: Display> Element<'_, '_, Tabs<'_, V, T>> {
    /// The line variant, suited to page headers: no background, a line under the selected tab.
    ///
    /// The default is a raised card.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut page = 0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tabs(&mut page, &[(0, "Overview"), (1, "Activity"), (2, "Settings")]).line();
    /// # });
    /// ```
    pub fn line(self) -> Self {
        self.with(|t| t.line = true)
    }
}

impl<V: PartialEq + Clone, T: Display> Widget for Tabs<'_, V, T> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Tabs { value, tabs, line } = self;
        let id = ui.next_id(Kind::Tabs);
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        let keys = KeySet::of(&[Key::Left, Key::Right, Key::Home, Key::End]);
        let (focused, ring) = ui.take_focus(id, keys);
        let t = ui.ctx.theme;
        let mut current = tabs.iter().position(|(v, _)| v == value);
        if focused && !tabs.is_empty() {
            let changed;
            (current, changed) = ui.arrow_choice((Key::Left, Key::Right), current, tabs.len());
            response.changed |= changed;
            for &key in &ui.ctx.input.keys {
                let to = match key {
                    Key::Home => 0,
                    Key::End => tabs.len() - 1,
                    _ => continue,
                };
                response.changed |= current != Some(to);
                current = Some(to);
            }
        }
        // The tabs lie over one mark, which slides to the selected tab.
        let pad = if line { 0.0 } else { 3.0 };
        let style = Style::stack().h(t.control_height).p(pad);
        let style = if line {
            style.rounded(t.radius_sm)
        } else {
            style.bg(t.muted).rounded(t.radius)
        };
        let style = style.focus_ring(&t, ring).dimmed(&t, disabled);
        let node = ui.open(style, Content::Box);
        ui.interactive(id, node);
        let mut chosen = None;
        ui.nested(id, |ui| {
            // Where the selected tab was laid out, from the inside of the list.
            let at = current.and_then(|i| {
                let tab = ui.nested(id.with(("key", i)), |ui| ui.peek_id(Kind::Button));
                let (list, tab) = (ui.ctx.full_rect_of(id)?, ui.ctx.full_rect_of(tab)?);
                (tab.w > 0.0).then_some((tab.x - list.x - pad, tab.w, tab.h))
            });
            let slides = at.is_some();
            if let Some((x, w, h)) = at {
                let inset = if line { t.spacing * 1.5 } else { 0.0 };
                let x = ui.ctx.animate_length(id, 2, x + inset, REVEAL);
                let w = ui.ctx.animate_length(id, 3, w - 2.0 * inset, REVEAL);
                let mark = Style::default().w(w);
                let mark = if line {
                    let mark = mark.h(LINE).offset(x, h - LINE);
                    mark.bg(t.foreground).rounded(LINE / 2.0)
                } else {
                    let mark = mark.h(h).offset(x, 0);
                    mark.bg(t.surface).rounded(t.radius_sm).shadow(4, 1, t.shadow)
                };
                ui.leaf(mark, (0.0, 0.0), Content::Box);
            }
            ui.open(Style::row().h_fill().gap(4).items_stretch(), Content::Box);
            for (i, (_, label)) in tabs.iter().enumerate() {
                let text = ui.push_text(label);
                let look = (Some(i) == current, line, slides);
                if ui.key(i, |ui| tab(ui, text, look)).clicked {
                    chosen = Some(i);
                }
            }
            ui.ctx.tree.close();
        });
        ui.ctx.tree.close();
        if let Some(i) = chosen {
            response.changed |= Some(i) != current;
            current = Some(i);
        }
        if response.changed
            && let Some(i) = current
        {
            *value = tabs[i].0.clone();
        }
        ui.describe(id, node, accesskit::Role::TabList);
        response
    }
}

const LINE: f32 = 2.0;

/// One tab. Its own fill or line shows only until the list's mark `slides`: in the first frame,
/// before the tabs are laid out.
fn tab(ui: &mut Ui<'_>, text: Range<u32>, (active, line, slides): (bool, bool, bool)) -> Response {
    let id = ui.next_id(Kind::Button);
    let disabled = ui.disabled;
    let response = ui.respond(id);
    let t = ui.ctx.theme;
    let on = ui.ctx.animate(id, 0, if active { 1.0 } else { 0.0 });
    let hover = ui.ctx.animate(id, 1, if response.hovered { 1.0 } else { 0.0 });
    let mut style = Style::row().px(t.spacing * 1.5).center();
    if line {
        // Equal padding above the line keeps the text centered.
        style = Style::column().px(t.spacing * 1.5).pt(LINE).items_center();
    } else if !slides {
        style = style.rounded(t.radius_sm).bg(t.surface.alpha(on));
        if on > 0.0 {
            style = style.shadow(4, 1, t.shadow.alpha(t.shadow.a * on));
        }
    }
    let node = ui.open(style, Content::Box);
    if !disabled {
        ui.ctx.widgets.push((id, node));
    }
    let color = t.muted_foreground.mix(t.foreground, hover).mix(t.foreground, on);
    if line {
        ui.open(Style::row().h_fill().center(), Content::Box);
        ui.text_leaf_range(text.clone(), t.font_size, color, false);
        ui.ctx.tree.close();
        let shown = if slides { 0.0 } else { on };
        let mark = Style::default()
            .w_fill()
            .h(LINE)
            .bg(t.foreground.alpha(shown))
            .rounded(LINE / 2.0);
        ui.leaf(mark, (0.0, 0.0), Content::Box);
    } else {
        ui.text_leaf_range(text.clone(), t.font_size, color, false);
    }
    ui.ctx.tree.close();
    let access = ui.describe(id, node, accesskit::Role::Tab);
    (access.label, access.selected) = (text, Some(active));
    response
}
