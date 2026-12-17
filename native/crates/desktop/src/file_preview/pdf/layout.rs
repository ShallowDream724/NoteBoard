use cpui::Rect;
use noteboard_preview::{
    pages::PageRequest,
    pdf::{PageRaster, PageSize},
};
use std::{collections::HashMap, ops::Range};

use super::{CACHE_PAGES, PIXEL_BUDGET, clip};

const TILE: u32 = 768;
const FULL_PAGE_PIXELS: u64 = 6 * 1024 * 1024;

pub(super) const PAGE_GAP: f64 = 12.0;
pub(super) const TRACK: f64 = 12.0;
const FIT_LIMIT: f64 = 960.0;
pub(super) const MAX_PAGES: u32 = 1_000_000;

pub(super) struct Layout {
    pub count: u32,
    pub first: PageSize,
    sizes: HashMap<u32, PageSize>,
    heights: Vec<f64>,
    widest: f64,
    tallest: f64,
}

impl Layout {
    pub fn new(count: u32, first: PageSize) -> Self {
        Self {
            count,
            first,
            sizes: HashMap::new(),
            heights: vec![0.0; count as usize + 1],
            widest: f64::from(first.width),
            tallest: f64::from(first.height),
        }
    }

    pub fn update(&mut self, page: u32, size: PageSize) {
        if page >= self.count || self.size(page) == size {
            return;
        }
        let change = f64::from(size.height) - f64::from(self.size(page).height);
        self.widest = self.widest.max(f64::from(size.width));
        self.tallest = self.tallest.max(f64::from(size.height));
        if size == self.first {
            self.sizes.remove(&page);
        } else {
            self.sizes.insert(page, size);
        }
        // Store deltas from the provisional first-page height. Prefix sums
        // place any page without scanning the pages already traversed.
        let mut index = page as usize + 1;
        while index < self.heights.len() {
            self.heights[index] += change;
            index += index & index.wrapping_neg();
        }
    }

    pub fn size(&self, page: u32) -> PageSize {
        self.sizes.get(&page).copied().unwrap_or(self.first)
    }

    pub fn scale(&self, width: f64, zoom: f64) -> f64 {
        let fit = (width - 2.0 * PAGE_GAP).clamp(1.0, FIT_LIMIT) / f64::from(self.first.width);
        (fit * zoom).min(1e6 / self.widest.max(self.tallest))
    }

    pub fn start(&self, page: u32, scale: f64) -> f64 {
        let mut index = page as usize;
        let mut height = f64::from(page) * f64::from(self.first.height);
        while index > 0 {
            height += self.heights[index];
            index &= index - 1;
        }
        height * scale + f64::from(page + 1) * PAGE_GAP
    }

