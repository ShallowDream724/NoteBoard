use cpui::Waker;
use noteboard_workspace::navigation::{FolderMenu, WorkspaceFiles, folder_menu, workspace_files};
use std::{
    collections::{HashSet, VecDeque},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
};

pub(crate) mod symbols;

const MAX_RECENT: usize = 32;
pub(crate) const RESULT_LIMIT: usize = 50;
pub(crate) const JUMP_HISTORY_LIMIT: usize = 20;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Mode {
    Files,
    Commands,
    Document,
}

#[derive(Clone, Copy)]
pub(crate) enum DestinationKind {
    Heading(usize),
    Bookmark,
    Function,
    Class,
    Type,
    Section,
    Key,
    Element,
}

impl DestinationKind {
    pub fn detail(self, line: Option<usize>) -> String {
        let label = match self {
            Self::Heading(level) => return format!("标题 {level}"),
            Self::Bookmark => "书签",
            Self::Function => "函数",
            Self::Class => "类",
            Self::Type => "类型",
            Self::Section => "节",
            Self::Key => "键",
            Self::Element => "元素 ID",
        };
        line.map_or_else(|| label.to_owned(), |line| format!("{label} · 第 {line} 行"))
    }
}

#[derive(Clone)]
pub(crate) struct Destination {
    pub kind: DestinationKind,
    pub label: String,
    pub range: std::ops::Range<usize>,
    pub line: Option<usize>,
    pub preview: String,
}

pub(crate) fn preview(text: &str) -> String {
    let mut chars = text.chars();
    let mut result: String = chars.by_ref().take(160).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result.trim().to_owned()
}

pub(crate) struct Navigator {
    pub mode: Option<Mode>,
    pub query: String,
    pub selection: usize,
    pub focus: bool,
    pub document_context: Option<(crate::tab::TabId, crate::session::View)>,
    pub browser: Option<Browser>,
    pub recent: VecDeque<PathBuf>,
    persist: bool,
    recent_changed: bool,
    index: Option<Index>,
    worker: Option<Worker>,
    next_ticket: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct IndexKey {
    pub root: PathBuf,
    pub generation: u64,
    pub show_hidden: bool,
}

struct Index {
    key: IndexKey,
    ticket: u64,
    cancelled: Arc<AtomicBool>,
    result: Option<io::Result<WorkspaceFiles>>,
    ranked: Option<(String, Vec<PathBuf>)>,
}

pub(crate) struct Browser {
    pub anchor: PathBuf,
    pub current: PathBuf,
    trail: Vec<PathBuf>,
    ticket: u64,
    pub result: Option<io::Result<FolderMenu>>,
}

enum Request {
    Index(IndexKey, Arc<AtomicBool>),
    Folder(PathBuf, bool),
}

enum Response {
    Index(io::Result<WorkspaceFiles>),
    Folder(io::Result<FolderMenu>),
}

struct Worker {
    request: Sender<(u64, Request, Waker)>,
    complete: Receiver<(u64, Response)>,
}

impl Worker {
    fn new() -> Self {
        let (request, incoming) = channel::<(u64, Request, Waker)>();
        let (output, complete) = channel();
        std::thread::spawn(move || {
            while let Ok((ticket, query, waker)) = incoming.recv() {
                let result = match query {
                    Request::Index(key, cancelled) => {
                        if cancelled.load(Ordering::Relaxed) {
                            continue;
                        }
                        let result = workspace_files(&key.root, key.show_hidden, || {
                            !cancelled.load(Ordering::Relaxed)
                        });
                        if cancelled.load(Ordering::Relaxed) {
                            continue;
                        }
                        Response::Index(result)
                    }
                    Request::Folder(path, show_hidden) => {
                        Response::Folder(folder_menu(&path, show_hidden))
                    }
                };
                if output.send((ticket, result)).is_ok() {
                    waker.wake();
                }
            }
        });
        Self { request, complete }
    }
}

impl Navigator {
    pub fn new(persist: bool) -> Self {
        Self {
            mode: None,
            query: String::new(),
            selection: 0,
            focus: false,
            document_context: None,
            browser: None,
            recent: if persist {
                read_recent()
            } else {
                VecDeque::new()
            },
            persist,
            recent_changed: false,
            index: None,
            worker: None,
            next_ticket: 0,
        }
    }

