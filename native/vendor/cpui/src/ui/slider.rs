use std::ops::RangeInclusive;

use cpui_render::{Color, Rect};

use super::{Element, Kind, Num, Painter, Response, Ui, Widget};
use crate::input::{Key, KeySet};
use crate::style::Sizing;

const THUMB: f32 = 16.0;
/// Thickness of slider tracks and progress bars.
const TRACK: f32 = 6.0;
/// The keys a focused thumb claims; see [`nudged`].
const KEYS: KeySet = KeySet::of(&[
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Home,
    Key::End,
]);

/// A slider, declared with [`Ui::slider`].
///
/// # Examples
///
/// ```
/// # let mut volume = 50_u8;
/// # cpui::doctest::show(move |ui| {
/// ui.slider(&mut volume, 0..=100).step(5).w(200);
/// # });
/// ```
#[derive(Debug)]
pub struct Slider<'v, N> {
    value: &'v mut N,
    range: RangeInclusive<N>,
    /// Greater than 0.
    step: Option<N>,
    width: Sizing,
}

impl<'a> Ui<'a> {
    /// A slider setting `value` within `range`.
    ///
    /// While focused, arrows change the value by the step, and Home and End go to the ends. Without
    /// a step, integers move by 1 and other values by 1% of the range. The width fills by default.
    ///
    /// Only user changes are written. A reversed range such as `10..=0` means `0..=10`.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut volume = 0.5_f32;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.slider(&mut volume, 0.0..=1.0).changed() {
    ///     // Apply the volume.
    /// }
    /// # });
    /// ```
    pub fn slider<'u, N: Num>(
        &'u mut self,
        value: &'u mut N,
        range: RangeInclusive<N>,
    ) -> Element<'u, 'a, Slider<'u, N>> {
        let slider = Slider {
            value,
            range,
            step: None,
            width: Sizing::FILL,
        };
        Element::new(self, slider)
    }

    /// A progress bar filled to `fraction` (0–1), taking the remaining width by default.
    ///
    /// # Examples
    ///
    /// ```
    /// # let (done, total) = (3, 8);
    /// # cpui::doctest::show(move |ui| {
    /// ui.progress(done as f64 / total as f64);
    /// # });
    /// ```
    pub fn progress(&mut self, fraction: f64) -> Element<'_, 'a, Progress> {
        let progress = Progress {
            fraction: if fraction.is_nan() {
                0.0
            } else {
                fraction.clamp(0.0, 1.0)
            },
            width: Sizing::FILL,
        };
        Element::new(self, progress)
    }
}

impl<N: Num> Element<'_, '_, Slider<'_, N>> {
    /// Snaps to multiples of `step` from the range's start. Both endpoints are reachable.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut size = 14.0_f64;
    /// # cpui::doctest::show(move |ui| {
    /// ui.slider(&mut size, 10.0..=24.0).step(1.0);
    /// # });
    /// ```
    pub fn step(self, step: N) -> Self {
        self.with(|s| s.step = (step > N::from_f64(0.0)).then_some(step))
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut level = 3_u32;
    /// # cpui::doctest::show(move |ui| {
    /// ui.slider(&mut level, 1..=5).w(160);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|s| s.width = width)
    }

    /// Takes the remaining width (the default).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().gap(8).children(|ui| {
    ///     ui.text("Name");
    ///     ui.slider(&mut 0.5_f32, 0.0..=1.0).w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }
}

/// A progress bar, declared with [`Ui::progress`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.progress(0.4).w(120).tooltip("40%");
/// # });
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    fraction: f64,
    width: Sizing,
}

impl Element<'_, '_, Progress> {
    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.progress(0.25).w(112);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|p| p.width = width)
    }

    /// Takes the remaining width (the default).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().gap(8).children(|ui| {
    ///     ui.text("Name");
    ///     ui.progress(0.5).w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }
}

