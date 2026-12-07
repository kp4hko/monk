//! Headless labels and diagnostics shared by presentation surfaces.
use monk_core::{Coverage, Health, SessionView, View};

pub fn health_label(health: Health) -> &'static str {
    match health {
        Health::Connected => "Connected",
        other => crate::panel::health_copy(other),
    }
}

/// Short menu-bar hover text; actionable explanations remain in the panel.
pub fn tray_tooltip(health: Health) -> String {
    let status = match health {
        Health::Absent => "cmux not found",
        Health::Denied => "Access denied",
        Health::AuthenticationRequired => "Password required",
        Health::AuthenticationFailed => "Authentication failed",
        Health::Incompatible => "Incompatible cmux API",
        Health::Connecting => "Connecting",
        Health::Connected => "Connected",
        Health::Disconnected => "Disconnected",
    };
    format!("Monk — {status}")
}

/// Needs attention, working, and merged unknown/stale/confirmed-empty counts.
pub fn summary_counts(view: &View) -> (usize, usize, usize) {
    (
        view.known_needs_you,
        view.known_working,
        view.unknown + view.stale + view.confirmed_empty,
    )
}

pub fn session_label(session: &SessionView) -> String {
    let mut label = format!(
        "{} / {} — {}{}",
        session.labels.workspace,
        if session.labels.terminal.is_empty() {
            &session.terminal.surface.0
        } else {
            &session.labels.terminal
        },
        match session.summary {
            monk_core::Summary::ConfirmedEmpty => "No Status".into(),
            monk_core::Summary::OtherKnown => "Acknowledged".into(),
            other => format!("{other:?}"),
        },
        if is_last_known(session) {
            " (last known)"
        } else {
            ""
        }
    );
    if let Some(value) = session.progress {
        label.push_str(&format!(" · {}", progress(Some(value))));
    }
    label
}

/// Full multiline diagnostics, including indeterminate progress and stale records.
pub fn session_details(session: &SessionView) -> String {
    let mut lines = vec![
        format!(
            "Details — surface {} · {:?} · {:?} · {:?}",
            session.terminal.surface.0,
            session.terminal.incarnation,
            session.coverage,
            session.health
        ),
        format!(
            "Child states: {:?}; exact route capability: {}; replacement safe: {}; acknowledgement supported: {}",
            session.child_state_counts,
            session.exact_terminal_focus,
            session.replacement_safe_focus,
            session.acknowledgement_supported
        ),
    ];
    if session.records.is_empty() {
        lines.push(if is_last_known(session) {
            "No current record knowledge (not confirmed empty).".into()
        } else {
            "No reported records (confirmed empty).".into()
        });
    }
    for record in &session.records {
        let r = &record.record.reported;
        lines.push(format!(
            "Record {} — progress: {}{}",
            record_id(&r.id),
            progress(r.progress),
            if is_last_known(session) {
                " — last known / status unknown"
            } else {
                ""
            }
        ));
        lines.push(format!(
            "{} · {:?} · kind {} · parent {} · seq {} · attention generation {}{}",
            record_id(&r.id),
            r.state,
            r.kind.as_deref().unwrap_or("unknown"),
            record.parent.as_ref().map(record_id).unwrap_or("none"),
            r.updated_seq,
            record.record.attention.generation,
            if is_last_known(session) {
                " — LAST KNOWN, not current"
            } else {
                ""
            }
        ));
    }
    lines.join("\n")
}

fn is_last_known(session: &SessionView) -> bool {
    session.coverage != Coverage::Current || session.health != Health::Connected
}

fn record_id(id: &monk_core::RecordId) -> &str {
    if id.0.is_empty() { "(root)" } else { &id.0 }
}

