use cpui::Waker;
use noteboard_workspace::navigation::{FolderMenu, folder_menu};
use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
};

const MAX_CACHED_FOLDERS: usize = 32;
const MAX_INACTIVE_ROWS: usize = 16_384;

type FolderResult = io::Result<Arc<FolderMenu>>;

#[derive(Default)]
pub(super) struct Folders {
    show_hidden: Option<bool>,
    cached: VecDeque<Cached>,
    pending: Option<Pending>,
    worker: Option<FolderWorker>,
}

struct Cached {
    path: PathBuf,
    result: FolderResult,
    visited: bool,
}

struct Pending {
    job: Arc<FolderJob>,
    visited: bool,
}

struct FolderJob {
    path: PathBuf,
    show_hidden: bool,
    cancelled: AtomicBool,
    result: Mutex<Option<FolderResult>>,
}

impl FolderJob {
    fn still_needed(&self) -> bool {
        !self.cancelled.load(Ordering::Relaxed)
    }
}

type FolderRequest = (Arc<FolderJob>, Waker);

struct FolderWorker {
    latest: Arc<Mutex<Option<FolderRequest>>>,
    ready: SyncSender<()>,
}

impl FolderWorker {
    fn new() -> Self {
        let latest = Arc::new(Mutex::new(None::<FolderRequest>));
        let (ready, incoming) = sync_channel(1);
        let requests = Arc::clone(&latest);
        std::thread::spawn(move || {
            while incoming.recv().is_ok() {
                let request = requests.lock().unwrap().take();
                let Some((job, waker)) = request else {
                    continue;
                };
                let result = folder_menu(&job.path, job.show_hidden, || job.still_needed());
                if job.still_needed() {
                    *job.result.lock().unwrap() = Some(result.map(Arc::new));
                    waker.wake();
                }
            }
        });
        Self { latest, ready }
    }

    fn request(&self, job: Arc<FolderJob>, waker: Waker) {
        // Only the latest queued hover may run after the current scan is cancelled.
        *self.latest.lock().unwrap() = Some((job, waker));
        let _ = self.ready.try_send(());
    }
}

impl Folders {
    pub(super) fn get(
        &mut self,
        path: &Path,
        show_hidden: bool,
        waker: Waker,
    ) -> Option<&FolderResult> {
        if self.show_hidden != Some(show_hidden) {
            self.clear();
            self.show_hidden = Some(show_hidden);
        }
        if let Some(index) = self.cached.iter().position(|cached| cached.path == path) {
            if self.cached[index].visited {
                return Some(&self.cached[index].result);
            }
            let mut cached = self.cached.remove(index).unwrap();
            cached.visited = true;
            self.cached.push_front(cached);
            return self.cached.front().map(|cached| &cached.result);
        }
        if let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.job.path == path)
        {
            pending.visited = true;
            return None;
        }

        self.cancel_pending();
        let job = Arc::new(FolderJob {
            path: path.to_path_buf(),
            show_hidden,
            cancelled: AtomicBool::new(false),
            result: Mutex::new(None),
        });
        self.worker
            .get_or_insert_with(FolderWorker::new)
            .request(Arc::clone(&job), waker);
        self.pending = Some(Pending { job, visited: true });
        None
    }

    pub(super) fn poll(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| !pending.visited)
        {
            self.cancel_pending();
        }
        let result = self.pending.as_mut().and_then(|pending| {
            pending.visited = false;
            pending.job.result.lock().unwrap().take()
        });
        if let Some(result) = result {
            let pending = self.pending.take().unwrap();
            self.cached.push_front(Cached {
                path: pending.job.path.clone(),
                result,
                visited: true,
            });
        }

        // Keep the previous frame's full menu path even if it exceeds the recent-folder budget.
        let visited_count = self.cached.iter().filter(|cached| cached.visited).count();
        let mut slots = MAX_CACHED_FOLDERS.saturating_sub(visited_count);
        let mut rows = MAX_INACTIVE_ROWS;
        self.cached.retain_mut(|cached| {
            if std::mem::take(&mut cached.visited) {
                return true;
            }
            let count = cached.result.as_ref().map_or(0, |menu| menu.entries.len());
            if slots == 0 || rows < count {
                return false;
            }
            slots -= 1;
            rows -= count;
            true
        });
    }

    pub(super) fn clear(&mut self) {
        self.cancel_pending();
        self.cached.clear();
        self.show_hidden = None;
    }

    fn cancel_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.job.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        self.cancel_pending();
    }
}
