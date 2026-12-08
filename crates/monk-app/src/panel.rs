use std::collections::BTreeSet;

use monk_core::{Core, FocusIntent, Health, Section, SessionView, TerminalKey, View};

/// Navigation owns identities, never row indices into a changing projection.
/// Removed targets remain tombstones until a deliberate new search/opening.
pub struct Panel {
    pub view: View,
    pub health: Health,
    pub message: Option<String>,
    pub query: String,
    pub targets: Vec<TerminalKey>,
    pub selected: usize,
    open: bool,
    core: Core,
    unavailable: BTreeSet<TerminalKey>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            view: View::default(),
            health: Health::Connecting,
            message: None,
            query: String::new(),
            targets: Vec::new(),
            selected: 0,
            open: false,
            core: Core::default(),
            unavailable: BTreeSet::new(),
        }
    }
}
impl Panel {
    pub fn mark_health(&mut self, health: Health) {
        let mut core = self.core.clone();
        let keys: Vec<_> = core.runtimes().values().map(|r| r.key.clone()).collect();
        for runtime in keys {
            let _ = core.apply(monk_core::Update::Health { runtime, health });
        }
        self.apply(&core, health);
    }
    pub fn apply(&mut self, core: &Core, health: Health) {
        self.core = core.clone();
        self.view = core.view();
        self.health = health;
        if self.open {
            for key in &self.targets {
                // Missing rows during connection recovery are not evidence of
                // closure. Keep navigation stable until connected inventory.
                if health == Health::Connected
                    && !self.view.sessions.iter().any(|s| s.terminal == *key)
                {
                    self.unavailable.insert(key.clone());
                }
            }
        } else {
            self.reorder();
        }
    }
    pub fn open(&mut self) {
        if !self.open {
            self.reorder();
            self.open = true;
        }
    }
    pub fn close(&mut self) {
        self.open = false;
    }
    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn search(&mut self, query: String) {
        if self.query != query {
            self.query = query;
            self.reorder();
        }
    }
    fn reorder(&mut self) {
        let query = self.query.to_lowercase();
        let mut found: Vec<_> = self
            .view
            .sessions
            .iter()
            .filter(|s| {
                [&s.labels.terminal, &s.labels.workspace, &s.labels.window]
                    .iter()
                    .any(|label| label.to_lowercase().contains(&query))
            })
            .collect();
        found.sort_by_key(|s| {
            (
                match s.section {
                    Section::NeedsYou => 0,
                    Section::Working => 1,
                    Section::OtherKnown => 2,
                    Section::StatusUnknown => 3,
                },
                s.labels.terminal.to_lowercase(),
                s.terminal.clone(),
            )
        });
        self.targets = found.into_iter().map(|s| s.terminal.clone()).collect();
        self.unavailable.clear();
        self.selected = 0;
    }
    pub fn move_selection(&mut self, delta: i32) {
        if !self.targets.is_empty() {
            self.selected = (self.selected as i64 + i64::from(delta))
                .rem_euclid(self.targets.len() as i64) as usize;
        }
    }
    fn session(&self, index: usize) -> Option<&SessionView> {
        let key = self.targets.get(index)?;
        if self.unavailable.contains(key) {
            return None;
        }
        self.view.sessions.iter().find(|s| s.terminal == *key)
    }
    pub fn selected_session(&self) -> Option<&SessionView> {
        self.session(self.selected)
    }
    pub fn target(&self, index: usize) -> Option<FocusIntent> {
        let session = self.session(index)?;
        (self.health == Health::Connected
            && session.health == Health::Connected
            && session.exact_terminal_focus)
            .then(|| FocusIntent {
                terminal: session.terminal.clone(),
            })
    }
    pub fn rows(&self) -> Vec<(TerminalKey, Option<SessionView>)> {
        self.targets
            .iter()
            .enumerate()
            .map(|(i, key)| (key.clone(), self.session(i).cloned()))
            .collect()
    }
}