    pub fn show(&mut self, mode: Mode) {
        if self.mode != Some(mode) {
            self.query.clear();
            self.selection = 0;
            self.cancel_index();
        }
        self.browser = None;
        self.mode = Some(mode);
        self.focus = true;
    }

    pub fn close(&mut self) {
        self.mode = None;
        self.document_context = None;
        self.cancel_index();
    }

    fn request(&mut self, query: Request, waker: Waker) -> u64 {
        self.next_ticket += 1;
        let worker = self.worker.get_or_insert_with(Worker::new);
        let _ = worker.request.send((self.next_ticket, query, waker));
        self.next_ticket
    }

    fn cancel_index(&mut self) {
        if let Some(index) = self.index.take() {
            index.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub fn poll(&mut self) {
        let Some(worker) = &self.worker else { return };
        while let Ok((ticket, result)) = worker.complete.try_recv() {
            match result {
                Response::Index(result) => {
                    if let Some(index) = self.index.as_mut().filter(|index| index.ticket == ticket)
                    {
                        index.result = Some(result);
                    }
                }
                Response::Folder(result) => {
                    if let Some(browser) = self
                        .browser
                        .as_mut()
                        .filter(|browser| browser.ticket == ticket)
                    {
                        browser.result = Some(result);
                    }
                }
            }
        }
    }

    pub fn request_index(&mut self, scope: Option<IndexKey>, waker: Waker) {
        let Some(scope) =
            scope.filter(|_| self.mode == Some(Mode::Files) && !self.query.trim().is_empty())
        else {
            return;
        };
        if self.index.as_ref().is_some_and(|index| index.key == scope) {
            return;
        }
        self.cancel_index();
        let cancelled = Arc::new(AtomicBool::new(false));
        let ticket = self.request(Request::Index(scope.clone(), cancelled.clone()), waker);
        self.index = Some(Index {
            key: scope,
            ticket,
            cancelled,
            result: None,
            ranked: None,
        });
    }

    pub fn index(&self) -> Option<&io::Result<WorkspaceFiles>> {
        if self.mode == Some(Mode::Files) && !self.query.trim().is_empty() {
            return self.index.as_ref().and_then(|index| index.result.as_ref());
        }
        None
    }

    pub fn loading_index(&self) -> bool {
        self.index
            .as_ref()
            .is_some_and(|index| index.result.is_none())
            && !self.query.trim().is_empty()
    }

    pub fn workspace_matches(&mut self) -> &[PathBuf] {
        let Some(index) = self
            .index
            .as_mut()
            .filter(|_| !self.query.trim().is_empty())
        else {
            return &[];
        };
        let Some(Ok(files)) = &index.result else {
            return &[];
        };
        if !index
            .ranked
            .as_ref()
            .is_some_and(|(query, _)| query == &self.query)
        {
            let terms = search_terms(&self.query);
            let mut ranked: Vec<_> = files
                .paths
                .iter()
                .filter_map(|path| {
                    let name = path.file_name()?.to_string_lossy();
                    score(&terms, &name, &path.to_string_lossy()).map(|score| (score, path))
                })
                .collect();
            ranked.sort_unstable_by(|(left, a), (right, b)| {
                left.cmp(right)
                    .then_with(|| a.file_name().cmp(&b.file_name()))
                    .then_with(|| a.cmp(b))
            });
            index.ranked = Some((
                self.query.clone(),
                ranked
                    .into_iter()
                    .take(RESULT_LIMIT + MAX_RECENT)
                    .map(|(_, path)| path.clone())
                    .collect(),
            ));
        }
        index.ranked.as_ref().map_or(&[], |(_, paths)| paths)
    }

    pub fn start_browser(
        &mut self,
        anchor: PathBuf,
        directory: PathBuf,
        show_hidden: bool,
        waker: Waker,
    ) {
        if self
            .browser
            .as_ref()
            .is_some_and(|browser| browser.anchor == anchor)
        {
            return;
        }
        let ticket = self.request(Request::Folder(directory.clone(), show_hidden), waker);
        self.browser = Some(Browser {
            anchor,
            current: directory,
            trail: Vec::new(),
            ticket,
            result: None,
        });
    }

    pub fn browse(&mut self, path: Option<PathBuf>, show_hidden: bool, waker: Waker) {
        let Some(mut browser) = self.browser.take() else {
            return;
        };
        let next = if let Some(path) = path {
            browser.trail.push(browser.current.clone());
            Some(path)
        } else {
            browser.trail.pop()
        };
        if let Some(next) = next {
            browser.ticket = self.request(Request::Folder(next.clone(), show_hidden), waker);
            browser.current = next;
            browser.result = None;
        }
        self.browser = Some(browser);
    }

    pub fn remember(&mut self, path: &Path) {
        if self.recent.front().is_some_and(|first| first == path) {
            return;
        }
        self.recent.retain(|prior| prior != path);
        self.recent.push_front(path.to_path_buf());
        self.recent.truncate(MAX_RECENT);
        self.recent_changed = true;
    }

    pub fn forget(&mut self, path: &Path) {
        let before = self.recent.len();
        self.recent.retain(|prior| prior != path);
        if self.recent.len() != before {
            self.recent_changed = true;
            self.save_recent();
        }
    }

    pub fn save_recent(&self) {
        if self.persist
            && self.recent_changed
            && let Ok(directory) = noteboard_workspace::state_directory()
            && let Ok(data) = serde_json::to_vec(&self.recent)
            && let Err(error) =
                noteboard_workspace::write_state(&directory.join("recent.json"), &data)
        {
            eprintln!("无法保存最近文件：{error}");
        }
    }
}

impl Drop for Navigator {
    fn drop(&mut self) {
        self.cancel_index();
    }
}

impl Browser {
    pub fn can_go_back(&self) -> bool {
        !self.trail.is_empty()
    }
}

fn profile_bytes(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 256 * 1024).then_some(bytes)
}

fn read_recent() -> VecDeque<PathBuf> {
    let native = noteboard_workspace::state_directory()
        .ok()
        .map(|path| path.join("recent.json"));
    if let Some(result) = native
        .as_deref()
        .and_then(profile_bytes)
        .and_then(|bytes| serde_json::from_slice::<Vec<PathBuf>>(&bytes).ok())
    {
        return result
            .into_iter()
            .filter(|path| path.is_absolute())
            .take(MAX_RECENT)
            .collect();
    }
    let Some(profile) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return VecDeque::new();
    };
    #[derive(serde::Deserialize)]
    struct Legacy {
        files: Vec<LegacyPath>,
    }
    #[derive(serde::Deserialize)]
    struct LegacyPath {
        path: PathBuf,
    }
    profile_bytes(&profile.join("NoteBoard").join("recent.json"))
        .and_then(|bytes| serde_json::from_slice::<Legacy>(&bytes).ok())
        .into_iter()
        .flat_map(|profile| profile.files)
        .map(|file| file.path)
        .filter(|path| path.is_absolute())
        .take(MAX_RECENT)
        .collect()
}

pub(crate) fn search_terms(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).collect()
}

pub(crate) fn score(terms: &[String], label: &str, path: &str) -> Option<usize> {
    let (label, path) = (fold(label), fold(path));
    terms.iter().try_fold(0, |total, term| {
        let next = if label == *term {
            0
        } else if label.starts_with(term) {
            1
        } else if label.contains(term) {
            2
        } else if path.contains(term) {
            3
        } else if term.len() >= 2 && term.bytes().all(|ch| ch.is_ascii_alphanumeric()) {
            let mut label = label.bytes();
            if !term
                .bytes()
                .all(|ch| label.any(|candidate| candidate == ch))
            {
                return None;
            }
            4
        } else {
            return None;
        };
        Some(total + next)
    })
}

pub(crate) fn unique_paths<'a>(
    paths: impl IntoIterator<Item = &'a PathBuf>,
) -> impl Iterator<Item = &'a PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(move |path| seen.insert(fold(&path.to_string_lossy())))
}

fn fold(value: &str) -> String {
    value.to_lowercase().replace('\\', "/")
}
