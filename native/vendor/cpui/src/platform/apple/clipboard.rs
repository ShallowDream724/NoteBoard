//! Clipboard text: `NSPasteboard` on macOS, `UIPasteboard` on iOS.

use std::ffi::c_void;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use objc2::runtime::Bool;
use objc2::{class, msg_send};

use super::rust_string;

const UTF8: usize = 4;

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
// SAFETY: matches AppKit's symbol, a global NSString pointer valid for the whole process.
unsafe extern "C" {
    static NSPasteboardTypeString: &'static AnyObject;
}

pub(super) fn ns_string(text: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: the uninitialized `alloc` result is initialized at once; the bytes are valid for the
    // call with the right length; failure returns nil.
    unsafe {
        let string: Allocated<AnyObject> = msg_send![class!(NSString), alloc];
        let bytes = text.as_ptr().cast::<c_void>();
        msg_send![string, initWithBytes: bytes, length: text.len(), encoding: UTF8]
    }
}

pub(crate) fn text() -> Option<String> {
    // SAFETY: public pasteboard methods on the main thread; the result is nil or a valid NSString.
    unsafe {
        #[cfg(target_os = "macos")]
        let string: *mut AnyObject = {
            let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            msg_send![board, stringForType: NSPasteboardTypeString]
        };
        #[cfg(target_os = "ios")]
        let string: *mut AnyObject = {
            let board: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            msg_send![board, string]
        };
        (!string.is_null()).then(|| rust_string(string))
    }
}

pub(crate) fn set_text(text: &str) {
    let Some(string) = ns_string(text) else {
        return;
    };
    // SAFETY: public pasteboard methods on the main thread; `string` is a valid NSString.
    unsafe {
        #[cfg(target_os = "macos")]
        {
            let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: isize = msg_send![board, clearContents];
            let _: Bool = msg_send![board, setString: &*string, forType: NSPasteboardTypeString];
        }
        #[cfg(target_os = "ios")]
        {
            let board: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            let _: () = msg_send![board, setString: &*string];
        }
    }
}
