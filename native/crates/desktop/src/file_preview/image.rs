use cpui::{
    Bitmap, ButtonVariant, Color, CursorIcon, IconName, Rect, Response, Shortcut, Style, Ui,
};
use noteboard_preview::image_stream::ImageReader;
use std::{path::Path, sync::mpsc::TryRecvError};

#[derive(Default)]
pub(super) struct ImageView {
    reader: Option<ImageReader>,
    bitmap: Option<Bitmap>,
    error: Option<String>,
    finished: bool,
    turns: u8,
    flip_x: bool,
    flip_y: bool,
    viewport: Viewport,
    drag: Option<(f32, f32)>,
    background: Background,
    checkerboard: Option<Bitmap>,
    #[cfg(windows)]
    copy: ImageCopy,
    #[cfg(windows)]
    source_size: Option<(u32, u32)>,
}

#[derive(Clone, Copy, Default)]
enum Background {
    #[default]
    Checkerboard,
    Dark,
    Light,
    Black,
}

impl Background {
    fn cycle(&mut self) {
        *self = match self {
            Self::Checkerboard => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::Black,
            Self::Black => Self::Checkerboard,
        };
    }

    fn color(self, theme: Color) -> Color {
        match self {
            Self::Checkerboard => theme,
            Self::Dark => Color::hex(0x18181b),
            Self::Light => Color::hex(0xf4f4f5),
            Self::Black => Color::hex(0x000000),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Checkerboard => "棋盘格",
            Self::Dark => "深色",
            Self::Light => "浅色",
            Self::Black => "黑色",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Viewport {
    area: (f32, f32),
    image: (f32, f32),
    focus: (f32, f32),
    zoom: Option<f32>,
    fit_inset: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            area: (1., 1.),
            image: (1., 1.),
            focus: (0.5, 0.5),
            zoom: None,
            fit_inset: 24.,
        }
    }
}

impl Viewport {
    pub(crate) fn with_fit_inset(fit_inset: f32) -> Self {
        Self {
            fit_inset,
            ..Self::default()
        }
    }

    pub(crate) fn set_geometry(&mut self, area: (f32, f32), image: (f32, f32)) {
        self.area = area;
        self.image = image;
    }

    pub(crate) fn scale(self) -> f32 {
        self.zoom.unwrap_or_else(|| self.fit_scale())
    }

    fn fit_scale(self) -> f32 {
        let fit_width = (self.area.0 - 2. * self.fit_inset).max(1.);
        let fit_height = (self.area.1 - 2. * self.fit_inset).max(1.);
        (fit_width / self.image.0)
            .min(fit_height / self.image.1)
            .min(1.)
    }

    pub(crate) fn rect(self) -> Rect {
        let scale = self.scale();
        let w = self.image.0 * scale;
        let h = self.image.1 * scale;
        let start = |area: f32, dim: f32, focus: f32| {
            if dim <= area {
                (area - dim) / 2.
            } else {
                (area / 2. - dim * focus).clamp(area - dim, 0.)
            }
        };
        Rect::new(
            start(self.area.0, w, self.focus.0),
            start(self.area.1, h, self.focus.1),
            w,
            h,
        )
    }

    pub(crate) fn pan_cursor(self, ui: &mut Ui<'_>, hovered: bool, dragging: bool) {
        if self.can_pan() {
            if dragging {
                ui.set_drag_cursor(CursorIcon::Grabbing);
            } else if hovered {
                ui.set_cursor(CursorIcon::Grab);
            }
        }
    }

    pub(crate) fn can_pan(self) -> bool {
        let rect = self.rect();
        rect.w > self.area.0 || rect.h > self.area.1
    }

    pub(crate) fn zoom_at(&mut self, factor: f32, (x, y): (f32, f32)) {
        let old = self.rect();
        let point = ((x - old.x) / old.w, (y - old.y) / old.h);
        let scale = self.scale();
        self.zoom = Some((scale * factor).clamp(self.fit_scale().min(0.05), 20.));
        let new = self.rect();
        self.focus = (
            point.0 - (x - self.area.0 / 2.) / new.w,
            point.1 - (y - self.area.1 / 2.) / new.h,
        );
        self.clamp_focus();
    }

    pub(crate) fn pan(&mut self, dx: f32, dy: f32) {
        let fitted = self.rect();
        self.focus = (
            (self.area.0 / 2. - fitted.x - dx) / fitted.w,
            (self.area.1 / 2. - fitted.y - dy) / fitted.h,
        );
        self.clamp_focus();
    }

