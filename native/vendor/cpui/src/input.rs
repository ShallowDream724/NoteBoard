//! Pointer, wheel, key, text and input method input of one frame.

/// A named key or editing action.
///
/// # Examples
///
/// ```
/// # use cpui::Key;
/// # let mut row = 0_usize;
/// # cpui::doctest::show(move |ui| {
/// if ui.key_pressed(Key::Down) {
///     row += 1;
/// }
/// if ui.key_pressed(Key::Up) {
///     row = row.saturating_sub(1);
/// }
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Key {
    /// Backspace.
    Backspace,
    /// Forward delete.
    Delete,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Previous word (Option / Ctrl + Left).
    WordLeft,
    /// Next word (Option / Ctrl + Right).
    WordRight,
    /// Select all (Command / Ctrl + A).
    SelectAll,
    /// Copy (Command / Ctrl + C).
    Copy,
    /// Cut (Command / Ctrl + X).
    Cut,
    /// Home, or Command + Left on macOS.
    Home,
    /// End, or Command + Right on macOS.
    End,
    /// Enter.
    Enter,
    /// Tab: focuses the next widget, with Shift the previous one.
    Tab,
    /// Space: activates the focused button, checkbox or switch.
    Space,
    /// Escape.
    Escape,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// F1.
    F1,
    /// F2.
    F2,
    /// F3.
    F3,
    /// F4.
    F4,
    /// F5.
    F5,
    /// F6.
    F6,
    /// F7.
    F7,
    /// F8.
    F8,
    /// F9.
    F9,
    /// F10.
    F10,
    /// F11.
    F11,
    /// F12.
    F12,
}

const KEY_NAMES: [(&str, Key); 28] = [
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    ("home", Key::Home),
    ("end", Key::End),
    ("enter", Key::Enter),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("escape", Key::Escape),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("f1", Key::F1),
    ("f2", Key::F2),
    ("f3", Key::F3),
    ("f4", Key::F4),
    ("f5", Key::F5),
    ("f6", Key::F6),
    ("f7", Key::F7),
    ("f8", Key::F8),
    ("f9", Key::F9),
    ("f10", Key::F10),
    ("f11", Key::F11),
    ("f12", Key::F12),
    ("esc", Key::Escape),
    ("return", Key::Enter),
];

/// A set of keys, with one more bit for text input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct KeySet(u64);

/// Text input: characters without command keys, and paste.
const TEXT: u64 = 1 << 63;

impl KeySet {
    pub(crate) const ACTIVATE: KeySet = KeySet::of(&[Key::Space, Key::Enter]);
    pub(crate) const EDITING: KeySet = KeySet(
        KeySet::of(&[
            Key::Backspace,
            Key::Delete,
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::WordLeft,
            Key::WordRight,
            Key::SelectAll,
            Key::Copy,
            Key::Cut,
            Key::Home,
            Key::End,
            Key::Enter,
            Key::Space,
        ])
        .0 | TEXT,
    );

    pub(crate) const fn of(keys: &[Key]) -> KeySet {
        let mut bits = 0;
        let mut index = 0;
        while index < keys.len() {
            bits |= 1 << keys[index] as u64;
            index += 1;
        }
        KeySet(bits)
    }

    pub(crate) const fn union(self, other: KeySet) -> KeySet {
        KeySet(self.0 | other.0)
    }

    pub(crate) fn contains(self, key: Key) -> bool {
        self.0 & (1 << key as u64) != 0
    }

    /// The editing key is in the set, or the set has text and `shortcut` types text.
    pub(crate) fn covers(self, shortcut: Shortcut) -> bool {
        shortcut.editing().is_some_and(|key| self.contains(key))
            || (self.0 & TEXT != 0 && shortcut.types_text())
    }
}

/// The pointer shape.
///
/// # Examples
///
/// ```
/// # use cpui::CursorIcon;
/// # cpui::doctest::show(move |ui| {
/// let divider = ui.canvas(6, 120).paint(|_| {});
/// if divider.hovered() || divider.pressed() {
///     ui.set_cursor(CursorIcon::ResizeHorizontal);
/// }
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum CursorIcon {
    /// Arrow.
    #[default]
    Default,
    /// Hand, for links and other clickable content.
    Pointer,
    /// I-beam, for text.
    Text,
    /// Open hand.
    Grab,
    /// Closed hand.
    Grabbing,
    /// Horizontal resize.
    ResizeHorizontal,
    /// Vertical resize.
    ResizeVertical,
    /// Not allowed.
    NotAllowed,
}

/// Whether keys follow Apple's conventions: Command for shortcuts, Option for words. In a
/// browser that is the machine the page runs on.
fn apple() -> bool {
    crate::platform::apple_keys()
}

