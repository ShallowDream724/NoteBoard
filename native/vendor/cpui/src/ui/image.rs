use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use super::{Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::style::{Sizing, Style};

/// A bitmap of non-premultiplied RGBA pixels in rows. Clones share the data.
///
/// `Bitmap::from_png` and `Bitmap::from_jpeg` need the `png` and `jpeg` features. Decode other
/// formats yourself and use [`Bitmap::from_rgba`].
///
/// # Examples
///
/// ```
/// use cpui::Bitmap;
///
/// let red = [255_u8, 0, 0, 255].repeat(4);
/// let bitmap = Bitmap::from_rgba(2, 2, red).unwrap();
/// assert_eq!(bitmap.size(), (2, 2));
/// assert!(Bitmap::from_rgba(2, 2, vec![0_u8; 3]).is_none());
/// ```
#[derive(Clone, PartialEq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
}

impl Bitmap {
    /// Creates a `width` × `height` bitmap. Returns `None` unless `rgba` is `width × height × 4`
    /// bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Bitmap;
    ///
    /// // A 2 × 1 bitmap: a red and a green pixel.
    /// let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255];
    /// let bitmap = Bitmap::from_rgba(2, 1, rgba).unwrap();
    /// assert_eq!(bitmap.size(), (2, 1));
    /// ```
    pub fn from_rgba(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Option<Bitmap> {
        let rgba = rgba.into();
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (rgba.len() == len).then_some(Bitmap {
            width,
            height,
            rgba,
        })
    }

    /// Decodes a PNG of any color type and bit depth to 8-bit RGBA. Needs the `png` feature.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid PNG or a decoded image over 256 MB.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "png")]
    /// # {
    /// use cpui::Bitmap;
    ///
    /// // A 1 × 1 opaque red PNG.
    /// const RED: &[u8] = &[
    ///     0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
    ///     0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
    ///     0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
    ///     0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92,
    ///     0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    /// ];
    /// let bitmap = Bitmap::from_png(RED).unwrap();
    /// assert_eq!(bitmap.size(), (1, 1));
    /// assert!(Bitmap::from_png(b"not a png").is_err());
    /// # }
    /// ```
    #[cfg(feature = "png")]
    pub fn from_png(bytes: &[u8]) -> Result<Bitmap, ImageError> {
        use png::{ColorType, Transformations};

        let error = |e: png::DecodingError| ImageError(e.to_string());
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(Transformations::normalize_to_color8());
        decoder.set_limits(png::Limits {
            bytes: 256 * 1024 * 1024,
        });
        let mut reader = decoder.read_info().map_err(error)?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| ImageError("the image is too large".into()))?;
        let mut buffer = vec![0; size];
        let info = reader.next_frame(&mut buffer).map_err(error)?;
        buffer.truncate(info.buffer_size());
        let rgba: Vec<u8> = match info.color_type {
            ColorType::Rgba => buffer,
            ColorType::Rgb => (buffer.as_chunks::<3>().0.iter())
                .flat_map(|&[r, g, b]| [r, g, b, 255])
                .collect(),
            ColorType::GrayscaleAlpha => {
                (buffer.as_chunks::<2>().0.iter()).flat_map(|&[g, a]| [g, g, g, a]).collect()
            }
            ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            ColorType::Indexed => {
                return Err(ImageError("unexpanded palette image".into()));
            }
        };
        Bitmap::from_rgba(info.width, info.height, rgba)
            .ok_or_else(|| ImageError("the decoded data does not match the image size".into()))
    }

    /// Decodes a baseline or progressive JPEG to 8-bit RGBA. Needs the `jpeg` feature.
    ///
    /// The metadata orientation is not applied.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid JPEG or a decoded image over 256 MB.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "jpeg")]
    /// # {
    /// use cpui::Bitmap;
    ///
    /// let bytes = std::fs::read("photo.jpg").unwrap();
    /// match Bitmap::from_jpeg(&bytes) {
    ///     Ok(photo) => println!("{:?}", photo.size()),
    ///     Err(error) => eprintln!("photo.jpg: {error}"),
    /// }
    /// # }
    /// ```
    #[cfg(feature = "jpeg")]
    pub fn from_jpeg(bytes: &[u8]) -> Result<Bitmap, ImageError> {
        use zune_jpeg::JpegDecoder;
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;

        let error = |e: zune_jpeg::errors::DecodeErrors| ImageError(e.to_string());
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        decoder.decode_headers().map_err(error)?;
        let info = decoder.info().ok_or_else(|| ImageError("the image has no header".into()))?;
        let (width, height) = (u32::from(info.width), u32::from(info.height));
        if u64::from(width) * u64::from(height) * 4 > 256 * 1024 * 1024 {
            return Err(ImageError("the image is too large".into()));
        }
        let rgba = decoder.decode().map_err(error)?;
        Bitmap::from_rgba(width, height, rgba)
            .ok_or_else(|| ImageError("the decoded data does not match the image size".into()))
    }

