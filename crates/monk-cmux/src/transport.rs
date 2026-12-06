//! One outstanding request per connection. Dropping/cancelling an in-flight
//! request closes the socket, so a late reply can never satisfy a later request.
use std::{io, path::Path, time::Duration};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{Error, discovery::SocketConfig};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub deadline: Duration,
    /// Maximum encoded bytes excluding the newline, for requests and replies.
    pub max_line_bytes: usize,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            deadline: Duration::from_secs(5),
            max_line_bytes: 1024 * 1024,
        }
    }
}

/// Supplied through secure UI input, held only in memory. Never load from cmux
/// preferences, environment, CLI args or disk. Clone/serialization is not exposed.
pub struct Password(Zeroizing<String>);
impl Password {
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }
}
impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password([REDACTED])")
    }
}

pub struct RequestConnection {
    io: Option<BufReader<UnixStream>>,
    options: Options,
    next_id: u64,
}

impl RequestConnection {
    pub async fn connect(
        path: &Path,
        options: Options,
        cancel: &CancellationToken,
    ) -> Result<Self, Error> {
        if options.max_line_bytes == 0
            || options.max_line_bytes > 16 * 1024 * 1024
            || options.deadline.is_zero()
        {
            return Err(Error::InvalidConfiguration);
        }
        SocketConfig {
            explicit_path: Some(path.into()),
            home: None,
        }
        .resolve()?;
        let stream = bounded(options.deadline, cancel, async {
            UnixStream::connect(path).await.map_err(connect_error)
        })
        .await?;
        verify_peer(&stream)?;
        Ok(Self {
            io: Some(BufReader::new(stream)),
            options,
            next_id: 1,
        })
    }

    pub fn is_open(&self) -> bool {
        self.io.is_some()
    }
    pub fn close(&mut self) {
        self.io = None;
    }

    pub async fn request<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<T, Error> {
        self.send(method, &params, cancel).await
    }

    /// Authenticate this connection only. A second socket must call this too.
    /// No automatic password retries. Success does not establish Password mode;
    /// confirm `system.capabilities.access_mode` when testing enforcement.
    pub async fn authenticate(
        &mut self,
        password: &Password,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        #[derive(Serialize)]
        struct Login<'a> {
            password: &'a str,
        }
        #[derive(Deserialize)]
        struct LoginResult {
            authenticated: bool,
        }
        let result: LoginResult = self
            .send(
                "auth.login",
                &Login {
                    password: &password.0,
                },
                cancel,
            )
            .await?;
        if !result.authenticated {
            self.close();
            return Err(Error::AuthenticationFailed);
        }
        Ok(())
    }

    async fn send<T: DeserializeOwned, P: Serialize>(
        &mut self,
        method: &str,
        params: &P,
        cancel: &CancellationToken,
    ) -> Result<T, Error> {
        #[derive(Serialize)]
        struct Request<'a, P> {
            id: u64,
            method: &'a str,
            params: &'a P,
        }
        // Take ownership before the first await: even dropping the future closes
        // the connection. Never preserve partially sent/read request state.
        let mut io = self.io.take().ok_or(Error::Disconnected)?;
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(Error::Incompatible)?;
        let mut bytes = Zeroizing::new(
            serde_json::to_vec(&Request { id, method, params }).map_err(|_| Error::Incompatible)?,
        );
        if bytes.len() > self.options.max_line_bytes {
            return Err(Error::Oversized);
        }
        bytes.push(b'\n');
        let result = bounded(self.options.deadline, cancel, async {
            io.get_mut().write_all(&bytes).await.map_err(io_error)?;
            let line = read_line(&mut io, self.options.max_line_bytes).await?;
            decode_reply::<T>(&line, id)
        })
        .await;
        // Structured server errors are framed replies, hence safe to continue
        // (particularly auth_required -> auth.login). All other errors tear down.
        if result.is_ok()
            || matches!(
                result,
                Err(Error::AuthenticationRequired
                    | Error::AuthenticationFailed
                    | Error::RequestFailed)
            )
        {
            self.io = Some(io);
        }
        result
    }

    /// Convenience for a fresh request OR future stream connection. This never
    /// subscribes; events.stream takeover/ack validation is intentionally step 4.
    pub async fn capabilities(
        &mut self,
        password: Option<&Password>,
        cancel: &CancellationToken,
    ) -> Result<crate::topology::Capabilities, Error> {
        match crate::topology::check_capabilities(self, cancel).await {
            Err(Error::AuthenticationRequired) => {
                let password = password.ok_or(Error::AuthenticationRequired)?;
                self.authenticate(password, cancel).await?;
                crate::topology::check_capabilities(self, cancel).await
            }
            result => result,
        }
    }
}

