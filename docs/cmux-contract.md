# cmux contract — step 0 source research

## Scope and verdict

Candidate: `manaflow-ai/cmux` revision **`426550de431b551e5ebd7159722e25b3f979bdad`** ([commit][commit]). This is a source-contract candidate, **not a tested compatibility pin**.

This note is based only on official upstream source and documentation. Pinned files were fetched from GitHub at that exact revision; the public API and 0.65.1 changelog were read as supplementary, unversioned web documentation. No cmux application was installed, built, launched, or contacted. There are **no live captures, sanitized live fixtures, or live-tested claims** here. No adapter is implemented.

| Step-0 question | Source-only conclusion |
| --- | --- |
| Release/build corresponding to candidate | Not established; installed release/build and source mapping remain open. |
| Starting release 0.65.1 | Official notes advertise OSC 7501 and `program_status.changed`; they do not prove this candidate's complete schema exists in 0.65.1. |
| Structured live status | Documented and implemented in the inspected source. |
| Complete startup/recovery status snapshot | No dedicated program-status snapshot query; quiet pre-existing surfaces can remain unknown indefinitely. |
| Reported OSC text | Deliberately absent from status event serialization. |
| Exact surface focus | RPC exists; foreground activation and input delivery from a separately launched app are untested. |
| Terminal incarnation across respawn | **Not reliably exposed by the inspected contract. Identity acceptance remains gated.** |
| External access / Password / revocation | Source paths exist; independent-app behavior is untested. |
| Rune/native shell checks | Outside this cmux-only research; still outstanding. |

**Decision:** enough source evidence to design a partial live preview, not enough to declare step 0 complete or the candidate supported. In particular, do not claim replacement-safe records or acknowledgements.

## Transport, access, and discovery

The [official API][api] describes newline-terminated JSON requests with `id`, `method`, and `params`, and replies with `id`, `ok`, and `result` or an error. It documents `/tmp/cmux.sock`, debug variants, and `CMUX_SOCKET_PATH`. A normal GUI app must not depend on inheriting a cmux terminal's environment.

The pinned [marker helper][markers] also defines stable `last-socket-path` and `/tmp/cmux-last-socket-path` markers, plus nightly/RC/staging/debug variants. These are discovery evidence, not proof that every installed release writes them or that an arbitrary marker is trustworthy. Recommendation: honor an explicit path without silently falling back; validate implicit candidates and report ambiguity between installations. Never capture raw paths containing user-specific data.

The public API page lists fewer access modes than the pinned source. Prefer the pinned implementation when describing this candidate, then verify the installed binary:

- [Mode enum][modes]: `off`, `cmuxOnly`, `automation`, `password`, `allowAll`.
- [Client authorization][authorization]: `cmuxOnly` admits descendants, or same-UID callers carrying a valid inherited capability envelope. Merely sharing a UID is not sufficient. A normally launched external Monk must not assume access or harvest such a capability.
- Automation and Password modes require same-UID peers in this source; `allowAll` removes that admission restriction. Password mode additionally has per-connection authentication state in [SocketPasswordAuthorization][password]. Authenticate request and stream connections separately; mode/credential changes can invalidate access.
- [Stream source][stream] checks current authorization and installs a revocation wake-up path. Whether errors/EOF and settings changes behave as expected must be captured on macOS.

Recommendation: ask the user to opt into Automation or Password mode through cmux settings. Do not change settings, enable `allowAll`, read stored passwords, or persist user-entered credentials. Distinguish absent socket, denied access, authentication required/failed, incompatible protocol, and disconnected transport. Do not log raw denial/error lines.

## Capabilities, inventory, and focus

[Capabilities source][capabilities] returns `protocol: cmux-socket`, `version: 2`, `socket_path`, `access_mode`, `capabilities`, and `methods`. It advertises window/workspace/surface methods including `surface.respawn`. An advertised method is not a successful behavioral test. The inspected base method list does not itself enumerate `events.stream`; streaming has its own request interception in [CmuxEventStream][stream]. Do not make a future compatibility check depend solely on finding that method in the list: validate a stream acknowledgement too.

Recommended inventory sequence:

1. Subscribe and buffer relevant events first.
2. Use `window.list`, then `workspace.list` with explicit window UUIDs, then `surface.list` with explicit workspace UUIDs. The [workspace reader][workspaces] lists workspaces in the **resolved window**, not automatically every window.
3. Keep only terminal surfaces. The [surface reader][surfaces] returns `surfaces[].id`, `type`, `pane_id`, selection flags and enclosing `workspace_id`/`window_id`. UUIDs are routing handles; indices and short refs are not stable identities.
4. Reconcile buffered lifecycle changes and re-query ambiguous routes. Separate inventory calls do not constitute an atomic topology/status snapshot.

