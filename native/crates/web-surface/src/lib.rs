//! On-demand Windows browser surfaces for the native desktop.

#![cfg(windows)]

mod document;
mod specialty;
mod surface;

pub use specialty::{ExportResult, PrintKind, PrintSnapshot, SpecialtySurface, companion_executable};
pub use surface::{PreviewAction, PreviewBounds, ScriptNotice, WebSurface};
