//! Desktop-independent Monk core. State, identity, and reducers arrive in step 2.
#![forbid(unsafe_code)]

/// Stock cmux inventory is not a complete status baseline.
///
/// ```
/// assert!(monk_core::PREVIEW_NOTICE.contains("unknown"));
/// ```
pub const PREVIEW_NOTICE: &str = "Live preview — existing status may be unknown";
