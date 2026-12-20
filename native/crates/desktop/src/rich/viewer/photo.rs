use super::{Actions, Viewer};
use crate::rich::{RichAction, assets};
use cpui::{Bitmap, Color, CursorIcon, IconName, Rect, Response, Style, Ui};
use std::{path::{Path, PathBuf}, sync::Arc};

const DIALOG: &str = "rich-photo-preview";

pub(in crate::rich) struct Photo {
    local: Option<PathBuf>,
    edit: Option<RichAction>,
    scale: f32,
    offset: (f32, f32),
    drag: Option<(f32, f32)>,
    rotated: Option<Bitmap>,
    turns: u8,
}

impl Viewer {
    pub(in crate::rich) fn show_photo(
        &mut self,
        ui: &mut Ui<'_>,
        actions: &mut Actions,
        document: Option<&Path>,
    ) -> (bool, Option<RichAction>) {
        let photo = self.photo.as_mut().expect("document photo");
        let key = photo.local.as_ref().map(|path| assets::Key::File(path.clone()));
        let preview = key.as_ref().map(|key| assets::request_photo(ui, key.clone()));
        if let Some(assets::Preview::Ready(image)) = &preview
            && !Arc::ptr_eq(image, &self.image)
        {
            self.image = image.clone();
            photo.rotated = None;
            for _ in 0..photo.turns {
                photo.rotated = Some(quarter_turn(photo.rotated.as_ref().unwrap_or(&image.bitmap)));
            }
        }
        let original = ui.theme();
        let mut overlay = original;
        overlay.scrim = Color::hex(0).alpha(0.82);
        overlay.surface = Color::hex(0).alpha(0.);
        overlay.border = overlay.surface;
        overlay.shadow = overlay.surface;
        overlay.radius_lg = 0.;
        let (w, h) = ui.window_size();
        // CPUI reserves 16 px for the dismissible scrim and 1 px for the panel
        // border on each side. Keep both transparent around this lightbox.
        let (width, height) = ((w - 34.).max(1.), (h - 34.).max(1.));
        let mut close = false;
        let mut action = None;
        ui.with_theme(overlay, |ui| {
            ui.dialog(DIALOG)
                .title("图片预览")
                .frame(w, h)
                .children(|ui| {
                    ui.with_theme(original, |ui| {
                        ui.stack()
                            .size(width, height)
                            .overflow_hidden()
                            .children(|ui| {
                                if let Some(assets::Preview::Error(message)) = &preview {
                                    ui.column().size(width, height).center().gap(8).children(|ui| {
                                        ui.text(photo.local.as_deref().and_then(Path::file_name)
                                            .unwrap_or_default().to_string_lossy())
                                            .text_color(Color::hex(0xffffff));
                                        ui.text(message.as_ref()).text_color(Color::hex(0xffffff));
                                        if ui.button("重新加载").small().clicked() {
                                            assets::retry(key.as_ref().expect("local photo key"));
                                            ui.request_repaint();
                                        }
                                        if let Some(path) = &photo.local
                                            && ui.button("在文件夹中显示").small().clicked()
                                            && let Err(error) = assets::reveal_file_location(path)
                                        {
                                            ui.toast(error).danger();
                                        }
                                        close |= ui.button("关闭预览").small().clicked();
                                    });
                                    return;
                                }
                                let rect = photo.rect((w, h), self.image.logical_size);
                                ui.stack()
                                    .size(rect.w, rect.h)
                                    .offset(rect.x, rect.y)
                                    .rounded(4)
                                    .overflow_hidden()
                                    .children(|ui| {
                                        ui.image(
                                            photo.rotated.as_ref().unwrap_or(&self.image.bitmap),
                                        )
                                        .size(rect.w, rect.h)
                                        .alt(&self.title);
                                    });
                                let canvas = ui
                                    .canvas(width, height)
                                    .focusable()
                                    .aria_label("图片预览区域")
                                    .paint(|_| {});
                                ui.focus_on_open(&canvas);
                                close |= photo.input(ui, &canvas, rect);
                                ui.context_menu(&canvas).children(|ui| {
                                    actions.buttons(ui, &self.image, &self.stem, document);
                                });
                                close |= photo.tools(ui, width, &self.image.bitmap, &mut action);
                            });
                    });
                });
        });
        if close {
            ui.close_dialog(DIALOG);
        }
        (!ui.is_dialog_open(DIALOG), action)
    }
}

