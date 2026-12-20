use super::{CACHE, Cache, Key, LOCAL, Preview, Rendition, Worker};
use crate::{
    app::path_key,
    file_preview::FilePreview,
    format::FileKind,
    image_io::FileStamp,
    tab::{Tab, TabId},
};
use cpui::Ui;
use ropey::Rope;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Component, Path, PathBuf},
    sync::{Arc, LazyLock, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Eq, PartialEq)]
enum Refresh {
    Verify,
    Reload,
}

pub(super) struct CachedFile {
    path: PathBuf,
    version: Option<FileStamp>,
    refresh: Option<Refresh>,
    request: Option<u64>,
}

impl CachedFile {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: normalized_path(path),
            version: None,
            refresh: None,
            request: None,
        }
    }

    fn invalidate(&mut self, refresh: Refresh) {
        if refresh == Refresh::Reload {
            self.request = None;
        }
        if self.refresh != Some(Refresh::Reload) {
            self.refresh = Some(refresh);
        }
    }
}

pub(super) fn request(ui: &mut Ui<'_>, key: Key) -> Preview {
    let mut cache = CACHE.lock().unwrap();
    let current = cache.get(&key);
    let existing = cache
        .entries
        .get(&key)
        .and_then(|entry| entry.file.as_ref());
    if let Some(file) = existing {
        if file.request.is_some() {
            // Another window may have queued this shared rendition.
            ui.request_repaint_after(Duration::from_millis(50));
            return current.unwrap_or(Preview::Pending);
        }
        if file.refresh.is_none() {
            return current.unwrap_or(Preview::Pending);
        }
    }
    let verify = existing.and_then(|file| {
        (file.refresh == Some(Refresh::Verify))
            .then_some(file.version)
            .flatten()
    });
    let visible = current.unwrap_or(Preview::Pending);
    cache.clock += 1;
    let generation = cache.clock;
    let worker_key = key.clone();
    let waker = ui.waker();
    let job = Box::new(move |worker: &mut Worker| {
        if !is_current(&CACHE.lock().unwrap(), &worker_key, generation) {
            waker.wake();
            return;
        }
        let Key::File(path) = &worker_key else {
            unreachable!()
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            decode(worker, &worker_key, path, verify)
        }))
        .unwrap_or_else(|_| {
            *worker = Worker::default();
            Some((Err("渲染过程意外中止".into()), None))
        });
        complete(&mut CACHE.lock().unwrap(), worker_key, generation, result);
        waker.wake();
    });
    if LOCAL.try_send(job).is_err() {
        ui.request_repaint_after(Duration::from_millis(50));
        return visible;
    }
    if !cache.entries.contains_key(&key) {
        cache.insert(key.clone(), Preview::Pending);
    }
    let file = cache.entries.get_mut(&key).unwrap().file.as_mut().unwrap();
    file.request = Some(generation);
    visible
}

type Decoded = Option<(Result<Rendition, String>, Option<FileStamp>)>;

fn decode(worker: &mut Worker, key: &Key, path: &Path, verify: Option<FileStamp>) -> Decoded {
    let before = FileStamp::read(path);
    if verify.is_some() && verify == before {
        return None;
    }
    // A save may temporarily remove the destination or expose an incomplete file.
    let mut before = before;
    let mut result = worker.load(key);
    for delay in [50, 100] {
        let after = FileStamp::read(path);
        if result.is_ok() && before == after {
            return Some((result, after));
        }
        std::thread::sleep(Duration::from_millis(delay));
        before = FileStamp::read(path);
        result = worker.load(key);
    }
    let after = FileStamp::read(path);
    if before != after {
        result = Err("图片仍在写入，请稍后重试".into());
    }
    Some((result, after))
}

fn is_current(cache: &Cache, key: &Key, generation: u64) -> bool {
    cache
        .entries
        .get(key)
        .and_then(|entry| entry.file.as_ref())
        .is_some_and(|file| file.request == Some(generation))
}

fn complete(cache: &mut Cache, key: Key, generation: u64, decoded: Decoded) {
    if !is_current(cache, &key, generation) {
        return;
    }
    if let Some((decoded, version)) = decoded {
        let (preview, version) = match decoded {
            Ok(image) => (Preview::Ready(Arc::new(image)), version),
            Err(error) => (Preview::Error(error.into()), None),
        };
        cache.insert(key.clone(), preview);
        cache
            .entries
            .get_mut(&key)
            .unwrap()
            .file
            .as_mut()
            .unwrap()
            .version = version;
    } else {
        let file = cache.entries.get_mut(&key).unwrap().file.as_mut().unwrap();
        file.request = None;
        file.refresh = None;
    }
}

