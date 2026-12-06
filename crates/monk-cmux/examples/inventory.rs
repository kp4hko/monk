//! Read-only Automation-mode smoke client. No credentials or raw replies logged.
#[cfg(unix)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    use monk_cmux::{
        Error,
        discovery::SocketConfig,
        topology,
        transport::{Options, RequestConnection},
    };
    use tokio_util::sync::CancellationToken;

    async fn run() -> Result<(), Error> {
        let mut args = std::env::args_os().skip(1);
        let mut config = SocketConfig::default();
        match args.next() {
            Some(flag) if flag == "--socket" => {
                config.explicit_path = Some(args.next().ok_or(Error::InvalidConfiguration)?.into());
            }
            Some(_) => return Err(Error::InvalidConfiguration),
            None => {
                // Account database, not the shell's HOME or CMUX_SOCKET_PATH.
                config.home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
                    .map_err(|_| Error::InvalidConfiguration)?
                    .map(|user| user.dir);
            }
        }
        if args.next().is_some() {
            return Err(Error::InvalidConfiguration);
        }
        // Discovery performs bounded synchronous filesystem work on the worker.
        let path = tokio::task::spawn_blocking(move || config.resolve())
            .await
            .map_err(|_| Error::Disconnected)??;
        let cancel = CancellationToken::new();
        let mut connection = RequestConnection::connect(&path, Options::default(), &cancel).await?;
        connection.capabilities(None, &cancel).await?;
        let terminals = topology::enumerate(&mut connection, &cancel).await?;
        println!("{}", monk_core::PREVIEW_NOTICE);
        println!(
            "{} terminal surfaces (sequential inventory, not a status baseline)",
            terminals.len()
        );
        // Deliberate route-only projection: no titles, paths, commands or raw JSON.
        for terminal in terminals {
            println!(
                "window={} workspace={} pane={} surface={}",
                terminal.route.window_id,
                terminal.route.workspace_id,
                terminal.route.pane_id,
                terminal.id
            );
        }
        connection.close();
        Ok(())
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