impl Photo {
    #[cfg(windows)]
    pub(in crate::rich) fn editable(&self) -> bool {
        self.edit.is_some()
    }

    pub(in crate::rich) fn open(
        ui: &mut Ui<'_>,
        local: Option<PathBuf>,
        edit: Option<RichAction>,
    ) -> Self {
        ui.open_dialog(DIALOG);
        Self {
            local,
            edit,
            scale: 1.,
            offset: (0., 0.),
            drag: None,
            rotated: None,
            turns: 0,
        }
    }

    fn rect(&self, (w, h): (f32, f32), (mut iw, mut ih): (f32, f32)) -> Rect {
        if self.turns % 2 == 1 {
            std::mem::swap(&mut iw, &mut ih);
        }
        let fit = (0.90 * w / iw).min(0.85 * h / ih).min(1.);
        let (iw, ih) = (iw * fit * self.scale, ih * fit * self.scale);
        Rect::new(
            (w - 34. - iw) * 0.5 + self.offset.0,
            (h - 34. - ih) * 0.5 + self.offset.1,
            iw,
            ih,
        )
    }

    fn zoom(&mut self, next: f32, anchor: (f32, f32)) {
        let next = next.clamp(0.2, 4.);
        let factor = next / self.scale;
        self.offset.0 = anchor.0 + (self.offset.0 - anchor.0) * factor;
        self.offset.1 = anchor.1 + (self.offset.1 - anchor.1) * factor;
        self.scale = next;
    }

    fn input(&mut self, ui: &mut Ui<'_>, canvas: &Response, image: Rect) -> bool {
        let input = ui.input();
        let bounds = canvas.rect();
        let pointer = input.pointer.map(|(x, y)| (x - bounds.x, y - bounds.y));
        let hit = pointer.is_some_and(|(x, y)| image.contains(x, y));
        let mut changed = false;
        if canvas.hovered() {
            if input.pressed && hit {
                self.drag = pointer;
            }
            if input.command && input.scroll != 0. {
                let (x, y) = pointer.unwrap_or((bounds.w * 0.5, bounds.h * 0.5));
                self.zoom(
                    self.scale * (-input.scroll * 0.004).exp(),
                    (x - bounds.w * 0.5, y - bounds.h * 0.5),
                );
                changed = true;
            } else if input.scroll != 0. || input.scroll_x != 0. {
                self.offset.0 -= input.scroll_x + if input.shift { input.scroll } else { 0. };
                if !input.shift {
                    self.offset.1 -= input.scroll;
                }
                changed = true;
            }
        }
        let outside = canvas.clicked() && !hit && self.drag.is_none();
        if input.cancel || !input.down {
            self.drag = None;
        } else if let (Some(previous), Some(now)) = (self.drag, pointer)
            && now != previous
        {
            self.offset.0 += now.0 - previous.0;
            self.offset.1 += now.1 - previous.1;
            self.drag = Some(now);
            changed = true;
        }
        if self.drag.is_some() {
            ui.set_drag_cursor(CursorIcon::Grabbing);
        } else if canvas.hovered() {
            let photo = Rect::new(bounds.x + image.x, bounds.y + image.y, image.w, image.h);
            if hit {
                ui.set_cursor(CursorIcon::Grab);
                ui.hover_region(canvas, photo);
            } else {
                // Clicking the backdrop closes the lightbox.
                ui.set_cursor(CursorIcon::ZoomOut);
                ui.hover_region(canvas, Rect::default());
            }
        }
        if changed {
            ui.request_repaint();
        }
        outside
    }

