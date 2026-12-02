use base64::{Engine, engine::general_purpose::STANDARD};
use cpui::{Bitmap, Ui};
use flate2::{Compression, read::GzDecoder, write::DeflateEncoder};
use noteboard_render::{RenderedImage, Renderer, Theme, rasterize_svg_at_scale};
use percent_encoding::percent_decode_str;
use reqwest::{Url, blocking::Client, redirect::Policy};
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::Duration;

const IMAGE_BYTES: usize = noteboard_workspace::image_assets::MAX_EMBEDDED_IMAGE_BYTES;
const SVG_BYTES: usize = 2 * 1024 * 1024;
const CACHE_BYTES: usize = 96 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
const PENDING_BYTES: usize = 48 * 1024 * 1024;
const MAX_EDGE: u32 = 1920;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    File(PathBuf),
    Remote(Arc<str>),
    Data(Arc<str>),
    Diagram(Arc<str>, Flavor, bool, u8, u16),
    PlantUml(Arc<str>, u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Flavor {
    Math,
    Mermaid,
}

impl Key {
    fn storage_bytes(&self) -> usize {
        match self {
            Self::Diagram(source, _, _, _, _)
            | Self::PlantUml(source, _)
            | Self::Data(source)
            | Self::Remote(source) => source.len(),
            Self::File(path) => path.as_os_str().len(),
        }
    }

    pub fn photo(src: &str, path: Option<&Path>) -> Result<Self, &'static str> {
        if src.is_empty() {
            return Err("图片地址为空");
        }
        if src.starts_with("data:") {
            if src.len() > IMAGE_BYTES * 2 {
                return Err("图片数据过大");
            }
            return Ok(Self::Data(src.into()));
        }
        if let Ok(url) = Url::parse(src) {
            match url.scheme() {
                "http" | "https" => return Ok(Self::Remote(src.into())),
                "file" => {
                    return url
                        .to_file_path()
                        .map(Self::File)
                        .map_err(|_| "无效的文件地址");
                }
                _ if url.scheme().len() > 1 => return Err("不支持此图片地址协议"),
                _ => {}
            }
        }
        let decoded = percent_decode_str(src).decode_utf8_lossy();
        let local = Path::new(decoded.as_ref());
        if local.is_absolute() {
            return Ok(Self::File(local.to_owned()));
        }
        path.and_then(Path::parent)
            .map(|base| Self::File(base.join(local)))
            .ok_or("保存文档后可以解析相对图片路径")
    }
}

#[derive(Clone)]
pub(super) enum Preview {
    Pending,
    Ready(Arc<Rendition>),
    Error(Arc<str>),
    Disabled,
}

pub(super) struct Rendition {
    pub bitmap: Bitmap,
    pub logical_size: (f32, f32),
}

impl Rendition {
    pub(super) fn natural(bitmap: Bitmap) -> Self {
        let (w, h) = bitmap.size();
        Self {
            bitmap,
            logical_size: (w as f32, h as f32),
        }
    }

    fn rendered(rendered: RenderedImage) -> Result<Self, String> {
        let logical_size = (rendered.logical_width, rendered.logical_height);
        let bitmap = Bitmap::from_rgba(rendered.width, rendered.height, rendered.rgba)
            .ok_or_else(|| "渲染尺寸无效".to_owned())?;
        Ok(Self {
            bitmap,
            logical_size,
        })
    }
}

struct Entry {
    preview: Preview,
    used: u64,
    bytes: usize,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Entry>,
    clock: u64,
    bytes: usize,
}

impl Cache {
    fn insert(&mut self, key: Key, preview: Preview) {
        let bytes = match &preview {
            Preview::Ready(bitmap) => {
                let (w, h) = bitmap.bitmap.size();
                w as usize * h as usize * 4
            }
            _ => 0,
        } + key.storage_bytes();
        self.remove(&key);
        self.clock += 1;
        self.bytes += bytes;
        self.entries.insert(
            key,
            Entry {
                preview,
                bytes,
                used: self.clock,
            },
        );
        while self.bytes > CACHE_BYTES || self.entries.len() > CACHE_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, entry)| {
                    !matches!(entry.preview, Preview::Pending) && entry.used != self.clock
                })
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { break };
            self.remove(&oldest);
        }
    }

    fn remove(&mut self, key: &Key) {
        if let Some(entry) = self.entries.remove(key) {
            self.bytes -= entry.bytes;
        }
    }

    fn get(&mut self, key: &Key) -> Option<Preview> {
        let entry = self.entries.get_mut(key)?;
        self.clock += 1;
        entry.used = self.clock;
        Some(entry.preview.clone())
    }
}

