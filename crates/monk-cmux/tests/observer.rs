#![cfg(unix)]

use monk_cmux::{
    Error,
    focus::FocusError,
    observer::{self, Config, FocusRequest, Observation},
    stream::EVENT_NAMES,
    topology::REQUIRED_METHODS,
    transport::Password,
};
use monk_core::{BootId, Coverage, FocusIntent, Health, RuntimeId, SurfaceId, Terminal};
use serde_json::{Value, json};
use std::{
    future::Future,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const BOUND: Duration = Duration::from_secs(5);
static NEXT: AtomicU64 = AtomicU64::new(0);
type Peer = BufReader<UnixStream>;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
async fn bounded<T>(f: impl Future<Output = T>) -> T {
    tokio::time::timeout(BOUND, f)
        .await
        .expect("fake observer operation stalled")
}
struct Socket {
    path: PathBuf,
    listener: UnixListener,
}
impl Socket {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "monk-observer-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("s");
        let listener = UnixListener::bind(&path).unwrap();
        Self { path, listener }
    }
    async fn accept(&self) -> Peer {
        BufReader::new(bounded(self.listener.accept()).await.unwrap().0)
    }
    #[allow(clippy::type_complexity)]
    fn start_with_focus(
        &self,
        auth: bool,
    ) -> (
        CancellationToken,
        mpsc::Receiver<Observation>,
        mpsc::Sender<FocusRequest>,
        tokio::task::JoinHandle<Result<(), Error>>,
    ) {
        let mut config = Config::new(self.path.clone(), RuntimeId::from("test"));
        config.transport.deadline = Duration::from_secs(2);
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let (tx, rx) = mpsc::channel(64);
        let (focus_tx, mut focus_rx) = mpsc::channel(8);
        let task = tokio::spawn(async move {
            let password = auth.then(|| Password::new("synthetic-observer-input".into()));
            observer::observe_with_focus(config, password.as_ref(), &token, tx, &mut focus_rx).await
        });
        (cancel, rx, focus_tx, task)
    }
    fn start(
        &self,
        auth: bool,
    ) -> (
        CancellationToken,
        mpsc::Receiver<Observation>,
        tokio::task::JoinHandle<Result<(), Error>>,
    ) {
        let mut config = Config::new(self.path.clone(), RuntimeId::from("test"));
        config.transport.deadline = Duration::from_secs(2);
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let (tx, rx) = mpsc::channel(64);
        let task = tokio::spawn(async move {
            let password = auth.then(|| Password::new("synthetic-observer-input".into()));
            observer::observe(config, password.as_ref(), &token, tx).await
        });
        (cancel, rx, task)
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_dir(self.path.parent().unwrap());
    }
}
async fn send(peer: &mut Peer, value: Value) {
    let mut bytes = serde_json::to_vec(&value).unwrap();
    bytes.push(b'\n');
    bounded(peer.get_mut().write_all(&bytes)).await.unwrap();
}
async fn request(peer: &mut Peer, method: &str) -> Value {
    let mut line = String::new();
    assert!(bounded(peer.read_line(&mut line)).await.unwrap() > 0);
    let value: Value =
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("invalid request JSON"));
    // Never print a login request or its params.
    assert!(value["method"] == method, "unexpected RPC method");
    value
}
async fn reply(peer: &mut Peer, req: Value, result: Value) {
    send(peer, json!({"id":req["id"],"ok":true,"result":result})).await;
}
async fn authenticate(peer: &mut Peer, auth: bool) {
    let mut req = request(peer, "system.capabilities").await;
    if auth {
        send(
            peer,
            json!({"id":req["id"],"ok":false,"error":{"code":"auth_required"}}),
        )
        .await;
        let login = request(peer, "auth.login").await;
        assert!(
            login["params"]["password"].as_str() == Some("synthetic-observer-input"),
            "incorrect authentication input"
        );
        reply(peer, login, json!({"authenticated":true})).await;
        req = request(peer, "system.capabilities").await;
    }
    reply(peer, req, json!({"protocol":"cmux-socket","version":2,"methods":REQUIRED_METHODS,"access_mode":if auth {"password"} else {"automation"}})).await;
}
async fn subscribe(
    socket: &Socket,
    auth: bool,
    after: Option<u64>,
    latest: u64,
    replay: u64,
) -> Peer {
    let mut peer = socket.accept().await;
    authenticate(&mut peer, auth).await;
    let req = request(&mut peer, "events.stream").await;
    assert_eq!(req["params"]["names"], json!(EVENT_NAMES));
    assert_eq!(req["params"]["after_seq"], json!(after));
    send(
        &mut peer,
        json!({"type":"ack","protocol":"cmux-events","version":1,
        "boot_id":id(1),"subscription_id":id(2),"heartbeat_interval_seconds":1,
        "replay_count":replay,"filters":{"names":EVENT_NAMES,"categories":[]},
        "resume":{"after_seq":after,"requested_after_seq":after.unwrap_or(latest),
        "oldest_seq":1,"latest_seq":latest,"next_seq":latest+1,"gap":false,"restore_gap":false}}),
    )
    .await;
    peer
}
// Deliberately null window/pane: this is the actual status envelope, not a
// projected fixture with inventory routing metadata filled in.
fn status(seq: u64, surface: u128, snapshot: u128, total: u64, index: u64) -> Value {
    let records: Vec<_> = (index*32..total.min((index+1)*32)).map(|n| json!({"id":n.to_string(),"state":"working","kind":"job","progress":75,"updated_seq":9})).collect();
    json!({"type":"event","protocol":"cmux-events","version":1,"boot_id":id(1),"seq":seq,
        "name":"program_status.changed","category":"terminal","source":"terminal.program_status",
        "workspace_id":id(4),"surface_id":id(surface),"window_id":null,"pane_id":null,
        "payload":{"event":"report","id":null,"record":null,"records":records,"records_total":total,
        "snapshot_id":id(snapshot),"snapshot_index":index,"snapshot_count":total.div_ceil(32).max(1)}})
}
async fn inventory(peer: &mut Peer, window_request: Value) {
    reply(peer, window_request, json!({"windows":[{"id":id(3)}]})).await;
    let req = request(peer, "workspace.list").await;
    assert_eq!(req["params"], json!({"window_id":id(3)}));
    reply(peer, req, json!({"workspaces":[{"id":id(4)}]})).await;
    let req = request(peer, "surface.list").await;
    assert_eq!(
        req["params"],
        json!({"window_id":id(3),"workspace_id":id(4)})
    );
    reply(
        peer,
        req,
        json!({"surfaces":[
        {"id":id(10),"pane_id":id(5),"type":"terminal"},
        {"id":id(11),"pane_id":id(6),"type":"terminal"}]}),
    )
    .await;
}
fn terminal(o: &Observation, surface: u128) -> Option<&Terminal> {
    o.core
        .runtimes()
        .get(&RuntimeId::from("test"))?
        .terminals
        .get(&SurfaceId(id(surface).to_string()))
}
async fn until(
    rx: &mut mpsc::Receiver<Observation>,
    predicate: impl Fn(&Observation) -> bool,
) -> Observation {
    bounded(async {
        loop {
            let o = rx.recv().await.expect("worker ended before observation");
            if predicate(&o) {
                return o;
            }
        }
    })
    .await
}
async fn eof(peer: &mut Peer) {
    let mut b = [0];
    match bounded(peer.read(&mut b)).await {
        Ok(0) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        _ => panic!("observer did not close socket"),
    }
}
async fn stop(
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<Result<(), Error>>,
    stream: &mut Peer,
    rpc: &mut Peer,
) {
    cancel.cancel();
    assert_eq!(bounded(task).await.unwrap(), Err(Error::Cancelled));
    tokio::join!(eof(stream), eof(rpc));
}

