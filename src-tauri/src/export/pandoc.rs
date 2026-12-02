use std::{collections::HashMap, io::Write, path::Path, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};
use noteboard_workspace::pandoc::{Process, Status, command, probe, run};
use tauri::{AppHandle, Manager, WebviewWindow};

struct PandocJob { owner: String, started: AtomicBool, process: Process }
#[derive(Default)]
pub struct PandocJobs(Mutex<HashMap<String, Arc<PandocJob>>>);
fn lookup(app: &AppHandle, id: &str, owner: &str) -> Result<Arc<PandocJob>, String> {
    app.state::<PandocJobs>().0.lock().unwrap().get(id).filter(|job| job.owner == owner).cloned().ok_or_else(|| "导出任务已结束".into())
}
#[tauri::command]
pub fn begin_pandoc(app: AppHandle, window: WebviewWindow, id: String) -> Result<(), String> {
    uuid::Uuid::parse_str(&id).map_err(|_| "无效的导出任务")?;
    let state = app.state::<PandocJobs>(); let mut jobs = state.0.lock().unwrap();
    if jobs.contains_key(&id) || jobs.len() >= 4 || jobs.values().any(|job| job.owner == window.label()) { return Err("请等待当前导出结束".into()); }
    jobs.insert(id, Arc::new(PandocJob { owner: window.label().into(), started: AtomicBool::new(false), process: Process::default() }));
    Ok(())
}
#[tauri::command]
pub fn cancel_pandoc(app: AppHandle, window: WebviewWindow, id: String) {
    if let Ok(job) = lookup(&app, &id, window.label()) {
        job.process.cancel();
        if !job.started.load(Ordering::Acquire) { app.state::<PandocJobs>().0.lock().unwrap().remove(&id); }
    }
}
pub fn release_owner(app: &AppHandle, owner: &str) {
    let state = app.state::<PandocJobs>(); let mut jobs = state.0.lock().unwrap();
    jobs.retain(|_, job| {
        if job.owner != owner { return true; }
        job.process.cancel(); job.started.load(Ordering::Acquire)
    });
}

fn check_api_version(version: &serde_json::Value) -> Result<(), String> {
    let parts = version.as_array().ok_or("无法读取 Pandoc 格式版本")?;
    let major = parts.first().and_then(|value| value.as_u64()).unwrap_or(0);
    let minor = parts.get(1).and_then(|value| value.as_u64()).unwrap_or(0);
    // The source uses the modern Table/Cell representation, introduced in 1.22.
    if major != 1 || minor < 22 { return Err("请使用 Pandoc 3.0 或更新版本导出文档。".into()); }
    Ok(())
}
#[tauri::command]
pub async fn pandoc_status(path: String) -> Result<Status, String> {
    tauri::async_runtime::spawn_blocking(move || probe(&path)).await.map_err(|error| error.to_string())
}
#[tauri::command]
pub async fn pandoc_export(app: AppHandle, window: WebviewWindow, id: String, path: String, format: String, source: String, directory: String, destination: String) -> Result<String, String> {
    if !["docx", "html5", "latex"].contains(&format.as_str()) { return Err("不支持的导出格式".into()); }
    let job = lookup(&app, &id, window.label())?; job.process.check()?;
    if job.started.swap(true, Ordering::AcqRel) { return Err("导出已开始".into()); }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let template = run(&job.process, command(&path).args(["--from=markdown", "--to=json"]), Vec::new(), Duration::from_secs(10))?;
        if !template.status.success() { return Err("无法读取 Pandoc 格式版本".into()); }
        let template: serde_json::Value = serde_json::from_slice(&template.stdout).map_err(|e| e.to_string())?;
        check_api_version(&template["pandoc-api-version"])?;
        let mut document: serde_json::Value = serde_json::from_str(&source).map_err(|e| e.to_string())?;
        document["pandoc-api-version"] = template["pandoc-api-version"].clone();
        let adapter = if ["docx", "latex"].contains(&format.as_str()) {
            document["meta"]["noteboard-target"] = serde_json::json!({"t":"MetaString", "c":format});
            let mut file = tempfile::Builder::new().prefix("noteboard-pandoc-").suffix(".lua").tempfile().map_err(|e| e.to_string())?;
            file.write_all(include_bytes!("pandoc-targets.lua")).map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            Some(file)
        } else { None };
        let input = serde_json::to_vec(&document).map_err(|e| e.to_string())?;
        job.process.check()?;
        let destination = Path::new(&destination);
        let output = super::output::create(destination)?;
        let mut cmd = command(&path);
        cmd.args(["--from=json", "--standalone", "--wrap=none", "--to"]);
        if let Some(adapter) = &adapter { cmd.arg(adapter.path()); } else { cmd.arg(&format); }
        cmd.arg("--output").arg(output.path());
        if !directory.is_empty() { cmd.arg("--resource-path").arg(&directory).current_dir(directory); }
        if format == "html5" {
            let title = destination.file_stem().unwrap_or_default().to_string_lossy();
            cmd.args(["--embed-resources", "--mathml", "--metadata"]).arg(format!("pagetitle:{title}"));
        }
        let result = run(&job.process, &mut cmd, input, Duration::from_secs(1800))?;
        let messages = String::from_utf8_lossy(&result.stderr).trim().to_string();
        if !result.status.success() { return Err(messages); }
        // Cancellation and the final atomic replacement share a lock. A failed
        // or cancelled converter never truncates an existing destination.
        job.process.publish(|| super::output::publish(output, destination))?;
        Ok(messages)
    }).await.map_err(|e| e.to_string());
    app.state::<PandocJobs>().0.lock().unwrap().remove(&id);
    result?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_the_modern_table_api_instead_of_relabeling_legacy_ast() {
        assert!(check_api_version(&serde_json::json!([1, 23, 1])).is_ok());
        assert!(check_api_version(&serde_json::json!([1, 22, 2, 1])).is_ok());
        assert!(check_api_version(&serde_json::json!([1, 21])).is_err());
        assert!(check_api_version(&serde_json::json!([2, 0])).is_err());
    }
}
