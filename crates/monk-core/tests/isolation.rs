use monk_core::*;

fn terminal(runtime: &str) -> TerminalKey {
    TerminalKey {
        runtime: RuntimeKey {
            runtime: runtime.into(),
            boot: "boot".into(),
        },
        surface: "shared-surface-id".into(),
        incarnation: Incarnation::Verified("incarnation".into()),
    }
}
fn register(core: &mut Core, key: &TerminalKey, capabilities: Capabilities) {
    core.apply(Update::Runtime {
        key: key.runtime.clone(),
        capabilities,
    })
    .unwrap();
    core.apply(Update::Health {
        runtime: key.runtime.clone(),
        health: Health::Connected,
    })
    .unwrap();
    core.apply(Update::TopologyUpsert {
        key: key.clone(),
        route: Route {
            window: "w".into(),
            workspace: "ws".into(),
            pane: "p".into(),
        },
        labels: Labels::default(),
    })
    .unwrap();
}
fn error(core: &mut Core, key: &TerminalKey) {
    core.apply(Update::ReplaceRecords {
        key: key.clone(),
        records: vec![Record {
            id: RecordId::root(),
            state: ReportedState::Error,
            kind: None,
            progress: None,
            updated_seq: 42,
        }],
        origin: Origin::Baseline,
    })
    .unwrap();
}

#[test]
fn a_complete_runtime_cannot_hide_unknown_coverage_in_another_runtime() {
    let mut core = Core::default();
    let cmux = terminal("cmux");
    let complete = terminal("snapshot-capable-test-adapter");
    register(&mut core, &cmux, Capabilities::STOCK_CMUX);
    register(
        &mut core,
        &complete,
        Capabilities {
            complete_snapshot: true,
            ..Capabilities::default()
        },
    );
    error(&mut core, &complete);
    let view = core.view();
    assert_eq!(view.sessions.len(), 2);
    assert_eq!(view.unknown, 1);
    assert_eq!(view.known_needs_you, 1);
    assert!(!view.all_discovered_current);
    assert_eq!(core.terminal(&cmux).unwrap().coverage, Coverage::Unknown);
}

#[test]
fn same_boot_registration_preserves_ack_but_closure_recreation_does_not() {
    let mut core = Core::default();
    let key = terminal("test");
    register(&mut core, &key, Capabilities::STOCK_CMUX);
    error(&mut core, &key);
    let old = Acknowledge {
        terminal: key.clone(),
        record: RecordId::root(),
        generation: core.terminal(&key).unwrap().records[&RecordId::root()]
            .attention
            .generation,
    };
    core.acknowledge(old.clone()).unwrap();
    register(&mut core, &key, Capabilities::STOCK_CMUX);
    assert_eq!(core.view().known_needs_you, 0);
    core.apply(Update::TopologyRemove { key: key.clone() })
        .unwrap();
    // Even accidental reuse of the full key cannot reuse a generation token.
    register(&mut core, &key, Capabilities::STOCK_CMUX);
    error(&mut core, &key);
    assert_eq!(core.acknowledge(old), Err(CoreError::GenerationMismatch));
    assert_eq!(core.view().known_needs_you, 1);
}
