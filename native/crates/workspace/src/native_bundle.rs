//! Recoverable native/Markdown saves. The journal contains metadata only; large
//! data is streamed into same-volume staging files and application recovery files.
use crate::{Encoding, Eol, TextFile, fsops::guarded_rename, read, text_codec};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::UNIX_EPOCH,
};

static COMMITS: Mutex<()> = Mutex::new(());
const HEADER_LIMIT: u64 = 64 * 1024;
const HEADER_BATCH_LIMIT: usize = 256;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBundleRequest {
    pub path: String,
    pub content: String,
    pub expected_hash: Option<String>,
    pub expected_encoding: Option<Encoding>,
    pub expected_disk: Option<ExpectedDisk>,
    pub encoding: Option<Encoding>,
    pub eol: Option<Eol>,
    #[serde(default)]
    pub create_only: bool,
    pub markdown: Option<MarkdownWrite>,
    pub remove_markdown: Option<MarkdownRemoval>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedDisk {
    pub mtime: i64,
    pub size: u64,
    pub encoding: Encoding,
    pub content: String,
}

impl ExpectedDisk {
    pub fn matches(&self, path: &Path) -> bool {
        let metadata_matches = || {
            fs::metadata(path).is_ok_and(|metadata| {
                metadata.is_file()
                    && metadata.len() == self.size
                    && read::metadata_mtime(&metadata) == self.mtime
            })
        };
        metadata_matches()
            && read::read_file_with_limit(path, Some(self.size), Some(self.encoding)).is_ok_and(
                |disk| {
                    disk.size == self.size
                        && disk.mtime == self.mtime
                        && disk.content == self.content
                },
            )
            && metadata_matches()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownWrite {
    pub path: String,
    pub content: String,
    pub expected_hash: Option<String>,
    pub expected_encoding: Option<Encoding>,
    pub expected_disk: Option<ExpectedDisk>,
    pub encoding: Option<Encoding>,
    pub eol: Option<Eol>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownRemoval {
    pub path: String,
    pub expected_hash: Option<String>,
    pub expected_encoding: Option<Encoding>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBundleResult {
    pub ok: bool,
    pub native: Option<SavedFile>,
    pub markdown: Option<SavedFile>,
    pub error: Option<NativeSaveError>,
}

#[derive(Debug, Serialize)]
pub struct SavedFile {
    pub mtime: i64,
    pub size: u64,
    #[serde(skip)]
    target: PathBuf,
    #[serde(skip)]
    raw_hash: String,
}

impl SavedFile {
    /// Adopt the exact bytes committed by the coordinator without reopening
    /// the path, where an unrelated process could have replaced the file.
    pub fn into_text_file(self, encoding: Encoding) -> TextFile {
        TextFile::from_committed(self.target, encoding, self.size, &self.raw_hash)
    }
}

#[derive(Debug, Serialize)]
pub struct NativeSaveError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NativeHeaderResult {
    pub path: String,
    pub header: String,
}

#[derive(Debug, Serialize)]
pub struct RecoveryDiagnostic {
    pub path: String,
    pub message: String,
}

impl NativeSaveError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            path: None,
        }
    }

    fn conflict(path: &Path) -> Self {
        let path = dunce::simplified(path).to_string_lossy();
        let mut conflict = Self::new(
            "conflict",
            format!("文件已被外部修改，请重新读取后再保存：{path}"),
        );
        conflict.path = Some(path.into_owned());
        conflict
    }
}

impl From<io::Error> for NativeSaveError {
    fn from(error: io::Error) -> Self {
        Self::new("io", format!("保存文件失败：{error}"))
    }
}

impl NativeBundleResult {
    pub fn failed(error: NativeSaveError) -> Self {
        Self {
            ok: false,
            native: None,
            markdown: None,
            error: Some(error),
        }
    }
}

pub struct BundleCoordinator {
    root: PathBuf,
    initial_recovery: OnceLock<Result<(), String>>,
    startup_diagnostics: Mutex<Vec<RecoveryDiagnostic>>,
}

pub fn coordinator() -> &'static BundleCoordinator {
    static DEFAULT: OnceLock<BundleCoordinator> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        let base = std::env::var("APPDATA")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".into());
        BundleCoordinator::new(
            PathBuf::from(base)
                .join("NoteBoard")
                .join("native-recovery"),
        )
    })
}

impl BundleCoordinator {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            initial_recovery: OnceLock::new(),
            startup_diagnostics: Mutex::new(vec![]),
        }
    }

    fn locked<T>(
        &self,
        run: impl FnOnce() -> Result<T, NativeSaveError>,
    ) -> Result<T, NativeSaveError> {
        let _process = COMMITS
            .lock()
            .map_err(|_| NativeSaveError::new("io", "保存状态不可用，请重启 NoteBoard"))?;
        // Both desktop implementations use the same on-disk journal directory.
        // A live transaction cannot be mistaken for an interrupted one.
        #[cfg(windows)]
        let _journal = {
            fs::create_dir_all(&self.root)?;
            crate::WriterGuard::acquire(&self.root.join(".transaction"))?
        };
        run()
    }

    pub fn save(&self, request: NativeBundleRequest) -> NativeBundleResult {
        self.save_impl(&request, &[], false)
    }

    /// Check byte versions captured at open and preserve the NB frame line endings.
    pub fn save_open(
        &self,
        request: &NativeBundleRequest,
        opened: &[&TextFile],
    ) -> NativeBundleResult {
        self.save_impl(request, opened, true)
    }

    fn save_impl(
        &self,
        request: &NativeBundleRequest,
        opened: &[&TextFile],
        preserve_native_eol: bool,
    ) -> NativeBundleResult {
        let result = self.locked(|| {
            save_bundle_inner(
                &self.root,
                request,
                opened,
                preserve_native_eol,
                Fault::None,
            )
        });
        bundle_result(result)
    }

    pub fn ensure_recovered_before_read(&self) -> Result<(), String> {
        self.initial_recovery
            .get_or_init(|| {
                self.locked(|| {
                    let diagnostics = recover_at(&self.root)?;
                    *self
                        .startup_diagnostics
                        .lock()
                        .map_err(|_| NativeSaveError::new("io", "恢复状态不可用"))? = diagnostics;
                    Ok(())
                })
                .map_err(|error| error.message)
            })
            .clone()
    }

    pub fn recover(&self) -> Result<Vec<RecoveryDiagnostic>, String> {
        self.ensure_recovered_before_read()?;
        self.locked(|| {
            let mut diagnostics = std::mem::take(
                &mut *self
                    .startup_diagnostics
                    .lock()
                    .map_err(|_| NativeSaveError::new("io", "恢复状态不可用"))?,
            );
            diagnostics.extend(recover_at(&self.root)?);
            diagnostics
                .dedup_by(|left, right| left.path == right.path && left.message == right.message);
            Ok(diagnostics)
        })
        .map_err(|error| error.message)
    }
}

