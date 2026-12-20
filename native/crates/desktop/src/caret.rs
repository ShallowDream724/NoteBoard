use cpui::{Color, FillRule, Font, Id, Ime, Painter, Path, Place, Rect, Style, Ui};
#[path = "caret_tip.rs"]
mod tip;
use std::{
    ops::Range,
    time::{Duration, Instant},
};
pub(crate) use tip::Tip;

/// CPUI's native inputs put the insertion point after the segment being converted.
pub(crate) fn preedit_prefix(ime: Ime<'_>) -> &str {
    let text = ime.preedit();
    &text[..ime.preedit_cursor().map_or(text.len(), |range| range.end)]
}

/// Keep both edges on device pixels, even when the canvas itself starts between
/// pixels. A large line gap or an inline formula shouldn't stretch the caret.
pub(crate) fn rect(
    p: &Painter<'_>,
    font: Font,
    x: f32,
    y: f32,
    line_height: f32,
    lane: Range<f32>,
) -> Rect {
    let scale = p.scale_factor();
    let origin = p.response().rect();
    let height = (p
        .font_line_height(font)
        .min(font.size * 1.12)
        .min(line_height - 2.)
        * scale)
        .round()
        .max(1.);
    // Weight stays constant between headings and body text.
    let width = (1.25 * scale).round().max(1.);
    let left = ((origin.x + lane.start) * scale).ceil();
    let right = ((origin.x + lane.end) * scale).floor() - width;
    let x = ((origin.x + x) * scale - width * 0.5)
        .round()
        .clamp(left, right.max(left));
    let y = ((origin.y + y + line_height * 0.5) * scale - height * 0.5).round();
    Rect::new(
        x / scale - origin.x,
        y / scale - origin.y,
        width / scale,
        height / scale,
    )
}

fn ink(palette: crate::Palette) -> Color {
    if palette.dark {
        Color::hex(0x80c0ff)
    } else if palette.amber {
        Color::hex(0xb4471d)
    } else {
        Color::hex(0x1464e8)
    }
}

pub(crate) fn paint(p: &mut Painter<'_>, stem: Rect, palette: crate::Palette, moved: bool) {
    if p.caret_shown(moved) {
        p.rect(stem, ink(palette));
    }
}

/// One track per editor, not per paragraph. The document and IME always use
/// the final stop. Only the primary insertion mark interpolates between stops.
#[derive(Default)]
pub(crate) struct Motion {
    last: Option<(Id, Rect)>,
    travel: Option<Travel>,
    step: Option<(Instant, bool)>,
    clock: Option<Instant>,
    active: bool,
}

struct Travel {
    start: Instant,
    from: f32,
}

impl Travel {
    const DURATION: Duration = Duration::from_millis(54);

    fn sample(&self, now: Instant, to: f32) -> f32 {
        // Respond in the key frame itself. At a repeat interval of 33 ms the
        // mark is within one pixel of the next normal Chinese text stop.
        let t = (now.saturating_duration_since(self.start).as_secs_f32()
            / Self::DURATION.as_secs_f32())
        .min(1.);
        to + (self.from - to) * 0.76 * (1. - t).powi(3)
    }
}

impl Motion {
    pub(crate) fn begin(&mut self, ui: &Ui<'_>) {
        let input = ui.input();
        self.active = ui.window_focused();
        self.clock = input.time;
        if !self.active
            || ui.theme().motion <= 0.
            || input.pressed
            || input.down
            || input.scroll != 0.
            || input.scroll_x != 0.
            || !input.text.is_empty()
            || !input.preedit.is_empty()
            || input.shift
        {
            self.travel = None;
            self.step = None;
            self.last = None;
        }
    }

    pub(crate) fn arrow(&mut self, forward: bool) {
        self.step = Some((self.clock.unwrap_or_else(Instant::now), forward));
    }

