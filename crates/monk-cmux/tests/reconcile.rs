#![cfg(unix)]
use monk_cmux::{Error, reconcile, stream, topology};
use monk_core::{Coverage, RuntimeId};
use reconcile::{Limits, Reconciler};
use serde_json::json;
use std::time::Duration;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
fn ack(after: Option<u64>, latest: u64, replay: u64) -> stream::Ack {
    serde_json::from_value(json!({"protocol":"cmux-events", "version":1,
        "boot_id":id(1), "subscription_id":id(2), "heartbeat_interval_seconds":1,
        "replay_count":replay, "resume":{"after_seq":after,
        "requested_after_seq":after.unwrap_or(latest), "oldest_seq":1,
        "latest_seq":latest,"next_seq":latest+1,"gap":false,"restore_gap":false},
        "filters":{"names":stream::EVENT_NAMES,"categories":[]}}))
    .unwrap()
}
fn surface(n: u128) -> topology::TerminalSurface {
    topology::TerminalSurface {
        id: id(n),
        route: topology::Route {
            window_id: id(3),
            workspace_id: id(4),
            pane_id: id(5),
        },
        labels: Default::default(),
    }
}
fn status(seq: u64, surface: u128, snapshot: u128, total: u64, index: u64) -> stream::Event {
    let records: Vec<_> = (index * 32..total.min((index + 1) * 32))
        .map(|n| {
            json!({
        "id":n.to_string(),"state":"working","kind":"job","progress":75,"updated_seq":9})
        })
        .collect();
    serde_json::from_value(json!({"boot_id":id(1),"seq":seq,"name":"program_status.changed",
        "category":"terminal","source":"terminal.program_status","surface_id":id(surface),
        "workspace_id":id(4),"window_id":null,"pane_id":null,
        "payload":{"event":"report","id":null,"record":null,"records":records,
            "records_total":total,"snapshot_id":id(snapshot),"snapshot_count":total.div_ceil(32).max(1),"snapshot_index":index}})).unwrap()
}
fn lifecycle(seq: u64) -> stream::Event {
    let mut e = status(seq, 10, 100, 0, 0);
    e.name = "surface.moved".into();
    e
}
fn setup(limits: Limits) -> Reconciler {
    let mut r = Reconciler::new(RuntimeId::from("test"), limits);
    r.on_ack(&ack(None, 0, 0)).unwrap();
    r.reconcile_topology(vec![surface(10), surface(11)])
        .unwrap();
    r
}
fn terminal(r: &Reconciler, n: u128) -> &monk_core::Terminal {
    &r.core().runtimes()[&RuntimeId::from("test")].terminals
        [&monk_core::SurfaceId(id(n).to_string())]
}
#[test]
fn same_boot_quiet_resume_restores_only_known_baselines_without_attention() {
    for total in [0, 1] {
        let mut r = setup(Limits::default());
        let mut e = status(1, 10, 100, total, 0);
        if total == 1 {
            e.payload["records"][0]["state"] = json!("blocked");
        }
        r.ingest(e, Duration::ZERO).unwrap();
        let records = terminal(&r, 10).records.clone();
        r.disconnect(Error::Disconnected);
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        r.on_ack(&ack(Some(1), 1, 0)).unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
        assert_eq!(
            terminal(&r, 10)
                .records
                .values()
                .map(|r| &r.reported)
                .collect::<Vec<_>>(),
            records.values().map(|r| &r.reported).collect::<Vec<_>>()
        );
        // Replay can refresh core attention generations, but must not be a live
        // transition (the restoration uses Origin::Replay).
        assert_eq!(terminal(&r, 11).coverage, Coverage::Unknown);
    }
}

#[test]
fn filtered_replay_tail_advances_only_after_applied_barriers() {
    for replay_count in [0, 1] {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 0, 0), Duration::ZERO).unwrap();
        r.disconnect(Error::Disconnected);
        r.on_ack(&ack(Some(1), 100, replay_count)).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        if replay_count == 1 {
            assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
            r.ingest(status(50, 11, 101, 0, 0), Duration::ZERO).unwrap();
        }
        assert_eq!(r.committed_cursor(), Some(100));
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    }
}

