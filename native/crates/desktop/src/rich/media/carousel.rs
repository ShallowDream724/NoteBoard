//! A paged viewport. Track movement in page widths so resizing preserves progress.
use cpui::Input;
use std::time::{Duration, Instant};

// Only devices without a lift event need an inactivity timer.
const WHEEL_IDLE: Duration = Duration::from_millis(72);

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Pad,
    Touch,
    Mouse,
    Wheel,
}

#[derive(Clone, Copy)]
struct Pan {
    source: Source,
    origin: f32,
    at: Instant,
    speed: f32,
}

#[derive(Clone, Copy, Default)]
enum Phase {
    #[default]
    Idle,
    Tracking(Pan),
    Sliding {
        from: f32,
        start: Instant,
        duration: Duration,
        slope: f32,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct CarouselTrack {
    pub position: f32,
    pub target: usize,
    phase: Phase,
    press: Option<(f32, f32)>,
}

impl CarouselTrack {
    pub fn visible(&self) -> std::ops::RangeInclusive<usize> {
        self.position.floor() as usize..=self.position.ceil() as usize
    }

    pub fn moving(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub fn dragging(&self) -> bool {
        matches!(self.phase, Phase::Tracking(pan) if pan.source == Source::Mouse)
    }

    pub fn press(&mut self, point: Option<(f32, f32)>) {
        self.press = point;
    }

    pub fn repaint_after(&self, now: Instant) -> Option<Duration> {
        match self.phase {
            Phase::Sliding { .. } => Some(Duration::ZERO),
            Phase::Tracking(pan) if pan.source == Source::Wheel => {
                Some((pan.at + WHEEL_IDLE).saturating_duration_since(now))
            }
            _ => None,
        }
    }

    pub fn show(&mut self, target: usize, now: Instant, motion: f32) {
        self.slide(target, now, motion, 0.);
    }

    fn slide(&mut self, target: usize, now: Instant, motion: f32, speed: f32) {
        self.target = target;
        let distance = target as f32 - self.position;
        if motion <= 0. || distance.abs() < 0.0001 {
            self.position = target as f32;
            self.phase = Phase::Idle;
            return;
        }
        let seconds = motion * (1. + 1.25 * distance.abs().min(1.).sqrt());
        self.phase = Phase::Sliding {
            from: self.position,
            start: now,
            duration: Duration::from_secs_f32(seconds),
            // Monotone Hermite interpolation. Carry release velocity into the
            // slide, with zero final velocity and no overshoot or rebound.
            slope: (speed * seconds / distance).clamp(0., 3.),
        };
    }

    fn settle(&mut self, pan: Pan, last: usize, now: Instant, motion: f32) {
        let elapsed = now.saturating_duration_since(pan.at).as_secs_f32();
        let speed = pan.speed * (1. - elapsed / 0.09).max(0.);
        // A flick can turn a page before halfway. Pausing between pages
        // dissipates that intent, and the nearest page then wins.
        let projected = self.position + (0.11 * speed).clamp(-0.39, 0.39);
        let target = projected.round().clamp(0., last as f32) as usize;
        self.slide(target, now, motion, speed);
    }

    fn pan(&mut self, source: Source, amount: f32, last: usize, now: Instant, began: bool) {
        let mut pan = match self.phase {
            Phase::Tracking(pan) if pan.source == source && !began => pan,
            _ => Pan {
                source,
                origin: self.position,
                at: now,
                speed: 0.,
            },
        };
        // An interrupted slide may already be between two stops. Don't skip
        // either one when turning around, even after crossing the midpoint.
        let previous = (pan.origin - 0.015).ceil() - 1.;
        let next = (pan.origin + 0.015).floor() + 1.;
        let position = (self.position + amount)
            .clamp(previous, next)
            .clamp(0., last as f32);
        let dt = now.saturating_duration_since(pan.at).as_secs_f32();
        let speed = (position - self.position) / if dt == 0. { 0.024 } else { dt.max(0.008) };
        pan.speed = if dt < 0.06 && pan.speed * speed > 0. {
            0.4 * pan.speed + 0.6 * speed
        } else {
            speed
        };
        pan.at = now;
        self.position = position;
        self.target = position.round() as usize;
        self.phase = Phase::Tracking(pan);
    }

    /// Process input before building the slide nodes. A drag release must not
    /// also activate the photo or empty slot under the pointer.
    pub fn update(
        &mut self,
        input: &Input,
        over: bool,
        width: f32,
        last: usize,
        now: Instant,
        motion: f32,
    ) -> bool {
        self.target = self.target.min(last);
        self.position = self.position.clamp(0., last as f32);
        if let Phase::Tracking(pan) = self.phase
            && pan.source == Source::Wheel
            && now >= pan.at + WHEEL_IDLE
        {
            self.settle(pan, last, pan.at + WHEEL_IDLE, motion);
        }
        if let Phase::Sliding {
            from,
            start,
            duration,
            slope,
        } = self.phase
        {
            let elapsed = now.saturating_duration_since(start);
            if motion <= 0. || elapsed >= duration {
                self.position = self.target as f32;
                self.phase = Phase::Idle;
            } else {
                let t = elapsed.as_secs_f32() / duration.as_secs_f32();
                let progress = t * t * (3. - 2. * t) + slope * t * (1. - t).powi(2);
                let from = from.min(last as f32);
                self.position = from + (self.target as f32 - from) * progress.clamp(0., 1.);
            }
        }
        if let (Some((px, py)), Some((x, y))) = (self.press, input.pointer)
            && !input.cancel
            && (input.down || input.released)
        {
            let dx = px - x;
            if self.dragging() || (dx.abs() >= 5. && dx.abs() > (py - y).abs()) {
                if dx != 0. {
                    self.pan(Source::Mouse, dx / width, last, now, false);
                }
                self.press = Some((x, y));
            } else if (py - y).abs() >= 5. {
                // A vertical drag belongs to the image, even if it later turns.
                self.press = None;
            }
        }
        if !input.down || input.cancel {
            self.press = None;
        }
        let dragged = self.dragging();
        let (dx, dy) = input.touchpad_pan.unwrap_or((input.scroll_x, input.scroll));
        if !dragged && !input.command && dx.abs() > dy.abs() && last > 0 {
            let source = if input.touchpad_pan.is_some() {
                Source::Pad
            } else if input.touch_scroll {
                Source::Touch
            } else {
                Source::Wheel
            };
            let continuing = matches!(self.phase, Phase::Tracking(pan) if pan.source == source)
                && !input.scroll_began;
            if over || continuing {
                if input.scroll_notches {
                    let step = if dx > 0. { 1 } else { -1 };
                    self.show(
                        self.target.saturating_add_signed(step).min(last),
                        now,
                        motion,
                    );
                } else {
                    self.pan(source, dx / width, last, now, input.scroll_began);
                }
            }
        }
        if let Phase::Tracking(pan) = self.phase {
            let lifted = match pan.source {
                Source::Pad => !input.touchpad_contact,
                Source::Touch => !input.down || input.released,
                Source::Mouse => self.press.is_none(),
                Source::Wheel => false,
            };
            if lifted {
                self.settle(pan, last, now, motion);
            }
        }
        dragged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carousel_holds_between_pages_until_lift_and_ignores_system_momentum() {
        let mut track = CarouselTrack::default();
        let mut input = Input::default();
        let start = Instant::now();
        input.touchpad_contact = true;
        input.touchpad_pan = Some((170., 0.));
        track.update(&input, true, 500., 3, start, 0.12);
        assert_eq!(track.position, 0.34);
        input.touchpad_pan = None;
        let lift = start + Duration::from_secs(1);
        track.update(&input, true, 500., 3, lift, 0.12);
        assert_eq!(track.position, 0.34);
        assert_eq!(track.repaint_after(lift), None);
        input.touchpad_contact = false;
        input.touchpad_pan = Some((0., 0.));
        input.scroll_x = 460.;
        track.update(&input, true, 500., 3, lift, 0.12);
        assert_eq!(track.target, 0);
        let mut previous = track.position;
        for ms in [16, 32, 48, 96, 160, 320] {
            track.update(
                &input,
                true,
                500.,
                3,
                lift + Duration::from_millis(ms),
                0.12,
            );
            assert!(track.position < previous && track.position >= 0.);
            previous = track.position;
        }
        assert_eq!(track.position, 0.);
        assert!(!track.moving());
    }

    #[test]
    fn carousel_flick_turns_one_page_and_a_new_gesture_can_reverse_it() {
        let mut track = CarouselTrack::default();
        let mut input = Input::default();
        let now = Instant::now();
        input.touchpad_pan = Some((125., 0.));
        track.update(&input, true, 500., 3, now, 0.12);
        assert_eq!(track.target, 1);
        let next = now + Duration::from_millis(32);
        input.touchpad_pan = Some((0., 0.));
        input.scroll_x = 900.;
        track.update(&input, true, 500., 3, next, 0.12);
        let position = track.position;
        assert!(position > 0.25 && position < 1.);
        input.touchpad_contact = true;
        input.touchpad_pan = Some((-75., 0.));
        input.scroll_began = true;
        track.update(&input, true, 500., 3, next, 0.12);
        assert!((track.position - position + 0.15).abs() < 0.0001);
        input.scroll_began = false;
        input.touchpad_pan = Some((1900., 0.));
        track.update(&input, true, 500., 3, next, 0.12);
        assert_eq!(track.position, 1.);
    }

    #[test]
    fn carousel_drag_suppresses_release_click_and_respects_reduced_motion() {
        let mut track = CarouselTrack::default();
        let mut input = Input::default();
        let now = Instant::now();
        track.press(Some((420., 80.)));
        input.down = true;
        input.pointer = Some((418., 80.));
        assert!(!track.update(&input, true, 500., 2, now, 0.));
        input.pointer = Some((120., 80.));
        assert!(track.update(&input, true, 500., 2, now, 0.));
        assert_eq!(track.position, 0.6);
        assert_eq!(track.repaint_after(now), None);
        input.down = false;
        input.released = true;
        assert!(track.update(&input, false, 500., 2, now, 0.));
        assert_eq!(track.position, 1.);
        assert!(!track.moving());
    }
}