/// The modifier keys held with a key.
///
/// # Examples
///
/// ```
/// use cpui::{Mods, Shortcut};
///
/// let shortcut = Shortcut::parse("ctrl-shift-t").unwrap();
/// assert_eq!(shortcut.mods, Mods { ctrl: true, shift: true, ..Mods::default() });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Mods {
    /// Command, on macOS and iOS only.
    pub cmd: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt (Option on macOS).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
}

impl Mods {
    pub(crate) fn command(self) -> bool {
        if apple() { self.cmd } else { self.ctrl }
    }

    fn with_command(mut self) -> Mods {
        if apple() {
            self.cmd = true;
        } else {
            self.ctrl = true;
        }
        self
    }
}

/// The key of a [`Shortcut`]: a character key or a named key.
///
/// # Examples
///
/// ```
/// use cpui::{Key, KeyCode, Shortcut};
///
/// assert_eq!(Shortcut::parse("f5").unwrap().key, KeyCode::Named(Key::F5));
/// assert_eq!(Shortcut::parse("mod-k").unwrap().key, KeyCode::Char('k'));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyCode {
    /// A lowercase character without Shift applied (`1`, not `!`).
    Char(char),
    /// A named key.
    ///
    /// The editing actions (`WordLeft`, `WordRight`, `SelectAll`, `Copy`, `Cut`) never appear here.
    /// Bind the keys that produce them, such as `mod-a`.
    Named(Key),
}

impl From<char> for KeyCode {
    fn from(key: char) -> KeyCode {
        KeyCode::Char(key.to_ascii_lowercase())
    }
}

impl From<Key> for KeyCode {
    fn from(key: Key) -> KeyCode {
        KeyCode::Named(key)
    }
}

/// A key with modifier keys, such as Command + Shift + S or F5.
///
/// See [`Ui::shortcut_pressed`](crate::Ui::shortcut_pressed) and [`Keymap`](crate::Keymap).
///
/// # Examples
///
/// ```
/// use cpui::{Key, KeyCode, Shortcut};
///
/// let save_as = Shortcut::command('S').shift();
/// assert_eq!(save_as.key, KeyCode::Char('s'));
/// assert_eq!(Shortcut::parse("mod-shift-s"), Some(save_as));
/// assert_eq!(Shortcut::new(Key::F2), Shortcut::parse("f2").unwrap());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shortcut {
    /// Modifier keys.
    pub mods: Mods,
    /// Key.
    pub key: KeyCode,
}

/// Writes `⇧⌘S` on macOS and iOS, `Ctrl+Shift+S` elsewhere.
///
/// # Examples
///
/// ```
/// use cpui::Shortcut;
///
/// let text = Shortcut::command('s').to_string();
/// assert!(text == "⌘S" || text == "Ctrl+S");
/// ```
impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Mods {
            cmd,
            ctrl,
            alt,
            shift,
        } = self.mods;
        let mods = if apple() {
            [(ctrl, "⌃"), (alt, "⌥"), (shift, "⇧"), (cmd, "⌘")]
        } else {
            [
                (cmd, "Cmd+"),
                (ctrl, "Ctrl+"),
                (alt, "Alt+"),
                (shift, "Shift+"),
            ]
        };
        for (held, text) in mods {
            if held {
                f.write_str(text)?;
            }
        }
        match self.key {
            KeyCode::Char(key) => write!(f, "{}", key.to_uppercase()),
            KeyCode::Named(key) => f.write_str(key_label(key)),
        }
    }
}

fn key_label(key: Key) -> &'static str {
    let (apple, other) = match key {
        Key::Backspace => ("⌫", "Backspace"),
        Key::Delete => ("⌦", "Delete"),
        Key::Left | Key::WordLeft => ("←", "Left"),
        Key::Right | Key::WordRight => ("→", "Right"),
        Key::Up => ("↑", "Up"),
        Key::Down => ("↓", "Down"),
        Key::Home => ("↖", "Home"),
        Key::End => ("↘", "End"),
        Key::Enter => ("↩", "Enter"),
        Key::Tab => ("⇥", "Tab"),
        Key::Space => ("Space", "Space"),
        Key::Escape => ("⎋", "Esc"),
        Key::PageUp => ("⇞", "PageUp"),
        Key::PageDown => ("⇟", "PageDown"),
        Key::SelectAll => ("A", "A"),
        Key::Copy => ("C", "C"),
        Key::Cut => ("X", "X"),
        Key::F1 => ("F1", "F1"),
        Key::F2 => ("F2", "F2"),
        Key::F3 => ("F3", "F3"),
        Key::F4 => ("F4", "F4"),
        Key::F5 => ("F5", "F5"),
        Key::F6 => ("F6", "F6"),
        Key::F7 => ("F7", "F7"),
        Key::F8 => ("F8", "F8"),
        Key::F9 => ("F9", "F9"),
        Key::F10 => ("F10", "F10"),
        Key::F11 => ("F11", "F11"),
        Key::F12 => ("F12", "F12"),
    };
    if self::apple() { apple } else { other }
}