#[test]
fn quiet_baseline_waits_for_replay_and_all_barriers() {
    for topology_first in [false, true] {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
        r.disconnect(Error::Disconnected);
        r.on_ack(&ack(Some(1), 4, 3)).unwrap();
        if topology_first {
            r.reconcile_topology(vec![surface(10), surface(11)])
                .unwrap();
        }
        r.ingest(status(2, 11, 101, 33, 0), Duration::ZERO).unwrap();
        r.ingest(lifecycle(3), Duration::ZERO).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        // Replay is complete but the multipart snapshot and applied prefix are not.
        r.ingest(lifecycle(4), Duration::ZERO).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        assert_eq!(r.committed_cursor(), Some(1));
        r.ingest(status(5, 11, 101, 33, 1), Duration::ZERO).unwrap();
        assert_eq!(r.committed_cursor(), Some(5));
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    }
}

#[test]
fn completed_replay_restores_quiet_baseline_after_topology() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    r.disconnect(Error::Disconnected);
    r.on_ack(&ack(Some(1), 3, 2)).unwrap();
    r.ingest(lifecycle(2), Duration::ZERO).unwrap();
    r.ingest(status(3, 11, 101, 0, 0), Duration::ZERO).unwrap();
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    r.reconcile_topology(vec![surface(10), surface(11)])
        .unwrap();
    assert_eq!(r.committed_cursor(), Some(3));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    assert_eq!(terminal(&r, 11).coverage, Coverage::Current);
}

#[test]
fn unsafe_resume_cannot_make_historically_stale_baseline_restorable() {
    for restore_gap in [false, true] {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
        r.disconnect(Error::Disconnected);
        let mut a = ack(Some(1), 1, 0);
        a.resume.gap = !restore_gap;
        a.resume.restore_gap = restore_gap;
        r.on_ack(&a).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        r.disconnect(Error::Disconnected);
        r.on_ack(&ack(Some(1), 1, 0)).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    }
}

#[test]
fn transport_loss_requires_replay_to_cover_pre_disconnect_applied_work() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    r.ingest(status(2, 11, 101, 33, 0), Duration::ZERO).unwrap();
    r.ingest(status(3, 10, 102, 0, 0), Duration::ZERO).unwrap();
    r.disconnect(Error::Disconnected);
    r.on_ack(&ack(Some(1), 1, 0)).unwrap();
    r.reconcile_topology(vec![surface(10), surface(11)])
        .unwrap();
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    // Repeated disconnect must not forget the applied high-water mark.
    r.disconnect(Error::Disconnected);
    r.on_ack(&ack(Some(1), 4, 3)).unwrap();
    r.ingest(status(2, 11, 101, 33, 0), Duration::from_secs(30))
        .unwrap();
    r.ingest(status(3, 10, 102, 0, 0), Duration::from_secs(30))
        .unwrap();
    r.ingest(status(4, 11, 101, 33, 1), Duration::from_secs(30))
        .unwrap();
    r.reconcile_topology(vec![surface(10), surface(11)])
        .unwrap();
    assert_eq!(r.committed_cursor(), Some(4));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    assert!(terminal(&r, 10).records.is_empty());
}

#[test]
fn truncated_lifecycle_is_loss_before_topology_can_resolve_it() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    let mut e = lifecycle(2);
    e.payload_truncated = true;
    assert_eq!(r.ingest(e, Duration::ZERO), Err(Error::SynchronizationLost));
    assert_eq!(
        Error::SynchronizationLost.health(),
        monk_core::Health::Disconnected
    );
    assert_eq!(r.committed_cursor(), Some(1));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    assert_eq!(
        r.reconcile_topology(vec![surface(10)]),
        Err(Error::Disconnected)
    );
}

#[test]
fn acknowledgement_and_topology_schema_errors_remain_incompatible() {
    let mut r = setup(Limits::default());
    let mut invalid_ack = ack(Some(0), 0, 0);
    invalid_ack.version = 2;
    assert_eq!(r.on_ack(&invalid_ack), Err(Error::Incompatible));

    let mut r = setup(Limits::default());
    let invalid_surface = surface(10);
    assert_eq!(
        r.reconcile_topology(vec![invalid_surface.clone(), invalid_surface]),
        Err(Error::Incompatible)
    );
    assert_eq!(
        Error::Incompatible.health(),
        monk_core::Health::Incompatible
    );
}