pub fn read_native_headers(paths: Vec<String>) -> Result<Vec<NativeHeaderResult>, String> {
    if paths.len() > HEADER_BATCH_LIMIT {
        return Err(format!("每次最多读取 {HEADER_BATCH_LIMIT} 个文档头"));
    }
    Ok(paths
        .into_iter()
        .map(|path| {
            let header = read_header(Path::new(&path)).unwrap_or_default();
            NativeHeaderResult { path, header }
        })
        .collect())
}

#[derive(Debug)]
pub struct LinkedMarkdown {
    pub path: PathBuf,
    pub baseline_hash: String,
    pub projection_version: u64,
}

/// Resolve the link recorded in a v1 metadata namespace relative to its NB file.
pub fn resolve_markdown_link(owner: &Path, native: &str) -> Result<Option<LinkedMarkdown>, String> {
    let Some((_, metadata)) = metadata_record(native)? else {
        return Ok(None);
    };
    let Some(link) = metadata.get("markdown") else {
        return Ok(None);
    };
    let target = link["path"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && !s.contains("://"))
        .ok_or_else(|| "关联 Markdown 的路径无效。".to_owned())?;
    let baseline_hash = link["baselineHash"]
        .as_str()
        .ok_or_else(|| "关联 Markdown 缺少保存版本。".to_owned())?;
    let target = owner
        .parent()
        .ok_or_else(|| "NB 文档缺少完整保存路径。".to_owned())?
        .join(target);
    if !target
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
    {
        return Err("关联文件路径必须指向 Markdown 文档。".into());
    }
    Ok(Some(LinkedMarkdown {
        path: target,
        baseline_hash: baseline_hash.into(),
        projection_version: link["projectionVersion"].as_u64().unwrap_or(0),
    }))
}

/// Rewrite only the existing link hash and version. Preserve all other metadata
/// and frames. Keep potentially large authoring source last for bounded readers.
pub fn update_markdown_baseline(
    native: &str,
    hash: &str,
    path: Option<&Path>,
) -> Result<String, String> {
    let Some((range, mut metadata)) = metadata_record(native)? else {
        return Err("NB 文档缺少关联 Markdown 元数据。".into());
    };
    let link = metadata
        .get_mut("markdown")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| "NB 文档缺少关联 Markdown 元数据。".to_owned())?;
    link.insert("baselineHash".into(), Value::String(hash.into()));
    link.insert("projectionVersion".into(), 1.into());
    if let Some(path) = path {
        link.insert(
            "path".into(),
            Value::String(path.to_string_lossy().replace('\\', "/")),
        );
    }
    Ok(replace_metadata(native, range, metadata))
}

/// Prepare an NB-only save while retaining unrelated namespaces and frame bytes.
pub fn unlink_markdown(source: &str) -> Result<String, String> {
    let Some((range, mut metadata)) = metadata_record(source)? else {
        return Ok(source.to_owned());
    };
    if metadata.as_object_mut().unwrap().remove("markdown").is_none() {
        return Ok(source.to_owned());
    }
    Ok(replace_metadata(source, range, metadata))
}

fn replace_metadata(source: &str, range: std::ops::Range<usize>, mut metadata: Value) -> String {
    let authoring = metadata.as_object_mut().unwrap().remove("authoring");
    let mut record = metadata.to_string();
    if let Some(authoring) = authoring {
        record.pop();
        if record != "{" {
            record.push(',');
        }
        record.push_str("\"authoring\":");
        record.push_str(&authoring.to_string());
        record.push('}');
    }
    let mut output = String::with_capacity(source.len());
    output.push_str(&source[..range.start]);
    output.push_str("@meta ");
    output.push_str(&record);
    output.push_str(&source[range.end..]);
    output
}

fn metadata_record(source: &str) -> Result<Option<(std::ops::Range<usize>, Value)>, String> {
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return Ok(None);
    };
    if first
        .trim_end_matches(['\n', '\r'])
        .trim_start_matches('\u{feff}')
        != "#!noteboard 1"
    {
        return Ok(None);
    }
    let mut offset = first.len();
    for line in lines {
        let raw = line.trim_end_matches(['\n', '\r']);
        if raw.trim().is_empty() {
            offset += line.len();
            continue;
        }
        let Some(raw_json) = raw.strip_prefix("@meta ") else {
            return Ok(None);
        };
        let metadata: Value = match serde_json::from_str(raw_json) {
            Ok(value) => value,
            // Existing malformed metadata is returned byte-for-byte by the NB codec.
            Err(_) => return Ok(None),
        };
        if !metadata.is_object() {
            return Ok(None);
        }
        return Ok(Some((offset..offset + raw.len(), metadata)));
    }
    Ok(None)
}

/// Web and native compare decoded text after normalizing CR and CRLF to LF.
pub fn hash_text(content: &str) -> String {
    let mut hash = Sha256::new();
    let bytes = content.as_bytes();
    let mut cursor = 0;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if byte == b'\r' {
            hash.update(&bytes[cursor..index]);
            hash.update(b"\n");
            cursor = index + 1 + usize::from(bytes.get(index + 1) == Some(&b'\n'));
        }
    }
    hash.update(&bytes[cursor..]);
    format!("{:x}", hash.finalize())
}

