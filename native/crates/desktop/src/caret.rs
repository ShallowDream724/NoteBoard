use cpui::{Color, Font, Ime, Painter, Place, Rect, Style, Ui};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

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

const TAP: Duration = Duration::from_millis(300);
const BETWEEN: Duration = Duration::from_millis(400);
const PULSE: Duration = Duration::from_millis(530);

#[derive(Default)]
struct Locator {
    held: bool,
    pressed: Option<Instant>,
    released: Option<Instant>,
    pulse: Option<Instant>,
}

impl Locator {
    fn update(&mut self, now: Instant, down: bool, interrupted: bool) -> Option<Duration> {
        if interrupted {
            *self = Self {
                held: down,
                ..Self::default()
            };
            return None;
        }
        if down && !self.held {
            self.pressed = Some(now);
        } else if !down && self.held {
            if self
                .pressed
                .take()
                .is_some_and(|t| now.saturating_duration_since(t) <= TAP)
            {
                if self
                    .released
                    .take()
                    .is_some_and(|t| now.saturating_duration_since(t) <= BETWEEN)
                {
                    self.pulse = Some(now);
                } else {
                    self.released = Some(now);
                }
            } else {
                self.released = None;
            }
        }
        self.held = down;
        let elapsed = now.saturating_duration_since(self.pulse?);
        if elapsed >= PULSE {
            self.pulse = None;
            return None;
        }
        Some(elapsed)
    }
}

/// A transient overlay follows the active editor's measured insertion point.
/// Observing modifier transitions never consumes a shortcut or changes focus.
pub(crate) fn locate(ui: &mut Ui<'_>, palette: crate::Palette) {
    let input = ui.input();
    let now = input.time.unwrap_or_else(Instant::now);
    let down = input.command;
    // Without an insertion point CPUI can return the entire input canvas.
    let caret = ui.visible_ime_rect().filter(|r| r.w <= 6. && r.h >= 4.);
    let cancel = !ui.window_focused()
        || caret.is_none()
        || input.shift
        || input.pressed
        || input.secondary
        || input.down
        || input.scroll != 0.
        || input.scroll_x != 0.
        || input.pinch.is_some()
        || !input.text.is_empty()
        || !input.preedit.is_empty()
        || !input.keys.is_empty()
        || !input.shortcuts.is_empty();
    let elapsed = ui.local_mut("locate-insertion", Locator::default, |state| {
        state.update(now, down, cancel)
    });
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
    let (w, h) = ui.window_size();
    let size = ((end + 26.) * 2.).min(w).min(h);
    let cx = caret.x + caret.w * 0.5;
    let cy = caret.y + caret.h * 0.5;
    let x = (cx - size * 0.5).clamp(0., w - size);
    let y = (cy - size * 0.5).clamp(0., h - size);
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
                locate(ui, ThemeName::ChenGuang.palette());
            }
        }
        let mut cx = Context::new(ThemeName::ChenGuang.theme());
        let mut image = Offscreen::new(220., 140., 1.).unwrap();
        let start = Instant::now();
        let frame = |cx: &mut Context, image: &mut Offscreen, ms, ctrl| {
            cx.input.time = Some(start + Duration::from_millis(ms));
            cx.input.command = ctrl;
            let output = cx.frame(image, &mut Field);
            output.ime_area
        };
        for ms in [0, 16, 32] {
            frame(&mut cx, &mut image, ms, false);
        }
        let target = frame(&mut cx, &mut image, 80, false).unwrap();
        let first = image.snapshot().pixels.to_vec();
        for (ms, ctrl) in [
            (100, true),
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
            "double tap should draw a visible ring, got {changed} pixels"
        );
        assert_eq!(frame(&mut cx, &mut image, 840, false), Some(target));
        assert!(image.snapshot().pixels.iter().eq(first.iter()));
    }

    #[test]
    fn locate_caret_requires_two_clean_taps_and_cancels_on_input() {
        let mut state = Locator::default();
        let start = Instant::now();
        let mut at =
            |ms, down, cancel| state.update(start + Duration::from_millis(ms), down, cancel);
        assert_eq!(at(0, true, false), None);
        assert_eq!(at(60, false, false), None);
        assert_eq!(at(120, true, false), None);
        assert_eq!(at(170, true, true), None); // Ctrl+C or a wheel gesture
        assert_eq!(at(200, false, false), None);
        assert_eq!(at(210, true, false), None);
        assert_eq!(at(240, false, false), None);
        assert_eq!(at(300, true, false), None);
        assert_eq!(at(340, false, false), Some(Duration::ZERO));
        assert_eq!(at(440, false, true), None);
        assert_eq!(at(450, false, false), None);
        at(500, true, false);
        at(540, false, false);
        at(570, true, false);
        assert_eq!(at(1000, false, false), None);
    }
}
