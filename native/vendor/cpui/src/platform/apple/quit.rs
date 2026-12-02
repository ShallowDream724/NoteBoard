//! Quitting asks the application first, as closing a window does (macOS).

use std::ffi::c_char;
use std::sync::OnceLock;

use objc2::ffi;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel};

/// Called instead of terminating.
static REQUEST: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// `NSApplicationTerminateReply`.
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

/// Four-character codes of the quit Apple event and its reason (`kAEQuitReason`).
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// Reasons the system quits applications as a session ends: log out, restart or shut down, with
/// or without its confirmation dialog, and quit all.
const SESSION_END: [u32; 7] = [
    u32::from_be_bytes(*b"logo"),
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"rrst"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"rsdn"),
    u32::from_be_bytes(*b"shut"),
    u32::from_be_bytes(*b"quia"),
];

type ShouldTerminate = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;

/// Adds `applicationShouldTerminate:` to the application delegate, which winit does not implement,
/// so that the Quit menu item, Command + Q and the Dock call `request` instead of terminating.
///
/// The reply cannot wait for the application: while it waits, the system runs a run loop mode in
/// which winit dispatches no events. So the quit is cancelled and `request` decides whether to
/// exit. A logout, restart or shutdown terminates at once, since cancelling it would stop the
/// system's quit, with a message that the application interrupted it, even when the application
/// agrees. Call on the main thread after the event loop
/// is built.
pub(crate) fn ask_before_quit(request: impl Fn() + Send + Sync + 'static) {
    if REQUEST.set(Box::new(request)).is_err() {
        return;
    }
    // SAFETY: on the main thread; the delegate is null-checked and its class is valid. The
    // signature and its encoding ("NSUInteger, self, _cmd, sender") match the delegate method, and
    // `ShouldTerminate`, like `Imp`, is an `extern "C-unwind"` function pointer. Adding fails and
    // changes nothing if the class already implements the method.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return;
        }
        let class = ffi::object_getClass(delegate);
        let imp = std::mem::transmute::<ShouldTerminate, Imp>(should_terminate);
        let types = c"Q@:@".as_ptr().cast::<c_char>();
        ffi::class_addMethod(
            class.cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            types,
        );
    }
}

extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    match REQUEST.get() {
        Some(request) if !quit_reason().is_some_and(|reason| SESSION_END.contains(&reason)) => {
            request();
            TERMINATE_CANCEL
        }
        _ => TERMINATE_NOW,
    }
}

/// The reason of the quit Apple event being handled. `None` for Command + Q and the Quit menu item,
/// which send no event, and for the Dock, whose event gives no reason.
///
/// Applications read the reason as an attribute of type `typeType`, though the headers call it a
/// parameter: both are read, and an enumerated value is accepted too.
fn quit_reason() -> Option<u32> {
    // SAFETY: AppKit calls the delegate on the main thread; every returned object is
    // null-checked before use and only read during this call.
    unsafe {
        let manager: *mut AnyObject =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: *mut AnyObject = msg_send![manager.as_ref()?, currentAppleEvent];
        let event = event.as_ref()?;
        let class: u32 = msg_send![event, eventClass];
        let id: u32 = msg_send![event, eventID];
        if class != CORE_EVENT_CLASS || id != QUIT_APPLICATION {
            return None;
        }
        let mut reason: *mut AnyObject =
            msg_send![event, attributeDescriptorForKeyword: QUIT_REASON];
        if reason.is_null() {
            reason = msg_send![event, paramDescriptorForKeyword: QUIT_REASON];
        }
        let reason = reason.as_ref()?;
        let code: u32 = msg_send![reason, typeCodeValue];
        let code = if code == 0 {
            msg_send![reason, enumCodeValue]
        } else {
            code
        };
        (code != 0).then_some(code)
    }
}
