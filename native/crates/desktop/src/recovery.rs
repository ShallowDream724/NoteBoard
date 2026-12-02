//! Durable editor snapshots, independent of writes to the original document.
use crate::{
    session::{SavedTab, Session, View},
    source::LineEnding,
    tab::{Tab, TabId},
};
use cpui::{Ui, Waker};
use noteboard_workspace::Encoding;
use ropey::Rope;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant, SystemTime},
};

const IDLE: Duration = Duration::from_millis(650);
const IDENTITY: &str = ".cpui-crash-draft";
const VERSION: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Revision {
    source: (u64, Option<u64>),
    block: Option<(u64, Option<u64>)>,
}

impl Revision {
    pub fn of(tab: &Tab) -> Option<Self> {
        let loaded = tab.ready()?;
        Some(Self {
            source: (loaded.source.revision(), loaded.source.last_edit_order()),
            block: loaded
                .block
                .as_ref()
                .map(|block| (block.source.revision(), block.source.last_edit_order())),
        })
    }
}

struct Observation {
    revision: Revision,
    due: Option<Instant>,
    writing: Option<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Metadata {
    version: u8,
    title: String,
    original: Option<PathBuf>,
    view: View,
    caret: usize,
    encoding: Option<Encoding>,
    ending: Option<LineEnding>,
    body: String,
    native: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Reopen {
    pub body: PathBuf,
    pub native: Option<PathBuf>,
    pub ending: Option<LineEnding>,
}

struct Snapshot {
    metadata: Metadata,
    source: Rope,
    block: Option<(Range<usize>, Rope)>,
    native: Option<Arc<str>>,
}

impl Snapshot {
    fn of(tab: &Tab) -> Option<Self> {
        let loaded = tab.ready()?;
        let title = tab
            .restored_draft
            .as_ref()
            .filter(|draft| managed(&draft.identity))
            .and_then(|draft| draft.identity.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| tab.title.clone());
        Some(Self {
            metadata: Metadata {
                version: VERSION,
                title,
                original: tab.resource_path().map(Path::to_owned),
                view: tab.view,
                caret: loaded.source.caret(),
                encoding: loaded
                    .file
                    .as_ref()
                    .map(|file| file.encoding())
                    .or(tab.preferred_encoding),
                ending: loaded.source.output_line_ending(),
                body: String::new(),
                native: None,
            },
            source: loaded.source.text_rope().clone(),
            block: loaded
                .block
                .as_ref()
                .filter(|block| !block.source.is_saved())
                .map(|block| (block.range.clone(), block.source.text_rope().clone())),
            native: loaded
                .note
                .as_ref()
                .and_then(|note| note.document.recovery_origin()),
        })
    }
}

struct Published {
    metadata: Metadata,
    native: Option<Arc<str>>,
}

struct State {
    live: bool,
    published: Option<Published>,
}

struct Slot {
    manifest: PathBuf,
    state: Mutex<State>,
}

impl Slot {
    fn new(manifest: PathBuf, metadata: Option<Metadata>) -> Self {
        Self {
            manifest,
            state: Mutex::new(State {
                live: true,
                published: metadata.map(|metadata| Published {
                    metadata,
                    native: None,
                }),
            }),
        }
    }

    fn directory(&self) -> &Path {
        self.manifest.parent().expect("recovery manifest directory")
    }

    fn reopen(&self) -> Option<Reopen> {
        let state = self.state.lock().expect("recovery slot");
        let kept = &state.published.as_ref()?.metadata;
        Some(Reopen {
            body: self.directory().join(&kept.body),
            native: kept.native.as_ref().map(|name| self.directory().join(name)),
            ending: kept.ending,
        })
    }

    fn write(&self, mut draft: Snapshot) -> io::Result<()> {
        let dir = self.directory();
        if let Some((range, block)) = draft.block.take() {
            let start = draft
                .source
                .try_byte_to_char(range.start)
                .map_err(io::Error::other)?;
            let end = draft
                .source
                .try_byte_to_char(range.end)
                .map_err(io::Error::other)?;
            draft.source.remove(start..end);
            let text = block.to_string();
            draft.source.insert(start, &text);
        }
        let previous_native = draft.native.as_ref().and_then(|native| {
            let state = self.state.lock().expect("recovery slot");
            let current = state.published.as_ref()?;
            Arc::ptr_eq(current.native.as_ref()?, native)
                .then(|| current.metadata.native.clone())
                .flatten()
        });
        let source = blob(dir, "body-", |writer| {
            writer.write_all(Encoding::Utf8Bom.bom())?;
            for chunk in draft.source.chunks() {
                writer.write_all(chunk.as_bytes())?;
            }
            Ok(())
        })?;
        let native = draft
            .native
            .as_ref()
            .filter(|_| previous_native.is_none())
            .map(|bytes| {
                blob(dir, "native-", |writer| {
                    writer.write_all(Encoding::Utf8Bom.bom())?;
                    writer.write_all(bytes.as_bytes())
                })
            })
            .transpose()?;
        draft.metadata.body = source.name.clone();
        draft.metadata.native = native
            .as_ref()
            .map(|blob| blob.name.clone())
            .or(previous_native);
        let data = serde_json::to_vec(&draft.metadata).map_err(io::Error::other)?;
        let mut state = self.state.lock().expect("recovery slot");
        if !state.live {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "暂存已取消"));
        }
        // Each blob is synchronized before its name is published atomically.
        noteboard_workspace::write_state(&self.manifest, &data)?;
        source.commit();
        if let Some(native) = native {
            native.commit();
        }
        let old = state.published.replace(Published {
            metadata: draft.metadata,
            native: draft.native,
        });
        if let Some(old) = old {
            let new = &state
                .published
                .as_ref()
                .expect("published recovery")
                .metadata;
            let _ = fs::remove_file(dir.join(old.metadata.body));
            if old.metadata.native != new.native
                && let Some(name) = old.metadata.native
            {
                let _ = fs::remove_file(dir.join(name));
            }
        }
        Ok(())
    }

