mod layout;
#[cfg(test)]
mod tests;

use cpui::{Bitmap, CursorIcon, Font, IconName, Key, Rect, Response, Shortcut, Style, Ui};
use noteboard_preview::{
    pages::{PageEvent, PageReader, PageRequest, TextPosition},
    pdf_text::PageText,
};
use std::{collections::VecDeque, ops::Range, path::Path};

use layout::{Anchor, Layout, MAX_PAGES, PAGE_GAP, TRACK, Viewport};

const TEXT_BUDGET: usize = 32 * 1024 * 1024;
const IMMEDIATE_TEXT_PAGES: usize = 4;
const PIXEL_BUDGET: usize = 64 * 1024 * 1024;
const CACHE_PAGES: usize = 24;
const CACHE_BITMAPS: usize = 72;

#[derive(Clone, Copy)]
enum Drag {
    Text,
    Vertical(f64),
    Horizontal(f64),
}

struct BitmapPage {
    request: PageRequest,
    pixels: Result<Bitmap, String>,
    bytes: usize,
}

#[derive(Default)]
pub(super) struct PdfView {
    reader: Option<PageReader>,
    layout: Option<Layout>,
    suspended_anchor: Option<Anchor>,
    view: Viewport,
    page: u32,
    entry: String,
    zoom: Option<f64>,
    requested_zoom: Option<f64>,
    error: Option<String>,
    notice: Option<String>,
    bitmaps: VecDeque<BitmapPage>,
    bitmap_bytes: usize,
    text: VecDeque<(u32, PageText)>,
    text_bytes: usize,
    selection_allowed: bool,
    selection: Option<(TextPosition, TextPosition)>,
    drag: Option<Drag>,
    last_requests: (Vec<PageRequest>, Vec<u32>),
    visible_bitmaps: Vec<PageRequest>,
}

impl PdfView {
    pub fn status_text(&self) -> String {
        self.layout.as_ref().map_or_else(
            || "PDF".into(),
            |layout| {
                format!(
                    "{} / {}　{:.0}%　PDF",
                    self.page + 1,
                    layout.count,
                    self.zoom() * 100.0
                )
            },
        )
    }

    pub fn zoom_by(&mut self, factor: f32) {
        let previous = self.requested_zoom.unwrap_or_else(|| self.zoom());
        self.requested_zoom = Some((previous * f64::from(factor)).clamp(0.125, 8.0));
    }

    pub fn reset_zoom(&mut self) {
        self.requested_zoom = Some(1.0);
    }

    pub fn suspend(&mut self) {
        if let Some(layout) = self.layout.take() {
            self.suspended_anchor = Some(
                self.view
                    .anchor(&layout, (self.view.width / 2.0, self.view.height / 2.0)),
            );
        }
        self.reader = None;
        self.bitmaps.clear();
        self.bitmap_bytes = 0;
        self.text.clear();
        self.text_bytes = 0;
        self.last_requests = Default::default();
        self.visible_bitmaps.clear();
        self.drag = None;
    }

