//! The web editor is a separate child process with a single authorized document.

mod image;
mod document;
mod window_host;

use std::{
    ffi::OsString,
    io::Read,
    num::NonZeroU32,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Context, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_fs::FsExt;
use tokio::sync::Mutex;

use self::window_host::Host;
use crate::{
    dto::{DocumentKind, DocumentPayload, Encoding, Eol, ExpectedDisk, WriteResult},
    export, fsio, path as nbpath, settings,
};

const LABEL: &str = "nb-native-specialty";
const MAX_PRINT_BYTES: u64 = 64 * 1024 * 1024;
const EXPORT_RESULT_NAME: &str = "result.json";

pub(super) struct Request {
    host: Host,
    input: Input,
    export_reply: Option<PathBuf>,
}

enum Input {
    File(String),
    Print(PrintSource),
    Image(image::Launch),
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PrintSource {
    title: String,
    path: Option<String>,
    kind: PrintKind,
    source: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum PrintKind {
    Markdown,
    Noteboard,
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
enum Payload {
    File { document: DocumentPayload },
    Print { snapshot: PrintSource },
    Image { image: image::ImageSource },
}

struct Session {
    host: Host,
    input: Input,
    baseline: Mutex<Option<DocumentPayload>>,
    export_reply: Option<PathBuf>,
}

pub(super) fn request_from_cli() -> Option<Result<Request, String>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next()?;
    if mode != "--native-specialty-file" && mode != "--native-specialty-print" {
        return None;
    }
    Some((|| {
        let parent = args
            .next()
            .and_then(|value| value.into_string().ok())
            .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|value| *value != 0)
            .ok_or("缺少有效的专用窗口宿主句柄")?;
        let file_mode = mode == "--native-specialty-file";
        let path = if file_mode {
            Some(args.next().ok_or("缺少专用编辑文档路径")?)
        } else {
            None
        };
        if path.as_deref() == Some(std::ffi::OsStr::new("--standby-image")) {
            if args.next().is_some() {
                return Err("专用窗口启动参数过多".into());
            }
            let host = Host::authenticate(parent)?;
            return Ok(Request {
                host,
                input: Input::Image(image::Launch::standby(host)?),
                export_reply: None,
            });
        }
        let export_reply = if file_mode {
            None
        } else {
            let path = args.next().map(PathBuf::from).ok_or("缺少导出结果路径")?;
            if !path.is_absolute()
                || path.file_name().and_then(|name| name.to_str()) != Some(EXPORT_RESULT_NAME)
            {
                return Err("无效的导出结果路径".into());
            }
            Some(path)
        };
        let document_image = match args.next() {
            Some(flag) if file_mode && flag == "--document-reply" => {
                let reply = args.next().map(PathBuf::from).ok_or("缺少专用文档结果路径")?;
                if args.next().is_some() || !reply.is_absolute()
                    || reply.file_name().and_then(|name| name.to_str()) != Some("document.json")
                {
                    return Err("无效的专用文档结果路径".into());
                }
                let host = Host::authenticate(parent)?;
                let name = document::authorize_launch(path.ok_or("缺少文档名称")?)?;
                return Ok(Request { host, input: Input::File(name), export_reply: Some(reply) });
            }
            Some(flag) if file_mode && flag == "--document-image" => Some((
                args.next()
                    .map(PathBuf::from)
                    .ok_or("缺少文档图片输出路径")?,
                args.next()
                    .and_then(|key| key.into_string().ok())
                    .ok_or("缺少文档图片编辑标识")?,
            )),
            Some(_) => return Err("无效的专用窗口启动参数".into()),
            None => None,
        };
        if args.next().is_some() {
            return Err("专用窗口启动参数过多".into());
        }
        let host = Host::authenticate(parent)?;
        let input = match path {
            Some(path) => authorize_input(path, document_image)?,
            None => Input::Print(read_print_source(std::io::stdin().lock())?),
        };
        Ok(Request {
            host,
            input,
            export_reply,
        })
    })())
}

fn authorize_input(
    path: OsString,
    document_image: Option<(PathBuf, String)>,
) -> Result<Input, String> {
    let kind = path
        .to_str()
        .map(|value| crate::dto::kind_from_path(value).0);
    if kind == Some(DocumentKind::Image) {
        return image::Launch::file(path, document_image).map(Input::Image);
    }
    if document_image.is_some() {
        return Err("文档图片路径无效".into());
    }
    authorize_document_path(path).map(Input::File)
}

fn authorize_document_path(path: OsString) -> Result<String, String> {
    let path = path.into_string().map_err(|_| "无法表示专用编辑文档路径")?;
    if !Path::new(&path).is_absolute()
        || !matches!(
            crate::dto::kind_from_path(&path).0,
            DocumentKind::Board
                | DocumentKind::Drawio
                | DocumentKind::Mindmap
                | DocumentKind::Bitable
        )
    {
        return Err("请使用专用编辑文档的绝对路径".into());
    }
    Ok(path)
}

fn read_print_source(reader: impl Read) -> Result<PrintSource, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_PRINT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    if bytes.len() as u64 > MAX_PRINT_BYTES {
        return Err("打印文档数据过大".into());
    }
    let snapshot: PrintSource = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    if snapshot
        .path
        .as_ref()
        .is_some_and(|path| !Path::new(path).is_absolute())
    {
        return Err("打印文档路径必须为绝对路径".into());
    }
    Ok(snapshot)
}

pub(super) fn run(mut context: Context<Wry>, request: Request) -> Result<(), String> {
    let Request {
        host,
        input,
        export_reply,
    } = request;
    let image_canvas = matches!(input, Input::Image(_));
    let print_preview = matches!(input, Input::Print(_));
    let standby = matches!(input, Input::Image(image::Launch::Standby(_)));
    // This process mounts just its assigned editor. PDF rendering may create an
    // additional invisible webview with its existing isolated job ID.
    context.config_mut().app.windows.clear();
    let dev_origin = cfg!(debug_assertions)
        .then(|| context.config().build.dev_url.as_ref())
        .flatten()
        .map(|url| url.origin());
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Session {
            host,
            input,
            baseline: Mutex::new(None),
            export_reply,
        })
        .manage(export::ExportJobs::default())
        .manage(export::pandoc::PandocJobs::default())
        .setup(move |app| {
            let builder =
                WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
                    .title("NoteBoard")
                    .decorations(false)
                    .resizable(false)
                    .shadow(false)
                    .skip_taskbar(true)
                    .disable_drag_drop_handler()
                    .parent_raw(host.window())
                    .on_navigation(move |url| {
                        matches!(
                            (url.scheme(), url.host_str()),
                            ("tauri", Some("localhost"))
                                | ("http" | "https", Some("tauri.localhost"))
                        ) || dev_origin
                            .as_ref()
                            .is_some_and(|origin| url.origin() == *origin)
                    })
                    .visible(false);
            let builder = if standby {
                builder.focused(false)
            } else {
                builder
            };
            let window = if image_canvas {
                builder.initialization_script("window.__NB_IMAGE_CANVAS__ = true;")
            } else if print_preview {
                builder.initialization_script("window.__NB_PRINT_PREVIEW__ = true;")
            } else {
                builder
            }
            .build()?;
            window.set_position(PhysicalPosition::new(0, 0))?;
            // The native parent can promote a small standby host while WebView2
            // initializes. Never overwrite its final size with the pre-build size.
            let (width, height) = host.client_size().map_err(std::io::Error::other)?;
            window.set_size(PhysicalSize::new(width, height))?;
            window.show()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            native_specialty_payload,
            document::native_specialty_save_as,
            native_specialty_cancel_close,
            native_specialty_update_close_ready,
            native_specialty_update_close_command,
            native_specialty_update_close_reply,
            native_specialty_board_presentation,
            native_specialty_board_switch_tab,
            native_specialty_print_preview,
            native_specialty_export_complete,
            image::native_specialty_image_painted,
            image::native_specialty_image_read,
            image::native_specialty_image_draft,
            image::native_specialty_store_image_draft,
            image::native_specialty_write_image,
            write_document,
            save_binary_file,
            save_pdf,
            pandoc_export,
            settings::commands::load_settings,
            settings::commands::patch_settings,
            crate::sysfont::commands::list_system_fonts,
            export::create_pdf,
            export::update_pdf,
            export::pdf_payload,
            export::pdf_layout_started,
            export::pdf_ready,
            export::read_pdf,
            export::release_pdf,
            export::pandoc::begin_pandoc,
            export::pandoc::cancel_pandoc,
            crate::perf::commands::record_web_spans,
            crate::perf::commands::is_perf_spans_enabled,
        ])
        .build(context)
        .map_err(|error| error.to_string())?;
    app.run_return(|app, event| {
        if matches!(event, RunEvent::WindowEvent { ref label, event: WindowEvent::Destroyed, .. } if label == LABEL) {
            export::release_owner(app, LABEL);
            app.exit(0);
        }
    });
    Ok(())
}

