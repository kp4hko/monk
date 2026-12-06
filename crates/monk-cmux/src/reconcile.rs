//! Deterministic stream-to-core state machine; no I/O or wall clock.
//!
//! The owner must only supply a quiet inventory: sample `topology_generation`
//! before querying and reject the result if that generation changed. Inventory
//! is not a status baseline. A cursor covers only a fully resolved prefix, not
//! merely the last received event. On any error reconnect using that cursor.
//! No Debug implementation is provided: buffered records and labels are private
//! source data and must not accidentally enter diagnostic logs.
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use crate::{
    Error,
    stream::{Ack, EVENT_NAMES, Event, StatusPayload, StatusRecord},
    topology::{Route, TerminalSurface},
};
use monk_core::{
    BootId, Capabilities, Core, Coverage, Health, Incarnation, Origin, Record, RecordId,
    ReportedState, RuntimeId, RuntimeKey, SurfaceId, TerminalKey, Update,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_pending_events: usize,
    pub max_assemblies: usize,
    pub max_surfaces: usize,
    /// Per event payload, and per inventory entry's labels.
    pub max_payload_bytes: usize,
    /// Aggregate charge for unresolved events, including metadata and allocation overhead.
    pub max_buffered_bytes: usize,
    pub pending_timeout: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pending_events: 4096,
            max_assemblies: 256,
            max_surfaces: monk_core::MAX_SURFACES_PER_RUNTIME,
            max_payload_bytes: 256 * 1024,
            max_buffered_bytes: 8 * 1024 * 1024,
            pending_timeout: Duration::from_secs(30),
        }
    }
}
struct Pending {
    done: bool,
    since: Duration,
    bytes: usize,
}
/// Status publishing supplies workspace/surface only at SOURCE_REVISION.
/// Optional metadata constrains inventory when supplied; null is not a route.
#[derive(Clone, Copy, PartialEq, Eq)]
struct StatusRoute {
    workspace: Uuid,
    window: Option<Uuid>,
    pane: Option<Uuid>,
}
impl StatusRoute {
    fn matches(self, route: &Route) -> bool {
        self.workspace == route.workspace_id
            && self.window.is_none_or(|id| id == route.window_id)
            && self.pane.is_none_or(|id| id == route.pane_id)
    }
}
struct Assembly {
    surface: Uuid,
    snapshot: Uuid,
    route: StatusRoute,
    total: u64,
    count: u64,
    event: String,
    addressed_id: Option<String>,
    addressed_record: Option<StatusRecord>,
    chunks: Vec<Vec<StatusRecord>>,
    sequences: Vec<u64>,
    origin: Origin,
}
struct Complete {
    surface: Uuid,
    records: Vec<Record>,
    sequences: Vec<u64>,
    origin: Origin,
}

