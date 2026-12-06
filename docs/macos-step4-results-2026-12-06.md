# Native step-4 checks — 2026-12-06

## Scope and environment

Agent-run from the user's Ghostty-hosted session, independently of cmux. No terminal
input was injected and no cmux settings or credentials were accessed. Initial checks were
read-only; the later restart check used the user's explicit approval for normal quit and
relaunch (no force kill). User-triggered disposable-terminal reports/moves/closes are
identified below. This validates the headless adapter, not the packaged Rune integration.

- macOS 27.2.1 (26B131), arm64.
- Rust 1.100.1 (20ddd0171), Cargo 1.100.1; deployment target 14.0 for workspace checks.
- cmux 0.65.2 build 113, installed `CMUXCommit=12023d89f`, matching the recorded pin.
- HEAD `8d70a3be671f72cd9c0765c30d4317c037ab42ac` plus dirty/untracked step-4 changes.
- Cargo.lock SHA-256 `2cabdb85552507535213cd38952c1d1c8137e7a9a8a1a13f79cb7cbf06c9179d`.
- Actual access mode confirmed Automation via an allowlisted read-only capabilities probe.

## Automated results

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS |
| `MACOSX_DEPLOYMENT_TARGET=14.0 cargo test --workspace --locked` | PASS: 88 unit/integration tests and one doctest |
| `MACOSX_DEPLOYMENT_TARGET=14.0 cargo clippy --workspace --all-targets --locked -- -D warnings` | PASS |
| `cargo build --locked -p monk-cmux --examples` | PASS |
| Status and lifecycle fixture verifiers | PASS, existing projected live fixtures |
| `python3 -m unittest discover -s scripts/tests` | PASS: 14 tests |

Cargo still reports the existing unused `monk-cmux` workspace dependency warning; this
is not a warning-free-build claim. Fake-socket/replay tests ran natively on macOS, but
remain simulations rather than real cmux fault/lifecycle evidence.

## Live read-only results

| Check | Result |
| --- | --- |
| Implicit discovery from Ghostty | PASS for this installation; no cmux environment variables were present |
| Rust observer, direct connection | PASS: stayed connected for 38 seconds; two discovered terminals remained unknown/current=0/stale=0 through heartbeats |
| Protocol/capabilities | PASS: socket v2, Automation mode; real stream ack accepted by Rust client |
| Explicit nonexistent socket | PASS: not-found error; did not reroute to running cmux |
| Explicit regular file | PASS: invalid-configuration error; no fallback |
| Retained stream replay requested after sequence zero | PASS: 2,633 real status frames consumed in memory, no other-boot frames; raw payloads not logged/saved |
| Real retention gap | Initial probe had no gap; subsequent natural log rotation exposed a real gap and the native test below PASSED |
| Controlled transport interruption against real cmux | PASS: temporary owned Unix proxy disconnected only the observer's first stream at a heartbeat; worker reported disconnected, reconnected with an applied cursor, received a same-boot/no-gap ack and a second heartbeat |
| Quiet coverage after reconnect | PASS: both quiet terminals remained unknown; reconnect/heartbeat did not invent baselines |

The proxy passed real cmux bytes unchanged and only interrupted its own stream connection.
It did not restart cmux or alter sessions. That proxy run validates real socket reconnect
with no status baseline. The subsequent user-generated scenario and replay harness below
add real mid-chunk and known-empty-baseline recovery evidence.

One initial proxy assertion incorrectly required the reconnect cursor to equal the first
ack's high-water even if a real lifecycle event intervened. That harness assumption was
relaxed to allow later applied events; the subsequent run passed. Similarly the absent-path
smoke assertion was corrected to expect the CLI's discovery error before worker startup,
not a worker health line. Neither required a production implementation change.

## User-generated status and real retained replay

The user ran the synthetic fixture in a disposable terminal after the observer/capture
acknowledged. Both listeners have been stopped. Local evidence remains under
`target/native-step4-t54k_1pa/` (not committed; aggregate observer output and allowlisted
synthetic records only, not raw wire replies).

