//! Background observation worker. Run on a Tokio runtime, never the UI thread.
//! Every reduced state is delivered in order through a bounded channel; callers
//! may coalesce rendering only after consuming these states. No raw wire logging.
use crate::{
    Error,
    reconcile::{Limits, Reconciler},
    stream::{Frame, StreamConnection},
    topology,
    transport::{Options, Password, RequestConnection},
};
use monk_core::{Core, Health, RuntimeId};
use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug)]
pub struct Config {
    /// Resolve discovery once outside the worker. Never reroute an explicit path.
    pub path: PathBuf,
    pub runtime: RuntimeId,
    pub transport: Options,
    pub limits: Limits,
    pub event_buffer: usize,
}
impl Config {
    pub fn new(path: PathBuf, runtime: RuntimeId) -> Self {
        Self {
            path,
            runtime,
            transport: Options {
                max_line_bytes: 16 * 1024,
                ..Options::default()
            },
            limits: Limits::default(),
            event_buffer: 64,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Observation {
    pub core: Core,
    /// Available even before an acknowledgement establishes a runtime boot.
    pub health: Health,
    /// Fixed, redacted failure classification; never a server message or payload.
    pub failure: Option<Error>,
    pub committed_cursor: Option<u64>,
}

/// Bounded caller-owned focus queue. Results mean RPC acceptance only.
pub struct FocusPreparation {
    /// Kernel peer PID of the exact request socket, never a server-provided PID.
    pub peer_pid: i32,
    pub ready: oneshot::Sender<bool>,
}

pub struct FocusRequest {
    pub intent: monk_core::FocusIntent,
    /// Optional main-thread cooperative activation handshake before any focus RPC.
    pub prepare: Option<oneshot::Sender<FocusPreparation>>,
    pub reply: oneshot::Sender<Result<crate::focus::FocusResult, crate::focus::FocusError>>,
}

/// In-memory cursor, core and password only. Transient transport/sync loss retries
/// with capped exponential jitter; access/schema failures return for user action.
/// Dropping this future closes both sockets, including the dedicated reader task.
pub async fn observe(
    config: Config,
    password: Option<&Password>,
    cancel: &CancellationToken,
    output: mpsc::Sender<Observation>,
) -> Result<(), Error> {
    let (_tx, mut rx) = mpsc::channel(1);
    observe_with_focus(config, password, cancel, output, &mut rx).await
}

/// Uses the observer's current registry and authenticated request connection.
pub async fn observe_with_focus(
    config: Config,
    password: Option<&Password>,
    cancel: &CancellationToken,
    output: mpsc::Sender<Observation>,
    focus: &mut mpsc::Receiver<FocusRequest>,
) -> Result<(), Error> {
    if config.event_buffer == 0 || config.event_buffer > 1024 {
        return Err(Error::InvalidConfiguration);
    }
    let mut state = Reconciler::new(config.runtime.clone(), config.limits);
    observe_state(&config, password, cancel, output, &mut state, focus).await
}

async fn observe_state(
    config: &Config,
    password: Option<&Password>,
    cancel: &CancellationToken,
    output: mpsc::Sender<Observation>,
    state: &mut Reconciler,
    focus: &mut mpsc::Receiver<FocusRequest>,
) -> Result<(), Error> {
    let start = Instant::now();
    let mut replay_stalls = ReplayStalls::default();
    let mut denial_retried = false;
    let mut backoff = Backoff::new(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64,
    );
    loop {
        publish(
            state,
            Health::Connecting,
            &output,
            config.transport.deadline,
            cancel,
        )
        .await?;
        // Never carry an activation across a disconnected observation session.
        while let Ok(command) = focus.try_recv() {
            let _ = command.reply.send(Err(Error::Disconnected.into()));
        }
        let connected_at = Instant::now();
        let before = state.committed_cursor();
        let mut established = false;
        let error = session(
            config,
            password,
            cancel,
            &output,
            state,
            start,
            focus,
            &mut established,
        )
        .await
        .unwrap_err();
        let error = replay_stalls.classify(
            before,
            state.committed_cursor(),
            state.replay_incomplete(),
            error,
        );
        state.disconnect(error);
        if error == Error::Cancelled {
            return Err(error);
        }
        publish_failure(state, error, &output, config.transport.deadline, cancel).await?;
        // A denial on an established session may be stale connection state.
        // Try fresh sockets once, but never resubmit rejected credentials or
        // loop on persistent denial. A stable session replenishes this budget.
        if established && connected_at.elapsed() >= Duration::from_secs(30) {
            denial_retried = false;
        }
        if error == Error::Denied {
            if !established || denial_retried {
                return Err(error);
            }
            denial_retried = true;
        }
        if matches!(
            error,
            Error::AuthenticationRequired
                | Error::AuthenticationFailed
                | Error::Incompatible
                | Error::InvalidConfiguration
                | Error::Ambiguous
        ) {
            return Err(error);
        }
        if connected_at.elapsed() >= Duration::from_secs(30) {
            backoff.reset();
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = tokio::time::sleep(backoff.next_delay()) => {},
        }
    }
}

/// The pinned server may close a backpressured replay without a gap/error
/// frame. Three interrupted replays with no committed-prefix progress are local
/// synchronization loss: stop looping on an unservable historical prefix.
#[derive(Default)]
struct ReplayStalls(u8);
impl ReplayStalls {
    fn classify(
        &mut self,
        before: Option<u64>,
        after: Option<u64>,
        incomplete: bool,
        error: Error,
    ) -> Error {
        if error == Error::Disconnected && before.is_some() && before == after && incomplete {
            self.0 += 1;
            if self.0 == 3 {
                self.0 = 0;
                return Error::SynchronizationLost;
            }
        } else {
            self.0 = 0;
        }
        error
    }
}

struct Reader(JoinHandle<Result<(), Error>>);
impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl Reader {
    fn spawn(
        mut stream: StreamConnection,
        size: usize,
        cancel: CancellationToken,
    ) -> (Self, mpsc::Receiver<Frame>) {
        let (tx, rx) = mpsc::channel(size);
        let task = tokio::spawn(async move {
            loop {
                let frame = stream.next(&cancel).await?;
                tx.try_send(frame).map_err(|e| match e {
                    mpsc::error::TrySendError::Full(_) => Error::Oversized,
                    mpsc::error::TrySendError::Closed(_) => Error::Cancelled,
                })?;
            }
        });
        (Self(task), rx)
    }
}

#[allow(clippy::too_many_arguments)]
async fn session(
    config: &Config,
    password: Option<&Password>,
    cancel: &CancellationToken,
    output: &mpsc::Sender<Observation>,
    state: &mut Reconciler,
    start: Instant,
    focus: &mut mpsc::Receiver<FocusRequest>,
    established: &mut bool,
) -> Result<(), Error> {
    // Subscribe before making any inventory query. Reader owns its read future:
    // selecting topology/timers never cancels a partially consumed stream line.
    let (stream, ack) = StreamConnection::connect(
        &config.path,
        config.transport,
        password,
        cancel,
        state.committed_cursor(),
    )
    .await?;
    state.on_ack(&ack)?;
    let (mut reader, mut rx) = Reader::spawn(stream, config.event_buffer, cancel.clone());
    let mut request = RequestConnection::connect(&config.path, config.transport, cancel).await?;
    request.capabilities(password, cancel).await?;
    *established = true;
    publish(
        state,
        Health::Connected,
        output,
        config.transport.deadline,
        cancel,
    )
    .await?;
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut races = 0;
    loop {
        if state.needs_topology() {
            let generation = state.topology_generation();
            let query = topology::enumerate(&mut request, cancel);
            tokio::pin!(query);
            let surfaces = loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(Error::Cancelled),
                    result = &mut reader.0 => return Err(reader_error(result)),
                    frame = rx.recv() => {
                        handle(state, frame.ok_or(Error::Disconnected)?, start.elapsed())?;
                        publish(state, Health::Connected, output, config.transport.deadline, cancel).await?;
                    },
                    _ = tick.tick() => state.expire(start.elapsed())?,
                    result = &mut query => break result?,
                }
            };
            // Include frames already buffered at query completion in race detection.
            while let Ok(frame) = rx.try_recv() {
                handle(state, frame, start.elapsed())?;
                publish(
                    state,
                    Health::Connected,
                    output,
                    config.transport.deadline,
                    cancel,
                )
                .await?;
            }
            if generation != state.topology_generation() {
                races += 1;
                if races >= 8 {
                    return Err(Error::RequestFailed);
                }
                continue;
            }
            state.reconcile_topology(surfaces)?;
            races = 0;
            publish(
                state,
                Health::Connected,
                output,
                config.transport.deadline,
                cancel,
            )
            .await?;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            result = &mut reader.0 => return Err(reader_error(result)),
            frame = rx.recv() => {
                handle(state, frame.ok_or(Error::Disconnected)?, start.elapsed())?;
                publish(state, Health::Connected, output, config.transport.deadline, cancel).await?;
            },
            _ = tick.tick() => state.expire(start.elapsed())?,
            Some(command) = focus.recv() => {
                let result = execute_focus(command.intent, command.prepare, &mut request, state, &mut rx,
                    &mut reader, start, output, config.transport.deadline, cancel, config, password).await;
                let failure = match &result {
                    Err(crate::focus::FocusError::Adapter(error))
                        if !matches!(error, Error::RequestFailed | Error::RateLimited { .. } | Error::InvalidConfiguration) => Some(*error),
                    _ => None,
                };
                let _ = command.reply.send(result);
                if let Some(error) = failure { return Err(error); }
                if !request.is_open() { return Err(Error::Disconnected); }
            },
        }
    }
}

/// Recover at most once, before any mutating RPC or native activation handoff.
async fn focus_inventory(
    request: &mut RequestConnection,
    config: &Config,
    password: Option<&Password>,
    cancel: &CancellationToken,
) -> Result<Vec<topology::TerminalSurface>, Error> {
    // Pin replacement sockets to the original process on macOS, where native
    // handoff needs that identity. Never hand off to a replacement installation.
    #[cfg(target_os = "macos")]
    let expected_pid = request.peer_process_id()?;
    match topology::enumerate(request, cancel).await {
        Ok(inventory) => return Ok(inventory),
        Err(Error::Denied | Error::Disconnected | Error::Timeout) => {}
        Err(error) => return Err(error),
    }
    request.close();
    let options = config.transport;
    #[cfg(target_os = "macos")]
    let options = crate::transport::Options {
        expected_peer_pid: Some(expected_pid),
        ..options
    };
    let mut fresh = RequestConnection::connect(&config.path, options, cancel).await?;
    fresh.capabilities(password, cancel).await?;
    let inventory = topology::enumerate(&mut fresh, cancel).await?;
    *request = fresh;
    Ok(inventory)
}

#[allow(clippy::too_many_arguments)]
async fn execute_focus(
    intent: monk_core::FocusIntent,
    prepare: Option<oneshot::Sender<FocusPreparation>>,
    request: &mut RequestConnection,
    state: &mut Reconciler,
    rx: &mut mpsc::Receiver<Frame>,
    reader: &mut Reader,
    start: Instant,
    output: &mpsc::Sender<Observation>,
    deadline: Duration,
    cancel: &CancellationToken,
    config: &Config,
    password: Option<&Password>,
) -> Result<crate::focus::FocusResult, crate::focus::FocusError> {
    use crate::focus::FocusError;
    while let Ok(frame) = rx.try_recv() {
        handle(state, frame, start.elapsed())?;
        publish(state, Health::Connected, output, deadline, cancel).await?;
    }
    state
        .core()
        .resolve_focus(&intent)
        .map_err(|_| FocusError::Unavailable)?;
    let action = async {
        // Only this read-only phase may replace a stale request socket. Keep
        // the stream/reconciler alive and do not replay a possibly sent focus.
        let inventory = focus_inventory(request, config, password, cancel).await?;
        if let Some(prepare) = prepare {
            let peer_pid = request.peer_process_id()?;
            let (ready, wait) = oneshot::channel();
            prepare
                .send(FocusPreparation { peer_pid, ready })
                .map_err(|_| Error::RequestFailed)?;
            if !wait.await.map_err(|_| Error::RequestFailed)? {
                return Err(Error::RequestFailed.into());
            }
        }
        let selected =
            crate::focus::focus_with_inventory(request, &intent.terminal, Some(inventory), cancel)
                .await?;
        crate::focus::raise_window(request, &selected, cancel).await?;
        Ok(selected)
    };
    tokio::pin!(action);
    let timeout = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(timeout);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled.into()),
            result = &mut reader.0 => return Err(reader_error(result).into()),
            frame = rx.recv() => {
                let frame = frame.ok_or(Error::Disconnected)?;
                // Closure is definitive even though normal topology reduction
                // waits for inventory. Never let a held older query resurrect it.
                let closed = matches!(&frame, Frame::Event(e)
                    if e.name == "surface.closed"
                    && e.surface_id.is_some_and(|id| id.to_string() == intent.terminal.surface.0));
                handle(state, frame, start.elapsed())?;
                publish(state, Health::Connected, output, deadline, cancel).await?;
                if closed { return Err(FocusError::Unavailable); }
                state.core().resolve_focus(&intent).map_err(|_| FocusError::Unavailable)?;
            },
            _ = tick.tick() => state.expire(start.elapsed())?,
            _ = &mut timeout => return Err(Error::Timeout.into()),
            result = &mut action => return result,
        }
    }
}
fn reader_error(result: Result<Result<(), Error>, tokio::task::JoinError>) -> Error {
    match result {
        Ok(Err(e)) => e,
        _ => Error::Disconnected,
    }
}
fn handle(state: &mut Reconciler, frame: Frame, now: Duration) -> Result<(), Error> {
    match frame {
        Frame::Event(event) => state.ingest(event, now),
        // Heartbeats never advance the applied cursor or establish coverage.
        Frame::Heartbeat(_) => state.expire(now),
    }
}
async fn publish(
    state: &Reconciler,
    health: Health,
    output: &mpsc::Sender<Observation>,
    deadline: Duration,
    cancel: &CancellationToken,
) -> Result<(), Error> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(Error::Cancelled),
        sent = tokio::time::timeout(deadline, output.send(Observation { core: state.core().clone(), health, failure: None, committed_cursor: state.committed_cursor() })) => {
            sent.map_err(|_| Error::Oversized)?.map_err(|_| Error::Cancelled)
        }
    }
}

