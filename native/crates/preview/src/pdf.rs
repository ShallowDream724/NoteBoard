//! File-backed PDF rendering and optional selectable text.
mod pdfium;

use crate::{Pixels, pdf_text::PageText};
use std::path::Path;
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    },
    Storage::{StorageFile, Streams::InMemoryRandomAccessStream},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl PageSize {
    fn new(width: f32, height: f32) -> Result<Self, String> {
        if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            Ok(Self { width, height })
        } else {
            Err("PDF 页面尺寸无效".into())
        }
    }

    fn raster_dimensions(self, width: u32) -> (u32, u32) {
        let aspect = f64::from(self.height) / f64::from(self.width);
        let budget = MAX_PAGE_PIXELS;
        let width = f64::from(width.clamp(1, 4096))
            .min((f64::from(budget) / aspect).sqrt())
            .min(16384.0 / aspect)
            .max(1.0) as u32;
        let height = (f64::from(width) * aspect)
            .round()
            .clamp(1.0, f64::from((budget / width).min(16384))) as u32;
        (width, height)
    }
}

/// A rectangle in the full page's physical pixel coordinate system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRaster {
    pub page_width: u32,
    pub page_height: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PageRaster {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            page_width: width,
            page_height: height,
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    pub fn is_full(self) -> bool {
        self.width == self.page_width && self.height == self.page_height
    }

    fn validate(self) -> Result<(), String> {
        if self.width == 0
            || self.height == 0
            || self.page_width > 8_000_000
            || self.page_height > 8_000_000
            || self.x.saturating_add(self.width) > self.page_width
            || self.y.saturating_add(self.height) > self.page_height
            || u64::from(self.width) * u64::from(self.height) > u64::from(MAX_PAGE_PIXELS)
        {
            return Err("PDF 渲染区域无效".into());
        }
        Ok(())
    }
}

/// Used on one dedicated worker thread. Release apartment-bound objects before uninitializing.
pub struct PdfFile {
    backend: Backend,
}

enum Backend {
    Pdfium(pdfium::Document),
    Windows(WindowsPdf),
}

impl PdfFile {
    pub fn open(path: &Path) -> Result<Self, String> {
        let backend = match pdfium::Document::open(path)? {
            Some(document) => Backend::Pdfium(document),
            None => Backend::Windows(WindowsPdf::open(path).map_err(|error| error.to_string())?),
        };
        Ok(Self { backend })
    }

    pub fn len(&self) -> Result<u32, String> {
        match &self.backend {
            Backend::Pdfium(doc) => Ok(doc.len()),
            Backend::Windows(doc) => doc.doc.PageCount().map_err(|error| error.to_string()),
        }
    }

    pub fn selection_allowed(&self) -> bool {
        matches!(&self.backend, Backend::Pdfium(doc) if doc.selection_allowed())
    }

    pub fn page_size(&self, index: u32) -> Result<PageSize, String> {
        match &self.backend {
            Backend::Pdfium(doc) => doc.page_size(index),
            Backend::Windows(doc) => {
                let (width, height) = doc.page_size(index).map_err(|error| error.to_string())?;
                PageSize::new(width, height)
            }
        }
    }

    pub fn render(&self, index: u32, width: u32) -> Result<Pixels, String> {
        let size = self.page_size(index)?;
        let (w, h) = size.raster_dimensions(width);
        self.render_page(index, size, PageRaster::full(w, h))
    }

    pub(crate) fn render_page(
        &self,
        index: u32,
        size: PageSize,
        raster: PageRaster,
    ) -> Result<Pixels, String> {
        raster.validate()?;
        match &self.backend {
            Backend::Pdfium(doc) => doc.render(index, raster),
            Backend::Windows(doc) => doc
                .render(index, size, raster)
                .map_err(|error| error.to_string()),
        }
    }

    pub fn text(&self, index: u32) -> Result<PageText, String> {
        match &self.backend {
            Backend::Pdfium(doc) => doc.text(index),
            Backend::Windows(_) => Ok(PageText::default()),
        }
    }
}

// Two complete pages at up to 32 MiB each fit in the desktop reader's cache.
const MAX_PAGE_PIXELS: u32 = 8 * 1024 * 1024;

struct WindowsPdf {
    doc: PdfDocument,
    _apartment: Apartment,
}

struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

impl WindowsPdf {
    fn open(path: &Path) -> windows::core::Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let apartment = Apartment(std::marker::PhantomData);
        let path = std::path::absolute(path)?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.get()?;
        let doc = PdfDocument::LoadFromFileAsync(&file)?.get()?;
        Ok(Self {
            doc,
            _apartment: apartment,
        })
    }

    fn page_size(&self, index: u32) -> windows::core::Result<(f32, f32)> {
        let page = self.doc.GetPage(index)?;
        let size = page.Size();
        page.Close()?;
        size.map(|s| (s.Width, s.Height))
    }

    fn render(
        &self,
        index: u32,
        size: PageSize,
        raster: PageRaster,
    ) -> windows::core::Result<Pixels> {
        let page = self.doc.GetPage(index)?;
        let result = (|| {
            let (w, h) = (raster.width, raster.height);
            let options = PdfPageRenderOptions::new()?;
            if !raster.is_full() {
                let sx = size.width / raster.page_width as f32;
                let sy = size.height / raster.page_height as f32;
                options.SetSourceRect(windows::Foundation::Rect {
                    X: raster.x as f32 * sx,
                    Y: raster.y as f32 * sy,
                    Width: w as f32 * sx,
                    Height: h as f32 * sy,
                })?;
            }
            options.SetDestinationWidth(w)?;
            options.SetDestinationHeight(h)?;
            options.SetBitmapEncoderId(BitmapEncoder::PngEncoderId()?)?;
            let stream = InMemoryRandomAccessStream::new()?;
            page.RenderWithOptionsToStreamAsync(&stream, &options)?
                .get()?;
            let length = stream.Size()?;
            if length > u64::from(MAX_PAGE_PIXELS) * 4 + 8 * 1024 * 1024 {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x8007000eu32 as i32,
                )));
            }
            // On a scaled Windows desktop the PDF encoder can output more physical pixels
            // than its requested dimensions. WIC resamples directly to the cache's budget.
            stream.Seek(0)?;
            let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
            let transform = BitmapTransform::new()?;
            transform.SetScaledWidth(w)?;
            transform.SetScaledHeight(h)?;
            let data = decoder
                .GetPixelDataTransformedAsync(
                    BitmapPixelFormat::Rgba8,
                    BitmapAlphaMode::Straight,
                    &transform,
                    ExifOrientationMode::IgnoreExifOrientation,
                    ColorManagementMode::DoNotColorManage,
                )?
                .get()?
                .DetachPixelData()?;
            Ok(Pixels {
                width: w,
                height: h,
                rgba: std::sync::Arc::from(data.as_slice()),
            })
        })();
        page.Close()?;
        result
    }
}
