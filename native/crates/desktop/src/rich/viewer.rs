use super::assets::Rendition;
use crate::{Palette, file_preview::Viewport};
use cpui::{FileDialog, IconName, Key, Response, Style, Ui};
use image::{ImageEncoder, codecs::png::PngEncoder};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

const SAVE: &str = "rich-rendered-image-export";
const TOOLS: f32 = 44.0;

mod photo;
pub(super) use photo::Photo;

pub(super) struct Viewer {
    pub(super) photo: Option<Box<Photo>>,
    image: Arc<Rendition>,
    title: String,
    stem: String,
    pub(super) viewport: Viewport,
    drag: Option<(f32, f32)>,
}

impl Viewer {
    pub(super) fn new(image: Arc<Rendition>, title: &str, stem: &str) -> Self {
        Self {
            photo: None,
            image,
            title: title.into(),
            stem: stem.into(),
            viewport: Viewport::default(),
            drag: None,
        }
    }

    /// Returns true when the viewer was closed.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        palette: Palette,
        height: f32,
        actions: &mut Actions,
        document: Option<&Path>,
        dismissible: bool,
    ) -> bool {
        let mut close = dismissible && ui.key_pressed(Key::Escape);
        let width = ui.available_width().max(1.0);
        let canvas_height = (height - TOOLS).max(1.0);
        self.viewport
            .set_geometry((width, canvas_height), self.image.logical_size);
        let center = self.viewport.center();
        ui.row()
            .w_fill()
            .h(TOOLS)
            .px(10)
            .gap(5)
            .items_center()
            .bg(palette.bar)
            .children(|ui| {
                if dismissible {
                    close |= ui.button("返回文档").ghost().small().clicked();
                }
                ui.text(&self.title).w_fill().truncate();
                if tool(ui, "缩小", IconName::Minus) {
                    self.viewport.zoom_at(0.8, center);
                }
                if ui
                    .button(format!("{:.0}%", self.viewport.scale() * 100.0))
                    .aria_label("适合窗口")
                    .tooltip("适合窗口")
                    .ghost()
                    .small()
                    .clicked()
                {
                    self.viewport.reset();
                }
                if tool(ui, "放大", IconName::Plus) {
                    self.viewport.zoom_at(1.25, center);
                }
                actions.buttons(ui, &self.image, &self.stem, document);
            });
        let rect = self.viewport.rect();
        let canvas = ui
            .container(
                Style::stack()
                    .size(width, canvas_height)
                    .bg(palette.bg)
                    .overflow_hidden(),
            )
            .children(|ui| {
                ui.image(&self.image.bitmap)
                    .size(rect.w, rect.h)
                    .offset(rect.x, rect.y)
                    .alt(&self.title);
                ui.canvas(width, canvas_height)
                    .focusable()
                    .aria_label("大图预览")
                    .paint(|_| {})
            });
        if diagram_input(ui, &canvas, &mut self.viewport, &mut self.drag, true) {
            ui.request_repaint();
        }
        close
    }

    pub(super) fn set_image(&mut self, image: Arc<Rendition>, title: &str, stem: &str) {
        self.image = image;
        if self.title != title {
            self.title = title.into();
        }
        if self.stem != stem {
            self.stem = stem.into();
        }
    }
}

