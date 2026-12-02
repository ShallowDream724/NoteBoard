//! Tauri command adapter for the shared native/Markdown save coordinator.
use noteboard_workspace::native_bundle::{
    NativeBundleRequest, NativeBundleResult, NativeHeaderResult, NativeSaveError,
    RecoveryDiagnostic, coordinator,
};

#[tauri::command]
pub async fn save_native_bundle(request: NativeBundleRequest) -> NativeBundleResult {
    tauri::async_runtime::spawn_blocking(move || coordinator().save(request))
        .await
        .unwrap_or_else(|error| {
            NativeBundleResult::failed(NativeSaveError::new("io", error.to_string()))
        })
}

#[tauri::command]
pub async fn recover_native_commits() -> Result<Vec<RecoveryDiagnostic>, String> {
    tauri::async_runtime::spawn_blocking(|| coordinator().recover())
        .await
        .map_err(|error| error.to_string())?
}

pub fn ensure_recovered_before_read() -> Result<(), String> {
    coordinator().ensure_recovered_before_read()
}

#[tauri::command]
pub async fn read_native_headers(paths: Vec<String>) -> Result<Vec<NativeHeaderResult>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        noteboard_workspace::native_bundle::read_native_headers(paths)
    })
    .await
    .map_err(|error| error.to_string())?
}
