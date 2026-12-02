use noteboard_workspace::image_assets::{publish, store_bytes};
use std::path::Path;

#[tauri::command]
pub async fn store_image_asset(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    // Tauri 2 carries Uint8Array as a raw IPC body on desktop. Headers contain
    // only URI-encoded metadata, so Unicode/custom staging paths stay valid.
    let metadata = request.headers().get("x-noteboard-image").and_then(|value| value.to_str().ok()).ok_or("缺少图片目录参数")?;
    let parameters: std::collections::HashMap<_, _> = url::form_urlencoded::parse(metadata.as_bytes()).into_owned().collect();
    let directory = parameters.get("directory").filter(|value| !value.is_empty()).ok_or("图片目录无效")?.clone();
    let extension = parameters.get("extension").ok_or("图片扩展名无效")?.clone();
    let data = match request.body() { tauri::ipc::InvokeBody::Raw(bytes) => bytes.clone(), _ => return Err("图片需要二进制载荷".into()) };
    tauri::async_runtime::spawn_blocking(move || store_bytes(Path::new(&directory), &extension, &data))
        .await.map_err(|error| error.to_string())?
}

/** The source is a durable recovery asset, including a user-selected staging
 * directory from an earlier process. No plugin-fs scope or JS binary copy. */
#[tauri::command]
pub async fn publish_recovery_image(source: String, directory: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || publish(Path::new(&source), Path::new(&directory)))
        .await.map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn stores_data_images_once_and_refuses_an_existing_wrong_hash() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("fresh/.noteboard-assets");
        let filename = store_bytes(&target, "png", b"image bytes").unwrap();
        assert_eq!(store_bytes(&target, "png", b"image bytes").unwrap(), filename);
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 1);
        std::fs::write(target.join(&filename), b"different").unwrap();
        assert!(store_bytes(&target, "png", b"image bytes").is_err());
        assert_eq!(std::fs::read(target.join(filename)).unwrap(), b"different");
    }
    #[test]
    fn publishes_custom_recovery_directory_without_overwrite_or_source_deletion() {
        let directory = tempfile::tempdir().unwrap();
        let recovery = directory.path().join("custom/recovery/.noteboard-assets");
        std::fs::create_dir_all(&recovery).unwrap();
        let bytes = vec![42u8; 256 * 1024 + 9];
        let filename = format!("{:x}.png", Sha256::digest(&bytes));
        let source = recovery.join(&filename);
        std::fs::write(&source, &bytes).unwrap();
        let target = directory.path().join("new-document/img");
        assert_eq!(publish(&source, &target).unwrap(), filename);
        assert_eq!(publish(&source, &target).unwrap(), filename);
        assert_eq!(std::fs::read(target.join(&filename)).unwrap(), bytes);
        assert!(source.exists());
        std::fs::write(target.join(&filename), "different image").unwrap();
        assert!(publish(&source, &target).is_err());
        assert_eq!(std::fs::read_to_string(target.join(&filename)).unwrap(), "different image");
    }
    #[test]
    fn missing_or_modified_recovery_images_never_publish_a_target() {
        let directory = tempfile::tempdir().unwrap();
        let recovery = directory.path().join(".noteboard-assets");
        std::fs::create_dir(&recovery).unwrap();
        let source = recovery.join(format!("{}.png", "a".repeat(64)));
        let target = directory.path().join("img");
        assert!(publish(&source, &target).is_err());
        std::fs::write(&source, "wrong content").unwrap();
        assert!(publish(&source, &target).is_err());
        assert!(!target.join(source.file_name().unwrap()).exists());
    }
}
