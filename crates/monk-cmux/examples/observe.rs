//! Read-only Automation-mode live preview. Prints aggregate coverage/topology only.
#[cfg(unix)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    use monk_cmux::{
        Error,
        discovery::SocketConfig,
        observer::{self, Config},
    };
    use monk_core::{Coverage, RecordId, Route, RuntimeId, TerminalKey};
    use std::collections::BTreeMap;
    use tokio_util::sync::CancellationToken;

    async fn run() -> Result<(), Error> {
        let mut args = std::env::args_os().skip(1);
        let mut socket = SocketConfig::default();
        match args.next() {
            Some(flag) if flag == "--socket" => {
                socket.explicit_path = Some(args.next().ok_or(Error::InvalidConfiguration)?.into());
            }
            Some(_) => return Err(Error::InvalidConfiguration),
            None => {
                socket.home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
                    .map_err(|_| Error::InvalidConfiguration)?
                    .map(|user| user.dir);
            }
        }
        if args.next().is_some() {
            return Err(Error::InvalidConfiguration);
        }
        let path = tokio::task::spawn_blocking(move || socket.resolve())
            .await
            .map_err(|_| Error::Disconnected)??;
        let config = Config::new(path, RuntimeId::from("cmux-preview"));
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let worker = tokio::spawn(async move {
            observer::observe(config, None, &CancellationToken::new(), tx).await
        });
        println!("{}", monk_core::PREVIEW_NOTICE);
        println!("Read-only observation; Ctrl-C to stop. No focus or acknowledgement actions.");
        let mut previous: BTreeMap<TerminalKey, Route> = BTreeMap::new();
        // Opt-in native validation: only fixed outcomes, never record IDs/routes.
        let move_record = std::env::var("MONK_LIVE_MOVE_RECORD").ok().map(RecordId);
        let mut tracked: Option<(TerminalKey, Route)> = None;
        let mut pending_window_confirmation = false;
        while let Some(observation) = rx.recv().await {
            if let Some(failure) = observation.failure {
                println!("failure={failure:?}");
            }
            if let Some(record) = &move_record {
                let terminals: Vec<_> = observation
                    .core
                    .runtimes()
                    .values()
                    .flat_map(|r| r.terminals.values())
                    .collect();
                if let Some((key, route)) = tracked.as_mut() {
                    let target = terminals.iter().find(|t| t.key == *key);
                    if target.is_none()
                        || terminals
                            .iter()
                            .filter(|t| t.key.surface == key.surface)
                            .count()
                            != 1
                    {
                        worker.abort();
                        return Err(Error::SynchronizationLost);
                    }
                    let target = target.unwrap();
                    if route.window != target.route.window {
                        *route = target.route.clone();
                        pending_window_confirmation = true;
                        println!("target_window_changed_same_identity=true");
                    }
                    if pending_window_confirmation
                        && target.coverage == Coverage::Current
                        && target.records.contains_key(record)
                    {
                        pending_window_confirmation = false;
                        println!("target_current_baseline_after_window_change=true");
                    }
                } else if let Some(target) = terminals
                    .iter()
                    .find(|t| t.coverage == Coverage::Current && t.records.contains_key(record))
                {
                    tracked = Some((target.key.clone(), target.route.clone()));
                    println!("target_baseline_tracked=true");
                }
            }
            let mut next = BTreeMap::new();
            let mut counts = [0usize; 3];
            for terminal in observation
                .core
                .runtimes()
                .values()
                .flat_map(|r| r.terminals.values())
            {
                next.insert(terminal.key.clone(), terminal.route.clone());
                counts[match terminal.coverage {
                    Coverage::Unknown => 0,
                    Coverage::Current => 1,
                    Coverage::Stale => 2,
                }] += 1;
            }
            let added = next
                .keys()
                .filter(|key| !previous.contains_key(*key))
                .count();
            let closed = previous
                .keys()
                .filter(|key| !next.contains_key(*key))
                .count();
            let moved = next
                .iter()
                .filter(|(key, route)| previous.get(*key).is_some_and(|old| old != *route))
                .count();
            if added + closed + moved != 0 {
                println!(
                    "topology added={added} moved={moved} removed={closed} total={}",
                    next.len()
                );
            }
            previous = next;
            println!(
                "health={:?} unknown={} current={} stale={} applied_cursor={:?}",
                observation.health, counts[0], counts[1], counts[2], observation.committed_cursor
            );
        }
        worker.await.map_err(|_| Error::Disconnected)?
    }
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(unix))]
fn main() {
    eprintln!("cmux requires a Unix socket host.");
}