type Job = Box<dyn FnOnce(&mut Worker) + Send>;
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);
static LOCAL: LazyLock<mpsc::SyncSender<Job>> = LazyLock::new(|| pool(2));
static NETWORK: LazyLock<mpsc::SyncSender<Job>> = LazyLock::new(|| pool(2));

fn pool(size: usize) -> mpsc::SyncSender<Job> {
    let (send, recv) = mpsc::sync_channel::<Job>(16);
    let recv = Arc::new(Mutex::new(recv));
    for _ in 0..size {
        let recv = recv.clone();
        std::thread::spawn(move || {
            let mut worker = Worker::default();
            loop {
                let job = recv.lock().unwrap().recv();
                match job {
                    Ok(job) => job(&mut worker),
                    Err(_) => break,
                }
            }
        });
    }
    send
}

pub(super) fn request(ui: &Ui<'_>, key: Key, allowed: bool) -> Preview {
    let mut cache = CACHE.lock().unwrap();
    if let Some(result) = cache.get(&key) {
        if allowed || matches!(result, Preview::Ready(_)) {
            return result;
        }
    }
    if !allowed {
        return Preview::Disabled;
    }
    if key.storage_bytes() > PENDING_BYTES {
        return Preview::Error("预览内容过大".into());
    }
    let pending = cache
        .entries
        .values()
        .filter(|entry| matches!(entry.preview, Preview::Pending))
        .map(|entry| entry.bytes)
        .sum::<usize>();
    if key.storage_bytes().saturating_add(pending) > PENDING_BYTES {
        return Preview::Pending;
    }
    let (worker_key, waker) = (key.clone(), ui.waker());
    let run = Box::new(move |worker: &mut Worker| {
        let rendered =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.load(&worker_key)));
        let result = match rendered {
            Ok(Ok(bitmap)) => Preview::Ready(Arc::new(bitmap)),
            Ok(Err(message)) => Preview::Error(message.into()),
            Err(_) => {
                *worker = Worker::default();
                Preview::Error("渲染过程意外中止".into())
            }
        };
        CACHE.lock().unwrap().insert(worker_key, result);
        waker.wake();
    });
    let queue = if matches!(key, Key::Remote(_) | Key::PlantUml(..)) {
        &*NETWORK
    } else {
        &*LOCAL
    };
    if queue.try_send(run).is_ok() {
        cache.insert(key, Preview::Pending);
    }
    Preview::Pending
}

pub(super) fn retry(key: &Key) {
    let mut cache = CACHE.lock().unwrap();
    if cache
        .entries
        .get(key)
        .is_some_and(|entry| matches!(entry.preview, Preview::Error(_)))
    {
        cache.remove(key);
    }
}

#[cfg(test)]
pub(super) fn ready(key: &Key) -> bool {
    matches!(CACHE.lock().unwrap().get(key), Some(Preview::Ready(_)))
}

#[derive(Default)]
struct Worker {
    renderer: Option<Renderer>,
    client: Option<Client>,
    plantuml: Option<Client>,
}

impl Worker {
    fn photo_bytes(&mut self, key: &Key) -> Result<Vec<u8>, String> {
        match key {
            Key::File(path) => {
                let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
                limited_read(file, IMAGE_BYTES)
            }
            Key::Remote(src) => {
                let client = client(&mut self.client, Policy::limited(5))?;
                download(client, src, IMAGE_BYTES)
            }
            Key::Data(src) => decode_data_url(src),
            _ => Err("无法打开此图片".into()),
        }
    }

