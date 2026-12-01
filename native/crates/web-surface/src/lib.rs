//! On-demand Windows browser surfaces for the native desktop.

#![cfg(windows)]

mod document;
mod specialty;
mod surface;

pub use specialty::{PrintKind, PrintSnapshot, SpecialtySurface};
pub use surface::{PreviewAction, PreviewBounds, WebSurface};
