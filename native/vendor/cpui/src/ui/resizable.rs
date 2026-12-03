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
/// Declare [`first`](Resizable::first), then [`second`](ResizableSecond::second).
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
    divider: Option<DividerPlacement>,
}

impl<'a> Ui<'a> {
    /// Two panes side by side with a draggable divider.
    ///
    /// `size` is the first pane's width in logical pixels, written back while dragging. The split
    /// fills its space and the second pane takes the rest.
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
            divider: None,
        }
    }
}

impl<'u, 'a> Resizable<'u, 'a> {
    /// Stacks the panes, first on top. `size` is then the first pane's height.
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

    /// The smallest size of the first pane. The second pane keeps at least the same size.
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

    /// The largest size of the first pane.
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
        // The first pane's maximum also leaves the second pane its minimum.
        let extent = whole.map(|r| if vertical { r.h } else { r.w });
        let room = extent.map_or(f32::INFINITY, |e| e - divider.width - min);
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
        if focused {
            for &key in &ui.ctx.input.keys {
                // Steps from where the divider is shown, not from a size beyond the limits.
                value = match key {
                    Key::Left | Key::Up => value.clamp(min, limit) - STEP,
                    Key::Right | Key::Down => value.clamp(min, limit) + STEP,
                    Key::Home => min,
                    Key::End if limit.is_finite() => limit,
                    _ => continue,
                };
            }
        }
        if let (Some((x, y)), Some(r)) = (ui.ctx.input.pointer, whole) {
            let along = if vertical { y - r.y } else { x - r.x };
            // Where on the divider it was grabbed, so that it does not jump to the pointer.
            if ui.ctx.input.pressed && response.hovered {
                let at = response.last_rect;
                let grab = if vertical { y - at.y } else { x - at.x } - overlap;
                ui.local_mut((id, "grab"), || grab, |kept| *kept = grab);
            }
            if response.pressed {
                value = along - ui.local((id, "grab"), || divider.width / 2.0);
            }
        }
        if !disabled {
            ui.ctx.grabbers.push(handle);
            if response.hovered || response.pressed {
                ui.ctx.cursor = if vertical {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ResizeHorizontal
                };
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
        let pane = Style::column().overflow_hidden();
        let pane = if vertical {
            pane.w_fill().h(shown)
        } else {
            pane.h_fill().w(shown)
        };
        ui.open(pane, Content::Box);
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
            divider: Some(DividerPlacement {
                handle,
                vertical,
                appearance: divider,
                edge: shown,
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
    /// The pane is a clipping column taking the remaining space.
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
        let pane = Style::column().fill().overflow_hidden();
        self.ui.open(pane, Content::Box);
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

/// Closes the split without a second pane too, or later widgets would land inside it.
impl Drop for ResizableSecond<'_, '_> {
    fn drop(&mut self) {
        self.close();
    }
}
