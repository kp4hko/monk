use monk_core::*;

fn key() -> TerminalKey {
    TerminalKey {
        runtime: RuntimeKey {
            runtime: "cmux".into(),
            boot: "boot-1".into(),
        },
        surface: "surface-1".into(),
        incarnation: Incarnation::Verified("terminal-1".into()),
    }
}
fn route(name: &str) -> Route {
    Route {
        window: name.into(),
        workspace: name.into(),
        pane: name.into(),
    }
}
fn upsert(core: &mut Core, key: &TerminalKey) {
    core.apply(Update::TopologyUpsert {
        key: key.clone(),
        route: route("location"),
        labels: Labels::default(),
    })
    .unwrap();
}
fn setup() -> (Core, TerminalKey) {
    let mut core = Core::default();
    let key = key();
    core.apply(Update::Runtime {
        key: key.runtime.clone(),
        capabilities: Capabilities::STOCK_CMUX,
    })
    .unwrap();
    core.apply(Update::Health {
        runtime: key.runtime.clone(),
        health: Health::Connected,
    })
    .unwrap();
    upsert(&mut core, &key);
    (core, key)
}
fn record(id: &str, state: ReportedState) -> Record {
    Record {
        id: id.into(),
        state,
        kind: None,
        progress: None,
        updated_seq: 1,
    }
}
fn replace(
    core: &mut Core,
    key: &TerminalKey,
    records: Vec<Record>,
    origin: Origin,
) -> Vec<AttentionTransition> {
    core.apply(Update::ReplaceRecords {
        key: key.clone(),
        records,
        origin,
    })
    .unwrap()
}
fn ack(core: &mut Core, key: &TerminalKey, id: &str) -> Acknowledge {
    let generation = core.terminal(key).unwrap().records[&RecordId::from(id)]
        .attention
        .generation;
    Acknowledge {
        terminal: key.clone(),
        record: id.into(),
        generation,
    }
}

#[test]
fn replacement_is_atomic_removes_omitted_fields_and_subtrees() {
    for count in [0, 1, 32, 33, 256] {
        let (mut core, key) = setup();
        let records = (0..count)
            .map(|i| record(&format!("job/{i}"), ReportedState::Working))
            .collect();
        replace(&mut core, &key, records, Origin::Baseline);
        assert_eq!(core.terminal(&key).unwrap().records.len(), count);
        assert_eq!(core.terminal(&key).unwrap().coverage, Coverage::Current);
    }
    let (mut core, key) = setup();
    let mut root = record("", ReportedState::Working);
    root.progress = Some(0.5);
    replace(
        &mut core,
        &key,
        vec![
            root,
            record("child", ReportedState::Blocked),
            record("child/sub", ReportedState::Error),
        ],
        Origin::Baseline,
    );
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Idle)],
        Origin::Live,
    );
    let terminal = core.terminal(&key).unwrap();
    assert_eq!(terminal.records.len(), 1);
    assert_eq!(terminal.records[&RecordId::root()].reported.progress, None);
    replace(&mut core, &key, vec![], Origin::Live);
    assert_eq!(core.view().sessions[0].summary, Summary::ConfirmedEmpty);
}

#[test]
fn invalid_replacements_do_not_mutate_any_state() {
    let (mut core, key) = setup();
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Idle)],
        Origin::Baseline,
    );
    let mut nan = record("bad", ReportedState::Working);
    nan.progress = Some(f64::NAN);
    let cases = [
        (
            vec![record("a", ReportedState::Idle); 2],
            CoreError::DuplicateRecord,
        ),
        (
            vec![record("a", ReportedState::Idle); 257],
            CoreError::LimitExceeded,
        ),
        (vec![nan], CoreError::InvalidProgress),
    ];
    for (records, error) in cases {
        let before = core.view();
        assert_eq!(
            core.apply(Update::ReplaceRecords {
                key: key.clone(),
                records,
                origin: Origin::Live
            }),
            Err(error)
        );
        assert_eq!(core.view(), before);
    }
}

