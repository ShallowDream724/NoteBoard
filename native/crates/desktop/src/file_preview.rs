use cpui::{IconName, Style, Ui};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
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
    let muted = ui.theme().muted_foreground;
    ui.container(Style::column().size(width, height).center().gap(10))
        .children(|ui| {
            ui.icon(IconName::File).size(38).text_color(muted);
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

    pub fn open(path: &Path) -> Option<Self> {
        let format = path.extension()?.to_str()?.to_ascii_uppercase();
        let content = match format.as_str() {
            "PNG" | "APNG" | "JPG" | "JPEG" | "JPE" | "JFIF" | "GIF" | "WEBP" | "BMP" | "DIB"
            | "ICO" | "CUR" | "AVIF" | "TIF" | "TIFF" | "SVG" => {
                Content::Image(ImageView::default())
            }
            #[cfg(windows)]
            "PDF" => Content::Pdf(PdfView::default()),
            _ => return None,
        };
        Some(Self {
            path: path.into(),
            svg: (format == "SVG").then(svg::SvgSource::default),
            format,
            content,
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
