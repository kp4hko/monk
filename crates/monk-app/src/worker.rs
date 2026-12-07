//! Bounded ordered observations, reduced by monk-cmux before UI rendering.
//! No native objects cross the worker boundary. Credentials never leave memory.
use crate::panel::{Panel, health_copy};
use monk_cmux::{
    discovery::SocketConfig,
    observer::{self, Observation},
    transport::Password,
};
use monk_core::{Core, Health, RuntimeId};
use serde::Deserialize;
use std::{io::Read, path::PathBuf, thread::JoinHandle};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub socket: Option<PathBuf>,
    pub shortcut: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            socket: None,
            shortcut: "ctrl+alt+cmd+k".into(),
        }
    }
}
impl Config {
    /// A Finder launch reads the same explicit config as a terminal launch. No
    /// environment socket/password fallback and no cmux preferences are read.
    pub fn from_env() -> Result<Self, String> {
        let path = account_home().map(|h| h.join(".config/monk/config.json"));
        let config: Self = match path
            .map(|path| {
                let file = std::fs::File::open(path)?;
                let mut bytes = Vec::new();
                file.take(16 * 1024 + 1).read_to_end(&mut bytes)?;
                Ok::<_, std::io::Error>(bytes)
            })
            .transpose()
        {
            Ok(Some(bytes)) => {
                if bytes.len() > 16 * 1024 {
                    return Err("Monk config exceeds 16 KiB".into());
                }
                serde_json::from_slice(&bytes).map_err(|_| "Invalid ~/.config/monk/config.json (only socket and shortcut are supported)".to_owned())?
            }
            Ok(None) => Self::default(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err("Cannot read ~/.config/monk/config.json".into()),
        };
        if config.shortcut.is_empty() || config.shortcut.len() > 128 {
            return Err("Shortcut must contain 1–128 bytes".into());
        }
        if config.socket.as_ref().is_some_and(|p| !p.is_absolute()) {
            return Err("Configured cmux socket must be an absolute path".into());
        }
        Ok(config)
    }
}
fn account_home() -> Option<PathBuf> {
    nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .ok()
        .flatten()
        .map(|u| u.dir)
}
enum Command {
    Retry,
    Password(Password),
}
pub struct Worker {
    output: mpsc::Receiver<Observation>,
    commands: mpsc::Sender<Command>,
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
}
impl Worker {
    pub fn start(config: Config) -> Self {
        let (output, receiver) = mpsc::channel(32);
        let (commands, input) = mpsc::channel(4);
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("Monk worker runtime");
            runtime.block_on(run(config, output, input, stop));
        });
        Self {
            output: receiver,
            commands,
            cancel,
            thread: Some(thread),
        }
    }
    pub fn retry(&mut self) {
        let _ = self.commands.try_send(Command::Retry);
    }
    /// Returns false if a bounded command queue is full; callers must report it.
    pub fn password(&mut self, value: String) -> bool {
        self.commands
            .try_send(Command::Password(Password::new(value)))
            .is_ok()
    }
    pub fn drain(&mut self, panel: &mut Panel) {
        for _ in 0..64 {
            let Ok(observation) = self.output.try_recv() else {
                break;
            };
            if observation.core.runtimes().is_empty() && observation.failure.is_some() {
                // A worker/discovery failure without a boot must not erase the
                // last reduced observation or turn stale data into emptiness.
                panel.mark_health(observation.health);
            } else {
                panel.apply(&observation.core, observation.health);
            }
            panel.message = observation.failure.map(|e| match e {
                monk_cmux::Error::Ambiguous => {
                    "Multiple cmux sockets found — set socket in ~/.config/monk/config.json".into()
                }
                monk_cmux::Error::InvalidConfiguration => {
                    "Invalid socket configuration — review ~/.config/monk/config.json".into()
                }
                _ => health_copy(e.health()).into(),
            });
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.output.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
async fn run(
    config: Config,
    output: mpsc::Sender<Observation>,
    mut commands: mpsc::Receiver<Command>,
    cancel: CancellationToken,
) {
    let mut password = None;
    loop {
        // Explicit Retry intentionally starts a fresh observation, without a
        // retained cursor/baseline. Automatic reconnect stays inside observe().
        if !send(&output, &cancel, Health::Connecting, None).await {
            return;
        }
        let discovery = SocketConfig {
            explicit_path: config.socket.clone(),
            home: account_home(),
        }
        .resolve();
        let result = match discovery {
            Ok(path) => {
                let outcome = {
                    let worker = observer::observe(
                        observer::Config::new(path, RuntimeId::from("cmux")),
                        password.as_ref(),
                        &cancel,
                        output.clone(),
                    );
                    tokio::pin!(worker);
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return,
                        command = commands.recv() => Err(command),
                        result = &mut worker => Ok(result),
                    }
                };
                match outcome {
                    Ok(result) => result,
                    Err(Some(Command::Password(p))) => {
                        password = Some(p);
                        continue;
                    }
                    Err(Some(Command::Retry)) => continue,
                    Err(None) => return,
                }
            }
            Err(e) => Err(e),
        };
        if let Err(error) = result {
            if error == monk_cmux::Error::Cancelled {
                return;
            }
            if !send(&output, &cancel, error.health(), Some(error)).await {
                return;
            }
        }
        tokio::select! {
            _ = cancel.cancelled() => return,
            command = commands.recv() => match command {
                Some(Command::Password(p)) => password = Some(p),
                Some(Command::Retry) => {}, None => return,
            }
        }
    }
}
async fn send(
    output: &mpsc::Sender<Observation>,
    cancel: &CancellationToken,
    health: Health,
    failure: Option<monk_cmux::Error>,
) -> bool {
    tokio::select! {
        _ = cancel.cancelled() => false,
        result = output.send(Observation { core: Core::default(), health, failure, committed_cursor: None }) => result.is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_explicit_socket_reports_absent_and_shutdown_is_cancellable() {
        let mut worker = Worker::start(Config {
            socket: Some(PathBuf::from(format!(
                "/tmp/monk-no-socket-{}",
                std::process::id()
            ))),
            ..Config::default()
        });
        let mut panel = Panel::default();
        for _ in 0..100 {
            worker.drain(&mut panel);
            if panel.health == Health::Absent {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(panel.health, Health::Absent);
        worker.retry();
        drop(worker);
    }
    #[test]
    fn ordered_drain_does_not_coalesce_away_closure_or_erase_stale_records() {
        use monk_core::*;
        let runtime = RuntimeKey {
            runtime: "cmux".into(),
            boot: "boot".into(),
        };
        let key = TerminalKey {
            runtime: runtime.clone(),
            surface: "s".into(),
            incarnation: Incarnation::Unverified,
        };
        let upsert = Update::TopologyUpsert {
            key: key.clone(),
            route: Route {
                window: "w".into(),
                workspace: "ws".into(),
                pane: "p".into(),
            },
            labels: Labels::default(),
        };
        let mut core = Core::default();
        core.apply(Update::Runtime {
            key: runtime.clone(),
            capabilities: Capabilities::STOCK_CMUX,
        })
        .unwrap();
        core.apply(Update::Health {
            runtime,
            health: Health::Connected,
        })
        .unwrap();
        core.apply(upsert.clone()).unwrap();
        let mut panel = Panel::default();
        panel.apply(&core, Health::Connected);
        panel.open();
        let (tx, rx) = mpsc::channel(32);
        let (commands, _) = mpsc::channel(4);
        let mut worker = Worker {
            output: rx,
            commands,
            cancel: CancellationToken::new(),
            thread: None,
        };
        core.apply(Update::TopologyRemove { key: key.clone() })
            .unwrap();
        tx.try_send(Observation {
            core: core.clone(),
            health: Health::Connected,
            failure: None,
            committed_cursor: None,
        })
        .unwrap();
        core.apply(upsert).unwrap();
        core.apply(Update::ReplaceRecords {
            key,
            records: vec![],
            origin: Origin::Baseline,
        })
        .unwrap();
        tx.try_send(Observation {
            core,
            health: Health::Connected,
            failure: None,
            committed_cursor: None,
        })
        .unwrap();
        worker.drain(&mut panel);
        assert!(
            panel.rows()[0].1.is_none(),
            "closure must survive render coalescing"
        );
        tx.try_send(Observation {
            core: Core::default(),
            health: Health::Disconnected,
            failure: Some(monk_cmux::Error::Oversized),
            committed_cursor: None,
        })
        .unwrap();
        worker.drain(&mut panel);
        assert_eq!(panel.view.sessions.len(), 1);
        assert_eq!(panel.view.stale, 1);
        assert_eq!(panel.view.confirmed_empty, 0);
    }

    #[test]
    fn config_rejects_credentials_and_unknown_fields() {
        assert!(serde_json::from_str::<Config>(r#"{"password":"do not store"}"#).is_err());
        let c: Config =
            serde_json::from_str(r#"{"shortcut":"cmd+shift+m","socket":"/tmp/test.sock"}"#)
                .unwrap();
        assert_eq!(c.shortcut, "cmd+shift+m");
    }
}