Use `surface.focus` on the revalidated exact surface and its current route, not merely `pane.focus`. Fail safely if the target has closed; do not fall back to another terminal. The RPC/source establishes a focus request, **not** proof that a separately launched accessory app raises the correct window and transfers keyboard input. Moves, multiple tabs in one pane, multiple windows, and focus-dismissed records need native validation.

## Event stream and recovery

The pinned [event documentation][events] and [stream implementation][stream] define:

- `events.stream` takes over its connection; use a separate authenticated request socket.
- First frame is `ack`, with `protocol: cmux-events`, `version: 1`, `boot_id`, subscription ID, heartbeat interval, replay count, filters, and `resume` cursor information.
- Events have envelope identity/routing fields, `seq`, `name`, `category`, `source`, and event-specific `payload`. Heartbeats have no event `seq`; they show connection observability, not status coverage or process liveness.
- `after_seq` (alias `after`), name filters, category filters, and heartbeat selection are supported. In the [event bus][bus], nonempty name and category filters are **ANDed**. Sequence gaps from filtering are normal. Avoid combining a terminal-only category with topology event names.
- Documented/source default bounds are 4,096 retained events, 16 KiB encoded event frames, and 1,024 queued live events per subscriber. Oversized payloads can become `payload_truncated: true`; slow consumers receive an error and disconnect. These are candidate defaults, not safe client memory limits or measured throughput.

### Important source/docs divergence: durable replay

Do **not** assume the documentation's simple “process-local sequence / in-memory replay only” description fully describes this revision. [CmuxEventBus][bus] additionally:

- restores retained events from `events.jsonl` and its rotated segment;
- raises sequence high-water state, sorts restored events, and can rebase duplicate legacy sequence numbers (`legacy_seq`);
- preserves restored event dictionaries, so replay can contain events from older boots;
- exposes `resume.restore_pending`, `resume.restore_gap`, and `gap_reason` in relevant acknowledgement paths; restoration pending reports `gap: true`;
- can continue sequence numbering across restart. A changed boot need not imply a lower sequence or numeric resume gap.

Consequences/recommendations (not verified adapter behavior): compare boot identities explicitly, inspect each replay event's boot, and never establish current status for a new boot from historical replay merely because `resume.gap` is false. Do not assume all replay event boots equal the acknowledgement's boot or that sequence numbers are durable terminal identities. Recheck this behavior against the selected binary before finalizing replay logic. Do not directly consume disk logs as current status truth.

Commit a cursor only through fully applied events, never past incomplete status assemblies. Same-boot reconnect may resume from that cursor with its matching in-memory baseline. On boot change, resume gap/restore uncertainty, truncated relevant payload, slow-consumer loss, local overflow, or invalid chunk assembly: discard unsafe assemblies, invalidate uncertain baselines, refresh topology, and wait for complete subsequent status snapshots. A connected stream or refreshed inventory cannot repair a missing quiet status baseline.

## Program-status payload and atomic replacement

[Serialization][publishing] emits `program_status.changed`, category `terminal`, source `terminal.program_status`, with workspace/surface UUIDs. Its payload contains:

- `event`: `report`, `clear`, `prompt_start`, `transient_drop`, `dismissed`, `removed`, or `adopted`;
- `id` and `record` (nullable addressed record, not an independent delta to apply early);
- `records`, `records_total`, `snapshot_id`, zero-based `snapshot_index`, and `snapshot_count`.

Each record exposes **only** `id`, `state`, `kind`, nullable `progress`, and `updated_seq`. OSC `app`, `title`, and `msg` are not serialized. `updated_seq` is record ordering metadata, not an event cursor, timestamp, duration, or incarnation token. Root record ID is the empty string; do not confuse it with a nullable addressed ID. cmux owns OSC parsing and protocol validation; Monk should not parse screen output or reconstruct omitted text from sidebar strings.

The serializer uses **32 records per chunk**; even empty records produce one chunk, and every change gets a new snapshot UUID. Assemble by runtime boot, surface, and snapshot ID; require consistent metadata, counts, indices, and unique records, then atomically replace the entire record set. A complete empty snapshot is authoritative empty status, not idle. Incomplete chunks establish nothing. Test 0/1/32/33/256 records against the selected binary; bound assemblies and treat expiry/overflow as synchronization loss.

