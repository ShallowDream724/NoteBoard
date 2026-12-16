//! Image sessions are authorized by the native preview's source path. Asset
//! bytes and edits stay within this child, and only recipes survive suspension.
use super::{allow_export, require_editor, same_path, Host, Input, Session};
use crate::{dto::WriteResult, fsio::image_edit};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{
    ipc::{Request, Response},
    State, WebviewWindow,
};
use tokio::sync::watch;

const MAX_ASSIGNMENT_BYTES: u64 = 512 * 1024;
const MAX_SOURCE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_DRAFT_BYTES: u64 = 32 * 1024 * 1024;
const DRAFT_HEADER: &str = "noteboard-image-draft 1";

type FirstRead = tauri::async_runtime::JoinHandle<Result<Vec<u8>, String>>;

pub(super) enum Launch {
    File(Arc<Assignment>),
    Standby(watch::Receiver<Option<Arc<Assignment>>>),
}

pub(super) struct Assignment {
    pub(super) input: ImageInput,
    first_read: tokio::sync::Mutex<Option<FirstRead>>,
}

impl Assignment {
    fn new(input: ImageInput) -> Arc<Self> {
        // Start disk IO and hashing as soon as the host has assigned a file.
        Arc::new(Self {
            first_read: tokio::sync::Mutex::new(Some(input.prefetch())),
            input,
        })
    }
}

impl Launch {
    pub(super) fn file(
        path: OsString,
        document: Option<(PathBuf, String)>,
    ) -> Result<Self, String> {
        ImageInput::authorize(path, document)
            .map(Assignment::new)
            .map(Self::File)
    }