#[tauri::command]
async fn native_specialty_payload(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Payload, String> {
    require_editor(&window)?;
    match &session.input {
        Input::Print(snapshot) => Ok(Payload::Print {
            snapshot: snapshot.clone(),
        }),
        Input::Image(input) => {
            let assignment = input.resolve().await?;
            if matches!(input, image::Launch::Standby(_)) {
                // The parent posts cross-thread resize asynchronously. Reconcile
                // before handing out the image so the first fit uses the real pane.
                let (width, height) = session.host.client_size()?;
                let size = PhysicalSize::new(width, height);
                if window.inner_size().map_err(|e| e.to_string())? != size {
                    window.set_size(size).map_err(|e| e.to_string())?;
                }
            }
            Ok(Payload::Image { image: assignment.input.source() })
        }
        Input::File(path) => {
            let mut baseline = session.baseline.lock().await;
            if baseline.is_none() {
                *baseline = Some(if Path::new(path).is_absolute() {
                    fsio::commands::read_document(path.clone(), None, None).await?
                } else {
                    document::empty(path)
                });
            }
            Ok(Payload::File {
                document: baseline.as_ref().expect("loaded").clone(),
            })
        }
    }
}

#[tauri::command]
fn native_specialty_cancel_close(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<(), String> {
    require_editor(&window)?;
    session.host.cancel_close()
}

#[tauri::command]
fn native_specialty_update_close_ready(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<(), String> {
    require_editor(&window)?;
    session.host.update_close_ready()
}

#[tauri::command]
fn native_specialty_update_close_command(
    window: WebviewWindow,
    session: State<'_, Session>,
) -> Result<Option<window_host::UpdateCloseCommand>, String> {
    require_editor(&window)?;
    session.host.update_close_command()
}

#[tauri::command]
fn native_specialty_update_close_reply(
    window: WebviewWindow,
    session: State<'_, Session>,
    token: u32,
    approved: bool,
    image: bool,
) -> Result<(), String> {
    require_editor(&window)?;
    session.host.update_close_reply(
        token,
        approved,
        image && matches!(session.input, Input::Image(_)),
    )
}

fn board_host(window: &WebviewWindow, session: &Session) -> Result<Host, String> {
    require_editor(window)?;
    if matches!(&session.input, Input::File(path) if crate::dto::kind_from_path(path).0 == DocumentKind::Board) {
        Ok(session.host)
    } else {
        Err("只有画板可进入演示模式".into())
    }
}

#[tauri::command]
fn native_specialty_board_presentation(
    window: WebviewWindow,
    session: State<'_, Session>,
    request: Option<NonZeroU32>,
) -> Result<(), String> {
    let host = board_host(&window, &session)?;
    host.set_board_presentation(request)?;
    if let Some(request) = request {
        // The shell may end presentation when the active tab or window changes.
        tauri::async_runtime::spawn(async move {
            while host.board_presentation() == Some(request) {
                tokio::time::sleep(Duration::from_millis(75)).await;
            }
            let _ = window.emit("nb://native-specialty-board-presentation-ended", request.get());
        });
    }
    Ok(())
}

#[tauri::command]
fn native_specialty_board_switch_tab(
    window: WebviewWindow,
    session: State<'_, Session>,
    reverse: bool,
) -> Result<(), String> {
    let host = board_host(&window, &session)?;
    if host.board_presentation().is_some() {
        host.switch_board_tab(reverse)?;
    }
    Ok(())
}

#[tauri::command]
async fn write_document(
    window: WebviewWindow,
    session: State<'_, Session>,
    path: String,
    content: String,
    encoding: Encoding,
    eol: Eol,
    create_only: Option<bool>,
    expected_disk: Option<ExpectedDisk>,
) -> Result<WriteResult, String> {
    require_editor(&window)?;
    if let Input::File(original) = &session.input {
        if same_path(&path, original) {
            let mut state = session.baseline.lock().await;
            let baseline = state.as_mut().ok_or("原始文档仍在读取")?;
            if !Path::new(&baseline.key).is_absolute() || baseline.readonly || create_only == Some(true) {
                return Err("原始文档只读或需要重新打开".into());
            }
            let expected = ExpectedDisk {
                mtime: baseline.mtime,
                size: baseline.size,
                encoding: baseline.encoding,
                content: baseline.content.clone().ok_or("原始文档尚未加载")?,
            };
            let persisted = normalize_content(&content, eol);
            let result = fsio::commands::write_document(
                baseline.key.clone(),
                content,
                encoding,
                eol,
                None,
                Some(expected),
            )
            .await?;
            if result.ok {
                baseline.content = Some(persisted);
                baseline.size = result.size;
                baseline.mtime = result.mtime;
                baseline.encoding = encoding;
                baseline.eol = eol;
            }
            return Ok(result);
        }
    }
    allow_export(&window, &session, &path)?;
    fsio::commands::write_document(path, content, encoding, eol, create_only, expected_disk).await
}

#[tauri::command]
async fn save_binary_file(
    window: WebviewWindow,
    session: State<'_, Session>,
    path: String,
    data: Vec<u8>,
) -> Result<WriteResult, String> {
    allow_export(&window, &session, &path)?;
    fsio::commands::save_binary_file(path, data).await
}

#[tauri::command]
fn save_pdf(
    app: AppHandle,
    window: WebviewWindow,
    session: State<'_, Session>,
    id: String,
    revision: Option<u64>,
    path: String,
) -> Result<(), String> {
    allow_export(&window, &session, &path)?;
    export::save_pdf(app, window, id, revision, path)
}

#[tauri::command]
async fn native_specialty_print_preview(
    app: AppHandle,
    window: WebviewWindow,
    session: State<'_, Session>,
    id: String,
    revision: u64,
) -> Result<(), String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_16, COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM,
    };
    use windows61::core::Interface;

    require_editor(&window)?;
    if !matches!(session.input, Input::Print(_)) {
        return Err("打印预览未打开".into());
    }
    export::read_pdf(
        app.clone(),
        window,
        id.clone(),
        Some(revision),
        None,
        Some(1),
    )?;
    let preview = app
        .get_webview_window(&format!("nb-export-{id}"))
        .ok_or("打印预览已关闭")?;
    let (send, receive) = tokio::sync::oneshot::channel();
    preview
        .with_webview(move |webview| {
            let result = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|core| core.cast::<ICoreWebView2_16>())
                    .and_then(|core| core.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_SYSTEM))
            };
            let _ = send.send(result.map_err(|error| error.to_string()));
        })
        .map_err(|error| error.to_string())?;
    receive.await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn pandoc_export(
    app: AppHandle,
    window: WebviewWindow,
    session: State<'_, Session>,
    id: String,
    format: String,
    source: String,
    directory: String,
    destination: String,
) -> Result<String, String> {
    allow_export(&window, &session, &destination)?;
    let path = settings::commands::load_settings()?.export.pandoc_path;
    export::pandoc::pandoc_export(
        app,
        window,
        id,
        path,
        format,
        source,
        directory,
        destination,
    )
    .await
}

