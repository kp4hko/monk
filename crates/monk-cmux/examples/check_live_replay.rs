//! Opt-in read-only replay validation after the synthetic fixture has completed.
//! Argument: first event sequence of its final eight-chunk (256-record) snapshot.
//! No OSC emission, terminal input, settings changes, or private wire logging.
#[cfg(unix)]
#[tokio::main]
async fn main() -> Result<(), monk_cmux::Error> {
    use monk_cmux::{
        Error,
        discovery::SocketConfig,
        reconcile::{Limits, Reconciler},
        stream::{Ack, Frame, StreamConnection},
        topology,
        transport::{Options, RequestConnection},
    };
    use monk_core::{Coverage, RuntimeId, SurfaceId};
    use std::{
        path::Path,
        time::{Duration, Instant},
    };
    use tokio_util::sync::CancellationToken;

    async fn inventory(
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<Vec<topology::TerminalSurface>, Error> {
        // Do not assume a request socket survives quiet periods between checks.
        let mut request = RequestConnection::connect(path, Options::default(), cancel).await?;
        request.capabilities(None, cancel).await?;
        topology::enumerate(&mut request, cancel).await
    }
    let mut args = std::env::args().skip(1);
    let first: u64 = args
        .next()
        .ok_or(Error::InvalidConfiguration)?
        .parse()
        .map_err(|_| Error::InvalidConfiguration)?;
    if first == 0 || args.next().is_some() {
        return Err(Error::InvalidConfiguration);
    }
    let prefix = first - 1;
    let home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .map_err(|_| Error::InvalidConfiguration)?
        .map(|u| u.dir);
    let path = SocketConfig {
        explicit_path: None,
        home,
    }
    .resolve()?;
    let cancel = CancellationToken::new();
    let options = Options::default();
    let start = Instant::now();
    for cut in 0..=8 {
        let (mut stream, ack) =
            StreamConnection::connect(&path, options, None, &cancel, Some(prefix)).await?;
        if ack.resume.uncertain() || ack.replay_count < 8 {
            return Err(Error::SynchronizationLost);
        }
        let mut state =
            Reconciler::new(RuntimeId::from("live-replay-validation"), Limits::default());
        // Harness-only seed: UNKNOWN state at a historical prefix, not a
        // production startup baseline or persisted cursor without matching state.
        let mut seed: Ack = ack.clone();
        seed.replay_count = 0;
        seed.resume.after_seq = None;
        seed.resume.requested_after_seq = prefix;
        seed.resume.latest_seq = prefix;
        seed.resume.next_seq = first;
        state.on_ack(&seed)?;
        state.on_ack(&ack)?;
        let mut target = None;
        let mut snapshot = None;
        for index in 0..cut {
            let Frame::Event(event) = stream.next(&cancel).await? else {
                return Err(Error::Incompatible);
            };
            let p = event.status()?.ok_or(Error::Incompatible)?;
            if p.records_total != 256 || p.snapshot_count != 8 || p.snapshot_index != index {
                return Err(Error::InvalidConfiguration);
            }
            if snapshot.is_some_and(|id| id != p.snapshot_id) {
                return Err(Error::SynchronizationLost);
            }
            snapshot = Some(p.snapshot_id);
            target = event.surface_id;
            state.ingest(event, start.elapsed())?;
        }
        if cut < 8 && state.committed_cursor() != Some(prefix) {
            return Err(Error::SynchronizationLost);
        }
        stream.close();
        // Upstream may notice a closed idle subscriber only on its next
        // 15-second heartbeat. Avoid piling up abandoned server-side clients.
        tokio::time::sleep(Duration::from_secs(16)).await;
        if cut == 8 {
            state.reconcile_topology(inventory(&path, &cancel).await?)?;
        }
        state.disconnect(Error::Disconnected);
        let (mut resumed, ack2) =
            StreamConnection::connect(&path, options, None, &cancel, state.committed_cursor())
                .await?;
        if ack2.boot_id != ack.boot_id || ack2.resume.uncertain() {
            return Err(Error::SynchronizationLost);
        }
        state.on_ack(&ack2)?;
        // Drain bounded replay before querying topology: do not leave a server
        // blocked writing unread replay while waiting on a different RPC socket.
        for _ in 0..ack2.replay_count {
            let Frame::Event(event) = resumed.next(&cancel).await? else {
                return Err(Error::Incompatible);
            };
            if event.name == "program_status.changed" && target.is_none() {
                target = event.surface_id;
            }
            state.ingest(event, start.elapsed())?;
        }
        state.reconcile_topology(inventory(&path, &cancel).await?)?;
        let target = target.ok_or(Error::InvalidConfiguration)?;
        let key = SurfaceId(target.to_string());
        let terminal =
            &state.core().runtimes()[&RuntimeId::from("live-replay-validation")].terminals[&key];
        if terminal.coverage != Coverage::Current
            || !terminal.records.is_empty()
            || state
                .committed_cursor()
                .is_none_or(|s| s < ack2.resume.latest_seq)
        {
            return Err(Error::SynchronizationLost);
        }
        resumed.close();
        tokio::time::sleep(Duration::from_secs(16)).await;
        state.disconnect(Error::Disconnected);
        let (mut quiet, ack3) =
            StreamConnection::connect(&path, options, None, &cancel, state.committed_cursor())
                .await?;
        if ack3.boot_id != ack.boot_id || ack3.resume.uncertain() {
            return Err(Error::SynchronizationLost);
        }
        state.on_ack(&ack3)?;
        for _ in 0..ack3.replay_count {
            let Frame::Event(event) = quiet.next(&cancel).await? else {
                return Err(Error::Incompatible);
            };
            state.ingest(event, start.elapsed())?;
        }
        state.reconcile_topology(inventory(&path, &cancel).await?)?;
        let terminal =
            &state.core().runtimes()[&RuntimeId::from("live-replay-validation")].terminals[&key];
        if terminal.coverage != Coverage::Current || !terminal.records.is_empty() {
            return Err(Error::SynchronizationLost);
        }
        quiet.close();
        tokio::time::sleep(Duration::from_secs(16)).await;
        println!(
            "PASS: real same-boot interruption after {cut}/8 chunks; atomic prefix and confirmed-empty recovery"
        );
    }
    Ok(())
}
#[cfg(not(unix))]
fn main() {
    eprintln!("cmux requires a Unix socket host.");
}
