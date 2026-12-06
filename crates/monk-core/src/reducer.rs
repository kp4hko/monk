use std::collections::{BTreeMap, BTreeSet};

use crate::*;

pub const MAX_RECORDS: usize = 256;
pub const MAX_SURFACES_PER_RUNTIME: usize = 4096;
pub const MAX_RUNTIMES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreError {
    RuntimeUnavailable,
    TerminalUnavailable,
    DuplicateRecord,
    InvalidProgress,
    LimitExceeded,
    IncarnationUnverified,
    BaselineNotCurrent,
    GenerationMismatch,
    FocusUnsupported,
}

/// Live transition output for future notification policy, not desktop delivery.
/// Baseline/replay and first snapshots after loss never produce these effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttentionTransition {
    pub terminal: TerminalKey,
    pub record: RecordId,
    pub generation: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Core {
    runtimes: BTreeMap<RuntimeId, Runtime>,
    // Global monotonic tokens prevent stale UI acknowledgements from matching a
    // removed/recreated record, incarnation, or runtime boot.
    generation: u64,
}

impl Core {
    pub fn runtimes(&self) -> &BTreeMap<RuntimeId, Runtime> {
        &self.runtimes
    }

    pub fn terminal(&self, key: &TerminalKey) -> Option<&Terminal> {
        self.runtimes
            .get(&key.runtime.runtime)
            .filter(|runtime| runtime.key == key.runtime)?
            .terminals
            .get(&key.surface)
            .filter(|terminal| terminal.key == *key)
    }

    fn runtime_mut(&mut self, key: &RuntimeKey) -> Result<&mut Runtime, CoreError> {
        self.runtimes
            .get_mut(&key.runtime)
            .filter(|runtime| runtime.key == *key)
            .ok_or(CoreError::RuntimeUnavailable)
    }

    fn terminal_mut(&mut self, key: &TerminalKey) -> Result<&mut Terminal, CoreError> {
        self.runtime_mut(&key.runtime)?
            .terminals
            .get_mut(&key.surface)
            .filter(|terminal| terminal.key == *key)
            .ok_or(CoreError::TerminalUnavailable)
    }