fn read_header(path: &Path) -> io::Result<String> {
    let mut reader = BufReader::new(File::open(path)?.take(HEADER_LIMIT + 1));
    let mut bytes = Vec::new();
    reader.read_until(b'\n', &mut bytes)?;
    if bytes != b"#!noteboard 1\n" && bytes != b"#!noteboard 1\r\n" {
        return Ok(String::new());
    }
    let meta_start = bytes.len();
    reader.read_until(b'\n', &mut bytes)?;
    // The editor writes the optional, potentially large authoring namespace
    // last. Directory discovery needs the small metadata preceding it.
    const MARKER: &[u8] = b",\"authoring\":{";
    let meta = &bytes[meta_start..];
    if let Some(start) = meta
        .strip_prefix(b"@meta ")
        .and_then(|json| json.windows(MARKER.len()).position(|part| part == MARKER))
    {
        let end = meta_start + b"@meta ".len() + start;
        let mut prefix = bytes[..end].to_vec();
        prefix.extend_from_slice(b"}\n");
        if serde_json::from_slice::<serde_json::Value>(&prefix[meta_start + b"@meta ".len()..])
            .is_ok()
        {
            return Ok(String::from_utf8(prefix).unwrap_or_default());
        }
    }
    if bytes.len() as u64 > HEADER_LIMIT || !bytes[meta_start..].starts_with(b"@meta ") {
        return Ok(String::new());
    }
    Ok(String::from_utf8(bytes).unwrap_or_default())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Stamp {
    hash: String,
    size: u64,
    modified_ns: u128,
}

#[derive(Debug, Deserialize, Serialize)]
struct Entry {
    target: PathBuf,
    before: Option<Stamp>,
    after: Option<Stamp>,
    backup: Option<String>,
    staged: Option<PathBuf>,
    #[serde(default)]
    restored: Option<Stamp>,
    #[serde(default)]
    rollback_staged: Option<PathBuf>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Phase {
    Prepared,
    Committing,
    RollingBack,
    Committed,
}

#[derive(Debug, Deserialize, Serialize)]
struct Journal {
    version: u8,
    phase: Phase,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    #[cfg(test)]
    BeforeSecondCommit,
    #[cfg(test)]
    CrashAfterFirstCommit,
    #[cfg(test)]
    CrashDuringRollback,
}

struct Change<'a> {
    target: PathBuf,
    content: Option<&'a str>,
    expected: Option<&'a str>,
    expected_encoding: Option<Encoding>,
    expected_disk: Option<&'a ExpectedDisk>,
    expected_opened: Option<&'a TextFile>,
    create_only: bool,
    encoding: Encoding,
    eol: Eol,
    preserve_eol: bool,
}

#[cfg(test)]
fn save_bundle_at(root: &Path, request: NativeBundleRequest, fault: Fault) -> NativeBundleResult {
    bundle_result(save_bundle_inner(root, &request, &[], false, fault))
}

fn bundle_result(
    result: Result<(SavedFile, Option<SavedFile>), NativeSaveError>,
) -> NativeBundleResult {
    match result {
        Ok((native, markdown)) => NativeBundleResult {
            ok: true,
            native: Some(native),
            markdown,
            error: None,
        },
        Err(error) => NativeBundleResult::failed(error),
    }
}

fn save_bundle_inner(
    root: &Path,
    request: &NativeBundleRequest,
    opened: &[&TextFile],
    preserve_native_eol: bool,
    fault: Fault,
) -> Result<(SavedFile, Option<SavedFile>), NativeSaveError> {
    if request
        .encoding
        .is_some_and(|encoding| encoding != Encoding::Utf8)
    {
        return Err(NativeSaveError::new(
            "encoding",
            "NB 文档使用 UTF-8 编码保存。",
        ));
    }
    if request.markdown.is_some() && request.remove_markdown.is_some() {
        return Err(NativeSaveError::new(
            "invalid-request",
            "不能同时同步并删除 Markdown 文件",
        ));
    }
    let mut changes = vec![Change {
        target: checked_target(&request.path)?,
        content: Some(&request.content),
        expected: request.expected_hash.as_deref(),
        expected_encoding: request.expected_encoding,
        expected_disk: request.expected_disk.as_ref(),
        expected_opened: None,
        create_only: request.create_only,
        encoding: Encoding::Utf8,
        eol: request.eol.unwrap_or(Eol::Lf),
        preserve_eol: preserve_native_eol && request.eol.is_none(),
    }];
    if let Some(markdown) = &request.markdown {
        changes.push(Change {
            target: checked_target(&markdown.path)?,
            content: Some(&markdown.content),
            expected: markdown.expected_hash.as_deref(),
            expected_encoding: markdown.expected_encoding.or(markdown.encoding),
            expected_disk: markdown.expected_disk.as_ref(),
            expected_opened: None,
            create_only: false,
            encoding: markdown.encoding.unwrap_or(Encoding::Utf8),
            eol: markdown.eol.unwrap_or(Eol::Lf),
            preserve_eol: false,
        });
    }
    if let Some(markdown) = &request.remove_markdown {
        changes.push(Change {
            target: checked_target(&markdown.path)?,
            content: None,
            expected: markdown.expected_hash.as_deref(),
            expected_encoding: markdown.expected_encoding,
            expected_disk: None,
            expected_opened: None,
            create_only: false,
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            preserve_eol: false,
        });
    }
    if changes.len() == 2 && path_key(&changes[0].target) == path_key(&changes[1].target) {
        return Err(NativeSaveError::new(
            "invalid-request",
            "NoteBoard 与 Markdown 不能使用同一个文件路径",
        ));
    }
    let diagnostics = recover_at(root)?;
    if let Some(diagnostic) = diagnostics.iter().find(|diagnostic| {
        diagnostic.path.is_empty()
            || changes
                .iter()
                .any(|change| path_key(&change.target) == path_key(Path::new(&diagnostic.path)))
    }) {
        return Err(NativeSaveError::new(
            "recovery-required",
            diagnostic.message.clone(),
        ));
    }
    for change in &mut changes {
        change.expected_opened = opened
            .iter()
            .copied()
            .find(|file| path_key(&file.path) == path_key(&change.target));
    }
    #[cfg(windows)]
    let _writers = {
        let mut targets: Vec<_> = changes.iter().map(|change| &change.target).collect();
        targets.sort_by_key(|target| path_key(target));
        targets
            .into_iter()
            .map(|path| crate::WriterGuard::acquire(path))
            .collect::<io::Result<Vec<_>>>()?
    };
    fs::create_dir_all(root)?;
    let directory = tempfile::Builder::new()
        .prefix("commit-")
        .tempdir_in(root)?;
    let mut journal = Journal {
        version: 1,
        phase: Phase::Prepared,
        entries: Vec::new(),
    };
    for change in &changes {
        match prepare_entry(directory.path(), journal.entries.len(), change) {
            Ok(entry) => journal.entries.push(entry),
            Err(error) => {
                cleanup_staging(&journal);
                return Err(error);
            }
        }
    }
    if let Err(error) = write_journal(directory.path(), &journal) {
        cleanup_staging(&journal);
        return Err(error);
    }
    // From this point onwards, a crash must leave both the journal and backups.
    let directory = directory.keep();
    let commit = commit_entries(&directory, &mut journal, fault);
    #[cfg(test)]
    if fault == Fault::CrashAfterFirstCommit {
        return Err(NativeSaveError::new("io", "模拟保存中断"));
    }
    if let Err(error) = commit {
        journal.phase = Phase::RollingBack;
        let rollback = write_journal(&directory, &journal)
            .and_then(|_| rollback_entries(&directory, &mut journal, fault));
        return match rollback {
            Ok(()) => {
                cleanup_staging(&journal);
                let _ = fs::remove_dir_all(&directory);
                Err(error)
            }
            Err(recovery_error) => Err(NativeSaveError::new(
                "recovery-required",
                format!(
                    "{}。恢复副本已保留在 {}；{}",
                    error.message,
                    directory.display(),
                    recovery_error.message
                ),
            )),
        };
    }
    let native = saved_file(&journal.entries[0]);
    let markdown = request
        .markdown
        .as_ref()
        .map(|_| saved_file(&journal.entries[1]));
    finish_committed(&directory, &journal);
    Ok((native, markdown))
}

fn checked_target(path: &str) -> Result<PathBuf, NativeSaveError> {
    let path = Path::new(path);
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(NativeSaveError::new(
            "invalid-request",
            "保存路径必须是完整文件路径",
        ));
    }
    let parent = fs::canonicalize(path.parent().unwrap())?;
    let target = parent.join(path.file_name().unwrap());
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if !metadata.file_type().is_file() {
            return Err(NativeSaveError::new(
                "invalid-request",
                format!("目标不是普通文件：{}", target.display()),
            ));
        }
    }
    Ok(target)
}

