#![cfg(unix)]
use monk_cmux::{Error, stream, topology, transport};

use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use stream::{EVENT_NAMES, Frame, StreamConnection};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};
use tokio_util::sync::CancellationToken;
use transport::{Options, Password};

const BOOT: &str = "00000000-0000-0000-0000-000000000001";
const SUB: &str = "00000000-0000-0000-0000-000000000002";
static NEXT: AtomicU64 = AtomicU64::new(0);
struct Socket {
    path: PathBuf,
    listener: UnixListener,
}
impl Socket {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "monk-stream-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("s");
        let listener = UnixListener::bind(&path).unwrap();
        Self { path, listener }
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(self.path.parent().unwrap());
    }
}
async fn send(peer: &mut BufReader<UnixStream>, value: Value) {
    let mut bytes = serde_json::to_vec(&value).unwrap();
    bytes.push(b'\n');
    peer.get_mut().write_all(&bytes).await.unwrap();
}
async fn request(peer: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    assert!(peer.read_line(&mut line).await.unwrap() > 0);
    serde_json::from_str(&line).unwrap_or_else(|_| panic!("invalid request"))
}
async fn handshake(listener: &UnixListener, password: bool) -> BufReader<UnixStream> {
    let mut peer = BufReader::new(listener.accept().await.unwrap().0);
    let mut req = request(&mut peer).await;
    assert_eq!(req["method"], "system.capabilities");
    if password {
        send(
            &mut peer,
            json!({"id":req["id"],"ok":false,"error":{"code":"auth_required"}}),
        )
        .await;
        let login = request(&mut peer).await;
        assert_eq!(login["method"], "auth.login");
        assert!(login["params"]["password"].is_string());
        send(
            &mut peer,
            json!({"id":login["id"],"ok":true,"result":{"authenticated":true}}),
        )
        .await;
        req = request(&mut peer).await;
        assert_eq!(req["method"], "system.capabilities");
    }
    send(&mut peer, json!({"id":req["id"],"ok":true,"result":{
        "protocol":"cmux-socket","version":2,"access_mode":if password {"password"} else {"automation"},
        "methods":topology::REQUIRED_METHODS
    }})).await;
    let req = request(&mut peer).await;
    assert_eq!(req["method"], "events.stream");
    assert_eq!(req["params"]["names"], json!(EVENT_NAMES));
    assert!(req["params"].get("categories").is_none());
    assert_eq!(req["params"]["include_heartbeats"], true);
    peer
}
fn ack(after: Option<u64>, replay: u64) -> Value {
    json!({"type":"ack","protocol":"cmux-events","version":1,
        "boot_id":BOOT,"subscription_id":SUB,"heartbeat_interval_seconds":0.01,
        "replay_count":replay,"filters":{"names":EVENT_NAMES,"categories":[]},
        "resume":{"after_seq":after,"requested_after_seq":after.unwrap_or(10),
            "oldest_seq":1,"latest_seq":10,"next_seq":11,"gap":false,"restore_gap":false}})
}
fn heartbeat() -> Value {
    json!({"type":"heartbeat","protocol":"cmux-events","version":1,"boot_id":BOOT,"subscription_id":SUB,"latest_seq":10})
}
fn event(seq: u64) -> Value {
    json!({"type":"event","protocol":"cmux-events","version":1,"boot_id":BOOT,
        "seq":seq,"name":"program_status.changed","category":"terminal","source":"terminal.program_status",
        "workspace_id":BOOT,"surface_id":SUB,"pane_id":null,"window_id":null,
        "payload":{"event":"clear","id":null,"record":null,"records":[],"records_total":0,
            "snapshot_id":BOOT,"snapshot_index":0,"snapshot_count":1}})
}
fn options() -> Options {
    Options {
        deadline: Duration::from_millis(100),
        max_line_bytes: 8192,
        ..Options::default()
    }
}
async fn eof(peer: &mut BufReader<UnixStream>) {
    let mut b = [0];
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), peer.read(&mut b))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn independently_authenticates_then_reads_raw_ack_replay_and_heartbeat() {
    let socket = Socket::new();
    let server = async {
        let mut peer = handshake(&socket.listener, true).await;
        send(&mut peer, ack(Some(4), 2)).await;
        // Filtered sequences need not be consecutive. Historical boots are valid.
        let mut historical = event(6);
        historical["boot_id"] = json!(SUB);
        send(&mut peer, historical).await;
        send(&mut peer, event(10)).await;
        send(&mut peer, heartbeat()).await;
    };
    let client = async {
        let cancel = CancellationToken::new();
        let password = Password::new("in-memory-test-only".into());
        let (mut conn, ack) =
            StreamConnection::connect(&socket.path, options(), Some(&password), &cancel, Some(4))
                .await
                .unwrap();
        assert_eq!(ack.replay_count, 2);
        assert!(!ack.resume.uncertain());
        for seq in [6, 10] {
            let Frame::Event(e) = conn.next(&cancel).await.unwrap() else {
                panic!("expected event")
            };
            assert_eq!(e.seq, seq);
            assert!(e.status().unwrap().unwrap().records.is_empty());
        }
        assert!(matches!(
            conn.next(&cancel).await.unwrap(),
            Frame::Heartbeat(_)
        ));
        assert!(matches!(conn.next(&cancel).await, Err(Error::Disconnected)));
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn rejects_bad_ack_contracts_and_rpc_wrappers() {
    let mut cases = Vec::new();
    for (field, value) in [
        ("protocol", json!("wrong")),
        ("version", json!(2)),
        ("replay_count", json!(4097)),
        ("boot_id", json!("short-ref")),
        ("heartbeat_interval_seconds", json!(0)),
    ] {
        let mut a = ack(None, 0);
        a[field] = value;
        cases.push(a);
    }
    let mut a = ack(None, 0);
    a["filters"]["categories"] = json!(["terminal"]);
    cases.push(a);
    let mut a = ack(None, 0);
    a["filters"]["names"] = json!(["program_status.changed"]);
    cases.push(a);
    let mut a = ack(None, 0);
    a["resume"].as_object_mut().unwrap().remove("restore_gap");
    cases.push(a);
    let mut a = ack(None, 0);
    a["resume"]["restore_pending"] = json!(true);
    cases.push(a);
    cases.push(json!({"id":"monk-stream","ok":true,"result":ack(None, 0)}));
    for a in cases {
        let socket = Socket::new();
        let server = async {
            let mut peer = handshake(&socket.listener, false).await;
            send(&mut peer, a).await;
            eof(&mut peer).await;
        };
        let client = async {
            assert!(matches!(
                StreamConnection::connect(
                    &socket.path,
                    options(),
                    None,
                    &CancellationToken::new(),
                    None
                )
                .await,
                Err(Error::Incompatible)
            ));
        };
        tokio::join!(server, client);
    }
}

#[tokio::test]
async fn newer_cursor_gap_accepts_new_live_sequence_below_old_cursor() {
    let socket = Socket::new();
    let server = async {
        let mut peer = handshake(&socket.listener, false).await;
        let mut a = ack(Some(100), 0);
        a["resume"]["gap"] = json!(true);
        send(&mut peer, a).await;
        send(&mut peer, event(11)).await;
    };
    let client = async {
        let cancel = CancellationToken::new();
        let (mut conn, a) =
            StreamConnection::connect(&socket.path, options(), None, &cancel, Some(100))
                .await
                .unwrap();
        assert!(a.resume.gap);
        assert!(matches!(conn.next(&cancel).await.unwrap(), Frame::Event(_)));
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn gap_flags_are_exposed_not_mistaken_for_a_baseline() {
    let socket = Socket::new();
    let server = async {
        let mut peer = handshake(&socket.listener, false).await;
        let mut a = ack(Some(4), 0);
        a["resume"]["gap"] = json!(true);
        a["resume"]["restore_pending"] = json!(true);
        send(&mut peer, a).await;
    };
    let client = async {
        let (_, ack) = StreamConnection::connect(
            &socket.path,
            options(),
            None,
            &CancellationToken::new(),
            Some(4),
        )
        .await
        .unwrap();
        assert!(ack.resume.uncertain());
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn rejects_missing_status_fields_bad_routes_and_premature_heartbeat() {
    let mut cases = Vec::new();
    for field in [
        "records",
        "records_total",
        "snapshot_id",
        "snapshot_index",
        "snapshot_count",
        "id",
        "record",
    ] {
        let mut e = event(10);
        e["payload"].as_object_mut().unwrap().remove(field);
        cases.push((e, Error::Incompatible));
    }
    let mut e = event(10);
    e["surface_id"] = json!("surface:1");
    cases.push((e, Error::Incompatible));
    let mut e = event(10);
    e["workspace_id"] = Value::Null;
    cases.push((e, Error::Incompatible));
    let mut e = event(10);
    e["payload"]["snapshot_count"] = json!(0);
    cases.push((e, Error::SynchronizationLost));
    for mutation in 0..4 {
        let mut e = event(10);
        match mutation {
            0 => e["payload"]["snapshot_id"] = json!(uuid::Uuid::nil()),
            1 => e["payload"]["records_total"] = json!(257),
            2 => e["payload"]["snapshot_index"] = json!(1),
            _ => e["payload"]["event"] = json!("unknown"),
        }
        cases.push((e, Error::SynchronizationLost));
    }
    cases.push((heartbeat(), Error::Incompatible));
    for (e, expected) in cases {
        let socket = Socket::new();
        let server = async {
            let mut peer = handshake(&socket.listener, false).await;
            send(&mut peer, ack(Some(4), 1)).await;
            send(&mut peer, e).await;
            eof(&mut peer).await;
        };
        let client = async {
            let cancel = CancellationToken::new();
            let (mut conn, _) =
                StreamConnection::connect(&socket.path, options(), None, &cancel, Some(4))
                    .await
                    .unwrap();
            assert_eq!(conn.next(&cancel).await.unwrap_err(), expected);
            assert!(!conn.is_open());
        };
        tokio::join!(server, client);
    }
}

#[tokio::test]
async fn partial_eof_is_disconnected_for_ack_and_replay() {
    for during_ack in [true, false] {
        let socket = Socket::new();
        let server = async {
            let mut peer = handshake(&socket.listener, false).await;
            if !during_ack {
                send(&mut peer, ack(Some(4), 1)).await;
            }
            // Even valid JSON without a newline is an incomplete stream frame.
            let value = if during_ack {
                ack(Some(4), 1)
            } else {
                event(10)
            };
            peer.get_mut()
                .write_all(&serde_json::to_vec(&value).unwrap())
                .await
                .unwrap();
        };
        let client = async {
            let cancel = CancellationToken::new();
            let result =
                StreamConnection::connect(&socket.path, options(), None, &cancel, Some(4)).await;
            if during_ack {
                assert!(matches!(result, Err(Error::Disconnected)));
            } else {
                let (mut conn, _) = result.unwrap();
                assert_eq!(conn.next(&cancel).await.unwrap_err(), Error::Disconnected);
                assert!(!conn.is_open());
            }
        };
        tokio::join!(server, client);
    }
}

#[tokio::test]
async fn synchronization_loss_is_transient_for_worker() {
    use monk_cmux::observer::{Config, observe};
    use monk_core::{Health, RuntimeId};

    let socket = Socket::new();
    let cancel = CancellationToken::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<monk_cmux::observer::Observation>(16);
    let mut config = Config::new(socket.path.clone(), RuntimeId::from("test"));
    config.transport.deadline = Duration::from_secs(2);
    let server = async {
        let mut stream = handshake(&socket.listener, false).await;
        send(&mut stream, ack(None, 0)).await;
        let mut peer = BufReader::new(socket.listener.accept().await.unwrap().0);
        let req = request(&mut peer).await;
        assert_eq!(req["method"], "system.capabilities");
        send(
            &mut peer,
            json!({"id":req["id"],"ok":true,"result":{
                "protocol":"cmux-socket","version":2,"access_mode":"automation",
                "methods":topology::REQUIRED_METHODS
            }}),
        )
        .await;
        let mut e = event(11);
        e["payload"]["snapshot_count"] = json!(0);
        send(&mut stream, e).await;
        cancel.cancelled().await;
    };
    let monitor = async {
        let mut lost = false;
        while let Some(observation) = rx.recv().await {
            if observation.health == Health::Disconnected {
                lost = true;
                assert_eq!(observation.committed_cursor, Some(10));
            } else if lost && observation.health == Health::Connecting {
                // The worker entered its retry loop rather than returning a
                // terminal Incompatible error for semantic snapshot loss.
                cancel.cancel();
                return;
            }
        }
        panic!("worker stopped instead of retrying synchronization loss");
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let (_, (), result) = tokio::join!(server, monitor, observe(config, None, &cancel, tx));
        assert_eq!(result, Err(Error::Cancelled));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn projected_fixture_payloads_remain_compatible() {
    // Captures are deliberately lossy: envelope fields were omitted and IDs
    // became labels. Restore only synthetic UUIDs/metadata for this wire test;
    // do not weaken the real decoder to accept the projected ack or routes.
    for fixture in [
        include_str!("fixtures/cmux-0.65.2-status.jsonl"),
        include_str!("fixtures/cmux-0.65.2-lifecycle.jsonl"),
    ] {
        let values: Vec<Value> = fixture
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let events: Vec<_> = values
            .into_iter()
            .filter(|v| v["type"] == "event" && v["name"] == "program_status.changed")
            .collect();
        let socket = Socket::new();
        let server = async {
            let mut peer = handshake(&socket.listener, false).await;
            send(&mut peer, ack(None, 0)).await;
            for (index, captured) in events.iter().enumerate() {
                let mut e = event(11 + index as u64);
                e["payload"] = captured["payload"].clone();
                e["payload"]["snapshot_id"] = json!(BOOT);
                send(&mut peer, e).await;
            }
        };
        let client = async {
            let cancel = CancellationToken::new();
            let (mut conn, _) =
                StreamConnection::connect(&socket.path, options(), None, &cancel, None)
                    .await
                    .unwrap();
            for _ in &events {
                let Frame::Event(e) = conn.next(&cancel).await.unwrap() else {
                    panic!("expected status")
                };
                e.status().unwrap().unwrap();
            }
        };
        tokio::join!(server, client);
    }
}

#[tokio::test]
async fn heartbeat_timeout_is_per_read_not_connection_lifetime() {
    let socket = Socket::new();
    let server = async {
        let mut peer = handshake(&socket.listener, false).await;
        send(&mut peer, ack(None, 0)).await;
        for _ in 0..4 {
            tokio::time::sleep(Duration::from_millis(40)).await;
            send(&mut peer, heartbeat()).await;
        }
    };
    let client = async {
        let cancel = CancellationToken::new();
        let (mut conn, _) = StreamConnection::connect(&socket.path, options(), None, &cancel, None)
            .await
            .unwrap();
        for _ in 0..4 {
            assert!(matches!(
                conn.next(&cancel).await.unwrap(),
                Frame::Heartbeat(_)
            ));
        }
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn cancellation_drop_timeout_oversize_and_slow_consumer_close() {
    for mode in 0..5 {
        let socket = Socket::new();
        let server = async {
            let mut peer = handshake(&socket.listener, false).await;
            send(&mut peer, ack(None, 0)).await;
            match mode {
                2 => {
                    peer.get_mut().write_all(&vec![b'x'; 8193]).await.unwrap();
                }
                3 => {
                    send(&mut peer, json!({"type":"error","error":{"code":"slow_consumer","message":"not retained"}})).await;
                }
                _ => {}
            }
            eof(&mut peer).await;
        };
        let client = async {
            let cancel = CancellationToken::new();
            let (mut conn, _) =
                StreamConnection::connect(&socket.path, options(), None, &cancel, None)
                    .await
                    .unwrap();
            if mode == 0 {
                // Poll once, then drop the in-flight next future (not its token).
                assert!(
                    tokio::time::timeout(Duration::from_millis(5), conn.next(&cancel))
                        .await
                        .is_err()
                );
            } else {
                if mode == 1 {
                    cancel.cancel();
                }
                let expected = match mode {
                    1 => Error::Cancelled,
                    2 => Error::Oversized,
                    3 => Error::SynchronizationLost,
                    _ => Error::Timeout,
                };
                assert!(matches!(conn.next(&cancel).await, Err(e) if e == expected));
            }
            assert!(!conn.is_open());
            assert!(matches!(
                conn.next(&CancellationToken::new()).await,
                Err(Error::Disconnected)
            ));
        };
        tokio::join!(server, client);
    }
}