    fn tools(
        &mut self,
        ui: &mut Ui<'_>,
        width: f32,
        source: &Bitmap,
        action: &mut Option<RichAction>,
    ) -> bool {
        let count = 4 + usize::from(self.edit.is_some()) + 2 * usize::from(self.local.is_some());
        let bar_width = (112. + 38. * count as f32).min(width);
        let bar = Style::row()
            .w(bar_width)
            .offset((width - bar_width) * 0.5, 0.)
            .items_center()
            .justify_center()
            .gap(10)
            .px(14)
            .py(6)
            .flex_wrap()
            .bg(Color::hex(0x1e293b).alpha(0.9))
            .rounded(24)
            .shadow(24, 8, Color::hex(0).alpha(0.35));
        ui.container(bar).children(|ui| {
            let mut changed = true;
            if tool(ui, "缩小", IconName::ZoomOut) {
                self.scale = (self.scale - 0.2).max(0.2);
            } else {
                changed = false;
            }
            ui.row().w(44).justify_center().children(|ui| {
                ui.text(format!("{:.0}%", self.scale * 100.))
                    .text_color(Color::hex(0xffffff))
                    .text_size(12);
            });
            if tool(ui, "放大", IconName::ZoomIn) {
                self.scale = (self.scale + 0.2).min(4.);
                changed = true;
            }
            if tool(ui, "顺时针旋转 90°", IconName::Redo) {
                self.turns = (self.turns + 1) % 4;
                self.rotated = if self.turns == 0 {
                    None
                } else {
                    Some(quarter_turn(self.rotated.as_ref().unwrap_or(source)))
                };
                changed = true;
            }
            if tool(ui, "还原 100%", IconName::Expand) {
                self.scale = 1.;
                self.offset = (0., 0.);
                self.turns = 0;
                self.rotated = None;
                changed = true;
            }
            if changed {
                ui.request_repaint();
            }
            if self.edit.is_some() && tool(ui, "编辑图片", IconName::Edit) {
                *action = self.edit.take();
                return true;
            }
            if let Some(path) = &self.local {
                if tool(ui, "在独立图片标签页中打开", IconName::ExternalLink) {
                    match reqwest::Url::from_file_path(path) {
                        Ok(url) => {
                            *action = Some(RichAction::FollowLink(url.into()));
                            return true;
                        }
                        Err(_) => {
                            ui.toast("无法解析图片路径").danger();
                        }
                    }
                }
                if tool(ui, "在文件夹中显示原图", IconName::FolderOpen)
                    && let Err(error) = crate::platform::reveal_external(path)
                {
                    ui.toast(error).danger();
                }
            }
            tool(ui, "关闭预览", IconName::Close)
        })
    }
}

fn tool(ui: &mut Ui<'_>, label: &str, icon: IconName) -> bool {
    let close = icon == IconName::Close;
    let color = Color::hex(if close { 0xf87171 } else { 0xffffff });
    let white = Color::hex(0xffffff);
    ui.button(label)
        .ghost()
        .icon(icon)
        .icon_only()
        .w(if close { 30. } else { 28. })
        .metrics(
            if close { 26. } else { 24. },
            0.,
            4.,
            12.,
            if close { 18. } else { 16. },
        )
        .colors(
            white.alpha(0.),
            white.alpha(0.13),
            white.alpha(0.21),
            color,
            color,
        )
        .tooltip(label)
        .clicked()
}

fn quarter_turn(source: &Bitmap) -> Bitmap {
    let (w, h) = source.size();
    let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, source.rgba())
        .expect("validated RGBA bitmap");
    Bitmap::from_rgba(h, w, image::imageops::rotate90(&pixels).into_raw())
        .expect("rotating a bitmap preserves its pixel count")
}