pub(super) fn diagram_input(
    ui: &mut Ui<'_>,
    canvas: &Response,
    viewport: &mut Viewport,
    drag: &mut Option<(f32, f32)>,
    enlarged: bool,
) -> bool {
    let pinch = ui.pinch_on(canvas);
    let input = ui.input();
    let mut changed = false;
    if enlarged && canvas.double_clicked() {
        viewport.reset();
        changed = true;
    } else if let Some(pinch) = pinch {
        viewport.zoom_at(pinch.factor, pinch.center);
        changed = true;
    } else if enlarged && canvas.hovered() {
        if input.scroll_notches && input.scroll != 0.0 {
            let anchor = input.pointer.map_or(viewport.center(), |(x, y)| {
                (x - canvas.rect().x, y - canvas.rect().y)
            });
            viewport.zoom_at((-input.scroll * 0.004).exp(), anchor);
            changed = true;
        } else if viewport.can_pan() && (input.scroll_x != 0.0 || input.scroll != 0.0) {
            // The canvas follows both axes of a precise scroll, including momentum.
            viewport.pan(-input.scroll_x, -input.scroll);
            changed = true;
        }
    }
    if input.cancel || !input.down || !viewport.can_pan() {
        *drag = None;
    } else if canvas.pressed() && input.pressed && !input.touch {
        *drag = input.pointer;
    } else if let (Some(previous), Some(now)) = (*drag, input.pointer)
        && now != previous
    {
        viewport.pan(now.0 - previous.0, now.1 - previous.1);
        *drag = Some(now);
        changed = true;
    }
    viewport.pan_cursor(ui, canvas.hovered(), drag.is_some());
    changed
}

pub(super) fn enlarge(ui: &mut Ui<'_>) -> bool {
    tool(ui, "放大查看", IconName::Expand)
}

fn tool(ui: &mut Ui<'_>, label: &str, icon: IconName) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .small()
        .ghost()
        .tooltip(label)
        .clicked()
}

#[derive(Clone, Copy)]
enum Format {
    Svg,
    Png,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::Png => "png",
        }
    }

    fn encode(self, image: &Rendition) -> Result<Vec<u8>, String> {
        match self {
            Self::Svg => {
                let svg = image.svg.as_deref().ok_or("此图片没有 SVG 数据")?;
                if image.svg_is_static {
                    Ok(svg.as_bytes().to_vec())
                } else {
                    noteboard_render::export_svg(svg)
                        .map(String::into_bytes)
                        .map_err(|error| error.to_string())
                }
            }
            Self::Png => {
                let mut bytes = Vec::new();
                let (width, height) = image.bitmap.size();
                PngEncoder::new(&mut bytes)
                    .write_image(
                        image.bitmap.rgba(),
                        width,
                        height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(|error| error.to_string())?;
                Ok(bytes)
            }
        }
    }
}

enum Destination {
    File(PathBuf),
    #[cfg(windows)]
    Clipboard(usize),
}

#[derive(Default)]
pub(super) struct Actions {
    choosing: Option<(Format, Arc<Rendition>)>,
    pending: Option<mpsc::Receiver<Result<&'static str, String>>>,
}

impl Actions {
    pub(super) fn poll(&mut self, ui: &mut Ui<'_>) {
        if let Some(paths) = ui.file_dialog_result(SAVE)
            && let Some((format, image)) = self.choosing.take()
            && let Some(path) = paths.first().cloned()
        {
            self.start(ui, image, format, Destination::File(path));
        }
        let Some(pending) = &self.pending else { return };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("图像操作已中断".into()),
        };
        self.pending = None;
        match result {
            Ok(message) => {
                ui.toast(message).success();
            }
            Err(error) => {
                ui.toast("图像操作失败").description(error).danger();
            }
        }
    }

    pub(super) fn buttons(
        &mut self,
        ui: &mut Ui<'_>,
        image: &Arc<Rendition>,
        stem: &str,
        document: Option<&Path>,
    ) {
        let busy = self.pending.is_some() || self.choosing.is_some();
        #[cfg(windows)]
        {
            let anchor = ui
                .button("复制")
                .icon(IconName::Copy)
                .ghost()
                .small()
                .disabled(busy)
                .response();
            ui.dropdown_menu(&anchor).children(|ui| {
                if let Some(format) = choose_format(ui, image, true) {
                    if let Some(owner) = crate::platform::window_handle() {
                        self.start(
                            ui,
                            image.clone(),
                            format,
                            Destination::Clipboard(owner as usize),
                        );
                    } else {
                        ui.toast("无法取得剪贴板窗口句柄").danger();
                    }
                }
            });
        }
        let anchor = ui.button("导出").ghost().small().disabled(busy).response();
        ui.dropdown_menu(&anchor).children(|ui| {
            if let Some(format) = choose_format(ui, image, false) {
                let ext = format.extension();
                let mut dialog = FileDialog::save_file()
                    .file_name(format!("{stem}.{ext}"))
                    .filter(ext.to_ascii_uppercase(), &[ext]);
                if let Some(folder) = document.and_then(Path::parent) {
                    dialog = dialog.directory(folder);
                }
                self.choosing = Some((format, image.clone()));
                ui.show_file_dialog(SAVE, dialog);
            }
        });
    }

    fn start(
        &mut self,
        ui: &mut Ui<'_>,
        image: Arc<Rendition>,
        format: Format,
        destination: Destination,
    ) {
        let (send, receive) = mpsc::channel();
        let wake = ui.waker();
        let work = std::thread::Builder::new()
            .name("NoteBoard rendered image".into())
            .spawn(move || {
                let result = super::assets::export_image(&image)
                    .and_then(|image| output(&image, format, destination));
                let _ = send.send(result);
                wake.wake();
            });
        match work {
            Ok(_) => self.pending = Some(receive),
            Err(error) => {
                ui.toast("无法开始图像操作").description(error).danger();
            }
        }
    }
}