    fn close(&self, retain: bool) -> io::Result<()> {
        let mut state = self.state.lock().expect("recovery slot");
        state.live = false;
        if !retain {
            match fs::remove_file(&self.manifest) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            if let Some(published) = state.published.take() {
                for name in
                    std::iter::once(published.metadata.body).chain(published.metadata.native)
                {
                    let _ = fs::remove_file(self.directory().join(name));
                }
            }
        }
        Ok(())
    }
}

struct Blob {
    path: tempfile::TempPath,
    name: String,
}

impl Blob {
    fn commit(mut self) {
        // Disable the temporary guard after the manifest owns this exact file.
        self.path.disable_cleanup(true);
    }
}

fn blob(
    dir: &Path,
    prefix: &str,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Blob> {
    let mut temporary = tempfile::Builder::new().prefix(prefix).tempfile_in(dir)?;
    {
        let mut writer = io::BufWriter::with_capacity(64 * 1024, temporary.as_file_mut());
        write(&mut writer)?;
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    let name = temporary
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .expect("UTF-8 recovery blob name")
        .to_owned();
    Ok(Blob {
        path: temporary.into_temp_path(),
        name,
    })
}

struct Job {
    id: TabId,
    ticket: u64,
    slot: Arc<Slot>,
    draft: Snapshot,
    wake: Waker,
}

pub(crate) struct Completion {
    pub id: TabId,
    pub ticket: u64,
    pub result: io::Result<()>,
}

struct Writer {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Completion>,
}

impl Writer {
    fn start() -> io::Result<Self> {
        let (jobs, requests) = mpsc::channel::<Job>();
        let (finished, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("NoteBoard recovery writer".into())
            .spawn(move || {
                for job in requests {
                    let result = job.slot.write(job.draft);
                    if finished
                        .send(Completion {
                            id: job.id,
                            ticket: job.ticket,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    job.wake.wake();
                }
            })?;
        Ok(Self { jobs, done })
    }
}

#[derive(Default)]
pub(crate) struct Recovery {
    directory: PathBuf,
    writer: Option<Writer>,
    slots: HashMap<TabId, Arc<Slot>>,
    unclaimed: HashMap<PathBuf, Arc<Slot>>,
    observed: HashMap<TabId, Observation>,
    retained: HashSet<TabId>,
    next_ticket: u64,
    next_wake: Option<Instant>,
}

impl Recovery {
    pub fn available(&self) -> bool {
        self.writer.is_some()
    }

    pub fn open(session: &mut Session) -> io::Result<(Self, usize)> {
        let directory = noteboard_workspace::state_directory()?.join("crash-drafts");
        fs::create_dir_all(&directory)?;
        let mut recovery = Self {
            directory,
            writer: Some(Writer::start()?),
            ..Self::default()
        };
        let errors = recovery.restore(session)?;
        Ok((recovery, errors))
    }

    fn restore(&mut self, session: &mut Session) -> io::Result<usize> {
        let files = fs::read_dir(&self.directory)?;
        let mut errors = 0;
        let mut restored = Vec::new();
        for entry in files {
            let Ok(entry) = entry else {
                errors += 1;
                continue;
            };
            let manifest = entry.path();
            if manifest.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match read_record(&manifest) {
                Ok(metadata) => {
                    let changed = entry
                        .metadata()
                        .and_then(|meta| meta.modified())
                        .unwrap_or(SystemTime::UNIX_EPOCH);
                    restored.push((changed, manifest, metadata));
                }
                Err(_) => errors += 1,
            }
        }
        restored.sort_by_key(|row| row.0);
        let previous_active = session.active.clone();
        let mut selected = None;
        let mut latest = None;
        session.tabs.retain(|tab| !managed(&tab.path));
        for (_, manifest, metadata) in restored {
            let name = Path::new(&metadata.title)
                .file_name()
                .expect("validated recovery title");
            let key = Path::new(IDENTITY)
                .join(manifest.file_stem().expect("manifest name"))
                .join(name);
            let source = self.directory.join(&metadata.body);
            if previous_active
                .as_ref()
                .is_some_and(|path| path == &key || metadata.original.as_ref() == Some(path))
            {
                selected = Some(key.clone());
            }
            latest = Some(key.clone());
            session.tabs.push(SavedTab {
                path: key.clone(),
                view: metadata.view,
                caret: metadata.caret,
                restored_draft: Some(source),
                encoding: metadata.encoding,
                legacy_utf16: None,
            });
            self.unclaimed
                .insert(key, Arc::new(Slot::new(manifest, Some(metadata))));
        }
        if let Some(active) = selected.or(latest) {
            session.active = Some(active);
        }
        Ok(errors)
    }

    pub fn claim(&mut self, id: TabId, identity: &Path) -> Option<PathBuf> {
        let slot = self.unclaimed.remove(identity)?;
        let original = slot
            .state
            .lock()
            .expect("recovery slot")
            .published
            .as_ref()
            .and_then(|published| published.metadata.original.clone());
        self.slots.insert(id, slot);
        original
    }

    pub fn reopen(&self, id: TabId) -> Option<Reopen> {
        self.slots.get(&id)?.reopen()
    }

    pub fn checkpoint(&mut self, tab: &Tab, ui: &Ui<'_>) -> io::Result<u64> {
        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| io::Error::other("本次启动未启用恢复暂存"))?;
        let revision = Revision::of(tab).ok_or_else(|| io::Error::other("文档仍在读取"))?;
        let draft = Snapshot::of(tab).ok_or_else(|| io::Error::other("未取得可暂存正文"))?;
        let slot = self.slots.entry(tab.id).or_insert_with(|| {
            let epoch = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = self.directory.join(format!(
                "draft-{}-{epoch}-{}.json",
                std::process::id(),
                tab.id
            ));
            Arc::new(Slot::new(path, None))
        });
        self.next_ticket += 1;
        let ticket = self.next_ticket;
        writer
            .jobs
            .send(Job {
                id: tab.id,
                ticket,
                slot: slot.clone(),
                draft,
                wake: ui.waker(),
            })
            .map_err(|_| io::Error::other("恢复暂存后台已退出"))?;
        self.observed.insert(
            tab.id,
            Observation {
                revision,
                due: None,
                writing: Some(ticket),
            },
        );
        Ok(ticket)
    }

    pub fn poll(&mut self) -> Vec<Completion> {
        let completed = self
            .writer
            .as_ref()
            .map_or_else(Vec::new, |writer| writer.done.try_iter().collect());
        for work in &completed {
            if let Some(observed) = self.observed.get_mut(&work.id)
                && observed.writing == Some(work.ticket)
            {
                observed.writing = None;
            }
        }
        completed
    }

    pub fn observe(&mut self, tabs: &[Tab], ui: &Ui<'_>) -> io::Result<()> {
        if self.writer.is_none() {
            return Ok(());
        }
        let now = Instant::now();
        let mut next = None;
        let mut failure = None;
        for tab in tabs {
            let Some(revision) = Revision::of(tab) else {
                continue;
            };
            if !tab.dirty() {
                if let Err(error) = self.close(tab.id, false) {
                    failure = Some(error);
                }
                continue;
            }
            let state = self.observed.entry(tab.id).or_insert(Observation {
                revision,
                due: Some(now + IDLE),
                writing: None,
            });
            if state.revision != revision {
                state.revision = revision;
                state.due.get_or_insert(now + IDLE);
            }
            let Some(due) = state.due.filter(|_| state.writing.is_none()) else {
                continue;
            };
            if due <= now {
                if let Err(error) = self.checkpoint(tab, ui) {
                    self.observed.get_mut(&tab.id).expect("observed draft").due = None;
                    failure = Some(error);
                }
            } else {
                next = Some(next.map_or(due, |other: Instant| other.min(due)));
            }
        }
        if self.next_wake.is_some_and(|wake| wake <= now) {
            self.next_wake = None;
        }
        if let Some(at) = next
            && self.next_wake.is_none_or(|wake| at < wake)
        {
            let wake = ui.waker();
            std::thread::Builder::new()
                .name("NoteBoard recovery timer".into())
                .spawn(move || {
                    std::thread::sleep(at.saturating_duration_since(Instant::now()));
                    wake.wake();
                })?;
            self.next_wake = Some(at);
        }
        failure.map_or(Ok(()), Err)
    }

    pub fn retain(&mut self, id: TabId) {
        self.retained.insert(id);
    }

    pub fn reset_retention(&mut self) {
        self.retained.clear();
    }

    pub fn close(&mut self, id: TabId, preserve: bool) -> io::Result<()> {
        self.observed.remove(&id);
        let retain = self.retained.remove(&id) || preserve;
        if let Some(slot) = self.slots.remove(&id) {
            slot.close(retain)?;
        }
        Ok(())
    }

    pub(crate) fn secondary(&self) -> io::Result<Self> {
        if !self.available() {
            return Ok(Self::default());
        }
        Ok(Self {
            directory: self.directory.clone(),
            writer: Some(Writer::start()?),
            ..Self::default()
        })
    }

    pub(crate) fn is_writing(&self, id: TabId) -> bool {
        self.observed
            .get(&id)
            .is_some_and(|state| state.writing.is_some())
    }

    pub(crate) fn transfer(&mut self, id: TabId, destination: &mut Self) {
        debug_assert!(!self.is_writing(id));
        if let Some(slot) = self.slots.remove(&id) {
            destination.slots.insert(id, slot);
        }
        if let Some(observed) = self.observed.remove(&id) {
            destination.observed.insert(id, observed);
        }
        if self.retained.remove(&id) {
            destination.retained.insert(id);
        }
    }
}

pub(crate) fn managed(identity: &Path) -> bool {
    identity.starts_with(IDENTITY)
}

fn read_record(path: &Path) -> io::Result<Metadata> {
    let file = fs::File::open(path)?;
    let metadata: Metadata =
        serde_json::from_reader(io::Read::take(file, 65_536)).map_err(io::Error::other)?;
    let dir = path.parent().expect("recovery directory");
    let blob_exists = |name: &str, prefix: &str| {
        name.starts_with(prefix)
            && Path::new(name).file_name().and_then(|value| value.to_str()) == Some(name)
            && dir.join(name).is_file()
    };
    if metadata.version != VERSION
        || Path::new(&metadata.title).file_name().is_none()
        || !blob_exists(&metadata.body, "body-")
        || metadata
            .native
            .as_ref()
            .is_some_and(|name| !blob_exists(name, "native-"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "恢复暂存记录无效",
        ));
    }
    Ok(metadata)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{format::FileKind, tab::OpenedTab};

    fn snapshot(title: &str, source: &str, native: Option<Arc<str>>) -> Snapshot {
        Snapshot {
            metadata: Metadata {
                version: VERSION,
                title: title.into(),
                original: None,
                view: View::Source,
                caret: 0,
                encoding: Some(Encoding::Gbk),
                ending: None,
                body: String::new(),
                native: None,
            },
            source: Rope::from_str(source),
            block: None,
            native,
        }
    }

    #[test]
    fn closes_with_snapshot_and_cancels_late_writes() {
        let folder = tempfile::tempdir().unwrap();
        let manifest = folder.path().join("draft-test.json");
        let slot = Slot::new(manifest.clone(), None);
        slot.write(snapshot("源文件.txt", "第一版", None)).unwrap();
        let first = slot.reopen().unwrap();
        let mut next = snapshot("源文件.txt", "第二版\n内联块", None);
        next.block = Some((
            "第二版\n".len()..next.source.len_bytes(),
            Rope::from_str("编辑中"),
        ));
        slot.write(next).unwrap();
        let retained = slot.reopen().unwrap();
        assert!(!first.body.exists());
        assert_eq!(
            noteboard_workspace::open_text_with_encoding(&retained.body, Encoding::Utf8Bom)
                .unwrap()
                .1,
            "第二版\n编辑中"
        );
        slot.close(true).unwrap();
        assert_eq!(
            slot.write(snapshot("源文件.txt", "迟到", None))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
        let slot = Slot::new(manifest.clone(), Some(read_record(&manifest).unwrap()));
        slot.close(false).unwrap();
        assert!(!manifest.exists() && !retained.body.exists());
    }

    #[test]
    fn restores_utf8_drafts_and_keeps_the_separate_nb_frame() {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("手稿.nb");
        fs::write(&original, "外部保存").unwrap();
        let slot = Slot::new(folder.path().join("draft-test.json"), None);
        let seed: Arc<str> = "#!noteboard 1\r\n@meta {\"unknown\":17}\r\n".into();
        slot.write(snapshot("手稿.nb", "第一轮", Some(seed.clone())))
            .unwrap();
        let first = slot.reopen().unwrap();
        let mut draft = snapshot("手稿.nb", "第二轮\n:::nb-node\n{🪴", Some(seed));
        draft.metadata.original = Some(original.clone());
        slot.write(draft).unwrap();
        assert_eq!(slot.reopen().unwrap().native, first.native);
        let mut state = Session {
            active: Some(original.clone()),
            tabs: vec![SavedTab {
                path: original.clone(),
                view: View::Source,
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            }],
            ..Session::default()
        };
        let mut recovery = Recovery {
            directory: folder.path().to_owned(),
            ..Recovery::default()
        };
        assert_eq!(recovery.restore(&mut state).unwrap(), 0);
        assert_eq!(state.tabs[0].path, original);
        let saved = state.tabs.pop().unwrap();
        assert!(managed(&saved.path));
        assert_eq!(state.active.as_ref(), Some(&saved.path));
        assert_eq!(recovery.claim(2, &saved.path), Some(original.clone()));
        let reopened = recovery.reopen(2).unwrap();
        let mut tab = Tab::named(2, saved);
        tab.install(OpenedTab::read_recovery(&reopened, FileKind::NoteBoard, 2048, 2048).unwrap());
        assert!(tab.path.is_none() && tab.dirty());
        assert_eq!(tab.preferred_encoding, Some(Encoding::Gbk));
        let loaded = tab.ready().unwrap();
        assert_eq!(loaded.source.text(), "第二轮\n:::nb-node\n{🪴");
        assert!(
            loaded
                .note
                .as_ref()
                .unwrap()
                .document
                .recovery_origin()
                .unwrap()
                .contains("\"unknown\":17")
        );
        assert_eq!(fs::read_to_string(original).unwrap(), "外部保存");
    }
}