#[test]
fn truncated_status_discards_replay_and_requires_subsequent_live_baseline() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    let mut event = status(2, 10, 101, 0, 0);
    event.payload_truncated = true;
    assert_eq!(
        r.ingest(event, Duration::ZERO),
        Err(Error::SynchronizationLost)
    );
    assert_eq!(r.committed_cursor(), Some(1));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    assert_eq!(terminal(&r, 10).records.len(), 1);
    assert_eq!(
        r.ingest(status(2, 10, 101, 0, 0), Duration::ZERO),
        Err(Error::Disconnected)
    );
    r.on_ack(&ack(Some(1), 2, 1)).unwrap();
    r.ingest(status(2, 10, 101, 0, 0), Duration::ZERO).unwrap();
    r.reconcile_topology(vec![surface(10)]).unwrap();
    assert_eq!(r.committed_cursor(), Some(2));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    assert_eq!(terminal(&r, 10).records.len(), 1);
    r.ingest(status(3, 10, 102, 0, 0), Duration::ZERO).unwrap();
    assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    assert!(terminal(&r, 10).records.is_empty());
}

#[test]
fn poisoned_replay_is_discarded_after_loss_overflow_or_timeout() {
    for mode in 0..5 {
        let mut r = setup(Limits {
            max_assemblies: if mode == 2 { 1 } else { 256 },
            ..Limits::default()
        });
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
        r.ingest(status(2, 11, 101, 33, 0), Duration::ZERO).unwrap();
        let mut poison = status(3, 11, 101, 33, 1);
        let error = match mode {
            0 => {
                poison.payload_truncated = true;
                r.ingest(poison.clone(), Duration::ZERO).unwrap_err()
            }
            1 => {
                poison.payload["snapshot_id"] = json!(id(999));
                r.ingest(poison.clone(), Duration::ZERO).unwrap_err()
            }
            2 => {
                poison = status(3, 10, 102, 33, 0);
                r.ingest(poison.clone(), Duration::ZERO).unwrap_err()
            }
            3 => r.expire(Duration::from_secs(30)).unwrap_err(),
            _ => {
                // Heartbeat timeout is conservatively unsafe even without pending work.
                r.reconcile_topology(vec![surface(10)]).unwrap();
                r.disconnect(Error::Timeout);
                Error::Timeout
            }
        };
        assert_eq!(
            error,
            match mode {
                0 | 1 => Error::SynchronizationLost,
                2 => Error::Oversized,
                _ => Error::Timeout,
            }
        );
        let committed = r.committed_cursor();
        // The worker disconnects again after an ingestion failure. Neither that
        // nor a rejected ack may erase the rebaseline requirement.
        r.disconnect(Error::Disconnected);
        let mut pending = ack(committed, 3, 2);
        pending.resume.restore_pending = true;
        assert_eq!(r.on_ack(&pending), Err(Error::Disconnected));
        r.on_ack(&ack(committed, 3, 2)).unwrap();
        assert_eq!(r.committed_cursor(), Some(3));
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        r.ingest(status(2, 11, 101, 33, 0), Duration::from_secs(30))
            .unwrap();
        r.ingest(poison, Duration::from_secs(30)).unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        assert_eq!(terminal(&r, 10).records.len(), 1);
        assert_eq!(terminal(&r, 11).coverage, Coverage::Unknown);
        // Nor can a later quiet transport reconnect resurrect the invalidated baseline.
        r.disconnect(Error::Disconnected);
        r.on_ack(&ack(Some(3), 3, 0)).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        r.ingest(status(4, 10, 103, 33, 0), Duration::from_secs(30))
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
        r.ingest(status(5, 10, 103, 33, 1), Duration::from_secs(30))
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
        assert_eq!(r.committed_cursor(), Some(5));
        // Successful ack initialization cleared the flag: a new valid baseline
        // remains eligible for ordinary transport-only quiet restoration.
        r.disconnect(Error::Disconnected);
        r.on_ack(&ack(Some(5), 5, 0)).unwrap();
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    }
}

