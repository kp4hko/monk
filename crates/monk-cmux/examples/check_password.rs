//! Interactive native validation only. Never reads saved credentials or changes settings.
//! All socket operations use Rust; Python's existing fail-closed getpass supplies
//! terminal input through an anonymous pipe, never argv/environment/files/logs.
#[cfg(target_os = "macos")]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    match native::run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("password_validation_failed={error:?}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Native password validation requires macOS.");
    std::process::exit(1);
}

#[cfg(target_os = "macos")]
mod native {
    use monk_cmux::{
        Error,
        discovery::SocketConfig,
        observer::{self, Config},
        stream::{Frame, StreamConnection},
        topology,
        transport::{Options, Password, RequestConnection},
    };
    use monk_core::{Health, RuntimeId};
    use std::{
        io::IsTerminal,
        process::{Command, Stdio},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };
    use tokio_util::sync::CancellationToken;
    use zeroize::Zeroizing;

    fn require(value: bool) -> Result<(), Error> {
        if value {
            Ok(())
        } else {
            Err(Error::Incompatible)
        }
    }

    fn password() -> Result<(Password, Password), Error> {
        require(std::io::stdin().is_terminal())?;
        let helper = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/probe-cmux-password.py");
        // The helper verifies a controlling TTY and prohibits getpass's echoing
        // fallback. Its stdout is captured ONLY in this process's memory.
        let output = Command::new("/usr/bin/python3")
            .arg("-I")
            .arg("-c").arg("import runpy,sys\ntry:\n m=runpy.run_path(sys.argv[1]); p=m['secure_password'](); sys.stdout.write(p)\nexcept BaseException:\n sys.exit(1)")
            .arg(helper).stdin(Stdio::null()).stderr(Stdio::inherit()).output()
            .map_err(|_| Error::Denied)?;
        let mut bytes = Zeroizing::new(output.stdout);
        require(output.status.success() && !bytes.is_empty() && bytes.len() <= 4096)?;
        let secret = String::from_utf8(std::mem::take(&mut *bytes)).map_err(|_| Error::Denied)?;
        let mut wrong = format!(
            "monk-deliberately-invalid-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| Error::Denied)?
                .as_nanos()
        );
        if secret == wrong {
            wrong.push('!');
        }
        Ok((Password::new(secret), Password::new(wrong)))
    }

    async fn revoked(
        stream: &mut StreamConnection,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                match stream.next(cancel).await {
                    Err(Error::Disconnected | Error::Denied | Error::AuthenticationRequired) => {
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                    Ok(_) => {} // silently discard any queued private event payload
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    pub async fn run() -> Result<(), Error> {
        require(std::env::args_os().len() == 1)?;
        let home = nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .map_err(|_| Error::Denied)?
            .ok_or(Error::Denied)?
            .dir;
        let path = SocketConfig {
            explicit_path: None,
            home: Some(home),
        }
        .resolve()?;
        let cancel = CancellationToken::new();
        let mut options = Options::default();
        let mut request = RequestConnection::connect(&path, options, &cancel).await?;
        let pid = request.peer_process_id()?;
        let executable = Command::new("/bin/ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
            .map_err(|_| Error::Denied)?;
        require(
            executable.status.success()
                && executable.stdout.strip_suffix(b"\n")
                    == Some(b"/Applications/cmux.app/Contents/MacOS/cmux"),
        )?;
        options.expected_peer_pid = Some(pid);
        // All subsequent sockets are pinned to this kernel-reported generation
        // before any credential can be sent, including observer reconnects.
        println!("request_peer_verified=true");
        require(matches!(
            request.capabilities(None, &cancel).await,
            Err(Error::AuthenticationRequired)
        ))?;
        require(matches!(
            StreamConnection::connect(&path, options, None, &cancel, None).await,
            Err(Error::AuthenticationRequired)
        ))?;
        println!("both_connections_require_authentication=true");
        let (secret, wrong) = password()?;
        require(matches!(
            request.authenticate(&wrong, &cancel).await,
            Err(Error::AuthenticationFailed)
        ))?;
        require(matches!(
            request.capabilities(None, &cancel).await,
            Err(Error::AuthenticationRequired)
        ))?;
        println!("bad_password_rejected=true");
        let capabilities = request.capabilities(Some(&secret), &cancel).await?;
        require(capabilities.access_mode.as_deref() == Some("password"))?;
        println!("request_authenticated_in_password_mode=true");
        let (mut stream, _) =
            StreamConnection::connect(&path, options, Some(&secret), &cancel, None).await?;
        println!("stream_independently_authenticated=true");
        topology::enumerate(&mut request, &cancel).await?;
        tokio::time::timeout(Duration::from_secs(25), async {
            loop {
                if matches!(stream.next(&cancel).await?, Frame::Heartbeat(_)) {
                    return Ok::<(), Error>(());
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout)??;
        println!("authenticated_stream_heartbeat=true");

        let mut config = Config::new(path.clone(), RuntimeId::from("password-validation"));
        config.transport.expected_peer_pid = Some(pid);
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let stop = CancellationToken::new();
        let worker_stop = stop.clone();
        let worker = tokio::spawn(async move {
            observer::observe(config, Some(&secret), &worker_stop, tx).await
        });
        // Always abort on early failure; dropping JoinHandle alone would detach
        // an authenticated worker with in-memory credentials.
        struct Abort(tokio::task::AbortHandle);
        impl Drop for Abort {
            fn drop(&mut self) {
                self.0.abort();
            }
        }
        let _abort = Abort(worker.abort_handle());
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let update = rx.recv().await.ok_or(Error::Disconnected)?;
                if let Some(error) = update.failure {
                    return Err(error);
                }
                if update.health == Health::Connected
                    && update
                        .core
                        .runtimes()
                        .values()
                        .any(|r| !r.terminals.is_empty())
                {
                    return Ok::<(), Error>(());
                }
            }
        })
        .await
        .map_err(|_| Error::Timeout)??;
        println!("observer_authenticated_and_reconciled=true");
        eprintln!("Now manually change cmux Password mode to Automation. Then press Enter here.");
        let mut confirmation = String::new();
        require(
            std::io::stdin()
                .read_line(&mut confirmation)
                .map_err(|_| Error::Denied)?
                != 0,
        )?;
        // No credential is sent by these two old connections after revocation.
        require(matches!(
            request.capabilities(None, &cancel).await,
            Err(Error::Disconnected | Error::Denied | Error::AuthenticationRequired)
        ))?;
        println!("old_request_revoked=true");
        revoked(&mut stream, &cancel).await?;
        println!("old_stream_revoked=true");
        let mut fresh = RequestConnection::connect(&path, options, &cancel).await?;
        require(
            fresh
                .capabilities(None, &cancel)
                .await?
                .access_mode
                .as_deref()
                == Some("automation"),
        )?;
        println!("new_automation_connection_succeeded=true");
        stop.cancel();
        let result = tokio::time::timeout(Duration::from_secs(8), worker)
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Disconnected)?;
        require(matches!(
            result,
            Err(Error::Cancelled
                | Error::Denied
                | Error::AuthenticationRequired
                | Error::AuthenticationFailed)
        ))?;
        println!("observer_stopped=true");
        println!("password_validation_passed=true");
        Ok(())
    }
}
