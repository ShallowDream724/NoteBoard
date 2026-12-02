//! A short-lived reservation probe. It never installs a hook or keeps a key.
use serde::Serialize;
#[cfg(windows)]
pub(crate) use noteboard_settings::shortcuts::binding_for_native_key;
#[cfg(windows)]
use noteboard_settings::shortcuts::native_key;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutProbe { binding: String, status: &'static str, error_code: Option<i32> }

#[tauri::command]
pub async fn probe_shortcuts(bindings: Vec<String>) -> Result<Vec<ShortcutProbe>, String> {
    if bindings.len() > 256 || bindings.iter().any(|binding| binding.len() > 64) { return Err("快捷键检测请求过大".into()); }
    // A dedicated thread also releases all reservations if Windows rejects an
    // explicit UnregisterHotKey. Never leave registrations on a pooled worker.
    tauri::async_runtime::spawn_blocking(move || std::thread::spawn(move || bindings.into_iter().enumerate().map(|(index, binding)| {
        let mut result = ShortcutProbe { binding, status: "unknown", error_code: None };
        #[cfg(windows)]
        if let Some((modifiers, key)) = native_key(&result.binding) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS};
            let id = 0x4100 + index as i32;
            unsafe {
                match RegisterHotKey(None, id, HOT_KEY_MODIFIERS(modifiers | 0x4000), key) {
                    Ok(()) => {
                        // Always release before returning any result to the UI.
                        match UnregisterHotKey(None, id) {
                            Ok(()) => result.status = "unclaimed",
                            Err(error) => result.error_code = Some(error.code().0 & 0xffff),
                        }
                    }
                    Err(error) => {
                        let code = error.code().0 & 0xffff;
                        result.status = if code == 1409 { "occupied" } else { "unknown" };
                        result.error_code = Some(code);
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = index;
        result
    }).collect()).join().map_err(|_| "快捷键检测线程异常".to_owned())).await.map_err(|error| error.to_string())?
}