fn path_key(path: &Path) -> String {
    let value = dunce::simplified(path).to_string_lossy().into_owned();
    #[cfg(windows)]
    let value = {
        let value = value.replace('/', "\\").to_lowercase();
        if let Some(unc) = value.strip_prefix("\\\\?\\unc\\") {
            format!("\\\\{unc}")
        } else {
            value.trim_start_matches("\\\\?\\").to_owned()
        }
    };
    value
}

fn prepare_entry(
    directory: &Path,
    index: usize,
    change: &Change<'_>,
) -> Result<Entry, NativeSaveError> {
    let before = stamp_optional(&change.target)?;
    if let Some(opened) = change.expected_opened
        && before
            .as_ref()
            .is_none_or(|before| !opened.matches_raw_version(before.size, &before.hash))
    {
        return Err(NativeSaveError::conflict(&change.target));
    }
    match (&before, change.expected, change.expected_disk) {
        (Some(_), _, _) if change.create_only => {
            return Err(NativeSaveError::new(
                "already-exists",
                format!(
                    "目标文件已存在，请选择其它名称：{}",
                    change.target.display()
                ),
            ));
        }
        (Some(_), _, Some(expected_disk)) => {
            if !expected_disk.matches(&change.target) {
                return Err(NativeSaveError::conflict(&change.target));
            }
        }
        (Some(_), None, None) if change.expected_opened.is_none() => {
            return Err(NativeSaveError::new(
                "conflict",
                format!(
                    "目标文件已存在，尚未确认其版本，未覆盖：{}",
                    change.target.display()
                ),
            ));
        }
        (None, Some(_), _) | (None, _, Some(_)) => {
            return Err(NativeSaveError::conflict(&change.target));
        }
        (None, None, None) if change.content.is_none() => {
            return Err(NativeSaveError::conflict(&change.target));
        }
        (Some(_), Some(expected), None) => {
            let disk_hash = normalized_text_hash(&change.target, change.expected_encoding)
                .map_err(|error| {
                    if error.kind() == io::ErrorKind::InvalidData {
                        NativeSaveError::conflict(&change.target)
                    } else {
                        error.into()
                    }
                })?;
            if disk_hash != expected.to_ascii_lowercase() {
                return Err(NativeSaveError::conflict(&change.target));
            }
        }
        _ => {}
    }
    let backup = before.as_ref().map(|_| format!("before-{index}"));
    if let Some(name) = &backup {
        copy_synced(&change.target, &directory.join(name))?;
        let backed_up = stamp(&directory.join(name))?;
        let original = before.as_ref().unwrap();
        if backed_up.hash != original.hash || backed_up.size != original.size {
            return Err(NativeSaveError::conflict(&change.target));
        }
    }
    let (staged, after) = if let Some(content) = change.content {
        let mut staged = tempfile::Builder::new()
            .prefix(".nb-commit-")
            .tempfile_in(change.target.parent().unwrap())?;
        if change.preserve_eol {
            debug_assert_eq!(change.encoding, Encoding::Utf8);
            staged.as_file_mut().write_all(content.as_bytes())?;
        } else {
            write_content(staged.as_file_mut(), content, change.encoding, change.eol)?;
        }
        staged.as_file().sync_all()?;
        let (_, path) = staged.keep().map_err(|error| error.error)?;
        let after = match stamp(&path) {
            Ok(after) => after,
            Err(error) => {
                let _ = fs::remove_file(&path);
                return Err(error.into());
            }
        };
        (Some(path), Some(after))
    } else {
        (None, None)
    };
    let entry = Entry {
        target: change.target.clone(),
        before,
        after,
        backup,
        staged,
        restored: None,
        rollback_staged: None,
    };
    if !matches_stamp(&entry.target, &entry.before).unwrap_or(false) {
        if let Some(path) = &entry.staged {
            let _ = fs::remove_file(path);
        }
        return Err(NativeSaveError::conflict(&entry.target));
    }
    Ok(entry)
}

fn commit_entries(
    directory: &Path,
    journal: &mut Journal,
    fault: Fault,
) -> Result<(), NativeSaveError> {
    journal.phase = Phase::Committing;
    write_journal(directory, journal)?;
    for entry in &journal.entries {
        if !matches_stamp(&entry.target, &entry.before)? {
            return Err(NativeSaveError::conflict(&entry.target));
        }
    }
    for (index, entry) in journal.entries.iter().enumerate() {
        #[cfg(test)]
        if index == 1 && fault == Fault::BeforeSecondCommit {
            return Err(NativeSaveError::new("io", "模拟第二份文件保存失败"));
        }
        let _ = (index, fault);
        if !matches_stamp(&entry.target, &entry.before)? {
            return Err(NativeSaveError::conflict(&entry.target));
        }
        if let Some(staged) = &entry.staged {
            if !matches_stamp(staged, &entry.after)? {
                return Err(NativeSaveError::new("io", "待保存文件的完整性检查失败"));
            }
            persist_staged(staged, &entry.target, entry.before.is_none())?;
        } else {
            // The synced backup and its journal are already durable in the app
            // recovery directory. Keep them after success so source removal is reversible.
            fs::remove_file(&entry.target)?;
        }
        sync_parent(&entry.target)?;
        #[cfg(test)]
        if index == 0 && fault == Fault::CrashAfterFirstCommit {
            return Err(NativeSaveError::new("io", "模拟保存中断"));
        }
    }
    for entry in &journal.entries {
        if !matches_stamp(&entry.target, &entry.after)? {
            return Err(NativeSaveError::conflict(&entry.target));
        }
    }
    #[cfg(test)]
    if fault == Fault::CrashDuringRollback {
        return Err(NativeSaveError::new("io", "模拟提交确认失败"));
    }
    journal.phase = Phase::Committed;
    write_journal(directory, journal)
}

