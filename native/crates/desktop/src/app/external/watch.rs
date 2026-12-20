use super::path_key;
use cpui::Waker;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub(super) const QUIET: Duration = Duration::from_millis(160);
const MAX_WAIT: Duration = Duration::from_millis(800);

#[derive(Clone, Copy)]
pub(super) struct Clock {
    pub first: Instant,
    pub last: Instant,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Self { first: now, last: now }
    }

    pub fn deadline(self) -> Instant {
        (self.last + QUIET).min(self.first + MAX_WAIT)
    }
}

#[derive(Default)]
pub(super) struct Notifications {
    pub paths: HashMap<String, Clock>,
    pub rescan: bool,
    pub watch_error: bool,
}

impl Notifications {
    fn record(&mut self, event: notify::Result<Event>) {
        let event = match event {
            Ok(event) if !matches!(event.kind, EventKind::Access(_)) => event,
            Ok(_) => return,
            Err(_) => {
                self.rescan = true;
                self.watch_error = true;
                return;
            }
        };
        self.rescan |= event.need_rescan();
        let now = Instant::now();
        for path in event.paths {
            if self.paths.len() >= 4096 {
                self.rescan = true;
                break;
            }
            self.paths
                .entry(path_key(&path))
                .and_modify(|clock| clock.last = now)
                .or_insert(Clock::new(now));
        }
    }
}

pub(super) fn affects(paths: &HashMap<String, Clock>, file: &Path) -> bool {
    file.ancestors().any(|path| paths.contains_key(&path_key(path)))
}

#[derive(Default)]
pub(super) struct DirectoryWatch {
    watcher: Option<RecommendedWatcher>,
    watched: BTreeSet<PathBuf>,
}

impl DirectoryWatch {
    pub fn update(
        &mut self,
        requested: BTreeSet<PathBuf>,
        reset: bool,
        inbox: &Arc<Mutex<Notifications>>,
        waker: &Waker,
    ) -> (bool, bool) {
        if requested.is_empty() {
            self.watcher = None;
            self.watched.clear();
            return (false, false);
        }
        if reset {
            self.watcher = None;
            self.watched.clear();
        }
        if self.watcher.is_none() {
            let inbox = inbox.clone();
            let wake = waker.clone();
            self.watcher = RecommendedWatcher::new(
                move |event| {
                    if let Ok(mut pending) = inbox.lock() {
                        pending.record(event);
                        if !pending.paths.is_empty() || pending.rescan {
                            wake.wake();
                        }
                    }
                },
                Config::default(),
            )
            .ok();
        }
        let Some(watcher) = &mut self.watcher else { return (false, true) };
        let mut by_key = HashMap::new();
        for path in &requested {
            if let Some(directory) = path.ancestors().find(|path| path.is_dir()) {
                by_key.insert(path_key(directory), directory.to_owned());
                // A parent watch detects atomic replacement of the watched directory.
                if let Some(parent) = directory.parent().filter(|parent| parent.is_dir()) {
                    by_key.insert(path_key(parent), parent.to_owned());
                }
            }
        }
        let desired = by_key.into_values().collect::<BTreeSet<_>>();
        for path in std::mem::take(&mut self.watched) {
            if desired.contains(&path) {
                self.watched.insert(path);
            } else {
                let _ = watcher.unwatch(&path);
            }
        }
        let mut registered = false;
        let mut failed = false;
        for path in desired.difference(&self.watched).cloned().collect::<Vec<_>>() {
            if watcher.watch(&path, RecursiveMode::NonRecursive).is_ok() {
                registered |= requested.contains(&path);
                self.watched.insert(path);
            } else {
                failed |= requested.contains(&path);
            }
        }
        (registered, failed)
    }
}

pub(super) fn drain_quiet(
    paths: &mut HashMap<String, Clock>,
    now: Instant,
) -> (HashSet<String>, Option<Instant>) {
    let mut ready = HashSet::new();
    let mut next = None;
    paths.retain(|path, clock| {
        let due = clock.deadline();
        if due <= now {
            ready.insert(path.clone());
            false
        } else {
            next = Some(next.map_or(due, |current: Instant| current.min(due)));
            true
        }
    });
    (ready, next)
}