impl Shortcut {
    /// Creates a shortcut without modifier keys.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Key, Shortcut};
    /// # cpui::doctest::show(move |ui| {
    /// if ui.shortcut_pressed(Shortcut::new(Key::F5)) {
    ///     // Refresh.
    /// }
    /// # });
    /// ```
    pub fn new(key: impl Into<KeyCode>) -> Shortcut {
        Shortcut {
            mods: Mods::default(),
            key: key.into(),
        }
    }

    /// Creates a shortcut with Command on macOS and iOS, Ctrl elsewhere.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Shortcut;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.shortcut_pressed(Shortcut::command('o')) {
    ///     // Open.
    /// }
    /// # });
    /// ```
    pub fn command(key: impl Into<KeyCode>) -> Shortcut {
        let mut shortcut = Shortcut::new(key);
        shortcut.mods = shortcut.mods.with_command();
        shortcut
    }

    /// Adds Shift.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Shortcut;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.shortcut_pressed(Shortcut::command('z').shift()) {
    ///     // Redo.
    /// }
    /// # });
    /// ```
    #[must_use]
    pub fn shift(mut self) -> Shortcut {
        self.mods.shift = true;
        self
    }

    /// Adds Alt (Option on macOS).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Shortcut;
    ///
    /// let shortcut = Shortcut::command('n').alt();
    /// assert!(shortcut.mods.alt && !shortcut.mods.shift);
    /// ```
    #[must_use]
    pub fn alt(mut self) -> Shortcut {
        self.mods.alt = true;
        self
    }

    /// Adds Control, on every platform.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Shortcut;
    ///
    /// assert_eq!(Shortcut::new('`').ctrl(), Shortcut::parse("ctrl-`").unwrap());
    /// ```
    #[must_use]
    pub fn ctrl(mut self) -> Shortcut {
        self.mods.ctrl = true;
        self
    }

    /// Parses modifier keys and a key joined by `-`, such as `mod-shift-s`, ignoring case.
    ///
    /// `mod` is Command on macOS and iOS and Control elsewhere. `cmd` only exists on macOS and iOS.
    /// The others are `ctrl`, `alt` and `shift`. Keys are characters, `f1` to `f12`, `enter`,
    /// `escape`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`, `home`,
    /// `end`, `pageup` and `pagedown`. Returns `None` for an unknown modifier or key.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Shortcut;
    ///
    /// assert_eq!(Shortcut::parse("Mod-Shift-S"), Some(Shortcut::command('s').shift()));
    /// assert_eq!(Shortcut::parse("hyper-s"), None);
    /// ```
    pub fn parse(text: &str) -> Option<Shortcut> {
        let text = text.trim();
        let (mods, key) = if text == "-" {
            ("", "-")
        } else if let Some(mods) = text.strip_suffix("--") {
            (mods, "-")
        } else {
            text.rsplit_once('-').unwrap_or(("", text))
        };
        let mut shortcut = Shortcut::new(parse_key(key)?);
        for name in mods.split('-').filter(|_| !mods.is_empty()) {
            let mods = &mut shortcut.mods;
            match name.to_ascii_lowercase().as_str() {
                "mod" => *mods = mods.with_command(),
                "cmd" => mods.cmd = true,
                "ctrl" => mods.ctrl = true,
                "alt" => mods.alt = true,
                "shift" => mods.shift = true,
                _ => return None,
            }
        }
        Some(shortcut)
    }

    /// Inverse of [`Shortcut::parse`].
    pub(crate) fn write_spec(self, out: &mut String) {
        let Mods {
            cmd,
            ctrl,
            alt,
            shift,
        } = self.mods;
        let (cmd, ctrl) = if apple() { (false, ctrl) } else { (cmd, false) };
        let command = self.mods.command();
        for (held, name) in [
            (command, "mod"),
            (cmd, "cmd"),
            (ctrl, "ctrl"),
            (alt, "alt"),
            (shift, "shift"),
        ] {
            if held {
                out.push_str(name);
                out.push('-');
            }
        }
        match self.key {
            KeyCode::Char(key) => out.push(key),
            KeyCode::Named(key) => {
                let name = KEY_NAMES.iter().find(|(_, k)| *k == key).map(|(name, _)| *name);
                out.push_str(name.unwrap_or("?"));
            }
        }
    }

