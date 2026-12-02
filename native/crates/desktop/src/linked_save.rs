//! Prepare the linked sidecar at the disk save boundary.
use noteboard_document::{Document, Format};
use noteboard_workspace::{
    Encoding, TextFile, file_key,
    native_bundle::{
        BundleCoordinator, MarkdownWrite, NativeBundleRequest, coordinator, hash_text,
        resolve_markdown_link, update_markdown_baseline,
    },
    open_text,
};
use std::path::{Path, PathBuf};

pub(crate) struct LinkedSaved {
    pub native_disk: String,
    pub markdown_path: PathBuf,
}

pub(crate) fn linked_path(owner: &Path, native: &str) -> Result<Option<PathBuf>, String> {
    Ok(resolve_markdown_link(owner, native)?.map(|link| file_key(&link.path).unwrap_or(link.path)))
}

pub(crate) fn save(
    file: &mut TextFile,
    source: &str,
    unavailable: &[PathBuf],
) -> Result<Option<LinkedSaved>, String> {
    let Some((file_saved, result)) = save_bundle(
        coordinator(),
        &file.path,
        &file.path,
        Some(file),
        source,
        unavailable,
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
) -> Result<Option<(TextFile, LinkedSaved)>, String> {
    let Some(owner) = owner else { return Ok(None) };
    if linked_path(owner, source)?.is_none() {
        return Ok(None);
    }
    let snapshot = if overwrite {
        let (snapshot, _) =
            open_text(path).map_err(|error| format!("无法读取另存为的目标文件：{error}"))?;
        Some(snapshot)
    } else {
        None
    };
    save_bundle(
        coordinator(),
        owner,
        path,
        snapshot.as_ref(),
        source,
        unavailable,
    )
}

fn save_bundle(
    coordinator: &BundleCoordinator,
    owner: &Path,
    target: &Path,
    target_snapshot: Option<&TextFile>,
    source: &str,
    unavailable: &[PathBuf],
) -> Result<Option<(TextFile, LinkedSaved)>, String> {
    let Some(link) = resolve_markdown_link(owner, source)? else {
        return Ok(None);
    };
    let (sidecar, current) = open_text(&link.path)
        .map_err(|error| format!("无法读取关联 Markdown {}：{error}", link.path.display()))?;
    if unavailable.iter().any(|path| path == &sidecar.path) {
        return Err("关联 Markdown 有未保存的修改或正在保存，请先处理该标签。".into());
    }
    if !hash_text(&current).eq_ignore_ascii_case(&link.baseline_hash) {
        return Err(format!(
            "关联 Markdown 已在外部修改，请先处理磁盘版本：{}",
            sidecar.path.display()
        ));
    }
    let rebase = owner
        .parent()
        .filter(|directory| Some(*directory) != sidecar.path.parent());
    let markdown = Document::open(Format::NoteBoard, source)
        .portable_markdown(rebase)
        .map_err(|error| error.to_string())?;
    let disk = update_markdown_baseline(
        source,
        &hash_text(&markdown),
        (owner.parent() != target.parent()).then_some(sidecar.path.as_path()),
    )?;
    let eol = noteboard_workspace::read::detect_eol(&current);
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
            path: sidecar.path.to_string_lossy().into_owned(),
            content: markdown,
            expected_hash: Some(link.baseline_hash),
            expected_disk: None,
            expected_encoding: Some(sidecar.encoding()),
            encoding: Some(sidecar.encoding()),
            eol: Some(eol),
        }),
        remove_markdown: None,
    };
    let snapshots: Vec<_> = target_snapshot.into_iter().chain(Some(&sidecar)).collect();
    let saved = coordinator.save_open(&request, &snapshots);
    let native = saved.native.ok_or_else(|| {
        saved
            .error
            .map_or_else(|| "保存配对文档失败。".into(), |error| error.message)
    })?;
    Ok(Some((
        native.into_text_file(Encoding::Utf8),
        LinkedSaved {
            native_disk: request.content,
            markdown_path: sidecar.path,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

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
                &[canonical.clone()]
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(&native).unwrap(), original);
        let (file, linked) = save_bundle(&coordinator, &native, &native, Some(&file), &source, &[])
            .unwrap()
            .unwrap();
        let saved = fs::read_to_string(&markdown).unwrap();
        assert!(saved.contains("# 标题\r\n"));
        assert!(saved.contains("[参考](https://example.test)"));
        assert!(saved.contains("| B |"));
        assert_eq!(linked.markdown_path, canonical);
        assert_eq!(linked.native_disk, fs::read_to_string(&native).unwrap());
        let link = resolve_markdown_link(&native, &linked.native_disk)
            .unwrap()
            .unwrap();
        assert_eq!(link.baseline_hash, hash_text(&saved));
        assert!(linked.native_disk.contains("\"custom\":{\"keep\":true}"));

        document.adopt_saved_disk(&linked.native_disk);
        document.sync_source("# 再次保存").unwrap();
        let source = document.try_serialize().unwrap();
        let (file, _) = save_bundle(&coordinator, &native, &native, Some(&file), &source, &[])
            .unwrap()
            .unwrap();
        fs::write(&markdown, "外部修改").unwrap();
        let native_before = fs::read(&native).unwrap();
        assert!(save_bundle(&coordinator, &native, &native, Some(&file), &source, &[]).is_err());
        assert_eq!(fs::read(&native).unwrap(), native_before);
        assert_eq!(fs::read_to_string(&markdown).unwrap(), "外部修改");
    }
}