    pub(super) fn standby(host: Host) -> Result<Self, String> {
        let (send, receive) = watch::channel(None);
        // This one-shot reader owns the pipe independently of WebView setup and
        // IPC. An abandoned child may not yet have an event loop or a HWND.
        std::thread::Builder::new()
            .name("image-assignment".into())
            .spawn(move || {
                let request = read_assignment(io::stdin().lock());
                let result = request.and_then(|request| {
                    let Some(request) = request else {
                        std::process::exit(0);
                    };
                    host.client_size()?;
                    request.authorize()
                });
                match result {
                    Ok(input) => {
                        let _ = send.send(Some(Assignment::new(input)));
                    }
                    Err(error) => {
                        eprintln!("NoteBoard specialty window: {error}");
                        std::process::exit(2);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self::Standby(receive))
    }

    pub(super) async fn resolve(&self) -> Result<Arc<Assignment>, String> {
        match self {
            Self::File(assignment) => Ok(assignment.clone()),
            Self::Standby(receive) => {
                let mut receive = receive.clone();
                let ready = receive
                    .wait_for(Option::is_some)
                    .await
                    .map_err(|_| "图片编辑已取消")?;
                Ok(ready.as_ref().expect("assigned").clone())
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImageRequest {
    path: String,
    // A standalone assignment must explicitly carry null.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    document_image: Option<(PathBuf, String)>,
}

impl ImageRequest {
    fn authorize(self) -> Result<ImageInput, String> {
        if crate::dto::kind_from_path(&self.path).0 != crate::dto::DocumentKind::Image {
            return Err("文档图片路径无效".into());
        }
        ImageInput::authorize(self.path.into(), self.document_image)
    }
}

fn read_assignment(reader: impl Read) -> Result<Option<ImageRequest>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_ASSIGNMENT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.len() as u64 > MAX_ASSIGNMENT_BYTES {
        return Err("图片编辑请求过大".into());
    }
    // Serde structs also admit positional arrays. The pipe accepts objects only.
    if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return Err("图片编辑请求无效".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| error.to_string())
}

#[derive(Clone)]
pub(super) struct ImageInput {
    path: Arc<PathBuf>,
    original: Arc<Mutex<Option<String>>>,
    document: Option<Arc<DocumentOutput>>,
}

struct DocumentOutput {
    directory: PathBuf,
    key: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ImageSource {
    path: String,
    name: String,
    mime_type: &'static str,
    document_output: Option<String>,
}

impl ImageInput {
    fn authorize(path: OsString, document: Option<(PathBuf, String)>) -> Result<Self, String> {
        let mut input = Self::new(path)?;
        if let Some((directory, key)) = document {
            input.authorize_document_output(directory, key)?;
        }
        Ok(input)
    }

    fn new(path: OsString) -> Result<Self, String> {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err("请使用图片文件的绝对路径".into());
        }
        let path = dunce::canonicalize(&path).map_err(|error| error.to_string())?;
        if path.to_str().is_none() || !path.is_file() || mime_type(&path).is_none() {
            return Err("请选择可供图片画板打开的本地图片".into());
        }
        Ok(Self {
            path: Arc::new(path),
            original: Arc::new(Mutex::new(None)),
            document: None,
        })
    }

    fn authorize_document_output(&mut self, directory: PathBuf, key: String) -> Result<(), String> {
        if !directory.is_absolute()
            || key.len() != 64
            || !key.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("无效的文档图片编辑会话".into());
        }
        let directory = dunce::canonicalize(directory).map_err(|error| error.to_string())?;
        if !directory.is_dir() {
            return Err("无法打开文档图片输出目录".into());
        }
        self.document = Some(Arc::new(DocumentOutput { directory, key }));
        Ok(())
    }

    pub(super) fn source(&self) -> ImageSource {
        ImageSource {
            path: self.path.to_string_lossy().into_owned(),
            name: self
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            mime_type: mime_type(&self.path).expect("authorized image extension"),
            document_output: self
                .document
                .as_ref()
                .map(|document| document.directory.to_string_lossy().into_owned()),
        }
    }

    fn prefetch(&self) -> FirstRead {
        let input = self.clone();
        tauri::async_runtime::spawn_blocking(move || input.read())
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        let data = read_bounded(&self.path, MAX_SOURCE_BYTES)
            .map_err(|error| format!("无法读取原图：{error}"))?;
        let mut original = self.original.lock().map_err(|_| "无法记录原图版本")?;
        *original = Some(hash(&data));
        Ok(data)
    }

    fn version(&self) -> Result<String, String> {
        self.original
            .lock()
            .map_err(|_| "无法读取原图版本")?
            .clone()
            .ok_or_else(|| "原图尚未载入".into())
    }

    fn draft_path(&self) -> Result<PathBuf, String> {
        let directory = noteboard_workspace::state_directory()
            .map_err(|error| error.to_string())?
            .join("image-canvas-drafts");
        let key = if let Some(document) = &self.document {
            document.key.clone()
        } else {
            hash(self.path.to_string_lossy().to_lowercase().as_bytes())
        };
        Ok(directory.join(format!("{key}.recipe")))
    }

    fn read_draft(&self) -> Result<Option<String>, String> {
        self.read_draft_at(&self.draft_path()?)
    }

    fn read_draft_at(&self, path: &Path) -> Result<Option<String>, String> {
        let version = self.version()?;
        let encoded = match read_bounded(path, MAX_DRAFT_BYTES + 128) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("无法读取图片暂存：{error}")),
        };
        let draft = String::from_utf8(encoded).map_err(|_| "图片暂存格式无效")?;
        let prefix = format!("{DRAFT_HEADER}\n{version}\n");
        Ok(draft.strip_prefix(&prefix).map(str::to_owned))
    }

    fn store_draft(&self, data: Option<&str>) -> Result<(), String> {
        self.store_draft_at(&self.draft_path()?, data)
    }

    fn store_draft_at(&self, path: &Path, data: Option<&str>) -> Result<(), String> {
        let Some(data) = data else {
            if self.read_draft_at(path)?.is_none() {
                return Ok(());
            }
            return match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(format!("无法删除图片暂存：{error}")),
            };
        };
        if data.len() as u64 > MAX_DRAFT_BYTES {
            return Err("图片编辑进度过大，无法暂存。".into());
        }
        let saved = format!("{DRAFT_HEADER}\n{}\n{data}", self.version()?);
        fs::create_dir_all(path.parent().unwrap()).map_err(|error| error.to_string())?;
        noteboard_workspace::write_state(path, saved.as_bytes())
            .map_err(|error| format!("无法暂存图片编辑：{error}"))
    }

    fn write(&self, destination: &Path, data: &[u8]) -> Result<WriteResult, String> {
        let canonical = dunce::canonicalize(destination).unwrap_or_else(|_| destination.to_owned());
        if same_path(&canonical.to_string_lossy(), &self.path.to_string_lossy()) {
            let version = self.version()?;
            let _writer = noteboard_workspace::WriterGuard::acquire(&canonical)
                .map_err(|error| error.to_string())?;
            let current = hash_file(&canonical, MAX_SOURCE_BYTES)
                .map_err(|error| format!("无法核验原图：{error}"))?;
            if current != version {
                return Err("原图已在磁盘上修改，请另存为新文件。".into());
            }
            return image_edit::write_export(&canonical, data);
        }
        image_edit::write_export(destination, data)
    }

    fn is_document_output(&self, destination: &Path) -> bool {
        self.document.as_ref().is_some_and(|document| {
            destination.file_stem().is_some_and(|name| name == "edited")
                && destination.parent().is_some_and(|parent| {
                    same_path(
                        &parent.to_string_lossy(),
                        &document.directory.to_string_lossy(),
                    )
                })
        })
    }

    fn commit_document_image(
        &self,
        destination: &Path,
        data: &[u8],
    ) -> Result<WriteResult, String> {
        let document = self.document.as_ref().ok_or("文档图片编辑未打开")?;
        image_edit::validate_export(destination, data)?;
        if data.len() > noteboard_workspace::image_assets::MAX_EMBEDDED_IMAGE_BYTES {
            return Err("图片超出正文预览大小限制。请选择较小的输出尺寸，或另存为文件。".into());
        }
        let extension = destination
            .extension()
            .and_then(|value| value.to_str())
            .ok_or("图片格式无效")?;
        let root = noteboard_workspace::state_directory().map_err(|error| error.to_string())?;
        let asset = noteboard_workspace::image_assets::stage_bytes(&root, extension, data)?;
        let reply = serde_json::to_vec(&asset).map_err(|error| error.to_string())?;
        noteboard_workspace::write_state(&document.directory.join("image.json"), &reply)
            .map_err(|error| error.to_string())?;
        Ok(WriteResult {
            ok: true,
            mtime: 0,
            size: data.len() as u64,
            error: None,
        })
    }
}

fn mime_type(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "png" | "apng" => "image/png",
            "jpeg" | "jpg" | "jpe" | "jfif" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" | "dib" => "image/bmp",
            "ico" | "cur" => "image/x-icon",
            "avif" => "image/avif",
            "tif" | "tiff" => "image/tiff",
            "svg" => "image/svg+xml",
            _ => return None,
        },
    )
}

fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > limit {
        return Err(io::Error::other("文件超出大小限制"));
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other("文件超出大小限制"));
    }
    Ok(data)
}

fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn hash_file(path: &Path, limit: u64) -> io::Result<String> {
    let mut digest = Sha256::new();
    if io::copy(&mut File::open(path)?.take(limit + 1), &mut digest)? > limit {
        return Err(io::Error::other("文件超出大小限制"));
    }
    Ok(format!("{:x}", digest.finalize()))
}

async fn image_assignment(
    window: &WebviewWindow,
    session: &Session,
) -> Result<Arc<Assignment>, String> {
    require_editor(window)?;
    match &session.input {
        Input::Image(launch) => launch.resolve().await,
        _ => Err("图片编辑未打开".into()),
    }
}

#[tauri::command]
pub(super) async fn native_specialty_image_painted(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<(), String> {
    image_assignment(&window, &session).await?;
    session.host.image_painted()
}

#[tauri::command]
pub(super) async fn native_specialty_image_read(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Response, String> {
    let image = image_assignment(&window, &session).await?;
    // Consume the prefetched buffer once. A reload must see the current file.
    let read = image
        .first_read
        .lock()
        .await
        .take()
        .unwrap_or_else(|| image.input.prefetch());
    read.await
        .map_err(|error| error.to_string())?
        .map(Response::new)
}

#[tauri::command]
pub(super) async fn native_specialty_image_draft(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Option<String>, String> {
    let input = image_assignment(&window, &session).await?.input.clone();
    tauri::async_runtime::spawn_blocking(move || input.read_draft())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(super) async fn native_specialty_store_image_draft(
    window: WebviewWindow,
    session: State<'_, Session>,
    draft: Option<String>,
    commit_document: Option<bool>,
) -> Result<(), String> {
    let input = image_assignment(&window, &session).await?.input.clone();
    tauri::async_runtime::spawn_blocking(move || {
        input.store_draft(draft.as_deref())?;
        if let Some(document) = input
            .document
            .as_ref()
            .filter(|_| commit_document == Some(false))
        {
            match fs::remove_file(document.directory.join("image.json")) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command(rename = "write_image_edit")]
pub(super) async fn native_specialty_write_image(
    window: WebviewWindow,
    session: State<'_, Session>,
    request: Request<'_>,
) -> Result<WriteResult, String> {
    let input = image_assignment(&window, &session).await?.input.clone();
    let (destination, data) = image_edit::export_request(&request)?;
    let document = input.is_document_output(Path::new(&destination));
    if !document {
        allow_export(&window, &session, &destination)?;
    }
    tauri::async_runtime::spawn_blocking(move || {
        if document {
            input.commit_document_image(Path::new(&destination), &data)
        } else {
            input.write(Path::new(&destination), &data)
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standby_accepts_only_one_bounded_image_object_or_empty_cancellation() {
        assert!(read_assignment(&[][..]).unwrap().is_none());
        let mut payload = br#"{"path":"C:\\notes\\image.png","document_image":null}"#.to_vec();
        payload.resize(MAX_ASSIGNMENT_BYTES as usize, b' ');
        assert!(read_assignment(payload.as_slice()).unwrap().is_some());
        payload.push(b' ');
        assert!(read_assignment(payload.as_slice()).is_err());
        for invalid in [
            " ",
            r#"["C:\\notes\\image.png",null]"#,
            r#"{"path":"a.png"}"#,
            r#"{"path":"a.png","document_image":null,"other":true}"#,
            r#"{"path":"a.png","document_image":["directory"]}"#,
            r#"{"path":"a.png","document_image":null}{}"#,
        ] {
            assert!(read_assignment(invalid.as_bytes()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn standby_preserves_image_and_document_output_authorization() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("原图.png");
        let board = scratch.path().join("drawing.excalidraw");
        fs::write(&source, b"picture").unwrap();
        fs::write(&board, b"board").unwrap();
        let assign = |path: &Path, document: serde_json::Value| {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "path": path, "document_image": document
            }))
            .unwrap();
            read_assignment(bytes.as_slice())
                .unwrap()
                .unwrap()
                .authorize()
        };
        let standalone = assign(&source, serde_json::Value::Null).unwrap();
        assert!(standalone.source().document_output.is_none());
        assert!(standalone.version().is_err());
        let key = "a".repeat(64);
        let document = assign(&source, serde_json::json!([scratch.path(), key])).unwrap();
        assert_eq!(document.document.as_ref().unwrap().key, key);
        assert!(document.is_document_output(&scratch.path().join("edited.png")));
        assert!(assign(Path::new("a.png"), serde_json::Value::Null).is_err());
        assert!(assign(&board, serde_json::Value::Null).is_err());
        assert!(assign(&source, serde_json::json!([scratch.path(), "bad"])).is_err());
        assert!(assign(&source, serde_json::json!(["relative", key])).is_err());
        assert!(assign(&source, serde_json::json!([source, key])).is_err());
    }

    #[test]
    fn edited_output_keeps_the_source_and_refuses_a_stale_explicit_overwrite() {
        let scratch = tempfile::tempdir().unwrap();
        let original = scratch.path().join("original.png");
        let exported = scratch.path().join("edited.png");
        fs::write(&original, b"\x89PNG\r\n\x1a\noriginal").unwrap();
        let image = ImageInput::new(original.clone().into_os_string()).unwrap();
        assert_eq!(image.source().mime_type, "image/png");
        assert_eq!(image.read().unwrap(), b"\x89PNG\r\n\x1a\noriginal");
        let output = b"\x89PNG\r\n\x1a\nexported";
        image.write(&exported, output).unwrap();
        assert_eq!(fs::read(exported).unwrap(), output);
        assert_eq!(fs::read(&original).unwrap(), b"\x89PNG\r\n\x1a\noriginal");
        fs::write(&original, b"\x89PNG\r\n\x1a\nexternal").unwrap();
        assert!(image.write(&original, output).is_err());
        assert_eq!(fs::read(&original).unwrap(), b"\x89PNG\r\n\x1a\nexternal");
    }

    #[test]
    fn reopens_a_suspended_draft_only_for_its_exact_original() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("source.png");
        let draft = scratch.path().join("file.recipe");
        fs::write(&source, b"picture").unwrap();
        let first = ImageInput::new(source.clone().into_os_string()).unwrap();
        first.read().unwrap();
        first
            .store_draft_at(&draft, Some(r#"{ "version": 1 }"#))
            .unwrap();
        let reopened = ImageInput::new(source.clone().into_os_string()).unwrap();
        reopened.read().unwrap();
        assert_eq!(
            reopened.read_draft_at(&draft).unwrap().as_deref(),
            Some(r#"{ "version": 1 }"#)
        );
        fs::write(&source, b"changed").unwrap();
        reopened.read().unwrap();
        assert!(reopened.read_draft_at(&draft).unwrap().is_none());
        reopened.store_draft_at(&draft, None).unwrap();
        assert!(draft.exists());
        first.store_draft_at(&draft, None).unwrap();
        assert!(!draft.exists());
    }
}
