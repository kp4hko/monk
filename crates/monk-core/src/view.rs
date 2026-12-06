use std::collections::BTreeMap;

use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    NeedsYou,
    Working,
    OtherKnown,
    StatusUnknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Summary {
    Error,
    Blocked,
    Done,
    Working,
    Idle,
    /// Acknowledged done/error remain reported, but no longer need attention.
    OtherKnown,
    ConfirmedEmpty,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordView {
    pub record: RecordState,
    /// Nearest existing slash-path ancestor; children can exist without root.
    pub parent: Option<RecordId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionView {
    pub terminal: TerminalKey,
    pub labels: Labels,
    pub coverage: Coverage,
    pub health: Health,
    pub section: Section,
    /// For stale rows, this is explicitly last-known, not current state.
    pub summary: Summary,
    pub summary_record: Option<RecordId>,
    pub progress: Option<f64>,
    pub child_state_counts: BTreeMap<ReportedState, usize>,
    pub records: Vec<RecordView>,
    pub exact_terminal_focus: bool,
    pub acknowledgement_supported: bool,
    /// False for stock cmux: focus selects a routing UUID, not a proven incarnation.
    pub replacement_safe_focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceView {
    pub runtime: RuntimeKey,
    pub health: Health,
    pub capabilities: Capabilities,
    pub unknown: usize,
    pub stale: usize,
    pub current: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub sources: Vec<SourceView>,
    pub sessions: Vec<SessionView>,
    pub known_needs_you: usize,
    pub known_working: usize,
    pub unknown: usize,
    pub stale: usize,
    pub confirmed_empty: usize,
    /// All monitored runtimes connected and all discovered surfaces current.
    /// This describes observed coverage, not snapshot-query capability.
    pub all_discovered_current: bool,
}

impl Core {
    pub fn view(&self) -> View {
        let mut view = View {
            all_discovered_current: !self.runtimes().is_empty(),
            ..View::default()
        };
        for runtime in self.runtimes().values() {
            view.sources.push(SourceView {
                runtime: runtime.key.clone(),
                health: runtime.health,
                capabilities: runtime.capabilities,
                unknown: runtime
                    .terminals
                    .values()
                    .filter(|t| t.coverage == Coverage::Unknown)
                    .count(),
                stale: runtime
                    .terminals
                    .values()
                    .filter(|t| t.coverage == Coverage::Stale)
                    .count(),
                current: runtime
                    .terminals
                    .values()
                    .filter(|t| t.coverage == Coverage::Current)
                    .count(),
            });
            if runtime.health != Health::Connected {
                view.all_discovered_current = false;
            }
            for terminal in runtime.terminals.values() {
                let current =
                    terminal.coverage == Coverage::Current && runtime.health == Health::Connected;
                if !current {
                    view.all_discovered_current = false;
                }
                let chosen = terminal
                    .records
                    .values()
                    .min_by_key(|record| priority(record));
                let summary = match chosen {
                    None if terminal.coverage == Coverage::Unknown => Summary::Unknown,
                    None => Summary::ConfirmedEmpty,
                    Some(record) => match priority(record) {
                        0 => Summary::Error,
                        1 => Summary::Blocked,
                        2 => Summary::Done,
                        3 => Summary::Working,
                        4 => Summary::Idle,
                        _ => Summary::OtherKnown,
                    },
                };
                let section = if !current {
                    Section::StatusUnknown
                } else {
                    match summary {
                        Summary::Error | Summary::Blocked | Summary::Done => Section::NeedsYou,
                        Summary::Working => Section::Working,
                        _ => Section::OtherKnown,
                    }
                };
                if current {
                    match section {
                        Section::NeedsYou => view.known_needs_you += 1,
                        Section::Working => view.known_working += 1,
                        _ => {}
                    }
                    if summary == Summary::ConfirmedEmpty {
                        view.confirmed_empty += 1;
                    }
                }
                match terminal.coverage {
                    Coverage::Unknown => view.unknown += 1,
                    Coverage::Stale => view.stale += 1,
                    Coverage::Current => {}
                }
                let mut child_state_counts = BTreeMap::new();
                let records = terminal
                    .records
                    .values()
                    .map(|record| {
                        if !record.reported.id.0.is_empty() {
                            *child_state_counts.entry(record.reported.state).or_default() += 1;
                        }
                        let mut parent = record.reported.id.parent();
                        while let Some(id) = parent.as_ref() {
                            if terminal.records.contains_key(id) {
                                break;
                            }
                            parent = id.parent();
                        }
                        RecordView {
                            record: record.clone(),
                            parent,
                        }
                    })
                    .collect();
                view.sessions.push(SessionView {
                    terminal: terminal.key.clone(),
                    labels: terminal.labels.clone(),
                    coverage: terminal.coverage,
                    health: runtime.health,
                    section,
                    summary,
                    summary_record: chosen.map(|record| record.reported.id.clone()),
                    progress: chosen.and_then(|record| record.reported.progress),
                    child_state_counts,
                    records,
                    exact_terminal_focus: runtime.capabilities.exact_terminal_focus,
                    acknowledgement_supported: matches!(
                        terminal.key.incarnation,
                        Incarnation::Verified(_)
                    ),
                    replacement_safe_focus: matches!(
                        terminal.key.incarnation,
                        Incarnation::Verified(_)
                    ),
                });
            }
        }
        view
    }
}

fn priority(record: &RecordState) -> u8 {
    match record.reported.state {
        ReportedState::Error if record.attention.unacknowledged() => 0,
        ReportedState::Blocked => 1,
        ReportedState::Done if record.attention.unacknowledged() => 2,
        ReportedState::Working => 3,
        ReportedState::Idle => 4,
        _ => 5,
    }
}
