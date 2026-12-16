// NoteBoard settings 命令 — IPC 接口

use crate::settings::model::{self, Settings};
use tauri::{AppHandle, Emitter};

// Both the full app and standalone editors use the revision assigned by the
// settings store. A specialty process has no global window registry.
fn publish(app: &AppHandle, settings: &Settings) {
    let _ = app.emit("nb://settings-changed", settings);
}

/// 读取设置
#[tauri::command]
pub fn load_settings() -> Result<Settings, String> {
    Ok(model::load())
}

/// The reset UI uses the same defaults as a fresh installation.
#[tauri::command]
pub fn default_typography() -> model::TypographySettings {
    model::TypographySettings::default()
}

#[tauri::command]
pub fn apply_recommended_fonts(
    app: AppHandle,
    expected: Option<model::TypographySettings>,
) -> Result<Settings, String> {
    let settings = model::apply_recommended_fonts(expected.as_ref())?;
    publish(&app, &settings);
    Ok(settings)
}

/// 保存设置（落盘 + 广播）
#[tauri::command]
pub fn save_settings(app: AppHandle, mut settings: Settings) -> Result<u64, String> {
    let revision = model::save(&mut settings)?;
    publish(&app, &settings);
    Ok(revision)
}

/// Apply only changed fields to the latest durable snapshot, then broadcast it.
#[tauri::command]
pub fn patch_settings(app: AppHandle, patch: serde_json::Value) -> Result<Settings, String> {
    let settings = model::patch(patch)?;
    publish(&app, &settings);
    Ok(settings)
}