pub struct Reconciler {
    core: Core,
    runtime: RuntimeId,
    boot: Option<Uuid>,
    limits: Limits,
    connected: bool,
    committed: Option<u64>,
    received: Option<u64>,
    replay_remaining: u64,
    ignore_replay: bool,
    // Semantic loss cannot be repaired by replaying the same unsafe history.
    // Sticky across repeated disconnects until acknowledgement initialization succeeds.
    force_rebaseline: bool,
    replay_latest: u64,
    // Only baselines known before invalidation may be restored by a quiet resume.
    reconnect_baselines: BTreeSet<Uuid>,
    reconnect_through: u64,
    pending: BTreeMap<u64, Pending>,
    buffered_bytes: usize,
    assemblies: BTreeMap<Uuid, Assembly>,
    waiting: Vec<Complete>,
    inventory: BTreeMap<Uuid, TerminalSurface>,
    lifecycle: BTreeSet<u64>,
    dirty: bool,
    generation: u64,
    now: Duration,
}
impl Reconciler {
    pub fn new(runtime: RuntimeId, limits: Limits) -> Self {
        Self {
            core: Core::default(),
            runtime,
            boot: None,
            limits,
            connected: false,
            committed: None,
            received: None,
            replay_remaining: 0,
            ignore_replay: false,
            force_rebaseline: false,
            replay_latest: 0,
            reconnect_baselines: BTreeSet::new(),
            reconnect_through: 0,
            pending: BTreeMap::new(),
            buffered_bytes: 0,
            assemblies: BTreeMap::new(),
            waiting: Vec::new(),
            inventory: BTreeMap::new(),
            lifecycle: BTreeSet::new(),
            dirty: true,
            generation: 0,
            now: Duration::ZERO,
        }
    }
    pub fn core(&self) -> &Core {
        &self.core
    }
    pub fn boot(&self) -> Option<Uuid> {
        self.boot
    }
    pub fn committed_cursor(&self) -> Option<u64> {
        self.committed
    }
    /// Whether a disconnect interrupted advertised replay, not merely live I/O.
    pub fn replay_incomplete(&self) -> bool {
        self.replay_remaining != 0
    }
    pub fn needs_topology(&self) -> bool {
        self.dirty
    }
    pub fn topology_generation(&self) -> u64 {
        self.generation
    }
    fn runtime_key(&self) -> RuntimeKey {
        RuntimeKey {
            runtime: self.runtime.clone(),
            boot: BootId(self.boot.unwrap().to_string()),
        }
    }
    fn key(&self, surface: Uuid) -> TerminalKey {
        TerminalKey {
            runtime: self.runtime_key(),
            surface: SurfaceId(surface.to_string()),
            incarnation: Incarnation::Unverified,
        }
    }
    fn apply(&mut self, update: Update) -> Result<(), Error> {
        self.core
            .apply(update)
            .map(|_| ())
            .map_err(|_| Error::Incompatible)
    }
    fn dirty(&mut self) {
        self.dirty = true;
        self.generation = self.generation.saturating_add(1);
    }
    fn clear_partial(&mut self) {
        self.pending.clear();
        self.buffered_bytes = 0;
        self.assemblies.clear();
        self.waiting.clear();
        self.lifecycle.clear();
    }
    fn remember_baselines(&mut self) {
        if self.boot.is_none() {
            return;
        }
        for &id in self.inventory.keys() {
            if self
                .core
                .terminal(&self.key(id))
                .is_some_and(|t| t.coverage == Coverage::Current)
            {
                self.reconnect_baselines.insert(id);
            }
        }
        // Applied snapshots can be ahead of the committed prefix. A retry must
        // cover that history too, even across repeated failed reconnects.
        if !self.reconnect_baselines.is_empty() {
            self.reconnect_through = self.reconnect_through.max(self.received.unwrap_or(0));
        }
    }
    fn restore_baselines(&mut self) -> Result<(), Error> {
        if !self.connected
            || self.ignore_replay
            || self.replay_remaining != 0
            || self.replay_latest < self.reconnect_through
            || self.dirty
            || !self.pending.is_empty()
            || !self.assemblies.is_empty()
            || !self.waiting.is_empty()
            || !self.lifecycle.is_empty()
        {
            return Ok(());
        }
        // The ack high-water can include events excluded by our filters. Once
        // all advertised replay and its barriers are applied, that filtered
        // tail is resolved too; it need not end with a matching event.
        self.committed = Some(self.committed.unwrap_or(0).max(self.replay_latest));
        for id in std::mem::take(&mut self.reconnect_baselines) {
            if let Some(t) = self.core.terminal(&self.key(id)) {
                let records = t.records.values().map(|r| r.reported.clone()).collect();
                self.apply(Update::ReplaceRecords {
                    key: self.key(id),
                    records,
                    origin: Origin::Replay,
                })?;
            }
        }
        self.reconnect_through = 0;
        Ok(())
    }
    pub fn disconnect(&mut self, error: Error) {
        self.force_rebaseline |= matches!(
            error,
            Error::SynchronizationLost | Error::Oversized | Error::Timeout
        );
        self.remember_baselines();
        self.connected = false;
        self.clear_partial();
        self.received = self.committed;
        self.dirty();
        if self.boot.is_some() {
            let _ = self.apply(Update::Health {
                runtime: self.runtime_key(),
                health: error.health(),
            });
        }
    }
    fn fail<T>(&mut self, error: Error) -> Result<T, Error> {
        self.disconnect(error);
        Err(error)
    }
    pub fn on_ack(&mut self, ack: &Ack) -> Result<(), Error> {
        if ack.boot_id.is_nil()
            || ack.protocol != "cmux-events"
            || ack.version != 1
            || ack.replay_count > 4096
            || ack.resume.latest_seq > i64::MAX as u64
            || ack.resume.latest_seq.checked_add(1) != Some(ack.resume.next_seq)
            || ack.resume.after_seq != self.committed
        {
            return self.fail(Error::Incompatible);
        }
        // Upstream can queue restored history after an ack with replay_count=0.
        // There is no reliable live boundary on that connection. Refuse it before
        // changing boot/cursor/runtime; the worker must reconnect after backoff.
        // disconnect still invalidates health/coverage for any existing runtime.
        if ack.resume.restore_pending {
            return self.fail(Error::Disconnected);
        }
        let changed = self.boot.is_some_and(|b| b != ack.boot_id);
        let unsafe_resume = self.force_rebaseline || changed || ack.resume.uncertain();
        self.remember_baselines();
        if unsafe_resume {
            self.reconnect_baselines.clear();
            self.reconnect_through = 0;
        }
        self.clear_partial();
        if changed {
            self.inventory.clear();
        }
        self.boot = Some(ack.boot_id);
        self.apply(Update::Runtime {
            key: self.runtime_key(),
            capabilities: Capabilities::STOCK_CMUX,
        })?;
        // Ack alone never restores coverage: replay and quiet topology must
        // first establish a coherent prefix, including any pre-disconnect work.
        self.apply(Update::Invalidate {
            runtime: self.runtime_key(),
            surface: None,
        })?;
        if self.committed.is_none() || unsafe_resume {
            self.committed = Some(ack.resume.latest_seq);
        }
        self.received = self.committed;
        self.replay_remaining = ack.replay_count;
        self.ignore_replay = unsafe_resume;
        self.replay_latest = ack.resume.latest_seq;
        self.connected = true;
        self.dirty();
        self.apply(Update::Health {
            runtime: self.runtime_key(),
            health: Health::Connected,
        })?;
        self.force_rebaseline = false;
        Ok(())
    }
    /// Ingestion failures disconnect and invalidate coverage without advancing
    /// the committed prefix. Semantic loss is retryable `SynchronizationLost`;
    /// acknowledgement and topology schema errors remain `Incompatible`.
    pub fn ingest(&mut self, event: Event, now: Duration) -> Result<(), Error> {
        let result = self
            .ingest_inner(event, now)
            .and_then(|()| self.restore_baselines())
            .map_err(|error| match error {
                Error::Incompatible => Error::SynchronizationLost,
                other => other,
            });
        if let Err(error) = result {
            self.disconnect(error);
        }
        result
    }
    fn ingest_inner(&mut self, event: Event, now: Duration) -> Result<(), Error> {
        if !self.connected {
            return Err(Error::Disconnected);
        }
        self.expire(now)?;
        let replay = self.replay_remaining > 0;
        if replay {
            self.replay_remaining -= 1;
        }
        if event.seq == 0
            || event.seq > i64::MAX as u64
            || event.boot_id.is_nil()
            || !EVENT_NAMES.contains(&event.name.as_str())
            || !event.payload.is_object()
            || [
                event.surface_id,
                event.workspace_id,
                event.window_id,
                event.pane_id,
            ]
            .into_iter()
            .flatten()
            .any(|id| id.is_nil())
        {
            return Err(Error::Incompatible);
        }
        // Unsafe replay cannot restore coverage, even when it happens to use
        // the current boot. Its sequence may precede the newly chosen cursor.
        if replay && self.ignore_replay {
            return Ok(());
        }
        if self.received.is_some_and(|s| event.seq <= s)
            || (replay && event.seq > self.replay_latest)
            || (!replay && (event.seq <= self.replay_latest || Some(event.boot_id) != self.boot))
        {
            return Err(Error::Incompatible);
        }
        if self.pending.len() >= self.limits.max_pending_events {
            return Err(Error::Oversized);
        }
        let payload_bytes = event.payload.to_string().len();
        if payload_bytes > self.limits.max_payload_bytes {
            return Err(Error::Oversized);
        }
        // Charge every event until resolved, whether in an assembly, waiting for
        // topology, or lifecycle-only. Include envelope strings and a conservative
        // fixed allowance for UUIDs, tree/vector nodes and decoded record metadata.
        let bytes = payload_bytes
            .checked_add(event.name.len())
            .and_then(|n| n.checked_add(event.category.len()))
            .and_then(|n| n.checked_add(event.source.len()))
            .and_then(|n| n.checked_add(4096))
            .ok_or(Error::Oversized)?;
        let buffered = self
            .buffered_bytes
            .checked_add(bytes)
            .ok_or(Error::Oversized)?;
        if buffered > self.limits.max_buffered_bytes {
            return Err(Error::Oversized);
        }
        self.buffered_bytes = buffered;
        self.received = Some(event.seq);
        self.pending.insert(
            event.seq,
            Pending {
                done: false,
                since: now,
                bytes,
            },
        );
        if Some(event.boot_id) != self.boot {
            // Legacy restored history is ordering information, not this boot's baseline.
            self.resolve(&[event.seq]);
            return Ok(());
        }
        if event.payload_truncated {
            return Err(Error::Incompatible);
        }
        if event.name != "program_status.changed" {
            self.lifecycle.insert(event.seq);
            self.dirty();
            return Ok(());
        }
        if event.category != "terminal" || event.source != "terminal.program_status" {
            return Err(Error::Incompatible);
        }
        let route = StatusRoute {
            workspace: event.workspace_id.ok_or(Error::Incompatible)?,
            window: event.window_id,
            pane: event.pane_id,
        };
        let surface = event.surface_id.ok_or(Error::Incompatible)?;
        let payload = event.status()?.ok_or(Error::Incompatible)?;
        validate(&payload)?;
        if self
            .inventory
            .get(&surface)
            .is_none_or(|s| !route.matches(&s.route))
        {
            self.dirty();
        }
        // `removed` describes a move, not a confirmed terminal closure. Its
        // status snapshot must not erase the preserved baseline.
        if payload.event == "removed" {
            self.lifecycle.insert(event.seq);
            self.dirty();
            return Ok(());
        }
        if !self.assemblies.contains_key(&surface) {
            if payload.snapshot_index != 0 {
                return Err(Error::Incompatible);
            }
            if self.assemblies.len() >= self.limits.max_assemblies {
                return Err(Error::Oversized);
            }
            self.assemblies.insert(
                surface,
                Assembly {
                    surface,
                    snapshot: payload.snapshot_id,
                    route,
                    total: payload.records_total,
                    count: payload.snapshot_count,
                    event: payload.event.clone(),
                    addressed_id: payload.id.clone(),
                    addressed_record: payload.record.clone(),
                    chunks: Vec::new(),
                    sequences: Vec::new(),
                    origin: if replay
                        || self
                            .core
                            .terminal(&self.key(surface))
                            .is_some_and(|t| t.coverage == Coverage::Stale)
                    {
                        Origin::Replay
                    } else {
                        Origin::Live
                    },
                },
            );
        }
        let a = self.assemblies.get_mut(&surface).unwrap();
        if a.snapshot != payload.snapshot_id
            || a.route != route
            || a.total != payload.records_total
            || a.count != payload.snapshot_count
            || a.event != payload.event
            || a.addressed_id != payload.id
            || !same_record(a.addressed_record.as_ref(), payload.record.as_ref())
            || a.chunks.len() as u64 != payload.snapshot_index
        {
            return Err(Error::Incompatible);
        }
        let mut ids: BTreeSet<&str> = a.chunks.iter().flatten().map(|r| r.id.as_str()).collect();
        if payload.records.iter().any(|r| !ids.insert(&r.id)) {
            return Err(Error::Incompatible);
        }
        a.chunks.push(payload.records);
        a.sequences.push(event.seq);
        if a.chunks.len() as u64 == a.count {
            let a = self.assemblies.remove(&surface).unwrap();
            let complete = Complete {
                surface: a.surface,
                records: a.chunks.into_iter().flatten().map(normalize).collect(),
                sequences: a.sequences,
                origin: a.origin,
            };
            if self.inventory.contains_key(&surface) && !self.dirty {
                self.apply_complete(complete)?;
            } else {
                self.waiting.push(complete);
            }
        }
        Ok(())
    }
    fn apply_complete(&mut self, complete: Complete) -> Result<(), Error> {
        self.apply(Update::ReplaceRecords {
            key: self.key(complete.surface),
            records: complete.records,
            origin: complete.origin,
        })?;
        self.resolve(&complete.sequences);
        Ok(())
    }
    fn resolve(&mut self, sequences: &[u64]) {
        for seq in sequences {
            if let Some(p) = self.pending.get_mut(seq) {
                p.done = true;
                self.buffered_bytes -= p.bytes;
                p.bytes = 0;
            }
        }
        while let Some((&seq, p)) = self.pending.first_key_value() {
            if !p.done {
                break;
            }
            self.committed = Some(seq);
            self.pending.remove(&seq);
        }
    }
    /// Caller certifies that topology_generation did not change during enumeration.
    pub fn reconcile_topology(&mut self, surfaces: Vec<TerminalSurface>) -> Result<(), Error> {
        let result = self.topology_inner(surfaces);
        if let Err(error) = result {
            self.disconnect(error);
        }
        result
    }
    fn topology_inner(&mut self, surfaces: Vec<TerminalSurface>) -> Result<(), Error> {
        if !self.connected {
            return Err(Error::Disconnected);
        }
        if surfaces.len()
            > self
                .limits
                .max_surfaces
                .min(monk_core::MAX_SURFACES_PER_RUNTIME)
        {
            return Err(Error::Oversized);
        }
        let mut next = BTreeMap::new();
        for s in surfaces {
            if [
                s.id,
                s.route.window_id,
                s.route.workspace_id,
                s.route.pane_id,
            ]
            .iter()
            .any(Uuid::is_nil)
                || next.contains_key(&s.id)
            {
                return Err(Error::Incompatible);
            }
            if [&s.labels.window, &s.labels.workspace, &s.labels.terminal]
                .iter()
                .map(|s| s.as_ref().map_or(0, |s| s.len()))
                .sum::<usize>()
                > self.limits.max_payload_bytes
            {
                return Err(Error::Oversized);
            }
            next.insert(s.id, s);
        }
        // Remove first: a full inventory replacement must not temporarily exceed core limits.
        let removed: Vec<_> = self
            .inventory
            .keys()
            .filter(|id| !next.contains_key(id))
            .copied()
            .collect();
        for id in removed {
            self.reconnect_baselines.remove(&id);
            self.apply(Update::TopologyRemove { key: self.key(id) })?;
        }
        for s in next.values() {
            self.apply(s.to_update(self.runtime_key()))?;
        }
        self.inventory = next;
        self.dirty = false;
        let lifecycle: Vec<_> = std::mem::take(&mut self.lifecycle).into_iter().collect();
        self.resolve(&lifecycle);
        for complete in std::mem::take(&mut self.waiting) {
            if self.inventory.contains_key(&complete.surface) {
                self.apply_complete(complete)?;
            } else {
                self.resolve(&complete.sequences);
            }
        }
        // Absence in a quiet inventory also resolves partial status for a
        // terminal that closed during bootstrap; it cannot recreate identity.
        let absent: Vec<_> = self
            .assemblies
            .keys()
            .filter(|id| !self.inventory.contains_key(id))
            .copied()
            .collect();
        for id in absent {
            let a = self.assemblies.remove(&id).unwrap();
            self.resolve(&a.sequences);
        }
        self.restore_baselines()
    }
    /// Unresolved work expiring returns retryable `Timeout` and disconnects;
    /// a backwards clock returns `InvalidConfiguration`. Neither commits work.
    pub fn expire(&mut self, now: Duration) -> Result<(), Error> {
        if now < self.now {
            return self.fail(Error::InvalidConfiguration);
        }
        self.now = now;
        if self
            .pending
            .values()
            .any(|p| !p.done && now.saturating_sub(p.since) >= self.limits.pending_timeout)
        {
            return self.fail(Error::Timeout);
        }
        Ok(())
    }
}
fn validate(p: &StatusPayload) -> Result<(), Error> {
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
        return Err(Error::Incompatible);
    }
    let mut ids = BTreeSet::new();
    for r in p.records.iter().chain(p.record.iter()) {
        if !["idle", "working", "blocked", "done", "error"].contains(&r.state.as_str())
            || r.progress
                .is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v))
        {
            return Err(Error::Incompatible);
        }
    }
    if p.records.iter().any(|r| !ids.insert(&r.id)) {
        return Err(Error::Incompatible);
    }
    Ok(())
}
fn same_record(a: Option<&StatusRecord>, b: Option<&StatusRecord>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.id == b.id
                && a.state == b.state
                && a.kind == b.kind
                && a.progress == b.progress
                && a.updated_seq == b.updated_seq
        }
        _ => false,
    }
}
fn normalize(r: StatusRecord) -> Record {
    Record {
        id: RecordId(r.id),
        state: match r.state.as_str() {
            "idle" => ReportedState::Idle,
            "working" => ReportedState::Working,
            "blocked" => ReportedState::Blocked,
            "done" => ReportedState::Done,
            _ => ReportedState::Error,
        },
        kind: Some(r.kind),
        progress: r.progress.map(|v| v / 100.0),
        updated_seq: r.updated_seq,
    }
}
