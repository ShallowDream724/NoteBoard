use tauri::{AppHandle, Emitter, Manager};
use crate::dto::UpdateCheckResult;
pub(crate) use noteboard_update::{build_direct_http_client, build_update_http_client, prepared_version};

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    noteboard_update::check_for_updates(env!("CARGO_PKG_VERSION")).await
}

#[tauri::command]
pub async fn prepare_update(app: AppHandle, version: String) -> Result<(), String> {
    let dir = app.path().app_local_data_dir().map_err(|error| error.to_string())?;
    let target = noteboard_update::DownloadTarget::new(dir, move |progress| {
        let _ = app.emit("noteboard-update-download-progress", progress);
    });
    noteboard_update::prepare(target, &version).await
}

/// 在系统默认浏览器中打开外部链接
#[tauri::command]
pub async fn open_external_url(url: String) -> Result<bool, String> {
    let normalized = crate::shell_open::normalize_external_url(&url)?;
    tauri::async_runtime::spawn_blocking(move || crate::shell_open::open(&normalized))
        .await.map_err(|error| error.to_string())??;
    Ok(true)
}
