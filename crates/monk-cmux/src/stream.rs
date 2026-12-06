//! Dedicated, independently authenticated events.stream socket.
//! No cursor is committed here: callers must apply complete snapshots first.
use std::{collections::BTreeSet, path::Path, time::Duration};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    net::UnixStream,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    Error,
    transport::{Options, Password, RequestConnection, bounded, io_error, read_stream_line},
};

/// Names only: upstream ANDs nonempty name and category filters. A terminal
/// category filter would silently exclude topology changes.
pub const EVENT_NAMES: &[&str] = &[
    "program_status.changed",
    "window.created",
    "window.closed",
    "window.focused",
    "window.keyed",
    "window.unkeyed",
    "workspace.created",
    "workspace.closed",
    "workspace.selected",
    "workspace.moved",
    "workspace.reordered",
    "surface.created",
    "surface.closed",
    "surface.selected",
    "surface.focused",
    "surface.moved",
    "surface.reordered",
    "pane.created",
    "pane.closed",
    "pane.focused",
    "pane.swapped",
    "pane.broken",
    "pane.joined",
];

#[derive(Clone, Debug, Deserialize)]
pub struct Ack {
    pub protocol: String,
    pub version: u64,
    pub boot_id: Uuid,
    pub subscription_id: Uuid,
    pub heartbeat_interval_seconds: f64,
    pub replay_count: u64,
    pub resume: Resume,
    pub filters: Filters,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Filters {
    pub names: Vec<String>,
    pub categories: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Resume {
    #[serde(deserialize_with = "nullable")]
    pub after_seq: Option<u64>,
    pub requested_after_seq: u64,
    pub oldest_seq: u64,
    pub latest_seq: u64,
    pub next_seq: u64,
    pub gap: bool,
    #[serde(default)]
    pub restore_pending: bool,
    pub restore_gap: bool,
}
impl Resume {
    /// A numeric gap is not the only reason a baseline can be unsafe.
    pub fn uncertain(&self) -> bool {
        self.gap || self.restore_pending || self.restore_gap
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Heartbeat {
    pub boot_id: Uuid,
    pub subscription_id: Uuid,
    pub latest_seq: u64,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Event {
    pub boot_id: Uuid,
    pub seq: u64,
    pub name: String,
    pub category: String,
    pub source: String,
    #[serde(deserialize_with = "nullable")]
    pub workspace_id: Option<Uuid>,
    #[serde(deserialize_with = "nullable")]
    pub surface_id: Option<Uuid>,
    #[serde(deserialize_with = "nullable")]
    pub pane_id: Option<Uuid>,
    #[serde(deserialize_with = "nullable")]
    pub window_id: Option<Uuid>,
    #[serde(default)]
    pub payload_truncated: bool,
    pub payload: Value,
}
impl Event {
    /// Truncated status returns retryable `SynchronizationLost`, never an empty
    /// snapshot. Malformed required-field JSON remains `Incompatible`.
    /// The caller must invalidate coverage before attempting assembly.
    pub fn status(&self) -> Result<Option<StatusPayload>, Error> {
        if self.name != "program_status.changed" {
            return Ok(None);
        }
        if self.payload_truncated {
            return Err(Error::SynchronizationLost);
        }
        decode(self.payload.clone()).map(Some)
    }
}
#[derive(Clone, Debug, Deserialize)]
pub struct StatusPayload {
    pub event: String,
    #[serde(deserialize_with = "nullable")]
    pub id: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub record: Option<StatusRecord>,
    pub records: Vec<StatusRecord>,
    pub records_total: u64,
    pub snapshot_id: Uuid,
    pub snapshot_index: u64,
    pub snapshot_count: u64,
}
#[derive(Clone, Debug, Deserialize)]
pub struct StatusRecord {
    pub id: String,
    pub state: String,
    pub kind: String,
    #[serde(deserialize_with = "nullable")]
    pub progress: Option<f64>,
    pub updated_seq: u64,
}
#[derive(Clone, Debug)]
pub enum Frame {
    Event(Event),
    Heartbeat(Heartbeat),
}

pub struct StreamConnection {
    io: Option<BufReader<UnixStream>>,
    options: Options,
    read_timeout: Duration,
    boot_id: Uuid,
    subscription_id: Uuid,
    replay_remaining: u64,
    replay_latest: u64,
    replay_after: Option<u64>,
    restore_pending: bool,
    last_seq: Option<u64>,
}
impl StreamConnection {
    pub async fn connect(
        path: &Path,
        options: Options,
        password: Option<&Password>,
        cancel: &CancellationToken,
        after_seq: Option<u64>,
    ) -> Result<(Self, Ack), Error> {
        // Upstream parses signed Int64; never silently turn an invalid cursor
        // into a live-only subscription.
        if after_seq.is_some_and(|s| s > i64::MAX as u64) {
            return Err(Error::InvalidConfiguration);
        }
        let mut request = RequestConnection::connect(path, options, cancel).await?;
        request.capabilities(password, cancel).await?;
        let mut io = request.into_stream()?;
        let mut params = json!({"names": EVENT_NAMES, "include_heartbeats": true});
        if let Some(seq) = after_seq {
            params["after_seq"] = json!(seq);
        }
        let mut bytes = serde_json::to_vec(
            &json!({"id":"monk-stream", "method":"events.stream", "params":params}),
        )
        .map_err(|_| Error::Incompatible)?;
        if bytes.len() > options.max_line_bytes {
            return Err(Error::Oversized);
        }
        bytes.push(b'\n');
        let ack: Ack = bounded(options.deadline, cancel, async {
            io.get_mut().write_all(&bytes).await.map_err(io_error)?;
            let value = wire(&read_stream_line(&mut io, options.max_line_bytes).await?)?;
            if value["type"] != "ack" {
                return Err(Error::Incompatible);
            }
            decode(value)
        })
        .await?;
        validate_ack(&ack, after_seq)?;
        let read_timeout = Duration::from_secs_f64(ack.heartbeat_interval_seconds)
            .checked_add(options.deadline)
            .ok_or(Error::Incompatible)?;
        let connection = Self {
            io: Some(io),
            options,
            read_timeout,
            boot_id: ack.boot_id,
            subscription_id: ack.subscription_id,
            replay_remaining: ack.replay_count,
            replay_latest: ack.resume.latest_seq,
            replay_after: after_seq,
            restore_pending: ack.resume.restore_pending,
            // A gap can reset the sequence below the requested cursor.
            last_seq: None,
        };
        Ok((connection, ack))
    }

    pub fn is_open(&self) -> bool {
        self.io.is_some()
    }
    pub fn close(&mut self) {
        self.io = None;
    }

    /// Ownership leaves self before awaiting: dropping this future closes the
    /// socket, just like RequestConnection::request. Never retry next on errors.
    /// Invalid status chunk semantics return `SynchronizationLost`; malformed
    /// wire JSON or missing required fields return `Incompatible`. A partial
    /// frame at EOF returns `Disconnected` so replay can recover it.
    pub async fn next(&mut self, cancel: &CancellationToken) -> Result<Frame, Error> {
        let mut io = self.io.take().ok_or(Error::Disconnected)?;
        let value = bounded(self.read_timeout, cancel, async {
            wire(&read_stream_line(&mut io, self.options.max_line_bytes).await?)
        })
        .await?;
        let frame = match value["type"].as_str() {
            Some("event") => {
                let event: Event = decode(value)?;
                if event.seq == 0
                    || event.seq > i64::MAX as u64
                    || self.last_seq.is_some_and(|s| event.seq <= s)
                    || event.boot_id.is_nil()
                    || [
                        event.workspace_id,
                        event.surface_id,
                        event.pane_id,
                        event.window_id,
                    ]
                    .into_iter()
                    .flatten()
                    .any(|id| id.is_nil())
                    || !EVENT_NAMES.contains(&event.name.as_str())
                    || !event.payload.is_object()
                {
                    return Err(Error::Incompatible);
                }
                if self.replay_remaining > 0 {
                    if event.seq > self.replay_latest
                        || self.replay_after.is_none_or(|after| event.seq <= after)
                    {
                        return Err(Error::Incompatible);
                    }
                    self.replay_remaining -= 1;
                } else if !self.restore_pending
                    && (event.seq <= self.replay_latest || event.boot_id != self.boot_id)
                {
                    return Err(Error::Incompatible);
                }
                // Restored history may belong to older boots. Do not equate
                // replay boot with current runtime boot or infer coverage here.
                if event.name == "program_status.changed" {
                    if event.workspace_id.is_none()
                        || event.surface_id.is_none()
                        || event.category != "terminal"
                        || event.source != "terminal.program_status"
                    {
                        return Err(Error::Incompatible);
                    }
                    if !event.payload_truncated {
                        validate_status(&event.status()?.ok_or(Error::Incompatible)?)?;
                    }
                }
                self.last_seq = Some(event.seq);
                Frame::Event(event)
            }
            Some("heartbeat") => {
                let heartbeat: Heartbeat = decode(value)?;
                if self.replay_remaining != 0
                    || heartbeat.boot_id != self.boot_id
                    || heartbeat.subscription_id != self.subscription_id
                    || self.last_seq.is_some_and(|s| heartbeat.latest_seq < s)
                {
                    return Err(Error::Incompatible);
                }
                Frame::Heartbeat(heartbeat)
            }
            _ => return Err(Error::Incompatible),
        };
        self.io = Some(io);
        Ok(frame)
    }
}

fn nullable<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}
fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    serde_json::from_value(value).map_err(|_| Error::Incompatible)
}
fn wire(line: &[u8]) -> Result<Value, Error> {
    if line.starts_with(b"ERROR:") {
        return Err(Error::Denied);
    }
    let value: Value = serde_json::from_slice(line).map_err(|_| Error::Incompatible)?;
    if value["type"] == "error" {
        return Err(match value["error"]["code"].as_str() {
            Some("auth_required" | "auth_unconfigured") => Error::AuthenticationRequired,
            Some("auth_failed") => Error::AuthenticationFailed,
            Some("access_denied" | "permission_denied") => Error::Denied,
            Some("slow_consumer") => Error::SynchronizationLost,
            _ => Error::Incompatible,
        });
    }
    if value["protocol"] != "cmux-events" || value["version"] != 1 {
        return Err(Error::Incompatible);
    }
    Ok(value)
}
fn validate_ack(ack: &Ack, after: Option<u64>) -> Result<(), Error> {
    let r = &ack.resume;
    let expected: BTreeSet<_> = EVENT_NAMES.iter().copied().collect();
    let names: BTreeSet<_> = ack.filters.names.iter().map(String::as_str).collect();
    if ack.protocol != "cmux-events"
        || ack.version != 1
        || ack.boot_id.is_nil()
        || ack.subscription_id.is_nil()
        || r.next_seq > i64::MAX as u64
        || !ack.heartbeat_interval_seconds.is_finite()
        || ack.heartbeat_interval_seconds <= 0.0
        || ack.heartbeat_interval_seconds > 300.0
        || ack.replay_count > 4096
        || names != expected
        || names.len() != ack.filters.names.len()
        || !ack.filters.categories.is_empty()
        || r.after_seq != after
        || r.requested_after_seq != after.unwrap_or(r.latest_seq)
        || r.latest_seq.checked_add(1) != Some(r.next_seq)
        || r.oldest_seq == 0
        || r.oldest_seq > r.next_seq
        || (r.restore_pending && (!r.gap || ack.replay_count != 0))
        || (after.is_none() && ack.replay_count != 0)
        || (after.is_some()
            && (r.restore_gap
                || r.requested_after_seq > r.latest_seq
                || (r.oldest_seq <= r.latest_seq && r.requested_after_seq < r.oldest_seq - 1))
            && !r.gap)
        || ack.replay_count > r.latest_seq.saturating_sub(after.unwrap_or(r.latest_seq))
    {
        return Err(Error::Incompatible);
    }
    Ok(())
}
fn validate_status(p: &StatusPayload) -> Result<(), Error> {
    if ![
        "report",
        "clear",
        "prompt_start",
        "transient_drop",
        "dismissed",
        "removed",
        "adopted",
    ]
    .contains(&p.event.as_str())
        || p.snapshot_id.is_nil()
        || p.records_total > 256
        || p.snapshot_count != p.records_total.div_ceil(32).max(1)
        || p.snapshot_index >= p.snapshot_count
        || p.records.len() as u64
            != p.records_total
                .saturating_sub(p.snapshot_index * 32)
                .min(32)
    {
        return Err(Error::SynchronizationLost);
    }
    let mut ids = BTreeSet::new();
    for record in p.records.iter().chain(p.record.iter()) {
        if !["idle", "working", "blocked", "done", "error"].contains(&record.state.as_str())
            || record
                .progress
                .is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v))
        {
            return Err(Error::SynchronizationLost);
        }
    }
    for record in &p.records {
        if !ids.insert(&record.id) {
            return Err(Error::SynchronizationLost);
        }
    }
    Ok(())
}