    fn position(&mut self, id: Id, target: Rect, now: Instant) -> f32 {
        let pending = self.step.take();
        if let Some((prev, last)) = self.last.replace((id, target)) {
            if prev != id || last.y != target.y || last.h != target.h || last.w != target.w {
                self.travel = None;
            } else if last.x != target.x {
                let delta = target.x - last.x;
                let from = self.travel.take().map_or(last.x, |t| t.sample(now, last.x));
                if let Some((start, right)) = pending
                    && right == (delta > 0.)
                    && delta.abs() <= target.h * 1.25
                    && now.saturating_duration_since(start) < Travel::DURATION
                {
                    self.travel = Some(Travel { start, from });
                }
            }
        }
        if let Some(t) = &self.travel {
            if now.saturating_duration_since(t.start) < Travel::DURATION {
                return t.sample(now, target.x);
            }
            self.travel = None;
        }
        target.x
    }

    pub(crate) fn draw(
        &mut self,
        p: &mut Painter<'_>,
        mut stem: Rect,
        line_height: f32,
        lane: Range<f32>,
        palette: crate::Palette,
        moved: bool,
    ) {
        if !self.active || p.ime().is_none() {
            return;
        }
        let now = self.clock.unwrap_or_else(Instant::now);
        let x = self.position(p.response().id(), stem, now);
        let scale = p.scale_factor();
        stem.x += ((x - stem.x) * scale).round() / scale;
        let color = ink(palette);
        let room = ((line_height - stem.h) * 0.5).min(5.);
        if room < 1.5 || p.caret_shown(moved) || self.travel.is_some() {
            p.rect(stem, color);
        }
        // The two small markers live in the line's existing leading and stay
        // in view during the dark half of the blink. Leave the IME underline free.
        if room >= 1.5 && lane.end - lane.start >= 4. {
            let cx = stem.x + stem.w * 0.5;
            let half = (room * 0.65 + 1.6)
                .min(4.8)
                .min((lane.end - lane.start) * 0.5);
            marker(p, cx, half, stem.y, room, color);
            if p.ime().is_none_or(|ime| ime.preedit().is_empty()) {
                marker(p, cx, half, stem.y + stem.h, -room, color);
            }
        }
    }

    pub(crate) fn finish(&mut self, ui: &mut Ui<'_>) {
        if let Some(travel) = &self.travel {
            if self
                .clock
                .unwrap_or_else(Instant::now)
                .saturating_duration_since(travel.start)
                < Travel::DURATION
            {
                ui.request_repaint();
            } else {
                self.travel = None;
            }
        }
    }
}

fn marker(p: &mut Painter<'_>, x: f32, w: f32, y: f32, h: f32, color: Color) {
    let mut path = Path::new();
    let tip = (w * 0.2).min(0.7);
    path.move_to(x - tip, y - h * 0.04)
        .quad_to(x, y + h * 0.15, x + tip, y - h * 0.04)
        .line_to(x + w * 0.90, y - h * 0.63)
        .quad_to(x + w * 1.12, y - h, x + w * 0.48, y - h)
        .line_to(x - w * 0.48, y - h)
        .quad_to(x - w * 1.12, y - h, x - w * 0.90, y - h * 0.63)
        .close();
    p.fill_path_overhanging(&path, FillRule::NonZero, color, w.ceil());
}

const BETWEEN: Duration = Duration::from_millis(330);
const PULSE: Duration = Duration::from_millis(530);

#[derive(Default)]
struct Locator {
    pulse: Option<Instant>,
}

impl Locator {
    fn update(&mut self, now: Instant, released: bool, interrupted: bool) -> Option<Duration> {
        if interrupted {
            self.pulse = None;
            return None;
        }
        if released {
            self.pulse = Some(now);
        }
        let elapsed = now.saturating_duration_since(self.pulse?);
        if elapsed >= PULSE {
            self.pulse = None;
            return None;
        }
        Some(elapsed)
    }
}

fn interrupted(ui: &Ui<'_>) -> bool {
    let input = ui.input();
    !ui.window_focused()
        || input.shift
        || input.pressed
        || input.secondary
        || input.down
        || input.middle_down
        || !input.text.is_empty()
        || !input.preedit.is_empty()
        || !input.keys.is_empty()
        || !input.shortcuts.is_empty()
}

