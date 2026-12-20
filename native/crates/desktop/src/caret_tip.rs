//! A one-time, non-modal demonstration. No demo events enter the document.
use super::{Direction, direction, ink, interrupted, marker};
use crate::Palette;
use cpui::{Font, FontKind, Painter, Place, Rect, Ui};
use std::{fs::File, io, path::PathBuf, time::Instant};

const SEEN: &str = "caret-gestures-seen";
const HEIGHT: f32 = 218.;

#[derive(Default)]
pub(crate) enum Tip {
    #[default]
    Waiting,
    Showing {
        second: bool,
        above: Option<bool>,
        since: Instant,
        path: PathBuf,
        _ownership: File,
    },
    Done,
}

impl Tip {
    fn begin(&mut self, dir: PathBuf, now: Instant) -> io::Result<()> {
        let path = dir.join(SEEN);
        if path.try_exists()? {
            *self = Self::Done;
            return Ok(());
        }
        // Only one window presents the tour. A crash releases the lock and
        // leaves it eligible until the user actually acknowledges it.
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("caret-gestures.lock"))?;
        match lock.try_lock() {
            Ok(()) if !path.try_exists()? => {
                *self = Self::Showing {
                    second: false,
                    above: None,
                    since: now,
                    path,
                    _ownership: lock,
                };
            }
            Ok(()) => *self = Self::Done,
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        let Self::Showing { path, .. } = self else {
            return Ok(());
        };
        let result = noteboard_workspace::write_state(path, b"1\n");
        *self = Self::Done;
        result
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        area: Rect,
    ) -> io::Result<bool> {
        let now = ui.input().time.unwrap_or_else(Instant::now);
        if matches!(self, Self::Waiting) && ui.input().control_released_alone && !interrupted(ui) {
            if let Err(error) =
                noteboard_workspace::state_directory().and_then(|dir| self.begin(dir, now))
            {
                *self = Self::Done;
                return Err(error);
            }
        }
        let Self::Showing {
            second,
            since,
            above,
            ..
        } = self
        else {
            return Ok(false);
        };
        let (window_w, window_h) = ui.window_size();
        if window_w < 306. || window_h < HEIGHT + 56. || area.w < 338. || area.h < HEIGHT + 32. {
            return Ok(false);
        }
        let width = 306_f32.min(window_w - 16.);
        let right = (area.x + area.w - 18.).clamp(width + 8., window_w - 8.);
        let bottom = (area.y + area.h - 16.).clamp(HEIGHT + 8., window_h - 8.);
        let left = right - width;
        // Choose a corner once. The tour must not chase the caret as the user scrolls.
        let avoid = *above.get_or_insert_with(|| {
            ui.visible_ime_rect()
                .is_some_and(|r| r.w <= 6. && r.x > left - 35. && r.y + r.h > bottom - HEIGHT - 35.)
        });
        let top = if avoid {
            (area.y + 16.).clamp(8., bottom - HEIGHT)
        } else {
            bottom - HEIGHT
        };
        let elapsed = now.saturating_duration_since(*since).as_secs_f32();
        let animate = ui.theme().motion > 0. && elapsed < 6. && ui.window_focused();
        let time = if animate { elapsed % 3. } else { 1.45 };
        let mut advance = false;
        let mut back = false;
        let mut done = false;
        let page = *second;
        ui.overlay(Place::At(left, top))
            .scroll_through()
            .w(width)
            .p(14.)
            .rounded(12.)
            .gap(10.)
            .bg(palette.paper)
            .border(1., palette.border)
            .shadow(20., 5., palette.ink.alpha(0.14))
            .children(|ui| {
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(if page {
                        "回到编辑位置"
                    } else {
                        "找到文字光标"
                    })
                    .text_size(15.)
                    .font_semibold()
                    .text_color(palette.ink);
                    ui.spacer();
                    ui.text(if page { "2 / 2" } else { "1 / 2" })
                        .text_size(11.)
                        .text_color(palette.muted);
                });
                ui.canvas(width - 30., 72.)
                    .decorative()
                    .paint(|p| demo(p, palette, time, page));
                ui.column().w_fill().gap(2.).children(|ui| {
                    let lines = if page {
                        [
                            "光标在屏幕外时，快速连按两次 Ctrl，",
                            "就能回到刚才写字的地方。",
                        ]
                    } else {
                        [
                            "按一下 Ctrl，松手时圆圈会标出光标。",
                            "如果看到箭头，顺着箭头滚动就能找到它。",
                        ]
                    };
                    for line in lines {
                        ui.text(line).text_size(12.).text_color(palette.ink);
                    }
                });
                ui.row().w_fill().items_center().children(|ui| {
                    if page {
                        back = ui.button("上一步").ghost().small().clicked();
                    } else {
                        done = ui.button("跳过").ghost().small().clicked();
                    }
                    ui.spacer();
                    advance = ui
                        .button(if page { "知道了" } else { "下一步" })
                        .primary()
                        .metrics(28., 13., 6., 12., 14.)
                        .clicked();
                });
            });
        if done || advance && page {
            self.finish()?;
            ui.request_repaint();
            return Ok(true);
        }
        if advance || back {
            *since = now;
            *second = advance;
        }
        if animate || advance || back {
            ui.request_repaint();
        }
        Ok(advance || back)
    }
}

