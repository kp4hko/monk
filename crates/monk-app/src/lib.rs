//! Desktop-independent panel model and bounded background orchestration.
pub mod panel;
pub mod placement;
pub mod presentation;
pub mod tray_chips;
#[cfg(unix)]
pub mod worker;