fn persist_staged(staged: &Path, target: &Path, create_only: bool) -> Result<(), NativeSaveError> {
    let temporary = tempfile::TempPath::try_from_path(staged).map_err(NativeSaveError::from)?;
    if create_only {
        temporary.persist_noclobber(target).map_err(|error| {
            NativeSaveError::new(
                "conflict",
                format!(
                    "目标文件在保存期间已存在，未覆盖：{}（{}）",
                    target.display(),
                    error.error
                ),
            )
        })?;
    } else {
        guarded_rename::persist_document(temporary, target)?;
    }
    Ok(())
}

fn rollback_entries(
    directory: &Path,
    journal: &mut Journal,
    fault: Fault,
) -> Result<(), NativeSaveError> {
    // Preflight the complete set before restoring anything. An external edit on
    // either side requires manual recovery, preserving all current files.
    for entry in &journal.entries {
        let current = stamp_optional(&entry.target)?;
        if current != entry.before
            && current != entry.after
            && !(entry.restored.is_some() && current == entry.restored)
        {
            return Err(NativeSaveError::new(
                "recovery-required",
                format!(
                    "文件在保存中断后又被修改，未覆盖现有内容：{}",
                    entry.target.display()
                ),
            ));
        }
    }
    journal.phase = Phase::RollingBack;
    write_journal(directory, journal)?;
    for index in (0..journal.entries.len()).rev() {
        let entry = &journal.entries[index];
        if matches_stamp(&entry.target, &entry.before)?
            || (entry.restored.is_some() && matches_stamp(&entry.target, &entry.restored)?)
        {
            continue;
        }
        if !matches_stamp(&entry.target, &entry.after)? {
            return Err(NativeSaveError::conflict(&entry.target));
        }
        if let Some(backup) = &entry.backup {
            let backup = directory.join(backup);
            let expected = entry
                .before
                .as_ref()
                .ok_or_else(|| NativeSaveError::new("io", "恢复记录缺少原始版本"))?;
            let actual = stamp(&backup)?;
            if actual.hash != expected.hash || actual.size != expected.size {
                return Err(NativeSaveError::new("io", "恢复副本的完整性检查失败"));
            }
            let mut temporary = tempfile::Builder::new()
                .prefix(".nb-restore-")
                .tempfile_in(entry.target.parent().unwrap())?;
            io::copy(&mut File::open(backup)?, temporary.as_file_mut())?;
            temporary.as_file().sync_all()?;
            if !matches_stamp(&entry.target, &entry.after)? {
                return Err(NativeSaveError::conflict(&entry.target));
            }
            let (_, staged) = temporary
                .keep()
                .map_err(|error| NativeSaveError::from(error.error))?;
            let restored = stamp(&staged)?;
            // Record the exact restoration version before the rename so a
            // second interruption cannot mistake our restored file for an edit.
            let entry = &mut journal.entries[index];
            if let Some(previous) = &entry.rollback_staged {
                if matches_stamp(previous, &entry.restored).unwrap_or(false) {
                    let _ = fs::remove_file(previous);
                }
            }
            entry.rollback_staged = Some(staged.clone());
            entry.restored = Some(restored);
            write_journal(directory, journal)?;
            let entry = &journal.entries[index];
            if !matches_stamp(&entry.target, &entry.after)? {
                return Err(NativeSaveError::conflict(&entry.target));
            }
            persist_staged(&staged, &entry.target, entry.after.is_none())?;
        } else {
            fs::remove_file(&entry.target)?;
        }
        sync_parent(&journal.entries[index].target)?;
        #[cfg(test)]
        if fault == Fault::CrashDuringRollback {
            return Err(NativeSaveError::new("io", "模拟回滚中断"));
        }
        let _ = fault;
    }
    Ok(())
}

fn recover_at(root: &Path) -> Result<Vec<RecoveryDiagnostic>, NativeSaveError> {
    let mut diagnostics = Vec::new();
    if !root.exists() {
        return Ok(diagnostics);
    }
    for item in fs::read_dir(root)? {
        let item = item?;
        if !item.file_type()?.is_dir() || !item.file_name().to_string_lossy().starts_with("commit-")
        {
            continue;
        }
        let directory = item.path();
        let journal_path = directory.join("journal.json");
        if !journal_path.exists() {
            continue;
        }
        let mut journal: Journal = match File::open(&journal_path).and_then(|file| {
            serde_json::from_reader::<_, Journal>(file.take(1024 * 1024)).map_err(io::Error::other)
        }) {
            Ok(journal) if journal.version == 1 && journal.entries.len() <= 2 => journal,
            _ => {
                diagnostics.push(RecoveryDiagnostic {
                    path: String::new(),
                    message: format!("恢复记录无法读取，请检查 {}", directory.display()),
                });
                continue;
            }
        };
        if journal.phase == Phase::Committed {
            finish_committed(&directory, &journal);
            continue;
        }
        match rollback_entries(&directory, &mut journal, Fault::None) {
            Ok(()) => {
                cleanup_staging(&journal);
                let _ = fs::remove_dir_all(&directory);
            }
            Err(error) => {
                for entry in &journal.entries {
                    diagnostics.push(RecoveryDiagnostic {
                        path: entry.target.to_string_lossy().to_string(),
                        message: format!(
                            "{}；恢复副本保留在 {}",
                            error.message,
                            directory.display()
                        ),
                    });
                }
            }
        }
    }
    Ok(diagnostics)
}

fn finish_committed(directory: &Path, journal: &Journal) {
    cleanup_staging(journal);
    if journal.entries.iter().any(|entry| entry.after.is_none()) {
        // Retain only the removed source and the small receipt; successful
        // ordinary saves do not accumulate recovery files.
        for entry in &journal.entries {
            if entry.after.is_some() {
                if let Some(backup) = &entry.backup {
                    let _ = fs::remove_file(directory.join(backup));
                }
            }
        }
        if let (Some(root), Some(name)) = (directory.parent(), directory.file_name()) {
            let archive = root.join("removed-sources");
            if fs::create_dir_all(&archive).is_ok() {
                let _ = fs::rename(directory, archive.join(name));
            }
        }
    } else {
        let _ = fs::remove_dir_all(directory);
    }
}

