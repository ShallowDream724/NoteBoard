//! System light or dark appearance from the XDG desktop portal (`org.freedesktop.portal.Settings`).
//!
//! winit does not know it on X11 or report changes on Wayland. Only one read and one signal are
//! needed, so D-Bus messages are encoded here without a library. A background thread reads
//! `color-scheme` and waits for `SettingChanged`; without a bus or portal it ends and the
//! appearance is light.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Condvar, Mutex, Once};
use std::time::Duration;

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";

/// Longest [`dark`] waits for the first read, before the first window.
const FIRST_READ: Duration = Duration::from_millis(100);
/// Read and write timeout while connecting and authenticating.
const HANDSHAKE: Duration = Duration::from_secs(2);
/// Limit for a message's header fields and body; portal replies are tiny.
const MAX_PART: usize = 64 * 1024;
/// Serial of the read call, to match its reply.
const READ_SERIAL: u32 = 3;

/// The answer shared with the background thread.
static ANSWER: Answer = Answer::new();

/// Follows the appearance in the background, calling `changed`. Starts once.
pub(crate) fn watch(changed: impl Fn() + Send + 'static) {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("cpui-appearance".into()).spawn(move || {
            let _ = follow(&changed);
            // No portal or disconnected: keep any value, else record unavailable.
            ANSWER.publish(None, false);
        });
        if spawned.is_err() {
            ANSWER.publish(None, false);
        }
    });
}

/// `None` if unavailable; waits up to [`FIRST_READ`] at first.
pub(crate) fn dark() -> Option<bool> {
    ANSWER.read(FIRST_READ)
}

/// The appearance once known: `None` until answered, and the inner `None` when unavailable.
struct Answer {
    value: Mutex<Option<Option<bool>>>,
    answered: Condvar,
}

impl Answer {
    const fn new() -> Self {
        Self {
            value: Mutex::new(None),
            answered: Condvar::new(),
        }
    }

    /// Waits up to `wait` for the first answer, then records unavailable.
    fn read(&self, wait: Duration) -> Option<bool> {
        let value = self.value.lock().ok()?;
        let (mut value, _) =
            (self.answered).wait_timeout_while(value, wait, |value| value.is_none()).ok()?;
        *value.get_or_insert(None)
    }

    /// Stores an answer; `replace` overwrites an earlier one. Returns whether a value that may have
    /// been read changed, so windows must ask again. A first answer reaches readers still waiting.
    fn publish(&self, dark: Option<bool>, replace: bool) -> bool {
        let mut changed = false;
        if let Ok(mut value) = self.value.lock()
            && (replace || value.is_none())
        {
            changed = value.is_some_and(|value| value != dark);
            *value = Some(dark);
        }
        self.answered.notify_all();
        changed
    }
}

/// Subscribes, reads and then waits for changes until an error or disconnect.
fn follow(changed: &dyn Fn()) -> Option<()> {
    let mut bus = connect()?;
    let hello = call("org.freedesktop.DBus", "/org/freedesktop/DBus", "Hello");
    bus.write_all(&hello.finish(1, "org.freedesktop.DBus", "", &[])).ok()?;
    let rule = format!(
        "type='signal',interface='{SETTINGS}',member='SettingChanged',path='{PATH}',\
         arg0='{NAMESPACE}',arg1='{KEY}'"
    );
    let subscribe = call("org.freedesktop.DBus", "/org/freedesktop/DBus", "AddMatch");
    let subscribe = subscribe.finish(2, "org.freedesktop.DBus", "s", &[&rule]);
    bus.write_all(&subscribe).ok()?;
    let read = call(PORTAL, PATH, "Read").finish(READ_SERIAL, SETTINGS, "ss", &[NAMESPACE, KEY]);
    bus.write_all(&read).ok()?;
    // No timeout when waiting for signals.
    bus.set_read_timeout(None).ok()?;
    loop {
        let message = Message::read(&mut bus)?;
        match message.kind {
            Kind::Return if message.reply_to == Some(READ_SERIAL) => {
                let dark = Body::new(&message.body, message.big).variant(0).map(is_dark);
                // Late: windows took the appearance as unavailable after `FIRST_READ`.
                if ANSWER.publish(dark, true) {
                    changed();
                }
            }
            // No portal or setting: nothing to follow.
            Kind::Error if message.reply_to == Some(READ_SERIAL) => return None,
            Kind::Signal => {
                let mut body = Body::new(&message.body, message.big);
                let named = body.string()? == NAMESPACE && body.string()? == KEY;
                if let Some(value) = body.variant(0).filter(|_| named)
                    && ANSWER.publish(Some(is_dark(value)), true)
                {
                    changed();
                }
            }
            _ => {}
        }
    }
}

