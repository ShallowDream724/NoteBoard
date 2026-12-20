use crate::image_io::{client, decode_data_url, download, limited_read};
use cpui::{Bitmap, Ui};
use flate2::{Compression, read::GzDecoder, write::DeflateEncoder};
use noteboard_render::{RenderedImage, Renderer, Theme, rasterize_svg_at_scale};
use percent_encoding::percent_decode_str;
use reqwest::{Url, blocking::Client, redirect::Policy};
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, mpsc};

mod local;
pub(super) mod mermaid_detail;
pub(crate) use local::ImageDependencies;

const IMAGE_BYTES: usize = noteboard_workspace::image_assets::MAX_EMBEDDED_IMAGE_BYTES;
const SVG_BYTES: usize = 2 * 1024 * 1024;
const CACHE_BYTES: usize = 96 * 1024 * 1024;
const CACHE_ENTRIES: usize = 256;
pub(crate) const PENDING_BYTES: usize = 48 * 1024 * 1024;
const MAX_EDGE: u32 = 1920;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    File(PathBuf),
    Remote(Arc<str>),
    Data(Arc<str>),
    /// LaTeX source, display style, palette and DPI.
    Math(Arc<str>, bool, u8, u16),
    /// Source, label font stack, palette and DPI.
    Mermaid(Arc<str>, &'static str, u8, u16),
    PlantUml(Arc<str>, u16),
    Infographic(Arc<str>, bool, u16),
}

impl Key {
    pub(super) fn diagram_stem(&self) -> Option<&'static str> {
        match self {
            Self::Mermaid(..) => Some("mermaid"),
            Self::PlantUml(..) => Some("plantuml"),
            Self::Infographic(..) => Some("infographic"),
            _ => None,
        }
    }

    fn storage_bytes(&self) -> usize {
        match self {
            Self::Math(source, ..)
            | Self::Mermaid(source, ..)
            | Self::PlantUml(source, _)
            | Self::Infographic(source, _, _)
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
    pub svg: Option<String>,
    pub svg_is_static: bool,
    pub(super) is_mermaid: bool,
    light_export: Option<Key>,
}

impl Rendition {
    pub(super) fn natural(bitmap: Bitmap) -> Self {
        let (w, h) = bitmap.size();
        Self {
            bitmap,
            logical_size: (w as f32, h as f32),
            svg: None,
            svg_is_static: false,
            is_mermaid: false,
            light_export: None,
        }
    }

    pub(super) fn rendered(rendered: RenderedImage) -> Result<Self, String> {
        let logical_size = (rendered.logical_width, rendered.logical_height);
        let bitmap = Bitmap::from_rgba(rendered.width, rendered.height, rendered.rgba)
            .ok_or_else(|| "渲染尺寸无效".to_owned())?;
        Ok(Self {
            bitmap,
            logical_size,
            svg: Some(rendered.svg),
            svg_is_static: false,
            is_mermaid: false,
            light_export: None,
        })
    }
}

struct Entry {
    preview: Preview,
    used: u64,
    bytes: usize,
    file: Option<local::CachedFile>,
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
                w as usize * h as usize * 4 + bitmap.svg.as_ref().map_or(0, String::len)
            }
            _ => 0,
        } + key.storage_bytes();
        self.remove(&key);
        self.clock += 1;
        self.bytes += bytes;
        let file = match &key {
            Key::File(path) => Some(local::CachedFile::new(path)),
            _ => None,
        };
        self.entries.insert(
            key,
            Entry {
                preview,
                bytes,
                used: self.clock,
                file,
            },
        );
        while self.bytes > CACHE_BYTES || self.entries.len() > CACHE_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, entry)| {
                    (entry.file.is_some() || !matches!(entry.preview, Preview::Pending))
                        && entry.used != self.clock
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

/// Called from the copy/export worker. Viewing a dark diagram never pays for
/// the separate light rendition until the user requests an exported image.
pub(super) fn export_image(image: &Arc<Rendition>) -> Result<Arc<Rendition>, String> {
    let Some(key) = &image.light_export else { return Ok(image.clone()); };
    if let Some(Preview::Ready(light)) = CACHE.lock().unwrap().get(key) {
        return Ok(light);
    }
    let light = Arc::new(Worker::default().load(key)?);
    CACHE.lock().unwrap().insert(key.clone(), Preview::Ready(light.clone()));
    Ok(light)
}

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

pub(super) fn request_photo(ui: &mut Ui<'_>, key: Key) -> Preview {
    match key {
        Key::File(_) => local::request(ui, key),
        _ => request(ui, key, true),
    }
}

pub(super) fn request(ui: &Ui<'_>, key: Key, allowed: bool) -> Preview {
    let mut cache = CACHE.lock().unwrap();
    let current = cache.get(&key);
    if let Some(result @ Preview::Ready(_)) = current {
        return result;
    }
    let previous = previous_diagram_density(&mut cache, &key);
    if current.is_some()
        && let Some(previous) = previous
    {
        return previous;
    }
    if !allowed && previous.is_none() {
        return Preview::Disabled;
    }
    if let Some(result) = current {
        return result;
    }
    let visible = previous.unwrap_or(Preview::Pending);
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
        return visible;
    }
    let cached = match (&visible, &key) {
        (Preview::Ready(image), Key::PlantUml(..)) => Some(image.clone()),
        _ => None,
    };
    let queue = if cached.is_none() && matches!(key, Key::Remote(_) | Key::PlantUml(..)) {
        &*NETWORK
    } else {
        &*LOCAL
    };
    let (worker_key, waker) = (key.clone(), ui.waker());
    let run = Box::new(move |worker: &mut Worker| {
        let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match (&worker_key, cached) {
                (Key::PlantUml(_, dpi), Some(image)) => raster_svg(
                    image.svg.as_deref().ok_or("缺少已缓存的 SVG")?.as_bytes(),
                    *dpi,
                ),
                _ => worker.load(&worker_key),
            }
        }));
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
    if queue.try_send(run).is_ok() {
        cache.insert(key, Preview::Pending);
    }
    visible
}

