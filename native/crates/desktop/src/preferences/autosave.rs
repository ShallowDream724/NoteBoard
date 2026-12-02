use cpui::Ui;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

const IDLE: Duration = Duration::from_millis(800);

#[derive(Default)]
pub(super) struct Autosave {
    tabs: HashMap<u64, Revision>,
    next_wake: Option<Instant>,
}

struct Revision {
    id: u64,
    due: Option<Instant>,
}

impl Autosave {
    pub(super) fn due(&mut self, ui: &mut Ui<'_>, candidates: &[(u64, u64)]) -> Option<u64> {
        let now = Instant::now();
        let (ready, next) = self.scan(now, candidates);
        if ready.is_some() {
            ui.request_repaint();
        }
        if self.next_wake.is_some_and(|scheduled| scheduled <= now) {
            self.next_wake = None;
        }
        if let Some(at) = next
            && self.next_wake.is_none_or(|scheduled| scheduled > at)
        {
            let waker = ui.waker();
            if std::thread::Builder::new()
                .name("NoteBoard autosave timer".into())
                .spawn(move || {
                    std::thread::sleep(at.saturating_duration_since(Instant::now()));
                    waker.wake();
                })
                .is_ok()
            {
                self.next_wake = Some(at);
            }
        }
        ready
    }

    fn scan(&mut self, now: Instant, candidates: &[(u64, u64)]) -> (Option<u64>, Option<Instant>) {
        let mut ready = None;
        let mut next = None;
        for &(tab, id) in candidates {
            let revision = self.tabs.entry(tab).or_insert(Revision {
                id,
                due: Some(now + IDLE),
            });
            if revision.id != id {
                *revision = Revision {
                    id,
                    due: Some(now + IDLE),
                };
            }
            let Some(due) = revision.due else { continue };
            if due <= now && ready.is_none() {
                revision.due = None;
                ready = Some(tab);
            } else {
                next = next.map_or(Some(due), |previous: Instant| Some(previous.min(due)));
            }
        }
        (ready, next)
    }

    pub(super) fn forget(&mut self, tab: u64) {
        self.tabs.remove(&tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_restart_idle_clock_and_failed_revision_is_not_retried() {
        let mut scheduler = Autosave::default();
        let now = Instant::now();
        assert_eq!(scheduler.scan(now, &[(9, 1)]).0, None);
        assert_eq!(scheduler.scan(now + IDLE, &[(9, 2)]).0, None);
        assert_eq!(scheduler.scan(now + IDLE * 2, &[(9, 2)]).0, Some(9));
        // The revision can be withheld while a save is in flight.
        scheduler.scan(now + IDLE * 3, &[]);
        assert_eq!(scheduler.scan(now + IDLE * 4, &[(9, 2)]).0, None);
        assert_eq!(scheduler.scan(now + IDLE * 4, &[(9, 3)]).0, None);
        assert_eq!(scheduler.scan(now + IDLE * 5, &[(9, 3)]).0, Some(9));
    }
}