fn normalized_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if result.file_name().is_some() && !result.ends_with("..") => {
                result.pop();
            }
            _ => result.push(part),
        }
    }
    result
}

const IMAGE_EDIT_QUIET: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(crate) struct ImageDependencies {
    tabs: HashMap<TabId, TabImages>,
    directories: BTreeSet<PathBuf>,
    paths: HashSet<String>,
    staged: Option<Scan>,
    running: Option<mpsc::Receiver<Scanned>>,
    wake_at: Option<Instant>,
}

struct TabImages {
    owner: Option<PathBuf>,
    revision: Option<u64>,
    paths: HashSet<PathBuf>,
    due: Option<Instant>,
}

struct Scan {
    id: TabId,
    owner: Option<PathBuf>,
    revision: u64,
    source: Rope,
    document: noteboard_document::Document,
}

struct Scanned {
    id: TabId,
    owner: Option<PathBuf>,
    revision: u64,
    paths: HashSet<PathBuf>,
}

type ScanJob = (Scan, mpsc::Sender<Scanned>, cpui::Waker);
static SCANS: LazyLock<mpsc::SyncSender<ScanJob>> = LazyLock::new(|| {
    let (send, receive) = mpsc::sync_channel::<ScanJob>(4);
    std::thread::spawn(move || {
        while let Ok((scan, output, waker)) = receive.recv() {
            if output.send(scan.index()).is_ok() {
                waker.wake();
            }
        }
    });
    send
});

impl Scan {
    fn index(mut self) -> Scanned {
        // The source editor stores the projected Markdown for both MD and NB.
        // Run the same semantic parser as RichView so code examples are ignored.
        self.document.sync_source(&self.source.to_string()).expect("whole source snapshot");
        let mut paths = HashSet::new();
        for node in self.document
            .block_slice()
            .iter()
            .filter_map(|block| block.node.as_ref())
        {
            collect(node, self.owner.as_deref(), &mut paths);
        }
        Scanned {
            id: self.id,
            owner: self.owner,
            revision: self.revision,
            paths,
        }
    }
}

impl TabImages {
    fn unchanged(&self, owner: Option<&Path>, revision: Option<u64>) -> bool {
        self.owner.as_deref() == owner && self.revision == revision
    }
}

impl ImageDependencies {
    pub(crate) fn sync(&mut self, tabs: &[Tab]) -> BTreeSet<PathBuf> {
        self.sync_at(tabs, Instant::now());
        self.directories.clone()
    }

    fn sync_at(&mut self, tabs: &[Tab], now: Instant) {
        let mut live = HashSet::new();
        let mut changed = false;
        for tab in tabs.iter().filter(|tab| !tab.parked) {
            let owner = tab.resource_path();
            let standalone = owner.filter(|path| {
                tab.format.kind == FileKind::External && FilePreview::is_image_path(path)
            });
            let source = tab
                .ready()
                .filter(|loaded| loaded.note.is_some())
                .map(|loaded| &loaded.source);
            if standalone.is_none() && source.is_none() {
                continue;
            }
            live.insert(tab.id);
            let revision = source.map(|source| source.revision());
            let previous = self.tabs.get_mut(&tab.id);
            if previous
                .as_ref()
                .is_some_and(|images| images.unchanged(owner, revision))
            {
                continue;
            }
            if let Some(images) = previous
                && images.owner.as_deref() == owner
                && let Some(source) = source
                && images.revision.is_some()
            {
                // Keep the old subscriptions while typing. An external reload
                // installs a saved snapshot and can be indexed immediately.
                images.revision = revision;
                images.due = Some(if source.is_saved() {
                    now
                } else {
                    now + IMAGE_EDIT_QUIET
                });
                continue;
            }
            let paths = standalone.map(normalized_path).into_iter().collect();
            let previous = self.tabs.insert(
                tab.id,
                TabImages {
                    owner: owner.map(Path::to_owned),
                    revision,
                    paths,
                    due: revision.map(|_| now),
                },
            );
            changed |=
                standalone.is_some() || previous.is_some_and(|images| !images.paths.is_empty());
        }
        let before = self.tabs.len();
        self.tabs.retain(|id, _| live.contains(id));
        changed |= self.take_scan();
        if changed || before != self.tabs.len() {
            let paths: HashSet<_> = self
                .tabs
                .values()
                .flat_map(|tab| &tab.paths)
                .map(|path| path_key(path))
                .collect();
            let mut seen = HashSet::new();
            self.directories = self
                .tabs
                .values()
                .flat_map(|tab| &tab.paths)
                .filter_map(|path| path.parent().map(Path::to_owned))
                .collect();
            self.directories
                .retain(|directory| seen.insert(path_key(directory)));
            let introduced: HashSet<_> = paths.difference(&self.paths).collect();
            if !introduced.is_empty() {
                refresh_cached(|path| {
                    introduced
                        .contains(&path_key(path))
                        .then_some(Refresh::Reload)
                });
            }
            self.paths = paths;
        }

        self.wake_at = None;
        if self.running.is_none()
            && self.staged.is_none()
            && let Some((tab, due)) = tabs
                .iter()
                .filter_map(|tab| Some((tab, self.tabs.get(&tab.id)?.due?)))
                .min_by_key(|(_, due)| *due)
        {
            if due > now {
                self.wake_at = Some(due);
            } else if let Some(loaded) = tab.ready() && let Some(note) = &loaded.note {
                self.staged = Some(Scan {
                    id: tab.id,
                    owner: tab.resource_path().map(Path::to_owned),
                    revision: loaded.source.revision(),
                    source: loaded.source.text_rope().clone(),
                    document: note.document.fork_for_edit(String::new()),
                });
            }
        }
    }