    pub fn ui(&mut self, ui: &mut Ui<'_>, path: &Path, width: f32, height: f32) {
        let body = height.max(1.0);
        let previous = self.view;
        let anchor = self
            .layout
            .as_ref()
            .map(|layout| previous.anchor(layout, (previous.width / 2.0, previous.height / 2.0)));
        let sizes_changed = self.poll(ui, path);
        if let Some(message) = &self.error {
            ui.text(message);
            return;
        }
        let Some(layout) = &self.layout else {
            ui.text("正在打开 PDF…").muted();
            return;
        };
        if let Some(zoom) = self.requested_zoom.take() {
            self.zoom = Some(zoom);
        }
        self.view.width = (f64::from(width) - TRACK).max(1.0);
        self.view.height = (f64::from(body) - TRACK).max(1.0);
        self.view.scale = layout.scale(self.view.width, self.zoom());
        let resumed = self.suspended_anchor.take();
        if (resumed.is_some()
            || previous.width != self.view.width
            || previous.height != self.view.height
            || previous.scale != self.view.scale
            || sizes_changed)
            && let Some(anchor) = resumed.or(anchor)
        {
            self.view.restore(
                layout,
                anchor,
                (self.view.width / 2.0, self.view.height / 2.0),
            );
        } else {
            self.view.clamp(layout);
        }

        let mut pages = self.view.page_requests(layout, ui.scale_factor());
        let response = ui
            .container(Style::stack().size(width, body).overflow_hidden())
            .children(|ui| {
                self.draw_pages(ui, &pages);
                ui.canvas(width, body)
                    .keys(&[
                        Key::Copy,
                        Key::PageDown,
                        Key::PageUp,
                        Key::Home,
                        Key::End,
                        Key::Escape,
                    ])
                    .aria_role(cpui::accesskit::Role::Document)
                    .aria_label("PDF 页视图")
                    .paint(|p| self.paint_overlay(p))
            });
        let affected = self.input(ui, response);
        if self.selection_allowed && self.selection.is_some_and(|(a, b)| a != b) {
            ui.context_menu(&response).children(|ui| {
                if ui.menu_item("复制所选文字").clicked() {
                    self.copy_selection();
                }
            });
        }
        if affected {
            if let Some(layout) = &self.layout {
                pages = self.view.page_requests(layout, ui.scale_factor());
            }
            ui.request_repaint();
        }
        self.request_pages(pages);
    }

    fn zoom(&self) -> f64 {
        self.zoom.unwrap_or(1.0)
    }

