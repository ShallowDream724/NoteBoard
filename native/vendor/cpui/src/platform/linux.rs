//! Clipboard text on Linux and other Unix desktops via the X11 `CLIPBOARD` selection (through
//! `XWayland` on Wayland). File dialogs are in [`file_dialog`].
//!
//! A background thread owns the connection, serving our text and receiving others'. Incremental
//! transfer of text over the X11 request limit is not supported.

pub(crate) mod appearance;
mod file_dialog;

pub(crate) use file_dialog::show as show_file_dialog;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

/// Longest wait for another program's clipboard.
const TIMEOUT: Duration = Duration::from_millis(500);

struct Atoms {
    clipboard: Atom,
    utf8: Atom,
    targets: Atom,
    incr: Atom,
    /// Window property receiving the text.
    property: Atom,
}

/// The connection and the window receiving selection events.
struct X11 {
    conn: RustConnection,
    window: Window,
    atoms: Atoms,
    /// Text while we own the clipboard.
    owned: Mutex<Option<String>>,
    /// The owner's text or refusal, from the background thread.
    replies: Mutex<Receiver<Option<String>>>,
}

/// Connected on first use; a failure is not retried.
static X: OnceLock<Option<&'static X11>> = OnceLock::new();

fn connect() -> Option<&'static X11> {
    let (conn, screen) = RustConnection::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let window = conn.generate_id().ok()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        COPY_FROM_PARENT,
        &CreateWindowAux::new(),
    )
    .ok()?;
    let atom = |name: &[u8]| Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let atoms = Atoms {
        clipboard: atom(b"CLIPBOARD")?,
        utf8: atom(b"UTF8_STRING")?,
        targets: atom(b"TARGETS")?,
        incr: atom(b"INCR")?,
        property: atom(b"CPUI_CLIPBOARD")?,
    };
    conn.flush().ok()?;
    let (send, replies) = channel();
    let x: &'static X11 = Box::leak(Box::new(X11 {
        conn,
        window,
        atoms,
        owned: Mutex::new(None),
        replies: Mutex::new(replies),
    }));
    std::thread::Builder::new()
        .name("cpui-clipboard".into())
        .spawn(move || serve(x, &send))
        .ok()?;
    Some(x)
}

/// Handles selection events until disconnected.
fn serve(x: &X11, replies: &Sender<Option<String>>) {
    while let Ok(event) = x.conn.wait_for_event() {
        match event {
            Event::SelectionRequest(request) => answer(x, &request),
            Event::SelectionClear(clear) => lost(x, clear.selection),
            Event::SelectionNotify(notify) => {
                let _ = replies.send(received(x, notify.property));
            }
            _ => {}
        }
    }
}

/// Handles selection loss. The notice may arrive after we copied and took ownership again, so check
/// ownership first. Holding the `owned` lock prevents interleaving with [`set_text`].
fn lost(x: &X11, selection: Atom) {
    let mut owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    let owner = (x.conn.get_selection_owner(selection).ok())
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.owner);
    if owner != Some(x.window) {
        *owned = None;
    }
}

/// Sends our text to a requester, refusing unsupported formats.
fn answer(x: &X11, request: &SelectionRequestEvent) {
    let atoms = &x.atoms;
    let owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    let (target, property, requestor) = (request.target, request.property, request.requestor);
    let string = u32::from(AtomEnum::STRING);
    let done = if target == atoms.targets {
        let formats = [atoms.targets, atoms.utf8, string];
        let kind = AtomEnum::ATOM;
        let set = x.conn.change_property32(PropMode::REPLACE, requestor, property, kind, &formats);
        set.is_ok()
    } else if let Some(text) = owned.as_deref()
        && (target == atoms.utf8 || target == string)
    {
        let bytes = text.as_bytes();
        let set = x.conn.change_property8(PropMode::REPLACE, requestor, property, target, bytes);
        set.is_ok()
    } else {
        false
    };
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: request.time,
        requestor,
        selection: request.selection,
        target,
        property: if done { property } else { NONE },
    };
    let _ = x.conn.send_event(false, requestor, EventMask::NO_EVENT, notify);
    let _ = x.conn.flush();
}

/// Reads and deletes `property`; `None` if refused or incremental.
fn received(x: &X11, property: Atom) -> Option<String> {
    if property == NONE {
        return None;
    }
    let request = x.conn.get_property(true, x.window, property, AtomEnum::ANY, 0, u32::MAX);
    let reply = request.ok()?.reply().ok()?;
    (reply.type_ != x.atoms.incr).then(|| String::from_utf8_lossy(&reply.value).into_owned())
}

pub(crate) fn text() -> Option<String> {
    let x = (*X.get_or_init(connect))?;
    if let Some(text) = x.owned.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        return Some(text);
    }
    let replies = x.replies.lock().unwrap_or_else(PoisonError::into_inner);
    // Drop replies that arrived after a timeout.
    while replies.try_recv().is_ok() {}
    let atoms = &x.atoms;
    let (window, property) = (x.window, atoms.property);
    let convert =
        x.conn
            .convert_selection(window, atoms.clipboard, atoms.utf8, property, CURRENT_TIME);
    convert.ok()?;
    x.conn.flush().ok()?;
    replies.recv_timeout(TIMEOUT).ok()?
}

pub(crate) fn set_text(text: &str) {
    let Some(x) = *X.get_or_init(connect) else {
        return;
    };
    // Hold the lock until the ownership request is sent, so [`lost`] cannot interleave.
    let mut owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    *owned = Some(text.to_owned());
    let _ = x.conn.set_selection_owner(x.window, x.atoms.clipboard, CURRENT_TIME);
    let _ = x.conn.flush();
}