The [event contract][events] explicitly says there is no dedicated status snapshot query. Inventory, sidebar snapshots, replay tails, and heartbeat health cannot prove complete program-status coverage. The UI must remain a **live preview — existing status may be unknown**.

## Lifecycle and respawn identity limitation

[Workspace program-status source][status] provides the authoritative cleanup paths:

- Prompt/process cleanup drops transient `working`/`blocked`; focus dismissal drops `done`/`error`. Unchanged stores suppress cleanup events. [Program-status docs][program-doc] describe these policies; Monk should follow resulting records, not add its own timeout.
- Reset clears stores and emits empty `clear` only for terminals that had records.
- Closure/detachment removes stores and emits empty `removed` **only when the removed store was nonempty**.
- Move adoption emits a complete `adopted` snapshot for nonempty transferred records. A move pairs old-workspace `removed` with new-workspace `adopted`; `removed` alone is not proof of terminal destruction. Use topology lifecycle events to reconcile routes and preserve one session across a move.

### Concrete local respawn evidence

[Workspace+TerminalRespawn.swift][respawn], `respawnTerminalSurface`, explicitly replaces the process while preserving pane/tab identity:

1. Calls `discardClosedPanelLifecycleState` with `origin: terminal_respawn` and **`publishSurfaceClosedEvent: false`**.
2. That [cleanup function][cleanup] calls `clearProgramStatusPanel`, which has the nonempty-store emission guard described above.
3. Tears down the old terminal and constructs a replacement using **the same `panelId`**; also preserves/adopts the old `stableSurfaceId` and binds the same tab.
4. The inspected function does not publish an unconditional terminal-incarnation change. The inspected surface-list schema and status serializer do not expose a process-generation/incarnation token.

Thus an old nonempty store can produce `removed`, but an empty/absent store has **no status-removal signal from this path**, and the normal surface-close event is deliberately suppressed. A `removed` event also occurs for moves/closure, so it is not a reliable respawn discriminator. This finding is specific to the inspected local path; remote PTY/SSH replacement paths require separate research and validation.

**Identity consequence:** `(boot_id, surface UUID, record ID)` alone cannot prove process incarnation. Boot identifies the cmux process, not each terminal process. Neither `snapshot_id`, record `updated_seq`, stable surface ID, nor refreshed inventory fixes this. Records might already be empty while Monk still retains acknowledged attention generations; a later same-ID record must not inherit those acknowledgements after replacement.

**Gate/recommendation:** keep terminal-incarnation safety explicitly unsupported until the selected build exposes and validates an unconditional replacement event or queryable generation. Do not claim the identity acceptance test passes, persist acknowledgements keyed only by routing UUID, or reinterpret every `removed` as a new incarnation (that would break moves). Conservative invalidation on known loss/replacement helps, but cannot detect a silent same-UUID respawn and is not a complete fix. Any limited preview must disclose this restriction; an upstream contract improvement or another verifiable identity mechanism is needed for the full guarantee.

## Recommended capture allowlist (future macOS validation)

These are capture recommendations, **not existing fixtures**. Project validated fields into a new bounded object before logging/writing; recursively drop unknown keys. Apply the same rule to nested records, arrays, errors, and future extensions. Upstream's “safe” fields are not automatically safe to publish: user-controlled record IDs and topology titles can still reveal information.

| Capture | Retain only |
| --- | --- |
| Manifest | Scenario ID, provenance (`live` vs synthetic), exact app release/build/source mapping, OS/architecture, selected access mode, schema version. No account/device/user names. |
| RPC envelope | Synthetic request correlation ID, allowlisted method, `ok`, classified error code. Omit raw error messages/data and entire auth requests. |
| Capabilities | `protocol`, `version`, `access_mode`, required-method presence booleans. Omit `socket_path`; do not dump arbitrary nested `capabilities`. |
| Stream ack | `type`, `protocol`, `version`, pseudonymized boot/subscription IDs, heartbeat interval, replay count; numeric/null `after_seq`, `requested_after_seq`, `oldest_seq`, `latest_seq`, `next_seq`; boolean `gap`, `restore_pending`, `restore_gap`; expected filter enum values. Classify rather than copy `gap_reason`. |
| Inventory | Pseudonymized window/workspace/surface/pane UUIDs, allowlisted surface `type`, indices and selection/focus booleans needed for the scenario. Preserve nulls. |
| Event envelope | `type`, protocol/version, pseudonymized boot/event/routing IDs, `seq`, allowlisted `name`/`category`/`source`. Omit timestamps unless necessary; use scenario-relative timing. |
| Status payload | Allowlisted lifecycle `event`; consistently pseudonymized addressed/record IDs; `state`, `kind`, nullable `progress`, `updated_seq`; pseudonymized `snapshot_id`, chunk indices/count/total, allowlisted records. Preserve the empty root ID. |
| Topology payload | Per-event schema: pseudonymized current/previous/selected routing IDs, allowlisted kind/origin, counts/indices and selection flags only. Never copy entire payloads. |
| Heartbeat/error | Frame type, pseudonymized boot/subscription IDs, `latest_seq`, classified error code, truncation flag. No raw text. |