// Keep the diagram surface mounted while the same chart gets a preview for the new monitor.
fn previous_diagram_density(cache: &mut Cache, key: &Key) -> Option<Preview> {
    if !matches!(key, Key::Mermaid(..) | Key::PlantUml(..)) {
        return None;
    }
    let cached = cache
        .entries
        .iter()
        .filter_map(|(entry, value)| {
            if !matches!(value.preview, Preview::Ready(_)) {
                return None;
            }
            let distance = match (key, entry) {
                (Key::PlantUml(source, dpi), Key::PlantUml(other, old)) if source == other => {
                    dpi.abs_diff(*old)
                }
                (Key::Mermaid(source, font, theme, dpi), Key::Mermaid(other, family, palette, old))
                    if source == other && font == family && theme == palette => dpi.abs_diff(*old),
                _ => return None,
            };
            Some((distance, entry))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, entry)| entry.clone());
    cached.as_ref().and_then(|cached| cache.get(cached))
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

pub(super) fn reveal_file_location(path: &Path) -> Result<(), String> {
    if path.exists() {
        return crate::platform::reveal_external(path);
    }
    let directory = path.ancestors().skip(1).find(|path| path.is_dir())
        .ok_or("找不到图片所在的文件夹")?;
    crate::platform::open_external(directory)
}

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
            Key::Data(src) => decode_data_url(src, IMAGE_BYTES),
            _ => Err("无法打开此图片".into()),
        }
    }

    fn load(&mut self, key: &Key) -> Result<Rendition, String> {
        match key {
            Key::File(_) | Key::Remote(_) | Key::Data(_) => decode_image(&self.photo_bytes(key)?),
            Key::Math(source, display, palette, dpi) => {
                let renderer = self.renderer.get_or_insert_with(Renderer::new);
                let render = renderer
                    .render_math_at_scale(source, *display, theme_of(*palette), f32::from(*dpi) / 96.0)
                    .map_err(|error| error.to_string())?;
                Rendition::rendered(render)
            }
            Key::Mermaid(source, font, palette, dpi) => {
                let renderer = self.renderer.get_or_insert_with(Renderer::new);
                let density = f32::from(*dpi) / 96.0;
                let render = renderer
                    .render_mermaid_in_font(source, theme_of(*palette), font, density)
                    .map_err(|error| error.to_string())?;
                let mut image = Rendition::rendered(render)?;
                image.is_mermaid = true;
                if *palette != 0 {
                    image.light_export = Some(Key::Mermaid(source.clone(), font, 0, *dpi));
                }
                Ok(image)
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
            Key::Infographic(source, dark, dpi) => {
                let font = if cfg!(windows) {
                    "Microsoft YaHei, Arial"
                } else {
                    "sans-serif"
                };
                let svg = super::infographic::svg(source, *dark, font)?;
                let svg = String::from_utf8(svg).map_err(|error| error.to_string())?;
                let rendered = rasterize_svg_at_scale(svg, f32::from(*dpi) / 96.0)
                    .map_err(|error| error.to_string())?;
                let mut rendition = Rendition::rendered(rendered)?;
                rendition.svg_is_static = true;
                Ok(rendition)
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn editor_photo_bytes(key: &Key) -> Result<Vec<u8>, String> {
    Worker::default().photo_bytes(key)
}

fn theme_of(palette: u8) -> Theme {
    match palette {
        1 => Theme::Dark,
        2 => Theme::Sepia,
        _ => Theme::Light,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn exporting_a_dark_mermaid_diagram_reuses_the_light_image_and_keeps_the_preview() {
        let source: Arc<str> = "flowchart LR\n A[导出配色] --> B[验证]".into();
        let key = |palette| Key::Mermaid(source.clone(), super::super::diagrams::INTERFACE_FONT, palette, 96);
        let mut worker = Worker::default();
        let dark = Arc::new(worker.load(&key(1)).unwrap());
        let light = worker.load(&key(0)).unwrap();
        let exported = export_image(&dark).unwrap();
        assert_ne!(dark.bitmap.rgba(), light.bitmap.rgba());
        assert_eq!(exported.bitmap.rgba(), light.bitmap.rgba());
        assert!(Arc::ptr_eq(&exported, &export_image(&dark).unwrap()));
        assert!(Arc::ptr_eq(&exported, &export_image(&exported).unwrap()));
    }

    #[test]
    fn mermaid_keeps_its_preview_across_dpi_changes_only_for_the_same_style_and_source() {
        let mut cache = Cache::default();
        let cached = Arc::new(Rendition::natural(
            Bitmap::from_rgba(1, 1, vec![0, 0, 0, 255]).unwrap(),
        ));
        let key = |source: &str, font, theme, dpi| Key::Mermaid(source.into(), font, theme, dpi);
        cache.insert(key("flowchart LR\nA --> B", "sans-serif", 0, 96), Preview::Ready(cached.clone()));
        let previous = previous_diagram_density(&mut cache, &key("flowchart LR\nA --> B", "sans-serif", 0, 192));
        assert!(matches!(previous, Some(Preview::Ready(image)) if Arc::ptr_eq(&image, &cached)));
        for different in [
            key("flowchart LR\nA --> C", "sans-serif", 0, 192),
            key("flowchart LR\nA --> B", "serif", 0, 192),
            key("flowchart LR\nA --> B", "sans-serif", 1, 192),
        ] {
            assert!(previous_diagram_density(&mut cache, &different).is_none());
        }
    }

    #[test]
    fn plantuml_can_use_a_cached_image_without_network_consent_at_a_new_dpi() {
        struct Probe(Option<Preview>);
        let source: Arc<str> = "@startuml\nalice -> bob: cached in test\n@enduml".into();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="12"><rect width="24" height="12" fill="black"/></svg>"#;
        let cached = Arc::new(raster_svg(svg, 96).unwrap());
        CACHE
            .lock()
            .unwrap()
            .insert(Key::PlantUml(source, 96), Preview::Ready(cached.clone()));
        impl cpui::App for Probe {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let key = Key::PlantUml(
                    "@startuml\nalice -> bob: cached in test\n@enduml".into(),
                    192,
                );
                // A frame may lay out the widget twice. Observe the first
                // response even if the worker finishes between those passes.
                self.0.get_or_insert_with(|| request(ui, key, false));
            }
        }
        let mut context = cpui::Context::new(cpui::Theme::light());
        let mut frame = cpui::Offscreen::new(200., 100., 1.).unwrap();
        let mut probe = Probe(None);
        context.frame(&mut frame, &mut probe);
        let Some(Preview::Ready(reused)) = &probe.0 else {
            panic!("cached PlantUML should stay available offline")
        };
        assert!(Arc::ptr_eq(&cached, reused));
        assert!(reused.svg.is_some());
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !matches!(&probe.0, Some(Preview::Ready(image)) if image.bitmap.size() == (48, 24)) {
            assert!(
                std::time::Instant::now() < deadline,
                "cached SVG did not re-rasterize"
            );
            std::thread::sleep(Duration::from_millis(5));
            probe.0 = None;
            context.frame(&mut frame, &mut probe);
        }
    }
}
