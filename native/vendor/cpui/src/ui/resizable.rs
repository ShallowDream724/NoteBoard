//! Split panes with a draggable divider.

use super::{Kind, Ui};
use crate::Color;
use crate::element::Content;
use crate::id::Id;
use crate::input::{CursorIcon, Key, KeySet};
use crate::style::{Length, Style};

/// A 1 px line with 2 px of grab area on each side.
const HANDLE: f32 = 5.0;

/// Distance per arrow key press, also for table column handles.
pub(super) const STEP: f32 = 16.0;

/// Two panes with a draggable divider, created by [`Ui::resizable`].
///
/// Declare [`first`](Resizable::first), then [`second`](ResizableSecond::second). One pane has the
/// size the app keeps, the first unless [`size_second`](Resizable::size_second), and the other
/// takes the rest. Splits nest, for layouts of more panes.
///
/// # Examples
///
/// ```
/// # let mut sidebar = 200.0;
/// # cpui::doctest::show(move |ui| {
/// ui.resizable(&mut sidebar)
///     .min(120)
///     .max(360)
///     .first(|ui| {
///         ui.text("Folders");
///     })
///     .second(|ui| {
///         ui.text("Files");
///     });
/// # });
/// ```
#[must_use = "a split is declared by `first` and then `second`"]
pub struct Resizable<'u, 'a> {
    ui: &'u mut Ui<'a>,
    size: &'u mut f32,
    vertical: bool,
    min: f32,
    max: f32,
    min_rest: Option<f32>,
    sized_second: bool,
    divider: Option<Divider>,
}

#[derive(Clone, Copy)]
struct Divider {
    width: f32,
    target: f32,
    color: Color,
    active: Color,
    radius: f32,
    inset: f32,
}

struct DividerPlacement {
    handle: Id,
    vertical: bool,
    appearance: Divider,
    edge: f32,
    glow: f32,
    ring: f32,
    min: f32,
    max: f32,
    disabled: bool,
}

/// A [`Resizable`] whose first pane is declared.
///
/// # Examples
///
/// ```
/// # let mut top = 120.0;
/// # cpui::doctest::show(move |ui| {
/// let rest = ui.resizable(&mut top).vertical().first(|ui| {
///     ui.text("Editor");
/// });
/// rest.second(|ui| {
///     ui.text("Output");
/// });
/// # });
/// ```
#[must_use = "declare the second pane with `second`"]
pub struct ResizableSecond<'u, 'a> {
    ui: &'u mut Ui<'a>,
    id: Id,
    pane: Style,
    divider: Option<DividerPlacement>,
}

impl<'a> Ui<'a> {
    /// Two panes side by side with a draggable divider.
    ///
    /// `size` is the first pane's width in logical pixels, written back while dragging. The split
    /// fills its space and the second pane takes the rest;
    /// [`size_second`](Resizable::size_second) turns the two around.
    ///
    /// The divider takes the focus, showing the focus ring when reached from the keyboard. Arrow
    /// keys move it, and Home and End go to the [`min`](Resizable::min) and
    /// [`max`](Resizable::max) limits.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar)
    ///     .first(|ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .second(|ui| {
    ///         ui.text("Content");
    ///     });
    /// # });
    /// ```
    pub fn resizable<'u>(&'u mut self, size: &'u mut f32) -> Resizable<'u, 'a> {
        Resizable {
            ui: self,
            size,
            vertical: false,
            min: 0.0,
            max: f32::INFINITY,
            min_rest: None,
            sized_second: false,
            divider: None,
        }
    }
}

impl<'u, 'a> Resizable<'u, 'a> {
    /// Stacks the panes, first on top. `size` is then a height.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut top = 160.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut top)
    ///     .vertical()
    ///     .first(|ui| {
    ///         ui.text("Editor");
    ///     })
    ///     .second(|ui| {
    ///         ui.text("Output");
    ///     });
    /// # });
    /// ```
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Makes `size` the second pane's, with the first taking the rest, as for an inspector on the
    /// right or a terminal below. [`min`](Resizable::min) and [`max`](Resizable::max) are then
    /// the second pane's too.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut inspector = 240.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut inspector)
    ///     .size_second()
    ///     .first(|ui| {
    ///         ui.text("Document");
    ///     })
    ///     .second(|ui| {
    ///         ui.text("Inspector");
    ///     });
    /// # });
    /// ```
    pub fn size_second(mut self) -> Self {
        self.sized_second = true;
        self
    }