/// Screen-edge direction only on request, only for the focused document.
/// Two quick releases with the insertion point out of sight request a return.
pub(crate) fn guide(
    ui: &mut Ui<'_>,
    palette: crate::Palette,
    viewport: Rect,
    insertion: Option<(f32, f32)>,
) -> bool {
    let now = ui.input().time.unwrap_or_else(Instant::now);
    let released = ui.input().control_released_alone;
    let cancel = interrupted(ui) || insertion.is_none();
    let (elapsed, again) = ui.local_mut("offscreen-insertion", Locator::default, |state| {
        let again = released
            && state.pulse.is_some_and(|t| {
                let elapsed = now.saturating_duration_since(t);
                !elapsed.is_zero() && elapsed < BETWEEN
            });
        (state.update(now, released, cancel), again)
    });
    let (Some(elapsed), Some((cx, cy))) = (elapsed, insertion) else {
        return false;
    };
    let edge = if cy < viewport.y {
        Direction::Up
    } else if cy >= viewport.bottom() {
        Direction::Down
    } else if cx < viewport.x {
        Direction::Left
    } else if cx > viewport.right() {
        Direction::Right
    } else {
        return false;
    };
    if again {
        ui.request_repaint();
        return true;
    }
    let top = viewport.y + 6.;
    let bottom = (viewport.bottom() - 34.).max(top);
    let left = viewport.x + 7.;
    let (x, y) = match edge {
        Direction::Up => (left, top),
        Direction::Down => (left, bottom),
        Direction::Left => (left, (cy - 14.).clamp(top, bottom)),
        Direction::Right => ((viewport.right() - 34.).max(left), (cy - 14.).clamp(top, bottom)),
    };
    let moving = ui.theme().motion > 0.;
    let t = elapsed.as_secs_f32() / PULSE.as_secs_f32();
    let alpha = if moving { 1. - t.powi(3) } else { 1. };
    ui.decorative_overlay_with(Place::At(x, y), Style::column().size(28., 28.), |ui| {
        ui.canvas(28., 28.).decorative().paint(|p| {
            direction(p, palette, (14., 14.), edge, alpha);
        });
    });
    if moving {
        ui.request_repaint();
    } else {
        ui.request_repaint_after(PULSE - elapsed);
    }
    false
}

#[derive(Clone, Copy)]
enum Direction {
    Up,
    Down,
    Left,
    Right,
}

fn direction(
    p: &mut Painter<'_>,
    palette: crate::Palette,
    (x, y): (f32, f32),
    direction: Direction,
    alpha: f32,
) {
    let color = ink(palette).alpha(alpha);
    let (dx, dy) = match direction {
        Direction::Up => (0., -1.),
        Direction::Down => (0., 1.),
        Direction::Left => (-1., 0.),
        Direction::Right => (1., 0.),
    };
    p.rounded(
        Rect::new(x - 13., y - 13., 26., 26.),
        13.,
        palette.paper.alpha(alpha * 0.94),
    );
    p.circle((x, y), 12., 1.5, color);
    let (ax, ay) = (x - dx * 2., y - dy * 2.);
    let tip = (x + dx * 3., y + dy * 3.);
    p.line((ax - dy * 5., ay + dx * 5.), tip, 2., color);
    p.line((ax + dy * 5., ay - dx * 5.), tip, 2., color);
}