Use a capture-local consistent mapping (including UUID-shaped replacements where schema requires UUIDs), not unsalted hashes of private values. Preserve joins, move identity, replay order, equality, root/null distinctions, and chunk relationships. Do not persist the mapping with shared fixtures. Replace synthetic child record IDs consistently without destroying parent/child structure.

Explicitly exclude passwords, credential fingerprints, inherited socket capabilities, environment values, auth bodies, terminal text/scrollback, initial commands, tmux start commands, resume bindings, directories, paths, titles/descriptions, branch/remote metadata, prompt/conversation previews, notification bodies, provider/app names, hook/tool payloads, and automation rule chains. Workspace listing in this revision includes `latest_conversation_message` and `latest_submitted_message`; surface listing includes `initial_command`, working directory, and `resume_binding`. **Never log whole inventory replies.** Subscribe only to needed status/topology events, not broad agent/feed/browser traffic. Review bounded projected output before committing or sharing it; do not retain raw sidecar captures by default.

## Remaining live gates — none passed here

- Select/install a macOS 14+ release; record app/CLI versions, build, source mapping, and differences from this candidate. Confirm discovery for a normally launched app.
- Capture projected capabilities, acknowledgements (including restore/gap cases), all-window inventory, and exact focus results in Automation and Password modes; exercise default denial, bad credentials, revocation, and both sockets.
- Exercise root/child reports, replacement, subtree/root clear, empty status, chunk boundaries/interruption, real shell prompt/process exit, focus dismissal, close, cross-workspace/window moves, quiet pre-existing surfaces, same-boot reconnect, restart, retention gap and slow-consumer loss.
- Demonstrate same-UUID respawn with nonempty **and empty** stores and previously acknowledged record IDs. Record the missing observable identity signal if unchanged; keep the incarnation guarantee gated rather than declaring success.
- Verify exact native foreground/input behavior across windows and tabs. Remote SSH/tmux mirrors and inner multiplexer panes remain unsupported assumptions until separately validated.
- Complete Rune/toolchain/packaging checks elsewhere in step 0. Source research alone does not satisfy the plan's compatibility-note-plus-live-fixtures exit.

## Official evidence

All GitHub file links below are pinned to the candidate; web API/release pages are contextual and may change.

[commit]: https://github.com/manaflow-ai/cmux/commit/426550de431b551e5ebd7159722e25b3f979bdad
[api]: https://cmux.com/docs/api
[release]: https://cmux.com/docs/changelog/0.65.1
[events]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/docs/events.md
[program-doc]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/docs/program-status.md
[publishing]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/CmuxEventPublishing.swift#L5-L96
[bus]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/CmuxEventBus.swift
[stream]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/CmuxEventStream.swift
[status]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/Workspace%2BProgramStatus.swift#L7-L122
[respawn]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/Workspace%2BTerminalRespawn.swift#L11-L149
[cleanup]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/Workspace%2BPanelLifecycle.swift#L455-L565
[capabilities]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/TerminalController%2BCapabilities.swift
[surfaces]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator%2BSurface.swift
[workspaces]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Workspace/ControlCommandCoordinator%2BWorkspaceReads.swift
[authorization]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Transport/SocketClientAuthorization.swift
[password]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Model/SocketPasswordAuthorization.swift
[modes]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxSettings/Sources/CmuxSettings/Values/SocketControlMode.swift
[markers]: https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Packages/macOS/CmuxSettings/Sources/CmuxSettings/SocketControl/SocketPathMarkerFiles.swift

Release context: [cmux 0.65.1 official changelog][release].
