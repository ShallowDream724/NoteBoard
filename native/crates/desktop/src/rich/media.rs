use super::{
    Draw, Form, RichAction, aligned, assets, attr, authored_width, children, editing, kind, viewer,
};
use crate::palette::Palette;
use cpui::{Color, CursorIcon, IconName, Key, Rect, Response, Ui};
use noteboard_document::{Block, SemanticAnchor};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod carousel;
use carousel::CarouselTrack;

const GRID_GAP: f32 = 12.0;
const MAX_COLUMNS: usize = 32;
const MAX_CELLS: usize = 1024;
const MAX_SLIDE_HEIGHT: f32 = 440.0;
const WIDTHS: [&str; 4] = ["100%", "75%", "50%", "25%"];
const PHOTO_WIDTHS: [&str; 3] = ["50%", "75%", "100%"];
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

#[derive(Clone, Copy)]
struct Slide {
    height: f32,
    moving: bool,
    dragged: bool,
    /// Several pages: horizontal drags turn them.
    swipe: bool,
}

#[derive(Clone, Copy)]
struct Collection<'a> {
    node: &'a Value,
    bounds: Rect,
}

/// Resolve each image once so row sizing and painting use the same rendition.
struct Photo {
    key: Option<assets::Key>,
    preview: assets::Preview,
}

impl Photo {
    fn load(ui: &mut Ui<'_>, node: &Value, path: Option<&std::path::Path>) -> Self {
        match assets::Key::photo(attr(node, "src"), path) {
            Ok(key) => Self { preview: assets::request_photo(ui, key.clone()), key: Some(key) },
            Err(message) => Self { preview: assets::Preview::Error(message.into()), key: None },
        }
    }

    fn height(&self, width: f32) -> f32 {
        match &self.preview {
            assets::Preview::Ready(image) => width / (image.logical_size.0 / image.logical_size.1),
            _ => 104.,
        }
    }

    fn grid_height(&self, width: f32) -> f32 {
        self.height(width).min(MAX_SLIDE_HEIGHT)
    }
}