async fn publish_failure(
    state: &Reconciler,
    failure: Error,
    output: &mpsc::Sender<Observation>,
    deadline: Duration,
    cancel: &CancellationToken,
) -> Result<(), Error> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(Error::Cancelled),
        sent = tokio::time::timeout(deadline, output.send(Observation {
            core: state.core().clone(), health: failure.health(), failure: Some(failure),
            committed_cursor: state.committed_cursor(),
        })) => sent.map_err(|_| Error::Oversized)?.map_err(|_| Error::Cancelled),
    }
}

/// Non-cryptographic jitter, injectable seed for reproducible tests.
struct Backoff {
    attempt: u32,
    seed: u64,
}
impl Backoff {
    fn new(seed: u64) -> Self {
        Self { attempt: 0, seed }
    }
    fn reset(&mut self) {
        self.attempt = 0;
    }
    fn next_delay(&mut self) -> Duration {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let cap = (250u64 << self.attempt.min(7)).min(30_000);
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_millis(cap / 2 + self.seed % (cap / 2 + 1))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Explicit opt-in; reads retained events only, never terminal input/settings.
    #[tokio::test]
    #[ignore = "requires Automation-mode cmux and MONK_LIVE_AFTER_SEQ"]
    async fn native_retained_lifecycle_session() {
        let after: u64 = std::env::var("MONK_LIVE_AFTER_SEQ")
            .expect("set historical cursor")
            .parse()
            .unwrap();
        let home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .unwrap()
            .map(|u| u.dir);
        let path = crate::discovery::SocketConfig {
            explicit_path: std::env::var_os("MONK_LIVE_SOCKET").map(Into::into),
            home,
        }
        .resolve()
        .unwrap();
        let mut config = Config::new(path, RuntimeId::from("live-lifecycle-check"));
        if let Ok(value) = std::env::var("MONK_LIVE_EVENT_BUFFER") {
            config.event_buffer = value.parse().unwrap();
            assert!((1..=1024).contains(&config.event_buffer));
        }
        let cancel = CancellationToken::new();
        let (stream, mut ack) =
            StreamConnection::connect(&config.path, config.transport, None, &cancel, None)
                .await
                .unwrap();
        drop(stream);
        assert!(
            after >= ack.resume.oldest_seq.saturating_sub(1),
            "cursor no longer retained"
        );
        assert!(
            after < ack.resume.latest_seq,
            "cursor must precede retained events"
        );
        let expected_latest = ack.resume.latest_seq;
        ack.replay_count = 0;
        ack.resume.latest_seq = after;
        ack.resume.next_seq = after + 1;
        ack.resume.requested_after_seq = after;
        let mut state = Reconciler::new(config.runtime.clone(), config.limits);
        state.on_ack(&ack).unwrap();
        let (tx, mut rx) = mpsc::channel::<Observation>(256);
        let fresh_record = std::env::var("MONK_LIVE_EXPECT_FRESH_RECORD").ok();
        let wait_for_fresh = fresh_record.is_some();
        let stop = cancel.clone();
        let consumer = tokio::spawn(async move {
            let mut stats = [0usize; 5];
            let mut waiting = false;
            while let Some(observation) = rx.recv().await {
                stats[0] += 1;
                match observation.failure {
                    Some(Error::Disconnected) => stats[1] += 1,
                    Some(Error::SynchronizationLost) => stats[2] += 1,
                    Some(Error::Oversized) => stats[3] += 1,
                    None => {}
                    Some(error) => panic!("unexpected worker failure: {error:?}"),
                }
                if let Some(record) = &fresh_record {
                    let terminals: Vec<_> = observation
                        .core
                        .runtimes()
                        .values()
                        .flat_map(|r| r.terminals.values())
                        .collect();
                    if !waiting
                        && stats[2] + stats[3] > 0
                        && !terminals.is_empty()
                        && observation
                            .committed_cursor
                            .is_some_and(|s| s >= expected_latest)
                        && terminals.iter().all(|t| {
                            t.coverage == monk_core::Coverage::Unknown && t.records.is_empty()
                        })
                    {
                        waiting = true;
                        println!("fresh_baseline_wait_ready=true");
                    }
                    if waiting
                        && observation
                            .committed_cursor
                            .is_some_and(|s| s > expected_latest)
                        && terminals.iter().any(|t| {
                            t.coverage == monk_core::Coverage::Current
                                && t.records.contains_key(&monk_core::RecordId(record.clone()))
                        })
                    {
                        stats[4] = 1;
                        stop.cancel();
                    }
                }
            }
            stats
        });
        let result = tokio::time::timeout(
            Duration::from_secs(if wait_for_fresh { 600 } else { 12 }),
            observe_state(
                &config,
                None,
                &cancel,
                tx.clone(),
                &mut state,
                &mut mpsc::channel(1).1,
            ),
        )
        .await;
        drop(tx);
        let stats = consumer.await.unwrap();
        println!(
            "observations={} disconnected={} synchronization_loss={} local_overflow={}",
            stats[0], stats[1], stats[2], stats[3]
        );
        if wait_for_fresh {
            assert!(
                matches!(result, Ok(Err(Error::Cancelled))),
                "fresh baseline did not arrive"
            );
            assert_eq!(
                stats[4], 1,
                "fresh current baseline was not observed before cancellation"
            );
            println!("fresh_baseline_recovered=true");
        } else if let Ok(result) = result {
            panic!("session ended: {:?}", result.err());
        }
        assert!(
            state
                .committed_cursor()
                .is_some_and(|s| s >= expected_latest)
        );
        if !wait_for_fresh {
            assert!(!state.needs_topology());
        }
        if config.event_buffer == 1 || std::env::var_os("MONK_LIVE_REQUIRE_OVERFLOW").is_some() {
            assert!(stats[3] > 0, "local overflow was not exercised");
        }
        if !wait_for_fresh && stats[2] + stats[3] > 0 {
            assert!(
                state
                    .core()
                    .runtimes()
                    .values()
                    .flat_map(|r| r.terminals.values())
                    .all(|t| t.coverage == monk_core::Coverage::Unknown && t.records.is_empty())
            );
        }
    }

    #[tokio::test]
    #[ignore = "requires Automation-mode cmux with a real retained-log gap after zero"]
    async fn native_retention_gap_does_not_establish_baselines() {
        let home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .unwrap()
            .map(|u| u.dir);
        let path = crate::discovery::SocketConfig {
            explicit_path: None,
            home,
        }
        .resolve()
        .unwrap();
        let cancel = CancellationToken::new();
        let (mut stream, ack) =
            StreamConnection::connect(&path, Options::default(), None, &cancel, Some(0))
                .await
                .unwrap();
        assert!(
            ack.resume.gap,
            "no real gap available; do not count as a pass"
        );
        assert!(
            !ack.resume.restore_pending,
            "durable restoration still pending"
        );
        let mut state = Reconciler::new(RuntimeId::from("live-gap-check"), Limits::default());
        // Explicit unknown-state historical seed, not a production bootstrap.
        let mut seed = ack.clone();
        seed.replay_count = 0;
        seed.resume.after_seq = None;
        seed.resume.requested_after_seq = 0;
        seed.resume.latest_seq = 0;
        seed.resume.next_seq = 1;
        seed.resume.gap = false;
        seed.resume.restore_gap = false;
        state.on_ack(&seed).unwrap();
        state.on_ack(&ack).unwrap();
        let start = Instant::now();
        for _ in 0..ack.replay_count {
            let Frame::Event(event) = stream.next(&cancel).await.unwrap() else {
                panic!("expected retained replay");
            };
            state.ingest(event, start.elapsed()).unwrap();
        }
        stream.close();
        let mut request = RequestConnection::connect(&path, Options::default(), &cancel)
            .await
            .unwrap();
        request.capabilities(None, &cancel).await.unwrap();
        state
            .reconcile_topology(topology::enumerate(&mut request, &cancel).await.unwrap())
            .unwrap();
        let runtime = &state.core().runtimes()[&RuntimeId::from("live-gap-check")];
        assert!(!runtime.terminals.is_empty());
        assert!(
            runtime
                .terminals
                .values()
                .all(|t| t.coverage == monk_core::Coverage::Unknown && t.records.is_empty())
        );
        assert_eq!(state.committed_cursor(), Some(ack.resume.latest_seq));
        println!(
            "PASS: real retention gap; {} replay events supplied no baselines",
            ack.replay_count
        );
    }

    #[test]
    fn stalled_replay_fallback_requires_three_no_progress_replay_disconnects() {
        let mut stalls = ReplayStalls::default();
        for _ in 0..2 {
            assert_eq!(
                stalls.classify(Some(1), Some(1), true, Error::Disconnected),
                Error::Disconnected
            );
        }
        assert_eq!(
            stalls.classify(Some(1), Some(2), true, Error::Disconnected),
            Error::Disconnected
        );
        for _ in 0..2 {
            assert_eq!(
                stalls.classify(Some(2), Some(2), true, Error::Disconnected),
                Error::Disconnected
            );
        }
        assert_eq!(
            stalls.classify(Some(2), Some(2), false, Error::Disconnected),
            Error::Disconnected
        );
        for _ in 0..2 {
            assert_eq!(
                stalls.classify(Some(2), Some(2), true, Error::Disconnected),
                Error::Disconnected
            );
        }
        assert_eq!(
            stalls.classify(Some(2), Some(2), true, Error::Disconnected),
            Error::SynchronizationLost
        );
        assert_eq!(
            stalls.classify(Some(2), Some(2), true, Error::Disconnected),
            Error::Disconnected
        );
    }

    #[test]
    fn backoff_is_bounded_jittered_and_resettable() {
        let mut b = Backoff::new(1);
        let mut delays = Vec::new();
        for _ in 0..100 {
            let d = b.next_delay();
            assert!(d >= Duration::from_millis(125));
            assert!(d <= Duration::from_secs(30));
            delays.push(d);
        }
        assert_ne!(delays[90], delays[91]);
        b.reset();
        assert!(b.next_delay() <= Duration::from_millis(250));
    }
}