async fn focus_request(
    tx: &mpsc::Sender<FocusRequest>,
    intent: FocusIntent,
) -> oneshot::Receiver<Result<monk_cmux::focus::FocusResult, FocusError>> {
    let (reply, result) = oneshot::channel();
    bounded(tx.send(FocusRequest {
        intent,
        prepare: None,
        reply,
    }))
    .await
    .unwrap();
    result
}

fn closed(seq: u64) -> Value {
    let mut event = status(seq, 10, 100, 0, 0);
    event["name"] = json!("surface.closed");
    event["payload"] = json!({});
    event
}

#[tokio::test]
async fn stale_request_recovers_on_same_click_without_losing_stream_status() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(true);
    let mut stream = subscribe(&socket, true, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, true).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let mut blocked = status(1, 10, 100, 1, 0);
    blocked["payload"]["records"][0]["state"] = json!("blocked");
    send(&mut stream, blocked.clone()).await;
    let baseline = until(&mut rx, |o| o.committed_cursor == Some(1)).await;
    let intent = FocusIntent {
        terminal: terminal(&baseline, 10).unwrap().key.clone(),
    };
    drop(rpc); // cmux closes its idle request socket, not the event stream.
    let result = focus_request(&focus, intent.clone()).await;
    let mut fresh = socket.accept().await;
    authenticate(&mut fresh, true).await;
    let req = request(&mut fresh, "window.list").await;
    // While replacement inventory is outstanding, the original stream still
    // publishes current blocked status, rather than resetting it to unknown.
    blocked["seq"] = json!(2);
    blocked["payload"]["snapshot_id"] = json!(id(101));
    send(&mut stream, blocked).await;
    let during = until(&mut rx, |o| o.committed_cursor == Some(2)).await;
    assert_eq!(during.health, Health::Connected);
    assert_eq!(terminal(&during, 10).unwrap().coverage, Coverage::Current);
    assert_eq!(during.core.view().known_needs_you, 1);
    inventory(&mut fresh, req).await;
    let req = request(&mut fresh, "surface.focus").await;
    reply(
        &mut fresh,
        req,
        json!({"window_id":id(3),"workspace_id":id(4),"surface_id":id(10)}),
    )
    .await;
    let req = request(&mut fresh, "window.focus").await;
    reply(&mut fresh, req, json!({"window_id":id(3)})).await;
    assert_eq!(bounded(result).await.unwrap().unwrap().key, intent.terminal);
    assert!(
        tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
            .await
            .is_err(),
        "request recovery restarted the event stream"
    );
    stop(cancel, task, &mut stream, &mut fresh).await;
}

