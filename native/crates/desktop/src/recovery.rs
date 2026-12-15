//! Durable editor snapshots, independent of writes to the original document.
pub(crate) mod locations;

use crate::{
    rich::AnnotationTarget,
    session::{SavedTab, Session, View},
    source::LineEnding,
    tab::{LoadedTab, Tab, TabId},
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Revision {
    editor: EditorRevision,
    pub annotation: Option<EditorRevision>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EditorRevision {
    source: (u64, Option<u64>),
    block: Option<(u64, Option<u64>)>,
}

impl EditorRevision {
    pub(crate) fn of(loaded: &LoadedTab) -> Self {
        Self {
            source: (loaded.source.revision(), loaded.source.last_edit_order()),
            block: loaded
                .block
                .as_ref()
                .map(|block| (block.source.revision(), block.source.last_edit_order())),
        }
    }
}

impl Revision {
    pub fn of(tab: &Tab) -> Option<Self> {
        let loaded = tab.ready()?;
        Some(Self {
            editor: EditorRevision::of(loaded),
            annotation: loaded
                .note
                .as_ref()
                .and_then(|note| note.view.annotation_revision()),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storage: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    annotation: Option<AnnotationRecord>,
}

#[derive(Clone, Serialize, Deserialize)]
struct AnnotationRecord {
    target: AnnotationTarget,
    body: String,
    caret: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Reopen {
    pub body: PathBuf,
    pub native: Option<PathBuf>,
    pub ending: Option<LineEnding>,
    pub annotation: Option<ReopenAnnotation>,
}

#[derive(Clone, Debug)]
pub(crate) struct ReopenAnnotation {
    pub target: AnnotationTarget,
    pub body: PathBuf,
    pub caret: usize,
}

pub(crate) struct RecoveredAnnotation {
    pub target: AnnotationTarget,
    pub source: String,
    pub caret: usize,
}

pub(crate) struct AnnotationSnapshot {
    pub target: AnnotationTarget,
    pub source: Rope,
    pub block: Option<(Range<usize>, Rope)>,
    pub caret: usize,
}

struct Snapshot {
    metadata: Metadata,
    source: Rope,
    block: Option<(Range<usize>, Rope)>,
    native: Option<Arc<str>>,
    annotation: Option<AnnotationSnapshot>,
}

pub(crate) fn snapshot_block(loaded: &LoadedTab) -> Option<(Range<usize>, Rope)> {
    loaded
        .block
        .as_ref()
        .filter(|block| !block.source.is_saved())
        .map(|block| (block.range.clone(), block.source.text_rope().clone()))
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
                storage: None,
                annotation: None,
            },
            source: loaded.source.text_rope().clone(),
            block: snapshot_block(loaded),
            native: loaded
                .note
                .as_ref()
                .and_then(|note| note.document.recovery_origin()),
            annotation: loaded
                .note
                .as_ref()
                .and_then(|note| note.view.snapshot_annotation()),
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
    directory: PathBuf,
    state: Mutex<State>,
}

impl Slot {
    fn new(manifest: PathBuf, metadata: Option<Metadata>) -> Self {
        let directory = metadata
            .as_ref()
            .and_then(|record| record.storage.clone())
            .unwrap_or_else(|| {
                manifest
                    .parent()
                    .expect("recovery manifest directory")
                    .to_owned()
            });
        Self {
            manifest,
            directory,
            state: Mutex::new(State {
                live: true,
                published: metadata.map(|metadata| Published {
                    metadata,
                    native: None,
                }),
            }),
        }
    }

    fn at(manifest: PathBuf, directory: PathBuf) -> Self {
        let mut slot = Self::new(manifest, None);
        slot.directory = directory;
        slot
    }

    fn directory(&self) -> &Path {
        &self.directory
    }

    fn has_published(&self) -> bool {
        self.state
            .lock()
            .expect("recovery slot")
            .published
            .is_some()
    }

    fn reopen(&self) -> Option<Reopen> {
        let state = self.state.lock().expect("recovery slot");
        let kept = &state.published.as_ref()?.metadata;
        Some(Reopen {
            body: self.directory().join(&kept.body),
            native: kept.native.as_ref().map(|name| self.directory().join(name)),
            ending: kept.ending,
            annotation: kept.annotation.as_ref().map(|draft| ReopenAnnotation {
                target: draft.target.clone(),
                body: self.directory().join(&draft.body),
                caret: draft.caret,
            }),
        })
    }

    fn write(&self, mut draft: Snapshot) -> io::Result<()> {
        let dir = self.directory();
        fs::create_dir_all(dir)?;
        apply_snapshot_block(&mut draft.source, draft.block.take())?;
        let previous_native = draft.native.as_ref().and_then(|native| {
            let state = self.state.lock().expect("recovery slot");
            let current = state.published.as_ref()?;
            Arc::ptr_eq(current.native.as_ref()?, native)
                .then(|| current.metadata.native.clone())
                .flatten()
        });
        let source = write_rope_blob(dir, "body-", &draft.source)?;
        let annotation = draft
            .annotation
            .take()
            .map(|mut annotation| {
                apply_snapshot_block(&mut annotation.source, annotation.block.take())?;
                let body = write_rope_blob(dir, "annotation-", &annotation.source)?;
                draft.metadata.annotation = Some(AnnotationRecord {
                    target: annotation.target,
                    body: body.name.clone(),
                    caret: annotation.caret,
                });
                Ok::<_, io::Error>(body)
            })
            .transpose()?;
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
        draft.metadata.storage = (self.manifest.parent() != Some(dir)).then(|| dir.to_owned());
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
        if let Some(annotation) = annotation {
            annotation.commit();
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
            if let Some(annotation) = old.metadata.annotation {
                let _ = fs::remove_file(dir.join(annotation.body));
            }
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
                for name in std::iter::once(published.metadata.body)
                    .chain(published.metadata.native)
                    .chain(published.metadata.annotation.map(|draft| draft.body))
                {
                    let _ = fs::remove_file(self.directory().join(name));
                }
            }
        }
        Ok(())
    }
}

fn apply_snapshot_block(source: &mut Rope, block: Option<(Range<usize>, Rope)>) -> io::Result<()> {
    if let Some((range, block)) = block {
        let start = source
            .try_byte_to_char(range.start)
            .map_err(io::Error::other)?;
        let end = source
            .try_byte_to_char(range.end)
            .map_err(io::Error::other)?;
        source.remove(start..end);
        source.insert(start, &block.to_string());
    }
    Ok(())
}

fn write_rope_blob(dir: &Path, prefix: &str, source: &Rope) -> io::Result<Blob> {
    blob(dir, prefix, |writer| {
        writer.write_all(Encoding::Utf8Bom.bom())?;
        for chunk in source.chunks() {
            writer.write_all(chunk.as_bytes())?;
        }
        Ok(())
    })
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
            let source = metadata
                .storage
                .as_deref()
                .unwrap_or(&self.directory)
                .join(&metadata.body);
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
        let current = self.slots.get(&tab.id);
        let writing = self
            .observed
            .get(&tab.id)
            .is_some_and(|record| record.writing.is_some());
        let slot = if let Some(current) = current.filter(|slot| writing || slot.has_published()) {
            current.clone()
        } else {
            let config = &noteboard_settings::load().file.staging_directory;
            let directory = locations::bodies(config)?;
            if let Some(current) = current.filter(|slot| slot.directory() == directory) {
                current.clone()
            } else {
                let epoch = SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let path = self.directory.join(format!(
                    "draft-{}-{epoch}-{}.json",
                    std::process::id(),
                    tab.id
                ));
                let slot = Arc::new(Slot::at(path, directory));
                self.slots.insert(tab.id, slot.clone());
                slot
            }
        };
        self.next_ticket += 1;
        let ticket = self.next_ticket;
        writer
            .jobs
            .send(Job {
                id: tab.id,
                ticket,
                slot,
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
                if state.revision.annotation.is_some() && revision.annotation.is_none() {
                    state.due = Some(now);
                }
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
    let valid_blob = |name: &str, prefix: &str| {
        name.starts_with(prefix)
            && Path::new(name).file_name().and_then(|value| value.to_str()) == Some(name)
            && (metadata.storage.is_some() || dir.join(name).is_file())
    };
    if metadata.version != VERSION
        || Path::new(&metadata.title).file_name().is_none()
        || metadata
            .storage
            .as_deref()
            .is_some_and(|storage| !locations::valid_body_directory(storage))
        || !valid_blob(&metadata.body, "body-")
        || metadata
            .native
            .as_ref()
            .is_some_and(|name| !valid_blob(name, "native-"))
        || metadata
            .annotation
            .as_ref()
            .is_some_and(|draft| !valid_blob(&draft.body, "annotation-"))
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

    impl Recovery {
        // Seed published slots so a real checkpoint reuses the temporary bodies
        // without ever consulting the user's configured staging directory.
        pub(crate) fn for_close_test(directory: &Path, tabs: &[Tab]) -> Self {
            let mut recovery = Self {
                directory: directory.to_owned(),
                writer: Some(Writer::start().unwrap()),
                ..Self::default()
            };
            for tab in tabs {
                let manifest = directory.join(format!("draft-{}.json", tab.id));
                let slot = Slot::new(manifest, None);
                slot.write(Snapshot::of(tab).unwrap()).unwrap();
                recovery.slots.insert(tab.id, Arc::new(slot));
            }
            recovery
        }

        pub(crate) fn retained_for_close_test(&self, id: TabId) -> Reopen {
            // Window shutdown releases the slot even when it retains the draft.
            let manifest = self.directory.join(format!("draft-{id}.json"));
            let record = read_record(&manifest).expect("retained draft manifest");
            Slot::new(manifest, Some(record)).reopen().unwrap()
        }
    }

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
                storage: None,
                annotation: None,
            },
            source: Rope::from_str(source),
            block: None,
            native,
            annotation: None,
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

    #[test]
    fn a_fixed_index_reopens_drafts_from_before_and_after_changing_locations() {
        let root = tempfile::tempdir().unwrap();
        let index = root.path().join("index");
        fs::create_dir(&index).unwrap();
        let old = locations::bodies(root.path().join("旧址").to_str().unwrap()).unwrap();
        let new = locations::bodies(root.path().join("新址").to_str().unwrap()).unwrap();
        let legacy = Slot::new(index.join("draft-legacy.json"), None);
        let existing = Slot::at(index.join("draft-existing.json"), old.clone());
        let current = Slot::at(index.join("draft-current.json"), new.clone());
        legacy
            .write(snapshot("旧实现.txt", "本地索引正文", None))
            .unwrap();
        existing
            .write(snapshot("调整前.txt", "切换前草稿", None))
            .unwrap();
        current
            .write(snapshot("调整后.txt", "新位置草稿", None))
            .unwrap();
        existing
            .write(snapshot("调整前.txt", "旧位置继续编辑", None))
            .unwrap();
        let plain_file = old.parent().unwrap().join("稳定版暂存.txt");
        fs::write(&plain_file, "独立草稿").unwrap();
        let mut recovery = Recovery {
            directory: index.clone(),
            ..Recovery::default()
        };
        let mut session = Session::default();

        assert_eq!(recovery.restore(&mut session).unwrap(), 0);
        for (id, (name, directory, expected)) in [
            ("旧实现.txt", &index, "本地索引正文"),
            ("调整前.txt", &old, "旧位置继续编辑"),
            ("调整后.txt", &new, "新位置草稿"),
        ]
        .into_iter()
        .enumerate()
        {
            let saved = session
                .tabs
                .iter()
                .find(|tab| tab.path.ends_with(name))
                .unwrap();
            let id = (id + 1) as TabId;
            recovery.claim(id, &saved.path);
            let reopened = recovery.reopen(id).unwrap();
            assert_eq!(reopened.body.parent(), Some(directory.as_path()));
            assert_eq!(
                noteboard_workspace::open_text_with_encoding(&reopened.body, Encoding::Utf8Bom)
                    .unwrap()
                    .1,
                expected
            );
        }
        assert_eq!(fs::read_to_string(plain_file).unwrap(), "独立草稿");
    }

    #[test]
    fn clean_parent_and_unconfirmed_annotation_reopen_independently() {
        use noteboard_document::SemanticAnchor;

        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("正文.md");
        fs::write(&original, "父文档").unwrap();
        let opened = OpenedTab::read(
            &original,
            FileKind::Markdown,
            None,
            4096,
            Some(4096),
            |_, _| {},
        )
        .unwrap();
        let mut tab = Tab::named(
            1,
            SavedTab {
                path: original.clone(),
                view: View::Note,
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            },
        );
        tab.install(opened);
        let anchor = SemanticAnchor {
            block_index: 0,
            path: Vec::new(),
            byte_in_value: 0,
        };
        let mut end = anchor.clone();
        end.byte_in_value = "父".len();
        let draft_text = "### 未确认正文\n\n```text\n完整代码\n```\n";
        tab.ready_mut()
            .unwrap()
            .note
            .as_mut()
            .unwrap()
            .view
            .restore_annotation(RecoveredAnnotation {
                target: AnnotationTarget::Selection(anchor.clone(), end.clone()),
                source: draft_text.to_owned(),
                caret: 5,
            })
            .unwrap();
        assert!(tab.dirty() && tab.pending_annotation() && !tab.ready().unwrap().edited());

        let manifest = dir.path().join("draft-annotation.json");
        let slot = Slot::new(manifest.clone(), None);
        slot.write(Snapshot::of(&tab).unwrap()).unwrap();
        let restored = Slot::new(manifest.clone(), Some(read_record(&manifest).unwrap()))
            .reopen()
            .unwrap();
        let sidecar = restored.annotation.as_ref().unwrap().body.clone();
        let read = OpenedTab::read_recovery(&restored, FileKind::Markdown, 1, 4096).unwrap();
        tab.install(read);
        let current = Snapshot::of(&tab).unwrap();
        assert_eq!(current.source.to_string(), "父文档");
        let annotation = current.annotation.unwrap();
        assert_eq!(annotation.source.to_string(), draft_text);
        assert!(
            matches!(annotation.target, AnnotationTarget::Selection(start, stop) if start == anchor && stop == end)
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), "父文档");

        let slot = Slot::new(manifest.clone(), Some(read_record(&manifest).unwrap()));
        slot.write(snapshot("正文.md", "父文档", None)).unwrap();
        assert!(!sidecar.exists());
        assert!(slot.reopen().unwrap().annotation.is_none());
    }
}