    fn poll(&mut self, ui: &mut Ui<'_>, path: &Path) -> bool {
        if self.reader.is_none() && self.error.is_none() {
            let waker = ui.waker();
            match PageReader::start(path.to_path_buf(), move || waker.wake()) {
                Ok(reader) => self.reader = Some(reader),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        let Some(reader) = &self.reader else {
            return false;
        };
        let events: Vec<_> = reader.events().take(8).collect();
        if events.len() == 8 {
            ui.request_repaint();
        }
        let mut sizes_changed = false;
        for event in events {
            match event {
                PageEvent::Opened {
                    count,
                    first_size,
                    selection_allowed,
                } => {
                    if count > MAX_PAGES {
                        self.reader = None;
                        self.error = Some("PDF 页数超出预览范围".into());
                        break;
                    }
                    if self
                        .layout
                        .as_ref()
                        .is_none_or(|l| l.count != count || l.first != first_size)
                    {
                        self.layout = Some(Layout::new(count, first_size));
                        if self.suspended_anchor.is_none() {
                            self.page = 0;
                            self.view.x = 0.0;
                            self.view.y = 0.0;
                            self.selection = None;
                        } else {
                            self.page = self.page.min(count - 1);
                        }
                    }
                    self.selection_allowed = selection_allowed;
                    self.entry = (self.page + 1).to_string();
                }
                PageEvent::Failed(message) => self.error = Some(message),
                PageEvent::Page {
                    request,
                    size,
                    bitmap,
                } => {
                    if let Some(size) = size {
                        sizes_changed |= self.update_size(request.index, size);
                    }
                    self.remember_bitmap(request, bitmap);
                }
                PageEvent::Sizes(sizes) => {
                    for (index, size) in sizes {
                        sizes_changed |= self.update_size(index, size);
                    }
                }
                PageEvent::Text(index, result) => {
                    self.remember_text(index, result.unwrap_or_default())
                }
                PageEvent::Copied(Ok(text)) if !text.is_empty() => ui.copy_text(text),
                PageEvent::Copied(Err(message)) => self.notice = Some(message),
                PageEvent::Copied(Ok(_)) => {}
            }
        }
        sizes_changed
    }

    fn update_size(&mut self, index: u32, size: noteboard_preview::pdf::PageSize) -> bool {
        let Some(layout) = self.layout.as_mut() else {
            return false;
        };
        let changed = layout.size(index) != size;
        layout.update(index, size);
        changed
    }

    pub(super) fn status_controls(&mut self, ui: &mut Ui<'_>) {
        let Some(layout) = self.layout.as_ref() else {
            ui.text("PDF").text_size(12).muted();
            return;
        };
        let count = layout.count;
        let input = ui
            .text_input(&mut self.entry)
            .w((count.to_string().len().max(2) * 8 + 14) as f32)
            .aria_label("转到 PDF 页码")
            .tooltip("输入页码后按 Enter 跳转")
            .response();
        if input.submitted() {
            if let Some(target) = self
                .entry
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|p| (1..=count).contains(p))
            {
                self.page = target - 1;
                self.view.jump(layout, self.page);
                self.notice = None;
                ui.request_repaint();
            } else {
                self.notice = Some(format!("请输入 1 至 {count} 的页码"));
            }
        }
        if !input.focused() || input.submitted() {
            self.entry = (self.page + 1).to_string();
        }
        ui.text(format_args!("/ {count}")).text_size(12).muted();
        let zoom = self.zoom();
        if ui
            .button("缩小")
            .icon(IconName::Minus)
            .icon_only()
            .small()
            .ghost()
            .tooltip("缩小")
            .disabled(zoom <= 0.125)
            .clicked()
        {
            self.zoom_by(1.0 / 1.2);
            ui.request_repaint();
        }
        if ui
            .button(format!("{:.0}%", zoom * 100.))
            .small()
            .ghost()
            .tooltip("适合宽度")
            .clicked()
        {
            self.reset_zoom();
            ui.request_repaint();
        }
        if ui
            .button("放大")
            .icon(IconName::Plus)
            .icon_only()
            .small()
            .ghost()
            .tooltip("放大")
            .disabled(zoom >= 8.0)
            .clicked()
        {
            self.zoom_by(1.2);
            ui.request_repaint();
        }
        if let Some(message) = &self.notice {
            ui.text(message)
                .text_size(12)
                .muted()
                .truncate()
                .tooltip(message);
        }
    }

    fn draw_pages(&self, ui: &mut Ui<'_>, pages: &[PageRequest]) {
        let Some(layout) = &self.layout else {
            return;
        };
        ui.container(
            Style::stack()
                .size(self.view.width as f32, self.view.height as f32)
                .bg(ui.theme().muted)
                .overflow_hidden(),
        )
        .children(|ui| {
            for index in self.view.visible(layout) {
                let rect = self.view.rect(layout, index);
                if let Some(drawable) = clip(rect, self.view.width as f32, self.view.height as f32)
                {
                    let bitmap = self
                        .bitmaps
                        .iter()
                        .find(|page| page.request.index == index && page.request.raster.is_full());
                    let scale = ui.scale_factor();
                    // Round once for the page, then share physical edges between tiles.
                    let width = (rect.w * scale).round() / scale;
                    let height = (rect.h * scale).round() / scale;
                    if let Some(Ok(bitmap)) = bitmap.map(|page| &page.pixels) {
                        ui.image(bitmap)
                            .size(width, height)
                            .offset(rect.x, rect.y)
                            .alt(format_args!("PDF 第 {} 页", index + 1));
                    } else {
                        let label = bitmap
                            .and_then(|page| page.pixels.as_ref().err())
                            .map_or_else(|| format!("正在加载第 {} 页…", index + 1), Clone::clone);
                        // Large placeholders are clipped before being sent to the painter.
                        ui.canvas(self.view.width as f32, self.view.height as f32)
                            .paint(|p| {
                                p.rect(drawable, p.theme().surface);
                                if drawable.h > 28.0 && drawable.w > 100.0 {
                                    p.text(
                                        Font::ui(13.0),
                                        (drawable.x + 12.0, drawable.y + 12.0),
                                        label,
                                        p.theme().muted_foreground,
                                    );
                                }
                            });
                    }
                    for request in pages
                        .iter()
                        .filter(|r| r.index == index && !r.raster.is_full())
                    {
                        let Some(Ok(tile)) = self
                            .bitmaps
                            .iter()
                            .find(|b| b.request == *request)
                            .map(|b| &b.pixels)
                        else {
                            continue;
                        };
                        let r = request.raster;
                        let sx = width / r.page_width as f32;
                        let sy = height / r.page_height as f32;
                        ui.image(tile)
                            .size(r.width as f32 * sx, r.height as f32 * sy)
                            .offset(rect.x + r.x as f32 * sx, rect.y + r.y as f32 * sy);
                    }
                }
            }
        });
    }

    fn paint_overlay(&self, p: &mut cpui::Painter<'_>) {
        let Some(layout) = &self.layout else {
            return;
        };
        if let Some((start, end)) = self.selection.filter(|(a, b)| a != b) {
            let (start, end) = (start.min(end), start.max(end));
            for page in self.view.visible(layout) {
                let Some(text) = self.text_at(page) else {
                    continue;
                };
                let Some(range) = selection_on(page, text.len(), start, end) else {
                    continue;
                };
                let rect = self.view.rect(layout, page);
                for area in text.rectangles(range) {
                    let glyph = Rect::new(
                        rect.x + area.left * rect.w,
                        rect.y + area.top * rect.h,
                        (area.right - area.left) * rect.w,
                        (area.bottom - area.top) * rect.h,
                    );
                    if let Some(clipped) =
                        clip(glyph, self.view.width as f32, self.view.height as f32)
                    {
                        p.rect(clipped, p.theme().accent.alpha(0.30));
                    }
                }
            }
        }
        for bar in [self.vertical_bar(layout), self.horizontal_bar(layout)]
            .into_iter()
            .flatten()
        {
            p.rounded(bar, 4.0, p.theme().muted_foreground.alpha(0.58));
        }
    }

    fn input(&mut self, ui: &mut Ui<'_>, response: Response) -> bool {
        let Some(layout) = &self.layout else {
            return false;
        };
        let mut refresh = false;
        let pinch = ui.pinch_on(&response);
        let input = ui.input();
        let command = input.command;
        let pointer = input.pointer.map(|(x, y)| {
            (
                f64::from(x - response.rect().x),
                f64::from(y - response.rect().y),
            )
        });
        if let Some(pinch) = pinch {
            let point = (f64::from(pinch.center.0), f64::from(pinch.center.1));
            // Windows wheel deltas include the user's lines-per-notch preference.
            // Keep a discrete step consistent with the buttons, without quantizing
            // precision touchpad input or true two-finger pinch factors.
            let factor = f64::from(pinch.factor);
            let factor = if input.scroll_notches {
                factor.clamp(1.0 / 1.2, 1.2)
            } else {
                factor
            };
            let zoom = (self.zoom() * factor).clamp(0.125, 8.0);
            let anchor = self.view.anchor(layout, point);
            self.view.scale = layout.scale(self.view.width, zoom);
            self.view.restore(layout, anchor, point);
            self.zoom = Some(zoom);
            refresh = true;
        } else if response.hovered() && (input.scroll != 0.0 || input.scroll_x != 0.0) {
            self.view.x += f64::from(input.scroll_x);
            if input.shift {
                self.view.x += f64::from(input.scroll);
            } else {
                self.view.y += f64::from(input.scroll);
            }
            self.view.clamp(layout);
            self.page = layout.page_at(self.view.y + PAGE_GAP, self.view.scale);
            refresh = true;
        }

        let hit = pointer.and_then(|point| self.text_position(point));
        if let Some((x, y)) = pointer {
            let vertical = x >= self.view.width && y < self.view.height;
            let horizontal = y >= self.view.height && x < self.view.width;
            if input.pressed && response.hovered() {
                self.drag = if vertical {
                    self.vertical_bar(layout)
                        .map(|bar| Drag::Vertical(grip(y, bar.y, bar.h)))
                } else if horizontal {
                    self.horizontal_bar(layout)
                        .map(|bar| Drag::Horizontal(grip(x, bar.x, bar.w)))
                } else {
                    let anchor = hit.map(|position| {
                        if input.shift {
                            self.selection.map_or(position, |value| value.0)
                        } else {
                            position
                        }
                    });
                    self.selection = anchor.zip(hit);
                    hit.map(|_| Drag::Text)
                };
                refresh = true;
            }
            if (input.down || input.released)
                && let Some(drag) = self.drag
            {
                match drag {
                    Drag::Text => {
                        if let (Some((anchor, head)), Some(hit)) = (self.selection, hit)
                            && head != hit
                        {
                            self.selection = Some((anchor, hit));
                            refresh = true;
                        }
                    }
                    Drag::Vertical(grip) => {
                        let Some(bar) = self.vertical_bar(layout) else {
                            return refresh;
                        };
                        self.view.y = drag_offset(
                            y,
                            grip,
                            self.view.height,
                            f64::from(bar.h),
                            self.view.max_y(layout),
                        );
                        self.page = layout.page_at(self.view.y + PAGE_GAP, self.view.scale);
                        refresh = true;
                    }
                    Drag::Horizontal(grip) => {
                        let Some(bar) = self.horizontal_bar(layout) else {
                            return refresh;
                        };
                        let max_x = self.view.max_x(layout);
                        self.view.x =
                            drag_offset(x, grip, self.view.width, f64::from(bar.w), 2.0 * max_x)
                                - max_x;
                        refresh = true;
                    }
                }
            }
        }
        if input.released || input.cancel {
            self.drag = None;
        }
        if response.hovered() && (hit.is_some() || matches!(self.drag, Some(Drag::Text))) {
            ui.set_cursor(CursorIcon::Text);
        }
        if ui.key_pressed_on(&response, Key::Copy) {
            self.copy_selection();
        }
        if ui.key_pressed_on(&response, Key::Escape) {
            self.selection = None;
            refresh = true;
        }
        let movement = if command {
            None
        } else if ui.key_pressed_on(&response, Key::PageDown) {
            Some(self.view.y + self.view.height * 0.92)
        } else if ui.key_pressed_on(&response, Key::PageUp) {
            Some(self.view.y - self.view.height * 0.92)
        } else if ui.key_pressed_on(&response, Key::Home) {
            Some(0.0)
        } else if ui.key_pressed_on(&response, Key::End) {
            Some(self.view.max_y(layout))
        } else {
            None
        };
        if let Some(y) = movement {
            self.view.y = y;
            self.view.clamp(layout);
            self.page = layout.page_at(self.view.y + PAGE_GAP, self.view.scale);
            refresh = true;
        }
        if response.focused() || response.hovered() {
            if ui.shortcut_pressed(Shortcut::command('='))
                || ui.shortcut_pressed(Shortcut::command('+'))
                || ui.shortcut_pressed(Shortcut::command('=').shift())
                || ui.shortcut_pressed(Shortcut::command('+').shift())
            {
                self.zoom_by(1.2);
                refresh = true;
            } else if ui.shortcut_pressed(Shortcut::command('-')) {
                self.zoom_by(1.0 / 1.2);
                refresh = true;
            } else if ui.shortcut_pressed(Shortcut::command('0')) {
                self.reset_zoom();
                refresh = true;
            }
        }
        refresh
    }

    fn vertical_bar(&self, layout: &Layout) -> Option<Rect> {
        let (y, height) = thumb(self.view.y, self.view.max_y(layout), self.view.height)?;
        Some(Rect::new(
            self.view.width as f32 + 3.0,
            y as f32,
            7.0,
            height as f32,
        ))
    }

    fn horizontal_bar(&self, layout: &Layout) -> Option<Rect> {
        let max = self.view.max_x(layout);
        let (x, width) = thumb(self.view.x + max, 2.0 * max, self.view.width)?;
        Some(Rect::new(
            x as f32,
            self.view.height as f32 + 3.0,
            width as f32,
            7.0,
        ))
    }

    fn copy_selection(&self) {
        if let (Some(reader), Some((a, b))) = (&self.reader, self.selection)
            && a != b
        {
            reader.copy(a, b);
        }
    }

    fn request_pages(&mut self, pages: Vec<PageRequest>) {
        let Some(reader) = &self.reader else {
            return;
        };
        self.visible_bitmaps = pages;
        let render: Vec<_> = self
            .visible_bitmaps
            .iter()
            .copied()
            .filter(|request| !self.bitmaps.iter().any(|page| page.request == *request))
            .collect();
        let text: Vec<_> = self
            .visible_bitmaps
            .iter()
            .filter(|request| request.raster.is_full())
            .take(IMMEDIATE_TEXT_PAGES)
            .map(|request| request.index)
            .filter(|&index| self.selection_allowed && self.text_at(index).is_none())
            .collect();
        if self.last_requests.0 != render || self.last_requests.1 != text {
            reader.request(&render, &text);
            self.last_requests = (render, text);
        }
    }

    fn remember_bitmap(
        &mut self,
        request: PageRequest,
        result: Result<noteboard_preview::Pixels, String>,
    ) {
        // An in-flight render can finish after a zoom or monitor change.
        if !self.last_requests.0.contains(&request) {
            return;
        }
        if let Some(old) = self.bitmaps.iter().position(|page| {
            page.request == request
                || (page.request.index == request.index
                    && page.request.raster.is_full()
                    && request.raster.is_full())
        }) {
            self.bitmap_bytes -= self.bitmaps.remove(old).expect("PDF bitmap index").bytes;
        }
        let bytes = result.as_ref().map_or(0, |pixels| pixels.bytes());
        let pixels = result.and_then(|p| {
            Bitmap::from_rgba(p.width, p.height, p.rgba).ok_or_else(|| "PDF 位图尺寸无效".into())
        });
        self.bitmap_bytes += bytes;
        self.bitmaps.push_back(BitmapPage {
            request,
            pixels,
            bytes,
        });
        while self.bitmap_bytes > PIXEL_BUDGET || self.bitmaps.len() > CACHE_BITMAPS {
            let victim = self
                .bitmaps
                .iter()
                .position(|page| !self.visible_bitmaps.contains(&page.request))
                .unwrap_or(0);
            self.bitmap_bytes -= self
                .bitmaps
                .remove(victim)
                .expect("PDF bitmap victim")
                .bytes;
        }
    }

    fn remember_text(&mut self, index: u32, page: PageText) {
        if let Some(old) = self.text.iter().position(|(page, _)| *page == index) {
            self.text_bytes -= self.text.remove(old).expect("PDF text index").1.bytes();
        }
        self.text_bytes += page.bytes();
        self.text.push_back((index, page));
        while self.text_bytes > TEXT_BUDGET || self.text.len() > CACHE_PAGES {
            if let Some((_, page)) = self.text.pop_front() {
                self.text_bytes -= page.bytes();
            }
        }
    }

    fn text_at(&self, index: u32) -> Option<&PageText> {
        self.text
            .iter()
            .find_map(|(page, text)| (*page == index).then_some(text))
    }

    fn text_position(&self, (x, y): (f64, f64)) -> Option<TextPosition> {
        let layout = self.layout.as_ref()?;
        if !self.selection_allowed
            || x < 0.0
            || x >= self.view.width
            || y < 0.0
            || y >= self.view.height
        {
            return None;
        }
        let index = layout.page_at(self.view.y + y, self.view.scale);
        let rect = self.view.rect(layout, index);
        let x = (x as f32 - rect.x) / rect.w;
        let y = (y as f32 - rect.y) / rect.h;
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return None;
        }
        let offset = self
            .text_at(index)?
            .position_at(x, y, (7.0 / rect.w, 4.0 / rect.h))?;
        Some(TextPosition {
            page: index,
            offset,
        })
    }
}

