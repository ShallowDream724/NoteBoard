use super::Rendition;
use cpui::{Bitmap, Rect, Ui};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, LazyLock, Mutex, Weak, mpsc},
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_millis(75);
const RETRY: Duration = Duration::from_millis(40);
const CACHE_BYTES: usize = 64 * 1024 * 1024;
const CACHE_IMAGES: usize = 32;

pub(in crate::rich) fn draw(
    ui: &mut Ui<'_>,
    image: &Arc<Rendition>,
    rect: Rect,
    area: (f32, f32),
    title: Option<&str>,
) {
    let detail = if image.is_mermaid {
        let view = ui.local("mermaid-detail", || {
            Rc::new(RefCell::new(Detail::default()))
        });
        view.borrow_mut().bitmap(ui, image, rect, area)
    } else {
        None
    };
    let (bitmap, target) = match &detail {
        Some((region, bitmap)) => {
            let scale = rect.w / image.logical_size.0 / region.density();
            let [x, y, width, height] = region.bounds.map(|v| v as f32 * scale);
            (
                bitmap.as_ref(),
                Rect::new(rect.x + x, rect.y + y, width, height),
            )
        }
        None => (&image.bitmap, rect),
    };
    let element = ui
        .image(bitmap)
        .size(target.w, target.h)
        .offset(target.x, target.y);
    if let Some(title) = title {
        element.alt(title);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Region {
    density_step: i32,
    bounds: [u32; 4],
}

impl Region {
    fn density(self) -> f32 {
        2.0_f32.powf(self.density_step as f32 / 4.0)
    }

    fn visible(rect: Rect, logical_width: f32, area: (f32, f32), density_step: i32) -> Self {
        let mut region = Self {
            density_step,
            bounds: [0; 4],
        };
        let pixels = region.density() * logical_width / rect.w;
        let interval = |start: f32, size: f32, available: f32| {
            let left = (-start).clamp(0.0, size);
            let right = (available - start).clamp(left, size);
            let first = (left * pixels).floor() as u32;
            let end = (right * pixels).ceil() as u32;
            (first, end - first)
        };
        let (x, width) = interval(rect.x, rect.w, area.0);
        let (y, height) = interval(rect.y, rect.h, area.1);
        region.bounds = [x, y, width, height];
        region
    }

    /// Render a little beyond the viewport so nearby pan positions reuse the same pixels.
    fn padded(self, (logical_width, logical_height): (f32, f32)) -> Self {
        let pad = |start: u32, size: u32, full: f32| {
            let padding = (size / 12).min(128);
            let full = ((full * self.density()).ceil() as u32).max(start + size);
            let end = (start + size + padding).min(full);
            let start = start.saturating_sub(padding);
            (start, end.saturating_sub(start))
        };
        let [x, y, width, height] = self.bounds;
        let (x, width) = pad(x, width, logical_width);
        let (y, height) = pad(y, height, logical_height);
        Self {
            bounds: [x, y, width, height],
            ..self
        }
    }

    fn covers(self, other: Self) -> bool {
        let [x, y, width, height] = self.bounds;
        let [left, top, w, h] = other.bounds;
        self.density_step == other.density_step
            && x <= left
            && y <= top
            && x + width >= left + w
            && y + height >= top + h
    }
}

#[derive(Default)]
struct Detail {
    source: Weak<Rendition>,
    ready: Option<(Region, Weak<Bitmap>)>,
    waiting: Option<(Region, Instant)>,
    flight: Option<Flight>,
    failed: Option<Region>,
}

struct Flight {
    region: Region,
    _ticket: Arc<()>,
    reply: mpsc::Receiver<Option<Bitmap>>,
}

impl Drop for Detail {
    fn drop(&mut self) {
        if let Some((_, bitmap)) = &self.ready {
            CACHE.lock().unwrap().remove(bitmap);
        }
    }
}

impl Detail {
    fn bitmap(
        &mut self,
        ui: &mut Ui<'_>,
        image: &Arc<Rendition>,
        rect: Rect,
        area: (f32, f32),
    ) -> Option<(Region, Arc<Bitmap>)> {
        let source = Arc::downgrade(image);
        if !Weak::ptr_eq(&source, &self.source) {
            *self = Self::default();
            self.source = source;
        }
        let (w, h) = image.bitmap.size();
        let scale = ui.scale_factor();
        if (rect.w * scale).ceil() <= w as f32 && (rect.h * scale).ceil() <= h as f32 {
            self.flight = None;
            self.waiting = None;
            return None;
        }
        let logical_width = image.logical_size.0;
        let density_step = ((rect.w * scale / logical_width).log2() * 4.0).ceil() as i32;
        let visible = |step| Region::visible(rect, logical_width, area, step);
        let required = visible(density_step);
        if self.flight.as_ref().is_some_and(|flight| {
            flight.region.density_step < density_step
                || !flight.region.covers(visible(flight.region.density_step))
        }) {
            self.flight = None;
        }
        if let Some(flight) = &self.flight {
            let result = match flight.reply.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(None),
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                let region = flight.region;
                match result {
                    Some(bitmap) => {
                        let mut cache = CACHE.lock().unwrap();
                        if let Some((_, previous)) = &self.ready {
                            cache.remove(previous);
                        }
                        self.ready = Some((region, cache.insert(bitmap)));
                    }
                    None => self.failed = Some(region),
                }
                self.flight = None;
            }
        }
        let ready = self.ready.as_ref().and_then(|(region, bitmap)| {
            region
                .covers(visible(region.density_step))
                .then(|| CACHE.lock().unwrap().get(bitmap))
                .flatten()
                .map(|bitmap| (*region, bitmap))
        });
        if self.flight.is_none()
            && !ready
                .as_ref()
                .is_some_and(|(region, _)| region.density_step >= density_step)
        {
            self.schedule(ui, required.padded(image.logical_size));
        }
        ready
    }

    fn schedule(&mut self, ui: &mut Ui<'_>, region: Region) {
        if self.failed == Some(region) {
            return;
        }
        let now = Instant::now();
        if self.waiting.is_none_or(|(wanted, _)| wanted != region) {
            self.waiting = Some((region, now + SETTLE));
        }
        let until = self.waiting.unwrap().1;
        if now < until {
            ui.request_repaint_after(until - now);
            return;
        }
        let ticket = Arc::new(());
        let active = Arc::downgrade(&ticket);
        let source = self.source.clone();
        let wake = ui.waker();
        let (send, reply) = mpsc::channel();
        let job = Box::new(move || {
            let cancelled = || active.strong_count() == 0;
            let render = || {
                let image = source.upgrade()?;
                let (w, h, rgba) = noteboard_render::rasterize_svg_region(
                    image.svg.as_deref()?,
                    image.logical_size,
                    region.bounds,
                    region.density(),
                    cancelled,
                )
                .ok()?;
                (!cancelled())
                    .then(|| Bitmap::from_rgba(w, h, rgba))
                    .flatten()
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
                .ok()
                .flatten();
            let _ = send.send(result);
            wake.wake();
        });
        if WORKER.try_send(job).is_ok() {
            self.flight = Some(Flight {
                region,
                _ticket: ticket,
                reply,
            });
            self.waiting = None;
        } else {
            ui.request_repaint_after(RETRY);
        }
    }
}

type Job = Box<dyn FnOnce() + Send>;
static WORKER: LazyLock<mpsc::SyncSender<Job>> = LazyLock::new(|| {
    let (send, recv) = mpsc::sync_channel::<Job>(1);
    std::thread::spawn(move || {
        while let Ok(job) = recv.recv() {
            job();
        }
    });
    send
});

// Surface state retains weak handles. Detail from many independently zoomed diagrams
// shares this budget, apart from the original previews used for copy and export.
#[derive(Default)]
struct Cache {
    bitmaps: VecDeque<Arc<Bitmap>>,
    bytes: usize,
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Mutex::default);

impl Cache {
    fn insert(&mut self, bitmap: Bitmap) -> Weak<Bitmap> {
        let bitmap = Arc::new(bitmap);
        self.bytes += bitmap.rgba().len();
        self.bitmaps.push_back(bitmap.clone());
        while self.bytes > CACHE_BYTES || self.bitmaps.len() > CACHE_IMAGES {
            self.bytes -= self.bitmaps.pop_front().unwrap().rgba().len();
        }
        Arc::downgrade(&bitmap)
    }

    fn get(&mut self, handle: &Weak<Bitmap>) -> Option<Arc<Bitmap>> {
        let index = self.index(handle)?;
        let entry = self.bitmaps.remove(index).unwrap();
        self.bitmaps.push_back(entry.clone());
        Some(entry)
    }

    fn remove(&mut self, handle: &Weak<Bitmap>) {
        if let Some(index) = self.index(handle) {
            self.bytes -= self.bitmaps.remove(index).unwrap().rgba().len();
        }
    }

    fn index(&self, handle: &Weak<Bitmap>) -> Option<usize> {
        self.bitmaps
            .iter()
            .position(|entry| Arc::as_ptr(entry) == handle.as_ptr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen, Theme};

    struct Probe {
        image: Arc<Rendition>,
        detail: Detail,
        bitmap: Option<(Region, Arc<Bitmap>)>,
        rect: Rect,
    }

    impl App for Probe {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.bitmap = self.detail.bitmap(ui, &self.image, self.rect, (100., 90.));
        }
    }

    fn diagram(color: &str) -> Arc<Rendition> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="80" height="40">
            <rect width="80" height="40" fill="{color}"/>
        </svg>"#
        );
        let mut image = Rendition::rendered(noteboard_render::rasterize_svg(svg).unwrap()).unwrap();
        image.is_mermaid = true;
        Arc::new(image)
    }

    fn wait_for_bitmap(cx: &mut Context, surface: &mut Offscreen, probe: &mut Probe, density: f32) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while probe
            .bitmap
            .as_ref()
            .is_none_or(|(region, _)| region.density() < density)
        {
            assert!(Instant::now() < deadline, "detail render did not arrive");
            std::thread::sleep(Duration::from_millis(5));
            cx.frame(surface, probe);
        }
    }

    #[test]
    fn zoom_and_dpi_sharpen_the_visible_region_and_pan_reuses_nearby_pixels() {
        let mut probe = Probe {
            image: diagram("blue"),
            detail: Detail::default(),
            bitmap: None,
            rect: Rect::new(0., 0., 80., 40.),
        };
        let mut cx = Context::new(Theme::light());
        let mut surface = Offscreen::new(100., 90., 1.).unwrap();
        cx.frame(&mut surface, &mut probe);
        assert!(
            probe.detail.waiting.is_none(),
            "base bitmap already covers the view"
        );

        probe.rect = Rect::new(-45., -35., 640., 320.);
        cx.frame(&mut surface, &mut probe);
        assert!(
            probe.detail.flight.is_none(),
            "wait for a continuous gesture to settle"
        );
        wait_for_bitmap(&mut cx, &mut surface, &mut probe, 8.);
        let (region, bitmap) = probe
            .bitmap
            .as_ref()
            .map(|(region, bitmap)| (*region, bitmap.clone()))
            .unwrap();
        assert_eq!(region.density(), 8.);
        assert_eq!(bitmap.size(), (116, 104));
        assert_eq!(&bitmap.rgba()[..4], &[0, 0, 255, 255]);
        probe.rect.x -= 3.;
        cx.frame(&mut surface, &mut probe);
        assert!(Arc::ptr_eq(&bitmap, &probe.bitmap.as_ref().unwrap().1));

        let mut high_dpi = Offscreen::new(100., 90., 2.).unwrap();
        cx.frame(&mut high_dpi, &mut probe);
        assert_eq!(probe.detail.waiting.unwrap().0.density(), 16.);
        wait_for_bitmap(&mut cx, &mut high_dpi, &mut probe, 16.);
        assert_eq!(probe.bitmap.as_ref().unwrap().1.size(), (232, 210));
    }

    #[test]
    fn source_replacement_discards_an_already_queued_reply() {
        let mut probe = Probe {
            image: diagram("red"),
            detail: Detail::default(),
            bitmap: None,
            rect: Rect::new(-45., -35., 640., 320.),
        };
        let mut cx = Context::new(Theme::light());
        let mut surface = Offscreen::new(100., 90., 1.).unwrap();
        cx.frame(&mut surface, &mut probe);
        let (send, reply) = mpsc::channel();
        let region = probe.detail.waiting.unwrap().0;
        let ticket = Arc::new(());
        let active = Arc::downgrade(&ticket);
        probe.detail.flight = Some(Flight {
            region,
            _ticket: ticket,
            reply,
        });
        send.send(Some(probe.image.bitmap.clone())).unwrap();

        probe.image = diagram("blue");
        cx.frame(&mut surface, &mut probe);
        assert!(probe.bitmap.is_none());
        assert_eq!(active.strong_count(), 0);
        wait_for_bitmap(&mut cx, &mut surface, &mut probe, 8.);
        assert_eq!(
            &probe.bitmap.as_ref().unwrap().1.rgba()[..4],
            &[0, 0, 255, 255]
        );
    }
}