/// A transient overlay follows the active editor's measured insertion point.
/// Observing modifier transitions never consumes a shortcut or changes focus.
pub(crate) fn locate(ui: &mut Ui<'_>, palette: crate::Palette, pane: Option<Rect>) {
    let input = ui.input();
    let now = input.time.unwrap_or_else(Instant::now);
    let released = input.control_released_alone;
    // Without an insertion point CPUI can return the entire input canvas.
    let (w, h) = ui.window_size();
    let window = Rect::new(0., 0., w, h);
    let bounds = pane.map_or(window, |rect| rect.intersect(window));
    let caret = ui.visible_ime_rect().filter(|r| {
        r.w <= 6. && r.h >= 4. && bounds.contains(r.x + r.w * 0.5, r.y + r.h * 0.5)
    });
    let cancel = interrupted(ui);
    let elapsed = ui.local_mut("locate-insertion", Locator::default, |state| {
        state.update(now, released, cancel)
    });
    // The IME rectangle comes from the last completed layout. A scroll and
    // release can be delivered together, even if that layout had no caret.
    if released && !cancel {
        ui.request_repaint();
    }
    if caret.is_none() && elapsed.is_some_and(|t| t < Duration::from_millis(120)) {
        // Virtualized paragraphs can settle one frame after the scroll target.
        ui.request_repaint_after(Duration::from_millis(16));
    }
    let (Some(caret), Some(elapsed)) = (caret, elapsed) else {
        return;
    };
    let moving = ui.theme().motion > 0.;
    let progress = elapsed.as_secs_f32() / PULSE.as_secs_f32();
    let end = (caret.h * 0.56 + 4.).clamp(12., 28.);
    let radius = if moving {
        end + 23. * (1. - progress).powi(3)
    } else {
        end
    };
    let opacity = if moving {
        (1. - progress.powi(3)).clamp(0., 1.)
    } else {
        1.
    };
    let size = ((end + 26.) * 2.).min(bounds.w).min(bounds.h);
    let cx = caret.x + caret.w * 0.5;
    let cy = caret.y + caret.h * 0.5;
    let x = bounds.x + (cx - bounds.x - size * 0.5).clamp(0., bounds.w - size);
    let y = bounds.y + (cy - bounds.y - size * 0.5).clamp(0., bounds.h - size);
    let center = (cx - x, cy - y);
    ui.decorative_overlay_with(Place::At(x, y), Style::column().size(size, size), |ui| {
        ui.canvas(size, size).decorative().paint(|p| {
            p.circle(center, radius, 4., palette.paper.alpha(0.82 * opacity));
            p.circle(center, radius, 2., ink(palette).alpha(opacity));
            p.rect(
                Rect::new(caret.x - x, caret.y - y, caret.w, caret.h),
                ink(palette).alpha(opacity),
            );
        });
    });
    if moving {
        ui.request_repaint();
    } else {
        ui.request_repaint_after(PULSE - elapsed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_caret_draws_around_the_visible_input_without_moving_or_refocusing_it() {
        use crate::palette::ThemeName;
        use cpui::{App, Context, Offscreen};
        struct Field;
        impl App for Field {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let field = ui.canvas(220., 140.).ime().paint(|p| {
                    p.ime_caret(Rect::new(109., 60., 2., 20.));
                });
                ui.focus(&field);
                locate(ui, ThemeName::ChenGuang.palette(), None);
            }
        }
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut image = Offscreen::new(220., 140., 1.).unwrap();
        let start = Instant::now();
        let frame = |cx: &mut Context, image: &mut Offscreen, ms, ctrl| {
            cx.input.time = Some(start + Duration::from_millis(ms));
            cx.input.control_released_alone = ctrl;
            let output = cx.frame(image, &mut Field);
            output.ime_area
        };
        for ms in [0, 16, 32] {
            frame(&mut cx, &mut image, ms, false);
        }
        let target = frame(&mut cx, &mut image, 80, false).unwrap();
        let first = image.snapshot().pixels.to_vec();
        for (ms, ctrl) in [
            (100, false),
            (165, false),
            (210, true),
            (270, false),
            (320, false),
        ] {
            assert_eq!(frame(&mut cx, &mut image, ms, ctrl), Some(target));
        }
        let mut changed = 0;
        for (i, pixel) in image.snapshot().pixels.iter().enumerate() {
            if *pixel != first[i] {
                changed += 1;
                assert!((i % 220).abs_diff(110) <= 42 && (i / 220).abs_diff(70) <= 42);
            }
        }
        assert!(
            changed > 80,
            "one release should draw a visible ring, got {changed} pixels"
        );
        assert_eq!(frame(&mut cx, &mut image, 840, false), Some(target));
        assert!(image.snapshot().pixels.iter().eq(first.iter()));
    }

    #[test]
    fn independent_releases_restart_the_pulse_and_edits_cancel_it() {
        let mut state = Locator::default();
        let start = Instant::now();
        let mut at = |ms, released, cancel| {
            state.update(start + Duration::from_millis(ms), released, cancel)
        };
        assert_eq!(at(0, false, false), None);
        assert_eq!(at(1500, true, false), Some(Duration::ZERO));
        assert_eq!(at(1600, false, false), Some(Duration::from_millis(100)));
        assert_eq!(at(2300, true, false), Some(Duration::ZERO));
        assert_eq!(at(2400, false, true), None);
        assert_eq!(at(2500, true, true), None);
        assert_eq!(at(2600, false, false), None);
    }
}