#[test]
fn inclusive_snapshot_sizes_and_normalization() {
    for total in [0u64, 1, 32, 33, 256] {
        let mut r = setup(Limits::default());
        let count = total.div_ceil(32).max(1);
        for index in 0..count {
            r.ingest(status(index + 1, 10, 100, total, index), Duration::ZERO)
                .unwrap();
            if index + 1 < count {
                assert_eq!(r.committed_cursor(), Some(0));
                assert_eq!(terminal(&r, 10).coverage, Coverage::Unknown);
            }
        }
        assert_eq!(r.committed_cursor(), Some(count));
        assert_eq!(terminal(&r, 10).records.len(), total as usize);
        for record in terminal(&r, 10).records.values() {
            assert_eq!(record.reported.progress, Some(0.75));
        }
    }
}
#[test]
fn interruption_at_every_boundary_replays_from_committed_prefix() {
    for boundary in 0..=16 {
        let mut r = setup(Limits::default());
        let mut events = Vec::new();
        for chunk in 0..8 {
            events.push(status(chunk * 2 + 1, 10, 100, 256, chunk));
            events.push(status(chunk * 2 + 2, 11, 200 + chunk as u128, 1, 0));
        }
        for e in events.iter().take(boundary).cloned() {
            r.ingest(e, Duration::ZERO).unwrap();
        }
        let committed = r.committed_cursor().unwrap();
        assert_eq!(committed, if boundary >= 15 { boundary as u64 } else { 0 });
        r.disconnect(Error::Disconnected);
        if boundary > 0 {
            assert_ne!(terminal(&r, 11).coverage, Coverage::Current);
        }
        r.on_ack(&ack(Some(committed), 16, 16 - committed)).unwrap();
        for e in events.into_iter().filter(|e| e.seq > committed) {
            r.ingest(e, Duration::ZERO).unwrap();
        }
        r.reconcile_topology(vec![surface(10), surface(11)])
            .unwrap();
        assert_eq!(r.committed_cursor(), Some(16));
        assert_eq!(terminal(&r, 10).records.len(), 256);
    }
}
#[test]
fn bootstrap_unknowns_lifecycle_and_moves_wait_for_quiet_inventory() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    r.ingest(lifecycle(2), Duration::ZERO).unwrap();
    let generation = r.topology_generation();
    r.ingest(status(3, 12, 101, 1, 0), Duration::ZERO).unwrap();
    assert!(r.topology_generation() > generation);
    assert_eq!(r.committed_cursor(), Some(1));
    let mut moved = surface(10);
    moved.route.workspace_id = id(99);
    r.reconcile_topology(vec![moved.clone(), surface(12)])
        .unwrap();
    assert!(!r.needs_topology());
    assert_eq!(r.committed_cursor(), Some(3));
    assert_eq!(terminal(&r, 10).records.len(), 1);
    assert_eq!(terminal(&r, 10).route.workspace.0, id(99).to_string());
    assert_eq!(terminal(&r, 12).records.len(), 1);
    assert_eq!(
        r.core().runtimes()[&RuntimeId::from("test")]
            .terminals
            .len(),
        2
    );
    let mut removed = status(4, 10, 102, 0, 0);
    removed.payload["event"] = json!("removed");
    r.ingest(removed, Duration::ZERO).unwrap();
    assert_eq!(terminal(&r, 10).records.len(), 1);
    assert_eq!(r.committed_cursor(), Some(3));
    r.reconcile_topology(vec![moved, surface(12)]).unwrap();
    assert_eq!(terminal(&r, 10).records.len(), 1);
    assert_eq!(r.committed_cursor(), Some(4));
}
#[test]
fn loss_expiry_and_overflow_never_commit_partial_work() {
    for mode in 0..4 {
        let mut limits = Limits::default();
        if mode == 1 {
            limits.max_pending_events = 1;
        }
        if mode == 2 {
            limits.max_assemblies = 1;
        }
        let mut r = setup(limits);
        r.ingest(status(1, 11, 99, 1, 0), Duration::ZERO).unwrap();
        r.ingest(status(2, 10, 100, 33, 0), Duration::ZERO).unwrap();
        let result = match mode {
            0 => r.expire(Duration::from_secs(30)),
            1 => r.ingest(status(3, 11, 101, 1, 0), Duration::ZERO),
            2 => r.ingest(status(3, 11, 101, 33, 0), Duration::ZERO),
            _ => {
                let mut e = status(3, 10, 100, 33, 1);
                e.payload_truncated = true;
                r.ingest(e, Duration::ZERO)
            }
        };
        assert_eq!(
            result,
            Err(match mode {
                0 => Error::Timeout,
                1 | 2 => Error::Oversized,
                _ => Error::SynchronizationLost,
            })
        );
        assert_eq!(r.committed_cursor(), Some(1));
        assert_eq!(terminal(&r, 11).coverage, Coverage::Stale);
        assert!(matches!(
            r.ingest(status(4, 10, 100, 33, 1), Duration::ZERO),
            Err(Error::Disconnected)
        ));
    }
}
#[test]
fn malformed_direct_ingest_is_loss() {
    for field in [
        "snapshot_index",
        "snapshot_count",
        "records_total",
        "snapshot_id",
        "records",
        "event",
    ] {
        let mut r = setup(Limits::default());
        let mut e = status(1, 10, 100, 1, 0);
        e.payload[field] = match field {
            "snapshot_id" => json!(Uuid::nil()),
            "records" => json!([]),
            "event" => json!("unexpected"),
            _ => json!(999),
        };
        assert_eq!(r.ingest(e, Duration::ZERO), Err(Error::SynchronizationLost));
        assert_eq!(r.committed_cursor(), Some(0));
    }
    for mutation in 0..6 {
        let mut r = setup(Limits::default());
        let mut e = status(1, 10, 100, 33, 0);
        match mutation {
            0 => e.payload["records"][0]["progress"] = json!(101),
            1 => e.payload["records"][1]["id"] = json!("0"),
            2 => e.payload["records"][0]["state"] = json!("unknown"),
            3 => e.workspace_id = None,
            _ => {}
        }
        if mutation < 4 {
            assert_eq!(r.ingest(e, Duration::ZERO), Err(Error::SynchronizationLost));
        } else {
            r.ingest(e, Duration::ZERO).unwrap();
            let mut next = status(2, 10, 100, 33, 1);
            if mutation == 4 {
                next.payload["records"][0]["id"] = json!("0");
            } else {
                next.workspace_id = Some(id(999));
            }
            assert_eq!(
                r.ingest(next, Duration::ZERO),
                Err(Error::SynchronizationLost)
            );
        }
        assert_eq!(r.committed_cursor(), Some(0));
    }
}
#[test]
fn gap_and_boot_changes_ignore_all_replay_and_require_new_baseline() {
    for changed in [false, true] {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
        r.disconnect(Error::Disconnected);
        let mut a = ack(Some(1), 3, 2);
        if changed {
            a.boot_id = id(9);
        } else {
            a.resume.gap = true;
        }
        r.on_ack(&a).unwrap();
        assert_eq!(r.committed_cursor(), Some(3));
        r.ingest(status(2, 10, 101, 0, 0), Duration::ZERO).unwrap();
        let mut replay = status(3, 10, 102, 0, 0);
        replay.boot_id = a.boot_id;
        r.ingest(replay, Duration::ZERO).unwrap();
        r.reconcile_topology(vec![surface(10)]).unwrap();
        assert_ne!(terminal(&r, 10).coverage, Coverage::Current);
        if changed {
            assert!(terminal(&r, 10).records.is_empty());
        } else {
            assert_eq!(terminal(&r, 10).records.len(), 1);
        }
        let mut live = status(4, 10, 103, 1, 0);
        live.boot_id = a.boot_id;
        r.ingest(live, Duration::ZERO).unwrap();
        assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
        assert_eq!(r.boot(), Some(a.boot_id));
    }
}
#[test]
fn unknown_status_timeout_and_confirmed_closure_are_bounded() {
    let mut r = setup(Limits::default());
    r.ingest(status(1, 12, 100, 33, 0), Duration::ZERO).unwrap();
    r.ingest(status(2, 13, 101, 1, 0), Duration::ZERO).unwrap();
    assert_eq!(r.committed_cursor(), Some(0));
    // Neither identity is in the authoritative quiet inventory. Even a
    // partial snapshot cannot resurrect a confirmed absent terminal.
    r.reconcile_topology(vec![surface(10)]).unwrap();
    assert_eq!(r.committed_cursor(), Some(2));
    assert_eq!(
        r.core().runtimes()[&RuntimeId::from("test")]
            .terminals
            .len(),
        1
    );
    r.ingest(status(3, 14, 102, 1, 0), Duration::ZERO).unwrap();
    assert_eq!(r.expire(Duration::from_secs(30)), Err(Error::Timeout));
    assert_eq!(r.committed_cursor(), Some(2));
}