    /// The smallest size of the pane `size` is of. The other keeps at least the same, unless
    /// [`min_rest`](Resizable::min_rest) says otherwise.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar).min(120).first(|_| {}).second(|_| {});
    /// # });
    /// ```
    pub fn min(mut self, size: impl Length) -> Self {
        self.min = size.px();
        self
    }

    /// The largest size of the pane `size` is of.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar).max(360).first(|_| {}).second(|_| {});
    /// # });
    /// ```
    pub fn max(mut self, size: impl Length) -> Self {
        self.max = size.px();
        self
    }

    /// The smallest size of the pane that takes the rest, where it differs from
    /// [`min`](Resizable::min): an editor beside a narrow sidebar, or a side holding a split of
    /// its own, which needs both its minimums and its divider, 5 logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar).min(120).min_rest(320).first(|_| {}).second(|_| {});
    /// # });
    /// ```
    pub fn min_rest(mut self, size: impl Length) -> Self {
        self.min_rest = Some(size.px());
        self
    }

    /// Sets the visible divider width, pointer target width, and normal and active colors.
    /// The pointer target is centered over the divider and can overlap the adjacent panes.
    pub fn divider(mut self, width: f32, target: f32, color: Color, active: Color) -> Self {
        let width = width.max(1.0);
        self.divider = Some(Divider {
            width,
            target: target.max(width),
            color,
            active,
            radius: 0.0,
            inset: 0.0,
        });
        self
    }

    /// Declares the first pane, a clipping column, followed by the divider.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar)
    ///     .first(|ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .second(|_| {});
    /// # });
    /// ```
    pub fn first(self, f: impl FnOnce(&mut Ui<'a>)) -> ResizableSecond<'u, 'a> {
        let Resizable {
            ui,
            size,
            vertical,
            min,
            max,
            min_rest,
            sized_second,
            divider,
        } = self;
        let id = ui.next_id(Kind::Container);
        let handle = id.with("handle");
        let disabled = ui.disabled;
        let theme = ui.ctx.theme;
        let divider = divider.unwrap_or(Divider {
            width: HANDLE,
            target: HANDLE,
            color: theme.border,
            active: theme.accent,
            radius: theme.radius_sm,
            inset: 2.0,
        });
        let overlap = (divider.target - divider.width) / 2.0;
        let whole = ui.ctx.full_rect_of(id);
        // The maximum also leaves the other pane its minimum.
        let extent = whole.map(|r| if vertical { r.h } else { r.w });
        let room = extent.map_or(f32::INFINITY, |e| e - divider.width - min_rest.unwrap_or(min));
        let limit = max.min(room).max(min);
        let response = ui.respond(handle);
        let keys = [
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Home,
            Key::End,
        ];
        let (focused, ring) = ui.take_focus(handle, KeySet::of(&keys));
        let mut value = *size;
        // Arrows move the divider, which away from the sized pane grows it.
        let step = if sized_second { -STEP } else { STEP };
        if focused {
            for &key in ui.ctx.input.widget_keys() {
                // Steps from where the divider is shown, not from a size beyond the limits.
                value = match key {
                    Key::Left | Key::Up => value.clamp(min, limit) - step,
                    Key::Right | Key::Down => value.clamp(min, limit) + step,
                    Key::Home => min,
                    Key::End if limit.is_finite() => limit,
                    _ => continue,
                };
            }
        }
        if let (Some((x, y)), Some(r), Some(extent)) = (ui.ctx.input.pointer, whole, extent) {
            let along = if vertical { y - r.y } else { x - r.x };
            // Where on the divider it was grabbed, so that it does not jump to the pointer.
            if ui.ctx.input.pressed && ui.ctx.hot == Some(handle) {
                let at = response.last_rect;
                let grab = if vertical { y - at.y } else { x - at.x } - overlap;
                ui.local_mut((id, "grab"), || grab, |kept| *kept = grab);
            }
            if response.pressed {
                let edge = along - ui.local((id, "grab"), || divider.width / 2.0);
                value = match sized_second {
                    true => extent - divider.width - edge,
                    false => edge,
                };
            }
        }
        if !disabled {
            ui.ctx.grabbers.push(handle);
            if response.hovered || response.pressed {
                let cursor = if vertical {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ResizeHorizontal
                };
                if response.pressed {
                    ui.set_drag_cursor(cursor);
                }
                ui.set_cursor(cursor);
            }
        }
        // Write only user moves; fitting a smaller window affects display, not the caller's value.
        if value != *size {
            *size = value.clamp(min, limit);
        }
        let shown = size.clamp(min, limit);

        let outer = if vertical {
            Style::column()
        } else {
            Style::row()
        };
        let node = ui.open(Style::stack().fill(), Content::Box);
        ui.ctx.widgets.push((id, node));
        ui.open(outer.fill(), Content::Box);
        ui.open(
            pane(vertical, (!sized_second).then_some(shown)),
            Content::Box,
        );
        ui.nested(id.with("first"), f);
        ui.ctx.tree.close();

        let active = response.hovered || response.pressed || ring > 0.0;
        let glow = ui.ctx.animate(handle, 0, if active { 1.0 } else { 0.0 });
        let space = if vertical {
            Style::column().w_fill().h(divider.width)
        } else {
            Style::row().h_fill().w(divider.width)
        };
        let slot = ui.leaf(space, (0.0, 0.0), Content::Box);
        if !disabled {
            ui.focus_order(handle, slot);
        }
        ResizableSecond {
            ui,
            id,
            pane: pane(vertical, sized_second.then_some(shown)),
            divider: Some(DividerPlacement {
                handle,
                vertical,
                appearance: divider,
                edge: if sized_second { extent.unwrap_or(shown) - divider.width - shown } else { shown },
                glow,
                ring,
                min,
                max: if limit.is_finite() { limit } else { shown },
                disabled,
            }),
        }
    }
}

impl<'a> ResizableSecond<'_, 'a> {
    /// Declares the second pane and returns the result of `f`.
    ///
    /// The pane is a clipping column taking the remaining space, or as large as `size` after
    /// [`Resizable::size_second`].
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// let rows = ui.resizable(&mut sidebar).first(|_| {}).second(|ui| {
    ///     ui.text("Content");
    ///     3
    /// });
    /// assert_eq!(rows, 3);
    /// # });
    /// ```
    pub fn second<R>(mut self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        self.ui.open(self.pane, Content::Box);
        let result = self.ui.nested(self.id.with("second"), f);
        self.ui.ctx.tree.close();
        self.close();
        result
    }

