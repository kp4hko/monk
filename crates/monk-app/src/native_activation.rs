//! macOS 14+ cooperative handoff. No bundle lookup, app launch, AppleScript or AX.
//! Keep the exact socket-owning NSRunningApplication retained across the RPCs.
use monk_cmux::observer::FocusPreparation;
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

fn application() -> Retained<NSApplication> {
    NSApplication::sharedApplication(
        MainThreadMarker::new().expect("native activation on main thread"),
    )
}

/// The launcher is a *nonactivating* panel. Keyboard focus in that panel does not
/// make Monk the active app. Request activation on the explicit user action,
/// before yielding; an inactive app cannot grant another app activation rights.
pub fn begin_user_action() {
    application().activate();
}

pub struct Handoff {
    target: Retained<NSRunningApplication>,
    ready: Option<oneshot::Sender<bool>>,
    started: Instant,
}
impl Handoff {
    pub fn prepare(preparation: FocusPreparation) -> Result<Self, &'static str> {
        let target = (preparation.peer_pid > 0)
            .then(|| {
                NSRunningApplication::runningApplicationWithProcessIdentifier(preparation.peer_pid)
            })
            .flatten()
            .filter(|target| {
                !target.isTerminated() && target.processIdentifier() != std::process::id() as i32
            })
            .ok_or("Focus failed — socket-owning application is no longer available")?;
        Ok(Self {
            target,
            ready: Some(preparation.ready),
            started: Instant::now(),
        })
    }

    /// Run from the native poll loop. Never block the UI waiting for activation.
    /// Yield BEFORE allowing the worker to issue either focus RPC.
    pub fn poll(&mut self, panel_open: bool) -> Result<(), &'static str> {
        if self.ready.is_none() {
            return Ok(());
        }
        if self.target.isTerminated() || !panel_open {
            self.ready.take(); // Dropping readiness cancels without sending focus.
            return Err("Focus cancelled — session unavailable or panel dismissed");
        }
        let app = application();
        if app.isActive() {
            app.yieldActivationToApplication(&self.target);
            let _ = self.ready.take().unwrap().send(true);
        } else if self.started.elapsed() > Duration::from_secs(2) {
            self.ready.take();
            return Err("Focus failed — macOS did not activate Monk for the handoff");
        }
        Ok(())
    }

    /// Called only after exact-surface and exact-window RPC acceptance. A true
    /// return is system permission, not proof of exact first-responder delivery.
    pub fn finish(self, panel_open: bool) -> Result<(), &'static str> {
        if self.target.isTerminated() {
            return Err("Session no longer available");
        }
        if self.target.isActive() {
            return Ok(());
        }
        // If the user dismissed/switched away while RPCs ran, do not steal input.
        if !panel_open || !application().isActive() {
            return Err("Focus cancelled — foreground application changed; retry");
        }
        application().yieldActivationToApplication(&self.target);
        if self.target.activateFromApplication_options(
            &NSRunningApplication::currentApplication(),
            NSApplicationActivationOptions::empty(),
        ) {
            Ok(())
        } else {
            Err("Focus failed — macOS declined cmux foreground activation")
        }
    }
}