- PASS: 1,233 event frames, 336 complete snapshots, zero capture failures/omissions.
- PASS: 0/1/32 records used one chunk, 33 used two, 256 used eight; full fixture verifier
  passed root/child, indeterminate progress, replacement, subtree clear and final empty.
- PASS: Rust observer went from three unknown terminals to two unknown plus one current;
  the test terminal remained current after final empty. No status-run incompatibility or
  overflow occurred; stderr was empty.
- The full listener lifetime recorded one disconnected/recovered cycle **before** the
  generator established a baseline. Its cause is not available in aggregate output; do
  not describe the whole lifetime as uninterrupted. Later lifecycle-triggered inventory
  refreshes advanced the applied cursor without changing coverage counts.
- PASS: `cargo run --locked -p monk-cmux --example check_live_replay -- 4862` replayed the
  real retained final 256-record snapshot and its subsequent clear. All nine interruption
  boundaries (0 through 8 consumed chunks) passed same-boot/no-gap reconnection, committed
  prefix checks, complete empty-baseline establishment and a second quiet reconnect.

The read-only replay harness seeds an explicitly unknown state at a historical cursor;
this is controlled test setup, not a production bootstrap completeness claim. It drains
replay before querying topology, uses fresh independently checked request sockets, and
allows 16 seconds after stream closure for upstream heartbeat-based subscriber cleanup.
Early harness attempts which left replay unread, reused an idle request socket, or opened
many subscriptions rapidly encountered generic request failures, disconnection or timeout.
After those harness changes all nine boundaries passed; no production adapter change was
made. Do not infer the exact upstream cause of each early failure from aggregate errors.
The ordinary observer instead drains through its dedicated reader while inventory runs.

## Prompt and focus cleanup through live observation

The user ran `cmux-lifecycle-fixture.py` in the same disposable terminal, returned to the
shell prompt, switched to Ghostty, refocused the test terminal, then returned to Ghostty.
The allowlisted capture verifier passed all nine complete one-chunk snapshots: six reports,
one clear, one `transient_drop`, and one `dismissed`. Working/blocked children disappeared
on prompt cleanup; done/error records persisted until focus dismissal; the idle root remained.
Zero capture failures/omissions. The Rust observer established one current terminal while
two others remained unknown; stderr was empty. Aggregate coverage is not a record-level UI
assertion, but the live wire sets and deterministic reducer/lifecycle checks agree.

Evidence: `target/native-step4-lifecycle-ake3w3bt/` (local only). Both listeners are stopped.
Its full lifetime included one automatically recovered disconnect; aggregate diagnostics
do not establish the cause. This checks shell-prompt cleanup and focus dismissal, not
termination/respawn of the attached terminal process or Monk-initiated exact focus.

## First interactive topology pass

The user opened/closed a temporary terminal, moved the original test terminal to another
workspace, and closed it. Cross-window movement could not be performed and is UNRUN.
The aggregate observer compared core terminal keys/routes in memory without logging UUIDs
or labels. It recorded initial total=3, one addition to total=4 and one removal back to 3;
no moved-same-identity delta was observed. Two disconnected/recovered cycles occurred,
with empty stderr. These aggregates alone do not prove the intermediate move was reduced
while the target was still open.

A separate bounded read-only replay of real topology events after the listener's initial
cursor confirmed: temporary surface create/close, a new workspace with its default surface,
the original test surface closed in its old workspace and created with the **same UUID**
in the destination workspace, then final closure of that surface. The source workspace
also closed. This explains the final total=3 despite closing the original test terminal:
the new workspace contributed another default terminal. Source identities/routes were
mapped to ephemeral in-memory pseudonyms before printing; no raw topology payloads were saved.

Evidence: aggregate output under `target/native-step4-topology-2l9xtf25/`; listener stopped.
Source move identity and final removal are evidenced, but a staged live-core move check is
still needed before claiming the observer's move-preservation gate. A fresh bounded listener
is ready under `target/native-step4-topology-staged-5kefcgr4/`.

## Staged move exposed polling-admission bug — fixed