impl Widget for Progress {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let fraction = self.fraction;
        let filled = fraction as f32;
        let response = ui.canvas(self.width, TRACK).paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, theme.muted);
            if fraction > 0.0 {
                let fill = (w * filled).max(h);
                p.rounded(Rect::new(0.0, 0.0, fill, h), h / 2.0, theme.accent);
            }
        });
        if let Some(&(id, node)) = ui.ctx.widgets.last() {
            let access = ui.describe(id, node, accesskit::Role::ProgressIndicator);
            access.numeric = Some((fraction, 0.0, 1.0, None));
        }
        response
    }
}

impl<N: Num> Widget for Slider<'_, N> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Slider {
            value: target,
            range,
            step,
            width,
        } = self;
        let disabled = ui.disabled;
        let (lo, hi) = N::bounds(&range);
        let step = step.or_else(|| N::INTEGER.then(|| N::from_f64(1.0)));
        let start = lo.to_f64();
        let previous = *target;
        let mut value = previous;
        // The id and last rectangle are known before drawing, so the pointer can set the value now.
        let id = ui.peek_id(Kind::Canvas);
        let before = ui.respond(id);
        let (focused, ring) = ui.take_focus(id, KEYS);
        if !disabled {
            ui.grab(&before);
        }
        if focused {
            value = nudged(ui, value, (lo, hi), step);
        }
        if before.pressed
            && let Some((x, _)) = ui.ctx.input.pointer
        {
            value = value_at(x, before.last_rect, (lo, hi), step);
        }
        let t = fraction_of(value, lo, hi);
        let hover = before.hovered || before.pressed;
        let mut response = ui.canvas(width, THUMB).paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            let accent = if disabled {
                theme.border_strong
            } else {
                theme.accent
            };
            let y = (h - TRACK) / 2.0;
            let x = t * (w - THUMB) + THUMB / 2.0;
            p.rounded(Rect::new(0.0, y, w, TRACK), TRACK / 2.0, theme.muted);
            p.rounded(Rect::new(0.0, y, x, TRACK), TRACK / 2.0, accent);
            thumb(p, x, accent, ring, hover);
        });
        if let Some(&(_, node)) = ui.ctx.widgets.last() {
            if !disabled {
                ui.focus_order(id, node);
            }
            let access = ui.describe(id, node, accesskit::Role::Slider);
            let numeric = (value.to_f64(), start, hi.to_f64(), step.map(Num::to_f64));
            access.numeric = Some(numeric);
            access.disabled = disabled;
        }
        // Compare as the stored type, so holding still reports no change.
        response.changed = !value.same(previous);
        if response.changed {
            *target = value;
        }
        response
    }
}

/// A two-thumb slider, declared with [`Ui::range_slider`].
///
/// # Examples
///
/// ```
/// # let (mut low, mut high) = (20_u32, 80_u32);
/// # cpui::doctest::show(move |ui| {
/// ui.range_slider(&mut low, &mut high, 0..=100).step(5).w(240);
/// # });
/// ```
#[derive(Debug)]
pub struct RangeSlider<'v, N> {
    low: &'v mut N,
    high: &'v mut N,
    range: RangeInclusive<N>,
    /// Greater than 0.
    step: Option<N>,
    width: Sizing,
}

impl<'a> Ui<'a> {
    /// A two-thumb slider setting `low` and `high` within `range`.
    ///
    /// `low` never exceeds `high`. A track press moves the nearer thumb. Thumbs focus separately,
    /// use the keys of [`Ui::slider`] and stop at each other. The width fills by default.
    ///
    /// The values are written only when the user changes them.
    ///
    /// # Examples
    ///
    /// ```
    /// # let (mut min_price, mut max_price) = (100.0_f64, 400.0_f64);
    /// # cpui::doctest::show(move |ui| {
    /// if ui.range_slider(&mut min_price, &mut max_price, 0.0..=1000.0).changed() {
    ///     // Filter the list again.
    /// }
    /// # });
    /// ```
    pub fn range_slider<'u, N: Num>(
        &'u mut self,
        low: &'u mut N,
        high: &'u mut N,
        range: RangeInclusive<N>,
    ) -> Element<'u, 'a, RangeSlider<'u, N>> {
        let slider = RangeSlider {
            low,
            high,
            range,
            step: None,
            width: Sizing::FILL,
        };
        Element::new(self, slider)
    }
}