fn choose_format(ui: &mut Ui<'_>, image: &Rendition, copy: bool) -> Option<Format> {
    let (svg, png) = if copy {
        ("复制 SVG", "复制 PNG")
    } else {
        ("导出 SVG", "导出 PNG")
    };
    if image.svg.is_some() && ui.menu_item(svg).clicked() {
        Some(Format::Svg)
    } else if ui.menu_item(png).clicked() {
        Some(Format::Png)
    } else {
        None
    }
}

fn output(
    image: &Rendition,
    format: Format,
    destination: Destination,
) -> Result<&'static str, String> {
    let bytes = format.encode(image)?;
    match destination {
        Destination::File(path) => {
            let ext = format.extension();
            if let Some(extension) = path.extension() {
                if !extension
                    .to_str()
                    .is_some_and(|given| given.eq_ignore_ascii_case(ext))
                {
                    return Err(format!("请使用 .{ext} 文件后缀"));
                }
                noteboard_workspace::write_state(&path, &bytes)
                    .map_err(|error| error.to_string())?;
            } else {
                // The system could not confirm replacing a file with the appended suffix.
                let mut temporary =
                    tempfile::NamedTempFile::new_in(path.parent().ok_or("找不到导出目录")?)
                        .map_err(|error| error.to_string())?;
                temporary
                    .write_all(&bytes)
                    .map_err(|error| error.to_string())?;
                temporary
                    .persist_noclobber(path.with_extension(ext))
                    .map_err(|error| error.to_string())?;
            }
            Ok("已导出图片")
        }
        #[cfg(windows)]
        Destination::Clipboard(owner) => {
            use noteboard_workspace::win_clipboard;
            match format {
                Format::Svg => win_clipboard::write_svg(
                    owner,
                    std::str::from_utf8(&bytes).map_err(|error| error.to_string())?,
                )?,
                Format::Png => {
                    let (w, h) = image.bitmap.size();
                    win_clipboard::write_bitmap(owner, &bytes, w, h, image.bitmap.rgba())?;
                }
            }
            Ok("已复制图片")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct GestureProbe {
        viewport: Viewport,
        drag: Option<(f32, f32)>,
        enlarged: bool,
        document_scroll: f32,
    }

    impl cpui::App for GestureProbe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.viewport.set_geometry((300., 180.), (800., 500.));
            let mut draw = |ui: &mut Ui<'_>| {
                let canvas = ui.canvas(300., 180.).paint(|_| {});
                diagram_input(ui, &canvas, &mut self.viewport, &mut self.drag, self.enlarged);
            };
            if self.enlarged {
                draw(ui);
            } else {
                let (_, area) = ui.scroll().size(360., 260.).children_with_response(|ui| {
                    draw(ui);
                    ui.column().h(1000.).children(|_| {});
                });
                self.document_scroll = ui.scroll_offset(&area);
            }
        }
    }

    #[test]
    fn diagram_gestures_preserve_document_scroll_and_pan_only_the_enlarged_canvas() {
        let mut app = GestureProbe::default();
        let mut cx = cpui::Context::new(cpui::Theme::light());
        let mut surface = cpui::Offscreen::new(400., 300., 1.).unwrap();
        let point = (150., 90.);
        cx.input.pointer = Some(point);
        cx.frame(&mut surface, &mut app);
        let fit = app.viewport.scale();

        cx.input.scroll = 20.;
        cx.frame(&mut surface, &mut app);
        assert_eq!(app.viewport.scale(), fit);
        assert!(app.document_scroll > 0.);
        let scrolled = app.document_scroll;

        cx.input.command = true;
        cx.input.scroll = -40.;
        cx.frame(&mut surface, &mut app);
        assert!(app.viewport.scale() > fit);
        assert_eq!(app.document_scroll, scrolled);

        // The same real pinch routing works in both viewing modes.
        cx.input.command = false;
        cx.input.pinch = Some(cpui::Pinch { factor: 0.75, center: point });
        let zoom = app.viewport.scale();
        cx.frame(&mut surface, &mut app);
        assert!(app.viewport.scale() < zoom);

        app.enlarged = true;
        app.viewport.reset();
        cx.frame(&mut surface, &mut app);
        let fitted = app.viewport.rect();
        cx.input.scroll = 15.;
        cx.input.scroll_x = 15.;
        cx.frame(&mut surface, &mut app);
        assert_eq!(app.viewport.rect(), fitted);

        cx.input.pinch = Some(cpui::Pinch { factor: 2.5, center: point });
        cx.frame(&mut surface, &mut app);
        let zoom = app.viewport.scale();
        let before = app.viewport.rect();
        cx.input.scroll = 20.;
        cx.input.scroll_x = 15.;
        cx.frame(&mut surface, &mut app);
        let after = app.viewport.rect();
        assert_eq!(app.viewport.scale(), zoom);
        assert!(after.x < before.x && after.y < before.y);

        cx.input.scroll_notches = true;
        cx.input.scroll = -40.;
        cx.frame(&mut surface, &mut app);
        assert!(app.viewport.scale() > zoom);

        app.viewport.set_geometry((300., 180.), (800., 9000.));
        app.viewport.reset();
        let tiny_fit = app.viewport.scale();
        app.viewport.zoom_at(10., app.viewport.center());
        app.viewport.zoom_at(0.01, app.viewport.center());
        assert_eq!(app.viewport.scale(), tiny_fit);
    }

    #[test]
    fn mermaid_writes_matching_png_and_static_svg_without_touching_source() {
        let data = "flowchart LR\n A[Read] --> B[Write]\n";
        let rendered = noteboard_render::Renderer::new()
            .render_mermaid_at_scale(data, noteboard_render::Theme::Light, 2.0)
            .unwrap();
        let (w, h) = (rendered.width, rendered.height);
        let rendition = Rendition::rendered(rendered).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("原始 文件.mmd");
        std::fs::write(&source, data).unwrap();
        let png = folder.path().join("导出 PNG");
        output(&rendition, Format::Png, Destination::File(png.clone())).unwrap();
        let decoded = image::open(png.with_extension("png")).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (w, h));
        assert!(output(&rendition, Format::Png, Destination::File(png)).is_err());
        let svg = folder.path().join("导出 SVG.svg");
        output(&rendition, Format::Svg, Destination::File(svg.clone())).unwrap();
        let svg = std::fs::read_to_string(svg).unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("<path"));
        assert!(noteboard_render::rasterize_svg(svg).is_ok());
        assert!(output(&rendition, Format::Svg, Destination::File(source.clone())).is_err());
        assert_eq!(std::fs::read_to_string(source).unwrap(), data);
    }
}