    fn clamp_focus(&mut self) {
        let fitted = self.rect();
        self.focus = (
            (self.area.0 / 2. - fitted.x) / fitted.w,
            (self.area.1 / 2. - fitted.y) / fitted.h,
        );
    }

    pub(crate) fn center(self) -> (f32, f32) {
        (self.area.0 / 2., self.area.1 / 2.)
    }

    pub(crate) fn reset(&mut self) {
        self.zoom = None;
        self.focus = (0.5, 0.5);
    }

    fn actual_size(&mut self) {
        self.zoom = Some(1.);
        self.focus = (0.5, 0.5);
    }
}

impl ImageView {
    #[cfg(windows)]
    pub(super) fn loaded(&self) -> bool {
        self.bitmap.is_some() && self.error.is_none()
    }

    #[cfg(windows)]
    pub(super) fn frame(&self) -> Option<Bitmap> {
        self.bitmap.clone()
    }

    pub(super) fn status(&self, format: &str) -> String {
        self.bitmap.as_ref().map_or_else(
            || format.to_owned(),
            |bitmap| {
                let (w, h) = bitmap.size();
                format!(
                    "{w} × {h} px　{:.2}:1　{:.0}%　{format}",
                    w as f32 / h as f32,
                    self.viewport.scale() * 100.
                )
            },
        )
    }

    pub(super) fn zoom_by(&mut self, factor: f32) {
        self.viewport.zoom_at(factor, self.viewport.center());
    }

    pub(super) fn reset_zoom(&mut self) {
        self.viewport.reset();
    }

    pub(super) fn suspend(&mut self) {
        self.restart();
        self.bitmap = None;
        self.checkerboard = None;
        self.drag = None;
    }

    fn restart(&mut self) {
        self.reader = None;
        self.error = None;
        self.finished = false;
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui<'_>,
        path: &Path,
        width: f32,
        height: f32,
        edit: Option<bool>,
    ) -> bool {
        self.poll(ui, path);
        if let Some(error) = &self.error {
            ui.text(error);
            return false;
        }
        let Some(bitmap) = self.bitmap.clone() else {
            ui.text("正在读取图片…").muted();
            return false;
        };
        let (w, h) = bitmap.size();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.viewport.image = (w as f32, h as f32);
        self.viewport.area = (width.max(1.), height.max(1.));
        let rect = self.viewport.rect();
        self.prepare_checkerboard(width, height);
        #[cfg(windows)]
        self.copy.poll();
        let background = self.background.color(ui.theme().background);
        let (canvas, editing) = ui
            .container(
                Style::stack()
                    .size(width, height)
                    .bg(background)
                    .overflow_hidden(),
            )
            .children(|ui| {
                if let Some(checkerboard) = &self.checkerboard
                    && matches!(self.background, Background::Checkerboard)
                {
                    ui.image(checkerboard).size(width, height);
                }
                ui.image(&bitmap)
                    .alt(&name)
                    .size(rect.w, rect.h)
                    .offset(rect.x, rect.y);
                let canvas = ui
                    .canvas(width, height)
                    .focusable()
                    .aria_label(&name)
                    .paint(|_| {});
                let editing = self.tools(ui, path, width, edit);
                (canvas, editing)
            });
        if self.input(ui, canvas) {
            ui.request_repaint();
        }
        ui.context_menu(&canvas).children(|ui| {
            let changed = if ui.menu_item("向左旋转").clicked() {
                self.rotate(3);
                true
            } else if ui.menu_item("向右旋转").clicked() {
                self.rotate(1);
                true
            } else if ui.menu_item("水平镜像").clicked() {
                self.flip_x = !self.flip_x;
                true
            } else if ui.menu_item("垂直镜像").clicked() {
                self.flip_y = !self.flip_y;
                true
            } else {
                false
            };
            if changed {
                self.restart();
                ui.request_repaint();
            }
            if ui.menu_item("适应窗口").clicked() {
                self.reset_zoom();
                ui.request_repaint();
            }
        });
        editing
    }

    fn prepare_checkerboard(&mut self, width: f32, height: f32) {
        if !matches!(self.background, Background::Checkerboard) {
            return;
        }
        // One cached, half-resolution tile layer keeps animation frames from
        // rebuilding a checker for every visible square.
        let (wide, high) = ((width * 0.5).ceil() as u32, (height * 0.5).ceil() as u32);
        if self
            .checkerboard
            .as_ref()
            .is_some_and(|bitmap| bitmap.size() == (wide, high))
        {
            return;
        }
        let mut pixels = vec![0_u8; wide as usize * high as usize * 4];
        for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            if (index % wide as usize / 4 + index / wide as usize / 4) % 2 == 1 {
                pixel.copy_from_slice(&[128, 128, 128, 31]);
            }
        }
        self.checkerboard = Bitmap::from_rgba(wide, high, pixels);
    }

