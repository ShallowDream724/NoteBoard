use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use cpui::Waker;

#[cfg(windows)]
#[path = "instance_windows.rs"]
mod windows;

#[cfg(windows)]
pub(crate) use windows::{Startup, bring_to_front, show_error, start};

#[derive(Clone, Default)]
pub(crate) struct Inbox(Arc<Mutex<Queue>>);

#[derive(Default)]
struct Queue {
    pending: VecDeque<Vec<PathBuf>>,
    bytes: usize,
    waker: Option<Waker>,
    #[cfg(windows)]
    window: Option<isize>,
    closing: bool,
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    #[cfg(windows)]
    pub fn remember_window(&self) {
        if self.window().is_none()
            && let Some(hwnd) = crate::platform::window_handle()
        {
            self.lock().window = Some(hwnd);
        }
    }

    #[cfg(windows)]
    fn window(&self) -> Option<isize> {
        self.lock().window
    }

    pub fn take(&self, waker: Waker, ready: bool) -> VecDeque<Vec<PathBuf>> {
        let mut queue = self.lock();
        queue.waker = Some(waker);
        if ready {
            queue.bytes = 0;
            std::mem::take(&mut queue.pending)
        } else {
            VecDeque::new()
        }
    }

    /// An accepted request gets a UI frame even if the window started closing.
    pub fn close_when_idle(&self) -> bool {
        let mut queue = self.lock();
        if !queue.pending.is_empty() {
            let waker = queue.waker.clone();
            drop(queue);
            if let Some(waker) = waker {
                waker.wake();
            }
            return false;
        }
        queue.closing = true;
        true
    }

    #[cfg(windows)]
    pub(super) fn push(&self, paths: Vec<PathBuf>, bytes: usize) -> Result<(), PushError> {
        let waker = {
            let mut queue = self.lock();
            if queue.closing {
                return Err(PushError::Closing);
            }
            if queue.pending.len() >= 256 || queue.bytes + bytes > 16 * 1024 * 1024 {
                return Err(PushError::Full);
            }
            queue.bytes += bytes;
            queue.pending.push_back(paths);
            queue.waker.clone()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }
}

#[cfg(windows)]
pub(super) enum PushError {
    Closing,
    Full,
}