fn demo(p: &mut Painter<'_>, palette: Palette, t: f32, second: bool) {
    let (w, h) = p.size();
    let accent = ink(palette);
    p.rounded(Rect::new(0., 0., w, h), 8., palette.paper.mix(accent, 0.06));
    let pushed = |start: f32| (1. - ((t - start) / 0.115).abs()).clamp(0., 1.);
    let press = if second {
        pushed(0.33).max(pushed(0.63))
    } else {
        pushed(0.33).max(pushed(2.05))
    };
    let y = 22. + press * 2.;
    p.rounded(Rect::new(16., y, 48., 29.), 6., palette.border);
    p.rounded(
        Rect::new(17., y + 1., 46., 25.),
        5.,
        palette.paper.mix(accent, 0.18 * press),
    );
    let font = Font::new(FontKind::Custom(1), 13.);
    p.text(
        font,
        (
            40. - p.measure(font, "Ctrl") * 0.5,
            y + (27. - p.font_line_height(font)) * 0.5,
        ),
        "Ctrl",
        palette.ink,
    );
    let ease = |a: f32, b: f32| {
        let u = ((t - a) / (b - a)).clamp(0., 1.);
        u * u * (3. - 2. * u)
    };
    let travel = if second {
        1. - ease(0.75, 1.34)
    } else {
        ease(1.6, 1.98)
    };
    let cy = 36. - travel * 62.;
    let cx = (w + 66.) * 0.5;
    let shade = palette.paper.mix(palette.muted, 0.34);
    for i in -2i32..=6 {
        let y = cy + i as f32 * 15.;
        let fade = ((h - y).min(y) / 14.).clamp(0., 1.);
        if fade <= 0. {
            continue;
        }
        let line = |p: &mut Painter<'_>, x, end| {
            p.rounded(Rect::new(x, y - 2., end - x, 4.), 2., shade.alpha(fade))
        };
        if i == 0 {
            line(p, 84., cx - 6.);
            line(p, cx + 6., w - 42.);
        } else {
            line(p, 84., w - [19., 56., 27., 36.][i.rem_euclid(4) as usize]);
        }
    }
    if cy >= 9. {
        p.rect(Rect::new(cx - 0.8, cy - 6., 1.6, 12.), accent);
        marker(p, cx, 3.5, cy - 6., 3., accent);
        marker(p, cx, 3.5, cy + 6., -3., accent);
        let start = if second { 1.29 } else { 0.46 };
        if t >= start {
            let phase = ease(start, start + 0.52);
            p.circle(
                (cx, cy),
                14. + 14. * (1. - phase).powi(2),
                1.7,
                accent.alpha(1. - ease(start + 1., start + 1.35)),
            );
        }
    } else if second || t >= 2.17 {
        direction(p, palette, (cx, 18.), Direction::Up, 1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_window_at_a_time_until_acknowledged_in_this_profile() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = Tip::default();
        let mut other = Tip::default();
        let begin = |tip: &mut Tip| tip.begin(dir.path().to_owned(), Instant::now()).unwrap();
        begin(&mut first);
        begin(&mut other);
        assert!(matches!(first, Tip::Showing { .. }));
        assert!(matches!(other, Tip::Waiting));
        drop(first);
        begin(&mut other);
        other.finish().unwrap();
        let mut fresh = Tip::default();
        begin(&mut fresh);
        assert!(matches!(fresh, Tip::Done));
    }
}