The staged listener discovered the user's new terminal (3→4), but after its workspace
move repeatedly disconnected with the cursor stuck at 4946. Real source events confirmed
the same-UUID move. A read-only native replay reproducer isolated `rate_limited` replies
during repeated topology passes; reconnecting reset the bucket but replay immediately
self-drained it again. The pinned `ControlClientRateLimiter.swift` uses a per-connection
burst of nine polling requests and a 100 ms token refill.

Fixed the request client to honor validated `error.data.retry_after_ms` and retry only
`window.list`, `workspace.list`, and `surface.list` on the **same connection**, with fresh
request IDs, unchanged parameters, and one total request deadline/cancellation boundary.
No mutation, focus or authentication request is automatically retried. Malformed hints
fail closed. Added redacted `Observation.failure` classifications so generic health no
longer hides the error class.

- Before fix: native retained-lifecycle worker test ended in `RequestFailed`, source code
  classified as `rate_limited`.
- After fix: the same retained-event test applied the prefix through 4956 and remained
  connected through its eight-second observation window.
- Adapter suite passes: 81 tests, one opt-in native test ignored by default; the native
  test was separately run and passed. Added six transport admission/cancellation/deadline
  regressions and one worker test proving rate limiting does not force reconnection.
- Adapter all-target Clippy passes. Temporary server-error diagnostics were removed;
  persistent diagnostics contain only fixed error variants and numeric retry hints.

The old listener is stopped. The fixed observer began with four terminals under
`target/native-step4-topology-fixed-a899nf79/`. On the user's subsequent workspace move,
it first recorded one additional terminal from workspace creation (total=5), then
`added=0 moved=1 removed=0 total=5`: the same core terminal identity changed route with
no duplicate or replacement. Workspace move preservation now PASSES. Quiet sessions
remained unknown, as expected. One generic transport disconnect recovered before the
move; no repeating polling-admission loop occurred, and stderr remained empty. After the
user closed only the moved test terminal, the observer recorded
`added=0 moved=0 removed=1 total=4`, with the cursor advancing through 4976. Final staged
closure PASSES. The whole fixed-listener lifetime contained two recovered generic transport
disconnects (not a sustained admission loop); stderr was empty. Listener is stopped.

## Final non-disruptive checks

Natural log retention advanced the oldest available sequence to 881 with latest=4976,
so a read-only `after_seq=0` probe returned a genuine retention gap. The explicitly opted-in
`native_retention_gap_does_not_establish_baselines` Rust test then consumed all 4,096 matching
retained events through the production stream/reconciler. It ignored unsafe replay as
baseline evidence, refreshed topology, and left all existing terminals unknown with empty
records. PASS. No synthetic traffic was emitted to force eviction and no raw payloads
were retained.

Final workspace checks after recovery regressions: 99 unit/integration tests and one doctest pass; the two opt-in
native tests are ignored by default and were each separately run successfully. Workspace
all-target Clippy and tracked diff whitespace checks pass. The initial unused workspace
manifest dependency warning remains. All observation/capture listeners started for these
interactive checks are stopped.

Reproduce the two native tests only on an opted-in Automation-mode installation:

```sh
MONK_LIVE_AFTER_SEQ=4946 cargo test --locked -p monk-cmux \
  native_retained_lifecycle_session -- --ignored --nocapture
cargo test --locked -p monk-cmux \
  native_retention_gap_does_not_establish_baselines -- --ignored --nocapture
```

The first cursor is evidence-specific and eventually expires; select a still-retained
cursor preceding relevant lifecycle events. The test refuses an expired/empty prefix.
The second requires a real gap after zero and otherwise fails rather than claiming a pass.
Both explicitly seed unknown test state and perform only read operations.

## Authorized native restart — PASS

After the user explicitly confirmed restart was safe, an observer was kept running while
cmux received a normal AppleScript quit request and was relaunched through LaunchServices.
No process was force-killed and no terminal commands were sent. The old application exited,
a new PID appeared, and independent acknowledgements compared in memory confirmed a changed
boot identity. Boot IDs/raw responses were not written to evidence.

