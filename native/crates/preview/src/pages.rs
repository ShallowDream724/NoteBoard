//! A latest-viewport queue. Replacing it discards traversed pages during fast scrolling.
use crate::{Pixels, pdf::PdfFile};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub index: u32,
    pub width: u32,
}

pub enum PageEvent {
    Opened { count: u32, first_size: (f32, f32) },
    Failed(String),
    Page(PageRequest, Result<Pixels, String>),
}

#[derive(Default)]
struct Queue {
    stopped: bool,
    active: Option<PageRequest>,
    pending: VecDeque<PageRequest>,
}

pub struct PageReader {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    receiver: mpsc::Receiver<PageEvent>,
}

impl PageReader {
    pub fn start(path: PathBuf, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let thread_queue = queue.clone();
        // Bounds the handoff if the application is minimized or rendering a different tab.
        let (sender, receiver) = mpsc::sync_channel(2);
        std::thread::Builder::new()
            .name("NoteBoard PDF".into())
            .spawn(move || {
                let send = |event| {
                    if sender.send(event).is_err() {
                        return false;
                    }
                    wake();
                    true
                };
                let document = match PdfFile::open(&path).and_then(|doc| {
                    let count = doc.len()?;
                    let size = doc.page_size(0)?;
                    Ok((doc, count, size))
                }) {
                    Ok((doc, count, first_size)) => {
                        if !send(PageEvent::Opened { count, first_size }) {
                            return;
                        }
                        doc
                    }
                    Err(error) => {
                        send(PageEvent::Failed(error.to_string()));
                        return;
                    }
                };
                let (lock, signal) = &*thread_queue;
                loop {
                    let mut queue = lock.lock().expect("PDF request queue");
                    while !queue.stopped && queue.pending.is_empty() {
                        queue = signal.wait(queue).expect("PDF request queue");
                    }
                    if queue.stopped {
                        break;
                    }
                    let request = queue.pending.pop_front().expect("queued page");
                    queue.active = Some(request);
                    drop(queue);
                    let page = document
                        .render(request.index, request.width)
                        .map_err(|e| e.to_string());
                    if !send(PageEvent::Page(request, page)) {
                        break;
                    }
                    lock.lock().expect("PDF request queue").active = None;
                }
            })?;
        Ok(Self { queue, receiver })
    }

    pub fn request(&self, visible: &[PageRequest]) {
        let (lock, notify) = &*self.queue;
        let mut queue = lock.lock().expect("PDF request queue");
        let active = queue.active;
        queue.pending.clear();
        queue
            .pending
            .extend(visible.iter().copied().filter(|page| Some(*page) != active));
        notify.notify_one();
    }

    pub fn events(&self) -> impl Iterator<Item = PageEvent> + '_ {
        self.receiver.try_iter()
    }
}

impl Drop for PageReader {
    fn drop(&mut self) {
        let (lock, notify) = &*self.queue;
        if let Ok(mut queue) = lock.lock() {
            queue.stopped = true;
        }
        notify.notify_one();
        // The receiver drops next, waking any blocked sender. Closing a window never joins a render.
    }
}
