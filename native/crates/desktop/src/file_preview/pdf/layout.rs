use cpui::Rect;
use noteboard_preview::pdf::PageSize;
use std::{collections::HashMap, ops::Range};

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

    pub fn jump(&mut self, layout: &Layout, page: u32) {
        self.y = (layout.start(page, self.scale) - PAGE_GAP).clamp(0.0, self.max_y(layout));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