#[test]
fn projection_priority_and_acknowledgement_are_separate_from_reported_state() {
    use ReportedState::*;
    let cases = [
        (vec![Idle, Blocked], Summary::Blocked, Section::NeedsYou),
        (
            vec![Working, Error, Blocked, Done],
            Summary::Error,
            Section::NeedsYou,
        ),
        (vec![Working, Done], Summary::Done, Section::NeedsYou),
        (vec![Idle, Working], Summary::Working, Section::Working),
        (vec![Idle], Summary::Idle, Section::OtherKnown),
    ];
    for (states, summary, section) in cases {
        let (mut core, key) = setup();
        let records = states
            .into_iter()
            .enumerate()
            .map(|(i, state)| record(if i == 0 { "" } else { ["", "a", "a/b", "z"][i] }, state))
            .collect();
        replace(&mut core, &key, records, Origin::Baseline);
        let view = core.view();
        assert_eq!(
            (view.sessions[0].summary, view.sessions[0].section),
            (summary, section)
        );
        assert_eq!(
            view.known_needs_you,
            usize::from(section == Section::NeedsYou)
        );
    }
    for state in [Blocked, Done, Error] {
        let (mut core, key) = setup();
        replace(&mut core, &key, vec![record("", state)], Origin::Baseline);
        let intent = ack(&mut core, &key, "");
        core.acknowledge(intent).unwrap();
        assert_eq!(
            core.terminal(&key).unwrap().records[&RecordId::root()]
                .reported
                .state,
            state
        );
        assert_eq!(core.view().known_needs_you, usize::from(state == Blocked));
    }
}

#[test]
fn grouping_retains_child_counts_and_indeterminate_progress() {
    let (mut core, key) = setup();
    replace(
        &mut core,
        &key,
        vec![
            record("", ReportedState::Idle),
            record("a", ReportedState::Working),
            record("a/missing/leaf", ReportedState::Blocked),
            record("ab/leaf", ReportedState::Done),
        ],
        Origin::Baseline,
    );
    let view = core.view();
    let session = &view.sessions[0];
    assert_eq!(session.summary, Summary::Blocked);
    assert_eq!(session.progress, None);
    assert_eq!(session.child_state_counts.values().sum::<usize>(), 3);
    assert_eq!(session.child_state_counts[&ReportedState::Blocked], 1);
    assert_eq!(session.records[2].parent, Some("a".into()));
    assert_eq!(session.records[3].parent, Some(RecordId::root()));
}

#[test]
fn health_inventory_and_baselines_are_independent() {
    let (mut core, key) = setup();
    assert_eq!(core.view().unknown, 1);
    assert!(!core.view().all_discovered_current);
    assert_eq!(core.view().known_working, 0);
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Working)],
        Origin::Baseline,
    );
    assert_eq!(core.view().known_working, 1);
    core.apply(Update::Health {
        runtime: key.runtime.clone(),
        health: Health::Disconnected,
    })
    .unwrap();
    let view = core.view();
    assert_eq!(view.stale, 1);
    assert_eq!(view.known_working, 0);
    assert_eq!(view.sessions[0].summary, Summary::Working);
    assert_eq!(view.sessions[0].section, Section::StatusUnknown);
    core.apply(Update::Health {
        runtime: key.runtime.clone(),
        health: Health::Connected,
    })
    .unwrap();
    upsert(&mut core, &key);
    assert_eq!(core.view().stale, 1);
    replace(&mut core, &key, vec![], Origin::Replay);
    assert_eq!(core.view().confirmed_empty, 1);
    assert_eq!(core.view().unknown, 0);
    assert!(core.view().all_discovered_current);
    assert!(!core.view().sources[0].capabilities.complete_snapshot);
    core.apply(Update::Invalidate {
        runtime: key.runtime.clone(),
        surface: None,
    })
    .unwrap();
    assert_eq!(core.view().stale, 1); // Even a confirmed-empty baseline can be stale.
    assert_eq!(core.view().confirmed_empty, 0);
}

