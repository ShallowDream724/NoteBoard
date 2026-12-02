use cpui::{Bitmap, CursorIcon, Rect, Response, Style, Ui};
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
}

#[derive(Clone, Copy)]
struct Viewport {
    area: (f32, f32),
    image: (f32, f32),
    focus: (f32, f32),
    zoom: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            area: (1., 1.),
            image: (1., 1.),
            focus: (0.5, 0.5),
            zoom: 1.,
        }
    }
}

impl Viewport {
    fn scale(self) -> f32 {
        (self.area.0 / self.image.0)
            .min(self.area.1 / self.image.1)
            .min(1.)
            * self.zoom
    }

    fn rect(self) -> Rect {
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

    fn zoom_at(&mut self, factor: f32, (x, y): (f32, f32)) {
        let old = self.rect();
        let point = ((x - old.x) / old.w, (y - old.y) / old.h);
        self.zoom = (self.zoom * factor).clamp(0.125, 8.);
        let new = self.rect();
        self.focus = (
            point.0 - (x - self.area.0 / 2.) / new.w,
            point.1 - (y - self.area.1 / 2.) / new.h,
        );
        self.clamp_focus();
    }

    fn pan(&mut self, dx: f32, dy: f32) {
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

    fn center(self) -> (f32, f32) {
        (self.area.0 / 2., self.area.1 / 2.)
    }

    fn reset(&mut self) {
        self.zoom = 1.;
        self.focus = (0.5, 0.5);
    }
}

impl ImageView {
    pub(super) fn loaded(&self) -> bool {
        self.bitmap.is_some() && self.error.is_none()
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
        self.drag = None;
    }

    fn restart(&mut self) {
        self.reader = None;
        self.error = None;
        self.finished = false;
    }

    pub(super) fn ui(&mut self, ui: &mut Ui<'_>, path: &Path, width: f32, height: f32) {
        self.poll(ui, path);
        if let Some(error) = &self.error {
            ui.text(error);
            return;
        }
        let Some(bitmap) = self.bitmap.as_ref() else {
            ui.text("正在读取图片…").muted();
            return;
        };
        let (w, h) = bitmap.size();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.viewport.image = (w as f32, h as f32);
        self.viewport.area = (width.max(1.), height.max(1.));
        let rect = self.viewport.rect();
        let canvas = ui
            .container(Style::stack().size(width, height).overflow_hidden())
            .children(|ui| {
                ui.image(bitmap)
                    .alt(&name)
                    .size(rect.w, rect.h)
                    .offset(rect.x, rect.y);
                ui.canvas(width, height)
                    .focusable()
                    .aria_label(&name)
                    .paint(|_| {})
            });
        if self.input(ui, canvas) {
            ui.request_repaint();
        }
        ui.context_menu(&canvas).children(|ui| {
            let changed = if ui.menu_item("向左旋转").clicked() {
                self.turns = (self.turns + 3) % 4;
                true
            } else if ui.menu_item("向右旋转").clicked() {
                self.turns = (self.turns + 1) % 4;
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
        if view.hovered() {
            if input.command && input.scroll != 0. {
                let anchor = pointer.map_or(self.viewport.center(), |(x, y)| {
                    (x - view.rect().x, y - view.rect().y)
                });
                self.viewport
                    .zoom_at((-input.scroll * 0.0035).exp(), anchor);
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
        let rect = self.viewport.rect();
        let overflow = rect.w > self.viewport.area.0 || rect.h > self.viewport.area.1;
        if self.drag.is_some() && overflow {
            ui.set_cursor(CursorIcon::Grabbing);
        } else if view.hovered() && overflow {
            ui.set_cursor(CursorIcon::Grab);
        }
        changed
    }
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
        assert_eq!((fitted.x, fitted.y), (0., 0.));
    }
}
