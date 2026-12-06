use std::collections::BTreeMap;

macro_rules! id {
    ($($name:ident),+) => {$(
        #[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub String);
        impl From<&str> for $name {
            fn from(value: &str) -> Self { Self(value.to_owned()) }
        }
    )+};
}
id!(
    RuntimeId,
    BootId,
    SurfaceId,
    RecordId,
    WindowId,
    WorkspaceId,
    PaneId
);

impl RecordId {
    /// Root is the empty ID, not an absent addressed record.
    pub fn root() -> Self {
        Self::default()
    }

    /// Slash-delimited path ancestry; `a` is not an ancestor of `ab`.
    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            None
        } else {
            Some(Self(
                self.0
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent)
                    .into(),
            ))
        }
    }
}

/// Never invent an incarnation from a query, snapshot ID, or record sequence.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Incarnation {
    Verified(String),
    /// Stock cmux 0.65.2 cannot distinguish silent same-UUID respawn.
    Unverified,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuntimeKey {
    pub runtime: RuntimeId,
    pub boot: BootId,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TerminalKey {
    pub runtime: RuntimeKey,
    pub surface: SurfaceId,
    pub incarnation: Incarnation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub window: WindowId,
    pub workspace: WorkspaceId,
    pub pane: PaneId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    pub terminal: String,
    pub workspace: String,
    pub window: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub topology: bool,
    pub live_status: bool,
    pub complete_snapshot: bool,
    pub reported_text: bool,
    pub exact_terminal_focus: bool,
}

impl Capabilities {
    /// Declared protocol capabilities, not native foreground-focus certification.
    pub const STOCK_CMUX: Self = Self {
        topology: true,
        live_status: true,
        complete_snapshot: false,
        reported_text: false,
        exact_terminal_focus: true,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Absent,
    Denied,
    AuthenticationRequired,
    AuthenticationFailed,
    Incompatible,
    Connecting,
    Connected,
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Unknown,
    Current,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Baseline,
    Replay,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReportedState {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub id: RecordId,
    pub state: ReportedState,
    pub kind: Option<String>,
    /// Normalized fraction in [0, 1]; absent means indeterminate, not zero.
    pub progress: Option<f64>,
    /// Source ordering metadata only: not a wall clock or stream cursor.
    pub updated_seq: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attention {
    pub generation: u64,
    pub acknowledged_generation: Option<u64>,
}

impl Attention {
    pub fn unacknowledged(self) -> bool {
        self.generation != 0 && self.acknowledged_generation != Some(self.generation)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordState {
    pub reported: Record,
    pub attention: Attention,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Terminal {
    pub key: TerminalKey,
    pub route: Route,
    pub labels: Labels,
    pub coverage: Coverage,
    pub records: BTreeMap<RecordId, RecordState>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Runtime {
    pub key: RuntimeKey,
    pub capabilities: Capabilities,
    pub health: Health,
    pub terminals: BTreeMap<SurfaceId, Terminal>,
}

/// Ordered normalized updates, never partial record deltas. Topology removal
/// means confirmed closure, not cmux's move-related status `removed` event.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Runtime {
        key: RuntimeKey,
        capabilities: Capabilities,
    },
    TopologyUpsert {
        key: TerminalKey,
        route: Route,
        labels: Labels,
    },
    TopologyRemove {
        key: TerminalKey,
    },
    ReplaceRecords {
        key: TerminalKey,
        records: Vec<Record>,
        origin: Origin,
    },
    Invalidate {
        runtime: RuntimeKey,
        surface: Option<SurfaceId>,
    },
    Health {
        runtime: RuntimeKey,
        health: Health,
    },
}

/// Acknowledgement is an explicit, generation-specific action. Opening a panel
/// and focusing a terminal are deliberately not acknowledgement intents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Acknowledge {
    pub terminal: TerminalKey,
    pub record: RecordId,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusIntent {
    pub terminal: TerminalKey,
}

/// Resolve again at execution time in the adapter; this route is only a hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusTarget {
    pub terminal: TerminalKey,
    pub route: Route,
}