The first monitor incorrectly accepted removal of the old identities as proof that restored
inventory was ready. It stopped before inventory recovery and reported a failed assertion.
A separate read-only observer then found four unknown terminals. The monitor gate was fixed
to wait for positive inventory on the new boot and a five-second stable connected window;
the normal restart check was repeated under the same approved validation session.

The complete second run passed:

- Before quit: four unknown terminals, connected, cursor 5177.
- While cmux stopped: disconnected and absent were distinct; reconnect backoff continued.
- New boot acknowledgement: all four old identities disappeared, no inherited current status.
- After startup/lifecycle buffering and enumeration: four newly registered unknown terminals,
  current=0/stale=0, cursor 5433; connected state held through the stability window.
- stderr empty; no credential/settings access; observation listener stopped afterward.

Local evidence: `target/native-step4-restart-9723hlwn/` (early monitor failure) and
`target/native-step4-restart-ud4qp0rm/` (complete pass). This directly validates boot change
and recovery for quiet unknown surfaces. Known-record/ack isolation on boot changes remains
additional deterministic core/reconciler evidence, not a native known-record restart claim.

A final contract review also corrected stream `slow_consumer` classification to
`SynchronizationLost`, not an ordinary transport disconnect: it must discard unsafe replay
and require subsequent complete snapshots. The existing fake-stream test covers this;
a corrected real overload attempt was subsequently executed below; it returned EOF,
not the explicit error frame.

## Attached terminal-process exit — PASS

After restart validation, the user explicitly ran the lifecycle generator followed by
`&& exec /usr/bin/true` in a disposable cmux terminal. Unlike the earlier prompt check,
this command chain exits the terminal's shell without returning to a shell prompt.

The allowlisted capture under `target/native-step4-process-exit-vrrivnof/` contains nine
complete snapshots with zero failures/omissions. `transient_drop` at seq 5449 removed
working/blocked records while preserving idle/done/error unchanged. A bounded read-only
source replay confirmed `surface.closed` at seq 5450 for that same marked surface, followed
by its empty `removed` record set at 5451. The source closure origin was not in the probe's
enum allowlist and was classified as `other`; no stronger origin-field claim is made.
The Rust observer removed exactly one session, leaving three unknown terminals/current=0
and advancing through 5454. stderr was empty; one generic transport disconnect recovered.
Both listeners for this scenario are stopped.

## Native overload and bulk-replay investigation

Under `target/native-step4-overload-yb7vnbp7/`, the user emitted another complete fixture:
1,233 event frames, 336 complete snapshots, zero capture failures/omissions, final empty.
Only our standalone observer was paused; cmux and terminals remained running. The observer
was resumed and all original listeners have since been stopped.

The separate non-reading Python probe stopped after two buffered heartbeats, before it
reached events or a server error. This was an inconclusive harness attempt, **not** a
server slow-consumer signaling pass. No further user reports were requested merely to
repeat that inconclusive probe.

The Rust worker instead exposed repeat EOF midway through bulk replay, with no committed
prefix progress. A native reproducer confirmed the failure; pinned source investigation
found a nonblocking/legacy-write mismatch supporting an EAGAIN→EOF mechanism (actual errno
was not traced). See [stream backpressure](cmux-stream-backpressure.md) for precise evidence
and the explicitly gated compatibility limitation.

Implemented conservative escape after three incomplete replay disconnects with no cursor
progress. The real retained-traffic native worker test now passes: two ordinary disconnect
classifications followed by one synchronization loss, then connected/reconciled unknown
coverage. It consumed 2,670 aggregate observations across the attempts. No partial status
was promoted to a complete baseline.

A separate real-traffic replay run with `MONK_LIVE_EVENT_BUFFER=1` observed **two native
local queue overflows** and recovered to reconciled unknown surfaces. This deliberately
lowers the bound; it does not claim default-queue overflow. Both recovery modes were
observed for twelve seconds through the continuous worker loop. The native harness now
consumes output concurrently, avoiding its previous 256-output harness limit on large
replay runs. Added deterministic tests for bounded replay-stall escape and reset on progress.

