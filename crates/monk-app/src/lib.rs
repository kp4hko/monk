//! Desktop-independent panel model and bounded background orchestration.
pub mod panel;
pub mod placement;
#[cfg(unix)]
pub mod worker;
