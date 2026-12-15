//! Presentation of a window that keeps per-pixel alpha on Wayland.
//!
//! `softbuffer` presents `Xrgb8888` buffers on Wayland, which carry no alpha. When a window keeps
//! per-pixel alpha, this presenter attaches premultiplied `Argb8888` `wl_shm` buffers directly to
//! the window's `wl_surface` on a private Wayland event queue.
//!
//! `softbuffer` does the same in its development version, with an alpha mode, but no release has it
//! yet. Once one does, this module goes and `softbuffer` presents alpha as it does on the other
//! platforms.

// Scope: this module. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)]

use std::fs::File;
use std::os::fd::{AsFd, AsRawFd, FromRawFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use memmap2::MmapMut;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::window::Window;

use crate::draw::canvas::{Canvas, IRect};
use crate::region::Region;

/// Maximum number of `wl_shm` slots kept at once (triple-buffering headroom for compositors that
/// hold two buffers during resize or animation).
const MAX_SLOTS: usize = 3;

/// One `wl_shm` `Argb8888` buffer and its memory mapping.
struct Slot {
    buffer: WlBuffer,
    pool: WlShmPool,
    mmap: MmapMut,
    _file: File,
    width: u32,
    height: u32,
    /// `true` between `wl_surface.commit` and `wl_buffer.release`.
    busy: Arc<AtomicBool>,
    /// Frames elapsed since this slot was last presented (`0` = fresh / unknown).
    age: u32,
}

impl Slot {
    fn new(shm: &WlShm, qh: &QueueHandle<State>, width: u32, height: u32) -> Option<Self> {
        let stride = width.checked_mul(4)?;
        let size = stride.checked_mul(height)?;
        let size_i32 = i32::try_from(size).ok()?;
        let width_i32 = i32::try_from(width).ok()?;
        let height_i32 = i32::try_from(height).ok()?;
        let stride_i32 = i32::try_from(stride).ok()?;

        let file = create_shm_file(u64::from(size))?;
        // SAFETY: `file` is a newly created private anonymous memfd sized to `size` bytes; no
        // other process mutates it while we write, and the Wayland compositor only reads it after
        // `wl_surface.commit` until `wl_buffer.release` clears `busy`.
        let mmap = unsafe { MmapMut::map_mut(&file) }.ok()?;
        let pool = shm.create_pool(file.as_fd(), size_i32, qh, ());
        let busy = Arc::new(AtomicBool::new(false));
        let buffer = pool.create_buffer(
            0,
            width_i32,
            height_i32,
            stride_i32,
            wl_shm::Format::Argb8888,
            qh,
            busy.clone(),
        );
        Some(Self {
            buffer,
            pool,
            mmap,
            _file: file,
            width,
            height,
            busy,
            age: 0,
        })
    }

    fn pixels_mut(&mut self) -> &mut [u32] {
        let len = (self.width as usize) * (self.height as usize);
        let ptr = self.mmap.as_mut_ptr().cast::<u32>();
        debug_assert!(ptr.is_aligned());
        debug_assert!(self.mmap.len() >= len * size_of::<u32>());
        // SAFETY: `mmap` is page-aligned (thus 4-byte aligned for `u32`), has length at least
        // `width * height * 4`, and is exclusively borrowed through `&mut self` while `!busy`.
        unsafe { std::slice::from_raw_parts_mut(ptr, len) }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

/// Presents premultiplied `Argb8888` frames to a Wayland `wl_surface`.
pub(crate) struct WaylandAlpha {
    slots: Vec<Slot>,
    shm: WlShm,
    surface: WlSurface,
    queue: EventQueue<State>,
    connection: Connection,
    width: u32,
    height: u32,
    /// Kept last so every Wayland proxy and buffer drops while the foreign `wl_display` and
    /// `wl_surface` are still alive.
    _window: Arc<Window>,
}

impl WaylandAlpha {
    /// Connects to `window`'s Wayland display and binds `wl_shm`. Returns `None` if `window` is
    /// not a Wayland window or `wl_shm` is unavailable.
    pub(crate) fn new(window: &Arc<Window>, width: u32, height: u32) -> Option<Self> {
        let (Ok(RawWindowHandle::Wayland(surface)), Ok(RawDisplayHandle::Wayland(display))) = (
            window.window_handle().map(|h| h.as_raw()),
            window.display_handle().map(|h| h.as_raw()),
        ) else {
            return None;
        };
        // SAFETY: `self._window` keeps `window` alive until after `connection` drops.
        // `from_foreign_display` borrows winit's `wl_display` without taking ownership or closing it.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<State>(&connection).ok()?;
        let shm: WlShm = globals.bind(&queue.handle(), 1..=2, ()).ok()?;
        // SAFETY: the live window's `wl_surface` pointer is valid while `self._window` is alive.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }
                .ok()?;
        let surface = WlSurface::from_id(&connection, id).ok()?;
        Some(Self {
            slots: Vec::with_capacity(2),
            shm,
            surface,
            queue,
            connection,
            width: width.max(1),
            height: height.max(1),
            _window: window.clone(),
        })
    }

    /// Updates the presentation size in physical pixels.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if (self.width, self.height) != (width, height) {
            self.width = width;
            self.height = height;
            // Drop any idle buffers from the previous size immediately; busy ones are dropped
            // once released on a later frame.
            self.slots.retain(|slot| slot.busy.load(Ordering::Acquire));
        }
    }

    /// Draws into an idle `Argb8888` buffer and commits it to the Wayland surface.
    pub(crate) fn frame(
        &mut self,
        paint: impl FnOnce(Canvas<'_>, Option<u32>) -> Option<Region>,
    ) -> bool {
        let _ = self.queue.dispatch_pending(&mut State);
        // Reclaim any old-size buffers that the compositor has finished reading.
        let (width, height) = (self.width, self.height);
        self.slots.retain(|slot| {
            (slot.width == width && slot.height == height) || slot.busy.load(Ordering::Acquire)
        });

        let Some(index) = self.pick_slot(width, height) else {
            return false;
        };

        let age = self.slots[index].age;
        let painted = paint(
            Canvas::new(
                self.slots[index].pixels_mut(),
                width as usize,
                height as usize,
                width as usize,
            ),
            (age > 0).then_some(age),
        );

        let slot = &self.slots[index];
        slot.busy.store(true, Ordering::Release);
        self.surface.set_opaque_region(None);
        self.surface.attach(Some(&slot.buffer), 0, 0);
        if self.surface.version() >= 4 {
            let all = IRect::new(0, 0, width as i32, height as i32);
            let mut damaged = false;
            if let Some(region) = painted {
                for rect in region.iter().map(|r| r.intersect(all)) {
                    if !rect.is_empty() {
                        self.surface.damage_buffer(
                            rect.x0,
                            rect.y0,
                            rect.width() as i32,
                            rect.height() as i32,
                        );
                        damaged = true;
                    }
                }
            }
            if !damaged {
                self.surface.damage_buffer(0, 0, width as i32, height as i32);
            }
        } else {
            self.surface.damage(0, 0, i32::MAX, i32::MAX);
        }
        self.surface.commit();
        let _ = self.connection.flush();

        for (i, slot) in self.slots.iter_mut().enumerate() {
            if i == index {
                slot.age = 1;
            } else if slot.age > 0 {
                slot.age = slot.age.saturating_add(1);
            }
        }
        true
    }

    /// Finds an idle slot matching `(width, height)`, allocating a new one up to [`MAX_SLOTS`].
    fn pick_slot(&mut self, width: u32, height: u32) -> Option<usize> {
        for again in [false, true] {
            if again {
                // All slots are still held by the compositor: flush and dispatch once to see
                // if any `wl_buffer.release` has arrived, and reclaim any released old-size
                // buffers.
                let _ = self.queue.roundtrip(&mut State);
                self.slots.retain(|slot| {
                    (slot.width == width && slot.height == height)
                        || slot.busy.load(Ordering::Acquire)
                });
            }
            let idle = |s: &Slot| {
                s.width == width && s.height == height && !s.busy.load(Ordering::Acquire)
            };
            if let Some(i) = self.slots.iter().position(idle) {
                return Some(i);
            }
            if self.slots.len() < MAX_SLOTS {
                let slot = Slot::new(&self.shm, &self.queue.handle(), width, height)?;
                self.slots.push(slot);
                return Some(self.slots.len() - 1);
            }
        }
        None
    }
}

impl Drop for WaylandAlpha {
    fn drop(&mut self) {
        self.slots.clear();
        if self.shm.version() >= 2 {
            self.shm.release();
        }
        let _ = self.connection.flush();
    }
}

/// Creates a private anonymous shared-memory file of `size` bytes via `memfd_create`, sealed
/// against shrinking: a compositor that maps it is not left to fault on a file the client cut short.
fn create_shm_file(size: u64) -> Option<File> {
    // SAFETY: valid NUL-terminated static C string and flags.
    let fd = unsafe {
        libc::memfd_create(
            c"cpui-wayland-shm".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return None;
    }
    // SAFETY: `fd` is a newly created owned file descriptor from `memfd_create`.
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(size).ok()?;
    // SAFETY: `file` owns the valid descriptor. Sealing only hardens the file, so a failure is
    // ignored.
    unsafe {
        libc::fcntl(
            file.as_raw_fd(),
            libc::F_ADD_SEALS,
            libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL,
        )
    };
    Some(file)
}

struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlShm, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlShm,
        _: wl_shm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlShmPool, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlShmPool,
        _: <WlShmPool as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlBuffer, Arc<AtomicBool>> for State {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        busy: &Arc<AtomicBool>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            busy.store(false, Ordering::Release);
        }
    }
}