#[tauri::command]
async fn native_specialty_export_complete(
    window: WebviewWindow,
    session: State<'_, Session>,
    path: String,
    warnings: Option<String>,
) -> Result<(), String> {
    if !matches!(session.input, Input::Print(_)) {
        return Err("导出预览未打开".into());
    }
    let reply = session.export_reply.clone().ok_or("导出预览未打开")?;
    allow_export(&window, &session, &path)?;
    tauri::async_runtime::spawn_blocking(move || {
        if !Path::new(&path).is_file() {
            return Err("无法打开导出的文件".into());
        }
        #[derive(Serialize)]
        struct ResultMessage {
            path: String,
            warnings: Option<String>,
        }
        let bytes = serde_json::to_vec(&ResultMessage { path, warnings })
            .map_err(|error| error.to_string())?;
        fsio::write::atomic_write(&reply, &bytes).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

fn require_editor(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == LABEL {
        Ok(())
    } else {
        Err("无效的专用窗口".into())
    }
}

fn allow_export(
    window: &WebviewWindow,
    session: &Session,
    destination: &str,
) -> Result<(), String> {
    require_editor(window)?;
    let original = match &session.input {
        Input::File(path) => {
            let state = session.baseline.try_lock().map_err(|_| "正在保存文档，请稍后导出")?;
            if state.as_ref().is_some_and(|doc| same_path(&doc.key, destination)) {
                return Err("请选择其他位置，导出文件不能覆盖当前文档。".into());
            }
            Some(path.as_str())
        }
        Input::Print(snapshot) => snapshot.path.as_deref(),
        Input::Image(image::Launch::Standby(ready)) if ready.borrow().is_none() => {
            return Err("图片编辑尚未打开".into());
        }
        Input::Image(_) => None,
    };
    if original.is_some_and(|path| same_path(path, destination)) {
        return Err("请选择其他位置，导出文件不能覆盖当前文档。".into());
    }
    let path = Path::new(destination);
    if !path.is_absolute() || !window.fs_scope().is_allowed(path) {
        return Err("请通过保存对话框选择导出位置".into());
    }
    Ok(())
}

fn same_path(left: &str, right: &str) -> bool {
    nbpath::normalize_key(left).eq_ignore_ascii_case(&nbpath::normalize_key(right))
}

fn normalize_content(source: &str, eol: Eol) -> String {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    if eol == Eol::Crlf {
        normalized.replace('\n', "\r\n")
    } else {
        normalized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_launch_admits_only_absolute_specialty_paths() {
        for name in ["a.excalidraw", "a.drawio", "a.mindmap", "a.bitable"] {
            let path = format!(r"C:\笔记\{name}");
            assert_eq!(authorize_document_path(path.clone().into()).unwrap(), path);
        }
        assert!(authorize_document_path("a.drawio".into()).is_err());
        assert!(authorize_document_path(r"C:\笔记\a.md".into()).is_err());
    }

    #[test]
    fn print_reads_the_supplied_snapshot_and_rejects_other_payloads() {
        let data = br##"{"title":"Current","path":"C:\\notes\\a.md","kind":"markdown","source":"# Unsaved"}"##;
        let value = read_print_source(data.as_slice()).unwrap();
        assert_eq!(value.source, "# Unsaved");
        assert_eq!(value.path.as_deref(), Some(r"C:\notes\a.md"));
        assert!(read_print_source(
            br#"{"title":"bad","path":null,"kind":"pdf","source":""}"#.as_slice()
        )
        .is_err());
        assert!(read_print_source(
            br#"{"title":"bad","path":"relative.md","kind":"markdown","source":""}"#.as_slice()
        )
        .is_err());
    }

    #[test]
    fn normalizes_the_persisted_save_baseline_for_future_disk_checks() {
        assert_eq!(
            normalize_content("a\r\nb\nc\r", Eol::Crlf),
            "a\r\nb\r\nc\r\n"
        );
        assert_eq!(normalize_content("a\r\nb\nc\r", Eol::Lf), "a\nb\nc\n");
    }
}
