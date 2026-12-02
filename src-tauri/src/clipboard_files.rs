#[cfg(windows)]
use noteboard_workspace::file_clipboard as platform;

#[cfg(windows)]
use platform::FileClipboard;

#[cfg(not(windows))]
#[derive(serde::Serialize)]
pub struct FileClipboard;

#[tauri::command]
pub async fn write_file_clipboard(
    window: tauri::WebviewWindow,
    paths: Vec<String>,
    cut: bool,
) -> Result<u32, String> {
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
        tauri::async_runtime::spawn_blocking(move || platform::write(owner, &paths, cut))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, paths, cut);
        Err("当前系统不支持 Windows 文件剪贴板".into())
    }
}

#[tauri::command]
pub async fn read_file_clipboard(
    window: tauri::WebviewWindow,
) -> Result<Option<FileClipboard>, String> {
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
        tauri::async_runtime::spawn_blocking(move || platform::read(owner))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        Ok(None)
    }
}

#[tauri::command]
pub async fn consume_cut_file_clipboard(
    window: tauri::WebviewWindow,
    sequence: u32,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
        tauri::async_runtime::spawn_blocking(move || platform::consume_cut(owner, sequence))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, sequence);
        Ok(())
    }
}