#[tokio::test]
async fn request_denial_during_read_only_inventory_recovers_before_focus() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let result = focus_request(
        &focus,
        FocusIntent {
            terminal: terminal(&baseline, 10).unwrap().key.clone(),
        },
    )
    .await;
    let req = request(&mut rpc, "window.list").await;
    send(
        &mut rpc,
        json!({"id":req["id"],"ok":false,"error":{"code":"access_denied"}}),
    )
    .await;
    let mut fresh = socket.accept().await;
    authenticate(&mut fresh, false).await;
    let req = request(&mut fresh, "window.list").await;
    inventory(&mut fresh, req).await;
    let req = request(&mut fresh, "surface.focus").await;
    reply(
        &mut fresh,
        req,
        json!({"window_id":id(3),"workspace_id":id(4),"surface_id":id(10)}),
    )
    .await;
    let req = request(&mut fresh, "window.focus").await;
    reply(&mut fresh, req, json!({"window_id":id(3)})).await;
    assert!(bounded(result).await.unwrap().is_ok());
    eof(&mut rpc).await;
    stop(cancel, task, &mut stream, &mut fresh).await;
}

#[tokio::test]
async fn lost_focus_reply_reconnects_without_repeating_activation() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let result = focus_request(
        &focus,
        FocusIntent {
            terminal: terminal(&baseline, 10).unwrap().key.clone(),
        },
    )
    .await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let _sent = request(&mut rpc, "surface.focus").await;
    drop(rpc); // It may have executed; only the reply was lost.
    assert_eq!(
        bounded(result).await.unwrap(),
        Err(FocusError::Adapter(Error::Disconnected))
    );
    eof(&mut stream).await;
    let mut stream = subscribe(&socket, false, Some(0), 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    until(&mut rx, |o| {
        o.health == Health::Connected && terminal(o, 10).is_some()
    })
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
            .await
            .is_err(),
        "possibly completed focus was replayed"
    );
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn fresh_connection_denial_and_auth_failures_do_not_retry() {
    for (code, expected) in [
        ("access_denied", Error::Denied),
        ("auth_required", Error::AuthenticationRequired),
        ("auth_failed", Error::AuthenticationFailed),
    ] {
        let socket = Socket::new();
        let (_cancel, _rx, task) = socket.start(false);
        let mut peer = socket.accept().await;
        let req = request(&mut peer, "system.capabilities").await;
        send(
            &mut peer,
            json!({"id":req["id"],"ok":false,"error":{"code":code}}),
        )
        .await;
        assert_eq!(bounded(task).await.unwrap(), Err(expected));
        eof(&mut peer).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn established_auth_failures_stop_without_resubmitting_credentials() {
    for (code, expected) in [
        ("auth_required", Error::AuthenticationRequired),
        ("auth_failed", Error::AuthenticationFailed),
    ] {
        let socket = Socket::new();
        let (_cancel, mut rx, task) = socket.start(true);
        let mut stream = subscribe(&socket, true, None, 0, 0).await;
        let mut rpc = socket.accept().await;
        authenticate(&mut rpc, true).await;
        let req = request(&mut rpc, "window.list").await;
        inventory(&mut rpc, req).await;
        until(&mut rx, |o| terminal(o, 10).is_some()).await;
        send(&mut stream, json!({"type":"error","error":{"code":code}})).await;
        assert_eq!(bounded(task).await.unwrap(), Err(expected));
        tokio::join!(eof(&mut stream), eof(&mut rpc));
        assert!(
            tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn established_stream_denial_retries_once_but_fresh_denial_stops() {
    let socket = Socket::new();
    let (_cancel, mut rx, task) = socket.start(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    until(&mut rx, |o| terminal(o, 10).is_some()).await;
    send(
        &mut stream,
        json!({"type":"error","error":{"code":"access_denied"}}),
    )
    .await;
    let mut fresh = socket.accept().await;
    let req = request(&mut fresh, "system.capabilities").await;
    send(
        &mut fresh,
        json!({"id":req["id"],"ok":false,"error":{"code":"access_denied"}}),
    )
    .await;
    assert_eq!(bounded(task).await.unwrap(), Err(Error::Denied));
    tokio::join!(eof(&mut stream), eof(&mut rpc), eof(&mut fresh));
    assert!(
        tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn focus_denial_recovers_without_replaying_activation_or_looping() {
    let socket = Socket::new();
    let (_cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let result = focus_request(
        &focus,
        FocusIntent {
            terminal: terminal(&baseline, 10).unwrap().key.clone(),
        },
    )
    .await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let req = request(&mut rpc, "surface.focus").await;
    send(
        &mut rpc,
        json!({"id":req["id"],"ok":false,"error":{"code":"access_denied"}}),
    )
    .await;
    assert_eq!(
        bounded(result).await.unwrap(),
        Err(FocusError::Adapter(Error::Denied))
    );
    tokio::join!(eof(&mut stream), eof(&mut rpc));

    let mut stream = subscribe(&socket, false, Some(0), 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    until(&mut rx, |o| {
        o.health == Health::Connected && terminal(o, 10).is_some()
    })
    .await;
    assert!(
        tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
            .await
            .is_err(),
        "activation was replayed after recovery"
    );
    // Even a second successfully authenticated session must not create an
    // unbounded loop if it immediately loses access again.
    send(
        &mut stream,
        json!({"type":"error","error":{"code":"access_denied"}}),
    )
    .await;
    assert_eq!(bounded(task).await.unwrap(), Err(Error::Denied));
    tokio::join!(eof(&mut stream), eof(&mut rpc));
    assert!(
        tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn focus_rejects_stale_boot_and_closed_intents_without_rpc() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let intent = FocusIntent {
        terminal: terminal(&baseline, 10).unwrap().key.clone(),
    };
    let mut stale = intent.clone();
    stale.terminal.runtime.boot = BootId(id(99).to_string());
    assert_eq!(
        bounded(focus_request(&focus, stale).await).await.unwrap(),
        Err(FocusError::Unavailable)
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
            .await
            .is_err(),
        "stale boot sent an RPC"
    );

    send(&mut stream, closed(1)).await;
    let req = request(&mut rpc, "window.list").await;
    // Authoritative empty inventory removes the terminal from the current core.
    reply(&mut rpc, req, json!({"windows":[]})).await;
    until(&mut rx, |o| {
        o.committed_cursor == Some(1) && terminal(o, 10).is_none()
    })
    .await;
    assert_eq!(
        bounded(focus_request(&focus, intent).await).await.unwrap(),
        Err(FocusError::Unavailable)
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
            .await
            .is_err(),
        "closed intent sent an RPC"
    );
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn native_preparation_must_allow_focus_and_cancellation_preserves_observation() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let intent = FocusIntent {
        terminal: terminal(&baseline, 10).unwrap().key.clone(),
    };
    let (prepare, preparation) = oneshot::channel();
    let (reply, result) = oneshot::channel();
    focus
        .send(FocusRequest {
            intent,
            prepare: Some(prepare),
            reply,
        })
        .await
        .unwrap();
    // Read-only inventory/recovery precedes native handoff. No mutating RPC
    // is allowed until the main thread signals readiness.
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    #[cfg(target_os = "macos")]
    {
        let preparation = bounded(preparation).await.unwrap();
        assert_eq!(preparation.peer_pid, std::process::id() as i32);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
                .await
                .is_err(),
            "focus RPC issued before main-thread yield readiness"
        );
        preparation.ready.send(false).unwrap();
        assert_eq!(
            bounded(result).await.unwrap(),
            Err(FocusError::Adapter(Error::RequestFailed))
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Unsupported hosts must not invent a peer PID or silently run focus.
        assert!(bounded(preparation).await.is_err());
        assert_eq!(
            bounded(result).await.unwrap(),
            Err(FocusError::Adapter(Error::InvalidConfiguration))
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(30), rpc.fill_buf())
            .await
            .is_err()
    );
    send(&mut stream, status(1, 10, 100, 1, 0)).await;
    let after = until(&mut rx, |o| o.committed_cursor == Some(1)).await;
    assert_eq!(after.health, Health::Connected);
    assert_eq!(terminal(&after, 10).unwrap().records.len(), 1);
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn focus_uses_authenticated_existing_socket_and_dismissal_is_not_acknowledgement() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(true);
    let mut stream = subscribe(&socket, true, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, true).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let mut done = status(1, 10, 100, 1, 0);
    done["payload"]["records"][0]["state"] = json!("done");
    send(&mut stream, done.clone()).await;
    let before = until(&mut rx, |o| o.committed_cursor == Some(1)).await;
    let target = terminal(&before, 10).unwrap();
    let attention = target.records.values().next().unwrap().attention;
    assert!(attention.unacknowledged());
    let intent = FocusIntent {
        terminal: target.key.clone(),
    };
    let result = focus_request(&focus, intent.clone()).await;
    // No new connection or login: focus inventory must use this authenticated peer.
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let req = request(&mut rpc, "surface.focus").await;
    assert_eq!(
        req["params"],
        json!({"window_id":id(3),"workspace_id":id(4),"surface_id":id(10)})
    );
    reply(
        &mut rpc,
        req,
        json!({"window_id":id(3),"workspace_id":id(4),"surface_id":id(10)}),
    )
    .await;
    let raise = request(&mut rpc, "window.focus").await;
    assert_eq!(raise["params"], json!({"window_id":id(3)}));
    reply(
        &mut rpc,
        raise,
        json!({"window_id":id(3),"window_ref":"window:1"}),
    )
    .await;
    let accepted = bounded(result).await.unwrap().unwrap();
    assert_eq!(accepted.key, intent.terminal);
    assert_eq!(accepted.window_id, Some(id(3)));
    assert_eq!(accepted.workspace_id, id(4));
    assert_eq!(accepted.surface_id, id(10));

    // An unchanged report after RPC acceptance proves focus did not acknowledge.
    done["seq"] = json!(2);
    done["payload"]["snapshot_id"] = json!(id(101));
    send(&mut stream, done).await;
    let after = until(&mut rx, |o| o.committed_cursor == Some(2)).await;
    assert_eq!(
        terminal(&after, 10)
            .unwrap()
            .records
            .values()
            .next()
            .unwrap()
            .attention,
        attention
    );
    let mut dismissed = status(3, 10, 102, 0, 0);
    dismissed["payload"]["event"] = json!("dismissed");
    send(&mut stream, dismissed).await;
    let after = until(&mut rx, |o| o.committed_cursor == Some(3)).await;
    assert_eq!(terminal(&after, 10).unwrap().coverage, Coverage::Current);
    assert!(terminal(&after, 10).unwrap().records.is_empty());
    assert!(
        tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
            .await
            .is_err(),
        "focus opened another connection"
    );
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn closure_while_focus_inventory_awaits_cancels_without_focus_rpc() {
    let socket = Socket::new();
    let (cancel, mut rx, focus, task) = socket.start_with_focus(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let baseline = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    let intent = FocusIntent {
        terminal: terminal(&baseline, 10).unwrap().key.clone(),
    };
    let result = focus_request(&focus, intent).await;
    let _held = request(&mut rpc, "window.list").await;
    send(&mut stream, closed(1)).await;
    // Publication is a barrier: the close frame was consumed while inventory waits.
    bounded(rx.recv()).await.unwrap();
    assert_eq!(bounded(result).await.unwrap(), Err(FocusError::Unavailable));
    // Dropping the held request closes its socket: no stale inventory response
    // can trigger surface.focus, and normal observation reconnects conservatively.
    eof(&mut rpc).await;
    cancel.cancel();
    assert_eq!(bounded(task).await.unwrap(), Err(Error::Cancelled));
}

#[tokio::test]
async fn subscribes_and_authenticates_both_sockets_buffers_status_and_requeries_lifecycle_race() {
    let socket = Socket::new();
    let (cancel, mut rx, task) = socket.start(true);
    // The first socket must subscribe before the request socket even connects:
    // no inventory response can accidentally establish a pre-subscription baseline.
    let mut stream = socket.accept().await;
    authenticate(&mut stream, true).await;
    request(&mut stream, "events.stream").await;
    assert!(
        tokio::time::timeout(Duration::from_millis(30), socket.listener.accept())
            .await
            .is_err(),
        "request socket opened before subscription acknowledgement"
    );
    send(&mut stream, json!({"type":"ack","protocol":"cmux-events","version":1,"boot_id":id(1),"subscription_id":id(2),"heartbeat_interval_seconds":1,"replay_count":0,"filters":{"names":EVENT_NAMES,"categories":[]},"resume":{"after_seq":null,"requested_after_seq":0,"oldest_seq":1,"latest_seq":0,"next_seq":1,"gap":false,"restore_gap":false}})).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, true).await;
    let first = request(&mut rpc, "window.list").await;
    send(&mut stream, status(1, 10, 100, 1, 0)).await;
    let mut lifecycle = status(2, 10, 101, 0, 0);
    lifecycle["name"] = json!("surface.moved");
    send(&mut stream, lifecycle).await;
    // Output barriers prove these events were consumed while inventory was held.
    for _ in 0..3 {
        let o = bounded(rx.recv()).await.unwrap();
        assert!(terminal(&o, 10).is_none());
    }
    // Wait for both event publications (Connecting + Connected precede them).
    let o = bounded(rx.recv()).await.unwrap();
    assert!(terminal(&o, 10).is_none());
    assert_eq!(o.committed_cursor, Some(0));
    inventory(&mut rpc, first).await;
    let second = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, second).await;
    let o = until(&mut rx, |o| terminal(o, 10).is_some()).await;
    assert_eq!(o.committed_cursor, Some(2));
    assert_eq!(terminal(&o, 10).unwrap().coverage, Coverage::Current);
    assert_eq!(terminal(&o, 10).unwrap().records.len(), 1);
    assert_eq!(terminal(&o, 11).unwrap().coverage, Coverage::Unknown);
    send(&mut stream, status(3, 11, 102, 33, 0)).await;
    let o = bounded(rx.recv()).await.unwrap();
    assert_eq!(o.committed_cursor, Some(2));
    assert_eq!(terminal(&o, 11).unwrap().coverage, Coverage::Unknown);
    assert!(terminal(&o, 11).unwrap().records.is_empty());
    send(&mut stream, status(4, 11, 102, 33, 1)).await;
    let o = until(&mut rx, |o| o.committed_cursor == Some(4)).await;
    assert_eq!(terminal(&o, 11).unwrap().coverage, Coverage::Current);
    assert_eq!(terminal(&o, 11).unwrap().records.len(), 33);
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn polling_backpressure_keeps_both_connections_and_reaches_baseline() {
    let socket = Socket::new();
    let (cancel, mut rx, task) = socket.start(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let first = request(&mut rpc, "window.list").await;
    send(
        &mut rpc,
        json!({"id":first["id"],"ok":false,"error":{
        "code":"rate_limited","data":{"retry_after_ms":50}}}),
    )
    .await;
    let retry = request(&mut rpc, "window.list").await;
    assert!(retry["id"].as_u64().unwrap() > first["id"].as_u64().unwrap());
    assert_eq!(retry["params"], first["params"]);
    inventory(&mut rpc, retry).await;
    loop {
        let observation = bounded(rx.recv()).await.unwrap();
        assert!(observation.failure.is_none());
        assert_ne!(observation.health, Health::Disconnected);
        if terminal(&observation, 10).is_some() {
            break;
        }
    }
    send(&mut stream, status(1, 10, 100, 1, 0)).await;
    let observation = until(&mut rx, |o| o.committed_cursor == Some(1)).await;
    assert_eq!(
        terminal(&observation, 10).unwrap().coverage,
        Coverage::Current
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), socket.listener.accept())
            .await
            .is_err(),
        "polling backpressure caused reconnection"
    );
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn repeated_interrupted_replay_falls_back_to_unknown_instead_of_looping() {
    let socket = Socket::new();
    let (cancel, mut rx, task) = socket.start(false);
    let server = async {
        for attempt in 0..4 {
            let mut stream = subscribe(
                &socket,
                false,
                if attempt == 0 { None } else { Some(0) },
                if attempt == 0 { 0 } else { 2 },
                if attempt == 0 { 0 } else { 2 },
            )
            .await;
            let mut rpc = socket.accept().await;
            authenticate(&mut rpc, false).await;
            if attempt != 0 {
                send(&mut stream, status(1, 10, 100, 33, 0)).await;
            }
            drop(stream);
            let mut discarded = Vec::new();
            bounded((&mut rpc).take(16 * 1024).read_to_end(&mut discarded))
                .await
                .unwrap();
        }
        let mut stream = subscribe(&socket, false, Some(0), 2, 2).await;
        let mut rpc = socket.accept().await;
        authenticate(&mut rpc, false).await;
        send(&mut stream, status(1, 10, 100, 33, 0)).await;
        send(&mut stream, status(2, 10, 100, 33, 1)).await;
        let first = request(&mut rpc, "window.list").await;
        inventory(&mut rpc, first).await;
        tokio::join!(eof(&mut stream), eof(&mut rpc));
    };
    let client = async {
        let mut loss = false;
        loop {
            let observation = bounded(rx.recv()).await.unwrap();
            loss |= observation.failure == Some(Error::SynchronizationLost);
            if observation.committed_cursor == Some(2) && terminal(&observation, 10).is_some() {
                assert!(loss);
                assert_eq!(
                    terminal(&observation, 10).unwrap().coverage,
                    Coverage::Unknown
                );
                assert!(terminal(&observation, 10).unwrap().records.is_empty());
                break;
            }
        }
        cancel.cancel();
        assert_eq!(bounded(task).await.unwrap(), Err(Error::Cancelled));
    };
    tokio::join!(server, client);
}

#[tokio::test]
async fn explicit_slow_consumer_invalidates_known_baseline_and_requires_fresh_snapshot() {
    let socket = Socket::new();
    let (cancel, mut rx, task) = socket.start(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let first = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, first).await;
    until(&mut rx, |o| terminal(o, 10).is_some()).await;
    send(&mut stream, status(1, 10, 100, 1, 0)).await;
    until(&mut rx, |o| {
        o.committed_cursor == Some(1)
            && terminal(o, 10).is_some_and(|t| t.coverage == Coverage::Current)
    })
    .await;
    // Pinned server error shape; this is intentionally a fake-socket test,
    // not evidence that the installed server delivered this error natively.
    send(&mut stream, json!({"type":"error","error":{"code":"slow_consumer","message":"pending event buffer exceeded 1024 events"}})).await;
    let lost = until(&mut rx, |o| o.failure == Some(Error::SynchronizationLost)).await;
    assert_eq!(terminal(&lost, 10).unwrap().coverage, Coverage::Stale);
    assert_eq!(terminal(&lost, 10).unwrap().records.len(), 1);
    tokio::join!(eof(&mut stream), eof(&mut rpc));

    let mut stream = subscribe(&socket, false, Some(1), 2, 1).await;
    // Deliver unsafe retained replay before the new request socket is ready.
    send(&mut stream, status(2, 10, 101, 2, 0)).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    for _ in 0..2 {
        let ignored = until(&mut rx, |o| {
            o.health == Health::Connected && o.committed_cursor == Some(2)
        })
        .await;
        let target = terminal(&ignored, 10).unwrap();
        assert_eq!(target.coverage, Coverage::Stale);
        assert_eq!(
            target.records.len(),
            1,
            "unsafe replay must not become a baseline"
        );
    }
    let first = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, first).await;
    let reconciled = until(&mut rx, |o| {
        o.health == Health::Connected && o.committed_cursor == Some(2)
    })
    .await;
    assert_eq!(terminal(&reconciled, 10).unwrap().coverage, Coverage::Stale);
    send(&mut stream, status(3, 10, 102, 0, 0)).await;
    let fresh = until(&mut rx, |o| {
        o.committed_cursor == Some(3)
            && terminal(o, 10).is_some_and(|t| t.coverage == Coverage::Current)
    })
    .await;
    assert!(terminal(&fresh, 10).unwrap().records.is_empty());
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn cancellation_during_partial_inventory_closes_both_sockets() {
    let socket = Socket::new();
    let (cancel, _rx, task) = socket.start(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    request(&mut rpc, "window.list").await;
    rpc.get_mut().write_all(b"{\"id\":2,").await.unwrap();
    // Also leave a partially read stream frame in the dedicated reader.
    stream
        .get_mut()
        .write_all(b"{\"type\":\"event\",")
        .await
        .unwrap();
    stop(cancel, task, &mut stream, &mut rpc).await;
}

#[tokio::test]
async fn same_boot_reconnect_after_mid_snapshot_resumes_committed_not_received_cursor() {
    let socket = Socket::new();
    let (cancel, mut rx, task) = socket.start(false);
    let mut stream = subscribe(&socket, false, None, 0, 0).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    until(&mut rx, |o| terminal(o, 11).is_some()).await;
    send(&mut stream, status(1, 10, 100, 1, 0)).await;
    until(&mut rx, |o| o.committed_cursor == Some(1)).await;
    send(&mut stream, status(2, 11, 101, 33, 0)).await;
    let o = bounded(rx.recv()).await.unwrap();
    assert_eq!(o.committed_cursor, Some(1));
    assert!(terminal(&o, 11).unwrap().records.is_empty());
    // A later complete snapshot is applied, but cannot move the prefix past 2.
    send(&mut stream, status(3, 10, 102, 0, 0)).await;
    let o = bounded(rx.recv()).await.unwrap();
    assert_eq!(o.committed_cursor, Some(1));
    assert!(terminal(&o, 10).unwrap().records.is_empty());
    // Disconnect between snapshot chunks, after receiving sequence 3.
    drop(stream);
    let o = until(&mut rx, |o| {
        o.health != Health::Connected && o.health != Health::Connecting
    })
    .await;
    assert_eq!(o.committed_cursor, Some(1));
    assert_eq!(terminal(&o, 10).unwrap().coverage, Coverage::Stale);
    eof(&mut rpc).await;
    // Server checks actual events.stream after_seq, not merely output metadata.
    let mut stream = subscribe(&socket, false, Some(1), 4, 3).await;
    send(&mut stream, status(2, 11, 101, 33, 0)).await;
    send(&mut stream, status(3, 10, 102, 0, 0)).await;
    send(&mut stream, status(4, 11, 101, 33, 1)).await;
    let mut rpc = socket.accept().await;
    authenticate(&mut rpc, false).await;
    let req = request(&mut rpc, "window.list").await;
    inventory(&mut rpc, req).await;
    let o = until(&mut rx, |o| {
        o.committed_cursor == Some(4)
            && terminal(o, 11).is_some_and(|t| t.coverage == Coverage::Current)
    })
    .await;
    assert_eq!(terminal(&o, 11).unwrap().records.len(), 33);
    assert_eq!(terminal(&o, 10).unwrap().coverage, Coverage::Current);
    assert!(terminal(&o, 10).unwrap().records.is_empty());
    stop(cancel, task, &mut stream, &mut rpc).await;
}