fn cleanup_staging(journal: &Journal) {
    for entry in &journal.entries {
        if let Some(staged) = &entry.staged {
            if matches_stamp(staged, &entry.after).unwrap_or(false) {
                let _ = fs::remove_file(staged);
            }
        }
        if let Some(staged) = &entry.rollback_staged {
            if matches_stamp(staged, &entry.restored).unwrap_or(false) {
                let _ = fs::remove_file(staged);
            }
        }
    }
}

fn write_journal(directory: &Path, journal: &Journal) -> Result<(), NativeSaveError> {
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(file.as_file_mut(), journal)
        .map_err(|error| NativeSaveError::new("io", error.to_string()))?;
    file.as_file().sync_all()?;
    file.persist(directory.join("journal.json"))
        .map_err(|error| NativeSaveError::from(error.error))?;
    sync_parent(&directory.join("journal.json"))?;
    Ok(())
}

fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path.parent().unwrap())?.sync_all()?;
    let _ = path;
    Ok(())
}

fn copy_synced(source: &Path, destination: &Path) -> io::Result<()> {
    let mut output = File::create_new(destination)?;
    io::copy(&mut File::open(source)?, &mut output)?;
    output.sync_all()
}

fn stamp(path: &Path) -> io::Result<Stamp> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("目标不是普通文件"));
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(Stamp {
        hash: format!("{:x}", hash.finalize()),
        size: metadata.len(),
        modified_ns: metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    })
}

fn stamp_optional(path: &Path) -> io::Result<Option<Stamp>> {
    match stamp(path) {
        Ok(stamp) => Ok(Some(stamp)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn matches_stamp(path: &Path, expected: &Option<Stamp>) -> io::Result<bool> {
    Ok(stamp_optional(path)? == *expected)
}

fn saved_file(entry: &Entry) -> SavedFile {
    let stamp = entry.after.as_ref().expect("saved file has staged data");
    SavedFile {
        mtime: (stamp.modified_ns / 1_000_000) as i64,
        size: stamp.size,
        target: entry.target.clone(),
        raw_hash: stamp.hash.clone(),
    }
}

fn write_content(
    output: &mut File,
    content: &str,
    encoding: Encoding,
    eol: Eol,
) -> Result<(), NativeSaveError> {
    output.write_all(encoding.bom())?;
    let mut buffer = String::with_capacity(16 * 1024);
    let mut chars = content.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\r' || character == '\n' {
            if character == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if eol == Eol::Crlf {
                buffer.push('\r');
            }
            buffer.push('\n');
        } else {
            buffer.push(character);
        }
        if buffer.len() >= 16 * 1024 {
            write_encoded(output, &buffer, encoding)?;
            buffer.clear();
        }
    }
    write_encoded(output, &buffer, encoding)
}

fn write_encoded(
    output: &mut File,
    content: &str,
    encoding: Encoding,
) -> Result<(), NativeSaveError> {
    let bytes = text_codec::encode_body(content, encoding).ok_or_else(|| {
        NativeSaveError::new(
            "encoding",
            format!(
                "{} 无法无损保存部分 Markdown 字符，请选择其他编码。",
                encoding.label()
            ),
        )
    })?;
    output.write_all(&bytes)?;
    Ok(())
}

/// Identify an unlabelled file without holding a full raw/decoded copy in memory.
fn guess_hash_encoding(path: &Path) -> io::Result<&'static encoding_rs::Encoding> {
    let mut detector = chardetng::EncodingDetector::new();
    let mut utf8 = encoding_rs::UTF_8.new_decoder_without_bom_handling();
    let mut utf8_errors = false;
    let mut input = [0u8; 32 * 1024];
    let mut output = [0u8; 64 * 1024];
    let mut file = File::open(path)?;
    loop {
        let count = file.read(&mut input)?;
        detector.feed(&input[..count], count == 0);
        let mut offset = 0;
        loop {
            let (result, read, _, errors) =
                utf8.decode_to_utf8(&input[offset..count], &mut output, count == 0);
            utf8_errors |= errors;
            offset += read;
            if result == encoding_rs::CoderResult::InputEmpty {
                break;
            }
        }
        if count == 0 {
            break;
        }
    }
    Ok(if !utf8_errors {
        encoding_rs::UTF_8
    } else {
        let guessed = detector.guess(None, true);
        if guessed == encoding_rs::GB18030 {
            encoding_rs::GBK
        } else {
            guessed
        }
    })
}

