//! System light or dark appearance, read from the registry.
//!
//! winit follows the system only for a window created without a theme, and once a theme is set
//! its `theme()` keeps the old value and `WM_SETTINGCHANGE` restores the system's title bar. So
//! windows are given a theme always, and the setting is read and watched here.

use std::sync::Once;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, WAIT_OBJECT_0};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_DWORD, RegCloseKey,
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

/// The key holding `AppsUseLightTheme`, under `HKEY_CURRENT_USER`.
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// Whether applications should be dark: `AppsUseLightTheme` is 0. Light when the value is missing,
/// as before Windows 10 1809.
pub(crate) fn dark() -> bool {
    let path = wide(PERSONALIZE);
    let name = wide("AppsUseLightTheme");
    let mut value: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the strings are NUL-terminated; `value` holds the DWORD `size` describes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && value == 0
}

/// Calls `changed` from a background thread when the setting changes. Starts once.
pub(crate) fn watch(changed: impl Fn() + Send + 'static) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("cpui-appearance".into()).spawn(move || {
            follow(&changed);
        });
    });
}

/// Waits for changes to the key until it cannot be watched. A notification fires once, so it is
/// requested again before each read: a change made while reading then signals the next wait
/// instead of being lost, as Windows writes several values of the key in turn.
fn follow(changed: &dyn Fn()) {
    let path = wide(PERSONALIZE);
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: `path` is NUL-terminated and `key` a writable local.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_NOTIFY, &mut key) }
        != ERROR_SUCCESS
    {
        return;
    }
    // SAFETY: an unnamed auto-reset event with default security, closed below.
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
    if !event.is_null() {
        // The key holds other values too: notify only when the result changes.
        let mut last = None;
        loop {
            // SAFETY: `key` is open with `KEY_NOTIFY` and `event` is valid; this thread stays
            // alive while waiting, as an asynchronous notification requires.
            let status =
                unsafe { RegNotifyChangeKeyValue(key, 0, REG_NOTIFY_CHANGE_LAST_SET, event, 1) };
            if status != ERROR_SUCCESS {
                break;
            }
            let now = dark();
            if last.is_some_and(|last| last != now) {
                changed();
            }
            last = Some(now);
            // SAFETY: `event` is a valid event handle.
            if unsafe { WaitForSingleObject(event, INFINITE) } != WAIT_OBJECT_0 {
                break;
            }
        }
        // SAFETY: `event` was created above and is not used after.
        unsafe { CloseHandle(event) };
    }
    // SAFETY: `key` was opened above and is not used after.
    unsafe { RegCloseKey(key) };
}

/// NUL-terminated UTF-16.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
