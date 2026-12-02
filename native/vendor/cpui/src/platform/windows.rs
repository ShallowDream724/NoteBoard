//! Windows features winit lacks: clipboard text, file dialogs and the system appearance.

// Scope: this module and its children. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Win32 clipboard, dialog and registry APIs

pub(crate) mod appearance;
mod file_dialog;

pub(crate) use file_dialog::{raise as raise_file_dialog, show as show_file_dialog};

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

/// NUL-terminated UTF-16 text.
const CF_UNICODETEXT: u32 = 13;

/// Clipboard managers and others hold the clipboard briefly, so retry.
const OPEN_ATTEMPTS: u32 = 5;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(5);

/// Runs `f` with the clipboard open; `None` if it stays busy.
fn with_clipboard<R>(f: impl FnOnce() -> Option<R>) -> Option<R> {
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: opened without an owner window and, once open, closed whatever `f` returns.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                let result = f();
                CloseClipboard();
                return result;
            }
        }
        if attempt + 1 < OPEN_ATTEMPTS {
            std::thread::sleep(OPEN_RETRY);
        }
    }
    None
}

pub(crate) fn text() -> Option<String> {
    with_clipboard(|| {
        // SAFETY: the clipboard is open; the valid handle is locked, read as UTF-16 up to a NUL
        // within `GlobalSize` (other programs may omit the NUL), then unlocked.
        unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let units = GlobalSize(handle) / 2;
            let data = GlobalLock(handle).cast::<u16>();
            if data.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(data, units);
            let len = all.iter().position(|&c| c == 0).unwrap_or(units);
            let text = String::from_utf16_lossy(&all[..len]);
            GlobalUnlock(handle);
            Some(text)
        }
    })
}

pub(crate) fn set_text(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    with_clipboard(|| {
        // SAFETY: the clipboard is open; NUL-terminated UTF-16 is written to movable global memory,
        // which the system owns once handed over; it is freed here if that fails.
        unsafe {
            EmptyClipboard();
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if memory.is_null() {
                return None;
            }
            let data = GlobalLock(memory).cast::<u16>();
            if data.is_null() {
                GlobalFree(memory);
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), data, wide.len());
            GlobalUnlock(memory);
            if SetClipboardData(CF_UNICODETEXT, memory).is_null() {
                GlobalFree(memory);
            }
            Some(())
        }
    });
}