    fn take_scan(&mut self) -> bool {
        let Some(receive) = &self.running else {
            return false;
        };
        let indexed = match receive.try_recv() {
            Ok(indexed) => indexed,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                return false;
            }
        };
        self.running = None;
        let Some(images) = self
            .tabs
            .get_mut(&indexed.id)
            .filter(|images| images.unchanged(indexed.owner.as_deref(), Some(indexed.revision)))
        else {
            return false;
        };
        images.due = None;
        if images.paths == indexed.paths {
            return false;
        }
        images.paths = indexed.paths;
        true
    }

    pub(crate) fn check(&mut self, paths: &HashSet<String>, rescan: bool, ui: &mut Ui<'_>) {
        if let Some(scan) = self.staged.take() {
            let (output, receive) = mpsc::channel();
            match SCANS.try_send((scan, output, ui.waker())) {
                Ok(()) => self.running = Some(receive),
                Err(mpsc::TrySendError::Full(_)) => {
                    ui.request_repaint_after(Duration::from_millis(50))
                }
                Err(mpsc::TrySendError::Disconnected((scan, _, _))) => {
                    if let Some(images) = self.tabs.get_mut(&scan.id) {
                        images.due = None;
                    }
                }
            }
        }
        if let Some(at) = self.wake_at {
            ui.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        if paths.is_empty() && !rescan {
            return;
        }
        refresh_cached(|path| {
            let key = path_key(path);
            if paths.contains(&key) {
                return Some(Refresh::Reload);
            }
            let ancestor_changed = !paths.is_empty()
                && path
                    .ancestors()
                    .skip(1)
                    .any(|part| paths.contains(&path_key(part)));
            (self.paths.contains(&key) && (rescan || ancestor_changed)).then_some(Refresh::Verify)
        });
    }
}

fn refresh_cached(refresh: impl Fn(&Path) -> Option<Refresh>) {
    let mut cache = CACHE.lock().unwrap();
    for entry in cache.entries.values_mut() {
        if let Some(file) = &mut entry.file
            && let Some(kind) = refresh(&file.path)
        {
            file.invalidate(kind);
        }
    }
}

