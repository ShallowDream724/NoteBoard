//! Each child owns one editor session. Its initial key stays stable for undo
//! and queued writes, while the disk baseline follows successful Save As calls.
use super::{
    authorize_document_path, fsio, nbpath, require_editor, settings, DocumentKind, DocumentPayload,
    Encoding, Eol, Input, Session, State, WebviewWindow, WriteResult,
};
use serde::Serialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use tauri_plugin_fs::FsExt;

pub(super) fn authorize_launch(name: OsString) -> Result<String, String> {
    if Path::new(&name).is_absolute() {
        return authorize_document_path(name);
    }
    let name = name.into_string().map_err(|_| "无效的专用文档名称")?;
    if !matches!(
        name.as_str(),
        "未命名.excalidraw" | "未命名.bitable" | "未命名.mindmap" | "未命名.drawio"
    ) {
        return Err("无效的专用文档草稿".into());
    }
    Ok(name)
}

pub(super) fn empty(name: &str) -> DocumentPayload {
    let (kind, language) = crate::dto::kind_from_path(name);
    DocumentPayload {
        key: name.into(),
        display_name: name.into(),
        dir_path: String::new(),
        kind,
        language,
        content: Some(String::new()),
        encoding: Encoding::Utf8,
        eol: Eol::Lf,
        size: 0,
        mtime: 0,
        readonly: false,
    }
}

fn validate_target(path: String, kind: DocumentKind) -> Result<String, String> {
    let path = authorize_document_path(path.into())?;
    if crate::dto::kind_from_path(&path).0 != kind {
        return Err("请选择与当前文档相同的文件格式。".into());
    }
    Ok(path)
}

fn staging_path(root: &Path, name: &str) -> Result<String, String> {
    if !root.is_absolute() {
        return Err("请在设置中指定暂存区的绝对路径。".into());
    }
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let name = Path::new(name);
    let stem = name
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("无效的文件名")?;
    let extension = name
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("无效的文档类型")?;
    let time = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let id = uuid::Uuid::new_v4().simple().to_string();
    root.join(format!("{stem} - 暂存 {time}-{}.{extension}", &id[..8]))
        .into_os_string()
        .into_string()
        .map_err(|_| "无法表示暂存路径".into())
}

#[derive(Serialize)]
pub(super) struct Saved {
    path: String,
    result: WriteResult,
}

#[tauri::command]
pub(super) async fn native_specialty_save_as(
    window: WebviewWindow,
    session: State<'_, Session>,
    path: Option<String>,
    content: String,
    encoding: Encoding,
    eol: Eol,
) -> Result<Saved, String> {
    require_editor(&window)?;
    if !matches!(&session.input, Input::File(_)) {
        return Err("专用文档未打开".into());
    }
    let reply = session
        .export_reply
        .clone()
        .ok_or("请更新原生工作区后再另存为")?;
    let mut state = session.baseline.lock().await;
    let baseline = state.as_mut().ok_or("文档仍在读取")?;
    let path = if let Some(path) = path {
        if !window.fs_scope().is_allowed(Path::new(&path)) {
            return Err("请通过保存对话框选择文档位置。".into());
        }
        path
    } else {
        let name = baseline.display_name.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let configured = settings::commands::load_settings()?.file.staging_directory;
            let root = if configured.trim().is_empty() {
                PathBuf::from(noteboard_settings::default_staging_directory())
            } else {
                PathBuf::from(configured.trim())
            };
            staging_path(&root, &name)
        })
        .await
        .map_err(|e| e.to_string())??
    };
    let path = validate_target(path, baseline.kind)?;
    let result = save_new(baseline, &path, content, encoding, eol, &reply).await?;
    if result.ok {
        session.host.document_saved()?;
    }
    Ok(Saved { path, result })
}

async fn save_new(
    baseline: &mut DocumentPayload,
    path: &str,
    content: String,
    encoding: Encoding,
    eol: Eol,
    reply: &Path,
) -> Result<WriteResult, String> {
    let persisted = super::normalize_content(&content, eol);
    // No unverified replacement of an existing file or another open tab.
    let result =
        fsio::commands::write_document(path.into(), content, encoding, eol, Some(true), None)
            .await?;
    if result.ok {
        let bytes =
            serde_json::to_vec(&serde_json::json!({ "path": path })).map_err(|e| e.to_string())?;
        fsio::write::atomic_write(reply, &bytes)
            .map_err(|e| format!("文件已保存到 {path}，无法更新标签：{e}"))?;
        baseline.key = nbpath::normalize_key(path);
        baseline.display_name = nbpath::basename(path);
        baseline.dir_path = nbpath::parent_dir(path).unwrap_or_default();
        baseline.content = Some(persisted);
        baseline.size = result.size;
        baseline.mtime = result.mtime;
        baseline.encoding = encoding;
        baseline.eol = eol;
        baseline.readonly = false;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_only_accepts_blank_specialty_names_or_absolute_files() {
        for ext in ["excalidraw", "drawio", "mindmap", "bitable"] {
            let name = authorize_launch(format!("未命名.{ext}").into()).unwrap();
            let draft = empty(&name);
            assert_eq!(draft.content.as_deref(), Some(""));
            assert!(draft.dir_path.is_empty());
            assert!(validate_target(format!(r"C:\笔记\文件.{ext}"), draft.kind).is_ok());
            assert!(validate_target(r"C:\笔记\文件.md".into(), draft.kind).is_err());
        }
        for invalid in ["a.bitable", r"..\未命名.drawio", "未命名.md"] {
            assert!(authorize_launch(invalid.into()).is_err());
        }
        assert!(validate_target(r"C:\笔记\文件.mindmap".into(), DocumentKind::Board).is_err());
    }

    #[test]
    fn staging_keeps_distinct_reopenable_snapshots_and_never_clobbers_existing_files() {
        let temp = tempfile::tempdir().unwrap();
        let mut doc = empty("未命名.bitable");
        let path = staging_path(temp.path(), &doc.display_name).unwrap();
        let another = staging_path(temp.path(), &doc.display_name).unwrap();
        assert_ne!(path, another);
        assert_eq!(crate::dto::kind_from_path(&path).0, doc.kind);
        let reply = temp.path().join("document.json");
        tauri::async_runtime::block_on(async {
            let result = save_new(
                &mut doc,
                &path,
                "最新内容".into(),
                Encoding::Utf8,
                Eol::Lf,
                &reply,
            )
            .await
            .unwrap();
            assert!(result.ok);
            let reopened = fsio::commands::read_document(path.clone(), None, None)
                .await
                .unwrap();
            assert_eq!(doc.key, reopened.key);
            assert_eq!(doc.content, reopened.content);
            assert_eq!(reopened.content.as_deref(), Some("最新内容"));
            let msg: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&reply).unwrap()).unwrap();
            assert_eq!(msg["path"], path);
            let result = save_new(
                &mut doc,
                &path,
                "不应覆盖".into(),
                Encoding::Utf8,
                Eol::Lf,
                &reply,
            )
            .await
            .unwrap();
            assert!(!result.ok);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "最新内容");
            assert_eq!(doc.content.as_deref(), Some("最新内容"));
        });
    }
}
