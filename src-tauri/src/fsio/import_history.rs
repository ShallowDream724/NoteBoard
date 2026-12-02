//! Import undo moves the original copy out of the workspace without touching
//! its source. Redo moves that same copy back, with no destination replacement.
use super::copy_entry::copy_entry_with_proof;
use crate::state::AppState;
use noteboard_workspace::fsops::import::ImportRecord;
pub use noteboard_workspace::fsops::import::is_live_stash;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, LazyLock, Mutex},
};
use tauri::{Manager, WebviewWindow};

#[derive(serde::Serialize)]
pub struct ImportedPath {
    path: String,
    receipt: Option<String>,
}

struct OwnedReceipt {
    window: String,
    record: Arc<Mutex<ImportRecord>>,
}

static RECEIPTS: LazyLock<Mutex<HashMap<String, OwnedReceipt>>> = LazyLock::new(Mutex::default);

fn key(path: &str) -> String {
    path.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn contains(root: &str, path: &str) -> bool {
    root == path
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with('\\'))
}

fn reject_busy_documents(
    state: &mut AppState,
    owner: &str,
    path: &Path,
    expected_keys: Option<&HashSet<String>>,
) -> Result<(), String> {
    if !state.windows.contains_key(owner) || state.is_closing(owner) {
        return Err("导入操作所属窗口已关闭".into());
    }
    let root = key(&path.to_string_lossy());
    for (document_key, record) in &state.documents {
        if contains(&root, document_key)
            && (record.owner_window != owner
                || record.is_dirty
                || expected_keys.is_some_and(|keys| !keys.contains(document_key)))
        {
            return Err(
                "导入副本包含在其他窗口打开、正在打开或尚未保存的文档，请处理后重试。".into(),
            );
        }
    }
    let pending: Vec<_> = state
        .pending_prepares
        .keys()
        .filter(|path| contains(&root, path))
        .cloned()
        .collect();
    if pending
        .iter()
        .any(|path| state.live_pending_prepare(path).is_some())
        || state
            .transfers
            .values()
            .any(|transfer| transfer.payload.is_some() && contains(&root, &key(&transfer.key)))
    {
        return Err("导入副本包含正在打开或迁移的文档，请稍后重试。".into());
    }
    Ok(())
}

fn record_for(owner: &str, receipt: &str) -> Result<Arc<Mutex<ImportRecord>>, String> {
    RECEIPTS
        .lock()
        .ok()
        .and_then(|records| {
            records
                .get(receipt)
                .filter(|record| record.window == owner)
                .map(|record| Arc::clone(&record.record))
        })
        .ok_or_else(|| "导入记录不可用，请检查原文件和导入副本。".into())
}