    /// Shortcuts with Command exist only on Apple platforms.
    pub(crate) fn available(self) -> bool {
        apple() || !self.mods.cmd
    }

    pub(crate) fn editing(self) -> Option<Key> {
        let Mods { cmd, ctrl, alt, .. } = self.mods;
        let command = self.mods.command();
        let word = if apple() { alt } else { ctrl };
        match self.key {
            KeyCode::Named(Key::Left) if apple() && cmd => Some(Key::Home),
            KeyCode::Named(Key::Right) if apple() && cmd => Some(Key::End),
            KeyCode::Named(Key::Left) if word => Some(Key::WordLeft),
            KeyCode::Named(Key::Right) if word => Some(Key::WordRight),
            KeyCode::Named(Key::Space) if command => None,
            KeyCode::Named(key) => Some(key),
            KeyCode::Char('a') if command => Some(Key::SelectAll),
            KeyCode::Char('c') if command => Some(Key::Copy),
            KeyCode::Char('x') if command => Some(Key::Cut),
            KeyCode::Char(_) => None,
        }
    }

    /// Characters without the command key or Control (Option is fine on macOS), and paste.
    pub(crate) fn types_text(self) -> bool {
        let Mods { cmd, ctrl, alt, .. } = self.mods;
        match self.key {
            KeyCode::Char('v') if self.mods.command() => true,
            KeyCode::Char(_) => !cmd && !ctrl && (apple() || !alt),
            KeyCode::Named(_) => false,
        }
    }
}

fn parse_key(text: &str) -> Option<KeyCode> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(key), None) if !key.is_whitespace() => Some(KeyCode::from(key)),
        _ => KEY_NAMES
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(text))
            .map(|&(_, key)| KeyCode::Named(key)),
    }
}

/// The input of one frame. Cleared at the end of the frame.
///
/// # Examples
///
/// ```
/// use cpui::{Context, Key, Theme};
///
/// let mut ctx = Context::new(Theme::light());
/// ctx.input.pointer = Some((120.0, 40.0));
/// ctx.input.scroll = -24.0;
/// ctx.input.text.push_str("hello");
/// ctx.input.keys.push(Key::Enter);
/// ```
#[derive(Debug, Default)]
#[non_exhaustive]
pub struct Input {
    /// Pointer position in logical pixels, `None` outside the window.
    pub pointer: Option<(f32, f32)>,
    /// Primary button pressed.
    pub pressed: bool,
    /// Primary button released.
    pub released: bool,
    /// Primary button held.
    pub down: bool,
    /// Secondary button pressed.
    pub secondary: bool,
    /// The press was cancelled (a touch became a drag). Its release is not a click.
    pub cancel: bool,
    /// Vertical scroll in logical pixels, positive downwards.
    pub scroll: f32,
    /// Horizontal scroll in logical pixels, positive rightwards.
    pub scroll_x: f32,
    /// The scroll is a finger drag. Content keeps scrolling after release.
    pub touch_scroll: bool,
    /// A finger: a long press sets [`secondary`](Input::secondary), or selects a word.
    pub touch: bool,
    /// Editing keys pressed.
    pub keys: Vec<Key>,
    /// Shift held, which extends the selection.
    pub shift: bool,
    /// Command (macOS) or Control held, which toggles rows in a multiple selection.
    pub command: bool,
    /// Key presses, including those also in `keys` and `text`.
    pub shortcuts: Vec<Shortcut>,
    /// Typed or committed text.
    pub text: String,
    /// Composing text of the input method.
    pub preedit: String,
    /// Input method cursor, a byte range in `preedit`: empty for a caret, otherwise the segment
    /// being converted. `None` is the end.
    pub preedit_cursor: Option<(usize, usize)>,
    /// Files dropped onto the window.
    pub dropped: Vec<std::path::PathBuf>,
    /// Files are being dragged over the window.
    pub file_hover: bool,
    /// The [`FrameOutput::file_dialog`](crate::FrameOutput::file_dialog) id and chosen paths of a
    /// closed file dialog. The paths are empty if it was cancelled.
    pub file_dialog: Option<(crate::Id, Vec<std::path::PathBuf>)>,
    /// Frame time, `None` for now. Fix it in tests for reproducible transitions.
    pub time: Option<crate::platform::Instant>,
}

impl Input {
    /// Clears per-frame events. Keeps the pointer position, held state and preedit.
    pub(crate) fn end_frame(&mut self) {
        (self.pressed, self.released, self.cancel) = (false, false, false);
        self.secondary = false;
        (self.scroll, self.scroll_x, self.touch_scroll) = (0.0, 0.0, false);
        self.keys.clear();
        self.dropped.clear();
        self.file_dialog = None;
        self.shortcuts.clear();
        self.text.clear();
    }
}
