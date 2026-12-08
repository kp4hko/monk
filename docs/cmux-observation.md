# cmux observation — step 4

Implemented against the step-0/3 pin: cmux 0.65.2 build 113, source
`12023d89feb5425c766ba05e8d8e4cfc176e3991`. This is a headless adapter implementation,
not a claim that the packaged Rune app observes cmux yet. Native status/chunk, same-boot
replay, retention gap, workspace moves/closure, prompt/focus cleanup and an authorized
real restart with quiet unknown surfaces, plus attached-process exit/closure pass.
Native deliberately bounded local overflow and complete fresh-baseline recovery also pass.
Default-capacity stress passes both direct live-burst handling and forced overflow using
unmodified native replay through a controlled read-only burst proxy. Cross-window moves
preserve the same marked current identity in both directions; Rust Password-mode observation,
bad-password rejection and revocation also pass. The explicit server slow-consumer probe was
executed but returned EOF, not an error frame: that native signaling gate is **not passed**.
Monk's explicit-error invalidation/recovery has an end-to-end fake Unix-server regression.
See `macos-step4-results-2026-12-06.md` and `cmux-stream-backpressure.md` for the precise
completion boundary. Captures are projected evidence, not full wire frames.

## Modules and boundary

- `crates/monk-cmux/src/stream.rs`: separate socket, independent capability/authentication
  handshake, `events.stream` takeover, raw acknowledgement validation, typed frames,
  bounded newline framing, cancellation-safe reads and heartbeat deadline.
- `reconcile.rs`: deterministic in-memory state machine owning `monk_core::Core`.
  Tracks received versus committed cursor, pending applied-prefix barriers, atomic
  status assemblies, topology reconciliation and recovery. No socket dependencies.
- `observer.rs`: background Tokio worker, bounded reader/output channels, subscribe
  before inventory, lifecycle-generation checked enumeration, retries with jitter.
  Dropping/cancelling the worker closes request and stream sockets.

The worker API is `observer::observe(Config, Option<&Password>, &CancellationToken,
Sender<Observation>)`. Resolve socket discovery once and supply the resulting path
and a stable runtime ID through `Config::new`. It never chooses another installation
on reconnect. Passwords remain borrowed in memory, never read from settings or logged.
The independently authenticated request connection is used only for topology here.
Native staged-move validation exposed cmux's per-connection polling token bucket (burst 9,
100 ms refill at the pin). The client honors validated `retry_after_ms` backpressure for
window/workspace/surface list queries on the same connection, bounded by one total request
deadline. It never automatically retries mutations, focus, or login.

Output includes ordered reduced core states, connection health (even before a boot
is known), the committed cursor, and an optional fixed/redacted failure classification. Consume through a bounded channel; coalesce only
rendering, not reducer inputs. Output backpressure has a deadline: an unresponsive
consumer causes failure rather than unbounded memory growth. No desktop notifications
or focus/acknowledgement actions are performed.

## Wire and reconciliation decisions

Name-only filters include status and window/workspace/pane/surface lifecycle events.
No category filter is supplied: upstream ANDs categories with names. The acknowledgement
must echo the requested filters and supported protocol. Sequence gaps from filters are
normal. Heartbeats establish stream health only and never advance the applied cursor.

The pinned status serializer supplies workspace and surface UUIDs, **not window/pane**;
those envelope fields are null. Optional supplied route fields are validated when present,
while inventory supplies the mutable full route. Ambiguous/new routes and lifecycle
changes trigger another all-window query. Any lifecycle/ambiguous-route event consumed
during enumeration invalidates that pass; eight consecutive raced passes cause a retry
rather than trusting a mixed inventory. Future lifecycle events can require more queries:
there is no server-side atomic inventory fence.

Discovered surfaces start unknown. Chunk metadata, 32-record boundaries, totals,
indices, unique IDs, addressed-record consistency and optional route metadata must agree.
The addressed record is never applied separately. A complete snapshot replaces the whole
set, including authoritative empty. Progress is normalized from source 0–100 to core 0–1.
Prompt/exit/dismissal/clear follow the resulting sets; there is no status timeout.
`removed` is a topology reconciliation signal, not proof of closure or a new incarnation;
`adopted` updates the same UUID at its new route. Only reconciled inventory removes it.

Default limits: 256 simultaneous assemblies, 4,096 pending events, 8 MiB aggregate pending
payloads, 256 KiB per payload, 30-second pending expiry, and 4,096 terminal surfaces.
The worker additionally bounds stream lines to 16 KiB and its input queue to 64 frames.
Complete snapshots behind an unfinished cursor barrier release their retained payload
budget, while the lightweight cursor barriers remain bounded.

