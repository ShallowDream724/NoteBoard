use crate::{app::{Desktop, path_key}, image_io::FileStamp};
use cpui::{Style, Ui};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

mod image;
pub(crate) use image::Viewport;
use image::ImageView;

#[cfg(windows)]
mod pdf;
#[cfg(windows)]
use pdf::PdfView;

#[derive(Clone, Copy)]
pub(crate) enum HandoffAction {
    Open,
    Reveal,
}

impl HandoffAction {
    pub(crate) fn perform(self, path: &Path) -> Result<(), String> {
        match self {
            Self::Open => crate::platform::open_external(path),
            Self::Reveal => crate::platform::reveal_external(path),
        }
    }
}

pub(crate) fn handoff_ui(
    ui: &mut Ui<'_>,
    path: &Path,
    title: &str,
    width: f32,
    height: f32,
) -> Option<HandoffAction> {
    let wake = ui.waker();
    let size = ui.local_mut(
        ("handoff-size", path),
        || {
            let path = path.to_owned();
            let (send, receive) = mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("NoteBoard file details".into())
                .spawn(move || {
                    let size = std::fs::metadata(path).ok().map(|info| info.len());
                    if send.send(size).is_ok() {
                        wake.wake();
                    }
                });
            (Some(receive), None)
        },
        |(receive, size)| {
            if let Some(channel) = receive {
                match channel.try_recv() {
                    Ok(value) => {
                        *size = value;
                        *receive = None;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                    Err(mpsc::TryRecvError::Disconnected) => *receive = None,
                }
            }
            *size
        },
    );
    let format = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or_else(|| "文件".to_owned(), str::to_ascii_uppercase);
    let meta = if let Some(size) = size {
        format!("{format} · {}", handoff_size(size))
    } else {
        format
    };
    let icon = crate::file_icons::detail(&path.to_string_lossy(), ui.theme().is_dark());
    ui.container(Style::column().size(width, height).center().gap(10))
        .children(|ui| {
            ui.image(icon).size(40., 40.);
            ui.heading(title)
                .truncate()
                .w((width - 50.).clamp(1., 480.))
                .text_align(cpui::Align::Center);
            ui.text(meta).muted();
            let open = ui.button("用系统默认程序打开").outline().clicked();
            let (reveal, copy) = ui.row().gap(8.).children(|ui| {
                let reveal = ui.button("在文件管理器中定位").ghost().clicked();
                let copied = ui.local(("handoff-copied", path), || false);
                let copy = ui
                    .button(if copied {
                        "已复制路径"
                    } else {
                        "复制完整路径"
                    })
                    .ghost()
                    .clicked();
                if copy {
                    ui.local_mut(("handoff-copied", path), || false, |copied| *copied = true);
                }
                (reveal, copy)
            });
            if copy {
                ui.copy_text(path.to_string_lossy());
            }
            if open {
                Some(HandoffAction::Open)
            } else if reveal {
                Some(HandoffAction::Reveal)
            } else {
                None
            }
        })
}

fn handoff_size(size: u64) -> String {
    const K: u64 = 1024;
    const M: u64 = K * 1024;
    const G: u64 = M * 1024;
    match size {
        0..K => format!("{size} B"),
        K..M => format!("{:.1} KB", size as f64 / K as f64),
        M..G => format!("{:.2} MB", size as f64 / M as f64),
        _ => format!("{:.2} GB", size as f64 / G as f64),
    }
}

mod svg;
pub(crate) struct FilePreview {
    path: PathBuf,
    format: String,
    content: Content,
    svg: Option<svg::SvgSource>,
    image_probe: ImageProbe,
}

struct ImageProbe {
    check: bool,
    baseline: Option<Option<FileStamp>>,
    pending: Option<mpsc::Receiver<Option<FileStamp>>>,
}

impl ImageProbe {
    fn new() -> Self {
        Self { check: true, baseline: None, pending: None }
    }

    fn changed(&mut self, ui: &mut Ui<'_>, path: &Path) -> bool {
        let next = self.pending.as_ref().and_then(|pending| match pending.try_recv() {
            Ok(stamp) => Some(stamp),
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
            Err(mpsc::TryRecvError::Empty) => None,
        });
        let changed = next.is_some_and(|stamp| {
            self.pending = None;
            self.baseline.replace(stamp).is_some_and(|previous| previous != stamp)
        });
        if self.check && self.pending.is_none() {
            self.pending = FileStamp::background(path.to_owned(), ui.waker());
            self.check = self.pending.is_none();
            if self.check {
                ui.request_repaint_after(Duration::from_millis(50));
            }
        }
        changed
    }
}

impl Desktop {
    pub(super) fn check_file_image_previews(&mut self, paths: &HashSet<String>, rescan: bool) {
        if paths.is_empty() && !rescan {
            return;
        }
        for preview in self.tabs.iter_mut().filter_map(|tab| tab.preview.as_mut()) {
            preview.check_image_change(paths, rescan);
        }
        self.reference.check_image_change(paths, rescan);
    }
}

enum Content {
    Image(ImageView),
    #[cfg(windows)]
    Pdf(PdfView),
}

impl FilePreview {
    pub(crate) fn status_controls(&mut self, ui: &mut Ui<'_>) {
        if self.svg_source_mode() == Some(true) {
            return;
        }
        #[cfg(windows)]
        if let Content::Pdf(pdf) = &mut self.content {
            pdf.status_controls(ui);
            return;
        }
        ui.text(self.status_text()).text_size(12).muted();
    }

    #[cfg(windows)]
    pub(crate) fn can_edit_image(&self) -> bool {
        self.svg_source_mode() != Some(true)
            && matches!(&self.content, Content::Image(image) if image.loaded())
    }

    #[cfg(windows)]
    pub(crate) fn image_frame(&self) -> Option<cpui::Bitmap> {
        match &self.content {
            Content::Image(image) => image.frame(),
            Content::Pdf(_) => None,
        }
    }

    pub(crate) fn svg_source_mode(&self) -> Option<bool> {
        self.svg.as_ref().map(|s| s.visible)
    }

    pub(crate) fn toggle_svg_source(&mut self) -> bool {
        let Some(svg) = &mut self.svg else {
            return false;
        };
        if svg.visible {
            *svg = svg::SvgSource::default();
        } else {
            svg.visible = true;
            if let Content::Image(image) = &mut self.content {
                image.suspend();
            }
        }
        true
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn is_image_path(path: &Path) -> bool {
        path.extension().and_then(|extension| extension.to_str())
            .is_some_and(|extension| is_image_format(&extension.to_ascii_uppercase()))
    }

    pub(crate) fn check_image_change(&mut self, paths: &HashSet<String>, rescan: bool) {
        if !matches!(self.content, Content::Image(_)) {
            return;
        }
        if paths.contains(&path_key(&self.path)) {
            self.reset_image();
            self.image_probe = ImageProbe::new();
        } else if rescan || self.path.ancestors().skip(1).any(|path| paths.contains(&path_key(path))) {
            self.image_probe.check = true;
        }
    }

    fn reset_image(&mut self) {
        if let Content::Image(image) = &mut self.content {
            image.suspend();
        }
        if let Some(svg) = &mut self.svg {
            let visible = svg.visible;
            *svg = svg::SvgSource::default();
            svg.visible = visible;
        }
    }

    pub fn open(path: &Path) -> Option<Self> {
        let format = path.extension()?.to_str()?.to_ascii_uppercase();
        let content = match format.as_str() {
            format if is_image_format(format) => Content::Image(ImageView::default()),
            #[cfg(windows)]
            "PDF" => Content::Pdf(PdfView::default()),
            _ => return None,
        };
        Some(Self {
            path: path.into(),
            svg: (format == "SVG").then(svg::SvgSource::default),
            format,
            content,
            image_probe: ImageProbe::new(),
        })
    }

    pub fn status_text(&self) -> String {
        if self.svg_source_mode() == Some(true) {
            return "SVG".into();
        }
        match &self.content {
            Content::Image(image) => image.status(&self.format),
            #[cfg(windows)]
            Content::Pdf(pdf) => pdf.status_text(),
        }
    }

    pub fn suspend(&mut self) {
        match &mut self.content {
            Content::Image(image) => image.suspend(),
            #[cfg(windows)]
            Content::Pdf(pdf) => pdf.suspend(),
        }
    }

    pub(crate) fn ui_in(&mut self, ui: &mut Ui<'_>, width: f32, height: f32) {
        self.draw(ui, width, height, None);
    }

    #[cfg(windows)]
    pub(crate) fn ui_with_image_edit(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        height: f32,
        enabled: bool,
    ) -> bool {
        self.draw(ui, width, height, Some(enabled))
    }

    fn draw(&mut self, ui: &mut Ui<'_>, width: f32, height: f32, edit: Option<bool>) -> bool {
        if matches!(self.content, Content::Image(_)) && self.image_probe.changed(ui, &self.path) {
            self.reset_image();
        }
        let width = width.max(1.0);
        let height = height.max(1.0);
        if let Some(svg) = self.svg.as_mut().filter(|s| s.visible) {
            svg.show(ui, &self.path, width, height);
            return false;
        }
        match &mut self.content {
            Content::Image(image) => image.ui(ui, &self.path, width, height, edit),
            #[cfg(windows)]
            Content::Pdf(pdf) => {
                pdf.ui(ui, &self.path, width, height);
                false
            }
        }
    }
}

fn is_image_format(format: &str) -> bool {
    matches!(format, "PNG" | "APNG" | "JPG" | "JPEG" | "JPE" | "JFIF" | "GIF" | "WEBP" | "BMP" | "DIB"
        | "ICO" | "CUR" | "AVIF" | "TIF" | "TIFF" | "SVG")
}

#[cfg(all(test, windows))]
mod image_freshness_tests {
    use super::*;
    use ::image::{Rgba, RgbaImage};
    use cpui::{App, Context, Offscreen, Theme};
    use std::{thread, time::Instant};

    struct Probe(FilePreview);

    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0.ui_in(ui, 160., 160.);
        }
    }

    #[test]
    fn local_photo_file_preview_reloads_in_place_after_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("photo.png");
        let staged = directory.path().join("replacement.png");
        let original = [255, 0, 0, 255];
        let updated = [0, 255, 0, 255];
        RgbaImage::from_pixel(2, 2, Rgba(original)).save(&path).unwrap();
        let mut probe = Probe(FilePreview::open(&path).unwrap());
        let mut context = Context::new(Theme::light());
        let mut target = Offscreen::new(160., 160., 1.).unwrap();
        let mut wait = |probe: &mut Probe, pixel: [u8; 4]| {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                context.frame(&mut target, probe);
                if probe.0.image_frame().is_some_and(|bitmap| bitmap.rgba()[..4] == pixel) {
                    return;
                }
                assert!(Instant::now() < deadline, "preview did not display {pixel:?}");
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut probe, original);
        RgbaImage::from_pixel(2, 2, Rgba(updated)).save(&staged).unwrap();
        std::fs::rename(staged, &path).unwrap();
        probe.0.check_image_change(&HashSet::from([path_key(&path)]), false);
        wait(&mut probe, updated);
    }
}