```sh
MONK_LIVE_AFTER_SEQ=5459 cargo test --locked -p monk-cmux \
  native_retained_lifecycle_session -- --ignored --nocapture
MONK_LIVE_AFTER_SEQ=5459 MONK_LIVE_EVENT_BUFFER=1 cargo test --locked -p monk-cmux \
  native_retained_lifecycle_session -- --ignored --nocapture
```

As before, these historical cursors are local evidence-specific inputs and expire.

### Complete fresh baseline after native overflow — PASS

A final continuous native worker run used that retained prefix, a one-frame input bound,
and one explicitly expected synthetic recovery record. It observed two local overflow
failures, recovered to unknown coverage, and printed readiness. The user then emitted one
idle report in the same disposable terminal. The test required a complete `Current` record
set containing that exact unique record **after** loss, unknown recovery and high-water
advancement; merely reconnecting or replaying the old record sets could not pass it.
`fresh_baseline_recovered=true` was observed and the test cancelled itself normally.

Evidence: `target/native-step4-fresh-recovery-jqdbu635/native-test.log`; the native test passed
with 21 consumed observations, two overflows and one ordinary disconnected classification.
Its process has exited. All standalone observers/probes/captures started for this validation
round are stopped. The user's disposable terminal may still contain the synthetic idle
record; the agent did not clear it or close the terminal.

The native harness accepts `MONK_LIVE_EXPECT_FRESH_RECORD` (a synthetic record ID, not a
credential) to wait up to ten minutes for this explicit opt-in recovery check. This result
establishes complete subsequent-snapshot recovery after native **local** overflow; it does
not turn the inconclusive explicit server slow-consumer probe into a pass.

## Default 64-frame queue stress with native replay — PASS (controlled proxy)

The production worker retained its default 64-frame queue. A temporary read-only proxy
forwarded the real native acknowledgement immediately, collected the complete real replay
in memory, then delivered it as a burst while delaying the actual `window.list` response
by 750 ms. It did not synthesize records, acknowledgements or error frames, and forwarded
only capabilities/topology/subscription requests. Upstream same-UID/executable identity was
verified and its kernel PID pinned; all payloads remained in memory.

Two complete native replays, 1,274 events each (2,548 total), were collected without upstream
truncation. The worker observed two local queue overflows at the actual 64-frame capacity,
then reconnected, refreshed topology and retained unknown/empty status rather than inventing
baselines. The twelve-second native worker test passed. The proxy was stopped and removed
its private socket. This is controlled real-wire stress, not a claim that normal unmodified
cmux traffic naturally overflowed the default queue.

Evidence under `target/native-step4-final-validation/`: `default-buffer-native.log`,
`default-buffer-proxy.json`, `burst-proxy.log`. The ignored native harness supports an
explicit `MONK_LIVE_SOCKET` and `MONK_LIVE_REQUIRE_OVERFLOW=1` for this controlled test.

A secure interactive Rust password-validation example is built at
`target/debug/examples/check_password`; its native run now passes following the user's
manual mode selection and local password entry. It checks executable identity before prompting and pins
all later sockets/reconnects to the verified process generation. A deterministic macOS
regression verifies correct PID admission and wrong-PID rejection before sending any bytes.
Passwords are entered via the existing fail-closed Python getpass helper through an anonymous
pipe; all authentication, stream, topology and observer operations are Rust. No secret is
passed in arguments/environment or written to files. Nineteen Python tooling tests pass.

## Native Rust Password-mode observation and revocation — PASS

The user's external-terminal run produced all twelve expected successful fixed outcomes in
`target/native-step4-final-validation/password-check.log`; `credential-summary.json` confirms
all outcomes passed. It verified the executable peer before secure input, unauthenticated
rejection for both connections, a deliberately wrong password, correct independent request
and stream login in confirmed Password mode, a real heartbeat and complete observer topology
reconciliation. The user manually restored Automation at the probe's prompt. The old Rust
request and stream connections were revoked, a fresh Automation connection succeeded, and
the observer stopped. No stored credentials were read and no mode was changed by the probe.

## Final cross-window and overload validation