#[test]
fn baseline_replay_and_recovery_never_emit_live_transitions() {
    for origin in [Origin::Baseline, Origin::Replay, Origin::Live] {
        let (mut core, key) = setup();
        assert!(
            replace(
                &mut core,
                &key,
                vec![record("", ReportedState::Blocked)],
                origin
            )
            .is_empty()
        );
        // Repeated reports / progress / seq changes are not transitions.
        let mut repeated = record("", ReportedState::Blocked);
        repeated.progress = Some(0.75);
        repeated.updated_seq = u64::MAX;
        assert!(replace(&mut core, &key, vec![repeated], Origin::Live).is_empty());
        let mut changed_kind = record("", ReportedState::Blocked);
        changed_kind.kind = Some("permission".into());
        assert_eq!(
            replace(&mut core, &key, vec![changed_kind], Origin::Live).len(),
            1
        );
        assert!(
            replace(
                &mut core,
                &key,
                vec![record("", ReportedState::Error)],
                Origin::Replay
            )
            .is_empty()
        );
        core.apply(Update::Invalidate {
            runtime: key.runtime.clone(),
            surface: Some(key.surface.clone()),
        })
        .unwrap();
        assert!(
            replace(
                &mut core,
                &key,
                vec![record("", ReportedState::Done)],
                Origin::Live
            )
            .is_empty()
        );
        replace(
            &mut core,
            &key,
            vec![record("", ReportedState::Working)],
            Origin::Live,
        );
        assert_eq!(
            replace(
                &mut core,
                &key,
                vec![record("", ReportedState::Done)],
                Origin::Live
            )
            .len(),
            1
        );
    }
}

#[test]
fn acknowledgement_is_generation_scoped_and_recovery_does_not_assume_continuity() {
    let (mut core, key) = setup();
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Error)],
        Origin::Baseline,
    );
    let old = ack(&mut core, &key, "");
    core.acknowledge(old.clone()).unwrap();
    assert_eq!(core.view().known_needs_you, 0);
    assert!(
        replace(
            &mut core,
            &key,
            vec![record("", ReportedState::Error)],
            Origin::Live
        )
        .is_empty()
    );
    assert_eq!(core.view().known_needs_you, 0);
    core.apply(Update::Invalidate {
        runtime: key.runtime.clone(),
        surface: None,
    })
    .unwrap();
    assert_eq!(
        core.acknowledge(old.clone()),
        Err(CoreError::BaselineNotCurrent)
    );
    assert!(
        replace(
            &mut core,
            &key,
            vec![record("", ReportedState::Error)],
            Origin::Replay
        )
        .is_empty()
    );
    assert_eq!(core.view().known_needs_you, 1); // May have left/re-entered error during loss.
    assert_eq!(core.acknowledge(old), Err(CoreError::GenerationMismatch));
    let removed = ack(&mut core, &key, "");
    replace(&mut core, &key, vec![], Origin::Live);
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Error)],
        Origin::Live,
    );
    assert_eq!(
        core.acknowledge(removed),
        Err(CoreError::GenerationMismatch)
    );
}

#[test]
fn moves_preserve_identity_but_closure_replacement_and_restart_isolate_it() {
    let (mut core, key) = setup();
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Error)],
        Origin::Baseline,
    );
    let intent = ack(&mut core, &key, "");
    core.acknowledge(intent.clone()).unwrap();
    core.apply(Update::TopologyUpsert {
        key: key.clone(),
        route: route("moved"),
        labels: Labels {
            terminal: "new label".into(),
            ..Labels::default()
        },
    })
    .unwrap();
    let focus = FocusIntent {
        terminal: key.clone(),
    };
    assert_eq!(core.resolve_focus(&focus).unwrap().route, route("moved"));
    assert_eq!(core.view().known_needs_you, 0);
    assert_eq!(core.view().sessions.len(), 1);
    let mut replacement = key.clone();
    replacement.incarnation = Incarnation::Verified("terminal-2".into());
    upsert(&mut core, &replacement);
    assert!(core.terminal(&replacement).unwrap().records.is_empty());
    assert_eq!(
        core.resolve_focus(&focus),
        Err(CoreError::TerminalUnavailable)
    );
    assert_eq!(
        core.acknowledge(intent.clone()),
        Err(CoreError::TerminalUnavailable)
    );
    replace(
        &mut core,
        &replacement,
        vec![record("", ReportedState::Error)],
        Origin::Live,
    );
    assert_eq!(core.view().known_needs_you, 1);
    core.apply(Update::TopologyRemove {
        key: replacement.clone(),
    })
    .unwrap();
    assert_eq!(
        core.resolve_focus(&FocusIntent {
            terminal: replacement
        }),
        Err(CoreError::TerminalUnavailable)
    );
    let mut restarted = key.clone();
    restarted.runtime.boot = "boot-2".into();
    core.apply(Update::Runtime {
        key: restarted.runtime.clone(),
        capabilities: Capabilities::STOCK_CMUX,
    })
    .unwrap();
    upsert(&mut core, &restarted);
    assert!(core.terminal(&restarted).unwrap().records.is_empty());
    assert_eq!(core.acknowledge(intent), Err(CoreError::RuntimeUnavailable));
    assert!(
        core.apply(Update::ReplaceRecords {
            key,
            records: vec![],
            origin: Origin::Replay
        })
        .is_err()
    );
}