fn selection_on(
    page: u32,
    length: usize,
    start: TextPosition,
    end: TextPosition,
) -> Option<Range<usize>> {
    if !(start.page..=end.page).contains(&page) {
        return None;
    }
    let from = if page == start.page { start.offset } else { 0 };
    let to = if page == end.page { end.offset } else { length };
    Some(from..to)
}

fn clip(rect: Rect, width: f32, height: f32) -> Option<Rect> {
    let (x, y) = (rect.x.max(0.0), rect.y.max(0.0));
    let (r, b) = (rect.right().min(width), rect.bottom().min(height));
    (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
}

fn thumb(offset: f64, max: f64, length: f64) -> Option<(f64, f64)> {
    if max <= 0.5 || length <= 6.0 {
        return None;
    }
    let available = length - 4.0;
    let size = (available * length / (length + max)).clamp(20.0_f64.min(available), available);
    Some((2.0 + offset / max * (available - size), size))
}

fn grip(position: f64, start: f32, size: f32) -> f64 {
    let (start, size) = (f64::from(start), f64::from(size));
    if (start..=start + size).contains(&position) {
        position - start
    } else {
        size / 2.0
    }
}

fn drag_offset(position: f64, grip: f64, length: f64, size: f64, max: f64) -> f64 {
    let travel = length - size - 4.0;
    if travel <= 0.0 {
        return 0.0;
    }
    ((position - grip - 2.0) / travel).clamp(0.0, 1.0) * max
}