/// Only 1 (prefer dark) is dark. 0 is no preference (GNOME's default light), 2 prefers light.
fn is_dark(value: u32) -> bool {
    value == 1
}

fn connect() -> Option<UnixStream> {
    let uid = crate::platform::user_id();
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    let mut bus = match socket_of(&address) {
        Some(Socket::Path(path)) => UnixStream::connect(path).ok()?,
        Some(Socket::Abstract(name)) => connect_abstract(&name)?,
        // systemd's default address.
        None => UnixStream::connect(format!("/run/user/{uid}/bus")).ok()?,
    };
    bus.set_read_timeout(Some(HANDSHAKE)).ok()?;
    bus.set_write_timeout(Some(HANDSHAKE)).ok()?;
    // Auth: a zero byte, then the decimal user id in hex.
    let id: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
    bus.write_all(format!("\0AUTH EXTERNAL {id}\r\n").as_bytes()).ok()?;
    let mut reply = Vec::new();
    let mut byte = [0];
    while !reply.ends_with(b"\r\n") && reply.len() < 256 {
        bus.read_exact(&mut byte).ok()?;
        reply.push(byte[0]);
    }
    if !reply.starts_with(b"OK") {
        return None;
    }
    bus.write_all(b"BEGIN\r\n").ok()?;
    Some(bus)
}

#[derive(Debug, PartialEq, Eq)]
enum Socket {
    Path(String),
    /// Abstract namespace name (Linux only).
    Abstract(String),
}

/// First Unix socket in a `DBUS_SESSION_BUS_ADDRESS`: `;`-separated `unix:key=value,...`.
fn socket_of(address: &str) -> Option<Socket> {
    address.split(';').find_map(|entry| {
        let options = entry.strip_prefix("unix:")?;
        options.split(',').find_map(|option| {
            let (key, value) = option.split_once('=')?;
            match key {
                "path" => Some(Socket::Path(unescape(value))),
                "abstract" => Some(Socket::Abstract(unescape(value))),
                _ => None,
            }
        })
    })
}

/// Decodes `%XX` escapes.
fn unescape(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) if bytes[i] == b'%' => {
                out.push(byte);
                i += 3;
            }
            _ => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "linux")]
fn connect_abstract(name: &str) -> Option<UnixStream> {
    use std::os::linux::net::SocketAddrExt;
    let address = std::os::unix::net::SocketAddr::from_abstract_name(name).ok()?;
    UnixStream::connect_addr(&address).ok()
}

/// No abstract namespace on other Unix.
#[cfg(not(target_os = "linux"))]
fn connect_abstract(_: &str) -> Option<UnixStream> {
    None
}

/// A method call being written: little endian, offsets from the message start.
struct Call {
    buffer: Vec<u8>,
    destination: &'static str,
    path: &'static str,
    member: &'static str,
}

fn call(destination: &'static str, path: &'static str, member: &'static str) -> Call {
    Call {
        buffer: Vec::with_capacity(256),
        destination,
        path,
        member,
    }
}

impl Call {
    /// Pads to a multiple of `to`.
    fn align(&mut self, to: usize) {
        while !self.buffer.len().is_multiple_of(to) {
            self.buffer.push(0);
        }
    }

    fn u32(&mut self, value: u32) {
        self.align(4);
        self.buffer.extend(value.to_le_bytes());
    }

    /// String or object path: length, bytes, NUL.
    fn string(&mut self, text: &str) {
        self.u32(text.len() as u32);
        self.buffer.extend(text.as_bytes());
        self.buffer.push(0);
    }

    /// Signature: one-byte length, bytes, NUL.
    fn signature(&mut self, signature: &str) {
        self.buffer.push(signature.len() as u8);
        self.buffer.extend(signature.as_bytes());
        self.buffer.push(0);
    }

    /// A header field: code, type, value.
    fn field(&mut self, code: u8, kind: &str, value: &str) {
        self.align(8);
        self.buffer.push(code);
        self.signature(kind);
        if kind == "g" {
            self.signature(value);
        } else {
            self.string(value);
        }
    }

