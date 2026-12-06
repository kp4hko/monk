//! Desktop-independent normalized adapter boundary, state reducer, and projection.
//!
//! Adapters validate wire schemas, assemble complete snapshots, and deliver ordered
//! updates. Inventory is never a status baseline. IDs below are opaque normalized
//! handles, not display labels; UUID parsing belongs at the adapter boundary.
#![forbid(unsafe_code)]

mod model;
mod reducer;
mod view;

pub use model::*;
pub use reducer::*;
pub use view::*;

/// Stock cmux inventory is not a complete status baseline.
///
/// ```
/// assert!(monk_core::PREVIEW_NOTICE.contains("unknown"));
/// ```
pub const PREVIEW_NOTICE: &str = "Live preview — existing status may be unknown";