#[test]
fn payload_inventory_and_waiting_queue_limits_are_enforced() {
    let mut r = setup(Limits {
        max_payload_bytes: 1,
        ..Limits::default()
    });
    assert_eq!(
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO),
        Err(Error::Oversized)
    );
    assert_eq!(r.committed_cursor(), Some(0));

    let mut r = setup(Limits {
        max_pending_events: 1,
        ..Limits::default()
    });
    r.ingest(status(1, 12, 100, 1, 0), Duration::ZERO).unwrap();
    assert_eq!(
        r.ingest(status(2, 13, 101, 1, 0), Duration::ZERO),
        Err(Error::Oversized)
    );
    assert_eq!(r.committed_cursor(), Some(0));

    let mut r = setup(Limits {
        max_surfaces: 2,
        ..Limits::default()
    });
    assert_eq!(
        r.reconcile_topology(vec![surface(10), surface(11), surface(12)]),
        Err(Error::Oversized)
    );
    assert_eq!(
        r.core().runtimes()[&RuntimeId::from("test")]
            .terminals
            .len(),
        2
    );
}

#[test]
fn legacy_boot_replay_does_not_create_baselines() {
    let mut r = setup(Limits::default());
    r.disconnect(Error::Disconnected);
    r.on_ack(&ack(Some(0), 1, 1)).unwrap();
    let mut legacy = status(1, 10, 100, 1, 0);
    legacy.boot_id = id(999);
    r.ingest(legacy, Duration::ZERO).unwrap();
    assert_eq!(r.committed_cursor(), Some(1));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Unknown);
    assert!(terminal(&r, 10).records.is_empty());
}

