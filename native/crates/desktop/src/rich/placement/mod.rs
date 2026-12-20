//! Media placement: drops from other apps or the sidebar, hover paste, and
//! dragging images inside the note all take the same path.
//!
//! 1. Media register their drop areas while drawing (`zones`).
//! 2. The pointer resolves to a zone, held steady across band edges.
//! 3. `plan` decides what releasing there does — a pure decision table.
//! 4. `Document::place_rich_media` performs it as one undoable edit.
//! 5. `options` can change how that edit was performed until the next edit.

mod drag;
mod hover;
mod options;
mod paste;
mod plan;
mod view;
mod viewport;
mod zones;

pub(crate) use viewport::PlacementAnchor;
pub(super) use viewport::{media_count, pasted_image};
pub(super) use options::Options;
pub(crate) use plan::{Origin, Plan, Via};
use plan::plan;
pub(super) use view::State;
pub(super) use zones::boundary;
use zones::{Hit, Zone};
pub(crate) use zones::{Part, Zones};
