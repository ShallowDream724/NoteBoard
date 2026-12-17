//! Shared settings schema, validation and durable storage for both desktop hosts.
pub mod model;
pub mod shortcuts;

mod image_editor;
mod pdf_preferences;

pub use model::*;
pub use pdf_preferences::pdf_paper_dimensions_mm;