#[test]
fn pinned_status_wire_null_route_metadata_uses_inventory() {
    // CmuxEventPublishing.swift at SOURCE_REVISION passes workspaceId and
    // surfaceId only. The event bus serializes window_id/pane_id as null.
    let mut r = setup(Limits::default());
    let event = status(1, 10, 100, 33, 0);
    assert_eq!(event.window_id, None);
    assert_eq!(event.pane_id, None);
    r.ingest(event, Duration::ZERO).unwrap();
    assert!(!r.needs_topology());
    r.ingest(status(2, 10, 100, 33, 1), Duration::ZERO).unwrap();
    assert_eq!(r.committed_cursor(), Some(2));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
    assert_eq!(terminal(&r, 10).route.window.0, id(3).to_string());
    assert_eq!(terminal(&r, 10).records.len(), 33);
}

#[test]
fn supplied_metadata_mismatch_waits_for_topology_and_preserves_move() {
    for field in 0..3 {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
        let mut adopted = status(2, 10, 101, 0, 0);
        adopted.payload["event"] = json!("adopted");
        let mut moved = surface(10);
        match field {
            0 => {
                adopted.workspace_id = Some(id(99));
                moved.route.workspace_id = id(99);
            }
            1 => {
                adopted.window_id = Some(id(99));
                moved.route.window_id = id(99);
            }
            _ => {
                adopted.pane_id = Some(id(99));
                moved.route.pane_id = id(99);
            }
        }
        r.ingest(adopted, Duration::ZERO).unwrap();
        assert!(r.needs_topology());
        assert_eq!(r.committed_cursor(), Some(1));
        assert_eq!(terminal(&r, 10).records.len(), 1);
        r.reconcile_topology(vec![moved.clone()]).unwrap();
        assert_eq!(r.committed_cursor(), Some(2));
        assert!(terminal(&r, 10).records.is_empty());
        assert_eq!(
            terminal(&r, 10).route.workspace.0,
            moved.route.workspace_id.to_string()
        );
        assert_eq!(
            terminal(&r, 10).route.window.0,
            moved.route.window_id.to_string()
        );
    }
}

#[test]
fn chunks_require_identical_optional_metadata() {
    for field in 0..2 {
        let mut r = setup(Limits::default());
        r.ingest(status(1, 10, 100, 33, 0), Duration::ZERO).unwrap();
        let mut next = status(2, 10, 100, 33, 1);
        if field == 0 {
            next.window_id = Some(id(3));
        } else {
            next.pane_id = Some(id(5));
        }
        assert_eq!(
            r.ingest(next, Duration::ZERO),
            Err(Error::SynchronizationLost)
        );
        assert_eq!(r.committed_cursor(), Some(0));
    }
}