The user ran `scripts/check-cmux-step4-native.py --allow-move` for cross-window movement
and one corrected real server-overload attempt. It requires a disposable
cmux terminal, explicit move consent and another surface in the source workspace. It checks
same core identity and a current marked baseline across both window moves, restricts cleanup
to the owned temporary window, and never injects terminal input. The slow-reader drains past
heartbeats until EOF/error/deadline; only an actual `slow_consumer` frame can pass that gate.
The first native helper run stopped during setup before any surface move or overload
attempt: `move_passed=false`, no removed/adopted sets, `slow_probe_outcome=not_started`.
Its owned window was cleaned up and the Rust monitor stopped. This is a failed harness
attempt, not a native move pass. Added bounded destination-startup/inconsistent-inventory
retries, stage/error-class diagnostics and non-overwriting numbered evidence files.

An independent owned-window bootstrap check then verified production-observer registration
of one added surface and removal of exactly that one on normal closure, returning to the
original five surfaces. It recovered a transient request failure during closure. Additional
owned diagnostic windows were normally closed; no force-close was used.

### Cross-window move with marked current baseline — PASS

The rerun completed: `native-ui-check-2.json` and `native-ui-check-2-observer.log` under
`target/native-step4-final-validation/`. It retried one inconsistent inventory during
asynchronous destination startup. The exact marked `TerminalKey` survived both outbound
and return moves with one matching surface identity, a current complete baseline and the
synthetic marker preserved. Both actual window route changes were observed, not inferred
from RPC success. The fast allowlisted-counter capture saw two `removed` record sets and
two `adopted` record sets. Only the newly created default terminal was added; the moved
terminal was not replaced or duplicated. The target returned to its original workspace.
The owned temporary window was normally closed and the Rust monitor stopped.

### Native default-capacity live burst — PASS (no overflow required)

The same run emitted 2,048 rapid alternating working/idle root reports. The independent
fast capture counted 2,054 target status events including move/lifecycle events and reached
the final synthetic sentinel. The production 64-frame worker consumed the live burst through
cursor 8923 with no failure frames and no partial-baseline promotion. This complements the
controlled native-replay proxy test that deliberately forced overflow at the default bound;
it does not claim that this unmodified direct live run overflowed.

### Explicit server slow-consumer signaling — attempted, NOT PASS

A separate real stream with a 4 KiB receive buffer acknowledged live-only subscription,
then stopped reading during the burst. The corrected probe resumed and drained **nine
frames (approximately 8,310 decoded bytes) before transport EOF**, with no `slow_consumer`
frame. It did not stop at heartbeats. EOF is an observed native outcome, not proof that the
server's 1,024-pending-event application queue overflowed or emitted a particular error.
This is consistent with the pinned nonblocking write limitation; actual syscall errno was
not traced. No amount of relabeling this run can make the explicit-error native gate pass.

Added the end-to-end fake Unix-server regression
`explicit_slow_consumer_invalidates_known_baseline_and_requires_fresh_snapshot`: a known
working baseline becomes stale on the exact pinned error shape, old relevant replay is
ignored as baseline evidence even across reconnection/topology refresh, and only a fresh
complete empty snapshot re-establishes current coverage. This passes alongside the native
local-overflow/fresh-baseline and ordinary-EOF recovery checks. It is not a native server
error-frame pass.

### Completion boundary

Step 4's deterministic implementation exit criteria pass, and all four previously listed
native follow-up scenarios have now been exercised. Cross-window movement, Rust Password
observation/revocation and default-capacity stress pass. **The full native matrix is not
all green:** explicit server slow-consumer signaling remains unverified after an executed
EOF-producing overload attempt. Closing it as PASS requires a reproducible genuine error
frame, potentially on a fixed/new compatibility pin; modifying stock cmux is outside this
spike's scope. No additional ordinary fixture rerun is being requested to hide that limit.

No cmux force kill or respawn was attempted. Access-mode changes were performed manually by
the user, never by the tools. Restarts were explicitly user-approved and used normal
quit/relaunch. Silent same-UUID respawn remains contractually unsupported. Rune observation
wiring and exact native focus are later steps, not certified here.
