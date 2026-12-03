use super::{
    Draw, Form, RichAction, aligned, assets, attr, authored_width, children, editing, kind, viewer,
};
use crate::palette::Palette;
use cpui::{Color, CursorIcon, IconName, Key, Rect, Response, Ui};
use noteboard_document::{Block, SemanticAnchor};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const GRID_GAP: f32 = 12.0;
const MAX_COLUMNS: usize = 32;
const MAX_CELLS: usize = 1024;
const MAX_SLIDE_HEIGHT: f32 = 440.0;
const WHEEL_SETTLE: Duration = Duration::from_millis(140);
const WIDTHS: [&str; 4] = ["100%", "75%", "50%", "25%"];
const ALIGNMENTS: [(&str, &str, IconName); 3] = [
    ("left", "居左对齐", IconName::AlignLeft),
    ("center", "居中对齐", IconName::AlignCenter),
    ("right", "居右对齐", IconName::AlignRight),
];

#[derive(Clone, Copy, Default)]
struct Resize {
    start: f32,
    original: u16,
    percent: u16,
}

#[derive(Clone, Copy, Default)]
struct CarouselTrack {
    /// The offset in page widths so a resize retains the same reading position.
    position: f32,
    target: usize,
    motion: Option<(Instant, f32)>,
    wheel_deadline: Option<Instant>,
}

impl CarouselTrack {
    fn show(&mut self, target: usize, now: Instant, duration: Duration) {
        self.target = target;
        self.wheel_deadline = None;
        if duration.is_zero() || self.position == target as f32 {
            self.position = target as f32;
            self.motion = None;
        } else {
            self.motion = Some((now, self.position));
        }
    }

    fn advance(&mut self, last: usize, now: Instant, duration: Duration) {
        self.target = self.target.min(last);
        self.position = self.position.clamp(0., last as f32);
        if self.wheel_deadline.is_some_and(|deadline| now >= deadline) {
            self.show(self.target, now, duration);
        }
        if let Some((start, from)) = self.motion {
            let from = from.clamp(0., last as f32);
            let progress = if duration.is_zero() {
                1.
            } else {
                (now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32())
                    .min(1.)
            };
            let t = 1. - (1. - progress).powi(3);
            self.position = from + (self.target as f32 - from) * t;
            if progress >= 1. {
                self.motion = None;
            }
        }
    }

    fn pan(&mut self, amount: f32, last: usize, now: Instant) {
        self.motion = None;
        self.position = (self.position + amount).clamp(0., last as f32);
        self.target = self.position.round() as usize;
        self.wheel_deadline = Some(now + WHEEL_SETTLE);
    }

    fn visible(self) -> std::ops::RangeInclusive<usize> {
        self.position.floor() as usize..=self.position.ceil() as usize
    }
}

impl Draw<'_, '_> {
    pub(super) fn photo(&mut self, ui: &mut Ui<'_>, node: &Value) {
        let available = ui.available_width().max(1.0);
        let authored = node["attrs"]["width"].as_f64().map_or_else(
            || authored_width(attr(node, "width"), available),
            |width| (width as f32).clamp(1.0, available),
        );
        let resizing = ui.local("photo-resize", || None::<Resize>);
        let width = resizing.map_or(authored, |width| {
            available * f32::from(width.percent) / 100.
        });
        let handle = aligned(ui.column().w(width).gap(6), attr(node, "align")).children(|ui| {
            let (frame, handle) =
                self.photo_frame(ui, node, width, None, true, resizing.is_some(), None);
            self.mount_handle_anchor(super::block_handle_view::Anchor::block(frame.rect()));
            self.caption(ui, node);
            handle
        });
        if let Some(handle) = handle {
            self.resize_image(ui, &handle, resizing, width, available);
        } else if resizing.is_some() {
            ui.local_mut("photo-resize", || None::<Resize>, |value| *value = None);
        }
    }

    pub(super) fn collection(&mut self, ui: &mut Ui<'_>, node: &Value, depth: usize) {
        let slots = children(node);
        if slots.is_empty() {
            return;
        }
        let carousel = attr(node, "layout") == "carousel";
        let available = ui.available_width().max(1.0);
        let width = authored_width(attr(node, "width"), available);
        let alignment = if carousel {
            "center"
        } else {
            attr(node, "align")
        };
        let columns = grid_columns(node);
        let rows = slots.len().div_ceil(columns);
        let open = ui.local("image-collection-controls", || false);
        let footer_gap = if carousel { 8 } else { 6 };
        let (_, surface) = aligned(ui.column().w(width).gap(footer_gap), alignment)
            .children_with_response(|ui| {
                if carousel {
                    self.carousel(ui, node, width, depth, open);
                } else {
                    let gap = GRID_GAP.min((width - columns as f32).max(0.) / columns as f32);
                    let cell_width =
                        ((width - gap * columns.saturating_sub(1) as f32) / columns as f32).max(1.);
                    let mut focus = ui.local("grid-pending-focus", || None::<usize>);
                    ui.grid_cols(columns as u32)
                        .w_fill()
                        .gap(gap)
                        .children(|ui| {
                            for (i, slot) in slots.iter().enumerate() {
                                ui.key(i, |ui| {
                                    self.at_child(i, |draw| {
                                        let response = draw.image_slot(
                                            ui,
                                            slot,
                                            cell_width,
                                            None,
                                            depth,
                                            Some(node),
                                        );
                                        if focus == Some(i) {
                                            ui.focus(&response);
                                            focus = None;
                                        }
                                        if response.focused() {
                                            focus =
                                                grid_move(ui, &response, i, columns, slots.len())
                                                    .or(focus);
                                        }
                                    })
                                });
                            }
                        });
                    let previous = ui.local("grid-pending-focus", || None::<usize>);
                    if previous != focus {
                        ui.local_mut(
                            "grid-pending-focus",
                            || None::<usize>,
                            |value| *value = focus,
                        );
                        ui.request_repaint();
                    }
                    if !self.content.read_only {
                        ui.row()
                            .w_fill()
                            .h(32)
                            .justify_center()
                            .items_center()
                            .gap(10)
                            .children(|ui| {
                                if open
                                    && ui
                                        .button("+ 加列")
                                        .small()
                                        .ghost()
                                        .disabled(
                                            columns >= MAX_COLUMNS
                                                || (columns + 1) * rows > MAX_CELLS,
                                        )
                                        .tooltip("在右侧加一列")
                                        .clicked()
                                {
                                    self.resize_grid(columns + 1, rows);
                                }
                                if open
                                    && ui
                                        .button("+ 加行")
                                        .small()
                                        .ghost()
                                        .disabled(columns * (rows + 1) > MAX_CELLS)
                                        .tooltip("在下方加一行")
                                        .clicked()
                                {
                                    self.resize_grid(columns, rows + 1);
                                }
                            });
                    }
                }
                self.caption(ui, node);
            });
        self.mount_handle_anchor(super::block_handle_view::Anchor::block(surface.rect()));
        let hovered = ui
            .input()
            .pointer
            .is_some_and(|(x, y)| surface.rect().contains(x, y));
        if hovered != open {
            ui.local_mut(
                "image-collection-controls",
                || false,
                |visible| *visible = hovered,
            );
            ui.request_repaint();
        }
        if !self.content.read_only {
            ui.context_menu(&surface)
                .children(|ui| self.collection_menu(ui, node));
        }
    }

