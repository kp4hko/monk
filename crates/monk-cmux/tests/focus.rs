#![cfg(unix)]
use monk_cmux::{
    Error,
    focus::{FocusError, FocusResult, focus, raise_window},
    transport::{Options, RequestConnection},
};
use monk_core::{BootId, Incarnation, RuntimeId, RuntimeKey, SurfaceId, TerminalKey};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixListener,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
fn key() -> TerminalKey {
    TerminalKey {
        runtime: RuntimeKey {
            runtime: RuntimeId::from("fake"),
            boot: BootId::from("boot"),
        },
        surface: SurfaceId(id(3).to_string()),
        incarnation: Incarnation::Unverified,
    }
}
struct Socket(PathBuf);
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_dir(self.0.parent().unwrap());
    }
}
type Step = (&'static str, Value, Value);
fn inventory(window: u128, workspace: u128, surface: u128, kind: &str) -> Vec<Step> {
    // Target is in the SECOND window. First has a tempting different terminal.
    vec![
        (
            "window.list",
            json!({}),
            json!({"windows": [{"id": id(10)}, {"id": id(window)}]}),
        ),
        (
            "workspace.list",
            json!({"window_id": id(10)}),
            json!({"workspaces": [{"id": id(11)}]}),
        ),
        (
            "surface.list",
            json!({"window_id": id(10), "workspace_id": id(11)}),
            json!({"surfaces": [{"id": id(12), "pane_id": id(13), "type": "terminal"}]}),
        ),
        (
            "workspace.list",
            json!({"window_id": id(window)}),
            json!({"workspaces": [{"id": id(workspace)}]}),
        ),
        (
            "surface.list",
            json!({"window_id": id(window), "workspace_id": id(workspace)}),
            json!({"surfaces": [{"id": id(surface), "pane_id": id(4), "type": kind}]}),
        ),
    ]
}
fn reply(window: Value, workspace: u128, surface: u128) -> Value {
    json!({"window_id": window, "workspace_id": id(workspace), "surface_id": id(surface),
        "workspace_ref": "workspace:2", "surface_ref": "surface:3", "window_ref": null})
}
fn request(window: u128, workspace: u128, result: Value) -> Step {
    (
        "surface.focus",
        json!({"window_id": id(window), "workspace_id": id(workspace), "surface_id": id(3)}),
        result,
    )
}
fn failure(code: &str) -> Value {
    json!({"fake_error": code})
}

async fn run(
    steps: Vec<Step>,
    key: TerminalKey,
    options: Options,
    cancelled: bool,
) -> Result<monk_cmux::focus::FocusResult, FocusError> {
    run_operation(steps, key, options, cancelled, None).await
}

async fn run_operation(
    steps: Vec<Step>,
    key: TerminalKey,
    options: Options,
    cancelled: bool,
    selected: Option<FocusResult>,
) -> Result<FocusResult, FocusError> {
    tokio::time::timeout(Duration::from_secs(5), async {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "monk-focus-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).unwrap();
        let socket = Socket(dir.join("s"));
        let listener = UnixListener::bind(&socket.0).unwrap();
        let server = tokio::spawn(async move {
            let mut peer = BufReader::new(listener.accept().await.unwrap().0);
            for (method, params, result) in steps {
                let mut line = String::new();
                assert!(peer.read_line(&mut line).await.unwrap() > 0);
                let wire: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(wire["method"], method);
                assert_eq!(wire["params"], params);
                if result == json!({"stall": true}) {
                    line.clear();
                    assert_eq!(peer.read_line(&mut line).await.unwrap(), 0);
                    return;
                }
                let response = if let Some(code) = result.get("fake_error") {
                    let mut error = json!({"code": code, "message": "private server text"});
                    if code == "rate_limited" {
                        error["data"] = json!({"retry_after_ms": 1});
                    }
                    json!({"id": wire["id"], "ok": false, "error": error})
                } else {
                    json!({"id": wire["id"], "ok": true, "result": result})
                };
                peer.get_mut()
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .unwrap();
            }
            // Any unexpected retry/fallback fails, rather than silently accepting it.
            let mut extra = String::new();
            assert_eq!(peer.read_line(&mut extra).await.unwrap(), 0);
        });
        let cancel = CancellationToken::new();
        let mut conn = RequestConnection::connect(&socket.0, options, &cancel)
            .await
            .unwrap();
        if cancelled {
            cancel.cancel();
        }
        let result = if let Some(selected) = selected {
            raise_window(&mut conn, &selected, &cancel)
                .await
                .map(|()| selected)
        } else {
            focus(&mut conn, &key, &cancel).await
        };
        drop(conn);
        server.await.unwrap();
        result
    })
    .await
    .expect("fake server stalled")
}

#[tokio::test]
async fn explicit_raise_requires_exact_returned_window_and_never_retries() {
    let selected = FocusResult {
        key: key(),
        window_id: Some(id(1)),
        workspace_id: id(2),
        surface_id: id(3),
    };
    for (response, expected) in [
        (
            json!({"window_id":id(1),"window_ref":"window:1"}),
            Ok(selected.clone()),
        ),
        (
            json!({"window_id":id(10)}),
            Err(FocusError::Adapter(Error::Incompatible)),
        ),
        (json!({}), Err(FocusError::Adapter(Error::Incompatible))),
        (
            failure("not_found"),
            Err(FocusError::Adapter(Error::RequestFailed)),
        ),
        (
            failure("rate_limited"),
            Err(FocusError::Adapter(Error::RateLimited {
                retry_after_ms: 1,
            })),
        ),
    ] {
        let steps = vec![("window.focus", json!({"window_id":id(1)}), response)];
        assert_eq!(
            run_operation(
                steps,
                key(),
                Options::default(),
                false,
                Some(selected.clone())
            )
            .await,
            expected
        );
    }
    let mut unknown_window = selected;
    unknown_window.window_id = None;
    assert_eq!(
        run_operation(
            vec![],
            key(),
            Options::default(),
            false,
            Some(unknown_window)
        )
        .await,
        Err(FocusError::Adapter(Error::Incompatible))
    );
}

#[tokio::test]
async fn exact_second_window_and_nullable_source_reply() {
    for window in [json!(id(1)), Value::Null] {
        let mut steps = inventory(1, 2, 3, "terminal");
        steps.push(request(1, 2, reply(window.clone(), 2, 3)));
        let result = run(steps, key(), Options::default(), false).await.unwrap();
        assert_eq!(result.key, key());
        assert_eq!(
            result.window_id,
            if window.is_null() { None } else { Some(id(1)) }
        );
        assert_eq!(result.workspace_id, id(2));
        assert_eq!(result.surface_id, id(3));
    }
}
#[tokio::test]
async fn move_refreshes_all_windows_and_retries_only_same_uuid_once() {
    let mut steps = inventory(1, 2, 3, "terminal");
    steps.push(request(1, 2, failure("not_found")));
    steps.extend(inventory(5, 6, 3, "terminal"));
    steps.push(request(5, 6, reply(json!(id(5)), 6, 3)));
    assert!(run(steps, key(), Options::default(), false).await.is_ok());
    let mut steps = inventory(1, 2, 3, "terminal");
    steps.push(request(1, 2, failure("not_found")));
    steps.extend(inventory(1, 2, 3, "terminal"));
    steps.push(request(1, 2, failure("internal_error")));
    assert_eq!(
        run(steps, key(), Options::default(), false).await,
        Err(FocusError::Adapter(Error::RequestFailed))
    );
}
#[tokio::test]
async fn absent_replaced_or_nonterminal_never_falls_back() {
    for (surface, kind) in [(9, "terminal"), (3, "browser")] {
        for retry in [false, true] {
            let mut steps = Vec::new();
            if retry {
                steps.extend(inventory(1, 2, 3, "terminal"));
                steps.push(request(1, 2, failure("not_found")));
            }
            steps.extend(inventory(1, 2, surface, kind));
            assert_eq!(
                run(steps, key(), Options::default(), false).await,
                Err(FocusError::Unavailable)
            );
        }
    }
}
#[tokio::test]
async fn schema_and_identity_mismatches_are_not_retried() {
    let good = reply(json!(id(1)), 2, 3);
    let mut bad = vec![Value::Null, json!({"focused": true})];
    for field in ["window_id", "workspace_id", "surface_id"] {
        let mut missing = good.clone();
        missing.as_object_mut().unwrap().remove(field);
        bad.push(missing);
        for value in [
            json!(id(99)),
            json!(Uuid::nil()),
            json!("surface:1"),
            json!(42),
        ] {
            let mut value_reply = good.clone();
            value_reply[field] = value;
            bad.push(value_reply);
        }
        if field != "window_id" {
            let mut null = good.clone();
            null[field] = Value::Null;
            bad.push(null);
        }
    }
    for result in bad {
        let mut steps = inventory(1, 2, 3, "terminal");
        steps.push(request(1, 2, result));
        assert_eq!(
            run(steps, key(), Options::default(), false).await,
            Err(FocusError::Adapter(Error::Incompatible))
        );
    }
}
#[tokio::test]
async fn errors_other_than_focus_request_failed_are_not_retried() {
    for (code, expected) in [
        ("auth_required", Error::AuthenticationRequired),
        ("auth_failed", Error::AuthenticationFailed),
        ("access_denied", Error::Denied),
        ("method_not_found", Error::Incompatible),
        ("rate_limited", Error::RateLimited { retry_after_ms: 1 }),
    ] {
        let mut steps = inventory(1, 2, 3, "terminal");
        steps.push(request(1, 2, failure(code)));
        assert_eq!(
            run(steps, key(), Options::default(), false).await,
            Err(FocusError::Adapter(expected))
        );
    }
    assert_eq!(
        run(
            vec![("window.list", json!({}), failure("not_found"))],
            key(),
            Options::default(),
            false
        )
        .await,
        Err(FocusError::Adapter(Error::RequestFailed))
    );
    assert_eq!(
        run(vec![], key(), Options::default(), true).await,
        Err(FocusError::Adapter(Error::Cancelled))
    );
    let mut steps = inventory(1, 2, 3, "terminal");
    steps.push(request(1, 2, json!({"stall": true})));
    assert_eq!(
        run(
            steps,
            key(),
            Options {
                deadline: Duration::from_millis(100),
                ..Options::default()
            },
            false
        )
        .await,
        Err(FocusError::Adapter(Error::Timeout))
    );
}
#[tokio::test]
async fn invalid_keys_send_nothing() {
    for surface in ["surface:1".to_owned(), Uuid::nil().to_string()] {
        let mut k = key();
        k.surface = SurfaceId(surface);
        assert_eq!(
            run(vec![], k, Options::default(), false).await,
            Err(FocusError::Adapter(Error::InvalidConfiguration))
        );
    }
    let mut k = key();
    k.incarnation = Incarnation::Verified("unsupported".into());
    assert_eq!(
        run(vec![], k, Options::default(), false).await,
        Err(FocusError::Adapter(Error::InvalidConfiguration))
    );
}