enum SlotFrame {
    Grid { photo: Option<Photo>, empty_height: f32 },
    Carousel(Slide),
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
            let photo = Photo::load(ui, node, self.content.path);
            let (frame, handle) =
                self.photo_frame(ui, node, width, None, photo, resizing.is_some(), None);
            if let Some(placement) = &mut self.placement {
                placement.zones.photo(here(self.index, &self.path), frame.rect());
            }
            self.mount_handle_anchor(super::block_handle_view::Anchor::block(frame.rect()));
            self.caption_or_add(ui, node, frame.rect());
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
                let collection = Collection {
                    node,
                    bounds: ui.container_rect().unwrap_or_default(),
                };
                if self.path.is_empty() {
                    self.block_markers.on_media(collection.bounds);
                }
                if carousel {
                    self.carousel(ui, collection, width, depth, open);
                } else {
                    let gap = GRID_GAP.min((width - columns as f32).max(0.) / columns as f32);
                    let cell_width =
                        ((width - gap * columns.saturating_sub(1) as f32) / columns as f32).max(1.);
                    let mut focus = ui.local("grid-pending-focus", || None::<usize>);
                    ui.grid_cols(columns as u32)
                        .w_fill()
                        .gap(gap)
                        .children(|ui| {
                            self.grid_cells(ui, collection, columns, cell_width, depth, &mut focus);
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
                    if self.content.note_layout {
                        let (_, controls) = ui.row()
                            .w_fill()
                            .h(32)
                            .justify_center()
                            .items_center()
                            .gap(10)
                            .children_with_response(|ui| {
                                if self.content.read_only {
                                    return;
                                }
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
                        if let Some(placement) = &mut self.placement {
                            let top = controls.rect().y - footer_gap as f32 + gap;
                            placement.zones.append(here(self.index, &self.path), None, controls.rect(), top);
                        }
                    }
                }
                self.caption(ui, node);
            });
        self.mount_handle_anchor(super::block_handle_view::Anchor::block(surface.rect()));
        let hovered = !self.content.placing
            && ui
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

    fn grid_cells(
        &mut self,
        ui: &mut Ui<'_>,
        collection: Collection<'_>,
        columns: usize,
        width: f32,
        depth: usize,
        focus: &mut Option<usize>,
    ) {
        let slots = children(collection.node);
        let mut photos = Vec::with_capacity(columns);
        for (row_index, row) in slots.chunks(columns).enumerate() {
            photos.extend(row.iter().map(|slot| {
                children(slot).iter().find(|n| kind(n) == "image")
                    .map(|n| Photo::load(ui, n, self.content.path))
            }));
            // Only picture frames contribute. Captions belong below this line.
            let empty_height = photos.iter().flatten()
                .map(|photo| photo.grid_height(width))
                .reduce(f32::max)
                .unwrap_or_else(|| (width * 0.75).max(140.));
            for (column, (slot, photo)) in row.iter().zip(photos.drain(..)).enumerate() {
                let i = row_index * columns + column;
                ui.key(i, |ui| {
                    self.at_child(i, |draw| {
                        let frame = SlotFrame::Grid { photo, empty_height };
                        let response = draw.image_slot(ui, slot, width, frame, depth, collection);
                        if *focus == Some(i) {
                            ui.focus(&response);
                            *focus = None;
                        }
                        if response.focused() {
                            *focus = grid_move(ui, &response, i, columns, slots.len()).or(*focus);
                        }
                    })
                });
            }
        }
    }

    fn carousel(
        &mut self,
        ui: &mut Ui<'_>,
        collection: Collection<'_>,
        width: f32,
        depth: usize,
        open: bool,
    ) {
        let node = collection.node;
        let slots = children(node);
        let count = slots.len();
        let last = count - 1;
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let motion = ui.theme().motion;
        let mut track = ui.local("carousel-track", CarouselTrack::default);
        if let Some(page) = self.dropped_page() {
            track.show(page, now, 0.);
        }
        let height = (width * 9. / 16.).min(MAX_SLIDE_HEIGHT);
        let mut selected = None;
        let mut focused = None;
        ui.stack()
            .w(width)
            .min_h(height)
            .overflow_hidden()
            .children_with_response(|ui| {
                let over = ui
                    .container_rect()
                    .zip(ui.pointer())
                    .is_some_and(|(rect, (x, y))| rect.contains(x, y));
                let dragged = track.update(ui.input(), over, width.max(1.), last, now, motion);
                let slide = Slide {
                    height,
                    moving: track.moving(),
                    dragged,
                    swipe: last > 0,
                };
                for index in track.visible() {
                    ui.key(index, |ui| {
                        let offset = (index as f32 - track.position) * width;
                        ui.column().w(width).offset(offset, 0.).children(|ui| {
                            self.at_child(index, |draw| {
                                let response = draw.image_slot(
                                    ui,
                                    &slots[index],
                                    width,
                                    SlotFrame::Carousel(slide),
                                    depth,
                                    collection,
                                );
                                if response.focused() {
                                    focused = Some(response);
                                }
                                if last > 0
                                    && response.pressed()
                                    && ui.input().pressed
                                    && !ui.input().touch
                                {
                                    track.press(ui.pointer());
                                }
                                if index == track.target {
                                    selected = Some(response);
                                }
                            });
                        });
                    });
                }
            });
        let current = track.target;
        let mut next = current;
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
                assets::request_photo(ui, key);
            }
        }
        if let Some(response) = focused.as_ref() {
            if ui.key_pressed_on(response, Key::Left) {
                next = current.saturating_sub(1);
            } else if ui.key_pressed_on(response, Key::Right) {
                next = (current + 1).min(last);
            }
        }
        let palette = self.content.palette;
        let (_, footer) = ui.stack().w_fill().h(32).children_with_response(|ui| {
            let compact = width < 310.;
            let capacity = if compact {
                ((width - 125.) / 24.).floor().max(1.) as usize
            } else {
                9
            };
            let (start, dots) = page_window(current, count, capacity);
            ui.row()
                .self_center()
                .justify_self_center()
                .items_center()
                .gap(10)
                .children(|ui| {
                    if self.nav_button(ui, "上一张图片", IconName::ChevronLeft, current == 0) {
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
                    if self.nav_button(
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
        if !self.content.read_only
            && let Some(placement) = &mut self.placement
        {
            placement.zones.append(here(self.index, &self.path), Some(last), footer.rect(), collection.bounds.y);
        }
        let refocus = ui.local("carousel-refocus", || false);
        if next != track.target {
            if focused.is_some() {
                ui.local_mut("carousel-refocus", || false, |focus| *focus = true);
            }
            track.show(next, now, motion);
            ui.request_repaint();
        } else if let Some(response) = selected
            && refocus
        {
            ui.focus(&response);
            ui.local_mut("carousel-refocus", || false, |focus| *focus = false);
        }
        if track.dragging() {
            ui.set_drag_cursor(CursorIcon::Grabbing);
        }
        ui.local_mut("carousel-track", CarouselTrack::default, |value| {
            *value = track
        });
        match track.repaint_after(now) {
            Some(Duration::ZERO) => ui.request_repaint(),
            Some(delay) => ui.request_repaint_after(delay),
            None => {}
        }
    }

    fn nav_button(&mut self, ui: &mut Ui<'_>, label: &str, icon: IconName, disabled: bool) -> bool {
        let button = ui.button(label)
            .ghost()
            .icon(icon)
            .icon_only()
            .metrics(30., 8., 15., 13., 15.)
            .disabled(disabled)
            .tooltip(label)
            .response();
        !disabled && (button.clicked() || self.placement_hover(button.id(), button.rect()))
    }

    fn image_slot(
        &mut self,
        ui: &mut Ui<'_>,
        slot: &Value,
        width: f32,
        frame: SlotFrame,
        depth: usize,
        collection: Collection<'_>,
    ) -> Response {
        let (slide, mut photo, empty_height) = match frame {
            SlotFrame::Grid { photo, empty_height } => (None, photo, empty_height),
            SlotFrame::Carousel(slide) => (Some(slide), None, slide.height),
        };
        let nodes = children(slot);
        let has_image = nodes.iter().any(|node| kind(node) == "image");
        let was_hovered = ui.local("slot-hover", || false);
        let pending_caption = ui.local("pending-image-caption", || None::<usize>);
        let mut focus_caption = false;
        let mut added_caption = None;
        let mut response = None;
        let caption_bottom = if slide.is_some()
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
                    empty_height,
                    self.content.palette,
                    self.content.read_only,
                );
                if !self.content.read_only {
                    if !slide.is_some_and(|slide| slide.dragged) {
                        self.slot_photo_picker(ui, &empty);
                    }
                    ui.context_menu(&empty).children(|ui| {
                        if ui.menu_item("添加图片来源…").icon(IconName::Link).clicked() {
                            self.open_form(
                                ui,
                                Form::image(self.block, self.raw, self.path.clone(), true),
                            );
                        }
                        if let Some(index) = self.path.pop() {
                            ui.separator();
                            self.collection_menu(ui, collection.node);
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
                            let photo = photo.take().unwrap_or_else(|| Photo::load(ui, node, draw.content.path));
                            response = Some(
                                draw.photo_frame(
                                    ui,
                                    node,
                                    width,
                                    slide,
                                    photo,
                                    false,
                                    Some(collection),
                                )
                                .0,
                            );
                            draw.caption(ui, node);
                        }
                        "paragraph" => {
                            if !draw.content.read_only && pending_caption == Some(i) {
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
            if has_image && !has_caption && self.content.note_layout {
                // Keep the caption's line whether or not the pointer is over
                // the cell, so that neither showing the button nor opening the
                // editor in its place changes the row's height.
                let line = self.caption_line();
                let palette = self.content.palette;
                ui.row().w_fill().h(line).items_center().justify_center().children(|ui| {
                    if self.content.read_only {
                        return;
                    }
                    let clear = Color::hex(0).alpha(0.);
                    let add = ui
                        .button("添加图注")
                        .aria_label("添加图注")
                        .metrics(line.min(24.), 8., 4., 12., 14.)
                        .ghost()
                        .colors(
                            clear,
                            palette.hover,
                            palette.active,
                            if was_hovered { palette.faint } else { clear },
                            palette.muted,
                        );
                    if add.clicked() {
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
        let hovered = !self.content.placing
            && ui
                .input()
                .pointer
                .is_some_and(|(x, y)| surface.rect().contains(x, y));
        if was_hovered != hovered {
            ui.local_mut("slot-hover", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        if let (Some(placement), Some(target)) = (&mut self.placement, &response) {
            // Carousel pages sliding past stay inside the carousel.
            let rect = target.rect().intersect(collection.bounds);
            let filled = has_image || matches!(nodes, [p] if kind(p) == "paragraph" && !children(p).is_empty());
            placement.zones.cell(here(self.index, &self.path), filled, slide.is_none(), rect);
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
        slide: Option<Slide>,
        photo: Photo,
        resizing: bool,
        collection: Option<Collection<'_>>,
    ) -> (Response, Option<Response>) {
        let palette = self.content.palette;
        let single = collection.is_none();
        let alt = attr(node, "alt");
        let label = if alt.is_empty() { "图片" } else { alt };
        let height = match slide {
            Some(slide) => slide.height,
            None if single => photo.height(width),
            None => photo.grid_height(width),
        };
        let Photo { key, preview } = photo;
        let ready = match &preview {
            assets::Preview::Ready(image) => Some(image),
            _ => None,
        };
        let moving = slide.is_some_and(|slide| slide.moving);
        let lifted = self
            .placement
            .as_ref()
            .is_some_and(|placement| placement.lifted(self.index, &self.path));
        let hover = !moving && ui.local("photo-hover", || false);
        let mut menu_open = false;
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
                        if lifted {
                            ui.column().size(width, height).bg(palette.paper.alpha(0.6));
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
                if !moving && ready.is_some() && target.hovered() {
                    ui.set_cursor(CursorIcon::ZoomIn);
                }
                if let assets::Preview::Error(message) = &preview {
                    ui.column()
                        .size(width, height)
                        .center()
                        .gap(5)
                        .rounded(8)
                        .bg(palette.save_error.alpha(0.045))
                        .border(1, palette.save_error.alpha(0.55))
                        .children(|ui| {
                            let local = match &key {
                                Some(assets::Key::File(path)) => Some(path),
                                _ => None,
                            };
                            let filename = local.and_then(|path| path.file_name()).map(|name| name.to_string_lossy());
                            ui.text(filename.as_deref().unwrap_or("图片加载失败"))
                                .text_size(13)
                                .text_color(palette.ink);
                            ui.text(message.as_ref()).text_size(11).text_color(palette.muted);
                            ui.row().gap(4).center().children(|ui| {
                                if let Some(key) = &key
                                    && ui.button("重新加载").small().outline().clicked()
                                {
                                    assets::retry(key);
                                    ui.request_repaint();
                                }
                                if let Some(path) = local
                                    && ui.button("在文件夹中显示").small().ghost().clicked()
                                    && let Err(error) = assets::reveal_file_location(path)
                                {
                                    ui.toast(error).danger();
                                }
                            });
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
                if single && self.path.is_empty() {
                    self.block_markers.on_media(target.rect());
                }
                let preview = if hover {
                    self.photo_toolbar(ui, node, ready.is_some(), single, target.rect(), &mut menu_open)
                } else {
                    false
                };
                let handle =
                    (single && !self.content.read_only && ready.is_some() && (hover || resizing))
                        .then(|| resize_handle(ui, palette));
                (target, preview, handle)
            });
        let bounds = frame.rect();
        self.anchor_drop(&target, height);
        let hovered = menu_open || !moving
            && !self.content.placing
            && ui
                .input()
                .pointer
                .is_some_and(|(x, y)| bounds.contains(x, y));
        if hovered != hover {
            ui.local_mut("photo-hover", || false, |value| *value = hovered);
            ui.request_repaint();
        }
        let dragged =
            self.press_image(ui, &target, slide.is_some_and(|slide| slide.swipe), moving);
        if let Some(bitmap) = ready
            && (preview
                || (target.clicked() && !dragged && !slide.is_some_and(|slide| slide.dragged))
                || ui.key_pressed_on(&target, Key::Enter))
        {
            let local = match key {
                Some(assets::Key::File(path)) => Some(path),
                _ => None,
            };
            let mut viewer = viewer::Viewer::new(bitmap.clone(), label, "图片");
            viewer.photo = Some(Box::new(viewer::Photo::open(ui, local, self.photo_edit_action(node))));
            *self.viewer = Some(viewer);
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
                    self.collection_menu(ui, collection.node);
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
        frame: Rect,
        menu_open: &mut bool,
    ) -> bool {
        let palette = self.content.palette;
        let inset = self.block_markers.overlap(self.block_bounds, frame);
        // The row needs 8 px on either side, 6 px of padding and 26 px per
        // action with 4 px gaps. Keep small photos operable via their menu.
        let available = frame.w - inset;
        if available < 54. || frame.h < 40. {
            return false;
        }
        let compact = available < if single { 144. } else { 114. };
        let show_presets = single && available >= 366.;
        ui.row()
            .self_start()
            .justify_self_end()
            .offset(-8. - inset, 8.)
            .px(6)
            .py(3)
            .gap(4)
            .items_center()
            .rounded(8)
            .border(1, palette.border)
            .bg(palette.paper)
            .shadow_sm()
            .children(|ui| {
                if compact && !self.content.read_only {
                    if ready && available >= 84. && icon_button(ui, "编辑图片", IconName::Edit) {
                        self.edit_photo(ui, node);
                    }
                    let more = ui.button("更多图片操作")
                        .ghost()
                        .icon(IconName::More)
                        .icon_only()
                        .w(26)
                        .metrics(22., 5., 5., 12., 14.)
                        .tooltip("更多图片操作")
                        .response();
                    let mut preview = false;
                    ui.dropdown_menu(&more).children(|ui| {
                        *menu_open = true;
                        preview = ready && ui.menu_item("查看大图 / 放大预览").icon(IconName::Expand).clicked();
                        self.photo_menu(ui, node, ready, single);
                    });
                    return preview;
                }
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
                        ) && image_alignment(node) != alignment {
                            self.change_media(|node| node["attrs"]["align"] = json!(alignment));
                        }
                    }
                    ui.canvas(1, 14)
                        .decorative()
                        .paint(|p| p.rect(Rect::new(0., 0., 1., 14.), palette.border));
                    for width in PHOTO_WIDTHS {
                        if preset(ui, width, None, image_width(node) == width, palette)
                            && image_width(node) != width
                        {
                            self.change_media(|node| node["attrs"]["width"] = json!(width));
                        }
                    }
                    ui.canvas(1, 14)
                        .decorative()
                        .paint(|p| p.rect(Rect::new(0., 0., 1., 14.), palette.border));
                }
                if single && icon_button(ui, "编辑图注", IconName::FileText) {
                    self.begin_caption();
                }
                if ui
                    .button("删除图片")
                    .ghost()
                    .icon(IconName::Trash)
                    .icon_only()
                    .w(26)
                    .metrics(22., 5., 5., 12., 14.)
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
                self.begin_caption();
            }
            if let Some(action) = super::block_controls::block_bookmark(ui, self.content, self.index) {
                *self.action = Some(action);
            }
            ui.separator();
            if let Some(width) = width_change(ui, node, self.content.palette) {
                self.change_media(|node| node["attrs"]["width"] = json!(width));
            }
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
        if let Some(action) = super::block_controls::block_bookmark(ui, self.content, self.index) {
            *self.action = Some(action);
        }
    }

    fn alignment_menu(&mut self, ui: &mut Ui<'_>, node: &Value) {
        if let Some(alignment) = alignment_change(ui, node, "图片位置", self.content.palette) {
            self.change_media(|node| node["attrs"]["align"] = json!(alignment));
        }
    }

    fn photo_edit_action(&self, _node: &Value) -> Option<RichAction> {
        #[cfg(windows)]
        if self.content.edit_images {
            return Some(RichAction::EditImage(crate::app::image_edit::Target {
                index: self.index,
                path: self.path.clone(),
                source: attr(_node, "src").into(),
            }));
        }
        None
    }

    fn edit_photo(&mut self, ui: &mut Ui<'_>, _node: &Value) {
        if let Some(edit) = self.photo_edit_action(_node) {
            *self.action = Some(edit);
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
        if active.is_some() {
            ui.set_drag_cursor(CursorIcon::ResizeHorizontal);
        } else if response.hovered() {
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
        // Copied into the note like any other placed image.
        if let Some(path) = ui.file_dialog_result(picker).and_then(|paths| paths.first()) {
            *self.action = Some(RichAction::PlaceItems {
                items: vec![crate::image_sources::ImageItem::File(path.clone())],
                target: noteboard_document::PlaceTarget::Cell {
                    slot: here(self.index, &self.path),
                    filled: noteboard_document::OnFilled::Replace,
                },
                confirm: false,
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
        ui.column().w_fill().gap(3).pl(8).pr(3).pt(5).pb(8).children(|ui| {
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
    if let Some(width) = width_change(ui, node, palette) {
        change = Some(CollectionChange::Width(width));
    }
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

fn width_change(ui: &mut Ui<'_>, node: &Value, palette: Palette) -> Option<&'static str> {
    let group = kind(node) == "imageCollection";
    let widths: &[&'static str] = if group { &WIDTHS } else { &PHOTO_WIDTHS };
    let mut change = None;
    ui.grid_cols(widths.len() as u32)
        .w_fill().gap(2).pt(4).pb(7)
        .children(|ui| {
            for &width in widths {
                let selected = image_width(node) == width;
                let name = if group { "整组宽度" } else { "图片宽度" };
                let label = format!("{name} {width}");
                let button = preset_button(ui, width, selected, palette)
                    .w_fill()
                    .metrics(30., 0., 5., 12., 16.)
                    .aria_label(&label)
                    .tooltip(&label);
                let button = if selected { button.aria_value("当前宽度") } else { button };
                if button.clicked() && !selected {
                    change = Some(width);
                }
            }
        });
    change
}

fn alignment_change(
    ui: &mut Ui<'_>,
    node: &Value,
    title: &str,
    palette: Palette,
) -> Option<&'static str> {
    ui.row().w_fill().pl(7).pr(3).py(5).gap(6).items_center().children(|ui| {
        ui.text(title).w_fill().text_size(13).text_color(palette.ink);
        for (alignment, label, icon) in ALIGNMENTS {
            let selected = image_alignment(node) == alignment;
            if preset_button(ui, label, selected, palette)
                .icon(icon).icon_only()
                .metrics(30., 0., 5., 12., 16.)
                .tooltip(label)
                .clicked() && !selected {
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
            .metrics(28., 0., 5., 12., 14.)
            .tooltip(shrink)
            .disabled(!can_shrink)
            .clicked();
        ui.text(value)
            .w(28)
            .tabular_nums(true)
            .text_size(12)
            .text_align(cpui::Align::Center);
        let plus = ui
            .button(grow)
            .ghost()
            .icon(IconName::Plus)
            .icon_only()
            .metrics(28., 0., 5., 12., 14.)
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
    let button = preset_button(ui, label, active, palette).tooltip(label);
    let button = if let Some(icon) = icon {
        button.icon(icon).icon_only().w(26).metrics(22., 0., 5., 11., 14.)
    } else {
        button.w(if label == "100%" { 38. } else { 33.5 }).metrics(27., 0., 5., 11., 14.)
    };
    button.clicked()
}

fn preset_button<'u, 'a>(
    ui: &'u mut Ui<'a>, label: &str, selected: bool, palette: Palette,
) -> cpui::Element<'u, 'a, cpui::Button> {
    let ink = if selected { palette.accent_strong } else { palette.ink };
    ui.button(label).ghost().colors(
        if selected { palette.active } else { Color::hex(0).alpha(0.) },
        if selected { palette.active } else { palette.hover },
        palette.active, ink, ink,
    )
}

fn here(block_index: usize, path: &[usize]) -> SemanticAnchor {
    SemanticAnchor { block_index, path: path.to_vec(), byte_in_value: 0 }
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

fn icon_button(ui: &mut Ui<'_>, label: &str, icon: IconName) -> bool {
    ui.button(label)
        .ghost()
        .icon(icon)
        .icon_only()
        .w(26)
        .metrics(22., 5., 5., 12., 14.)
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
                ui.icon(IconName::Image).size(22_f32.min(height).min(width)).text_color(palette.muted);
                if height >= 54. && width >= 72. {
                    ui.text(if read_only { "空白图片槽" } else { "添加图片" })
                        .text_size(12)
                        .text_color(palette.muted);
                }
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
                if let RichAction::BeginCaption(at) = action {
                    self.rich.open_caption(&self.document, at);
                    ui.request_repaint();
                } else {
                    self.action = Some(action);
                }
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
    fn photo_preview_keeps_natural_size_and_routes_edits_to_the_clicked_slot() {
        use cpui::accesskit::Role;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("山 景.png");
        image::RgbaImage::from_pixel(160, 90, image::Rgba([21, 84, 120, 255])).save(&file).unwrap();
        let src = reqwest::Url::from_file_path(&file).unwrap().to_string();
        let image = json!({"type":"image","attrs":{"src":src,"alt":"小图","width":"50%"}});
        let key = assets::Key::photo(&src, None).unwrap();
        for layout in ["single", "grid", "carousel"] {
            let node = if layout == "single" { image.clone() } else {
                json!({"type":"imageCollection","attrs":{"layout":layout,"columns":2},"content":[
                    {"type":"imageSlot","content":[image,{"type":"paragraph"}]}, slot("右侧图片")
                ]})
            };
            let mut note = Note {
                rich: RichView::new(),
                document: Document::open(Format::Markdown, &authored_block(&node)),
                action: None,
            };
            let mut theme = ThemeName::ChenGuang.theme();
            theme.motion = 0.;
            let mut context = Context::new(theme);
            let mut target = Offscreen::new(940., 560., 1.).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while !assets::ready(&key) {
                context.frame(&mut target, &mut note);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..4 { context.frame(&mut target, &mut note); }
            let center = button(&context, "小图");
            click(&mut context, &mut target, &mut note, center);
            assert!(note.rich.viewer.is_some(), "{layout} photo did not open");
            let preview_size = |cx: &Context| {
                let bounds = cx.accessibility().nodes.iter().find_map(|(_, node)| {
                    (node.role() == Role::Image && node.label() == Some("小图")).then(|| node.bounds()).flatten()
                }).expect("preview bitmap");
                (bounds.width().round() as u32, bounds.height().round() as u32)
            };
            assert_eq!(preview_size(&context), (160, 90), "{layout}");
            button(&context, "在独立图片标签页中打开");
            button(&context, "在文件夹中显示原图");
            if layout == "single" {
                let start = button(&context, "小图");
                context.input.pointer = Some(start);
                context.frame(&mut target, &mut note);
                context.input.down = true;
                context.input.pressed = true;
                context.frame(&mut target, &mut note);
                context.input.pointer = Some((start.0 + 51., start.1 + 17.));
                context.frame(&mut target, &mut note);
                context.input.down = false;
                context.input.released = true;
                context.frame(&mut target, &mut note);
                assert_eq!(button(&context, "小图"), (start.0 + 51., start.1 + 17.));
                context.input.keys.push(Key::Escape);
                for _ in 0..3 { context.frame(&mut target, &mut note); }
                assert!(note.rich.viewer.is_none() && note.action.is_none());
                click(&mut context, &mut target, &mut note, center);
                assert_eq!(button(&context, "小图"), start);
                let open = button(&context, "在独立图片标签页中打开");
                click(&mut context, &mut target, &mut note, open);
                assert!(matches!(note.action.take(), Some(RichAction::FollowLink(url)) if url == src));
                assert!(note.rich.viewer.is_none());
                click(&mut context, &mut target, &mut note, center);
            }
            for (label, size) in [("放大",(192,108)), ("顺时针旋转 90°",(108,192)), ("还原 100%",(160,90))] {
                let control = button(&context, label);
                click(&mut context, &mut target, &mut note, control);
                assert_eq!(preview_size(&context), size, "{layout}, {label}");
            }
            click(&mut context, &mut target, &mut note, (75., 150.));
            assert!(note.rich.viewer.is_none() && note.action.is_none());
            click(&mut context, &mut target, &mut note, center);
            #[cfg(windows)]
            {
                let edit = button(&context, "编辑图片");
                click(&mut context, &mut target, &mut note, edit);
                let Some(RichAction::EditImage(edit)) = note.action.take() else {
                    panic!("{layout} did not open the document image editor");
                };
                assert_eq!(&*edit.source, src);
                assert_eq!(edit.path, if layout == "single" { vec![] } else { vec![0, 0] });
                assert!(note.rich.viewer.is_none());
            }
        }
    }

    #[test]
    fn single_photo_hover_controls_resize_and_start_a_caption_without_moving_the_next_block() {
        use base64::Engine;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="crimson"/></svg>"#;
        let src = format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg));
        let node = json!({"type":"image","attrs":{"src":src,"alt":"山景","width":"50%","align":"center"}});
        let mut note = Note {
            rich: RichView::new(),
            document: Document::open(Format::Markdown, &format!("{}\n\n图后正文", authored_block(&node))),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(940., 560., 1.).unwrap();
        let key = assets::Key::photo(&src, None).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !assets::ready(&key) {
            context.frame(&mut target, &mut note);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..4 { context.frame(&mut target, &mut note); }
        let bounds = |cx: &Context, name: &str| {
            cx.accessibility().nodes.iter().find_map(|(_, item)| {
                (item.label() == Some(name) || item.value() == Some(name)).then(|| item.bounds()).flatten()
            }).unwrap_or_else(|| panic!("missing {name}"))
        };
        let frame = bounds(&context, "山景");
        let next = bounds(&context, "正文段落");
        let center = ((frame.x0 + frame.x1) as f32 * 0.5, (frame.y0 + frame.y1) as f32 * 0.5);
        context.input.pointer = Some(center);
        for _ in 0..4 { context.frame(&mut target, &mut note); }
        assert_eq!(next, bounds(&context, "正文段落"));
        let toolbar = bounds(&context, "编辑图注");
        let handle = bounds(&context, "拖拽拉伸调节图片尺寸");
        assert!((toolbar.y0 - frame.y0).abs() < 30., "{toolbar:?}, {frame:?}");
        assert!((handle.x1 - frame.x1).abs() < 8. && (handle.y1 - frame.y1).abs() < 8., "{handle:?}, {frame:?}");
        let corner = button(&context, "拖拽拉伸调节图片尺寸");
        let pixel = |position: (f32, f32)| {
            let snapshot = target.snapshot();
            snapshot.pixels[position.1 as usize * snapshot.width as usize + position.0 as usize] & 0xffffff
        };
        assert_ne!(pixel(corner), pixel(center), "resize handle is hidden beneath the bitmap");
        context.input.pointer = Some(corner);
        context.frame(&mut target, &mut note);
        context.input.down = true;
        context.input.pressed = true;
        context.frame(&mut target, &mut note);
        context.input.pointer = Some((corner.0 + 50., corner.1));
        context.frame(&mut target, &mut note);
        context.input.down = false;
        context.input.released = true;
        context.frame(&mut target, &mut note);
        let Some(RichAction::RewriteBlock { replacement: Some(image), .. }) = note.action.take() else {
            panic!("resize did not commit")
        };
        assert_eq!(image["attrs"]["width"], "60%");
        assert!(note.rich.viewer.is_none());
        context.input.pointer = Some(center);
        for _ in 0..4 { context.frame(&mut target, &mut note); }
        let caption = button(&context, "编辑图注");
        click(&mut context, &mut target, &mut note, caption);
        context.input.text = "日落".into();
        context.frame(&mut target, &mut note);
        let Some(RichAction::RewriteBlock { replacement: Some(image), .. }) = note.action.take() else {
            panic!("caption did not receive focus")
        };
        assert_eq!(image["attrs"]["caption"], "日落");
        assert!(note.rich.viewer.is_none());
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

        let (x, y) = button(&context, "Second");
        context.input.pointer = Some((x, y));
        context.frame(&mut target, &mut note);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut note);
        context.input.pointer = Some((x - 180., y));
        advance(&mut context, &mut target, &mut note, 24);
        assert!(caption(&context, "Second") && caption(&context, "Third"));
        context.input.down = false;
        context.input.released = true;
        advance(&mut context, &mut target, &mut note, 12);
        advance(&mut context, &mut target, &mut note, 360);
        assert!(caption(&context, "Third") && !caption(&context, "Second"));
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

    /// Presses the photo labelled `label`, moves to `to` and releases;
    /// a first pass pressing Escape mid-drag must leave no action.
    fn drag_photo(
        context: &mut Context,
        target: &mut Offscreen,
        note: &mut Note,
        label: &str,
        to: (f32, f32),
    ) -> Option<(noteboard_document::PlaceSource, noteboard_document::PlaceTarget)> {
        for cancel in [true, false] {
            let (x, y) = button(context, label);
            context.input.pointer = Some((x, y));
            context.frame(target, note);
            context.input.pressed = true;
            context.input.down = true;
            context.frame(target, note);
            context.input.pointer = Some(to);
            if cancel {
                context.input.push_key(Key::Escape);
            }
            context.frame(target, note);
            context.input.down = false;
            context.input.released = true;
            context.frame(target, note);
            if cancel {
                assert!(note.action.is_none(), "Escape cancels the drag");
            }
        }
        match note.action.take() {
            Some(RichAction::Place { source, target, .. }) => Some((source, target)),
            _ => None,
        }
    }

    fn applied(
        source: &str,
        (from, to): (noteboard_document::PlaceSource, noteboard_document::PlaceTarget),
        check: impl Fn(&[noteboard_document::Block])) {
        use crate::{
            format::{FileFormat, FileKind},
            rich::handle_rich_action,
            tab::Tab,
        };
        for file_kind in [FileKind::Markdown, FileKind::NoteBoard] {
            let mut tab = Tab::draft(1, FileFormat::draft(file_kind));
            let loaded = tab.ready_mut().unwrap();
            loaded.source.replace(0..0, source);
            loaded.sync_note().unwrap();
            let action = RichAction::Place { source: from.clone(), target: to.clone(), anchor: None };
            handle_rich_action(loaded, action).unwrap();
            check(loaded.note.as_ref().unwrap().document.block_slice());
            handle_rich_action(loaded, RichAction::History { redo: false }).unwrap();
            assert_eq!(loaded.source.text(), source);
        }
    }

    fn media_note(original: &Value) -> (String, Note, Context, Offscreen) {
        let source = format!("{}\n\nAfter the group.\n", authored_block(original));
        let mut note = Note {
            rich: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(760., 720., 1.).unwrap();
        for _ in 0..5 {
            context.frame(&mut target, &mut note);
        }
        (source, note, context, target)
    }

    #[test]
    fn placement_hover_opens_a_disclosure_after_an_uninterrupted_pause() {
        let image = json!({"type":"image","attrs":{"src":"fixtures/photo.png","alt":"Source","width":"25%"}});
        let disclosure = json!({"type":"disclosure","attrs":{"title":"Details","open":false},
            "content":[{"type":"paragraph","content":[{"type":"text","text":"Inside"}]}]});
        let source = format!("{}\n\n{}", authored_block(&image), authored_block(&disclosure));
        let mut note = Note {
            rich: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut context = Context::new(ThemeName::ChenGuang.theme());
        let mut target = Offscreen::new(760., 560., 1.).unwrap();
        context.input.time = Some(Instant::now());
        advance(&mut context, &mut target, &mut note, 0);
        let start = button(&context, "Source");
        let (x, y) = button(&context, "展开内容");
        let title = (x + 56., y);
        context.input.pointer = Some(start);
        context.frame(&mut target, &mut note);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut note);
        context.input.pointer = Some(title);
        advance(&mut context, &mut target, &mut note, 0);
        advance(&mut context, &mut target, &mut note, 500);
        context.input.pointer = Some(start);
        advance(&mut context, &mut target, &mut note, 10);
        context.input.pointer = Some(title);
        advance(&mut context, &mut target, &mut note, 10);
        advance(&mut context, &mut target, &mut note, 599);
        button(&context, "展开内容");
        advance(&mut context, &mut target, &mut note, 1);
        button(&context, "收起内容");
        context.input.push_key(Key::Escape);
        context.frame(&mut target, &mut note);
        context.input.down = false;
        advance(&mut context, &mut target, &mut note, 800);
        button(&context, "收起内容");
        assert_eq!(note.document.source(), source);
        assert!(note.action.is_none());
    }

    #[test]
    fn placement_hover_repeats_carousel_turns_and_restarts_on_direction_change() {
        let original = json!({"type":"imageCollection","attrs":{"layout":"carousel","width":"75%"},
            "content":[slot("First"),slot("Second"),slot("Third")]});
        let (source, mut note, mut context, mut target) = media_note(&original);
        context.input.time = Some(Instant::now());
        let (x, y) = button(&context, "First");
        let next = button(&context, "下一张图片");
        let previous = button(&context, "上一张图片");
        context.input.pointer = Some((x, y));
        context.frame(&mut target, &mut note);
        context.input.pressed = true;
        context.input.down = true;
        context.frame(&mut target, &mut note);
        // A vertical lift selects the photo drag instead of the carousel's swipe gesture.
        context.input.pointer = Some((x, y + 12.));
        context.frame(&mut target, &mut note);
        context.input.pointer = Some(next);
        advance(&mut context, &mut target, &mut note, 0);
        advance(&mut context, &mut target, &mut note, 599);
        button(&context, "First");
        advance(&mut context, &mut target, &mut note, 1);
        advance(&mut context, &mut target, &mut note, 360);
        button(&context, "Second");
        advance(&mut context, &mut target, &mut note, 240);
        advance(&mut context, &mut target, &mut note, 360);
        button(&context, "Third");
        // Staying on the disabled arrow stops at the end. Reversing takes a fresh pause.
        advance(&mut context, &mut target, &mut note, 700);
        button(&context, "Third");
        context.input.pointer = Some(previous);
        advance(&mut context, &mut target, &mut note, 0);
        advance(&mut context, &mut target, &mut note, 599);
        button(&context, "Third");
        advance(&mut context, &mut target, &mut note, 1);
        advance(&mut context, &mut target, &mut note, 360);
        button(&context, "Second");
        context.input.push_key(Key::Escape);
        context.frame(&mut target, &mut note);
        context.input.down = false;
        advance(&mut context, &mut target, &mut note, 800);
        button(&context, "Second");
        assert_eq!(note.document.source(), source);
        assert!(note.action.is_none());
    }

    #[test]
    fn dragging_between_paragraphs_stays_inside_quotes_and_callouts() {
        for kind in ["blockquote", "githubAlert"] {
            let original = json!({"type":kind,"content":[
                {"type":"paragraph","content":[{"type":"text","text":"Before"}]},
                {"type":"paragraph","content":[{"type":"text","text":"After"}]},
                {"type":"image","attrs":{"src":"fixtures/photo.png","alt":"Photo"}}
            ]});
            let (source, mut note, mut context, mut target) = media_note(&original);
            let paragraph = |index: usize| note.rich.block_controls.nested.iter()
                .find(|(at, _)| at.block_index == 0 && at.path == [index])
                .unwrap_or_else(|| panic!("missing {kind} paragraph {index}")).1;
            let (first, second) = (paragraph(0), paragraph(1));
            let to = (first.x + first.w * 0.5, (first.bottom() + second.y) * 0.5);
            let placed = drag_photo(&mut context, &mut target, &mut note, "Photo", to);
            applied(&source, placed.expect("drop inside the container"), |blocks| {
                let container = blocks[0].node.as_ref().unwrap();
                assert_eq!(container["type"], kind);
                let body = children(container);
                assert_eq!(body.len(), 3);
                assert_eq!(body[0]["content"][0]["text"], "Before");
                assert_eq!(body[1]["attrs"]["alt"], "Photo");
                assert_eq!(body[2]["content"][0]["text"], "After");
            });
        }
    }

    #[test]
    fn a_caption_only_slot_swaps_with_a_captioned_photo() {
        use noteboard_document::{OnFilled, PlaceTarget};
        let original = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2},
            "content":[slot("Photo"), {"type":"imageSlot","content":[
                {"type":"paragraph","content":[{"type":"text","text":"Old caption"}]}
            ]}]});
        let (source, mut note, mut context, mut target) = media_note(&original);
        let to = button(&context, "添加图片");
        let placed = drag_photo(&mut context, &mut target, &mut note, "Photo", to).unwrap();
        assert!(matches!(placed.1, PlaceTarget::Cell { filled: OnFilled::Swap, .. }));
        applied(&source, placed, |blocks| {
            let grid = blocks[0].node.as_ref().unwrap();
            assert_eq!(children(grid)[0], original["content"][1]);
            assert_eq!(children(grid)[1], slot("Photo"));
        });
    }

    #[test]
    fn dragging_a_carousel_photo_below_moves_it_out_and_drops_its_page() {
        use noteboard_document::{PlaceSource, PlaceTarget};
        let original = json!({"type":"imageCollection","attrs":{"layout":"carousel","columns":2},
            "content":[slot("First"),slot("Second")]});
        let (source, mut note, mut context, mut target) = media_note(&original);
        let (x, _) = button(&context, "First");
        let placed = drag_photo(&mut context, &mut target, &mut note, "First", (x, 540.));
        let Some((PlaceSource::Existing { image, copy: false }, place)) = &placed else {
            panic!("dropping below the carousel should move the photo, got {placed:?}");
        };
        assert_eq!(image.path, [0, 0]);
        assert!(matches!(place, PlaceTarget::Boundary { .. }));
        applied(&source, placed.unwrap(), |blocks| {
            let group = blocks[0].node.as_ref().unwrap();
            assert_eq!(children(group), [slot("Second")]);
            let moved = blocks[1..].iter().filter_map(|block| block.node.as_ref())
                .find(|node| node["type"] == "image").expect("the photo stands on its own");
            assert_eq!(moved["attrs"]["alt"], "First");
        });
    }

    #[test]
    fn dragging_a_grid_photo_onto_another_swaps_them() {
        use noteboard_document::{OnFilled, PlaceTarget};
        let original = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2},
            "content":[slot("First"),slot("Second")]});
        let (source, mut note, mut context, mut target) = media_note(&original);
        let to = button(&context, "Second");
        let placed = drag_photo(&mut context, &mut target, &mut note, "First", to);
        let Some((_, PlaceTarget::Cell { slot: cell, filled: OnFilled::Swap })) = &placed else {
            panic!("dropping on a filled cell should swap, got {placed:?}");
        };
        assert_eq!(cell.path, [1]);
        applied(&source, placed.unwrap(), |blocks| {
            let group = blocks[0].node.as_ref().unwrap();
            assert_eq!(children(group), [slot("Second"), slot("First")]);
        });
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

    #[test]
    fn a_caret_on_a_new_empty_carousel_page_does_not_pin_the_scroll_position() {
        let collection = json!({"type":"imageCollection","attrs":{"layout":"carousel","columns":1},
            "content":[{"type":"imageSlot"}]});
        let source = format!("{}{}", authored_block(&collection), "\n\n正文".repeat(80));
        let mut note = Note {
            rich: RichView::new(),
            document: Document::open(Format::Markdown, &source),
            action: None,
        };
        let mut theme = ThemeName::ChenGuang.theme();
        theme.motion = 0.;
        let mut context = Context::new(theme);
        let mut target = Offscreen::new(940., 560., 1.).unwrap();
        for _ in 0..4 { context.frame(&mut target, &mut note); }
        // Where a rewrite of the collection leaves the caret: on the node
        // itself, which draws no text that could take keyboard focus.
        note.rich.editor.set_caret(SemanticAnchor { block_index: 0, path: Vec::new(), byte_in_value: 0 });
        for _ in 0..3 { context.frame(&mut target, &mut note); }
        assert_eq!(note.rich.editor.focus_block(), Some(0));
        context.input.pointer = Some((470., 300.));
        for _ in 0..6 {
            context.input.scroll = 120.;
            context.frame(&mut target, &mut note);
        }
        context.input.scroll = 0.;
        for _ in 0..4 { context.frame(&mut target, &mut note); }
        assert!(note.rich.scroll.offset > 500., "scrolled back to {}", note.rich.scroll.offset);
    }

    #[test]
    fn caption_placeholders_open_in_place_and_grid_hover_keeps_the_row_height() {
        use base64::Engine;
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="teal"/></svg>"#;
        let src = format!("data:image/svg+xml;base64,{}", base64::engine::general_purpose::STANDARD.encode(svg));
        let image = json!({"type":"image","attrs":{"src":src,"alt":"山景","width":"50%"}});
        let grid = json!({"type":"imageCollection","attrs":{"layout":"grid","columns":2},"content":[
            {"type":"imageSlot","content":[image.clone()]}, {"type":"imageSlot"}
        ]});
        let table = "| 甲 | 乙 |\n| --- | --- |\n| 1 | 2 |".to_owned();
        let key = assets::Key::photo(&src, None).unwrap();
        // A placeholder and its centered text can share the same label.
        let bounds = |cx: &Context, name: &str| {
            cx.accessibility().nodes.iter().filter_map(|(_, item)| {
                (item.label() == Some(name) || item.value() == Some(name)).then(|| item.bounds()).flatten()
            }).max_by(|a, b| a.height().total_cmp(&b.height())).unwrap_or_else(|| panic!("missing {name}"))
        };
        for (block, label) in [(authored_block(&image), "添加图注"), (table, "添加表注"), (authored_block(&grid), "")] {
            let mut note = Note {
                rich: RichView::new(),
                document: Document::open(Format::Markdown, &format!("{block}\n\n后面的正文")),
                action: None,
            };
            let mut theme = ThemeName::ChenGuang.theme();
            theme.motion = 0.;
            let mut context = Context::new(theme);
            let mut target = Offscreen::new(940., 560., 1.).unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            while label != "添加表注" && !assets::ready(&key) {
                context.frame(&mut target, &mut note);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            for _ in 0..4 { context.frame(&mut target, &mut note); }
            let before = bounds(&context, "正文段落");
            if label.is_empty() {
                let photo = bounds(&context, "山景");
                let empty = bounds(&context, "添加图片");
                assert_eq!((empty.y0, empty.y1), (photo.y0, photo.y1));
                context.input.pointer = Some(button(&context, "山景"));
                for _ in 0..4 { context.frame(&mut target, &mut note); }
                assert_eq!(before, bounds(&context, "正文段落"), "hovering a grid cell resized its row");
                continue;
            }
            let add = button(&context, label);
            click(&mut context, &mut target, &mut note, add);
            assert!(note.rich.caption_draft.is_some(), "{label} did not open the caption editor");
            assert!((bounds(&context, "正文段落").y0 - before.y0).abs() < 0.5, "{label} moved the next block");
        }
    }
}
