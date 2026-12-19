//! Data shared by clipboard reads and drops from other programs.

use std::path::PathBuf;

use crate::ClipboardImage;

/// A file provided in memory. The suggested name comes from the source program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualFile {
    /// Suggested file name, potentially including directory components.
    pub name: String,
    /// Original file contents, or a compound document for a structured storage object.
    pub bytes: Vec<u8>,
}

/// A selection of HTML and, when provided, its original location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlFragment {
    /// The selected markup, without clipboard headers or the surrounding document.
    pub fragment: String,
    /// Base URL supplied by the source program.
    pub source_url: Option<String>,
}

/// Representations offered together by a drop or clipboard. Several may describe the same item.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TransferData {
    /// Paths of files on disk.
    pub files: Vec<PathBuf>,
    /// Files supplied by value.
    pub virtual_files: Vec<VirtualFile>,
    /// Image as PNG, including when a virtual file also carries the original image.
    pub image: Option<ClipboardImage>,
    /// HTML selection.
    pub html: Option<HtmlFragment>,
    /// Explicit URL, as supplied by the source.
    pub url: Option<String>,
    /// Plain text with normalized line endings, excluding file names accompanying files.
    pub text: Option<String>,
}

/// Available formats. The actual data is read on release and can fail to load.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DropKinds {
    /// File paths or virtual files.
    pub files: bool,
    /// PNG or bitmap data.
    pub images: bool,
    /// HTML selection.
    pub html: bool,
    /// Explicit URL.
    pub url: bool,
    /// Plain text.
    pub text: bool,
}

/// A drag over a window or its final position on release.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct DropInfo {
    /// What the source offers.
    pub kinds: DropKinds,
    /// Logical coordinates relative to the window.
    pub at: (f32, f32),
    /// Control held.
    pub ctrl: bool,
    /// Shift held.
    pub shift: bool,
    /// Alt held.
    pub alt: bool,
    /// The right button was used during this drag, even if released by now.
    pub right_button: bool,
}

/// The operation reported to a Windows drag source by [`Ui::set_drop_effect`](crate::Ui::set_drop_effect).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum DropEffect {
    /// Accept a copy.
    #[default]
    Copy,
    /// Accept a move. The source may delete the original upon release.
    Move,
    /// Accept a link.
    Link,
    /// Refuse the drop.
    None,
}

/// One instance per drag so that a frame cannot change the operation of a later drag.
#[cfg(windows)]
#[derive(Debug, Default)]
pub(crate) struct DragFeedback {
    pub(crate) paths: std::sync::Arc<Vec<PathBuf>>,
    pub(crate) names: Vec<String>,
    pub(crate) effect: std::sync::Mutex<DropEffect>,
}