#[test]
fn identical_labels_records_and_panes_do_not_merge_sessions() {
    let (mut core, key) = setup();
    let mut other = key.clone();
    other.surface = "surface-2".into();
    upsert(&mut core, &other);
    for key in [&key, &other] {
        replace(
            &mut core,
            key,
            vec![
                record("", ReportedState::Error),
                record("child", ReportedState::Blocked),
            ],
            Origin::Baseline,
        );
    }
    let intent = ack(&mut core, &key, "");
    core.acknowledge(intent).unwrap();
    assert!(
        core.terminal(&other).unwrap().records[&RecordId::root()]
            .attention
            .unacknowledged()
    );
    assert_eq!(core.view().sessions.len(), 2);
    assert_eq!(core.view().known_needs_you, 2); // Sessions, not four records.
    core.resolve_focus(&FocusIntent {
        terminal: other.clone(),
    })
    .unwrap();
    assert!(
        core.terminal(&other).unwrap().records[&RecordId::from("child")]
            .attention
            .unacknowledged()
    );
}

#[test]
fn unsupported_incarnation_is_visible_and_cannot_retain_acknowledgements() {
    let (mut core, mut key) = setup();
    key.incarnation = Incarnation::Unverified;
    upsert(&mut core, &key);
    replace(
        &mut core,
        &key,
        vec![record("", ReportedState::Done)],
        Origin::Baseline,
    );
    let intent = ack(&mut core, &key, "");
    assert_eq!(
        core.acknowledge(intent),
        Err(CoreError::IncarnationUnverified)
    );
    let view = core.view();
    assert!(!view.sessions[0].acknowledgement_supported);
    assert!(!view.sessions[0].replacement_safe_focus);
    // UUID routing remains available for the explicitly limited preview.
    assert_eq!(
        core.resolve_focus(&FocusIntent {
            terminal: key.clone()
        })
        .unwrap()
        .terminal,
        key
    );
}

#[test]
fn disconnected_snapshot_is_stale_and_source_failures_remain_visible_without_inventory() {
    for health in [
        Health::Absent,
        Health::Denied,
        Health::AuthenticationRequired,
        Health::AuthenticationFailed,
        Health::Incompatible,
        Health::Connecting,
        Health::Disconnected,
    ] {
        let (mut core, key) = setup();
        core.apply(Update::Health {
            runtime: key.runtime.clone(),
            health,
        })
        .unwrap();
        replace(
            &mut core,
            &key,
            vec![record("", ReportedState::Done)],
            Origin::Replay,
        );
        let intent = ack(&mut core, &key, "");
        assert_eq!(core.acknowledge(intent), Err(CoreError::BaselineNotCurrent));
        assert_eq!(core.view().stale, 1);
        assert_eq!(core.view().known_needs_you, 0);
        core.apply(Update::TopologyRemove { key }).unwrap();
        assert_eq!(core.view().sources[0].health, health);
        assert!(!core.view().all_discovered_current);
    }
}

#[test]
fn capability_changes_do_not_establish_baselines_or_allow_unsupported_focus() {
    let (mut core, key) = setup();
    let capabilities = Capabilities {
        complete_snapshot: true,
        ..Capabilities::default()
    };
    core.apply(Update::Runtime {
        key: key.runtime.clone(),
        capabilities,
    })
    .unwrap();
    assert_eq!(core.view().unknown, 1);
    assert_eq!(
        core.resolve_focus(&FocusIntent { terminal: key }),
        Err(CoreError::FocusUnsupported)
    );
    assert!(core.view().sources[0].capabilities.complete_snapshot);
}
