//! Windows reads the PDF from its file; only requested pages become bitmaps.
use crate::Pixels;
use std::path::Path;
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    },
    Storage::{
        StorageFile,
        Streams::InMemoryRandomAccessStream,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Result},
};

/// Used on one dedicated worker thread. Release apartment-bound objects before uninitializing.
pub struct PdfFile {
    doc: PdfDocument,
    _apartment: Apartment,
}

struct Apartment(std::marker::PhantomData<std::rc::Rc<()>>);

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

impl PdfFile {
    pub fn open(path: &Path) -> Result<Self> {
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

    pub fn len(&self) -> Result<u32> {
        self.doc.PageCount()
    }

    pub fn page_size(&self, index: u32) -> Result<(f32, f32)> {
        let page = self.doc.GetPage(index)?;
        let size = page.Size();
        page.Close()?;
        size.map(|s| (s.Width, s.Height))
    }

    pub fn render(&self, index: u32, width: u32) -> Result<Pixels> {
        let page = self.doc.GetPage(index)?;
        let result = (|| {
            let size = page.Size()?;
            if !(size.Width > 0.0 && size.Height > 0.0) {
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x80070057u32 as i32,
                )));
            }
            // Limit a decoded preview to 16 MiB, including extraordinarily tall pages.
            let aspect = f64::from(size.Height) / f64::from(size.Width);
            let w = f64::from(width.clamp(1, 4096))
                .min((4_194_304.0 / aspect).sqrt())
                .clamp(1., 4096.)
                .floor() as u32;
            let h = (f64::from(w) * aspect)
                .round()
                .clamp(1., (4_194_304 / w) as f64) as u32;
            let options = PdfPageRenderOptions::new()?;
            options.SetDestinationWidth(w)?;
            options.SetDestinationHeight(h)?;
            options.SetBitmapEncoderId(BitmapEncoder::PngEncoderId()?)?;
            let stream = InMemoryRandomAccessStream::new()?;
            page.RenderWithOptionsToStreamAsync(&stream, &options)?
                .get()?;
            let length = stream.Size()?;
            if length > 24 * 1024 * 1024 {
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
            let data = decoder.GetPixelDataTransformedAsync(
                BitmapPixelFormat::Rgba8, BitmapAlphaMode::Straight, &transform,
                ExifOrientationMode::IgnoreExifOrientation, ColorManagementMode::DoNotColorManage,
            )?.get()?.DetachPixelData()?;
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