    /// The width and height in pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let photo = Bitmap::from_rgba(4, 2, vec![128_u8; 32]).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// let (w, h) = photo.size();
    /// // Scale to a width of 200, keeping the aspect ratio.
    /// ui.image(&photo).size(200, 200.0 * h as f32 / w as f32);
    /// # });
    /// ```
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Straight-alpha RGBA bytes in top-down row order.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Pixel data address, shared by clones; used to detect changes.
    pub(crate) fn key(&self) -> usize {
        self.rgba.as_ptr() as usize
    }
}

/// An error from `Bitmap::from_png` or `Bitmap::from_jpeg`.
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "png")]
/// # {
/// use cpui::Bitmap;
///
/// if let Err(error) = Bitmap::from_png(b"not a png") {
///     eprintln!("cannot show the image: {error}");
/// }
/// # }
/// ```
#[cfg(any(feature = "png", feature = "jpeg"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageError(String);

#[cfg(any(feature = "png", feature = "jpeg"))]
impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot decode the image: {}", self.0)
    }
}

#[cfg(any(feature = "png", feature = "jpeg"))]
impl std::error::Error for ImageError {}

impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitmap({}×{})", self.width, self.height)
    }
}

/// An image made by [`Ui::image`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::Bitmap;
/// # let pixels = vec![0x80_u8; 16 * 16 * 4];
/// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
/// # cpui::doctest::show(move |ui| {
/// ui.image(&photo).size(64, 64).tooltip("Profile photo");
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Image {
    bitmap: Bitmap,
    width: Sizing,
    height: Sizing,
    alt: Range<u32>,
}

impl<'a> Ui<'a> {
    /// Shows `bitmap`, one logical pixel per pixel unless sized.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 32 * 32 * 4];
    /// # let icon = Bitmap::from_rgba(32, 32, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&icon);
    /// # });
    /// ```
    pub fn image(&mut self, bitmap: &Bitmap) -> Element<'_, 'a, Image> {
        let image = Image {
            bitmap: bitmap.clone(),
            width: Sizing::Fit,
            height: Sizing::Fit,
            alt: 0..0,
        };
        Element::new(self, image)
    }
}

impl Element<'_, '_, Image> {
    /// The accessible name. Without it the image is decorative and not announced.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).alt("Profile photo of Ada");
    /// # });
    /// ```
    pub fn alt(mut self, text: impl fmt::Display) -> Self {
        let range = self.ui.push_text(text);
        self.spec().alt = range;
        self
    }

    /// The width and height; a plain length is a fixed size.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).size(48, 48);
    /// # });
    /// ```
    pub fn size(self, width: impl Into<Sizing>, height: impl Into<Sizing>) -> Self {
        let (width, height) = (width.into(), height.into());
        self.with(|i| (i.width, i.height) = (width, height))
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Bitmap, Sizing};
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let banner = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&banner).w(Sizing::FILL).h(80);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|i| i.width = width)
    }

    /// The height; a plain length is a fixed height.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).h(24);
    /// # });
    /// ```
    pub fn h(self, height: impl Into<Sizing>) -> Self {
        let height = height.into();
        self.with(|i| i.height = height)
    }
}

impl Widget for Image {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Image);
        let response = ui.respond(id);
        let style = Style::default().w(self.width).h(self.height);
        let content = (self.bitmap.width as f32, self.bitmap.height as f32);
        let node = ui.leaf(style, content, Content::Image(self.bitmap));
        ui.ctx.widgets.push((id, node));
        if !self.alt.is_empty() {
            ui.describe(id, node, accesskit::Role::Image).label = self.alt;
        }
        response
    }
}
