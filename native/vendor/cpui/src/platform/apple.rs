//! Apple features winit lacks: frame pacing, clipboard, text inserted by the IME on key press, file
//! dialogs and asking before quitting (macOS), and system text field input (iOS).

// Scope: this module and its children. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Objective-C messaging and runtime

mod clipboard;
mod display_link;
#[cfg(target_os = "macos")]
mod file_dialog;
#[cfg(target_os = "macos")]
mod inserted;
#[cfg(target_os = "macos")]
mod quit;
#[cfg(target_os = "ios")]
mod text_field;

pub(crate) use clipboard::{set_text as set_clipboard_text, text as clipboard_text};
pub(crate) use display_link::DisplayLink;
#[cfg(target_os = "macos")]
pub(crate) use file_dialog::show as show_file_dialog;
#[cfg(target_os = "macos")]
pub(crate) use inserted::{capture_inserted_text, with_inserted_text};
#[cfg(target_os = "macos")]
pub(crate) use quit::ask_before_quit;
#[cfg(target_os = "ios")]
pub(crate) use text_field::{focus as focus_text_field, take_events as take_text_events};

use std::ffi::{CStr, c_char};

use objc2::msg_send;
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "macos")]
use winit::window::Window;

#[cfg(target_os = "macos")]
fn ns_view(window: &Window) -> Option<&AnyObject> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the handle is from a live winit window, so `ns_view` is a valid NSView, and callers
    // are on the main thread. The reference lives no longer than `window`.
    Some(unsafe { handle.ns_view.cast().as_ref() })
}

/// Copies an `NSString`; null is empty.
///
/// # Safety
///
/// `string` is null or points to a valid `NSString`.
pub(crate) unsafe fn rust_string(string: *mut AnyObject) -> String {
    // SAFETY: guaranteed by the caller; `UTF8String` lives until the string is freed and is copied
    // at once after the null check.
    unsafe {
        let Some(string) = string.as_ref() else {
            return String::new();
        };
        let utf8: *const c_char = msg_send![string, UTF8String];
        if utf8.is_null() {
            String::new()
        } else {
            CStr::from_ptr(utf8).to_string_lossy().into_owned()
        }
    }
}