## Recovery

Cursor and matching state exist only in this process. A reconnect discards unfinished
assemblies and replays again after the committed prefix, never after merely received chunks.
Unrelated complete events cannot commit past an incomplete assembly. Once all advertised
replay and topology barriers are applied, the acknowledgement high-water resolves any
filtered tail even if no matching event occupies that sequence.

On safe same-boot replay, previously known baselines (including confirmed empty) become
current only after replay and topology are coherent; unknown surfaces remain unknown.
Replay/restoration cannot emit live transitions. Quiet known data remains stale until
that gate, and boot changes create a fresh runtime identity.

Retention/restore gaps and changed boots discard unsafe replay as baseline evidence and
wait for complete subsequent snapshots. Historical replay from other boots never supplies
current records. A `restore_pending` acknowledgement is rejected with a retryable disconnect:
upstream can deliver historical events after such an ack with `replay_count=0`, so that
connection has no trustworthy replay/live boundary.

Truncated relevant events, invalid chunk assemblies, expiry, slow-consumer errors, local
queue/budget overflow, and interrupted stream lines invalidate current coverage and retry.
`SynchronizationLost` distinguishes retryable semantic loss from `Incompatible` wire/schema
failures. Invalid required fields/protocol and authentication failures stop the worker
with actionable errors; rejected credentials are never automatically resubmitted.
Denial during initial connection/authentication also stops immediately. Denial on a
previously established session permits one fresh-session attempt using the normal backoff.
Another denial stops the worker, even if the fresh session authenticated successfully;
a 30-second established session replenishes this recovery budget. Explicit Retry starts
a new observer and budget. Full-session recovery never replays a pane activation: its
original caller receives the failure and queued activations are rejected across session
boundaries. Before any activation is sent, read-only focus inventory can instead replace
only a stale request socket once and continue the same click without interrupting the
healthy event stream or discarding status; see `cmux-focus.md`.
Transient retries use exponential jitter from 125–250 ms initially,
capped at 30 seconds; a 30-second session resets the backoff. No cursor is persisted. Three interrupted advertised replays with no committed-prefix
progress are also synchronization loss, preventing an endless replay loop on the pinned
server's backpressure limitation; see `cmux-stream-backpressure.md`. The next acknowledgement
advances to its high-water with unknown/stale coverage, never a recovered-baseline claim.

Stock cmux's silent same-UUID respawn limitation remains unchanged: incarnations are
`Unverified`, acknowledgements remain gated by core, and inventory/status snapshots cannot
prove terminal-process continuity. See `compatibility.md` and `cmux-0.65.2-source.md`.

## Checks and smoke command

```sh
cargo test --workspace --locked
cargo clippy -p monk-cmux -p monk-core --all-targets --locked -- -D warnings
cargo run -p monk-cmux --example observe -- --socket /absolute/path/to/cmux.sock
```

The example is read-only Automation mode and prints aggregate coverage/health/cursor,
fixed error classifications and aggregate added/moved/removed identity counts,
not raw replies, record IDs, titles, commands or terminal content. Omit `--socket` to use
validated supported discovery paths. Ctrl-C stops the process. Password-mode API behavior
is tested with fake sockets; the example deliberately does not collect credentials.

Deterministic tests cover 0/1/32/33/256 records, every interruption boundary of eight-chunk
snapshots with interleaved other-surface events, filtered replay tails, all-or-nothing
replacement, route/lifecycle races, confirmed closure, retention/boot/restore uncertainty,
legacy-boot replay, stale/unknown recovery, truncation, duplicate/inconsistent chunks,
expiry and aggregate limits. Fake-socket worker tests check independent authentication,
subscribe-before-inventory ordering, buffering/requery, null route metadata, mid-snapshot
resume, partial-line interruption, overflow recovery and cancellation of both sockets.

Native evidence is recorded separately in `macos-step4-results-2026-12-06.md`; the complete
Recovery and Status matrix is not yet passed. The opt-in `check_live_replay` example takes
the first event sequence of the fixture's final 256-record snapshot and checks interruptions
at 0–8 chunks plus confirmed-empty quiet recovery against retained real events. Run only
while that disposable terminal still exists, after the generator finishes, with a retained
no-gap cursor. It is read-only Automation mode, seeds unknown test state explicitly, and
takes approximately eight minutes to allow upstream subscriber cleanup between checks.
Rune integration is step 5; exact focus is step 6.