    pub fn page_at(&self, y: f64, scale: f64) -> u32 {
        let mut low = 0;
        let mut high = self.count;
        while low + 1 < high {
            let mid = (low + high) / 2;
            if self.start(mid, scale) <= y {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }

    fn page_left(&self, page: u32, scale: f64, width: f64) -> f64 {
        let page_width = f64::from(self.size(page).width) * scale;
        (width - page_width) / 2.0
    }

    fn content_width(&self, width: f64, scale: f64) -> f64 {
        width.max(self.widest * scale + 2.0 * PAGE_GAP)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Viewport {
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1.0,
            height: 1.0,
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Anchor {
    page: u32,
    x: f64,
    y: f64,
}

impl Viewport {
    pub fn rect(self, layout: &Layout, page: u32) -> Rect {
        let PageSize { width, height } = layout.size(page);
        Rect::new(
            (layout.page_left(page, self.scale, self.width) - self.x) as f32,
            (layout.start(page, self.scale) - self.y) as f32,
            (f64::from(width) * self.scale) as f32,
            (f64::from(height) * self.scale) as f32,
        )
    }

    pub fn anchor(self, layout: &Layout, point: (f64, f64)) -> Anchor {
        let page = layout.page_at(self.y + point.1, self.scale);
        Anchor {
            page,
            x: (self.x + point.0 - layout.page_left(page, self.scale, self.width)) / self.scale,
            y: (self.y + point.1 - layout.start(page, self.scale)) / self.scale,
        }
    }

    pub fn restore(&mut self, layout: &Layout, anchor: Anchor, point: (f64, f64)) {
        let page = anchor.page.min(layout.count - 1);
        self.x = layout.page_left(page, self.scale, self.width) + anchor.x * self.scale - point.0;
        self.y = layout.start(page, self.scale) + anchor.y * self.scale - point.1;
        self.clamp(layout);
    }

    pub fn clamp(&mut self, layout: &Layout) {
        let max_x = self.max_x(layout);
        self.x = self.x.clamp(-max_x, max_x);
        self.y = self.y.clamp(0.0, self.max_y(layout));
    }

    pub fn max_x(self, layout: &Layout) -> f64 {
        (layout.content_width(self.width, self.scale) - self.width) / 2.0
    }

    pub fn max_y(self, layout: &Layout) -> f64 {
        (layout.start(layout.count, self.scale) - self.height).max(0.0)
    }

    pub fn visible(self, layout: &Layout) -> Range<u32> {
        let first = layout.page_at(self.y, self.scale);
        let end = layout.page_at(self.y + self.height, self.scale) + 1;
        first..end.min(layout.count)
    }

    pub fn page_requests(self, layout: &Layout, device_scale: f32) -> Vec<PageRequest> {
        let mut scale = device_scale.clamp(0.01, 8.0);
        let mut pages = Vec::new();
        // Only reduce sampling if even the visible tiles cannot fit together.
        loop {
            pages.clear();
            'visible: for index in self.visible(layout).take(CACHE_PAGES) {
                let rect = self.rect(layout, index);
                let Some(visible) = clip(rect, self.width as f32, self.height as f32) else {
                    continue;
                };
                let width = (rect.w * scale).round().max(1.0) as u32;
                let height = (rect.h * scale).round().max(1.0) as u32;
                let page = PageRaster::full(width, height);
                if u64::from(width) * u64::from(height) <= FULL_PAGE_PIXELS
                    && width.max(height) <= 16384
                {
                    pages.push(PageRequest {
                        index,
                        raster: page,
                    });
                    continue;
                }
                // One stable overview behind the tiles keeps the page readable
                // while panning or pinching, even as obsolete tiles are cancelled.
                let ratio = TILE as f32 / rect.w.max(rect.h);
                pages.push(PageRequest {
                    index,
                    raster: PageRaster::full(
                        (rect.w * ratio).round().max(1.0) as u32,
                        (rect.h * ratio).round().max(1.0) as u32,
                    ),
                });
                let span = |start: f32, length: f32, extent: f32, pixels: u32| {
                    let px = pixels as f32 / extent;
                    let first = (start * px).floor() as u32 / TILE;
                    let end = (((start + length) * px).ceil() as u32)
                        .min(pixels)
                        .div_ceil(TILE);
                    first..end
                };
                let across = span(visible.x - rect.x, visible.w, rect.w, width);
                let down = span(visible.y - rect.y, visible.h, rect.h, height);
                let first_tile = pages.len();
                for row in down {
                    for col in across.clone() {
                        let (x, y) = (col * TILE, row * TILE);
                        let raster = PageRaster {
                            x,
                            y,
                            width: TILE.min(width - x),
                            height: TILE.min(height - y),
                            ..page
                        };
                        pages.push(PageRequest { index, raster });
                        if pages.len() > super::CACHE_BITMAPS {
                            break 'visible;
                        }
                    }
                }
                // Restore detail at the reading position before the margins.
                let cx = (visible.x + visible.w * 0.5 - rect.x) * scale;
                let cy = (visible.y + visible.h * 0.5 - rect.y) * scale;
                pages[first_tile..].sort_unstable_by_key(|p| {
                    let r = p.raster;
                    let x = r.x as f32 + r.width as f32 * 0.5 - cx;
                    let y = r.y as f32 + r.height as f32 * 0.5 - cy;
                    (x * x + y * y) as u64
                });
            }
            let pixels: usize = pages
                .iter()
                .map(|p| (p.raster.width * p.raster.height) as usize)
                .sum();
            if pages.len() <= super::CACHE_BITMAPS && pixels <= PIXEL_BUDGET / 4 {
                return pages;
            }
            scale *= 0.8;
        }
    }

    pub fn jump(&mut self, layout: &Layout, page: u32) {
        self.y = (layout.start(page, self.scale) - PAGE_GAP).clamp(0.0, self.max_y(layout));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_dpi_fit_and_zoom_request_physical_pixels_for_only_the_visible_area() {
        let layout = Layout::new(
            4,
            PageSize {
                width: 842.,
                height: 1191.,
            },
        );
        let mut view = Viewport {
            width: 1440.,
            height: 860.,
            ..Default::default()
        };
        view.scale = layout.scale(view.width, 1.);
        view.jump(&layout, 2);
        for (device, width) in [(1., 960), (1.5, 1440), (2., 1920)] {
            let requests = view.page_requests(&layout, device);
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0].index, 2);
            assert!(requests[0].raster.is_full());
            assert_eq!(requests[0].raster.width, width);
        }
        let center = (720., 430.);
        let anchor = view.anchor(&layout, center);
        view.scale = layout.scale(view.width, 8.);
        view.restore(&layout, anchor, center);
        let requests = view.page_requests(&layout, 2.);
        let page = view.rect(&layout, 2);
        let mut area = 0;
        for request in &requests {
            let r = request.raster;
            assert_eq!(request.index, 2);
            area += r.width * r.height;
            if !r.is_full() {
                assert_eq!(r.page_width, 15360);
                assert_eq!(r.page_height, (page.h * 2.).round() as u32);
                assert!(r.width <= TILE && r.height <= TILE);
            }
        }
        assert!((area as usize) * 4 <= PIXEL_BUDGET);
        for y in (0..1720).step_by(19) {
            for x in (0..2880).step_by(19) {
                let px = x + (-page.x * 2.).round() as u32;
                let py = y + (-page.y * 2.).round() as u32;
                assert_eq!(
                    requests
                        .iter()
                        .filter(|request| {
                            let r = request.raster;
                            !r.is_full()
                                && (r.x..r.x + r.width).contains(&px)
                                && (r.y..r.y + r.height).contains(&py)
                        })
                        .count(),
                    1
                );
            }
        }
    }

    #[test]
    fn late_mixed_sizes_preserve_scrolled_content_and_zoom_anchor() {
        let portrait = PageSize {
            width: 300.0,
            height: 500.0,
        };
        let mut layout = Layout::new(12, portrait);
        let mut view = Viewport {
            width: 510.0,
            height: 470.0,
            x: 20.0,
            y: 0.0,
            scale: 2.0,
        };
        view.jump(&layout, 4);
        view.y += 230.0;
        let point = (290.0, 140.0);
        let anchor = view.anchor(&layout, point);
        assert_eq!(anchor.page, 4);

        layout.update(
            1,
            PageSize {
                width: 600.0,
                height: 250.0,
            },
        );
        layout.update(
            2,
            PageSize {
                width: 230.0,
                height: 620.0,
            },
        );
        view.scale = 2.4;
        view.restore(&layout, anchor, point);

        let actual = view.anchor(&layout, point);
        assert_eq!(actual.page, anchor.page);
        assert!((actual.x - anchor.x).abs() < 1e-6);
        assert!((actual.y - anchor.y).abs() < 1e-6);
        assert_eq!(view.rect(&layout, 1).w, 1440.0);
        assert_eq!(view.rect(&layout, 1).h, 600.0);
    }

    #[test]
    fn landscape_metadata_does_not_displace_a_portrait_page() {
        let portrait = PageSize {
            width: 300.0,
            height: 420.0,
        };
        let mut layout = Layout::new(2, portrait);
        let view = Viewport {
            width: 750.0,
            height: 600.0,
            x: 0.0,
            y: 0.0,
            scale: 2.0,
        };
        let before = view.rect(&layout, 0);
        layout.update(
            1,
            PageSize {
                width: 570.0,
                height: 260.0,
            },
        );
        assert_eq!(view.rect(&layout, 0), before);
        assert!(view.max_x(&layout) > 0.0);
    }
}
