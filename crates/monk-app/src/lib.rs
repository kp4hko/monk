//! Desktop-independent panel model and bounded background orchestration.
#[cfg(target_os = "macos")]
pub mod native_activation;
pub mod panel;
pub mod placement;
pub mod presentation;
pub mod tray_chips;
#[cfg(unix)]
pub mod worker;
