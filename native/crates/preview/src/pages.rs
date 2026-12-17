//! Delivers the visible pages before cataloguing the rest of a file.
use crate::{
    Pixels,
    pdf::{PageRaster, PageSize, PdfFile},
    pdf_text::PageText,
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, mpsc},
};

const METADATA_BATCH: u32 = 32;
const MAX_COPY_BYTES: usize = 4 * 1024 * 1024;
const MAX_COPY_PAGES: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub index: u32,
    pub raster: PageRaster,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    pub page: u32,
    pub offset: usize,
}

pub enum PageEvent {
    Opened {
        count: u32,
        first_size: PageSize,
        selection_allowed: bool,
    },
    Failed(String),
    Page {
        request: PageRequest,
        size: Option<PageSize>,
        bitmap: Result<Pixels, String>,
    },
    Sizes(Vec<(u32, PageSize)>),
    Text(u32, Result<PageText, String>),
    Copied(Result<String, String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Render(PageRequest),
    Text(u32),
    Copy(TextPosition, TextPosition),
}

#[derive(Default)]
struct Queue {
    stopped: bool,
    active: Option<Work>,
    pending: VecDeque<Work>,
    copy: Option<Work>,
}

pub struct PageReader {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    receiver: mpsc::Receiver<PageEvent>,
}

impl PageReader {
    pub fn start(path: PathBuf, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let thread_queue = queue.clone();
        // Bounds a handoff even after the tab is minimized or loses focus.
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
                read_document(path, &thread_queue, send);
            })?;
        Ok(Self { queue, receiver })
    }

    pub fn request(&self, render: &[PageRequest], text: &[u32]) {
        let (lock, notify) = &*self.queue;
        let mut queue = lock.lock().expect("PDF request queue");
        let active = queue.active;
        queue.pending.clear();
        queue.pending.extend(
            render
                .iter()
                .copied()
                .map(Work::Render)
                .chain(text.iter().copied().map(Work::Text))
                .filter(|work| Some(*work) != active),
        );
        notify.notify_one();
    }

    pub fn copy(&self, a: TextPosition, b: TextPosition) {
        let (lock, notify) = &*self.queue;
        lock.lock().expect("PDF request queue").copy = Some(Work::Copy(a.min(b), a.max(b)));
        notify.notify_one();
    }

    pub fn events(&self) -> impl Iterator<Item = PageEvent> + '_ {
        self.receiver.try_iter()
    }
}

fn read_document(path: PathBuf, queue: &(Mutex<Queue>, Condvar), send: impl Fn(PageEvent) -> bool) {
    let (document, count) = match open_document(path) {
        Ok((doc, count, first_size)) => {
            if !send(PageEvent::Opened {
                count,
                first_size,
                selection_allowed: doc.selection_allowed(),
            }) {
                return;
            }
            (doc, count)
        }
        Err(error) => {
            send(PageEvent::Failed(error));
            return;
        }
    };
    let (lock, signal) = queue;
    let mut next_size = 1;
    loop {
        let mut state = lock.lock().expect("PDF request queue");
        while !state.stopped
            && state.pending.is_empty()
            && state.copy.is_none()
            && next_size >= count
        {
            state = signal.wait(state).expect("PDF request queue");
        }
        if state.stopped {
            break;
        }
        let work = state.copy.take().or_else(|| state.pending.pop_front());
        state.active = work;
        drop(state);
        let event = match work {
            Some(Work::Render(request)) => render_page(&document, request),
            Some(Work::Text(index)) => PageEvent::Text(index, document.text(index)),
            Some(Work::Copy(start, end)) => {
                PageEvent::Copied(copy_range(&document, start, end, || {
                    lock.lock().expect("PDF request queue").stopped
                }))
            }
            None => {
                let stop = (next_size + METADATA_BATCH).min(count);
                let mut sizes = Vec::new();
                while next_size < stop {
                    if let Ok(size) = document.page_size(next_size) {
                        sizes.push((next_size, size));
                    }
                    next_size += 1;
                    let state = lock.lock().expect("PDF request queue");
                    if state.stopped || !state.pending.is_empty() || state.copy.is_some() {
                        break;
                    }
                }
                if sizes.is_empty() {
                    continue;
                }
                PageEvent::Sizes(sizes)
            }
        };
        if !send(event) {
            break;
        }
        lock.lock().expect("PDF request queue").active = None;
    }
}

fn open_document(path: PathBuf) -> Result<(PdfFile, u32, PageSize), String> {
    let document = PdfFile::open(&path)?;
    let count = document.len()?;
    if count == 0 {
        return Err("PDF 没有可读取的页面".into());
    }
    let first_size = document.page_size(0)?;
    Ok((document, count, first_size))
}

fn render_page(document: &PdfFile, request: PageRequest) -> PageEvent {
    match document.page_size(request.index) {
        Ok(size) => PageEvent::Page {
            request,
            size: Some(size),
            bitmap: document.render_page(request.index, size, request.raster),
        },
        Err(error) => PageEvent::Page {
            request,
            size: None,
            bitmap: Err(error),
        },
    }
}

fn copy_range(
    document: &PdfFile,
    start: TextPosition,
    end: TextPosition,
    stopped: impl Fn() -> bool,
) -> Result<String, String> {
    if start == end {
        return Ok(String::new());
    }
    if end.page.saturating_sub(start.page) >= MAX_COPY_PAGES {
        return Err("所选 PDF 页数过多，请分段复制".into());
    }
    let mut selected = String::new();
    for page in start.page..=end.page {
        if stopped() {
            return Ok(String::new());
        }
        let text = document.text(page)?;
        let from = if page == start.page { start.offset } else { 0 };
        let to = if page == end.page {
            end.offset
        } else {
            text.len()
        };
        let value = text.extract(from..to);
        if !selected.is_empty() && !value.is_empty() && !selected.ends_with('\n') {
            selected.push('\n');
        }
        if selected.len() + value.len() > MAX_COPY_BYTES {
            return Err("所选 PDF 文本过多，请分段复制".into());
        }
        selected.push_str(&value.replace("\r\n", "\n").replace('\r', "\n"));
    }
    Ok(selected)
}

impl Drop for PageReader {
    fn drop(&mut self) {
        let (lock, notify) = &*self.queue;
        if let Ok(mut queue) = lock.lock() {
            queue.stopped = true;
        }
        notify.notify_one();
        // The receiver drops next, waking any blocked sender. Closing never joins a render.
    }
}
