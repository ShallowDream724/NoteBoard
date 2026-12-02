use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFiles {
    paths: Vec<String>,
    limited: bool,
}

#[tauri::command]
pub async fn list_workspace_files(
    root: String,
    show_hidden: bool,
) -> Result<WorkspaceFiles, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let result =
            noteboard_workspace::navigation::workspace_files(Path::new(&root), show_hidden, || {
                true
            })
            .map_err(|error| error.to_string())?;
        Ok(WorkspaceFiles {
            paths: result
                .paths
                .into_iter()
                .filter_map(|path| path.into_os_string().into_string().ok())
                .collect(),
            limited: result.limited,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}
