//! Headless transport, inventory and live-preview observation for cmux 0.65.2.
//! Inventory and stream health never establish a status baseline.
#![forbid(unsafe_code)]

#[cfg(unix)]
pub mod discovery;
#[cfg(unix)]
pub mod focus;
#[cfg(unix)]
pub mod observer;
#[cfg(unix)]
pub mod reconcile;
#[cfg(unix)]
pub mod stream;
#[cfg(unix)]
pub mod topology;
#[cfg(unix)]
pub mod transport;

pub const SOURCE_REVISION: &str = "12023d89feb5425c766ba05e8d8e4cfc176e3991";
/// Original research candidate, not the tested release pin.
pub const CONTRACT_CANDIDATE: &str = "426550de431b551e5ebd7159722e25b3f979bdad";

/// Deliberately contains no server messages, credentials, paths or response data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Absent,
    Denied,
    AuthenticationRequired,
    AuthenticationFailed,
    /// Unsupported wire/acknowledgement/topology schema; requires user action.
    Incompatible,
    /// Lost stream semantics or snapshot coherence. Disconnect, invalidate coverage,
    /// and retry from the committed cursor; the observer retries automatically.
    /// Unlike `Incompatible`, this maps to `Health::Disconnected`.
    SynchronizationLost,
    Disconnected,
    Timeout,
    Cancelled,
    Oversized,
    InvalidConfiguration,
    Ambiguous,
    RequestFailed,
    /// Per-connection admission backpressure with a validated server delay.
    RateLimited {
        retry_after_ms: u64,
    },
}

impl Error {
    pub fn health(self) -> monk_core::Health {
        use monk_core::Health;
        match self {
            Self::Absent => Health::Absent,
            Self::Denied => Health::Denied,
            Self::AuthenticationRequired => Health::AuthenticationRequired,
            Self::AuthenticationFailed => Health::AuthenticationFailed,
            Self::Incompatible | Self::Oversized | Self::InvalidConfiguration | Self::Ambiguous => {
                Health::Incompatible
            }
            _ => Health::Disconnected,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Absent => "cmux socket not found. Open cmux or choose its socket path.",
            Self::Denied => {
                "cmux access denied. Select Automation or Password mode in cmux settings."
            }
            Self::AuthenticationRequired => "Enter your cmux socket password for this connection.",
            Self::AuthenticationFailed => {
                "cmux authentication failed. Check your password and cmux settings."
            }
            Self::Incompatible => "Unsupported cmux response. Use the validated cmux release.",
            Self::SynchronizationLost => {
                "cmux synchronization lost. Reconnecting to recover status."
            }
            Self::Disconnected => "cmux disconnected. Reconnect after checking cmux is running.",
            Self::Timeout => "cmux did not respond before the deadline. Reconnect to retry.",
            Self::Cancelled => "cmux operation cancelled. Reconnect to continue.",
            Self::Oversized => {
                "cmux response exceeded the safety limit. Check compatibility before reconnecting."
            }
            Self::InvalidConfiguration => {
                "Invalid cmux socket configuration. Choose an absolute, owned socket path."
            }
            Self::Ambiguous => "Multiple cmux sockets found. Choose an explicit socket path.",
            Self::RequestFailed => "cmux rejected the request. Refresh topology before retrying.",
            Self::RateLimited { .. } => "cmux request rate limited. Retry after waiting.",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}
impl std::error::Error for Error {}

/// UI copy for non-error connection states. Connected means request access only,
/// not a validated live stream or complete status coverage.
pub fn health_message(health: monk_core::Health) -> &'static str {
    use monk_core::Health;
    match health {
        Health::Connecting => "Connecting to cmux…",
        Health::Connected => "cmux request connection available; existing status may be unknown.",
        Health::Absent => Error::Absent.message(),
        Health::Denied => Error::Denied.message(),
        Health::AuthenticationRequired => Error::AuthenticationRequired.message(),
        Health::AuthenticationFailed => Error::AuthenticationFailed.message(),
        Health::Incompatible => Error::Incompatible.message(),
        Health::Disconnected => Error::Disconnected.message(),
    }
}