    fn carousel(&mut self, ui: &mut Ui<'_>, node: &Value, width: f32, depth: usize, open: bool) {
        let slots = children(node);
        let count = slots.len();
        let last = count - 1;
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let duration = Duration::from_secs_f32(ui.theme().motion.max(0.) * 2.25);
        let mut track = ui.local("carousel-track", CarouselTrack::default);
        track.advance(last, now, duration);
        let current = track.target;
        let height = (width * 9. / 16.).min(MAX_SLIDE_HEIGHT);
        let mut next = current;
        let mut selected = None;
        let mut focused = None;
        let (_, viewport) = ui
            .stack()
            .w(width)
            .min_h(height)
            .overflow_hidden()
            .children_with_response(|ui| {
                for index in track.visible() {
                    ui.key(index, |ui| {
                        let offset = (index as f32 - track.position) * width;
                        ui.column().w(width).offset(offset, 0.).children(|ui| {
                            self.at_child(index, |draw| {
                                let response = draw.image_slot(
                                    ui,
                                    &slots[index],
                                    width,
                                    Some(height),
                                    depth,
                                    Some(node),
                                );
                                if response.focused() {
                                    focused = Some(response);
                                }
                                if index == current {
                                    selected = Some(response);
                                }
                            });
                        });
                    });
                }
            });
        for index in [
            Some(current),
            current.checked_sub(1),
            (current < last).then_some(current + 1),
        ]
        .into_iter()
        .flatten()
        {
            if !track.visible().contains(&index)
                && let Some(photo) = children(&slots[index])
                    .iter()
                    .find(|node| kind(node) == "image")
                && let Ok(key) = assets::Key::photo(attr(photo, "src"), self.content.path)
            {
                assets::request(ui, key, true);
            }
        }
        if let Some(response) = focused.as_ref() {
            if ui.key_pressed_on(response, Key::Left) {
                next = current.saturating_sub(1);
            } else if ui.key_pressed_on(response, Key::Right) {
                next = (current + 1).min(last);
            }
        }
        let input = ui.input();
        if !input.command
            && input.scroll_x.abs() > input.scroll.abs()
            && input
                .pointer
                .is_some_and(|(x, y)| viewport.rect().contains(x, y))
        {
            track.pan(input.scroll_x / width, last, now);
            next = track.target;
            ui.request_repaint();
        }
        let palette = self.content.palette;
        ui.stack().w_fill().h(32).children(|ui| {
            let compact = width < 310.;
            let capacity = if compact {
                ((width - 125.) / 24.).floor().max(1.) as usize
            } else {
                9
            };
            let current = track.target;
            let (start, dots) = page_window(current, count, capacity);
            ui.row()
                .self_center()
                .justify_self_center()
                .items_center()
                .gap(10)
                .children(|ui| {
                    if nav_button(ui, "上一张图片", IconName::ChevronLeft, current == 0) {
                        next = current - 1;
                    }
                    ui.row()
                        .h(28)
                        .px(8)
                        .py(2)
                        .items_center()
                        .rounded(14)
                        .bg(palette.bar.mix(palette.ink, 0.05))
                        .children(|ui| {
                            for index in start..start + dots {
                                ui.key(index, |ui| {
                                    if page_dot(ui, index, index == current, palette) {
                                        next = index;
                                    }
                                });
                            }
                            if count > dots {
                                ui.row().pl(7).pr(3).items_center().children(|ui| {
                                    ui.text(format_args!("{} / {count}", current + 1))
                                        .mono()
                                        .text_size(11)
                                        .text_color(palette.muted);
                                });
                            }
                        });
                    if nav_button(
                        ui,
                        "下一张图片",
                        IconName::ChevronRight,
                        current + 1 == count,
                    ) {
                        next = current + 1;
                    }
                });
            if open && !self.content.read_only && width >= 160. && count < MAX_CELLS {
                ui.row().justify_self_end().self_center().children(|ui| {
                    if icon_button(ui, "添加一格", IconName::Plus) {
                        self.append_slide(node);
                        next = count;
                    }
                });
            }
        });
        let refocus = ui.local("carousel-refocus", || false);
        if next != track.target {
            if focused.is_some() {
                ui.local_mut("carousel-refocus", || false, |focus| *focus = true);
            }
            track.show(next, now, duration);
            ui.request_repaint();
        } else if let Some(response) = selected
            && refocus
        {
            ui.focus(&response);
            ui.local_mut("carousel-refocus", || false, |focus| *focus = false);
        }
        ui.local_mut("carousel-track", CarouselTrack::default, |value| {
            *value = track
        });
        if track.motion.is_some() {
            ui.request_repaint();
        } else if let Some(deadline) = track.wheel_deadline {
            ui.request_repaint_after(deadline.saturating_duration_since(now));
        }
    }