    /// Errors leave state untouched. Adapters must invalidate on malformed or
    /// lost relevant wire data; rejecting an update is not successful sync.
    pub fn apply(&mut self, update: Update) -> Result<Vec<AttentionTransition>, CoreError> {
        let mut transitions = Vec::new();
        match update {
            Update::Runtime { key, capabilities } => {
                if let Some(runtime) = self.runtimes.get_mut(&key.runtime)
                    && runtime.key == key
                {
                    runtime.capabilities = capabilities;
                    return Ok(transitions);
                }
                if !self.runtimes.contains_key(&key.runtime) && self.runtimes.len() >= MAX_RUNTIMES
                {
                    return Err(CoreError::LimitExceeded);
                }
                // A boot change drops all old identities, records, and acks.
                self.runtimes.insert(
                    key.runtime.clone(),
                    Runtime {
                        key,
                        capabilities,
                        health: Health::Connecting,
                        terminals: BTreeMap::new(),
                    },
                );
            }
            Update::TopologyUpsert { key, route, labels } => {
                let runtime = self.runtime_mut(&key.runtime)?;
                if let Some(terminal) = runtime.terminals.get_mut(&key.surface)
                    && terminal.key == key
                {
                    terminal.route = route;
                    terminal.labels = labels;
                    return Ok(transitions);
                }
                if !runtime.terminals.contains_key(&key.surface)
                    && runtime.terminals.len() >= MAX_SURFACES_PER_RUNTIME
                {
                    return Err(CoreError::LimitExceeded);
                }
                runtime.terminals.insert(
                    key.surface.clone(),
                    Terminal {
                        key,
                        route,
                        labels,
                        coverage: Coverage::Unknown,
                        records: BTreeMap::new(),
                    },
                );
            }
            Update::TopologyRemove { key } => {
                self.terminal(&key).ok_or(CoreError::TerminalUnavailable)?;
                self.runtime_mut(&key.runtime)?
                    .terminals
                    .remove(&key.surface);
            }
            Update::ReplaceRecords {
                key,
                records,
                origin,
            } => {
                if records.len() > MAX_RECORDS {
                    return Err(CoreError::LimitExceeded);
                }
                let mut ids = BTreeSet::new();
                for record in &records {
                    if !ids.insert(&record.id) {
                        return Err(CoreError::DuplicateRecord);
                    }
                    if record
                        .progress
                        .is_some_and(|p| !p.is_finite() || !(0.0..=1.0).contains(&p))
                    {
                        return Err(CoreError::InvalidProgress);
                    }
                }
                // Reserve enough generation space before any mutation.
                self.generation
                    .checked_add(records.len() as u64)
                    .ok_or(CoreError::LimitExceeded)?;
                let old = self.terminal(&key).ok_or(CoreError::TerminalUnavailable)?;
                let connected = self.runtimes[&key.runtime.runtime].health == Health::Connected;
                let emit = origin == Origin::Live && old.coverage == Coverage::Current && connected;
                let mut next = BTreeMap::new();
                let mut generation = self.generation;
                for record in records {
                    let previous = old.records.get(&record.id);
                    let relevant = matches!(
                        record.state,
                        ReportedState::Blocked | ReportedState::Done | ReportedState::Error
                    );
                    let changed = old.coverage != Coverage::Current
                        || previous.is_none_or(|old| {
                            old.reported.state != record.state
                                || (record.state == ReportedState::Blocked
                                    && old.reported.kind != record.kind)
                        });
                    let attention = if relevant && changed {
                        generation += 1;
                        if emit {
                            transitions.push(AttentionTransition {
                                terminal: key.clone(),
                                record: record.id.clone(),
                                generation,
                            });
                        }
                        Attention {
                            generation,
                            acknowledged_generation: None,
                        }
                    } else if relevant {
                        previous.map_or_default(|old| old.attention)
                    } else {
                        Attention::default()
                    };
                    next.insert(
                        record.id.clone(),
                        RecordState {
                            reported: record,
                            attention,
                        },
                    );
                }
                self.generation = generation;
                let terminal = self.terminal_mut(&key)?;
                terminal.records = next;
                terminal.coverage = if connected {
                    Coverage::Current
                } else {
                    Coverage::Stale
                };
            }
            Update::Invalidate { runtime, surface } => {
                let runtime = self.runtime_mut(&runtime)?;
                if let Some(surface) = surface {
                    stale(
                        runtime
                            .terminals
                            .get_mut(&surface)
                            .ok_or(CoreError::TerminalUnavailable)?,
                    );
                } else {
                    for terminal in runtime.terminals.values_mut() {
                        stale(terminal);
                    }
                }
            }
            Update::Health { runtime, health } => {
                let runtime = self.runtime_mut(&runtime)?;
                runtime.health = health;
                if health != Health::Connected {
                    for terminal in runtime.terminals.values_mut() {
                        stale(terminal);
                    }
                }
                // Reconnection alone does not restore any baseline.
            }
        }
        Ok(transitions)
    }

    pub fn acknowledge(&mut self, intent: Acknowledge) -> Result<(), CoreError> {
        if intent.terminal.incarnation == Incarnation::Unverified {
            return Err(CoreError::IncarnationUnverified);
        }
        let terminal = self.terminal_mut(&intent.terminal)?;
        if terminal.coverage != Coverage::Current {
            return Err(CoreError::BaselineNotCurrent);
        }
        let record = terminal
            .records
            .get_mut(&intent.record)
            .ok_or(CoreError::GenerationMismatch)?;
        if record.attention.generation == 0 || record.attention.generation != intent.generation {
            return Err(CoreError::GenerationMismatch);
        }
        record.attention.acknowledged_generation = Some(intent.generation);
        Ok(())
    }

    /// Does not acknowledge anything and never substitutes another surface.
    pub fn resolve_focus(&self, intent: &FocusIntent) -> Result<FocusTarget, CoreError> {
        let terminal = self
            .terminal(&intent.terminal)
            .ok_or(CoreError::TerminalUnavailable)?;
        let runtime = &self.runtimes[&intent.terminal.runtime.runtime];
        if !runtime.capabilities.exact_terminal_focus {
            return Err(CoreError::FocusUnsupported);
        }
        Ok(FocusTarget {
            terminal: terminal.key.clone(),
            route: terminal.route.clone(),
        })
    }
}

fn stale(terminal: &mut Terminal) {
    if terminal.coverage == Coverage::Current {
        terminal.coverage = Coverage::Stale;
    }
}