pub fn health_copy(health: Health) -> &'static str {
    match health {
        Health::Absent => "cmux not found — launch cmux, then Retry",
        Health::Denied => "Access denied — review cmux Settings → Socket Control",
        Health::AuthenticationRequired => {
            "Password required — use Monk's in-memory password field, then Retry"
        }
        Health::AuthenticationFailed => "Authentication failed — re-enter the cmux socket password",
        Health::Incompatible => "Incompatible cmux API — requires the tested status/event protocol",
        Health::Connecting => "Connecting — status coverage is not yet established",
        Health::Connected => "Connected — quiet existing statuses may remain unknown",
        Health::Disconnected => "Disconnected — last-known status is stale; reconnecting or Retry",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_core::*;
    #[test]
    fn visibility_tracks_open_and_dismiss_cycles() {
        let mut panel = Panel::default();
        assert!(!panel.is_open());
        panel.open();
        assert!(panel.is_open());
        panel.close();
        assert!(!panel.is_open());
        panel.open();
        assert!(panel.is_open());
    }

    fn core() -> (Core, RuntimeKey) {
        let mut c = Core::default();
        let r = RuntimeKey {
            runtime: "cmux".into(),
            boot: "boot".into(),
        };
        c.apply(Update::Runtime {
            key: r.clone(),
            capabilities: Capabilities::STOCK_CMUX,
        })
        .unwrap();
        c.apply(Update::Health {
            runtime: r.clone(),
            health: Health::Connected,
        })
        .unwrap();
        (c, r)
    }
    fn add(c: &mut Core, r: &RuntimeKey, name: &str) -> TerminalKey {
        let key = TerminalKey {
            runtime: r.clone(),
            surface: name.into(),
            incarnation: Incarnation::Unverified,
        };
        c.apply(Update::TopologyUpsert {
            key: key.clone(),
            route: Route {
                window: "w".into(),
                workspace: "ws".into(),
                pane: "p".into(),
            },
            labels: Labels {
                terminal: name.into(),
                workspace: "Project".into(),
                window: "Main".into(),
            },
        })
        .unwrap();
        key
    }
    #[test]
    fn numbering_is_frozen_across_arrivals_status_and_closure() {
        let (mut c, r) = core();
        let b = add(&mut c, &r, "B");
        let mut p = Panel::default();
        p.apply(&c, Health::Connected);
        p.open();
        add(&mut c, &r, "A");
        p.apply(&c, Health::Connected);
        assert_eq!(p.targets, vec![b.clone()]);
        c.apply(Update::ReplaceRecords {
            key: b.clone(),
            records: vec![],
            origin: Origin::Live,
        })
        .unwrap();
        p.apply(&c, Health::Connected);
        assert_eq!(p.targets[0], b);
        c.apply(Update::TopologyRemove { key: b.clone() }).unwrap();
        p.apply(&c, Health::Connected);
        assert!(p.target(0).is_none());
        assert!(p.rows()[0].1.is_none());
        add(&mut c, &r, "B");
        p.apply(&c, Health::Connected);
        assert!(
            p.target(0).is_none(),
            "a tombstone cannot revive during navigation"
        );
        p.close();
        p.open();
        assert_eq!(p.targets.len(), 2);
    }
    #[test]
    fn transient_recovery_does_not_tombstone_rows_or_require_reopening() {
        let (mut c, r) = core();
        let key = add(&mut c, &r, "A");
        let mut p = Panel::default();
        p.apply(&c, Health::Connected);
        p.open();
        p.apply(&Core::default(), Health::Connecting);
        assert!(p.target(0).is_none());
        p.apply(&c, Health::Connected);
        assert!(p.is_open());
        assert_eq!(p.target(0).unwrap().terminal, key);
        // Connected inventory closure still makes a permanent tombstone.
        c.apply(Update::TopologyRemove { key }).unwrap();
        p.apply(&c, Health::Connected);
        add(&mut c, &r, "A");
        p.apply(&c, Health::Connected);
        assert!(p.target(0).is_none());
    }

    #[test]
    fn search_arrows_and_digits_resolve_exact_identity_without_acknowledgement() {
        let (mut c, r) = core();
        let a = add(&mut c, &r, "A");
        let b = add(&mut c, &r, "B");
        let mut p = Panel::default();
        p.apply(&c, Health::Connected);
        p.open();
        assert_eq!(p.target(0).unwrap().terminal, a);
        p.move_selection(-1);
        assert_eq!(p.selected_session().unwrap().terminal, b);
        p.search("b".into());
        assert_eq!(p.targets, vec![b]);
        assert_eq!(p.selected, 0);
        p.search("PROJECT".into());
        assert_eq!(p.targets.len(), 2);
        p.search("missing".into());
        p.move_selection(1);
        assert!(p.target(0).is_none());
    }
    #[test]
    fn empty_unknown_and_stale_are_distinct_and_health_gates_activation() {
        let (mut c, r) = core();
        let a = add(&mut c, &r, "A");
        add(&mut c, &r, "B");
        c.apply(Update::ReplaceRecords {
            key: a,
            records: vec![],
            origin: Origin::Baseline,
        })
        .unwrap();
        let mut p = Panel::default();
        p.apply(&c, Health::Connected);
        p.open();
        assert_eq!((p.view.unknown, p.view.confirmed_empty), (1, 1));
        c.apply(Update::Health {
            runtime: r,
            health: Health::Disconnected,
        })
        .unwrap();
        p.apply(&c, Health::Disconnected);
        assert_eq!((p.view.stale, p.view.confirmed_empty), (1, 0));
        assert!(p.target(0).is_none());
        for h in [
            Health::Absent,
            Health::Denied,
            Health::AuthenticationRequired,
            Health::AuthenticationFailed,
            Health::Incompatible,
            Health::Connecting,
            Health::Connected,
            Health::Disconnected,
        ] {
            assert!(!health_copy(h).is_empty());
        }
    }
}