impl<N: Num> Element<'_, '_, RangeSlider<'_, N>> {
    /// Snaps both values to multiples of `step` from the range's start, with reachable endpoints.
    ///
    /// # Examples
    ///
    /// ```
    /// # let (mut from, mut to) = (9_u8, 17_u8);
    /// # cpui::doctest::show(move |ui| {
    /// ui.range_slider(&mut from, &mut to, 0..=24).step(1);
    /// # });
    /// ```
    pub fn step(self, step: N) -> Self {
        self.with(|s| s.step = (step > N::from_f64(0.0)).then_some(step))
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # let (mut from, mut to) = (2_u32, 4_u32);
    /// # cpui::doctest::show(move |ui| {
    /// ui.range_slider(&mut from, &mut to, 1..=5).w(160);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|s| s.width = width)
    }

    /// Takes the remaining width (the default).
    ///
    /// # Examples
    ///
    /// ```
    /// # let (mut from, mut to) = (0.2_f32, 0.8_f32);
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().gap(8).children(|ui| {
    ///     ui.text("Range");
    ///     ui.range_slider(&mut from, &mut to, 0.0..=1.0).w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }
}

impl<N: Num> Widget for RangeSlider<'_, N> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let RangeSlider {
            low: low_target,
            high: high_target,
            range,
            step,
            width,
        } = self;
        let disabled = ui.disabled;
        let (lo, hi) = N::bounds(&range);
        let step = step.or_else(|| N::INTEGER.then(|| N::from_f64(1.0)));
        // Reversed values are read in ascending order, and written back so only on a user change.
        let previous = match (*low_target, *high_target) {
            (low, high) if low > high => (high, low),
            values => values,
        };
        let (mut low, mut high) = previous;
        // The low thumb uses the canvas id and the high one its own, so each takes focus.
        let id = ui.peek_id(Kind::Canvas);
        let upper = id.with("high");
        let before = ui.respond(id);
        // Grab the nearer thumb; if they coincide, choose by the pointer's side.
        let pressing = !disabled && ui.ctx.input.pressed && ui.ctx.hot == Some(id);
        let pointer = ui.ctx.input.pointer.map(|(x, _)| x);
        let rect = before.last_rect;
        if pressing && let Some(x) = pointer {
            let at = position_at(x, rect);
            let (low, high) = (fraction_of(low, lo, hi), fraction_of(high, lo, hi));
            let (to_low, to_high) = ((at - low).abs(), (high - at).abs());
            let grab_high = to_high < to_low || (to_high == to_low && at > high);
            ui.local_mut((id, "grabbed"), || false, |g| *g = grab_high);
        }
        let grab_high = ui.local((id, "grabbed"), || false);
        let (_, ring_low) = ui.take_focus(id, KEYS);
        if pressing && grab_high {
            ui.ctx.focus = Some(upper);
        }
        let (_, ring_high) = ui.take_focus(upper, KEYS);
        if !disabled {
            ui.grab(&before);
        }
        let focus = ui.ctx.focus.filter(|_| !disabled);
        let (on_low, on_high) = (focus == Some(id), focus == Some(upper));
        if on_low {
            low = nudged(ui, low, (lo, high), step);
        }
        if on_high {
            high = nudged(ui, high, (low, hi), step);
        }
        if before.pressed
            && let Some(x) = pointer
        {
            let value = value_at(x, rect, (lo, hi), step);
            if grab_high {
                high = value.clamp_to(low, hi);
            } else {
                low = value.clamp_to(lo, high);
            }
        }
        let (t_low, t_high) = (fraction_of(low, lo, hi), fraction_of(high, lo, hi));
        let hover = before.hovered || before.pressed;
        let rings = (ring_low, ring_high);
        let mut response = ui.canvas(width, THUMB).paint(|p| {
            let (w, h) = p.size();
            let theme = *p.theme();
            let accent = if disabled {
                theme.border_strong
            } else {
                theme.accent
            };
            let y = (h - TRACK) / 2.0;
            let x = |t: f32| t * (w - THUMB) + THUMB / 2.0;
            let (x_low, x_high) = (x(t_low), x(t_high));
            p.rounded(Rect::new(0.0, y, w, TRACK), TRACK / 2.0, theme.muted);
            p.rect(Rect::new(x_low, y, x_high - x_low, TRACK), accent);
            let thumbs = [(x_low, rings.0, !grab_high), (x_high, rings.1, grab_high)];
            for top in [false, true] {
                for &(x, ring, grabbed) in &thumbs {
                    if grabbed == top {
                        thumb(p, x, accent, ring, hover && grabbed);
                    }
                }
            }
        });
        if let Some(&(_, node)) = ui.ctx.widgets.last() {
            if !disabled {
                ui.focus_order(id, node);
                ui.focus_order(upper, node);
            }
            let step = step.map(Num::to_f64);
            let ends = [
                (id, (low.to_f64(), lo.to_f64(), high.to_f64(), step)),
                (upper, (high.to_f64(), low.to_f64(), hi.to_f64(), step)),
            ];
            for (id, numeric) in ends {
                let access = ui.describe(id, node, accesskit::Role::Slider);
                access.numeric = Some(numeric);
                access.disabled = disabled;
            }
        }
        response.changed = !low.same(previous.0) || !high.same(previous.1);
        if response.changed {
            (*low_target, *high_target) = (low, high);
        }
        response
    }
}