#[test]
fn restore_pending_ack_is_retryable_without_changing_boot_or_cursor() {
    let mut fresh = Reconciler::new(RuntimeId::from("test"), Limits::default());
    let mut pending = ack(None, 0, 0);
    pending.resume.gap = true;
    pending.resume.restore_pending = true;
    assert_eq!(fresh.on_ack(&pending), Err(Error::Disconnected));
    assert_eq!(fresh.boot(), None);
    assert_eq!(fresh.committed_cursor(), None);
    assert!(fresh.core().runtimes().is_empty());
    // Even current-boot history queued after replay_count=0 cannot become Live.
    assert_eq!(
        fresh.ingest(status(1, 10, 100, 1, 0), Duration::ZERO),
        Err(Error::Disconnected)
    );

    let mut r = setup(Limits::default());
    r.ingest(status(1, 10, 100, 1, 0), Duration::ZERO).unwrap();
    let mut pending = ack(Some(1), 0, 0);
    pending.boot_id = id(99);
    pending.resume.gap = true;
    pending.resume.restore_pending = true;
    assert_eq!(r.on_ack(&pending), Err(Error::Disconnected));
    assert_eq!(r.boot(), Some(id(1)));
    assert_eq!(r.committed_cursor(), Some(1));
    assert_eq!(terminal(&r, 10).coverage, Coverage::Stale);
    assert_eq!(
        r.ingest(status(2, 10, 101, 0, 0), Duration::ZERO),
        Err(Error::Disconnected)
    );
    assert_eq!(terminal(&r, 10).records.len(), 1);
    // A subsequent non-pending ack (after worker backoff) can resume safely.
    r.on_ack(&ack(Some(1), 2, 1)).unwrap();
    r.ingest(status(2, 10, 101, 1, 0), Duration::ZERO).unwrap();
    r.reconcile_topology(vec![surface(10)]).unwrap();
    assert_eq!(terminal(&r, 10).coverage, Coverage::Current);
}

#[test]
fn aggregate_bytes_bound_assemblies_waiting_and_lifecycle() {
    for mode in 0..3 {
        let mut r = setup(Limits {
            max_buffered_bytes: 10_000,
            ..Limits::default()
        });
        let event = |seq| match mode {
            0 => status(seq, 10 + seq as u128, 100 + seq as u128, 33, 0),
            1 => status(seq, 12, 100 + seq as u128, 1, 0),
            _ => lifecycle(seq),
        };
        r.ingest(event(1), Duration::ZERO).unwrap();
        let mut overflow = false;
        for seq in 2..5 {
            if r.ingest(event(seq), Duration::ZERO) == Err(Error::Oversized) {
                overflow = true;
                break;
            }
        }
        assert!(overflow);
        assert_eq!(r.committed_cursor(), Some(0));
        // Disconnect clears all charges, allowing a retry with the same budget.
        r.on_ack(&ack(Some(0), 0, 0)).unwrap();
        r.ingest(event(1), Duration::ZERO).unwrap();
    }
}

#[test]
fn resolved_bytes_are_released_even_behind_unresolved_prefix() {
    let mut r = setup(Limits {
        max_buffered_bytes: 16_000,
        ..Limits::default()
    });
    // Hold a complete snapshot in waiting, behind an unfinished assembly.
    r.ingest(lifecycle(1), Duration::ZERO).unwrap();
    r.ingest(status(2, 10, 100, 33, 0), Duration::ZERO).unwrap();
    r.ingest(status(3, 11, 103, 1, 0), Duration::ZERO).unwrap();
    assert_eq!(terminal(&r, 11).coverage, Coverage::Unknown);
    r.reconcile_topology(vec![surface(10), surface(11)])
        .unwrap();
    assert_eq!(terminal(&r, 11).coverage, Coverage::Current);
    assert_eq!(r.committed_cursor(), Some(1));
    // The held complete is now done, but still blocked behind sequence 2.
    // Its bytes (and subsequent completes) must already have been released.
    for seq in 4..20 {
        r.ingest(status(seq, 11, 100 + seq as u128, 1, 0), Duration::ZERO)
            .unwrap();
    }
    assert_eq!(r.committed_cursor(), Some(1));
    r.ingest(status(20, 10, 100, 33, 1), Duration::ZERO)
        .unwrap();
    assert_eq!(r.committed_cursor(), Some(20));
}
