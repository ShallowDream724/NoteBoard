//! Produce one composited image frame at a time. Hidden tabs drop both channels.
use crate::{MAX_DECODE_BYTES, Pixels, check_size, load_image};
use image::{
    AnimationDecoder, ImageDecoder,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::LoopCount,
};
use std::{
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

pub struct ImageReader {
    frames: mpsc::Receiver<io::Result<Pixels>>,
    _active: mpsc::Sender<()>,
}

impl ImageReader {
    pub fn open(path: PathBuf, turns: u8, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        Self::open_transformed(path, turns, false, false, wake)
    }

    pub fn open_transformed(
        path: PathBuf,
        turns: u8,
        flip_x: bool,
        flip_y: bool,
        wake: impl Fn() + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, frames) = mpsc::sync_channel(1);
        let (active, cancel) = mpsc::channel::<()>();
        thread::Builder::new()
            .name("NoteBoard image".into())
            .spawn(move || {
                let publish = |p: Pixels| -> bool {
                    let p = transform(p, turns, flip_x, flip_y);
                    if tx.send(Ok(p)).is_err() {
                        return false;
                    }
                    wake();
                    true
                };
                if let Err(e) = play(&path, publish, &cancel) {
                    let _ = tx.send(Err(e));
                }
                drop(tx);
                wake();
            })?;
        Ok(Self {
            frames,
            _active: active,
        })
    }
    pub fn poll(&self) -> Result<io::Result<Pixels>, mpsc::TryRecvError> {
        self.frames.try_recv()
    }
}

fn transform(p: Pixels, turns: u8, flip_x: bool, flip_y: bool) -> Pixels {
    let turns = turns % 4;
    if turns == 0 && !flip_x && !flip_y {
        return p;
    }
    let (w, h) = (p.width as usize, p.height as usize);
    let (width, height) = if turns % 2 == 0 { (w, h) } else { (h, w) };
    let mut dest = vec![0; p.rgba.len()];
    for (i, pixel) in p.rgba.chunks_exact(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let (x, y) = match turns {
            0 => (x, y),
            1 => (h - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (y, w - 1 - x),
        };
        let x = if flip_x { width - 1 - x } else { x };
        let y = if flip_y { height - 1 - y } else { y };
        let out = y * width + x;
        dest[out * 4..out * 4 + 4].copy_from_slice(pixel);
    }
    Pixels {
        width: width as u32,
        height: height as u32,
        rgba: dest.into(),
    }
}

struct Sequence<'a> {
    frames: image::Frames<'a>,
    repeats: LoopCount,
}

fn sequence(path: &Path) -> io::Result<Option<Sequence<'static>>> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "gif" | "png" | "apng" | "webp") {
        return Ok(None);
    }
    let input = BufReader::new(File::open(path)?);
    fn bounded<D: ImageDecoder>(mut d: D) -> io::Result<D> {
        let (w, h) = d.dimensions();
        check_size(w, h)?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MAX_DECODE_BYTES);
        d.set_limits(limits).map_err(io::Error::other)?;
        Ok(d)
    }
    fn frames<D: AnimationDecoder<'static>>(d: D) -> Sequence<'static> {
        Sequence {
            repeats: d.loop_count(),
            frames: d.into_frames(),
        }
    }
    Ok(match ext.as_str() {
        "gif" => Some(frames(bounded(
            GifDecoder::new(input).map_err(io::Error::other)?,
        )?)),
        "webp" => {
            let d = bounded(WebPDecoder::new(input).map_err(io::Error::other)?)?;
            d.has_animation().then(|| frames(d))
        }
        _ => {
            let d = bounded(PngDecoder::new(input).map_err(io::Error::other)?)?;
            if d.is_apng().map_err(io::Error::other)? {
                Some(frames(d.apng().map_err(io::Error::other)?))
            } else {
                None
            }
        }
    })
}

fn play(
    path: &Path,
    mut publish: impl FnMut(Pixels) -> bool,
    cancel: &mpsc::Receiver<()>,
) -> io::Result<()> {
    let mut pass = 0u32;
    loop {
        let Some(seq) = sequence(path)? else {
            publish(load_image(path)?);
            return Ok(());
        };
        let mut count = 0usize;
        for frame in seq.frames {
            if matches!(cancel.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                return Ok(());
            }
            let frame = frame.map_err(io::Error::other)?;
            let (a, b) = frame.delay().numer_denom_ms();
            let wait = Duration::from_millis((a as u64 / (b as u64).max(1)).max(10));
            let pic = frame.into_buffer();
            if !publish(Pixels {
                width: pic.width(),
                height: pic.height(),
                rgba: pic.into_raw().into(),
            }) {
                return Ok(());
            }
            count += 1;
            if cancel.recv_timeout(wait) != Err(mpsc::RecvTimeoutError::Timeout) {
                return Ok(());
            }
        }
        pass = pass.saturating_add(1);
        if count == 0 {
            return Err(io::Error::other("图像没有可显示的帧。"));
        }
        if count == 1 || matches!(seq.repeats, LoopCount::Finite(n) if pass >= n.get()) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
    #[test]
    fn animated_gif_advances_and_rotation_keeps_pixel_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("动图.gif");
        let mut enc = GifEncoder::new(File::create(&path).unwrap());
        let red = Rgba([255, 0, 0, 255]);
        let blue = Rgba([0, 0, 255, 255]);
        for color in [red, blue] {
            enc.encode_frame(Frame::from_parts(
                RgbaImage::from_pixel(2, 1, color),
                0,
                0,
                Delay::from_numer_denom_ms(10, 1),
            ))
            .unwrap();
        }
        drop(enc);
        let reader = ImageReader::open(path, 1, || {}).unwrap();
        for color in [red, blue] {
            let p = reader
                .frames
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!((p.width, p.height), (1, 2));
            assert_eq!(&p.rgba[..4], &color.0);
        }
        let p = Pixels {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 255].into(),
        };
        assert_eq!(&transform(p.clone(), 3, false, false).rgba[..4], &blue.0);
        assert_eq!(&transform(p.clone(), 1, false, true).rgba[..4], &blue.0);
        assert_eq!(&transform(p, 0, true, false).rgba[..4], &blue.0);
    }
}