    fn load(&mut self, key: &Key) -> Result<Rendition, String> {
        match key {
            Key::File(_) | Key::Remote(_) | Key::Data(_) => decode_image(&self.photo_bytes(key)?),
            Key::Diagram(source, flavor, display, palette, dpi) => {
                let theme = match palette {
                    1 => Theme::Dark,
                    2 => Theme::Sepia,
                    _ => Theme::Light,
                };
                let renderer = self.renderer.get_or_insert_with(Renderer::new);
                let density = f32::from(*dpi) / 96.0;
                let render = match flavor {
                    Flavor::Math => renderer.render_math_at_scale(source, *display, theme, density),
                    Flavor::Mermaid => renderer.render_mermaid_at_scale(source, theme, density),
                }
                .map_err(|error| error.to_string())?;
                Rendition::rendered(render)
            }
            Key::PlantUml(source, dpi) => {
                let client = client(&mut self.plantuml, Policy::none())?;
                let url = plantuml_url(source)?;
                let svg = download(client, &url, SVG_BYTES)?;
                let text = String::from_utf8_lossy(&svg);
                if text.contains("Syntax Error?")
                    || text.contains("[PlantUML error]")
                    || text.contains("does not look like HUFFMAN data")
                {
                    return Err("PlantUML 语法或格式错误".into());
                }
                raster_svg(&svg, *dpi)
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn editor_photo_bytes(key: &Key) -> Result<Vec<u8>, String> {
    Worker::default().photo_bytes(key)
}

fn client(slot: &mut Option<Client>, redirect: Policy) -> Result<&Client, String> {
    if slot.is_none() {
        *slot = Some(
            Client::builder()
                .redirect(redirect)
                .connect_timeout(Duration::from_secs(6))
                .timeout(Duration::from_secs(20))
                .referer(false)
                .build()
                .map_err(|error| error.to_string())?,
        );
    }
    Ok(slot.as_ref().unwrap())
}

fn download(client: &Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .and_then(|res| res.error_for_status())
        .map_err(|error| error.without_url().to_string())?;
    if response
        .content_length()
        .is_some_and(|bytes| bytes > limit as u64)
    {
        return Err("预览资源超过大小限制".into());
    }
    limited_read(response, limit)
}

fn limited_read(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err("预览资源超过大小限制".into());
    }
    Ok(bytes)
}

fn decode_data_url(src: &str) -> Result<Vec<u8>, String> {
    let (kind, bytes) = src.split_once(',').ok_or("无效的图片数据地址")?;
    if !kind.starts_with("data:image/") {
        return Err("数据地址不包含图片".into());
    }
    let unescaped: Vec<_> = percent_decode_str(bytes).collect();
    let decoded = if kind.ends_with(";base64") {
        STANDARD
            .decode(unescaped)
            .map_err(|error| error.to_string())?
    } else {
        unescaped
    };
    if decoded.len() > IMAGE_BYTES {
        return Err("图片数据过大".into());
    }
    Ok(decoded)
}

fn decode_image(bytes: &[u8]) -> Result<Rendition, String> {
    if bytes
        .iter()
        .copied()
        .skip_while(u8::is_ascii_whitespace)
        .next()
        == Some(b'<')
        || bytes.starts_with(&[0x1f, 0x8b])
    {
        return raster_svg(bytes, 96);
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| error.to_string())?;
    use image::ImageDecoder;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 32 * 1024 * 1024 {
        return Err("图片像素超过预览上限".into());
    }
    let orientation = decoder.orientation().map_err(|error| error.to_string())?;
    let mut decoded =
        image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    decoded.apply_orientation(orientation);
    if decoded.width().max(decoded.height()) > MAX_EDGE {
        decoded = decoded.thumbnail(MAX_EDGE, MAX_EDGE);
    }
    let bitmap = decoded.into_rgba8();
    Bitmap::from_rgba(bitmap.width(), bitmap.height(), bitmap.into_vec())
        .map(Rendition::natural)
        .ok_or("图片尺寸无效".into())
}

fn raster_svg(bytes: &[u8], dpi: u16) -> Result<Rendition, String> {
    if bytes.len() > SVG_BYTES {
        return Err("SVG 预览资源超过大小限制".into());
    }
    let data = if bytes.starts_with(&[0x1f, 0x8b]) {
        limited_read(GzDecoder::new(bytes), SVG_BYTES)?
    } else {
        bytes.to_vec()
    };
    let svg = String::from_utf8(data).map_err(|error| error.to_string())?;
    let image =
        rasterize_svg_at_scale(svg, f32::from(dpi) / 96.0).map_err(|error| error.to_string())?;
    Rendition::rendered(image)
}

fn plantuml_url(source: &str) -> Result<String, String> {
    let source = source.trim();
    if source.is_empty() || source.len() > 128 * 1024 {
        return Err("PlantUML 源码为空或超过 128 KiB".into());
    }
    let wrapped;
    let source = if source
        .lines()
        .any(|line| line.trim_start().starts_with("@start"))
    {
        source
    } else {
        wrapped = format!("@startuml\n{source}\n@enduml");
        &wrapped
    };
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(source.as_bytes())
        .map_err(|error| error.to_string())?;
    let encoded = encoder.finish().map_err(|error| error.to_string())?;
    let mut url = "https://www.plantuml.com/plantuml/svg/".to_owned();
    let alphabet = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";
    for group in encoded.chunks(3) {
        let (a, b, c) = (
            group[0],
            *group.get(1).unwrap_or(&0),
            *group.get(2).unwrap_or(&0),
        );
        for value in [
            a >> 2,
            ((a & 3) << 4) | (b >> 4),
            ((b & 15) << 2) | (c >> 6),
            c & 63,
        ] {
            url.push(alphabet[value as usize] as char);
        }
    }
    Ok(url)
}
