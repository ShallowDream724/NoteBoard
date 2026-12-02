//! Windows Imaging Component handles image codecs installed with the operating system.
use crate::{Pixels, check_size};
use std::{io, path::Path};
use windows::{
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    },
    Storage::{FileAccessMode, StorageFile},
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};

pub(super) fn load(path: &Path) -> io::Result<Pixels> {
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(io::Error::other)?;
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    let _apartment = Apartment;
    let path = std::path::absolute(path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))
        .and_then(|request| request.get())
        .map_err(io::Error::other)?;
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .and_then(|op| op.get())
        .map_err(io::Error::other)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.get())
        .map_err(|e| io::Error::other(format!("Windows 无法解码这张图片：{e}")))?;
    let width = decoder.OrientedPixelWidth().map_err(io::Error::other)?;
    let height = decoder.OrientedPixelHeight().map_err(io::Error::other)?;
    check_size(width, height)?;
    let transform = BitmapTransform::new().map_err(io::Error::other)?;
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )
        .and_then(|op| op.get())
        .and_then(|provider| provider.DetachPixelData())
        .map_err(io::Error::other)?;
    Ok(Pixels {
        width,
        height,
        rgba: data.as_slice().into(),
    })
}
