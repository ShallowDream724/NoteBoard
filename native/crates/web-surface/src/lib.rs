//! On-demand Windows browser surfaces for the native desktop.

#![cfg(windows)]

mod document;
mod host;
mod specialty;
mod surface;

pub use host::OverlayHost;
pub use specialty::{
    ExportResult, ImageStandby, PrintKind, PrintSnapshot, SpecialtySurface, UpdateCloseAction, UpdateCloseReply,
    companion_executable,
};
pub use surface::{PreviewAction, PreviewBounds, ScriptNotice, WebSurface};