    fn close(&mut self) {
        let Some(divider) = self.divider.take() else {
            return;
        };
        let ui = &mut self.ui;
        ui.ctx.tree.close();
        let Divider {
            width,
            target,
            color,
            active,
            radius,
            inset,
        } = divider.appearance;
        let overlap = (target - width) / 2.0;
        let offset = divider.edge - overlap;
        let pad = overlap + inset;
        let bar = if divider.vertical {
            Style::column()
                .w_fill()
                .h(target)
                .offset(0.0, offset)
                .py(pad)
        } else {
            Style::row().h_fill().w(target).offset(offset, 0.0).px(pad)
        };
        let bar_node = ui.open(bar, Content::Box);
        if !divider.disabled {
            ui.ctx.widgets.push((divider.handle, bar_node));
        }
        let theme = ui.ctx.theme;
        let line = Style::default()
            .fill()
            .rounded(radius)
            .bg(color.mix(active, divider.glow))
            .focus_ring(&theme, divider.ring);
        ui.leaf(line, (0.0, 0.0), Content::Box);
        ui.ctx.tree.close();
        ui.ctx.tree.close();
        let access = ui.describe(divider.handle, bar_node, accesskit::Role::Splitter);
        access.numeric = Some((
            f64::from(divider.edge),
            f64::from(divider.min),
            f64::from(divider.max),
            Some(f64::from(STEP)),
        ));
        access.disabled = divider.disabled;
    }
}

/// A pane `size` long along the split, or else taking the rest of it.
fn pane(vertical: bool, size: Option<f32>) -> Style {
    let pane = Style::column().overflow_hidden();
    match size {
        None => pane.fill(),
        Some(size) if vertical => pane.w_fill().h(size),
        Some(size) => pane.h_fill().w(size),
    }
}

/// Closes the split without a second pane too, or later widgets would land inside it.
impl Drop for ResizableSecond<'_, '_> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.close();
        }
    }
}