    /// Finishes the call; the body is the string `arguments` of type `signature`.
    fn finish(
        mut self,
        serial: u32,
        interface: &str,
        signature: &str,
        arguments: &[&str],
    ) -> Vec<u8> {
        let mut body = Call {
            buffer: Vec::new(),
            ..call("", "", "")
        };
        for argument in arguments {
            body.string(argument);
        }
        // Little endian, method call, no flags, protocol 1.
        self.buffer.extend([b'l', 1, 0, 1]);
        self.u32(body.buffer.len() as u32);
        self.u32(serial);
        // Header field array: reserve the length, fill it in later.
        self.u32(0);
        let start = self.buffer.len();
        let (path, member, destination) = (self.path, self.member, self.destination);
        self.field(1, "o", path);
        if !interface.is_empty() {
            self.field(2, "s", interface);
        }
        self.field(3, "s", member);
        self.field(6, "s", destination);
        if !signature.is_empty() {
            self.field(8, "g", signature);
        }
        let length = (self.buffer.len() - start) as u32;
        self.buffer[start - 4..start].copy_from_slice(&length.to_le_bytes());
        self.align(8);
        self.buffer.extend(body.buffer);
        self.buffer
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Return,
    Error,
    Signal,
    Other,
}

/// The parts of a received message used here.
#[derive(Debug)]
struct Message {
    kind: Kind,
    big: bool,
    /// Serial of the call this replies to.
    reply_to: Option<u32>,
    body: Vec<u8>,
}

impl Message {
    /// `None` on disconnect, bad format or a part over [`MAX_PART`].
    fn read(bus: &mut impl Read) -> Option<Message> {
        let mut fixed = [0; 16];
        bus.read_exact(&mut fixed).ok()?;
        let big = match fixed[0] {
            b'l' => false,
            b'B' => true,
            _ => return None,
        };
        let word = |at: usize| {
            let bytes = [fixed[at], fixed[at + 1], fixed[at + 2], fixed[at + 3]];
            if big {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            }
        };
        let (body_length, fields_length) = (word(4) as usize, word(12) as usize);
        if body_length > MAX_PART || fields_length > MAX_PART {
            return None;
        }
        // Fields are padded to 8; the 16-byte fixed header keeps alignment unchanged.
        let mut fields = vec![0; fields_length.next_multiple_of(8)];
        bus.read_exact(&mut fields).ok()?;
        let mut body = vec![0; body_length];
        bus.read_exact(&mut body).ok()?;
        let kind = match fixed[1] {
            2 => Kind::Return,
            3 => Kind::Error,
            4 => Kind::Signal,
            _ => Kind::Other,
        };
        Some(Message {
            kind,
            big,
            reply_to: reply_serial(&fields[..fields_length], big),
            body,
        })
    }
}

/// The reply serial field (code 5).
fn reply_serial(fields: &[u8], big: bool) -> Option<u32> {
    let mut reader = Body::new(fields, big);
    while reader.at < fields.len() {
        reader.align(8);
        let code = reader.byte()?;
        let kind = reader.signature()?;
        match kind {
            "u" if code == 5 => return reader.u32(),
            "u" => drop(reader.u32()?),
            "s" | "o" => drop(reader.string()?),
            "g" => drop(reader.signature()?),
            // Other field types are unused and cannot be skipped.
            _ => return None,
        }
    }
    None
}

/// Reads D-Bus wire data; offsets are from this slice, which starts 8-aligned in the message.
struct Body<'a> {
    bytes: &'a [u8],
    at: usize,
    big: bool,
}

impl<'a> Body<'a> {
    fn new(bytes: &'a [u8], big: bool) -> Body<'a> {
        Body { bytes, at: 0, big }
    }

    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let bytes: [u8; 4] = self.bytes.get(self.at..self.at + 4)?.try_into().ok()?;
        self.at += 4;
        Some(if self.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// `length` bytes followed by a NUL.
    fn text(&mut self, length: usize) -> Option<&'a str> {
        let text = self.bytes.get(self.at..self.at.checked_add(length)?)?;
        self.at += length + 1;
        std::str::from_utf8(text).ok()
    }

    fn string(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        self.text(length)
    }

    fn signature(&mut self) -> Option<&'a str> {
        let length = usize::from(self.byte()?);
        self.text(length)
    }

    /// A u32 in a variant. Variants nest (the portal's `Read` has two); stops at depth 4.
    fn variant(&mut self, depth: u8) -> Option<u32> {
        match self.signature()? {
            "u" => self.u32(),
            "v" if depth < 4 => self.variant(depth + 1),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