fn progress(value: Option<f64>) -> String {
    value
        .map(|p| format!("{:.0}%", p * 100.0))
        .unwrap_or_else(|| "unknown".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use monk_core::*;

    fn session() -> SessionView {
        SessionView {
            terminal: TerminalKey {
                runtime: RuntimeKey {
                    runtime: "cmux".into(),
                    boot: "boot".into(),
                },
                surface: "surface-1".into(),
                incarnation: Incarnation::Verified("incarnation-1".into()),
            },
            labels: Labels {
                workspace: "Workspace".into(),
                terminal: "Terminal".into(),
                window: "Excluded window".into(),
            },
            coverage: Coverage::Current,
            health: Health::Connected,
            section: Section::NeedsYou,
            summary: Summary::Blocked,
            summary_record: None,
            progress: None,
            child_state_counts: [(ReportedState::Working, 2)].into(),
            records: vec![],
            exact_terminal_focus: true,
            acknowledgement_supported: false,
            replacement_safe_focus: false,
        }
    }

    #[test]
    fn tray_tooltips_are_status_only() {
        for (health, expected) in [
            (Health::Absent, "cmux not found"),
            (Health::Denied, "Access denied"),
            (Health::AuthenticationRequired, "Password required"),
            (Health::AuthenticationFailed, "Authentication failed"),
            (Health::Incompatible, "Incompatible cmux API"),
            (Health::Connecting, "Connecting"),
            (Health::Connected, "Connected"),
            (Health::Disconnected, "Disconnected"),
        ] {
            assert_eq!(tray_tooltip(health), format!("Monk — {expected}"));
        }
    }

    #[test]
    fn health_labels() {
        assert_eq!(health_label(Health::Connected), "Connected");
        for health in [
            Health::Absent,
            Health::Denied,
            Health::AuthenticationRequired,
            Health::AuthenticationFailed,
            Health::Incompatible,
            Health::Connecting,
            Health::Disconnected,
        ] {
            assert_eq!(health_label(health), crate::panel::health_copy(health));
        }
    }

    #[test]
    fn counts_merge_exactly_the_requested_fields() {
        assert_eq!(summary_counts(&View::default()), (0, 0, 0));
        let view = View {
            known_needs_you: 2,
            known_working: 3,
            unknown: 5,
            stale: 7,
            confirmed_empty: 11,
            ..View::default()
        };
        assert_eq!(summary_counts(&view), (2, 3, 23));
    }

    #[test]
    fn other_known_is_displayed_as_acknowledged() {
        let mut s = session();
        s.summary = Summary::OtherKnown;
        assert_eq!(session_label(&s), "Workspace / Terminal — Acknowledged");
    }

    #[test]
    fn confirmed_empty_is_displayed_as_no_status() {
        let mut s = session();
        s.summary = Summary::ConfirmedEmpty;
        assert_eq!(session_label(&s), "Workspace / Terminal — No Status");
    }

    #[test]
    fn labels_use_only_workspace_terminal_summary_and_known_progress() {
        let mut s = session();
        assert_eq!(session_label(&s), "Workspace / Terminal — Blocked");
        for (value, expected) in [(0.424, "42%"), (0.426, "43%"), (0.0, "0%"), (1.0, "100%")] {
            s.progress = Some(value);
            assert_eq!(
                session_label(&s),
                format!("Workspace / Terminal — Blocked · {expected}")
            );
        }
        s.labels.terminal.clear();
        s.progress = None;
        assert_eq!(session_label(&s), "Workspace / surface-1 — Blocked");
    }

    #[test]
    fn noncurrent_or_disconnected_labels_are_last_known() {
        for coverage in [Coverage::Unknown, Coverage::Stale, Coverage::Current] {
            for health in [Health::Connected, Health::Disconnected] {
                let mut s = session();
                s.coverage = coverage;
                s.health = health;
                s.progress = Some(0.42);
                let stale = coverage != Coverage::Current || health != Health::Connected;
                assert_eq!(
                    session_label(&s),
                    format!(
                        "Workspace / Terminal — Blocked{} · 42%",
                        if stale { " (last known)" } else { "" }
                    )
                );
                let details = session_details(&s);
                assert!(details.contains(if stale {
                    "No current record knowledge (not confirmed empty)."
                } else {
                    "No reported records (confirmed empty)."
                }));
            }
        }
    }

    #[test]
    fn diagnostics_include_every_record_and_metadata() {
        let mut s = session();
        for (id, parent, kind, value) in [
            (RecordId::root(), None, None, None),
            (
                "child".into(),
                Some(RecordId::root()),
                Some("task".into()),
                Some(0.0),
            ),
            (
                "child/nested".into(),
                Some("child".into()),
                None,
                Some(0.42),
            ),
        ] {
            s.records.push(RecordView {
                record: RecordState {
                    reported: Record {
                        id,
                        state: ReportedState::Working,
                        kind,
                        progress: value,
                        updated_seq: 17,
                    },
                    attention: Attention {
                        generation: 3,
                        acknowledged_generation: None,
                    },
                },
                parent,
            });
        }
        let details = session_details(&s);
        for text in [
            "surface surface-1 · Verified(\"incarnation-1\") · Current · Connected",
            "Child states: {Working: 2}; exact route capability: true; replacement safe: false; acknowledgement supported: false",
            "Record (root) — progress: unknown",
            "Record child — progress: 0%",
            "Record child/nested — progress: 42%",
            "(root) · Working · kind unknown · parent none · seq 17 · attention generation 3",
            "child · Working · kind task · parent (root) · seq 17 · attention generation 3",
            "child/nested · Working · kind unknown · parent child · seq 17 · attention generation 3",
        ] {
            assert!(details.contains(text), "missing {text:?} in {details}");
        }
        assert!(!details.contains("confirmed empty"));
        assert!(!details.contains("last known"));
        for (coverage, health) in [
            (Coverage::Stale, Health::Connected),
            (Coverage::Current, Health::Disconnected),
        ] {
            s.coverage = coverage;
            s.health = health;
            let details = session_details(&s);
            assert_eq!(details.matches(" — last known / status unknown").count(), 3);
            assert_eq!(details.matches(" — LAST KNOWN, not current").count(), 3);
        }
    }
}
