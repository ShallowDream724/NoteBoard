use std::{io, slice};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

pub struct Clipboard;

const UNICODE_TEXT: u32 = 13;
const MAX_RICH_FORMAT: usize = 16 * 1024 * 1024;

pub struct RichTextSnapshot {
    pub text: Option<String>,
    pub html: Option<Vec<u8>>,
    pub document_slice: Option<Vec<u8>>,
    pub image: Option<ClipboardImage>,
}

pub enum ClipboardImage {
    Png(Vec<u8>),
    Dib(Vec<u8>),
}

impl Clipboard {
    pub fn open(owner: usize) -> Result<Self, String> {
        if owner == 0 {
            return Err("无法取得剪贴板窗口句柄".into());
        }
        Self::open_inner(owner)
    }

    fn open_inner(owner: usize) -> Result<Self, String> {
        unsafe { OpenClipboard(HWND(owner as *mut core::ffi::c_void)) }
            .map_err(|error| error.to_string())?;
        Ok(Self)
    }
}

pub fn read_html_bytes() -> io::Result<Option<Vec<u8>>> {
    let format = html_format();
    if format == 0 || unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    let _clipboard = Clipboard::open_inner(0).map_err(io::Error::other)?;
    read_utf8_bytes(format)
}

fn html_format() -> u32 {
    unsafe { RegisterClipboardFormatW(windows::core::w!("HTML Format")) }
}

fn document_slice_format() -> u32 {
    unsafe { RegisterClipboardFormatW(windows::core::w!("application/x-noteboard-document-slice")) }
}

pub fn read_rich_text() -> io::Result<RichTextSnapshot> {
    let _clipboard = Clipboard::open_inner(0).map_err(io::Error::other)?;
    let text = read_bytes(UNICODE_TEXT, MAX_RICH_FORMAT * 2)?.map(|bytes| {
        let units: Vec<_> = bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|&unit| unit != 0)
            .collect();
        String::from_utf16_lossy(&units)
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    });
    let document_slice = read_utf8_bytes(document_slice_format())?;
    let image = if text.as_deref().is_none_or(str::is_empty) && document_slice.is_none() {
        read_image()?
    } else {
        None
    };
    Ok(RichTextSnapshot {
        text,
        html: read_utf8_bytes(html_format())?,
        document_slice,
        image,
    })
}

fn read_image() -> io::Result<Option<ClipboardImage>> {
    const MAX_IMAGE: usize = 36 * 1024 * 1024;
    let png_format = unsafe { RegisterClipboardFormatW(windows::core::w!("PNG")) };
    if let Some(png) = read_bytes(png_format, MAX_IMAGE)? {
        return Ok(Some(ClipboardImage::Png(png)));
    }
    // CF_DIBV5 preserves alpha, while older applications can offer CF_DIB.
    for format in [17, 8] {
        if let Some(dib) = read_bytes(format, MAX_IMAGE)? {
            return Ok(Some(ClipboardImage::Dib(dib)));
        }
    }
    Ok(None)
}

pub fn read_bitmap() -> io::Result<Option<ClipboardImage>> {
    let _clipboard = Clipboard::open_inner(0).map_err(io::Error::other)?;
    read_image()
}

pub fn write_rich_text(
    owner: usize,
    text: &str,
    html: &[u8],
    document_slice: &[u8],
) -> Result<(), String> {
    let html_format = html_format();
    let document_slice_format = document_slice_format();
    if html_format == 0 || document_slice_format == 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let windows_text = text
        .replace('\0', "\u{fffd}")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n");
    let text: Vec<u8> = windows_text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut text = OwnedGlobal::from_bytes(&text)?;
    let mut html = OwnedGlobal::from_bytes(html)?;
    let mut document = OwnedGlobal::from_bytes(document_slice)?;
    let _clipboard = Clipboard::open(owner)?;
    unsafe { EmptyClipboard() }.map_err(|error| error.to_string())?;
    text.give_to_clipboard(UNICODE_TEXT)?;
    html.give_to_clipboard(html_format)?;
    document.give_to_clipboard(document_slice_format)
}

fn read_utf8_bytes(format: u32) -> io::Result<Option<Vec<u8>>> {
    let mut payload = read_bytes(format, MAX_RICH_FORMAT)?;
    if let Some(bytes) = &mut payload
        && let Some(end) = bytes.iter().position(|&byte| byte == 0)
    {
        bytes.truncate(end);
    }
    Ok(payload)
}

fn read_bytes(format: u32, limit: usize) -> io::Result<Option<Vec<u8>>> {
    if format == 0 || unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    let handle = match unsafe { GetClipboardData(format) } {
        Ok(handle) => HGLOBAL(handle.0),
        Err(_) => return Ok(None),
    };
    let size = unsafe { GlobalSize(handle) };
    if size == 0 || size > limit {
        return Ok(None);
    }
    let data = unsafe { GlobalLock(handle) }.cast::<u8>();
    if data.is_null() {
        return Err(io::Error::last_os_error());
    }
    // The handle stays locked and the clipboard stays open while copying.
    let bytes = unsafe { slice::from_raw_parts(data, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(handle) };
    Ok(Some(bytes))
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub struct OwnedGlobal(Option<HGLOBAL>);

impl OwnedGlobal {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }
            .map_err(|error| error.to_string())?;
        let pointer = unsafe { GlobalLock(handle) } as *mut u8;
        if pointer.is_null() {
            let _ = unsafe { GlobalFree(handle) };
            return Err("无法锁定剪贴板内存".into());
        }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer, bytes.len()) };
        let _ = unsafe { GlobalUnlock(handle) };
        Ok(Self(Some(handle)))
    }

    pub fn give_to_clipboard(&mut self, format: u32) -> Result<(), String> {
        let handle = self.0.ok_or("剪贴板内存已转移")?;
        unsafe { SetClipboardData(format, HANDLE(handle.0)) }.map_err(|error| error.to_string())?;
        self.0 = None; // Windows owns it only after SetClipboardData succeeds.
        Ok(())
    }
}

impl Drop for OwnedGlobal {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = unsafe { GlobalFree(handle) };
        }
    }
}
