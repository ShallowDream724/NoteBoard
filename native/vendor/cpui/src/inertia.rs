//! Inertial scrolling after a touch drag.

use crate::platform::Instant;

use crate::Id;

/// Fraction of the speed kept per millisecond.
const DECELERATION: f32 = 0.998;
/// Window for estimating the release speed, in seconds.
const HORIZON: f32 = 0.1;
/// Resting this long before lifting (seconds) cancels the fling.
const STOPPED: f32 = 0.04;
/// Logical pixels per second; slower flings neither start nor continue.
const MIN_SPEED: f32 = 50.0;
/// Logical pixels per second.
const MAX_SPEED: f32 = 8000.0;
const SAMPLES: usize = 8;

/// Samples are (time, total distance).
struct Drag {
    id: Id,
    samples: [(Instant, f32); SAMPLES],
    count: usize,
    total: f32,
}

#[derive(Default)]
pub(crate) struct Inertia {
    drag: Option<Drag>,
    fling: Option<(Id, f32)>,
}

impl Inertia {
    /// Records a drag of `delta` and stops any fling.
    pub(crate) fn drag(&mut self, id: Id, delta: f32, now: Instant) {
        self.fling = None;
        let drag = match &mut self.drag {
            Some(drag) if drag.id == id => drag,
            slot => slot.insert(Drag {
                id,
                samples: [(now, 0.0); SAMPLES],
                count: 0,
                total: 0.0,
            }),
        };
        drag.total += delta;
        drag.samples[drag.count % SAMPLES] = (now, drag.total);
        drag.count += 1;
    }

    /// Starts a fling if the release speed reaches [`MIN_SPEED`].
    pub(crate) fn release(&mut self, now: Instant) {
        let Some(drag) = self.drag.take() else { return };
        let speed = speed(&drag, now);
        if speed.abs() >= MIN_SPEED {
            self.fling = Some((drag.id, speed.clamp(-MAX_SPEED, MAX_SPEED)));
        }
    }

    /// Stops on a new press. `true` means it stopped a fling, so the press is not a click.
    pub(crate) fn catch(&mut self) -> bool {
        self.drag = None;
        self.fling.take().is_some()
    }

    /// Stops the fling of `id`, which hit its edge or is gone.
    pub(crate) fn stop(&mut self, id: Id) {
        if self.fling.is_some_and(|(f, _)| f == id) {
            self.fling = None;
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.fling.is_some()
    }

    pub(crate) fn dragging(&self) -> Option<Id> {
        self.drag.as_ref().map(|d| d.id)
    }

    pub(crate) fn target(&self) -> Option<Id> {
        let fling = self.fling.map(|(id, _)| id);
        fling.or(self.drag.as_ref().map(|d| d.id))
    }

    /// Advances `dt` seconds and returns the flinging area and its scroll distance.
    pub(crate) fn step(&mut self, dt: f32) -> Option<(Id, f32)> {
        let (id, speed) = self.fling.as_mut()?;
        let id = *id;
        let delta = *speed * dt;
        *speed *= DECELERATION.powf(dt * 1000.0);
        if speed.abs() < MIN_SPEED {
            self.fling = None;
        }
        Some((id, delta))
    }
}

/// Distance over time within [`HORIZON`]; 0 if the finger had stopped.
fn speed(drag: &Drag, now: Instant) -> f32 {
    let n = drag.count.min(SAMPLES);
    if n < 2 {
        return 0.0;
    }
    let newest = drag.samples[(drag.count - 1) % SAMPLES];
    if now.saturating_duration_since(newest.0).as_secs_f32() > STOPPED {
        return 0.0;
    }
    let oldest = (1..n)
        .rev()
        .map(|back| drag.samples[(drag.count - 1 - back) % SAMPLES])
        .find(|s| now.saturating_duration_since(s.0).as_secs_f32() <= HORIZON);
    let Some(oldest) = oldest else { return 0.0 };
    let elapsed = newest.0.saturating_duration_since(oldest.0).as_secs_f32();
    if elapsed <= 0.0 {
        return 0.0;
    }
    (newest.1 - oldest.1) / elapsed
}

#[cfg(test)]
mod tests;