/// Hash decoded text with CRLF/CR normalization, streaming even when the file is large.
fn normalized_text_hash(path: &Path, requested: Option<Encoding>) -> io::Result<String> {
    let mut reader = BufReader::new(File::open(path)?);
    let bom = text_codec::detect_bom(reader.fill_buf()?);
    let encoding = match requested.or(bom) {
        Some(encoding) => encoding.codec(),
        None => guess_hash_encoding(path)?,
    };
    if let Some(bom) = bom.filter(|bom| bom.codec() == encoding) {
        reader.consume(bom.bom().len());
    }
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut input = [0u8; 32 * 1024];
    let mut output = [0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut after_cr = false;
    loop {
        let count = reader.read(&mut input)?;
        let mut offset = 0;
        loop {
            let (result, read, written) = decoder.decode_to_utf8_without_replacement(
                &input[offset..count],
                &mut output,
                count == 0,
            );
            offset += read;
            let bytes = &output[..written];
            let mut start = 0;
            for (index, byte) in bytes.iter().copied().enumerate() {
                if byte == b'\r' || (after_cr && byte == b'\n') {
                    hash.update(&bytes[start..index]);
                    if byte == b'\r' {
                        hash.update(b"\n");
                    }
                    start = index + 1;
                }
                after_cr = byte == b'\r';
            }
            hash.update(&bytes[start..]);
            match result {
                encoding_rs::DecoderResult::InputEmpty => break,
                encoding_rs::DecoderResult::OutputFull => {}
                encoding_rs::DecoderResult::Malformed(..) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "无法解码磁盘版本",
                    ));
                }
            }
        }
        if count == 0 {
            break;
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(content: &str) -> String {
        format!("{:x}", Sha256::digest(content.as_bytes()))
    }

    fn request(native: &Path, markdown: &Path) -> NativeBundleRequest {
        NativeBundleRequest {
            path: native.to_string_lossy().into_owned(),
            content: "new native\r\n".into(),
            expected_hash: Some(hash("old native\n")),
            expected_encoding: None,
            expected_disk: None,
            encoding: None,
            eol: None,
            create_only: false,
            markdown: Some(MarkdownWrite {
                path: markdown.to_string_lossy().into_owned(),
                content: "new markdown\n".into(),
                expected_hash: Some(hash("old markdown\n")),
                expected_encoding: None,
                expected_disk: None,
                encoding: Some(Encoding::Utf8Bom),
                eol: Some(Eol::Crlf),
            }),
            remove_markdown: None,
        }
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let native = directory.path().join("note.nb");
        let markdown = directory.path().join("note.md");
        let recovery = directory.path().join("recovery");
        fs::write(&native, "old native\n").unwrap();
        fs::write(&markdown, "old markdown\r\n").unwrap();
        (directory, native, markdown, recovery)
    }

    #[test]
    fn opened_versions_guard_raw_bytes_and_commit_without_normalizing_native_frames() {
        let (_directory, native, markdown, recovery) = fixture();
        let coordinator = BundleCoordinator::new(recovery);
        let (file, _) = crate::open_text(&native).unwrap();
        let (sidecar, _) = crate::open_text(&markdown).unwrap();
        let mut save = request(&native, &markdown);
        save.expected_hash = None;
        save.eol = None;
        save.content = "line a\r\nline b\n".into();
        fs::write(&native, "old native\r\n").unwrap();
        let result = coordinator.save_open(&save, &[&file, &sidecar]);
        assert_eq!(result.error.unwrap().code, "conflict");
        let (file, _) = crate::open_text(&native).unwrap();
        let saved = coordinator.save_open(&save, &[&file, &sidecar]);
        assert_eq!(fs::read_to_string(&native).unwrap(), save.content);
        let mut adopted = saved.native.unwrap().into_text_file(Encoding::Utf8);
        fs::write(&native, "external after commit").unwrap();
        assert!(adopted.save("next editor version").is_err());
        assert_eq!(
            fs::read_to_string(&native).unwrap(),
            "external after commit"
        );
    }

    #[test]
    fn saves_pair_and_preserves_markdown_encoding_and_eol() {
        let (_directory, native, markdown, recovery) = fixture();
        let result = save_bundle_at(&recovery, request(&native, &markdown), Fault::None);
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(fs::read(&native).unwrap(), b"new native\n");
        assert_eq!(
            fs::read(&markdown).unwrap(),
            b"\xef\xbb\xbfnew markdown\r\n"
        );
        assert!(result.native.is_some() && result.markdown.is_some());
        assert_eq!(fs::read_dir(recovery).unwrap().count(), 0);
    }

    #[test]
    fn linked_markdown_uses_its_encoding_for_baseline_checks_and_writes() {
        let (_directory, native, markdown, recovery) = fixture();
        fs::write(&markdown, b"caf\xe9\r\n").unwrap();
        let mut save = request(&native, &markdown);
        let projection = save.markdown.as_mut().unwrap();
        projection.encoding = Some(Encoding::Windows1252);
        projection.expected_hash = Some(hash("café\n"));
        projection.content = "crème\n".into();
        let result = save_bundle_at(&recovery, save, Fault::None);
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(fs::read(&markdown).unwrap(), b"cr\xe8me\r\n");
    }

    #[cfg(windows)]
    #[test]
    fn native_bundle_commit_preserves_the_original_document_move_guard() {
        let (_directory, native, markdown, recovery) = fixture();
        let moved = native.with_file_name("moved.nb");
        let original = guarded_rename::rename_document(&native, &moved, None)
            .unwrap()
            .unwrap();
        let result = save_bundle_at(&recovery, request(&moved, &markdown), Fault::None);
        assert!(result.ok, "{:?}", result.error);
        assert_ne!(
            guarded_rename::identity(&moved).as_deref(),
            Some(original.as_str())
        );
        guarded_rename::rename_document(&moved, &native, Some(&original)).unwrap();
        assert_eq!(fs::read_to_string(&native).unwrap(), "new native\n");
    }

    #[test]
    fn native_crlf_write_recovers_legacy_input_and_preserves_json_records() {
        let (_directory, native, markdown, recovery) = fixture();
        let metadata = r#"@meta {"unknown":{"value":"café"}}"#;
        let block =
            r#"@block {"type":"paragraph","content":[{"type":"text","text":"café\nnew line"}]}"#;
        let before = format!("#!noteboard 1\n{metadata}\n{block}\n");
        let legacy = text_codec::encode_body(&before, Encoding::Windows1252).unwrap();
        fs::write(&native, legacy).unwrap();

        let mut save = request(&native, &markdown);
        save.content = before.clone();
        save.expected_hash = Some(hash(&before));
        save.expected_encoding = Some(Encoding::Windows1252);
        save.encoding = Some(Encoding::Utf8);
        save.eol = Some(Eol::Crlf);
        let result = save_bundle_at(&recovery, save, Fault::None);
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(
            fs::read_to_string(&native).unwrap(),
            before.replace('\n', "\r\n")
        );
        assert!(read_header(&native).unwrap().contains(metadata));
        assert_eq!(
            fs::read(&markdown).unwrap(),
            b"\xef\xbb\xbfnew markdown\r\n"
        );
    }

    #[test]
    fn native_format_save_rejects_an_unexpected_disk_snapshot_and_non_utf8_output() {
        let (_directory, native, markdown, recovery) = fixture();
        let mut save = request(&native, &markdown);
        save.encoding = Some(Encoding::Utf16Le);
        let result = save_bundle_at(&recovery, save, Fault::None);
        assert_eq!(result.error.unwrap().code, "encoding");
        assert_eq!(fs::read(&native).unwrap(), b"old native\n");
        assert_eq!(fs::read(&markdown).unwrap(), b"old markdown\r\n");

        let disk = super::super::read::read_file(&native).unwrap();
        let mut save = request(&native, &markdown);
        save.eol = Some(Eol::Crlf);
        save.expected_disk = Some(ExpectedDisk {
            mtime: disk.mtime,
            size: disk.size,
            encoding: disk.encoding,
            content: "old native\r".into(),
        });
        let result = save_bundle_at(&recovery, save, Fault::None);
        let error = result.error.unwrap();
        assert_eq!(error.code, "conflict");
        assert_eq!(
            path_key(Path::new(error.path.as_deref().unwrap())),
            path_key(&native)
        );
        assert_eq!(fs::read(&native).unwrap(), b"old native\n");
        assert_eq!(fs::read(&markdown).unwrap(), b"old markdown\r\n");
    }

    #[test]
    fn external_markdown_edit_rejects_entire_pair() {
        let (_directory, native, markdown, recovery) = fixture();
        fs::write(&markdown, "external edit").unwrap();
        let result = save_bundle_at(&recovery, request(&native, &markdown), Fault::None);
        assert_eq!(result.error.unwrap().code, "conflict");
        assert_eq!(fs::read_to_string(native).unwrap(), "old native\n");
        assert_eq!(fs::read_to_string(markdown).unwrap(), "external edit");
    }

    #[test]
    fn create_only_and_unknown_existing_targets_never_overwrite() {
        let (_directory, native, markdown, recovery) = fixture();
        let mut save = request(&native, &markdown);
        save.create_only = true;
        assert_eq!(
            save_bundle_at(&recovery, save, Fault::None)
                .error
                .unwrap()
                .code,
            "already-exists"
        );
        let mut save = request(&native, &markdown);
        save.markdown.as_mut().unwrap().expected_hash = None;
        assert_eq!(
            save_bundle_at(&recovery, save, Fault::None)
                .error
                .unwrap()
                .code,
            "conflict"
        );
        assert_eq!(fs::read_to_string(native).unwrap(), "old native\n");
    }

    #[test]
    fn second_write_failure_rolls_back_first_write() {
        let (_directory, native, markdown, recovery) = fixture();
        let result = save_bundle_at(
            &recovery,
            request(&native, &markdown),
            Fault::BeforeSecondCommit,
        );
        assert!(!result.ok);
        assert_eq!(fs::read_to_string(native).unwrap(), "old native\n");
        assert_eq!(fs::read_to_string(markdown).unwrap(), "old markdown\r\n");
        assert!(recover_at(&recovery).unwrap().is_empty());
    }

    #[test]
    fn crash_recovers_pair_and_does_not_overwrite_later_external_writes() {
        let (_directory, native, markdown, recovery) = fixture();
        let result = save_bundle_at(
            &recovery,
            request(&native, &markdown),
            Fault::CrashAfterFirstCommit,
        );
        assert!(!result.ok);
        assert_eq!(fs::read_to_string(&native).unwrap(), "new native\n");
        assert!(recover_at(&recovery).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&native).unwrap(), "old native\n");
        save_bundle_at(
            &recovery,
            request(&native, &markdown),
            Fault::CrashAfterFirstCommit,
        );
        fs::write(&native, "later external content").unwrap();
        let diagnostics = recover_at(&recovery).unwrap();
        assert!(!diagnostics.is_empty());
        assert_eq!(
            fs::read_to_string(&native).unwrap(),
            "later external content"
        );
        assert_eq!(fs::read_to_string(&markdown).unwrap(), "old markdown\r\n");
    }

    #[test]
    fn interruption_during_rollback_resumes_using_exact_restored_version() {
        let (_directory, native, markdown, recovery) = fixture();
        let result = save_bundle_at(
            &recovery,
            request(&native, &markdown),
            Fault::CrashDuringRollback,
        );
        assert!(!result.ok);
        assert_eq!(fs::read_to_string(&native).unwrap(), "new native\n");
        assert_eq!(fs::read_to_string(&markdown).unwrap(), "old markdown\r\n");
        assert!(recover_at(&recovery).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&native).unwrap(), "old native\n");
        assert_eq!(fs::read_dir(&recovery).unwrap().count(), 0);
    }

    #[test]
    fn source_removal_waits_for_native_commit_and_retains_recoverable_copy() {
        let (_directory, native, markdown, recovery) = fixture();
        let removal = || {
            let mut save = request(&native, &markdown);
            save.markdown = None;
            save.remove_markdown = Some(MarkdownRemoval {
                path: markdown.to_string_lossy().into_owned(),
                expected_hash: Some(hash("old markdown\n")),
                expected_encoding: None,
            });
            save
        };
        assert!(!save_bundle_at(&recovery, removal(), Fault::BeforeSecondCommit).ok);
        assert!(markdown.exists());
        assert_eq!(fs::read_to_string(&native).unwrap(), "old native\n");
        assert!(save_bundle_at(&recovery, removal(), Fault::None).ok);
        assert!(!markdown.exists());
        let directory = fs::read_dir(recovery.join("removed-sources"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(
            fs::read_to_string(directory.join("before-1")).unwrap(),
            "old markdown\r\n"
        );
        assert!(recover_at(&recovery).unwrap().is_empty());
        assert!(!markdown.exists());
    }

    #[test]
    fn hash_matches_reader_for_encodings_and_chunk_boundary_line_endings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("document.md");
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Gbk,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let mut file = File::create(&path).unwrap();
            let content = format!("{}\r\n中文\r尾部\n", "x".repeat(32767));
            write_content(&mut file, &content, encoding, Eol::Crlf).unwrap();
            drop(file);
            let decoded = super::super::read::read_file(&path)
                .unwrap()
                .content
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            assert_eq!(normalized_text_hash(&path, None).unwrap(), hash(&decoded));
        }
    }

    #[test]
    fn header_scan_is_bounded_and_never_returns_document_body() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("document.nb");
        fs::write(
            &path,
            format!(
                "#!noteboard 1\n@meta {{\"id\":\"one\"}}\n{}",
                "body".repeat(100_000)
            ),
        )
        .unwrap();
        assert_eq!(
            read_header(&path).unwrap(),
            "#!noteboard 1\n@meta {\"id\":\"one\"}\n"
        );
        fs::write(
            &path,
            format!("#!noteboard 1\n@meta {}", "x".repeat(HEADER_LIMIT as usize)),
        )
        .unwrap();
        assert_eq!(read_header(&path).unwrap(), "");
    }

    #[test]
    fn authored_source_does_not_hide_link_metadata_from_bounded_readers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("authored.nb");
        let markdown = r#"{"path":"a.md","baselineHash":"base","projectionVersion":1}"#;
        let prefix = format!("#!noteboard 1\n@meta {{\"markdown\":{markdown}");
        let source = serde_json::to_string(&"中文正文\n".repeat(20_000)).unwrap();
        fs::write(&path, format!("{prefix},\"authoring\":{{\"version\":1,\"source\":{source}}}}}\n@block {{\"type\":\"paragraph\"}}\n")).unwrap();
        assert_eq!(read_header(&path).unwrap(), format!("{prefix}}}\n"));
    }
}
