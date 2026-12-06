# Step 2 — core state and coverage

Implemented in `crates/monk-core`, using only the standard library. No Rune,
socket, async-runtime, OSC parser, or wire-format dependencies are introduced.

## Adapter contract

- Register `Update::Runtime` with an adapter/runtime-instance ID, boot ID, and
  independent capabilities. Registering the same boot updates capabilities without
  losing state; registering a new boot drops the old inventory and records.
  The adapter must reject historical boot frames rather than registering them as
  the active runtime. IDs are opaque normalized handles; UUID/schema validation
  belongs in the adapter.
- Deliver ordered topology upserts with surface identity and mutable UUID route.
  Moves and label changes preserve records. A verified incarnation change resets
  them. `TopologyRemove` means confirmed closure, **not** cmux's move-related
  status `removed`. Resolve topology races before sending these updates.
- New surfaces start unknown. Send `ReplaceRecords` only for fully assembled,
  validated record sets, including authoritative empty sets. It replaces the
  entire map; core does not apply clear/subtree deltas or partial chunks.
- `Baseline`, `Replay`, and `Live` origins are mandatory. Attention effects are
  emitted only for live transitions with a preceding current baseline and healthy
  connection. First complete snapshots establish attention for display without
  emitting live transition effects. These effects are not desktop notifications.
- Send `Invalidate` on synchronization loss. Disconnect/non-connected health also
  makes existing baselines stale. Neither reconnect, topology refresh, capability
  changes nor heartbeats restore coverage. Establish connected health before
  applying reconciled baseline/replay replacements; snapshots received while
  disconnected remain stale.
- Invalid normalized updates return errors without mutation. The adapter must
  invalidate coverage on relevant malformed/lost wire data; an error is not sync
  success. Core caps runtimes at 32, surfaces per runtime at 4096, and records per
  surface at 256, and rejects duplicate record IDs and invalid normalized progress.
  Adapter decoding must additionally bound frame/string/buffer sizes.
- `updated_seq` is preserved as ordering metadata only. Core uses no wall clock,
  timeout-to-idle, record sequence as cursor, or terminal liveness inference.

## Attention and projection policy

Attention generations and acknowledgements are independent of reported records.
Entering blocked/done/error or changing blocked kind assigns a fresh generation;
progress/sequence-only reports preserve it. Explicit acknowledgement must identify
that exact generation. It does not remove a record. Blocked remains Needs You
even when acknowledged. Focus resolution never acknowledges anything.

After an uncertain baseline invalidation, the next full snapshot establishes fresh
attention generations without live effects, even for an identical state. A record
could have cleared and re-entered while history was missing, so an old acknowledgement
must not suppress it. Same-boot replay without loss preserves unchanged generations.
All generations are in-memory only.

Projection selects unacknowledged error, blocked, unseen done, working, then idle;
acknowledged done/error remain visible as other known state. Child counts and nearest
existing slash-path parents are retained, so an idle root cannot hide blocked
children. Counts are per terminal, not per record. Missing progress stays absent.
Confirmed empty is not idle or unknown. Stale rows retain their last-known summary
but enter Status Unknown and contribute to no current-state counts.

`View::sources` exposes health and capabilities even with zero inventory.
`all_discovered_current` describes observed baselines only; it is **not** a claim
that the runtime supports complete status queries. Stock cmux still needs the live
preview notice and source capability disclosure.

## Previous-step compatibility gate

The tested cmux 0.65.2 build has no reliable incarnation token. Its adapter must
use `Incarnation::Unverified`, not an invented generation. Core refuses all explicit
acknowledgements for those terminals, and projects both acknowledgement support and
replacement-safe focus as false. This gates acknowledgement inheritance rather
than claiming silent respawn is detected.

`resolve_focus` supports the limited preview's exact UUID routing, resolves mutable
routes from the current registry, and rejects closed/observably replaced identities.
For unverified incarnations it **cannot** distinguish a silent same-UUID replacement;
UI must expose `replacement_safe_focus = false`. Native foreground focus is still
untested and is not certified by protocol capability or successful resolution.
The adapter must revalidate/retry the same identity at execution time in step 6.

Verified-incarnation isolation tests demonstrate the core contract only; they do
not count as a stock-cmux respawn acceptance pass.

## Validation

Fourteen headless integration tests (including table-driven cases) in
`crates/monk-core/tests/` cover
replacement at 0/1/32/33/256 records, malformed replacement atomicity, child grouping,
priority, session counting, coverage/health, baseline/replay/live transitions,
acknowledgement generations, recovery, mutable routes, boot/incarnation/record
isolation, focus capability, and the unverified-incarnation gate.

Run `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets
--locked -- -D warnings`. Native UI/socket/replay assembly validation remains in
later steps; no new native acceptance result is claimed here.