    fn image_slot(
        &mut self,
        ui: &mut Ui<'_>,
        slot: &Value,
        width: f32,
        slide_height: Option<f32>,
        depth: usize,
        collection: Option<&Value>,
    ) -> Response {
        let nodes = children(slot);
        let has_image = nodes.iter().any(|node| kind(node) == "image");
        let was_hovered = ui.local("slot-hover", || false);
        let pending_caption = ui.local("pending-image-caption", || None::<usize>);
        let mut focus_caption = false;
        let mut added_caption = None;
        let mut response = None;
        let caption_bottom = if slide_height.is_some()
            && nodes.last().is_some_and(|node| kind(node) == "paragraph")
        {
            6
        } else {
            0
        };
        let content = ui.column().w_fill().gap(6).pb(caption_bottom);
        let (_, surface) = content.children_with_response(|ui| {
            if !has_image {
                let empty = empty_slot(
                    ui,
                    width,
                    slide_height.unwrap_or_else(|| (width * 0.75).max(140.)),
                    self.content.palette,
                    self.content.read_only,
                );
                if !self.content.read_only {
                    self.slot_photo_picker(ui, &empty);
                    ui.context_menu(&empty).children(|ui| {
                        if ui.menu_item("添加图片来源…").icon(IconName::Link).clicked() {
                            self.open_form(
                                ui,
                                Form::image(self.block, self.raw, self.path.clone(), true),
                            );
                        }
                        if let Some(collection) = collection
                            && let Some(index) = self.path.pop()
                        {
                            ui.separator();
                            self.collection_menu(ui, collection);
                            self.path.push(index);
                        }
                    });
                }
                response = Some(empty);
            }
            let mut has_caption = false;
            for (i, node) in nodes.iter().enumerate() {
                ui.key(i, |ui| {
                    self.at_child(i, |draw| match kind(node) {
                        "image" => {
                            response = Some(
                                draw.photo_frame(
                                    ui,
                                    node,
                                    width,
                                    slide_height,
                                    false,
                                    false,
                                    collection,
                                )
                                .0,
                            );
                            draw.caption(ui, node);
                        }
                        "paragraph" => {
                            if pending_caption == Some(i) {
                                draw.editor.set_caret(SemanticAnchor {
                                    block_index: draw.index,
                                    path: draw.path.clone(),
                                    byte_in_value: 0,
                                });
                                focus_caption = true;
                            }
                            draw.image_slot_caption(ui, children(node));
                            has_caption = true;
                        }
                        _ => draw.node(ui, node, depth + 1),
                    })
                });
            }
            if has_image && !has_caption && !self.content.read_only && was_hovered {
                ui.row().w_fill().justify_center().children(|ui| {
                    if ui.button("添加图注").small().ghost().clicked() {
                        self.change_media(|slot| {
                            if let Some(content) = slot["content"].as_array_mut() {
                                content.push(json!({"type": "paragraph"}));
                            }
                        });
                        added_caption = Some(nodes.len());
                    }
                });
            }
        });
        let hovered = ui
            .input()
            .pointer
            .is_some_and(|(x, y)| surface.rect().contains(x, y));
        if was_hovered != hovered {
            ui.local_mut("slot-hover", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        if focus_caption || added_caption.is_some() {
            ui.local_mut(
                "pending-image-caption",
                || None::<usize>,
                |value| {
                    *value = added_caption;
                },
            );
        }
        response.unwrap_or(surface)
    }

    fn photo_frame(
        &mut self,
        ui: &mut Ui<'_>,
        node: &Value,
        width: f32,
        slide_height: Option<f32>,
        single: bool,
        resizing: bool,
        collection: Option<&Value>,
    ) -> (Response, Option<Response>) {
        let palette = self.content.palette;
        let src = attr(node, "src");
        let alt = attr(node, "alt");
        let label = if alt.is_empty() { "图片" } else { alt };
        let key = assets::Key::photo(src, self.content.path);
        let result = key
            .as_ref()
            .map(|key| assets::request(ui, key.clone(), true));
        let ready = match &result {
            Ok(assets::Preview::Ready(image)) => Some(image),
            _ => None,
        };
        let aspect = ready.map(|image| image.logical_size.0 / image.logical_size.1);
        let maximum = if single {
            f32::INFINITY
        } else {
            MAX_SLIDE_HEIGHT
        };
        let height = slide_height
            .unwrap_or_else(|| aspect.map_or(104., |aspect| width / aspect).min(maximum));
        let hover = ui.local("photo-hover", || false);
        let ((target, preview, handle), frame) =
            ui.stack().w(width).h(height).children_with_response(|ui| {
                ui.stack()
                    .size(width, height)
                    .rounded(8)
                    .border(
                        1,
                        if hover {
                            palette.accent.alpha(0.65)
                        } else {
                            palette.border
                        },
                    )
                    .overflow_hidden()
                    .children(|ui| {
                        if let Some(image) = ready {
                            let (w, h) = image.logical_size;
                            let scale = (width / w).min(height / h);
                            ui.column().size(width, height).center().children(|ui| {
                                ui.image(&image.bitmap)
                                    .size(w * scale, h * scale)
                                    .alt(label);
                            });
                        }
                    });
                let target = ui
                    .canvas(width, height)
                    .focusable()
                    .keys(&[
                        Key::Left,
                        Key::Right,
                        Key::Up,
                        Key::Down,
                        Key::Enter,
                        Key::Backspace,
                        Key::Delete,
                    ])
                    .aria_role(if ready.is_some() {
                        cpui::accesskit::Role::Button
                    } else {
                        cpui::accesskit::Role::Group
                    })
                    .aria_label(label)
                    .rounded(8)
                    .paint(|_| {});
                if ready.is_some() && target.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                    ui.tooltip(&target, "点击查看大图");
                }
                if let Some(message) = match &result {
                    Err(message) => Some(**message),
                    Ok(assets::Preview::Error(message)) => Some(message.as_ref()),
                    _ => None,
                } {
                    ui.column()
                        .size(width, height)
                        .center()
                        .gap(5)
                        .rounded(8)
                        .bg(palette.save_error.alpha(0.045))
                        .border(1, palette.save_error.alpha(0.55))
                        .children(|ui| {
                            ui.text("图片加载失败")
                                .text_size(13)
                                .text_color(palette.ink);
                            ui.text(message).text_size(11).text_color(palette.muted);
                            if let Ok(key) = &key
                                && ui.button("重新加载").small().outline().clicked()
                            {
                                assets::retry(key);
                                ui.request_repaint();
                            }
                        });
                } else if ready.is_none() {
                    ui.column()
                        .size(width, height)
                        .center()
                        .rounded(8)
                        .bg(palette.bar)
                        .children(|ui| {
                            ui.text("正在加载…").text_size(12).text_color(palette.muted);
                        });
                }
                let preview = if hover {
                    self.photo_toolbar(ui, node, ready.is_some(), single, width)
                } else {
                    false
                };
                let handle =
                    (single && !self.content.read_only && ready.is_some() && (hover || resizing))
                        .then(|| resize_handle(ui, palette));
                (target, preview, handle)
            });
        let bounds = frame.rect();
        let hovered = ui
            .input()
            .pointer
            .is_some_and(|(x, y)| bounds.contains(x, y));
        if hovered != hover {
            ui.local_mut("photo-hover", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        if let Some(bitmap) = ready
            && (preview || target.clicked() || ui.key_pressed_on(&target, Key::Enter))
        {
            *self.viewer = Some(viewer::Viewer::new(bitmap.clone(), label, "图片"));
            ui.request_repaint();
        }
        if !self.content.read_only {
            if ui.key_pressed_on(&target, Key::Delete) || ui.key_pressed_on(&target, Key::Backspace)
            {
                self.remove_photo();
            }
            ui.context_menu(&target).children(|ui| {
                self.photo_menu(ui, node, ready.is_some(), single);
                if let Some(collection) = collection {
                    let slot_path = self.path.split_off(self.path.len().saturating_sub(2));
                    ui.separator();
                    self.collection_menu(ui, collection);
                    self.path.extend(slot_path);
                }
            });
        }
        (target, handle)
    }

    fn photo_toolbar(
        &mut self,
        ui: &mut Ui<'_>,
        node: &Value,
        ready: bool,
        single: bool,
        width: f32,
    ) -> bool {
        let palette = self.content.palette;
        let show_presets = single && width >= 305.;
        ui.row()
            .self_start()
            .justify_self_end()
            .offset(-8, 8)
            .px(6)
            .py(3)
            .gap(4)
            .items_center()
            .rounded(8)
            .border(1, palette.border)
            .bg(palette.paper)
            .shadow_sm()
            .children(|ui| {
                let preview = ready && icon_button(ui, "查看大图 / 放大预览", IconName::Expand);
                if self.content.read_only {
                    return preview;
                }
                if ready && icon_button(ui, "编辑图片", IconName::Edit) {
                    self.edit_photo(ui, node);
                }
                if show_presets {
                    ui.canvas(1, 14)
                        .decorative()
                        .paint(|p| p.rect(Rect::new(0., 0., 1., 14.), palette.border));
                    for (alignment, label, icon) in ALIGNMENTS {
                        if preset(
                            ui,
                            label,
                            Some(icon),
                            image_alignment(node) == alignment,
                            palette,
                        ) {
                            self.change_media(|node| node["attrs"]["align"] = json!(alignment));
                        }
                    }
                    ui.canvas(1, 14)
                        .decorative()
                        .paint(|p| p.rect(Rect::new(0., 0., 1., 14.), palette.border));
                    for width in ["50%", "75%", "100%"] {
                        if preset(ui, width, None, image_width(node) == width, palette) {
                            self.change_media(|node| node["attrs"]["width"] = json!(width));
                        }
                    }
                }
                let caption = if single {
                    "编辑图注"
                } else {
                    "图片描述"
                };
                if icon_button(ui, caption, IconName::FileText) {
                    let path = self.path.clone();
                    let form = if single {
                        Form::figure_caption(self.block, self.raw, path)
                    } else {
                        Form::image_description(self.block, self.raw, path)
                    };
                    self.open_form(ui, form);
                }
                if ui
                    .button("删除图片")
                    .ghost()
                    .icon(IconName::Trash)
                    .icon_only()
                    .metrics(24., 5., 5., 12., 14.)
                    .colors(
                        Color::hex(0).alpha(0.),
                        palette.hover,
                        palette.active,
                        palette.save_error,
                        palette.save_error,
                    )
                    .tooltip("删除图片")
                    .clicked()
                {
                    self.remove_photo();
                }
                preview
            })
    }

    fn photo_menu(&mut self, ui: &mut Ui<'_>, node: &Value, ready: bool, single: bool) {
        if ui
            .menu_item("编辑图片")
            .icon(IconName::Edit)
            .disabled(!ready)
            .clicked()
        {
            self.edit_photo(ui, node);
        }
        if ui.menu_item("编辑图片来源").icon(IconName::Link).clicked() {
            self.open_form(
                ui,
                Form::image(self.block, self.raw, self.path.clone(), false),
            );
        }
        if ui.menu_item("图片描述").clicked() {
            self.open_form(
                ui,
                Form::image_description(self.block, self.raw, self.path.clone()),
            );
        }
        if single {
            if ui.menu_item("编辑图注").clicked() {
                self.open_form(
                    ui,
                    Form::figure_caption(self.block, self.raw, self.path.clone()),
                );
            }
            ui.separator();
            self.width_menu(ui, node, &["50%", "75%", "100%"]);
            self.alignment_menu(ui, node);
            ui.separator();
        }
        if ui
            .menu_item("删除图片")
            .icon(IconName::Trash)
            .danger()
            .clicked()
        {
            self.remove_photo();
        }
    }

    fn collection_menu(&mut self, ui: &mut Ui<'_>, node: &Value) {
        if let Some(change) = collection_change(ui, node, self.content.palette) {
            self.change_media(|node| change.apply(node));
        }
        if ui.menu_item("编辑图片组合").icon(IconName::Image).clicked() {
            self.open_form(
                ui,
                Form::collection(self.block, self.raw, self.path.clone()),
            );
        }
    }

    fn width_menu(&mut self, ui: &mut Ui<'_>, node: &Value, widths: &[&str]) {
        let palette = self.content.palette;
        ui.row().px(5).gap(4).items_center().children(|ui| {
            for &width in widths {
                if preset(ui, width, None, image_width(node) == width, palette) {
                    self.change_media(|node| node["attrs"]["width"] = json!(width));
                }
            }
        });
    }

    fn alignment_menu(&mut self, ui: &mut Ui<'_>, node: &Value) {
        if let Some(alignment) = alignment_change(ui, node, "图片位置", self.content.palette) {
            self.change_media(|node| node["attrs"]["align"] = json!(alignment));
        }
    }

    fn edit_photo(&mut self, ui: &mut Ui<'_>, _node: &Value) {
        #[cfg(windows)]
        if self.content.edit_images {
            *self.action = Some(RichAction::EditImage(crate::app::image_edit::Target {
                index: self.index,
                path: self.path.clone(),
                source: attr(_node, "src").into(),
            }));
            return;
        }
        self.open_form(
            ui,
            Form::image(self.block, self.raw, self.path.clone(), false),
        );
    }

    fn resize_image(
        &mut self,
        ui: &mut Ui<'_>,
        response: &Response,
        active: Option<Resize>,
        width: f32,
        available: f32,
    ) {
        ui.grab(response);
        if active.is_some() || response.hovered() {
            ui.set_cursor(CursorIcon::ResizeHorizontal);
            ui.tooltip(response, "拖拽拉伸调节图片尺寸");
        }
        let input = ui.input();
        let position = input.pointer.map(|(x, _)| x);
        if let Some(mut resize) = active {
            if let Some(x) = position {
                let steps = ((x - resize.start) / 5.).round();
                resize.percent = if steps == 0. {
                    resize.original
                } else {
                    (f32::from(resize.original) + steps).clamp(20., 100.) as u16
                };
            }
            if input.released || input.cancel || !input.down {
                if !input.cancel && resize.original != resize.percent {
                    self.change_media(|node| {
                        node["attrs"]["width"] = json!(format!("{}%", resize.percent))
                    });
                }
                ui.local_mut("photo-resize", || None::<Resize>, |value| *value = None);
                ui.request_repaint();
            } else if active.is_some_and(|old| old.percent != resize.percent) {
                ui.local_mut(
                    "photo-resize",
                    || None::<Resize>,
                    |value| *value = Some(resize),
                );
                ui.request_repaint();
            }
        } else if response.pressed()
            && let Some(x) = position
        {
            ui.local_mut(
                "photo-resize",
                || None::<Resize>,
                |value| {
                    *value = Some(Resize {
                        start: x,
                        original: (width / available * 100.).round() as u16,
                        percent: (width / available * 100.).round() as u16,
                    });
                },
            );
        }
    }

    fn change_media(&mut self, change: impl FnOnce(&mut Value)) {
        if let Some(action) = editing::rewrite_node(self.block, &self.path, change) {
            *self.action = Some(action);
        }
    }

    fn remove_photo(&mut self) {
        *self.action = editing::remove_node(self.block, &self.path);
    }

    fn slot_photo_picker(&mut self, ui: &mut Ui<'_>, response: &Response) {
        let picker = (
            "rich-slot-photo",
            self.version,
            self.index,
            &self.path,
            self.content.path,
        );
        if response.clicked() || ui.key_pressed_on(response, Key::Enter) {
            ui.show_file_dialog(picker, editing::photo_picker());
        }
        let source = ui
            .file_dialog_result(picker)
            .and_then(|paths| paths.first())
            .map(|path| editing::photo_source(path, self.content.path));
        if let Some(source) = source {
            self.change_media(|slot| {
                if !slot["content"].is_array() {
                    slot["content"] = json!([]);
                }
                if let Some(content) = slot["content"].as_array_mut() {
                    content.insert(0, json!({"type": "image", "attrs": {"src": source}}));
                }
            });
        }
    }

    fn append_slide(&mut self, node: &Value) {
        if children(node).len() < MAX_CELLS {
            self.change_media(|target| {
                if let Some(items) = target["content"].as_array_mut() {
                    items.push(empty_image_slot());
                }
            });
        }
    }

    fn resize_grid(&mut self, columns: usize, rows: usize) {
        self.change_media(|node| CollectionChange::Grid { columns, rows }.apply(node));
    }
}

pub(super) fn collection_actions(
    ui: &mut Ui<'_>,
    block: &Block,
    palette: Palette,
) -> Option<RichAction> {
    let node = block
        .node
        .as_ref()
        .filter(|node| kind(node) == "imageCollection")?;
    let change = collection_change(ui, node, palette)?;
    editing::rewrite_node(block, &[], |node| change.apply(node))
}

pub(super) fn image_alignment_actions(
    ui: &mut Ui<'_>,
    block: &Block,
    palette: Palette,
) -> Option<RichAction> {
    let node = block.node.as_ref().filter(|node| kind(node) == "image")?;
    let alignment = alignment_change(ui, node, "图片位置", palette)?;
    editing::rewrite_node(block, &[], |node| node["attrs"]["align"] = json!(alignment))
}

enum CollectionChange {
    Width(&'static str),
    Align(&'static str),
    Layout(&'static str),
    Grid { columns: usize, rows: usize },
}

impl CollectionChange {
    fn apply(self, node: &mut Value) {
        match self {
            Self::Width(width) => node["attrs"]["width"] = json!(width),
            Self::Align(align) => node["attrs"]["align"] = json!(align),
            Self::Layout(layout) => node["attrs"]["layout"] = json!(layout),
            Self::Grid { columns, rows } => {
                if let Some(slots) = resized_grid(children(node), grid_columns(node), columns, rows)
                {
                    node["attrs"]["columns"] = json!(columns);
                    node["content"] = json!(slots);
                }
            }
        }
    }
}

fn collection_change(ui: &mut Ui<'_>, node: &Value, palette: Palette) -> Option<CollectionChange> {
    let mut change = None;
    let carousel = attr(node, "layout") == "carousel";
    if !carousel {
        let columns = grid_columns(node);
        let rows = children(node).len().div_ceil(columns);
        ui.column().w_fill().gap(3).px(5).children(|ui| {
            let delta = dimension(
                ui,
                "列数",
                columns,
                "删除最右一列",
                "在右侧加一列",
                columns > 1,
                columns < MAX_COLUMNS && (columns + 1) * rows <= MAX_CELLS,
                palette,
            );
            if delta != 0 {
                change = Some(CollectionChange::Grid {
                    columns: columns.saturating_add_signed(delta),
                    rows,
                });
            }
            let delta = dimension(
                ui,
                "行数",
                rows,
                "删除最下一行",
                "在下方加一行",
                rows > 1,
                columns * (rows + 1) <= MAX_CELLS,
                palette,
            );
            if delta != 0 {
                change = Some(CollectionChange::Grid {
                    columns,
                    rows: rows.saturating_add_signed(delta),
                });
            }
        });
        ui.separator();
    }
    ui.row().px(5).gap(4).items_center().children(|ui| {
        for width in WIDTHS {
            if preset(ui, width, None, image_width(node) == width, palette)
                && image_width(node) != width
            {
                change = Some(CollectionChange::Width(width));
            }
        }
    });
    if !carousel && let Some(alignment) = alignment_change(ui, node, "整组位置", palette) {
        change = Some(CollectionChange::Align(alignment));
    }
    let (label, icon, layout) = if carousel {
        ("改为图片宫格", IconName::Table, "grid")
    } else {
        ("改为图片轮播", IconName::Image, "carousel")
    };
    if ui.menu_item(label).icon(icon).clicked() {
        change = Some(CollectionChange::Layout(layout));
    }
    change
}

fn alignment_change(
    ui: &mut Ui<'_>,
    node: &Value,
    title: &str,
    palette: Palette,
) -> Option<&'static str> {
    ui.row().px(5).gap(4).items_center().children(|ui| {
        ui.text(title).text_size(11).text_color(palette.muted);
        for (alignment, label, icon) in ALIGNMENTS {
            if preset(
                ui,
                label,
                Some(icon),
                image_alignment(node) == alignment,
                palette,
            ) && image_alignment(node) != alignment
            {
                return Some(alignment);
            }
        }
        None
    })
}

fn dimension(
    ui: &mut Ui<'_>,
    label: &str,
    value: usize,
    shrink: &str,
    grow: &str,
    can_shrink: bool,
    can_grow: bool,
    palette: Palette,
) -> isize {
    ui.row().w_fill().gap(3).items_center().children(|ui| {
        ui.text(label)
            .w_fill()
            .text_size(12)
            .text_color(palette.muted);
        let minus = ui
            .button(shrink)
            .ghost()
            .icon(IconName::Minus)
            .icon_only()
            .small()
            .tooltip(shrink)
            .disabled(!can_shrink)
            .clicked();
        ui.text(value)
            .w(24)
            .mono()
            .text_size(12)
            .text_align(cpui::Align::Center);
        let plus = ui
            .button(grow)
            .ghost()
            .icon(IconName::Plus)
            .icon_only()
            .small()
            .tooltip(grow)
            .disabled(!can_grow)
            .clicked();
        isize::from(plus) - isize::from(minus)
    })
}

fn resize_handle(ui: &mut Ui<'_>, palette: Palette) -> Response {
    ui.stack()
        .size(14, 14)
        .justify_self_end()
        .self_end()
        .offset(-4, -4)
        .children(|ui| {
            ui.canvas(14, 14)
                .aria_label("拖拽拉伸调节图片尺寸")
                .paint(|p| {
                    p.rounded(Rect::new(0., 0., 14., 14.), 7., palette.paper);
                    p.rounded(Rect::new(2., 2., 10., 10.), 5., palette.accent_strong);
                })
        })
}

fn image_width(node: &Value) -> &str {
    node["attrs"]["width"].as_str().unwrap_or("100%")
}

fn image_alignment(node: &Value) -> &str {
    node["attrs"]["align"].as_str().unwrap_or("center")
}

fn preset(
    ui: &mut Ui<'_>,
    label: &str,
    icon: Option<IconName>,
    active: bool,
    palette: Palette,
) -> bool {
    let button = ui
        .button(label)
        .ghost()
        .metrics(24., 5., 5., 11., 14.)
        .tooltip(label)
        .colors(
            if active {
                palette.active
            } else {
                Color::hex(0).alpha(0.)
            },
            palette.hover,
            palette.active,
            if active {
                palette.accent_strong
            } else {
                palette.muted
            },
            palette.ink,
        );
    let button = if let Some(icon) = icon {
        button.icon(icon).icon_only()
    } else {
        button
    };
    button.clicked()
}

fn empty_image_slot() -> Value {
    json!({"type": "imageSlot"})
}

fn resized_grid(
    slots: &[Value],
    old_columns: usize,
    columns: usize,
    rows: usize,
) -> Option<Vec<Value>> {
    if !(1..=MAX_COLUMNS).contains(&columns)
        || rows == 0
        || columns * rows > MAX_CELLS
        || (old_columns == columns && slots.len() == columns * rows)
    {
        return None;
    }
    Some(
        (0..rows)
            .flat_map(|row| {
                (0..columns).map(move |col| {
                    if col < old_columns
                        && let Some(slot) = slots.get(row * old_columns + col)
                    {
                        slot.clone()
                    } else {
                        empty_image_slot()
                    }
                })
            })
            .collect(),
    )
}

fn grid_columns(node: &Value) -> usize {
    node["attrs"]["columns"]
        .as_u64()
        .filter(|n| (1..=MAX_COLUMNS as u64).contains(n))
        .unwrap_or(2) as usize
}

fn page_window(active: usize, count: usize, capacity: usize) -> (usize, usize) {
    let dots = count.min(capacity);
    (active.saturating_sub(dots / 2).min(count - dots), dots)
}

fn nav_button(ui: &mut Ui<'_>, label: &str, icon: IconName, disabled: bool) -> bool {
    ui.button(label)
        .ghost()
        .icon(icon)
        .icon_only()
        .metrics(30., 8., 15., 13., 15.)
        .disabled(disabled)
        .tooltip(label)
        .clicked()
}

fn icon_button(ui: &mut Ui<'_>, label: &str, icon: IconName) -> bool {
    ui.button(label)
        .ghost()
        .icon(icon)
        .icon_only()
        .metrics(24., 5., 5., 12., 14.)
        .tooltip(label)
        .clicked()
}

fn page_dot(ui: &mut Ui<'_>, index: usize, active: bool, palette: Palette) -> bool {
    let width = 6. + 12. * ui.animate("current-page-dot", if active { 1. } else { 0. });
    let color = if active {
        palette.accent
    } else {
        palette.muted.alpha(0.35)
    };
    let label = format!("第 {} 张图片", index + 1);
    let canvas = ui
        .canvas(24, 24)
        .focusable()
        .keys(&[Key::Enter, Key::Space])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(&label);
    let canvas = if active {
        canvas.aria_value("当前图片")
    } else {
        canvas
    };
    let response = canvas.paint(|p| {
        p.rounded(Rect::new((24. - width) / 2., 9., width, 6.), 3., color);
    });
    if response.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
        ui.tooltip(&response, &label);
    }
    response.clicked()
        || ui.key_pressed_on(&response, Key::Enter)
        || ui.key_pressed_on(&response, Key::Space)
}

fn empty_slot(
    ui: &mut Ui<'_>,
    width: f32,
    height: f32,
    palette: Palette,
    read_only: bool,
) -> Response {
    let hovered = ui.local("empty-slot-hover", || false);
    let response = ui.stack().size(width, height).children(|ui| {
        ui.column()
            .size(width, height)
            .rounded(8)
            .center()
            .gap(8)
            .bg(if hovered {
                palette.hover
            } else {
                palette.ink.alpha(0.02)
            })
            .children(|ui| {
                ui.icon(IconName::Image).size(22).text_color(palette.muted);
                ui.text(if read_only {
                    "空白图片槽"
                } else {
                    "添加图片"
                })
                .text_size(12)
                .text_color(palette.muted);
            });
        let canvas = ui.canvas(width, height).aria_label("添加图片").rounded(8);
        let canvas = if read_only {
            canvas
        } else {
            canvas
                .focusable()
                .keys(&[Key::Left, Key::Right, Key::Up, Key::Down, Key::Enter])
        };
        canvas.paint(|p| {
            let color = if hovered {
                palette.accent
            } else {
                palette.border
            };
            for x in (6..(width as i32 - 6)).step_by(7) {
                let x = x as f32;
                p.line((x, 0.5), (x + 3., 0.5), 1., color);
                p.line((x, height - 0.5), (x + 3., height - 0.5), 1., color);
            }
            for y in (6..(height as i32 - 6)).step_by(7) {
                let y = y as f32;
                p.line((0.5, y), (0.5, y + 3.), 1., color);
                p.line((width - 0.5, y), (width - 0.5, y + 3.), 1., color);
            }
        })
    });
    let active = !read_only && response.hovered();
    if hovered != active {
        ui.local_mut("empty-slot-hover", || false, |value| *value = active);
        ui.request_repaint();
    }
    if active {
        ui.set_cursor(CursorIcon::Pointer);
    }
    response
}

fn grid_move(
    ui: &Ui<'_>,
    response: &Response,
    index: usize,
    columns: usize,
    count: usize,
) -> Option<usize> {
    if ui.key_pressed_on(response, Key::Left) {
        index.checked_sub(1)
    } else if ui.key_pressed_on(response, Key::Right) {
        (index + 1 < count).then_some(index + 1)
    } else if ui.key_pressed_on(response, Key::Up) {
        index.checked_sub(columns)
    } else if ui.key_pressed_on(response, Key::Down) {
        (index + columns < count).then_some(index + columns)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{palette::ThemeName, rich::RichView};
    use cpui::{App, Context, Offscreen};
    use noteboard_document::{Document, Format, authored_block};

    struct Note {
        rich: RichView,
        document: Document,
        action: Option<RichAction>,
    }

    impl App for Note {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if let Some(action) = self.rich.show(
                ui,
                &self.document,
                0,
                0,
                0,
                ThemeName::ChenGuang.palette(),
                560.,
                None,
            ) {
                self.action = Some(action);
            }
        }
    }

    fn slot(label: &str) -> Value {
        json!({"type":"imageSlot","content":[
            {"type":"image","attrs":{"src":"fixtures/photo.png","alt":label}},
            {"type":"paragraph","content":[{"type":"text","text":label}]}
        ]})
    }

    fn button(context: &Context, label: &str) -> (f32, f32) {
        let bounds = context
            .accessibility()
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .and_then(|(_, node)| node.bounds())
            .unwrap_or_else(|| panic!("missing button {label}"));
        (
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        )
    }

    fn click(context: &mut Context, target: &mut Offscreen, note: &mut Note, point: (f32, f32)) {
        context.input.pointer = Some(point);
        context.frame(target, note);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(target, note);
        context.input.released = true;
        context.input.down = false;
        for _ in 0..3 {
            context.frame(target, note);
        }
    }

    #[test]
    fn carousel_clicks_keep_the_document_and_grid_resize_keeps_cell_coordinates() {
        let original = json!({"type":"imageCollection","attrs":{"layout":"carousel","columns":2},
            "content":[slot("First"),slot("Second"),slot("Third")]});
        let source = authored_block(&original);
        let mut note = Note {
            rich: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        context.input.time = Some(Instant::now());
        let mut target = Offscreen::new(760., 560., 1.).unwrap();
        for _ in 0..5 {
            context.frame(&mut target, &mut note);
        }
        let caption = |cx: &Context, label: &str| {
            cx.accessibility()
                .nodes
                .iter()
                .any(|(_, node)| node.value() == Some(label) || node.label() == Some(label))
        };
        assert!(caption(&context, "First"));
        assert!(!context.accessibility().nodes.iter().any(|(_, node)| {
            node.role() == cpui::accesskit::Role::Image && node.label() == Some("First")
        }));
        let next = button(&context, "下一张图片");
        click(&mut context, &mut target, &mut note, next);
        assert!(caption(&context, "First"));
        advance(&mut context, &mut target, &mut note, 60);
        assert!(caption(&context, "First") && caption(&context, "Second"));
        let previous = button(&context, "上一张图片");
        click(&mut context, &mut target, &mut note, previous);
        assert!(caption(&context, "First") && caption(&context, "Second"));
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "First") && !caption(&context, "Second"));
        click(&mut context, &mut target, &mut note, next);
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "Second"));
        let third = button(&context, "第 3 张图片");
        click(&mut context, &mut target, &mut note, third);
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "Third"));
        click(&mut context, &mut target, &mut note, next);
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "Third"));

        context.input.pointer = Some(button(&context, "Third"));
        context.input.scroll_x = -430.;
        advance(&mut context, &mut target, &mut note, 12);
        assert!(caption(&context, "Second") && caption(&context, "Third"));
        advance(&mut context, &mut target, &mut note, 160);
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "Second") && !caption(&context, "Third"));
        assert_eq!(note.document.source(), source);
        assert!(note.action.is_none());

        let mut grid = original;
        CollectionChange::Layout("grid").apply(&mut grid);
        CollectionChange::Grid {
            columns: 3,
            rows: 2,
        }
        .apply(&mut grid);
        assert_eq!(
            children(&grid),
            [
                slot("First"),
                slot("Second"),
                empty_image_slot(),
                slot("Third"),
                empty_image_slot(),
                empty_image_slot(),
            ]
        );
        CollectionChange::Grid {
            columns: 1,
            rows: 2,
        }
        .apply(&mut grid);
        assert_eq!(children(&grid), [slot("First"), slot("Third")]);
    }

    fn advance(context: &mut Context, target: &mut Offscreen, note: &mut Note, milliseconds: u64) {
        context.input.time = context
            .input
            .time
            .map(|time| time + Duration::from_millis(milliseconds));
        for _ in 0..4 {
            context.frame(target, note);
        }
    }

    #[test]
    fn image_resize_and_delete_keep_a_block_explanation_with_its_owner() {
        use crate::{
            format::{FileFormat, FileKind},
            rich::handle_rich_action,
            tab::Tab,
        };

        let image =
            authored_block(&json!({"type":"image","attrs":{"src":"photo.png","alt":"Cover"}}));
        let source =
            format!("Before the image.\n\n{image}\n\n::: explain\n\nImage explanation.\n\n:::\n");
        for (file_kind, format) in [
            (FileKind::Markdown, Format::Markdown),
            (FileKind::NoteBoard, Format::NoteBoard),
        ] {
            let mut tab = Tab::draft(1, FileFormat::draft(file_kind));
            let loaded = tab.ready_mut().unwrap();
            loaded.source.replace(0..0, &source);
            loaded.sync_note().unwrap();
            let block = loaded
                .note
                .as_ref()
                .unwrap()
                .document
                .block_slice()
                .iter()
                .find(|block| {
                    block
                        .node
                        .as_ref()
                        .is_some_and(|node| kind(node) == "image")
                })
                .unwrap();
            let original_id = attr(block.node.as_ref().unwrap(), "annotationId").to_owned();
            assert!(!original_id.is_empty());
            let resize = editing::rewrite_node(block, &[], |image| {
                image["attrs"]["width"] = json!("50%");
                image["attrs"]["align"] = json!("right");
            })
            .unwrap();
            handle_rich_action(loaded, resize).unwrap();
            let saved = loaded.save_text().unwrap();
            let reopened = Document::open(format, &saved);
            let image = reopened
                .block_slice()
                .iter()
                .filter_map(|block| block.node.as_ref())
                .find(|node| kind(node) == "image")
                .unwrap();
            assert_eq!(attr(image, "annotationId"), original_id);
            assert_eq!(attr(image, "width"), "50%");
            assert_eq!(attr(image, "align"), "right");
            assert!(reopened.source().contains("Image explanation."));
            assert!(!reopened.block_slice().iter().any(|block| {
                block
                    .node
                    .as_ref()
                    .is_some_and(|node| kind(node) == "authoringRaw")
            }));

            let resized = loaded.source.text();
            let block = loaded
                .note
                .as_ref()
                .unwrap()
                .document
                .block_slice()
                .iter()
                .find(|block| {
                    block
                        .node
                        .as_ref()
                        .is_some_and(|node| kind(node) == "image")
                })
                .unwrap();
            let remove = editing::remove_node(block, &[]).unwrap();
            handle_rich_action(loaded, remove).unwrap();
            let doc = &loaded.note.as_ref().unwrap().document;
            assert!(
                doc.block_slice()
                    .iter()
                    .filter_map(|block| block.node.as_ref())
                    .all(|node| {
                        !matches!(kind(node), "image" | "authoringRaw")
                            && attr(node, "annotationId").is_empty()
                    })
            );
            assert!(doc.source().contains("Before the image."));
            assert!(!doc.source().contains("::: explain"));
            handle_rich_action(loaded, RichAction::History { redo: false }).unwrap();
            assert_eq!(loaded.source.text(), resized);
            assert!(
                loaded
                    .note
                    .as_ref()
                    .unwrap()
                    .document
                    .block_slice()
                    .iter()
                    .any(|block| {
                        block.node.as_ref().is_some_and(|node| {
                            kind(node) == "image" && attr(node, "annotationId") == original_id
                        })
                    })
            );
        }
    }
}