#[tauri::command]
pub async fn copy_path_into_directory_with_receipt(
    window: WebviewWindow,
    source: String,
    directory: String,
) -> Result<ImportedPath, String> {
    let owner = window.label().to_owned();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (path, proof) = copy_entry_with_proof(Path::new(&source), Path::new(&directory), true)?;
        let receipt = proof
            .and_then(|proof| ImportRecord::new(path.clone(), proof))
            .and_then(|record| {
                let state = app.state::<Mutex<AppState>>();
                let state = state.lock().ok()?;
                if !state.windows.contains_key(&owner) || state.is_closing(&owner) {
                    return None;
                }
                let receipt = uuid::Uuid::new_v4().to_string();
                RECEIPTS.lock().ok()?.insert(
                    receipt.clone(),
                    OwnedReceipt {
                        window: owner,
                        record: Arc::new(Mutex::new(record)),
                    },
                );
                Some(receipt)
            });
        Ok(ImportedPath {
            path: path.to_string_lossy().into_owned(),
            receipt,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn undo_copied_path(
    window: WebviewWindow,
    path: String,
    receipt: String,
    expected_keys: Option<Vec<String>>,
) -> Result<(), String> {
    let owner = window.label().to_owned();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let record = record_for(&owner, &receipt)?;
        let mut record = record.lock().map_err(|_| "导入记录不可用")?;
        if key(&path) != key(&record.path().to_string_lossy()) {
            return Err("导入路径与当前记录不一致。".into());
        }
        let expected_keys = expected_keys
            .unwrap_or_default()
            .iter()
            .map(|path| key(path))
            .collect();
        record.undo(|record, target| {
            let state = app.state::<Mutex<AppState>>();
            let mut state = state.lock().map_err(|_| "文档归属状态不可用")?;
            reject_busy_documents(&mut state, &owner, record.path(), Some(&expected_keys))?;
            record.move_copy(record.path(), target)
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn redo_copied_path(
    window: WebviewWindow,
    path: String,
    receipt: String,
) -> Result<(), String> {
    let owner = window.label().to_owned();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let record = record_for(&owner, &receipt)?;
        let mut record = record.lock().map_err(|_| "导入记录不可用")?;
        if key(&path) != key(&record.path().to_string_lossy()) {
            return Err("导入路径与当前记录不一致。".into());
        }
        record.redo(|record, source| {
            let state = app.state::<Mutex<AppState>>();
            let mut state = state.lock().map_err(|_| "文档归属状态不可用")?;
            reject_busy_documents(&mut state, &owner, record.path(), None)?;
            record.move_copy(source, record.path())
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn release_copied_receipts(window: WebviewWindow, receipts: Vec<String>) {
    let receipts: HashSet<_> = receipts.into_iter().collect();
    let _ = release_matching(window.label(), |key| receipts.contains(key));
}

pub fn release_window(owner: &str) -> Option<tauri::async_runtime::JoinHandle<()>> {
    release_matching(owner, |_| true)
}

fn release_matching(
    owner: &str,
    selected: impl Fn(&str) -> bool,
) -> Option<tauri::async_runtime::JoinHandle<()>> {
    let records = RECEIPTS
        .lock()
        .map(|mut receipts| {
            receipts
                .extract_if(|key, receipt| receipt.window == owner && selected(key))
                .map(|(_, receipt)| receipt.record)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (!records.is_empty()).then(|| {
        tauri::async_runtime::spawn_blocking(move || {
            for record in records {
                if let Ok(record) = record.lock() {
                    record.recycle_released_copy();
                }
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    const STASH_PREFIX: &str = ".noteboard-import-recovery-";
    use crate::{dto::DocumentKind, registry::documents::DocumentRegistry};

    fn tracked(source: &Path, workspace: &Path) -> ImportRecord {
        let (path, proof) = copy_entry_with_proof(source, workspace, true).unwrap();
        ImportRecord::new(path, proof.unwrap()).unwrap()
    }

    fn undo(record: &mut ImportRecord) -> Result<(), String> {
        record.undo(|entry, target| entry.move_copy(entry.path(), target))
    }

    fn redo(record: &mut ImportRecord) -> Result<(), String> {
        record.redo(|entry, source| entry.move_copy(source, entry.path()))
    }

    #[test]
    fn restores_the_same_copy_across_cycles_without_consulting_the_source() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("external.txt");
        let workspace = root.path().join("workspace");
        fs::write(&source, "imported").unwrap();
        fs::create_dir(&workspace).unwrap();
        let mut record = tracked(&source, &workspace);
        undo(&mut record).unwrap();
        assert!(!record.path().exists());
        fs::write(&source, "changed outside").unwrap();
        fs::write(record.path(), "new project file").unwrap();
        assert!(redo(&mut record).is_err());
        assert_eq!(
            fs::read_to_string(record.path()).unwrap(),
            "new project file"
        );
        fs::remove_file(record.path()).unwrap();
        redo(&mut record).unwrap();
        undo(&mut record).unwrap();
        redo(&mut record).unwrap();
        assert_eq!(fs::read_to_string(record.path()).unwrap(), "imported");
        assert_eq!(fs::read_to_string(&source).unwrap(), "changed outside");
    }

    #[test]
    fn edited_imports_and_replacements_are_left_in_place() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("notes");
        let workspace = root.path().join("workspace");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&workspace).unwrap();
        fs::write(source.join("original"), "before").unwrap();
        let mut record = tracked(&source, &workspace);

        fs::write(record.path().join("new"), "new content").unwrap();
        assert!(undo(&mut record).unwrap_err().contains("已改变"));
        assert_eq!(
            fs::read_to_string(record.path().join("new")).unwrap(),
            "new content"
        );
        fs::remove_file(record.path().join("new")).unwrap();
        fs::write(record.path().join("original"), "after!").unwrap();
        assert!(undo(&mut record).unwrap_err().contains("已改变"));
        assert_eq!(
            fs::read_to_string(record.path().join("original")).unwrap(),
            "after!"
        );

        let prior = workspace.join("prior-copy");
        fs::rename(record.path(), &prior).unwrap();
        fs::create_dir(record.path()).unwrap();
        fs::write(record.path().join("original"), "before").unwrap();
        assert!(undo(&mut record).is_err());
        assert_eq!(
            fs::read_to_string(record.path().join("original")).unwrap(),
            "before"
        );
        assert_eq!(
            fs::read_to_string(prior.join("original")).unwrap(),
            "after!"
        );
        assert_eq!(
            fs::read_to_string(source.join("original")).unwrap(),
            "before"
        );
    }

    #[test]
    fn only_the_registered_recovery_directory_is_hidden() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("external.txt");
        let workspace = root.path().join("workspace");
        fs::write(&source, "imported").unwrap();
        fs::create_dir(&workspace).unwrap();
        fs::create_dir(workspace.join(format!("{STASH_PREFIX}owned-by-user"))).unwrap();

        let mut record = tracked(&source, &workspace);
        undo(&mut record).unwrap();
        let stashed = fs::read_dir(&workspace)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| is_live_stash(path))
            .unwrap();
        assert!(is_live_stash(&stashed));
        let entries = super::super::dir::read_directory(&workspace, true).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, format!("{STASH_PREFIX}owned-by-user"));
        redo(&mut record).unwrap();
        assert!(!is_live_stash(&stashed));
    }

    #[test]
    fn undo_allows_only_captured_clean_documents_from_the_same_window() {
        let mut state = AppState::for_startup();
        let root = Path::new(r"C:\workspace\imported");
        let child = r"C:\workspace\imported\test.txt";
        DocumentRegistry::register(&mut state.documents, "nb-main", child, DocumentKind::Code);
        let child = key(child);
        let captured = HashSet::from([child.clone()]);
        assert!(reject_busy_documents(&mut state, "nb-main", root, Some(&captured)).is_ok());
        assert!(reject_busy_documents(&mut state, "nb-main", root, Some(&HashSet::new())).is_err());
        state.documents.get_mut(&child).unwrap().is_dirty = true;
        assert!(reject_busy_documents(&mut state, "nb-main", root, Some(&captured)).is_err());
        let record = state.documents.get_mut(&child).unwrap();
        record.is_dirty = false;
        record.owner_window = "nb-other".into();
        assert!(reject_busy_documents(&mut state, "nb-main", root, Some(&captured)).is_err());
    }
}
