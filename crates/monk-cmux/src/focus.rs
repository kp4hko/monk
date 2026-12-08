//! Exact UUID routing only; see `docs/cmux-focus.md` for caller obligations.
use monk_core::{Incarnation, TerminalKey};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{Error, topology, transport::RequestConnection};

/// RPC acceptance, not proof of native foreground activation/input delivery.
/// Identity remains unverified across a silent same-UUID terminal respawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusResult {
    pub key: TerminalKey,
    pub window_id: Option<Uuid>,
    pub workspace_id: Uuid,
    pub surface_id: Uuid,
}

/// Redacted classifications. Only authoritative inventory absence/nonterminal
/// identity means unavailable; rejection alone cannot establish closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusError {
    Unavailable,
    Adapter(Error),
}

impl From<Error> for FocusError {
    fn from(error: Error) -> Self {
        Self::Adapter(error)
    }
}
impl std::fmt::Display for FocusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => f.write_str("Session no longer available"),
            Self::Adapter(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for FocusError {}

/// Use the observer's already authenticated request connection, never its stream
/// socket. Caller must first resolve `key` against the current core registry and
/// ensure this connection belongs to its runtime/boot. This API cannot prove boot
/// or process incarnation from inventory; it supports only Unverified keys.
///
/// Enumerates ALL windows before each attempt. Only a structured RequestFailed
/// from surface.focus permits one fresh inventory and one same-surface retry.
/// No reconnect, authentication, selected-target, pane or other-surface fallback.
pub async fn focus(
    conn: &mut RequestConnection,
    key: &TerminalKey,
    cancel: &CancellationToken,
) -> Result<FocusResult, FocusError> {
    focus_with_inventory(conn, key, None, cancel).await
}

/// The observer may supply an inventory obtained during read-only connection
/// recovery. Once surface.focus is sent, transport failures are never retried.
pub(crate) async fn focus_with_inventory(
    conn: &mut RequestConnection,
    key: &TerminalKey,
    mut initial_inventory: Option<Vec<topology::TerminalSurface>>,
    cancel: &CancellationToken,
) -> Result<FocusResult, FocusError> {
    let surface_id = Uuid::parse_str(&key.surface.0)
        .ok()
        .filter(|id| !id.is_nil())
        .ok_or(Error::InvalidConfiguration)?;
    if key.incarnation != Incarnation::Unverified {
        return Err(Error::InvalidConfiguration.into());
    }
    for attempt in 0..2 {
        let inventory = match initial_inventory.take() {
            Some(inventory) => inventory,
            None => topology::enumerate(conn, cancel).await?,
        };
        let target = inventory
            .iter()
            .find(|s| s.id == surface_id)
            .ok_or(FocusError::Unavailable)?;
        let reply = conn
            .request::<Value>(
                "surface.focus",
                json!({"window_id": target.route.window_id,
                "workspace_id": target.route.workspace_id, "surface_id": surface_id}),
                cancel,
            )
            .await;
        let value = match reply {
            Err(Error::RequestFailed) if attempt == 0 => continue,
            result => result?,
        };
        let wire: FocusReply = serde_json::from_value(value).map_err(|_| Error::Incompatible)?;
        if wire.workspace_id != target.route.workspace_id
            || wire.surface_id != surface_id
            || wire
                .window_id
                .is_some_and(|id| id != target.route.window_id)
        {
            return Err(Error::Incompatible.into());
        }
        return Ok(FocusResult {
            key: key.clone(),
            window_id: wire.window_id,
            workspace_id: wire.workspace_id,
            surface_id: wire.surface_id,
        });
    }
    unreachable!("second attempt returns its result")
}

/// Explicit foreground retry for a successfully selected surface's owning window.
/// No selected-window fallback and no retry on timeout/rejection: surface focus
/// may already have executed. RPC acceptance still does not verify macOS activation.
pub async fn raise_window(
    conn: &mut RequestConnection,
    selected: &FocusResult,
    cancel: &CancellationToken,
) -> Result<(), FocusError> {
    let window = selected.window_id.ok_or(Error::Incompatible)?;
    #[derive(Deserialize)]
    struct WindowReply {
        window_id: Uuid,
    }
    let value: Value = conn
        .request("window.focus", json!({"window_id": window}), cancel)
        .await?;
    let reply: WindowReply = serde_json::from_value(value).map_err(|_| Error::Incompatible)?;
    if reply.window_id != window {
        return Err(Error::Incompatible.into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct FocusReply {
    // Pinned source always emits window_id, but permits null. Missing is not null.
    #[serde(deserialize_with = "nullable_uuid")]
    window_id: Option<Uuid>,
    workspace_id: Uuid,
    surface_id: Uuid,
}
fn nullable_uuid<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Uuid>, D::Error> {
    Option::<Uuid>::deserialize(d)
}
