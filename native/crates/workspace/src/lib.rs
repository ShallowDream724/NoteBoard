//! File services shared by the native and web desktop implementations.
mod directory;
mod file;
#[cfg(windows)]
pub mod file_clipboard;
pub mod fsops;
pub mod native_bundle;
pub mod navigation;
pub mod pandoc;
pub mod read;
pub mod text_codec;
#[cfg(windows)]
pub mod win_clipboard;

pub use directory::{DirectoryEntry, list_directory, list_directory_with_hidden, natural_compare};
pub use file::{
    TextFile, file_key, open_text, open_text_bounded, open_text_rope, open_text_with_encoding,
    state_directory, write_state,
};
pub use text_codec::{Encoding, Eol};
#[cfg(windows)]
pub use file::writer_lock::WriterGuard;
pub mod image_assets;
pub mod font_pack;