    fn rotate(&mut self, turns: u8) {
        self.turns = (self.turns + turns) % 4;
        std::mem::swap(&mut self.flip_x, &mut self.flip_y);
    }

    fn tools(&mut self, ui: &mut Ui<'_>, _path: &Path, width: f32, edit: Option<bool>) -> bool {
        let toolbar_width = (width - 12.).clamp(1., if edit.is_some() { 355. } else { 327. });
        let theme = ui.theme();
        let style = Style::row()
            .w(toolbar_width)
            .offset((width - toolbar_width) * 0.5, 14)
            .px(6)
            .py(4)
            .gap(2)
            .flex_wrap()
            .justify_center()
            .items_center()
            .bg(theme.background)
            .border(1, theme.border)
            .rounded(8)
            .shadow(7, 2, Color::hex(0x000000).alpha(0.16));
        ui.container(style).children(|ui| {
            let icon = |ui: &mut Ui<'_>, name, label| {
                ui.button(label)
                    .icon(name)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip(label)
                    .clicked()
            };
            let mirror = |ui: &mut Ui<'_>, name, label, active| {
                let variant = if active {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Ghost
                };
                ui.button(label)
                    .icon(name)
                    .icon_only()
                    .variant(variant)
                    .small()
                    .tooltip(label)
                    .clicked()
            };
            if icon(ui, IconName::Minus, "缩小") {
                self.zoom_by(0.8);
                ui.request_repaint();
            }
            if ui
                .button(format!("{:.0}%", self.viewport.scale() * 100.))
                .aria_label("重置为 100%")
                .small()
                .ghost()
                .tooltip("重置为 100% 实际大小")
                .clicked()
            {
                self.viewport.actual_size();
                ui.request_repaint();
            }
            if icon(ui, IconName::Plus, "放大") {
                self.zoom_by(1.25);
                ui.request_repaint();
            }
            if icon(ui, IconName::Expand, "自适应窗口") {
                self.reset_zoom();
                ui.request_repaint();
            }
            let mut changed = false;
            if icon(ui, IconName::RotateCcw, "逆时针旋转 90°") {
                self.rotate(3);
                changed = true;
            }
            if icon(ui, IconName::Redo, "顺时针旋转 90°") {
                self.rotate(1);
                changed = true;
            }
            if mirror(ui, IconName::ArrowLeftRight, "水平翻转", self.flip_x) {
                self.flip_x = !self.flip_x;
                changed = true;
            }
            if mirror(ui, IconName::ChevronUpDown, "垂直翻转", self.flip_y) {
                self.flip_y = !self.flip_y;
                changed = true;
            }
            if changed {
                self.restart();
                ui.request_repaint();
            }
            if ui
                .button("切换背景")
                .icon(IconName::Table)
                .icon_only()
                .ghost()
                .small()
                .tooltip(format!("切换背景 · {}", self.background.label()))
                .clicked()
            {
                self.background.cycle();
                ui.request_repaint();
            }
            let editing = edit.is_some_and(|enabled| {
                ui.button("编辑图片")
                    .icon(IconName::PenTool)
                    .icon_only()
                    .ghost()
                    .small()
                    .tooltip("编辑图片")
                    .disabled(!enabled)
                    .clicked()
            });
            #[cfg(windows)]
            if let Some(size) = self.source_size {
                self.copy.button(ui, _path, size);
            }
            editing
        })
    }

    fn poll(&mut self, ui: &Ui<'_>, path: &Path) {
        if self.reader.is_none() && !self.finished && self.error.is_none() {
            let waker = ui.waker();
            match ImageReader::open_transformed(
                path.to_path_buf(),
                self.turns,
                self.flip_x,
                self.flip_y,
                move || waker.wake(),
            ) {
                Ok(reader) => self.reader = Some(reader),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if let Some(reader) = &self.reader {
            match reader.poll() {
                Ok(Ok(pixels)) => {
                    #[cfg(windows)]
                    {
                        self.source_size = Some(if self.turns % 2 == 0 {
                            (pixels.width, pixels.height)
                        } else {
                            (pixels.height, pixels.width)
                        });
                    }
                    self.bitmap = Bitmap::from_rgba(pixels.width, pixels.height, pixels.rgba)
                }
                Ok(Err(error)) => self.error = Some(error.to_string()),
                Err(TryRecvError::Disconnected) => {
                    self.reader = None;
                    self.finished = true;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    fn input(&mut self, ui: &mut Ui<'_>, view: Response) -> bool {
        let input = ui.input();
        let pointer = input.pointer;
        let mut changed = false;
        let anchor = pointer.map_or(self.viewport.center(), |(x, y)| {
            (x - view.rect().x, y - view.rect().y)
        });
        if view.focused() {
            if ui.shortcut_pressed(Shortcut::command('0')) {
                self.viewport.reset();
                changed = true;
            } else if ui.shortcut_pressed(Shortcut::command('='))
                || ui.shortcut_pressed(Shortcut::command('+'))
                || ui.shortcut_pressed(Shortcut::command('=').shift())
            {
                self.viewport.zoom_at(1.25, anchor);
                changed = true;
            } else if ui.shortcut_pressed(Shortcut::command('-')) {
                self.viewport.zoom_at(0.8, anchor);
                changed = true;
            }
        }
        if view.hovered() {
            if input.scroll != 0. && !input.shift {
                let sensitivity = if input.command { 0.008 } else { 0.0015 };
                self.viewport
                    .zoom_at((-input.scroll * sensitivity).exp(), anchor);
                changed = true;
            } else if input.scroll != 0. || input.scroll_x != 0. {
                let dx = input.scroll_x + if input.shift { input.scroll } else { 0. };
                let dy = if input.shift { 0. } else { input.scroll };
                self.viewport.pan(-dx, -dy);
                changed = true;
            }
            if input.pressed {
                self.drag = pointer;
            }
        }
        if input.cancel || !input.down {
            self.drag = None;
        } else if let (Some(previous), Some(now)) = (self.drag, pointer) {
            if now != previous {
                self.viewport.pan(now.0 - previous.0, now.1 - previous.1);
                self.drag = Some(now);
                changed = true;
            }
        }
        if view.double_clicked() {
            self.viewport.reset();
            changed = true;
        }
        self.viewport
            .pan_cursor(ui, view.hovered(), self.drag.is_some());
        changed
    }
}

#[cfg(windows)]
#[derive(Default)]
struct ImageCopy {
    pending: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    result: Option<Result<(), String>>,
}

#[cfg(windows)]
impl ImageCopy {
    fn button(&mut self, ui: &mut Ui<'_>, path: &Path, size: (u32, u32)) {
        let (icon, tooltip) = match &self.result {
            Some(Ok(())) => (IconName::Check, "图片已复制到剪贴板".into()),
            Some(Err(error)) => (IconName::Copy, format!("复制图片失败：{error}")),
            None if self.pending.is_some() => (IconName::Copy, "正在复制图片…".into()),
            None => (IconName::Copy, "复制原图到剪贴板".into()),
        };
        let clicked = ui
            .button("复制图片")
            .icon(icon)
            .icon_only()
            .ghost()
            .small()
            .tooltip(&tooltip)
            .disabled(self.pending.is_some())
            .clicked();
        if clicked {
            self.start(ui, path, size);
            ui.request_repaint();
        }
    }

    fn start(&mut self, ui: &Ui<'_>, path: &Path, size: (u32, u32)) {
        let Some(owner) = crate::platform::window_handle() else {
            self.result = Some(Err("无法取得剪贴板窗口句柄".into()));
            return;
        };
        self.result = None;
        let path = path.to_owned();
        let waker = ui.waker();
        let (send, recv) = std::sync::mpsc::channel();
        match std::thread::Builder::new()
            .name("NoteBoard copy image".into())
            .spawn(move || {
                // Decode the source on demand. Rotated and mirrored frames only belong to the viewer.
                let result = copy_original_bitmap(&path, owner as usize, size);
                if send.send(result).is_ok() {
                    waker.wake();
                }
            }) {
            Ok(_) => self.pending = Some(recv),
            Err(error) => self.result = Some(Err(error.to_string())),
        }
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else { return };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("图片复制中断".into()),
        };
        self.pending = None;
        self.result = Some(result);
    }
}

#[cfg(windows)]
fn copy_original_bitmap(path: &Path, owner: usize, size: (u32, u32)) -> Result<(), String> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let pixels = noteboard_preview::load_image(path).map_err(|error| error.to_string())?;
    if (pixels.width, pixels.height) != size {
        return Err("图片已变化，请重新打开后复制".into());
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            &pixels.rgba,
            pixels.width,
            pixels.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    noteboard_workspace::win_clipboard::write_bitmap(
        owner,
        &png,
        pixels.width,
        pixels.height,
        &pixels.rgba,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_pointer_on_same_pixel_and_fit_restores_center() {
        let mut viewport = Viewport {
            area: (400., 300.),
            image: (1000., 750.),
            ..Viewport::default()
        };
        let old = viewport.rect();
        viewport.zoom_at(2., (120., 80.));
        let new = viewport.rect();
        assert_eq!((120. - old.x) / old.w, (120. - new.x) / new.w);
        assert_eq!((80. - old.y) / old.h, (80. - new.y) / new.h);
        viewport.pan(-1000., 1000.);
        assert_eq!(viewport.rect().x, viewport.area.0 - viewport.rect().w);
        assert_eq!(viewport.rect().y, 0.);
        viewport.reset();
        let fitted = viewport.rect();
        assert_eq!((fitted.x, fitted.y), (32., 24.));
        viewport.actual_size();
        assert_eq!(viewport.scale(), 1.);
    }

    #[test]
    fn floating_image_controls_keep_full_canvas_and_leave_source_bytes_alone() {
        use cpui::{App, Context, Offscreen};
        use std::{
            path::PathBuf,
            time::{Duration, Instant},
        };

        struct Viewer {
            image: ImageView,
            path: PathBuf,
        }
        impl App for Viewer {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.image.ui(ui, &self.path, 420., 300., Some(true));
            }
        }
        fn control(ctx: &Context, label: &str) -> (f32, f32) {
            let snapshot = ctx.accessibility();
            let bounds = snapshot
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing image control {label}"));
            (
                ((bounds.x0 + bounds.x1) * 0.5) as f32,
                ((bounds.y0 + bounds.y1) * 0.5) as f32,
            )
        }
        fn click(
            ctx: &mut Context,
            screen: &mut Offscreen,
            viewer: &mut Viewer,
            point: (f32, f32),
        ) {
            ctx.input.pointer = Some(point);
            ctx.input.pressed = true;
            ctx.input.down = true;
            ctx.frame(screen, viewer);
            ctx.input.down = false;
            ctx.input.released = true;
            ctx.frame(screen, viewer);
            ctx.frame(screen, viewer);
        }

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("viewer.png");
        image::RgbaImage::from_pixel(480, 200, image::Rgba([40, 80, 120, 130]))
            .save(&path)
            .unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut viewer = Viewer {
            image: ImageView::default(),
            path,
        };
        let mut ctx = Context::new(crate::palette::ThemeName::ChenGuang.theme());
        let mut screen = Offscreen::new(420., 300., 1.).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        while viewer.image.bitmap.is_none() {
            assert!(Instant::now() < deadline);
            ctx.frame(&mut screen, &mut viewer);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(viewer.image.viewport.area, (420., 300.));
        let fit = viewer.image.viewport.scale();
        let canvas_point = (200., 200.);
        ctx.input.pointer = Some(canvas_point);
        assert_eq!(ctx.frame(&mut screen, &mut viewer).cursor, CursorIcon::Default);
        let edit = control(&ctx, "编辑图片");
        let decrease = control(&ctx, "缩小");
        assert!(edit.1 < 64. && decrease.1 < 64. && decrease.0 > 24.);
        let actual = control(&ctx, "重置为 100%");
        click(&mut ctx, &mut screen, &mut viewer, actual);
        assert_eq!(viewer.image.viewport.scale(), 1.);
        ctx.input.pointer = Some(canvas_point);
        assert_eq!(ctx.frame(&mut screen, &mut viewer).cursor, CursorIcon::Grab);
        click(&mut ctx, &mut screen, &mut viewer, canvas_point);
        ctx.input.shortcuts.push(Shortcut::command('0'));
        ctx.frame(&mut screen, &mut viewer);
        assert_eq!(viewer.image.viewport.scale(), fit);
        for expected in ["深色", "浅色", "黑色", "棋盘格"] {
            let background = control(&ctx, "切换背景");
            click(&mut ctx, &mut screen, &mut viewer, background);
            assert_eq!(viewer.image.background.label(), expected);
        }
        let rotate = control(&ctx, "顺时针旋转 90°");
        click(&mut ctx, &mut screen, &mut viewer, rotate);
        while viewer.image.viewport.image != (200., 480.) {
            assert!(Instant::now() < deadline);
            ctx.frame(&mut screen, &mut viewer);
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(std::fs::read(&viewer.path).unwrap(), original);
    }
}