/// The value after key presses. Arrows move by the step, or 1% of the range without one.
fn nudged<N: Num>(ui: &Ui<'_>, mut value: N, (lo, hi): (N, N), step: Option<N>) -> N {
    let span = hi.to_f64() - lo.to_f64();
    for &key in &ui.ctx.input.keys {
        let up = match key {
            Key::Left | Key::Down => false,
            Key::Right | Key::Up => true,
            Key::Home => {
                value = lo;
                continue;
            }
            Key::End => {
                value = hi;
                continue;
            }
            _ => continue,
        };
        value = match step {
            Some(step) => value.offset(step, up),
            None => {
                let delta = if up { span / 100.0 } else { -span / 100.0 };
                N::from_f64(value.to_f64() + delta)
            }
        }
        .clamp_to(lo, hi);
    }
    value
}

/// The value at pointer `x` on the slider `rect`, snapped to the step.
fn value_at<N: Num>(x: f32, rect: Rect, (lo, hi): (N, N), step: Option<N>) -> N {
    let at = position_at(x, rect);
    if at <= 0.0 {
        lo
    } else if at >= 1.0 {
        hi
    } else {
        N::interpolate(lo, hi, f64::from(at), step)
    }
}

fn position_at(x: f32, rect: Rect) -> f32 {
    ((x - rect.x - THUMB / 2.0) / (rect.w - THUMB).max(1.0)).clamp(0.0, 1.0)
}

/// The position (0–1) of `value`; 0 for an empty or unbounded range.
fn fraction_of<N: Num>(value: N, lo: N, hi: N) -> f32 {
    let fraction = value.fraction(lo, hi);
    if fraction.is_finite() {
        fraction.clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

fn thumb(p: &mut Painter<'_>, x: f32, accent: Color, ring: f32, hover: bool) {
    let (_, h) = p.size();
    let theme = *p.theme();
    let thumb = Rect::new(x - THUMB / 2.0, (h - THUMB) / 2.0, THUMB, THUMB);
    if ring > 0.0 {
        let halo = Rect::new(thumb.x - 3.0, thumb.y - 3.0, THUMB + 6.0, THUMB + 6.0);
        p.rounded(halo, halo.w / 2.0, theme.ring.alpha(theme.ring.a * ring));
    }
    p.rounded(thumb, THUMB / 2.0, accent);
    let inner = 2.0 + f32::from(u8::from(!hover));
    let core = Rect::new(
        thumb.x + inner,
        thumb.y + inner,
        THUMB - 2.0 * inner,
        THUMB - 2.0 * inner,
    );
    p.rounded(core, core.w / 2.0, theme.surface);
}
