use noteboard_workspace::fsops::copy_entry::copy_entry;
pub(super) use noteboard_workspace::fsops::copy_entry::copy_entry_with_proof;
use std::path::Path;

#[tauri::command]
pub async fn copy_path_into_directory(source: String, directory: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        copy_entry(Path::new(&source), Path::new(&directory))
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}
