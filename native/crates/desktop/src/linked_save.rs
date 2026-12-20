//! Prepare the linked sidecar at the disk save boundary.
use crate::app::document_images::{self, Prepared, References};
use noteboard_document::{Document, Format, LinkedTextPatch};
use noteboard_workspace::{
    Encoding, TextFile, file_key,
    native_bundle::{
        BundleCoordinator, LinkedMarkdown, MarkdownWrite, NativeBundleRequest, coordinator,
        hash_text, resolve_markdown_link, unlink_markdown, update_markdown_baseline,
    },
    open_text,
};
use std::{
    fmt, io,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct LinkedSaved {
    pub native_disk: String,
    pub markdown_path: Option<PathBuf>,
    pub update: Option<LinkedUpdate>,
    pub rebase: Option<RebasedSource>,
    pub images: References,
}

impl LinkedSaved {
    pub fn add_images(saved: Option<Self>, prepared: Option<Prepared>) -> Option<Self> {
        let Some(prepared) = prepared else { return saved };
        let mut saved = saved.unwrap_or(Self {
            native_disk: prepared.content,
            markdown_path: None,
            update: None,
            rebase: None,
            images: References::new(),
        });
        saved.images = prepared.references;
        Some(saved)
    }
}

pub(crate) struct RebasedSource {
    pub from: PathBuf,
    pub to: PathBuf,
    pub authored: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LinkState {
    Accepted(Arc<Receipt>),
    Undone(Arc<Receipt>),
    Unlinked,
}

#[derive(Debug)]
pub(crate) struct Receipt {
    path: PathBuf,
    baseline: Option<String>,
    hash: String,
    patches: Vec<LinkedTextPatch>,
    expected: Option<TextFile>,
}

impl PartialEq for Receipt {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.baseline == other.baseline && self.hash == other.hash
            && self.patches == other.patches
            && match (&self.expected, &other.expected) {
                (Some(a), Some(b)) => a.same_saved_version(b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for Receipt {}

pub(crate) struct LinkedUpdate {
    pub patch: Option<(Range<usize>, String)>,
    pub state: LinkState,
    pub changed_blocks: usize,
}

impl LinkedUpdate {
    pub fn path(&self) -> Option<&Path> {
        match &self.state {
            LinkState::Accepted(receipt) => Some(&receipt.path),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LinkedIssue {
    pub path: PathBuf,
    pub message: String,
}

impl fmt::Display for LinkedIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LinkedIssue {}

impl LinkState {
    pub fn confirm_overwrite(file: TextFile, markdown: &str) -> Self {
        Self::Accepted(Arc::new(Receipt {
            path: file.path.clone(),
            baseline: None,
            hash: hash_text(markdown),
            patches: Vec::new(),
            expected: Some(file),
        }))
    }

    fn receipt(&self, path: &Path, baseline: &str) -> Option<&Receipt> {
        let Self::Accepted(receipt) = self else {
            return None;
        };
        (receipt.path == path
            && receipt
                .baseline
                .as_deref()
                .is_none_or(|hash| hash == baseline))
        .then_some(receipt)
    }

    pub fn undone(&self) -> Option<Self> {
        match self {
            Self::Accepted(receipt) if receipt.baseline.is_some() => {
                Some(Self::Undone(receipt.clone()))
            }
            _ => None,
        }
    }
}

pub(crate) struct Sidecar {
    pub file: TextFile,
    pub text: String,
    hash: String,
}

impl Sidecar {
    fn read(link: &LinkedMarkdown) -> io::Result<Self> {
        let (file, text) = open_text(&link.path).map_err(|error| {
            let message = format!("无法读取关联 Markdown：{error}");
            io::Error::other(LinkedIssue {
                path: link.path.clone(),
                message,
            })
        })?;
        let hash = hash_text(&text);
        Ok(Self { file, text, hash })
    }

    pub fn issue(&self, message: impl Into<String>) -> io::Error {
        io::Error::other(LinkedIssue {
            path: self.file.path.clone(),
            message: message.into(),
        })
    }
}

pub(crate) struct LinkObservation {
    pub sidecar: Sidecar,
    pub update: io::Result<Option<LinkedUpdate>>,
    pub matches_baseline: bool,
}

pub(crate) fn linked_path(owner: &Path, native: &str) -> Result<Option<PathBuf>, String> {
    Ok(resolve_markdown_link(owner, native)?.map(|link| file_key(&link.path).unwrap_or(link.path)))
}

pub(crate) fn portable_source(owner: &Path, native: &str, target: &Path) -> Result<String, String> {
    Document::open(Format::NoteBoard, native)
        .portable_markdown(target.parent().filter(|parent| Some(*parent) != owner.parent()))
        .map_err(|error| error.to_string())
}

pub(crate) fn adopt_sidecar(owner: &Path, native: &str, sidecar: &Sidecar) -> io::Result<LinkedUpdate> {
    let mut markdown = Document::open(Format::Markdown, &sidecar.text);
    markdown.rebase_file_references(&sidecar.file.path, owner).map_err(io::Error::other)?;
    let current = Document::open(Format::NoteBoard, native);
    Ok(LinkedUpdate {
        patch: Some((0..current.source().len(), markdown.source().to_owned())),
        state: LinkState::confirm_overwrite(sidecar.file.clone(), &sidecar.text),
        changed_blocks: 0,
    })
}

pub(crate) fn detached_copy(
    format: Format,
    owner: &Path,
    target: &Path,
    source: &str,
    folder: &str,
) -> io::Result<String> {
    let rebased;
    let mut source = source;
    if owner.parent() != target.parent() {
        let mut document = Document::open(format, source);
        document.rebase_file_references(owner, target).map_err(io::Error::other)?;
        rebased = document.try_serialize().map_err(io::Error::other)?;
        source = &rebased;
    }
    let detached = if format == Format::NoteBoard {
        unlink_markdown(source).map_err(io::Error::other)?
    } else {
        source.to_owned()
    };
    Ok(document_images::prepare(format, &detached, target, folder)?
        .map_or(detached, |prepared| prepared.content))
}

pub(crate) fn save(
    file: &mut TextFile,
    source: &str,
    unavailable: &[PathBuf],
    state: Option<&LinkState>,
    allow_merge: bool,
) -> io::Result<Option<LinkedSaved>> {
    if state == Some(&LinkState::Unlinked) {
        let disk = unlink_markdown(source).map_err(io::Error::other)?;
        file.save_as_encoding(&disk, Encoding::Utf8)?;
        return Ok(Some(LinkedSaved {
            native_disk: disk,
            markdown_path: None,
            update: None,
            rebase: None,
            images: References::new(),
        }));
    }
    let Some((file_saved, result)) = save_bundle(
        coordinator(),
        &file.path,
        &file.path,
        Some(file),
        source,
        unavailable,
        state,
        allow_merge,
    )?
    else {
        return Ok(None);
    };
    *file = file_saved;
    Ok(Some(result))
}

pub(crate) fn save_as(
    owner: Option<&Path>,
    path: &Path,
    overwrite: bool,
    source: &str,
    unavailable: &[PathBuf],
    state: Option<&LinkState>,
    image_folder: &str,
) -> io::Result<Option<(TextFile, LinkedSaved)>> {
    let owner = owner.unwrap_or(path);
    let has_link = linked_path(owner, source)
        .map_err(io::Error::other)?
        .is_some();
    let (rewritten, rebase) = if owner.parent() != path.parent() {
        let mut document = Document::open(Format::NoteBoard, source);
        // Record the origin change even when the present text has no images.
        // Earlier undo snapshots can still contain relative references.
        document
            .rebase_file_references(owner, path)
            .map_err(io::Error::other)?;
        (
            Some(document.try_serialize().map_err(io::Error::other)?),
            Some(RebasedSource {
                from: owner.to_owned(),
                to: path.to_owned(),
                authored: document.source().to_owned(),
            }),
        )
    } else {
        (None, None)
    };
    let source = rewritten.as_deref().unwrap_or(source);
    let prepared = document_images::prepare(Format::NoteBoard, source, path, image_folder)?;
    if !has_link && rebase.is_none() && prepared.is_none() {
        return Ok(None);
    }
    let source = prepared.as_ref().map_or(source, |prepared| &prepared.content);
    let snapshot = if overwrite {
        let (snapshot, _) = open_text(path)
            .map_err(|error| io::Error::other(format!("无法读取另存为的目标文件：{error}")))?;
        Some(snapshot)
    } else {
        None
    };
    if !has_link || state == Some(&LinkState::Unlinked) {
        let disk = if has_link {
            unlink_markdown(source).map_err(io::Error::other)?
        } else {
            source.to_owned()
        };
        let file = if let Some(mut opened) = snapshot {
            opened.save_as_encoding(&disk, Encoding::Utf8)?;
            opened
        } else {
            TextFile::create_new(path, &disk)?
        };
        return Ok(Some((
            file,
            LinkedSaved {
                native_disk: disk,
                markdown_path: None,
                update: None,
                rebase,
                images: prepared.map_or_else(References::new, |prepared| prepared.references),
            },
        )));
    }
    let mut result = save_bundle(
        coordinator(),
        owner,
        path,
        snapshot.as_ref(),
        source,
        unavailable,
        state,
        false,
    )?;
    if let Some((_, saved)) = &mut result {
        saved.rebase = rebase;
        saved.images = prepared.map_or_else(References::new, |prepared| prepared.references);
    }
    Ok(result)
}

fn save_bundle(
    coordinator: &BundleCoordinator,
    owner: &Path,
    target: &Path,
    target_snapshot: Option<&TextFile>,
    source: &str,
    unavailable: &[PathBuf],
    state: Option<&LinkState>,
    allow_merge: bool,
) -> io::Result<Option<(TextFile, LinkedSaved)>> {
    let Some(link) = resolve_markdown_link(owner, source).map_err(io::Error::other)? else {
        return Ok(None);
    };
    let sidecar = Sidecar::read(&link)?;
    if unavailable.iter().any(|path| path == &sidecar.file.path) {
        return Err(io::Error::other(
            "关联 Markdown 有未保存的修改或正在保存，请先处理该标签。",
        ));
    }
    let receipt = state.and_then(|state| state.receipt(&sidecar.file.path, &link.baseline_hash));
    if receipt.and_then(|receipt| receipt.expected.as_ref()).is_some_and(|expected| {
        !expected.same_saved_version(&sidecar.file)
    }) {
        return Err(sidecar.issue("确认之后，关联 Markdown 又发生了变化。"));
    }
    let mut document = Document::open(Format::NoteBoard, source);
    let mut update = None;
    if !sidecar.hash.eq_ignore_ascii_case(&link.baseline_hash)
        && !receipt.is_some_and(|receipt| receipt.hash == sidecar.hash)
    {
        if matches!(state, Some(LinkState::Undone(prior))
            if prior.path == sidecar.file.path && prior.baseline.as_deref() == Some(&link.baseline_hash))
        {
            return Err(sidecar.issue("此前合并的 Markdown 修改已被撤销，请决定如何保存。"));
        }
        if receipt.is_some_and(|receipt| receipt.baseline.is_none()) {
            return Err(sidecar.issue("确认之后，关联 Markdown 又发生了变化。"));
        }
        let base = if owner == target && allow_merge {
            target_snapshot
                .ok_or_else(|| sidecar.issue("缺少已打开的原生文档版本。"))?
                .read_saved_text()?
        } else {
            return Err(sidecar.issue("请先处理关联 Markdown 的外部修改，再保存。"));
        };
        update = Some(merge(
            owner,
            &base,
            &link,
            &sidecar,
            &mut document,
            receipt,
        )?);
    }
    let rebase = target
        .parent()
        .filter(|directory| Some(*directory) != sidecar.file.path.parent());
    let markdown = document
        .portable_markdown(rebase)
        .map_err(io::Error::other)?;
    let merged_disk = if update.is_some() {
        Some(document.try_serialize().map_err(io::Error::other)?)
    } else {
        None
    };
    let disk = update_markdown_baseline(
        merged_disk.as_deref().unwrap_or(source),
        &hash_text(&markdown),
        (owner.parent() != target.parent()).then_some(sidecar.file.path.as_path()),
    )
    .map_err(io::Error::other)?;
    let eol = noteboard_workspace::read::detect_eol(&sidecar.text);
    let request = NativeBundleRequest {
        path: target.to_string_lossy().into_owned(),
        content: disk,
        expected_hash: None,
        expected_encoding: None,
        expected_disk: None,
        encoding: Some(Encoding::Utf8),
        eol: None,
        create_only: target_snapshot.is_none(),
        markdown: Some(MarkdownWrite {
            path: sidecar.file.path.to_string_lossy().into_owned(),
            content: markdown,
            expected_hash: Some(sidecar.hash.clone()),
            expected_disk: None,
            expected_encoding: Some(sidecar.file.encoding()),
            encoding: Some(sidecar.file.encoding()),
            eol: Some(eol),
        }),
        remove_markdown: None,
    };
    let snapshots: Vec<_> = target_snapshot
        .into_iter()
        .chain(Some(&sidecar.file))
        .collect();
    let saved = coordinator.save_open(&request, &snapshots);
    let native = saved.native.ok_or_else(|| match saved.error {
        Some(error)
            if error.code == "conflict"
                && error
                    .path
                    .as_ref()
                    .is_some_and(|path| Path::new(path) == sidecar.file.path) =>
        {
            io::Error::other(LinkedIssue {
                path: sidecar.file.path.clone(),
                message: error.message,
            })
        }
        Some(error) if error.code == "conflict" => io::Error::new(io::ErrorKind::AlreadyExists, error.message),
        Some(error) => io::Error::other(error.message),
        None => io::Error::other("保存配对文档失败。"),
    })?;
    Ok(Some((
        native.into_text_file(Encoding::Utf8),
        LinkedSaved {
            native_disk: request.content,
            markdown_path: Some(sidecar.file.path),
            update,
            rebase: None,
            images: References::new(),
        },
    )))
}

pub(crate) fn inspect(owner: &Path, native: &str) -> io::Result<Option<LinkedUpdate>> {
    observe(owner, native)?.map_or(Ok(None), |observation| observation.update)
}

pub(crate) fn observe(owner: &Path, native: &str) -> io::Result<Option<LinkObservation>> {
    let Some(link) = resolve_markdown_link(owner, native).map_err(io::Error::other)? else {
        return Ok(None);
    };
    let sidecar = Sidecar::read(&link)?;
    let matches_baseline = sidecar.hash.eq_ignore_ascii_case(&link.baseline_hash);
    let update = if matches_baseline {
        Ok(None)
    } else {
        let mut document = Document::open(Format::NoteBoard, native);
        merge(owner, native, &link, &sidecar, &mut document, None).map(Some)
    };
    Ok(Some(LinkObservation { sidecar, update, matches_baseline }))
}

fn merge(
    owner: &Path,
    disk: &str,
    link: &LinkedMarkdown,
    sidecar: &Sidecar,
    local: &mut Document,
    receipt: Option<&Receipt>,
) -> io::Result<LinkedUpdate> {
    let saved_link = resolve_markdown_link(owner, disk).map_err(io::Error::other)?;
    if saved_link.as_ref().is_none_or(|saved| {
        saved.baseline_hash != link.baseline_hash
            || saved.path != link.path
            || saved.projection_version != 1
            || saved.baseline_hash.len() != 64
            || !saved
                .baseline_hash
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
    }) {
        return Err(sidecar.issue("关联 Markdown 的原始基线不可用。"));
    }
    let base = Document::open(Format::NoteBoard, disk);
    let rebase = owner
        .parent()
        .filter(|directory| Some(*directory) != sidecar.file.path.parent());
    // As in the stable editor, a v1 sidecar's before-image is reconstructed
    // from the saved NB tree. Compare its parsed structure and styles so that
    // historical differences such as fence width do not count as content edits.
    let projection = base
        .portable_markdown(rebase)
        .map_err(|error| sidecar.issue(error.to_string()))?;
    let projection = Document::open(Format::Markdown, &projection);
    let external = Document::open(Format::Markdown, &sidecar.text);
    let revision = local.revision();
    let merged = local
        .merge_linked_markdown(
            &base,
            &projection,
            &external,
            receipt.map_or(&[], |r| r.patches.as_slice()),
        )
        .map_err(|error| {
            let location = error
                .path
                .iter()
                .map(|index| (index + 1).to_string())
                .collect::<Vec<_>>()
                .join(" / ");
            sidecar.issue(if location.is_empty() {
                error.to_string()
            } else {
                format!("{}（块 {location}）", error.message)
            })
        })?;
    Ok(LinkedUpdate {
        patch: local.take_latest_edit(revision),
        state: LinkState::Accepted(Arc::new(Receipt {
            path: sidecar.file.path.clone(),
            baseline: Some(link.baseline_hash.clone()),
            hash: sidecar.hash.clone(),
            patches: merged.patches,
            expected: None,
        })),
        changed_blocks: merged.changed_blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn conflict_copy_is_independent_and_keeps_images_resolving_from_its_new_folder() {
        let temp = tempfile::tempdir().unwrap();
        let owner = temp.path().join("note.nb");
        let sidecar = temp.path().join("note.md");
        let image = temp.path().join("plot.png");
        let target = temp.path().join("copies").join("note-version.nb");
        fs::create_dir(target.parent().unwrap()).unwrap();
        fs::write(&sidecar, "external Markdown").unwrap();
        fs::write(&image, b"original image fixture").unwrap();
        let source = "#!noteboard 1\n@meta {\"markdown\":{\"path\":\"note.md\",\"baselineHash\":\"\",\"projectionVersion\":1}}\n";
        let mut note = Document::open(Format::NoteBoard, source);
        note.sync_source("![本地图](./plot.png)\n").unwrap();
        let source = note.try_serialize().unwrap();
        let copy = detached_copy(Format::NoteBoard, &owner, &target, &source, "img").unwrap();
        assert!(resolve_markdown_link(&target, &copy).unwrap().is_none());
        let copied_note = Document::open(Format::NoteBoard, &copy);
        let directory = noteboard_document::document_directory(&target).unwrap();
        let mut paths = Vec::new();
        for mut node in copied_note.blocks().into_iter().filter_map(|block| block.node) {
            noteboard_document::image_assets::visit::<std::convert::Infallible>(&mut node, &mut |source| {
                let path = directory.join(source).unwrap().to_file_path().unwrap();
                paths.push(file_key(&path).unwrap());
                Ok(None)
            }).unwrap();
        }
        assert_eq!(paths, [file_key(&image).unwrap()]);
        assert_eq!(fs::read_to_string(sidecar).unwrap(), "external Markdown");
    }

    #[test]
    fn linked_save_updates_both_versions_and_detects_in_memory_and_external_edits() {
        let temp = tempfile::tempdir().unwrap();
        let coordinator = BundleCoordinator::new(temp.path().join("journal"));
        let native = temp.path().join("note.nb");
        let markdown = temp.path().join("note.md");
        let original_markdown = "旧版\r\n";
        fs::write(&markdown, original_markdown).unwrap();
        let meta = json!({
            "markdown": {
                "path": "note.md",
                "baselineHash": hash_text(original_markdown),
                "projectionVersion": 1,
            },
            "custom": {"keep": true},
        });
        let original = format!(
            "#!noteboard 1\r\n@meta {meta}\r\n@block {{\"type\":\"paragraph\",\"content\":[{{\"type\":\"text\",\"text\":\"旧版\"}}]}}\n"
        );
        fs::write(&native, &original).unwrap();
        let (file, disk) = open_text(&native).unwrap();
        let mut document = Document::open(Format::NoteBoard, &disk);
        document
            .sync_source("# 标题\n\n[参考](https://example.test)\n\n| A |\n| --- |\n| B |")
            .unwrap();
        let source = document.try_serialize().unwrap();
        let canonical = file_key(&markdown).unwrap();

        assert!(
            save_bundle(
                &coordinator,
                &native,
                &native,
                Some(&file),
                &source,
                &[canonical.clone()],
                None,
                true,
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&native).unwrap(), original);
        let (file, linked) = save_bundle(
            &coordinator,
            &native,
            &native,
            Some(&file),
            &source,
            &[],
            None,
            true,
        )
        .unwrap()
        .unwrap();
        let saved = fs::read_to_string(&markdown).unwrap();
        assert!(saved.contains("# 标题\r\n"));
        assert!(saved.contains("[参考](https://example.test)"));
        assert!(saved.contains("| B |"));
        assert_eq!(linked.markdown_path, Some(canonical));
        assert_eq!(linked.native_disk, fs::read_to_string(&native).unwrap());
        let link = resolve_markdown_link(&native, &linked.native_disk)
            .unwrap()
            .unwrap();
        assert_eq!(link.baseline_hash, hash_text(&saved));
        assert!(linked.native_disk.contains("\"custom\":{\"keep\":true}"));

        document.adopt_saved_disk(&linked.native_disk);
        document.sync_source("# 再次保存").unwrap();
        let source = document.try_serialize().unwrap();
        let (file, _) = save_bundle(
            &coordinator,
            &native,
            &native,
            Some(&file),
            &source,
            &[],
            None,
            true,
        )
        .unwrap()
        .unwrap();
        fs::write(&markdown, "外部修改").unwrap();
        let native_before = fs::read(&native).unwrap();
        assert!(
            save_bundle(
                &coordinator,
                &native,
                &native,
                Some(&file),
                &source,
                &[],
                None,
                true,
            )
            .is_err()
        );
        assert_eq!(fs::read(&native).unwrap(), native_before);
        assert_eq!(fs::read_to_string(&markdown).unwrap(), "外部修改");
    }
}
