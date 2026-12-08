#![cfg(unix)]

use std::{
    future::Future,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use monk_cmux::{
    Error,
    topology::{self, REQUIRED_METHODS},
    transport::{Options, Password, RequestConnection},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::oneshot,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

// No real cmux instance, discovery defaults, environment credentials, or logging.
const BOUND: Duration = Duration::from_secs(5);
static NEXT_SOCKET: AtomicU64 = AtomicU64::new(0);

struct Socket {
    path: PathBuf,
    listener: UnixListener,
}

impl Socket {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "monk-request-{}-{}",
            std::process::id(),
            NEXT_SOCKET.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("s");
        let listener = UnixListener::bind(&path).unwrap();
        Self { path, listener }
    }

    async fn connect(&self, options: Options) -> RequestConnection {
        bounded(RequestConnection::connect(
            &self.path,
            options,
            &CancellationToken::new(),
        ))
        .await
        .unwrap()
    }

    async fn accept(&self) -> BufReader<UnixStream> {
        BufReader::new(bounded(self.listener.accept()).await.unwrap().0)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(self.path.parent().unwrap());
    }
}

async fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(BOUND, future)
        .await
        .expect("fake socket operation stalled")
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn peer_pid_pin_accepts_exact_server_and_rejects_mismatch_before_writing() {
    let socket = Socket::new();
    let connection = socket
        .connect(Options {
            expected_peer_pid: Some(std::process::id() as i32),
            ..Options::default()
        })
        .await;
    assert_eq!(
        connection.peer_process_id().unwrap(),
        std::process::id() as i32
    );
    let mut peer = socket.accept().await;
    drop(connection);
    let mut byte = [0];
    assert_eq!(bounded(peer.read(&mut byte)).await.unwrap(), 0);
    let result = bounded(RequestConnection::connect(
        &socket.path,
        Options {
            expected_peer_pid: Some(i32::MAX),
            ..Options::default()
        },
        &CancellationToken::new(),
    ))
    .await;
    assert!(matches!(result, Err(Error::Denied)));
    let mut peer = socket.accept().await;
    assert_eq!(bounded(peer.read(&mut byte)).await.unwrap(), 0);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn peer_identity_survives_idle_peer_closure_but_not_local_close() {
    let socket = Socket::new();
    let mut connection = socket.connect(Options::default()).await;
    let peer = socket.accept().await;
    drop(peer);
    // Native preparation uses identity captured at connect time, not a
    // getsockopt on a potentially stale socket immediately before focus.
    assert_eq!(
        connection.peer_process_id().unwrap(),
        std::process::id() as i32
    );
    connection.close();
    assert_eq!(connection.peer_process_id(), Err(Error::Disconnected));
}

async fn read_request(peer: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    assert!(bounded(peer.read_line(&mut line)).await.unwrap() > 0);
    // Do not include raw requests in parse errors (auth requests contain secrets).
    serde_json::from_str(&line).unwrap_or_else(|_| panic!("invalid request JSON"))
}

async fn reply(peer: &mut BufReader<UnixStream>, request: &Value, result: Value) {
    let mut bytes =
        serde_json::to_vec(&json!({"id": request["id"], "ok": true, "result": result})).unwrap();
    bytes.push(b'\n');
    bounded(peer.get_mut().write_all(&bytes)).await.unwrap();
}

async fn eof(peer: &mut BufReader<UnixStream>) {
    let mut byte = [0];
    match bounded(peer.read(&mut byte)).await {
        Ok(0) => {}
        // Closing with unread reply bytes may reset a Unix socket instead of FIN.
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
        _ => panic!("client must close its socket"),
    }
}

async fn assert_closed(conn: &mut RequestConnection) {
    assert!(!conn.is_open());
    assert_eq!(
        conn.request::<Value>("unused", json!({}), &CancellationToken::new())
            .await,
        Err(Error::Disconnected)
    );
}

async fn rate_limit(peer: &mut BufReader<UnixStream>, request: &Value, data: Value) {
    let error = json!({
        "id": request["id"], "ok": false,
        "error": {"code": "rate_limited", "message": "untrusted server text", "data": data}
    });
    bounded(peer.get_mut().write_all(format!("{error}\n").as_bytes()))
        .await
        .unwrap();
}

#[tokio::test]
async fn polling_rate_limits_wait_and_retry_same_params_with_fresh_ids() {
    for method in ["window.list", "workspace.list", "surface.list"] {
        let socket = Socket::new();
        let mut conn = socket.connect(Options::default()).await;
        let mut peer = socket.accept().await;
        let params = json!({"window_id": id(1), "workspace_id": id(2)});
        let expected = params.clone();
        let server = tokio::spawn(async move {
            for (index, delay) in [20, 35].into_iter().enumerate() {
                let request = read_request(&mut peer).await;
                assert_eq!(
                    request,
                    json!({"id": index * 2 + 1, "method": method, "params": expected})
                );
                let sent = tokio::time::Instant::now();
                rate_limit(&mut peer, &request, json!({"retry_after_ms": delay})).await;
                // No retry may arrive before the full admission delay.
                let next = read_request(&mut peer).await;
                assert!(sent.elapsed() >= Duration::from_millis(delay));
                assert_eq!(
                    next,
                    json!({"id": index * 2 + 2, "method": method, "params": expected})
                );
                reply(&mut peer, &next, json!({"done": true})).await;
            }
            let request = read_request(&mut peer).await;
            assert_eq!(request["id"], 5);
            reply(&mut peer, &request, json!({})).await;
        });
        let cancel = CancellationToken::new();
        for _ in 0..2 {
            assert_eq!(
                bounded(conn.request::<Value>(method, params.clone(), &cancel)).await,
                Ok(json!({"done": true}))
            );
        }
        assert_eq!(
            bounded(conn.request::<Value>("unused", json!({}), &cancel)).await,
            Ok(json!({}))
        );
        assert!(conn.is_open());
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn malformed_rate_limit_hints_fail_closed() {
    for data in [
        Value::Null,
        json!({}),
        json!([]),
        json!({"retry_after_ms": null}),
        json!({"retry_after_ms": "100"}),
        json!({"retry_after_ms": true}),
        json!({"retry_after_ms": 1.5}),
        json!({"retry_after_ms": 100.0}),
        json!({"retry_after_ms": -1}),
        json!({"retry_after_ms": 0}),
        json!({"retry_after_ms": 30_001}),
        json!({"retry_after_ms": u64::MAX}),
    ] {
        let socket = Socket::new();
        let mut conn = socket.connect(Options::default()).await;
        let mut peer = socket.accept().await;
        let server = tokio::spawn(async move {
            let request = read_request(&mut peer).await;
            rate_limit(&mut peer, &request, data).await;
            eof(&mut peer).await;
        });
        assert_eq!(
            bounded(conn.request::<Value>("window.list", json!({}), &CancellationToken::new()))
                .await,
            Err(Error::Incompatible)
        );
        assert_closed(&mut conn).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn persistent_polling_rate_limit_has_one_total_deadline() {
    let socket = Socket::new();
    let deadline = Duration::from_millis(150);
    let mut conn = socket
        .connect(Options {
            deadline,
            ..Options::default()
        })
        .await;
    let mut peer = socket.accept().await;
    let server = tokio::spawn(async move {
        for expected_id in 1..=3 {
            let request = read_request(&mut peer).await;
            assert_eq!(request["id"], expected_id);
            rate_limit(&mut peer, &request, json!({"retry_after_ms": 60})).await;
        }
        eof(&mut peer).await;
    });
    let started = tokio::time::Instant::now();
    assert_eq!(
        bounded(conn.request::<Value>("window.list", json!({}), &CancellationToken::new())).await,
        Err(Error::Timeout)
    );
    assert!(started.elapsed() >= deadline);
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn cancellation_during_admission_wait_closes_socket() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let cancel = CancellationToken::new();
    let server_cancel = cancel.clone();
    let server = tokio::spawn(async move {
        let request = read_request(&mut peer).await;
        rate_limit(&mut peer, &request, json!({"retry_after_ms": 30_000})).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        server_cancel.cancel();
        eof(&mut peer).await;
    });
    assert_eq!(
        bounded(conn.request::<Value>("surface.list", json!({}), &cancel)).await,
        Err(Error::Cancelled)
    );
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn dropping_request_during_admission_wait_closes_socket() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let (sent, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        let request = read_request(&mut peer).await;
        rate_limit(&mut peer, &request, json!({"retry_after_ms": 30_000})).await;
        sent.send(()).unwrap();
        eof(&mut peer).await;
    });
    let cancel = CancellationToken::new();
    {
        let request = conn.request::<Value>("workspace.list", json!({}), &cancel);
        tokio::pin!(request);
        tokio::select! {
            _ = async {
                bounded(received).await.unwrap();
                tokio::time::sleep(Duration::from_millis(30)).await;
            } => {},
            _ = &mut request => panic!("request completed during admission wait"),
        }
    }
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn non_polling_methods_never_retry_and_rate_limit_reply_preserves_framing() {
    for method in [
        "workspace.create",
        "surface.send_text",
        "surface.focus",
        "auth.login",
        "system.capabilities",
    ] {
        for retry_after_ms in [1, 30_000] {
            let socket = Socket::new();
            let mut conn = socket.connect(Options::default()).await;
            let mut peer = socket.accept().await;
            let server = tokio::spawn(async move {
                let request = read_request(&mut peer).await;
                rate_limit(
                    &mut peer,
                    &request,
                    json!({"retry_after_ms": retry_after_ms}),
                )
                .await;
                let next = read_request(&mut peer).await;
                assert_eq!(next, json!({"id": 2, "method": "unused", "params": {}}));
                reply(&mut peer, &next, json!({})).await;
            });
            let error = Error::RateLimited { retry_after_ms };
            assert_eq!(
                bounded(conn.request::<Value>(method, json!({}), &CancellationToken::new())).await,
                Err(error)
            );
            assert_eq!(error.health(), monk_core::Health::Disconnected);
            assert_eq!(
                error.message(),
                Error::RateLimited { retry_after_ms: 99 }.message()
            );
            assert!(!error.to_string().contains("untrusted"));
            assert!(conn.is_open());
            assert_eq!(
                bounded(conn.request::<Value>("unused", json!({}), &CancellationToken::new()))
                    .await,
                Ok(json!({}))
            );
            bounded(server).await.unwrap();
        }
    }
}

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn capabilities(mode: &str) -> Value {
    json!({"protocol": "cmux-socket", "version": 2, "methods": REQUIRED_METHODS, "access_mode": mode})
}

#[tokio::test]
async fn fragmented_and_coalesced_newline_replies_preserve_framing() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let server = tokio::spawn(async move {
        let first = read_request(&mut peer).await;
        assert_eq!(
            first,
            json!({"id": 1, "method": "first", "params": {"n": 1}})
        );
        // Split JSON and a multibyte character, and withhold the delimiter.
        let encoded = r#"{"id":1,"ok":true,"result":"café"}"#;
        for byte in encoded.as_bytes() {
            peer.get_mut().write_all(&[*byte]).await.unwrap();
            tokio::task::yield_now().await;
        }
        // The delimiter and the next reply arrive in a single write.
        peer.get_mut()
            .write_all(b"\n{\"id\":2,\"ok\":true,\"result\":{\"second\":true}}\n")
            .await
            .unwrap();
        let second = read_request(&mut peer).await;
        assert_eq!(second, json!({"id": 2, "method": "second", "params": {}}));
    });
    let cancel = CancellationToken::new();
    assert_eq!(
        bounded(conn.request::<String>("first", json!({"n": 1}), &cancel))
            .await
            .unwrap(),
        "café"
    );
    assert_eq!(
        bounded(conn.request::<Value>("second", json!({}), &cancel))
            .await
            .unwrap(),
        json!({"second": true})
    );
    assert!(conn.is_open());
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn oversized_request_and_unterminated_reply_close_socket() {
    for outgoing in [false, true] {
        let socket = Socket::new();
        let mut conn = socket
            .connect(Options {
                max_line_bytes: 128,
                ..Options::default()
            })
            .await;
        let mut peer = socket.accept().await;
        let server = tokio::spawn(async move {
            if !outgoing {
                read_request(&mut peer).await;
                // No newline: the limit must apply before a delimiter arrives.
                peer.get_mut().write_all(&[b'x'; 129]).await.unwrap();
            }
            eof(&mut peer).await;
        });
        let params = if outgoing {
            json!({"large": "x".repeat(256)})
        } else {
            json!({})
        };
        assert_eq!(
            bounded(conn.request::<Value>("test", params, &CancellationToken::new())).await,
            Err(Error::Oversized)
        );
        assert_closed(&mut conn).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn reply_limit_excludes_newline() {
    let socket = Socket::new();
    let line = format!("{{\"id\":1,\"ok\":true,\"result\":\"{}\"}}", "x".repeat(96));
    let mut conn = socket
        .connect(Options {
            max_line_bytes: line.len(),
            ..Options::default()
        })
        .await;
    let mut peer = socket.accept().await;
    let server = tokio::spawn(async move {
        read_request(&mut peer).await;
        peer.get_mut()
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    });
    assert_eq!(
        bounded(conn.request::<String>("test", json!({}), &CancellationToken::new()))
            .await
            .unwrap()
            .len(),
        96
    );
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn malformed_envelopes_required_fields_and_correlation_fail_closed() {
    for line in [
        "not-json",
        "[]",
        "{}",
        r#"{"ok":true,"result":{}}"#,
        r#"{"id":1,"result":{}}"#,
        r#"{"id":1,"ok":"true","result":{}}"#,
        r#"{"id":1,"ok":true}"#,
        r#"{"id":1,"ok":false}"#,
        r#"{"id":1,"ok":false,"error":{}}"#,
        r#"{"id":1,"ok":false,"error":{"code":42}}"#,
        r#"{"id":1,"ok":false,"error":{"code":"rate_limited"}}"#,
        r#"{"id":2,"ok":true,"result":{}}"#,
        r#"{"id":"1","ok":true,"result":{}}"#,
        r#"{"id":null,"ok":true,"result":{}}"#,
    ] {
        let socket = Socket::new();
        let mut conn = socket.connect(Options::default()).await;
        let mut peer = socket.accept().await;
        let server = tokio::spawn(async move {
            read_request(&mut peer).await;
            peer.get_mut()
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            eof(&mut peer).await;
        });
        assert_eq!(
            bounded(conn.request::<Value>("test", json!({}), &CancellationToken::new())).await,
            Err(Error::Incompatible)
        );
        assert_closed(&mut conn).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn typed_result_requires_fields() {
    #[derive(Debug, Deserialize)]
    struct Required {
        _required: String,
    }
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let server = tokio::spawn(async move {
        let request = read_request(&mut peer).await;
        reply(&mut peer, &request, json!({})).await;
        eof(&mut peer).await;
    });
    assert!(matches!(
        bounded(conn.request::<Required>("test", json!({}), &CancellationToken::new())).await,
        Err(Error::Incompatible)
    ));
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn denial_line_and_eof_are_classified() {
    for (bytes, expected) in [
        (&b"ERROR: access denied\n"[..], Error::Denied),
        (&b"ERROR: Zugriff verweigert\n"[..], Error::Denied),
        (&b""[..], Error::Disconnected),
        (&b"{\"id\":1"[..], Error::Incompatible),
    ] {
        let socket = Socket::new();
        let mut conn = socket.connect(Options::default()).await;
        let mut peer = socket.accept().await;
        let server = tokio::spawn(async move {
            read_request(&mut peer).await;
            peer.get_mut().write_all(bytes).await.unwrap();
            peer.get_mut().shutdown().await.unwrap();
            eof(&mut peer).await;
        });
        assert_eq!(
            bounded(conn.request::<Value>("test", json!({}), &CancellationToken::new())).await,
            Err(expected)
        );
        assert_closed(&mut conn).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn timeout_closes_socket() {
    let socket = Socket::new();
    let mut conn = socket
        .connect(Options {
            deadline: Duration::from_millis(100),
            ..Options::default()
        })
        .await;
    let mut peer = socket.accept().await;
    let server = tokio::spawn(async move {
        read_request(&mut peer).await;
        eof(&mut peer).await;
    });
    assert_eq!(
        bounded(conn.request::<Value>("test", json!({}), &CancellationToken::new())).await,
        Err(Error::Timeout)
    );
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn cancellation_of_inflight_request_closes_socket() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let cancel = CancellationToken::new();
    let server_cancel = cancel.clone();
    let server = tokio::spawn(async move {
        read_request(&mut peer).await;
        // Leave partially consumed reply state before cancellation.
        peer.get_mut().write_all(b"{\"id\":1,").await.unwrap();
        server_cancel.cancel();
        eof(&mut peer).await;
    });
    assert_eq!(
        bounded(conn.request::<Value>("test", json!({}), &cancel)).await,
        Err(Error::Cancelled)
    );
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn dropping_polled_request_future_closes_socket() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut peer = socket.accept().await;
    let (sent, received) = oneshot::channel();
    let server = tokio::spawn(async move {
        read_request(&mut peer).await;
        peer.get_mut().write_all(b"{\"id\":1,").await.unwrap();
        sent.send(()).unwrap();
        eof(&mut peer).await;
    });
    let cancel = CancellationToken::new();
    {
        let request = conn.request::<Value>("test", json!({}), &cancel);
        tokio::pin!(request);
        tokio::select! {
            _ = bounded(received) => {},
            _ = &mut request => panic!("request completed without a full reply"),
        }
        // Dropping, not cancelling or aborting the owning connection.
    }
    assert_closed(&mut conn).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn password_authentication_is_independent_on_two_sockets() {
    let socket = Socket::new();
    let mut first = socket.connect(Options::default()).await;
    let mut first_peer = socket.accept().await;
    let mut second = socket.connect(Options::default()).await;
    let mut second_peer = socket.accept().await;
    // Synthetic in-memory input only. Never assert_eq/debug raw login requests.
    let password = Password::new(String::from("synthetic-test-input"));
    let server = tokio::spawn(async move {
        for peer in [&mut first_peer, &mut second_peer] {
            let request = read_request(peer).await;
            assert_eq!(request["method"], "system.capabilities");
            assert_eq!(request["id"], 1);
            let denial =
                json!({"id": request["id"], "ok": false, "error": {"code": "auth_required"}});
            peer.get_mut()
                .write_all(format!("{denial}\n").as_bytes())
                .await
                .unwrap();
            let login = read_request(peer).await;
            assert!(
                login["method"] == "auth.login",
                "expected login on this socket"
            );
            assert!(
                login["id"] == 2,
                "expected per-connection correlation sequence"
            );
            assert!(
                login["params"]["password"]
                    .as_str()
                    .is_some_and(|p| p == "synthetic-test-input"),
                "incorrect authentication input"
            );
            reply(peer, &login, json!({"authenticated": true})).await;
            let request = read_request(peer).await;
            assert_eq!(request["method"], "system.capabilities");
            assert_eq!(request["id"], 3);
            reply(peer, &request, capabilities("password")).await;
        }
    });
    let cancel = CancellationToken::new();
    for conn in [&mut first, &mut second] {
        let caps = bounded(conn.capabilities(Some(&password), &cancel))
            .await
            .unwrap();
        assert_eq!(caps.access_mode.as_deref(), Some("password"));
        assert!(conn.is_open());
    }
    bounded(server).await.unwrap();
}

// Each script entry asserts the complete explicit route, not selected-window
// defaults, and echoes the actual request correlation ID.
async fn scripted(socket: Socket, script: Vec<Value>) {
    let mut peer = socket.accept().await;
    for step in script {
        let request = read_request(&mut peer).await;
        assert_eq!(request["method"], step["method"]);
        assert_eq!(request["params"], step["params"]);
        reply(&mut peer, &request, step["result"].clone()).await;
    }
}

fn step(method: &str, params: Value, result: Value) -> Value {
    json!({"method": method, "params": params, "result": result})
}

#[tokio::test]
async fn topology_queries_every_window_and_workspace_and_filters_browser() {
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    let mut script = vec![step(
        "window.list",
        json!({}),
        json!({"windows": [
            {"id": id(1), "title": "one"}, {"id": id(2), "title": "two"}
        ]}),
    )];
    for (window, workspaces) in [(1, vec![10, 11]), (2, vec![20])] {
        script.push(step("workspace.list", json!({"window_id": id(window)}), json!({
            "window_id": id(window), "workspaces": workspaces.iter().map(|w| json!({"id": id(*w), "window_id": id(window), "title": "workspace"})).collect::<Vec<_>>()
        })));
        for workspace in workspaces {
            script.push(step("surface.list", json!({"window_id": id(window), "workspace_id": id(workspace)}), json!({
                "window_id": id(window), "workspace_id": id(workspace), "surfaces": [
                    {"id": id(workspace + 100), "pane_id": id(workspace + 200), "type": "terminal", "title": "terminal", "window_id": id(window), "workspace_id": id(workspace)},
                    {"id": id(workspace + 300), "pane_id": id(workspace + 200), "type": "browser"}
                ]
            })));
        }
    }
    let server = tokio::spawn(scripted(socket, script));
    let terminals = bounded(topology::enumerate(&mut conn, &CancellationToken::new()))
        .await
        .unwrap();
    assert_eq!(terminals.len(), 3);
    for (terminal, (window, workspace)) in terminals.iter().zip([(1, 10), (1, 11), (2, 20)]) {
        assert_eq!(terminal.id, id(workspace + 100));
        assert_eq!(terminal.route.window_id, id(window));
        assert_eq!(terminal.route.workspace_id, id(workspace));
        assert_eq!(terminal.route.pane_id, id(workspace + 200));
        assert_eq!(
            terminal.labels.window.as_deref(),
            Some(if window == 1 { "one" } else { "two" })
        );
        assert_eq!(terminal.labels.workspace.as_deref(), Some("workspace"));
        assert_eq!(terminal.labels.terminal.as_deref(), Some("terminal"));
    }
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn sanitized_live_fixture_round_trips_through_scripted_socket() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/cmux-0.65.2-topology.json")).unwrap();
    let socket = Socket::new();
    let mut conn = socket.connect(Options::default()).await;
    // required_methods is a sanitized projection, not the wire schema.
    let mut caps = fixture["capabilities"].clone();
    caps["methods"] = json!(
        caps["required_methods"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, enabled)| enabled.as_bool() == Some(true))
            .map(|(method, _)| method.clone())
            .collect::<Vec<_>>()
    );
    caps.as_object_mut().unwrap().remove("required_methods");
    let mut script = vec![step("system.capabilities", json!({}), caps)];
    script.extend(fixture["responses"].as_array().unwrap().iter().cloned());
    let server = tokio::spawn(scripted(socket, script));
    let cancel = CancellationToken::new();
    bounded(topology::check_capabilities(&mut conn, &cancel))
        .await
        .unwrap();
    let terminals = bounded(topology::enumerate(&mut conn, &cancel))
        .await
        .unwrap();
    assert_eq!(
        terminals.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![id(4), id(6), id(8)]
    );
    for (terminal, (workspace, pane)) in terminals.iter().zip([(2, 5), (2, 7), (3, 9)]) {
        assert_eq!(terminal.route.window_id, id(1));
        assert_eq!(terminal.route.workspace_id, id(workspace));
        assert_eq!(terminal.route.pane_id, id(pane));
        assert_eq!(terminal.labels, topology::Labels::default());
    }
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn topology_rejects_missing_required_fields_and_wrong_explicit_routes() {
    for bad in [
        json!({}),
        json!({"surfaces": [{"id": id(3), "type": "terminal"}]}),
        json!({"surfaces": [{"id": id(3), "pane_id": id(4)}]}),
        json!({"surfaces": [], "workspace_id": id(99)}),
        json!({"surfaces": [{"id": id(3), "pane_id": id(4), "type": "browser", "window_id": id(99)}]}),
        json!({"surfaces": [{"id": "surface:1", "pane_id": id(4), "type": "terminal"}]}),
    ] {
        let socket = Socket::new();
        let mut conn = socket.connect(Options::default()).await;
        let server = tokio::spawn(scripted(
            socket,
            vec![
                step(
                    "window.list",
                    json!({}),
                    json!({"windows": [{"id": id(1)}]}),
                ),
                step(
                    "workspace.list",
                    json!({"window_id": id(1)}),
                    json!({"workspaces": [{"id": id(2)}]}),
                ),
                step(
                    "surface.list",
                    json!({"window_id": id(1), "workspace_id": id(2)}),
                    bad,
                ),
            ],
        ));
        assert_eq!(
            bounded(topology::enumerate(&mut conn, &CancellationToken::new())).await,
            Err(Error::Incompatible)
        );
        bounded(server).await.unwrap();
    }
}