async fn bounded<T>(
    deadline: Duration,
    cancel: &CancellationToken,
    future: impl std::future::Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(Error::Cancelled),
        result = tokio::time::timeout(deadline, future) => result.map_err(|_| Error::Timeout)?,
    }
}

async fn read_line(io: &mut BufReader<UnixStream>, limit: usize) -> Result<Vec<u8>, Error> {
    let mut line = Vec::new();
    loop {
        let available = io.fill_buf().await.map_err(io_error)?;
        if available.is_empty() {
            return Err(if line.is_empty() {
                Error::Disconnected
            } else {
                Error::Incompatible
            });
        }
        let end = available.iter().position(|b| *b == b'\n');
        let take = end.unwrap_or(available.len());
        if take > limit.saturating_sub(line.len()) {
            return Err(Error::Oversized);
        }
        line.extend_from_slice(&available[..take]);
        io.consume(take + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(line);
        }
    }
}

fn decode_reply<T: DeserializeOwned>(line: &[u8], id: u64) -> Result<T, Error> {
    // cmux's default access policy can emit a localized legacy ERROR line then
    // close. Recognize only the protocol's prefix, not arbitrary malformed JSON.
    if line.starts_with(b"ERROR:") {
        return Err(Error::Denied);
    }
    let mut reply: Value = serde_json::from_slice(line).map_err(|_| Error::Incompatible)?;
    let object = reply.as_object_mut().ok_or(Error::Incompatible)?;
    if object.remove("id") != Some(json!(id)) {
        return Err(Error::Incompatible);
    }
    match object.remove("ok") {
        Some(Value::Bool(true)) => {
            let value = object.remove("result").ok_or(Error::Incompatible)?;
            serde_json::from_value(value).map_err(|_| Error::Incompatible)
        }
        Some(Value::Bool(false)) => {
            let error = object.remove("error").ok_or(Error::Incompatible)?;
            let code = error
                .get("code")
                .and_then(Value::as_str)
                .ok_or(Error::Incompatible)?;
            Err(match code {
                "auth_required" | "auth_unconfigured" => Error::AuthenticationRequired,
                "auth_failed" => Error::AuthenticationFailed,
                "access_denied" | "permission_denied" => Error::Denied,
                "method_not_found" => Error::Incompatible,
                _ => Error::RequestFailed,
            })
        }
        _ => Err(Error::Incompatible),
    }
}

fn io_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Error::Denied,
        _ => Error::Disconnected,
    }
}
fn connect_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => Error::Absent,
        _ => io_error(error),
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn verify_peer(stream: &UnixStream) -> Result<(), Error> {
    let credentials = stream.peer_cred().map_err(io_error)?;
    if credentials.uid() != nix::unistd::Uid::current().as_raw() {
        return Err(Error::Denied);
    }
    Ok(())
}
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
fn verify_peer(stream: &UnixStream) -> Result<(), Error> {
    let (uid, _) = nix::unistd::getpeereid(stream).map_err(|_| Error::Denied)?;
    if uid != nix::unistd::Uid::current() {
        return Err(Error::Denied);
    }
    Ok(())
}
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
fn verify_peer(_: &UnixStream) -> Result<(), Error> {
    Err(Error::Denied)
}