fn collect(node: &Value, owner: Option<&Path>, paths: &mut HashSet<PathBuf>) {
    if node["type"] == "image"
        && let Some(src) = node["attrs"]["src"].as_str()
        && !src.starts_with("data:")
        && let Ok(Key::File(path)) = Key::photo(src, owner)
    {
        paths.insert(normalized_path(&path));
    }
    if let Some(children) = node["content"].as_array() {
        for child in children {
            collect(child, owner, paths);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{SavedTab, View};
    use cpui::{App, Context, Offscreen, Theme};
    use image::{ImageEncoder, codecs::png::PngEncoder};
    use std::{
        fs, thread,
        time::{Instant, SystemTime},
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Frame {
        Pixel([u8; 4]),
        Loading,
        Missing,
    }

    struct Probe {
        key: Key,
        dependencies: ImageDependencies,
        tabs: Vec<Tab>,
        expected_directory: Option<PathBuf>,
        watching: bool,
        events: HashSet<String>,
        rescan: bool,
        frame: Frame,
    }

    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let dirs = self.dependencies.sync(&self.tabs);
            if let Some(path) = &self.expected_directory {
                self.watching = dirs.contains(path);
            } else {
                assert!(dirs.is_empty());
                self.watching = true;
            }
            self.dependencies.check(
                &std::mem::take(&mut self.events),
                std::mem::take(&mut self.rescan),
                ui,
            );
            if !self.tabs.is_empty() {
                self.frame = match request(ui, self.key.clone()) {
                    Preview::Ready(image) => {
                        Frame::Pixel(image.bitmap.rgba()[..4].try_into().unwrap())
                    }
                    Preview::Error(_) => Frame::Missing,
                    _ => Frame::Loading,
                };
            }
        }
    }

    fn open_tab(id: TabId, path: &Path) -> Tab {
        let mut tab = Tab::named(
            id,
            SavedTab {
                path: path.to_owned(),
                view: View::Note,
                caret: 0,
                encoding: None,
                restored_draft: None,
                legacy_utf16: None,
            },
        );
        let (file, source) = noteboard_workspace::open_text(path).unwrap();
        tab.finish_open(file, source);
        tab
    }

    fn wait_for(context: &mut Context, target: &mut Offscreen, probe: &mut Probe, frame: Frame) {
        let limit = Instant::now() + Duration::from_secs(5);
        loop {
            context.frame(target, probe);
            // A previous rendition remains visible while a new subscription
            // checks it. Make the next edit only after that check has finished.
            if probe.frame == frame && probe.watching
                && CACHE.lock().unwrap().entries.get(&probe.key)
                    .and_then(|entry| entry.file.as_ref())
                    .is_some_and(|file| file.refresh.is_none() && file.request.is_none())
            {
                return;
            }
            assert!(
                Instant::now() < limit,
                "expected {frame:?}, saw {:?}",
                probe.frame
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn png(pixel: [u8; 4]) -> Vec<u8> {
        let mut image = Vec::new();
        PngEncoder::new(&mut image)
            .write_image(&pixel, 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        image
    }

    #[test]
    fn image_dependency_index_waits_for_quiet_and_keeps_existing_watches() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("note.md");
        let mut source =
            "![current](old/image.png)\n\n```markdown\n![example](unwatched/example.png)\n```\n\n"
                .to_owned();
        source.push_str(&"Long document paragraph.\n\n".repeat(3000));
        fs::write(&file, &source).unwrap();
        let mut tabs = vec![open_tab(1, &file)];
        let mut index = ImageDependencies::default();
        let start = Instant::now();
        index.sync_at(&tabs, start);
        let original = index
            .staged
            .take()
            .expect("new notes are indexed immediately")
            .index();
        let (send, receive) = mpsc::channel();
        send.send(original).unwrap();
        index.running = Some(receive);
        index.sync_at(&tabs, start);
        let old_directory = BTreeSet::from([root.path().join("old")]);
        assert_eq!(index.directories, old_directory);

        let address = source.find("old/image.png").unwrap();
        let editor = &mut tabs[0].ready_mut().unwrap().source;
        assert!(editor.replace(address..address + "old/image.png".len(), "new/image.png"));
        index.sync_at(&tabs, start + Duration::from_millis(1));
        for edit in 1..=20 {
            let editor = &mut tabs[0].ready_mut().unwrap().source;
            let end = editor.text_rope().len_bytes();
            assert!(editor.replace(end..end, "x"));
            index.sync_at(&tabs, start + Duration::from_millis(edit * 40));
            assert!(index.staged.is_none());
            assert_eq!(index.directories, old_directory);
        }
        index.sync_at(&tabs, start + Duration::from_millis(800) + IMAGE_EDIT_QUIET);
        let scan = index.staged.take().unwrap();
        assert_eq!(scan.revision, tabs[0].ready().unwrap().source.revision());
        let indexed = scan.index();
        assert_eq!(
            indexed.paths,
            HashSet::from([root.path().join("new/image.png")])
        );

        // A result delivered after the tab closed cannot restore its watch.
        let (send, receive) = mpsc::channel();
        send.send(indexed).unwrap();
        index.running = Some(receive);
        index.sync_at(&[], start + Duration::from_secs(2));
        assert!(index.directories.is_empty());
    }

    #[test]
    fn local_photo_reloads_after_equal_size_writes_atomic_replacement_deletion_reopen_and_focus() {
        let workspace = tempfile::tempdir().unwrap();
        let notes = workspace.path().join("notes");
        let images = workspace.path().join("photos");
        fs::create_dir(&notes).unwrap();
        fs::create_dir(&images).unwrap();
        let image = images.join("image.png");
        let note = notes.join("note.md");
        let second = notes.join("second.md");
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        let red_png = png(red);
        let green_png = png(green);
        assert_eq!(red_png.len(), green_png.len());
        fs::write(&image, red_png).unwrap();
        let source = "![office](../photos/image.png)\n\nDraft body.";
        fs::write(&note, source).unwrap();
        fs::write(&second, source).unwrap();
        let mut probe = Probe {
            key: Key::photo("../photos/image.png", Some(&note)).unwrap(),
            dependencies: ImageDependencies::default(),
            tabs: vec![open_tab(1, &note), open_tab(2, &second)],
            expected_directory: Some(images.clone()),
            watching: false,
            events: HashSet::new(),
            rescan: false,
            frame: Frame::Loading,
        };
        let editor = &mut probe.tabs[0].ready_mut().unwrap().source;
        editor.replace(source.len()..source.len(), " Unsaved.");
        let revision = editor.revision();
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(120., 90., 1.).unwrap();
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(red));

        let modified = image.metadata().unwrap().modified().unwrap();
        let file = fs::File::options().write(true).open(&image).unwrap();
        use std::io::Write;
        (&file).write_all(&green_png).unwrap();
        file.set_modified(modified).unwrap();
        drop(file);
        assert_eq!(image.metadata().unwrap().modified().unwrap(), modified);
        probe.events.insert(path_key(&images.join("unrelated.png")));
        context.frame(&mut target, &mut probe);
        assert_eq!(probe.frame, Frame::Pixel(red));
        assert!(
            CACHE.lock().unwrap().entries[&probe.key]
                .file
                .as_ref()
                .unwrap()
                .refresh
                .is_none()
        );
        probe.events.insert(path_key(&image));
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(green));

        let staged = images.join("replacement.png");
        fs::write(&staged, png(blue)).unwrap();
        fs::rename(&staged, &image).unwrap();
        probe.events.insert(path_key(&image));
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(blue));

        fs::remove_file(&image).unwrap();
        probe.events.insert(path_key(&image));
        wait_for(&mut context, &mut target, &mut probe, Frame::Missing);
        fs::write(&image, png(red)).unwrap();
        probe.events.insert(path_key(&image));
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(red));
        assert_eq!(probe.tabs[0].ready().unwrap().source.revision(), revision);
        assert!(probe.tabs[0].dirty());
        assert!(
            probe.tabs[0]
                .ready()
                .unwrap()
                .source
                .text()
                .ends_with(" Unsaved.")
        );

        probe.tabs.clear();
        probe.expected_directory = None;
        context.frame(&mut target, &mut probe);
        fs::write(&image, png(blue)).unwrap();
        probe.tabs.push(open_tab(3, &note));
        probe.expected_directory = Some(images);
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(blue));

        fs::write(&image, green_png).unwrap();
        fs::File::options()
            .write(true)
            .open(&image)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(2))
            .unwrap();
        probe.rescan = true;
        wait_for(&mut context, &mut target, &mut probe, Frame::Pixel(green));

        let churn_started = Instant::now();
        for ordinal in 0..40 {
            let staged = image.with_file_name("staged.png");
            fs::write(&staged, png([ordinal, 1, 2, 255])).unwrap();
            fs::rename(&staged, &image).unwrap();
            probe.events.insert(path_key(&image));
            context.frame(&mut target, &mut probe);
        }
        let last_write = Instant::now();
        wait_for(
            &mut context,
            &mut target,
            &mut probe,
            Frame::Pixel([39, 1, 2, 255]),
        );
        let cache = CACHE.lock().unwrap();
        assert_eq!(
            cache
                .entries
                .keys()
                .filter(|key| *key == &probe.key)
                .count(),
            1
        );
        drop(cache);
        let settled = Instant::now();
        eprintln!(
            "40 atomic replacements in {:?}, final image in {:?}",
            last_write.duration_since(churn_started),
            settled.duration_since(last_write)
        );
    }

    #[test]
    fn obsolete_local_photo_decode_cannot_replace_the_new_generation() {
        let mut cache = Cache::default();
        let key = Key::File(PathBuf::from("photo.png"));
        cache.insert(key.clone(), Preview::Pending);
        let file = cache.entries.get_mut(&key).unwrap().file.as_mut().unwrap();
        file.request = Some(1);
        file.invalidate(Refresh::Reload);
        file.request = Some(2);
        complete(&mut cache, key.clone(), 2, Some((Err("new".into()), None)));
        complete(&mut cache, key.clone(), 1, Some((Err("old".into()), None)));
        assert!(matches!(cache.get(&key), Some(Preview::Error(error)) if &*error == "new"));
    }
}
