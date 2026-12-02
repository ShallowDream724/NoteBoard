use std::{io, slice};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

pub struct Clipboard;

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
    const MAX_SIZE: usize = 16 * 1024 * 1024;
    let format = unsafe { RegisterClipboardFormatW(windows::core::w!("HTML Format")) };
    if format == 0 || unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    let _clipboard = Clipboard::open_inner(0).map_err(io::Error::other)?;
    let handle = match unsafe { GetClipboardData(format) } {
        Ok(handle) => HGLOBAL(handle.0),
        Err(_) => return Ok(None),
    };
    let size = unsafe { GlobalSize(handle) };
    if size == 0 || size > MAX_SIZE {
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
