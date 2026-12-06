# Delivery 1 implementation plan — Rust + Rune spike on stock cmux

## Goal and scope

Deliver a packaged macOS 14+ accessory app that can stay in the menu bar, open a keyboard-driven Rune panel, observe stock cmux status changes, and focus the exact terminal surface. Demonstrate the integration with repeatable synthetic OSC 7501 scenarios.

This is a **live preview, not the full MVP**. Quiet pre-existing cmux statuses can remain unknown indefinitely. Topology discovery does not establish a status baseline, and a healthy connection does not imply complete coverage.

In scope:

- Native status item, anchored panel, configurable global shortcut, search, stable numbered navigation, and exact-surface focus.
- cmux connection/authentication, all-window topology discovery, chunked status replacement, lifecycle handling, same-boot replay, and explicit recovery/coverage states.
- Minimal attention projection for the preview; test transitions and acknowledgement isolation without implementing desktop notifications.
- Development `.app` packaging, reproducible tests, and a recorded macOS validation matrix.

Out of scope: Rex/Herdr adapters, desktop notifications, persisted history, rich OSC text, pinning the panel, transcript parsing, a second OSC parser, agent hooks, upstream cmux changes, and a production notarized release pipeline.

## 0. Establish the compatibility baseline

Do this before committing to APIs or broad implementation.

1. On a macOS 14+ development machine, choose an installable cmux release. Start investigation at 0.65.1, but select a newer release if required contracts are missing. Record release, build, and corresponding source revision.
2. Record `system.capabilities`, a stream acknowledgement, topology responses, status/chunk events, and lifecycle examples. Sanitize captures; allowlist fields instead of logging whole responses.
3. Verify external socket access from an app launched independently of cmux, including Automation and Password modes. Never change cmux settings automatically or obtain its stored password.
4. Build Rune's background and launcher examples. Verify status-item creation, a focused launcher panel, and global-shortcut registration from an accessory `.app`.
5. Pin the working Rune commit, all matching upstream workspace Cargo patches, and `Cargo.lock`. Record the Rust toolchain and macOS deployment target.
6. Resolve how the chosen cmux build identifies terminal respawn/replacement. A reused surface UUID must not inherit records or acknowledgements. If the contract cannot distinguish replacement, document and gate that limitation rather than claiming the identity acceptance test passes.

Research candidates, **not tested compatibility pins**:

- Rune: `a990f2b9ad5f2644a9b69ee7c245f4829a0343c5`.
- cmux source contract inspected: `426550de431b551e5ebd7159722e25b3f979bdad`; do not assume these APIs all exist in 0.65.1.

**Exit:** a small compatibility note plus sanitized fixtures, with unsupported assumptions made explicit. If Rune cannot support the required native behavior, stop and report the blocker rather than silently substituting a webview or NSPopover.

## 1. Scaffold a small workspace

Proposed layout:

```text
Cargo.toml
Cargo.lock
rust-toolchain.toml
crates/
  monk-core/           # identity, coverage, records, attention, view projection
  monk-cmux/           # transport, wire types, discovery, reconciliation, focus
  monk-app/            # Rune UI, worker orchestration, configuration
                       # tests/ and fixtures/ live within their owning crates
scripts/
  package-macos.sh
  cmux-status-fixtures.py
docs/
  compatibility.md
  macos-validation.md
```

Keep `monk-core` free of Rune and socket dependencies. Keep `monk-cmux` free of Rune. Gate the app to macOS so core and adapter tests run headlessly elsewhere.

Use a background async runtime for socket work, typed JSON decoding, bounded channels, and a main-thread Rune event loop. Adopt only dependencies required by the spike; do not build a plugin system.

**Exit:** core and adapter tests run without a desktop; a packaged empty accessory app remains alive with its panel closed.

## 2. Implement core state and coverage before socket integration

Define a narrow adapter boundary with normalized updates and focus intents. Model capabilities separately: topology discovery, live status, complete snapshot, reported text, and exact-terminal focus. Stock cmux declares no complete-status query and no reported text.

Core model:

- Runtime/boot identity, terminal incarnation, surface UUID, and record ID. Root is the empty record ID.
- Mutable route: window, workspace, pane; labels are source metadata, not record identity.
- Records: state, kind, optional progress, and `updated_seq`. Never use the latter as a wall-clock timestamp.
- Coverage per surface: unknown, current baseline (including confirmed empty), or stale last-known state. Keep connection health separate.
- Attention and acknowledged generations separate from reported state. Count terminal sessions, not records.

Normalized updates should include topology upsert/removal, atomic record-set replacement, baseline invalidation, and connection health. Carry baseline/replay/live origin so bootstrap and recovery cannot masquerade as new live transitions.

Implement a minimal view projection:

- Needs You / Working / other known states / Status Unknown.
- Priority: unacknowledged error, blocked, unseen done, working, idle.
- Blocked children remain visible under an idle root; retain child-state counts.
- Missing progress is indeterminate. Unknown is distinct from confirmed empty.
- Disconnection leaves visibly stale last-known data, excluded from claims about current state.
- Opening the panel or focusing does not acknowledge blocked records.

**Exit:** table-driven reducer tests cover replacement, child grouping, coverage, acknowledgement, restart/replacement isolation, and baseline versus live transitions.

## 3. Implement cmux request transport and topology

1. Implement bounded newline-delimited JSON framing, request IDs, response/error decoding, deadlines, cancellation, and connection teardown. Handle access-denial text before JSON parsing if the chosen build emits it.
2. Implement explicit socket configuration plus the tested release's supported discovery paths. A Finder-launched app cannot rely on shell environment variables. Validate implicit candidates and do not silently reroute an explicit path.
3. Authenticate each connection independently; keep passwords in memory for the spike, redact them from diagnostics, and do not persist them in plaintext.
4. Check required capabilities and schema compatibility. Unknown optional fields are tolerable; malformed required fields must not produce a healthy-looking empty view.
5. Discover **all windows**, then their workspaces and surfaces. Filter non-terminal surfaces. Use UUIDs, never list indices or short references, for routing.
6. Expose distinct absent, denied, authentication-required/failed, incompatible, connecting, and disconnected states with actionable UI copy.

Use a fake Unix-socket server to test fragmented/coalesced reads, oversized lines, malformed replies, access denial, request timeouts, and authentication on both sockets.

**Exit:** a headless client enumerates all tested cmux terminal surfaces and reports access failures correctly.

## 4. Implement subscription, atomic snapshots, and recovery

Use a dedicated authenticated connection for `events.stream`; it takes over that socket.

### Bootstrap and reconciliation

- Subscribe first, validate the acknowledgement/protocol, then buffer events while querying topology.
- Subscribe to status and necessary window/workspace/pane/surface lifecycle events. Verify filter semantics against the chosen build.
- Start discovered surfaces as unknown. Reconcile buffered events with query results; re-query ambiguous routes rather than treating inventory queries as an atomic snapshot.
- A complete `program_status.changed` record set establishes the surface baseline, even if it is empty.

### Chunk assembly

- Assemble using boot identity, surface identity, and `snapshot_id`; validate route metadata without turning a surface move into a new identity.
- Validate indices, totals, unique records, bounded size, and consistent metadata. Apply the full set atomically; never apply the addressed `record` early.
- Exercise 0, 1, 32, 33, and 256 records, subject to the pinned release's actual chunk size.
- Bound pending assemblies and buffers. Expiry or overflow is synchronization loss, not an empty record set.

### Cursor and reconnect

- Keep cursor and state in memory for the spike; do not persist a cursor without its matching baseline.
- Track received versus fully applied cursor positions. Do not commit past unfinished chunk assemblies, including when unrelated events interleave.
- Accept sequence gaps caused by stream filtering; do not treat them alone as loss.
- On same-boot reconnect, request replay after the committed cursor. Preserve or rebuild coherent chunk assembly state so a mid-snapshot reconnect cannot skip earlier chunks.
- On resume gap, boot change, truncated relevant payload, slow-consumer loss, or local overflow: invalidate uncertain baselines, discard unsafe assemblies, refresh topology, and re-establish baselines only from complete subsequent snapshots.
- Use bounded reconnect backoff with jitter. Heartbeats establish connection health, not status coverage or program liveness.

### Lifecycle

Apply cmux's resulting record sets for clear, prompt start, process exit, and focus dismissal. Do not add a status timeout. Handle moves as route changes; cmux's removed/adopted pair must not accidentally create a second session. Handle actual closure independently through topology events. Test respawn against the identity rule established in step 0.

**Exit:** deterministic replay tests cover every chunk interruption boundary, concurrent topology/status changes, filtered sequence gaps, retention gaps, and boot changes. Quiet pre-existing terminals remain honestly unknown.

## 5. Build the Rune shell and panel

Develop the shell in parallel with steps 2–4 once the baseline is established.

- Use Rune's native `Tray`, monochrome template icon, count/title, accessibility label, and explicit Quit action. Keep tray ownership on the main thread.
- Use accessory/windowless/keep-running lifecycle and a retained `WindowOptions::launcher_panel()` window. No Dock icon and no panel required to keep the app alive.
- On tray activation, use `Tray::rect()` to place a roughly 420-point panel below the item. Convert logical dimensions and physical desktop coordinates correctly, clamp to display bounds, and test mixed-scale displays.
- On the configurable global shortcut, show the panel and focus search. Report shortcut-registration conflicts instead of silently disabling navigation.
- Define the active-display fallback explicitly and verify it; Rune's display-under-pointer placement is not automatically equivalent to the keyboard-active display.
- Escape and focus loss dismiss the panel. Validate that clicking/focusing a result hands input to cmux without reopening Monk.
- Implement label search, arrow selection, Return, and digits 1–9. Freeze target ordering while navigate mode is open; status can update, but incoming events cannot reassign numbered targets. Search changes may deliberately establish a new visible ordering. Closed targets remain unavailable rather than becoming another target.
- Include “Live preview — existing status may be unknown,” per-source coverage, connection health, and a distinct unknown count versus confirmed zero.
- Show a compact detail view with record IDs, child records, connection health, and focus capability. No stock-cmux OSC text or invented transition durations.

Use bounded ordered updates from workers. Coalesce UI rendering only after state transitions have been reduced; do not drop transitions to keep the UI queue small.

**Exit:** headless UI tests cover search/navigation/view states; packaged-app tests cover tray placement, keyboard focus, dismissal, and accessibility.

## 6. Implement exact-surface focus

1. Resolve the selected identity through the current registry, not a stale numbered row or reported text.
2. Revalidate that the same surface still exists and obtain its current window/workspace route.
3. Call `surface.focus` with explicit UUIDs. If a move races the call, refresh and retry only for the same surviving surface. A closed/replaced surface yields “Session no longer available”; never fall back to another surface.
4. Verify native foreground activation and selection of the exact surface, including two surfaces sharing a pane, inactive workspaces, other windows, minimized windows, Spaces, and fullscreen.
5. Consume focus-induced dismissal events normally; focusing is not a Monk acknowledgement of a permission request.

**Exit:** a separately launched packaged Monk reliably selects the intended surface and raises the correct cmux window. An RPC success alone does not pass this gate.

## 7. Package, exercise, and record results

Create a reproducible script producing `Monk.app` with a stable bundle identifier, accessory metadata, version/build fields, and macOS 14 minimum. Local/ad-hoc signing is sufficient for the spike; clearly distinguish it from Developer ID signing/notarization. Do not assume Rune's development installer supplies release metadata or a release pipeline.

Provide a synthetic report generator that users run explicitly inside a chosen cmux terminal. It emits OSC bytes only; Monk does not inject shell commands. Include root/child states, absent progress, report replacement, clear subtree/root, and enough records for chunk boundaries. Test lifecycle using real prompt/process exit and focus, not only mocked events.

Record this minimum matrix in `docs/macos-validation.md`:

| Area | Required cases |
| --- | --- |
| Access | missing cmux; default denial; Automation; Password; bad password; revoked access; normal app launch |
| Inventory | multiple windows/workspaces; identical labels; multiple surfaces in one pane; moves; closes; respawn |
| Status | root/child; blocked child + idle root; 0/1/32/33/256 records; replacement; clear; prompt/exit; dismissal |
| Recovery | disconnect; same-boot resume; gap; restart; incomplete chunks; local queue overflow; quiet unknown surface |
| UI | closed-panel lifetime; click and shortcut; search; fixed numbering; Escape/focus loss; Retina/mixed scales; Spaces; VoiceOver |
| Focus | exact surface; moved target; closed target; correct native window; minimized/fullscreen |
| Non-interference | no agent configuration/transcript access; no session changes on Monk quit |

Investigate target-agent emission separately: record exact program/version, whether it emits OSC 7501 **without hooks/config edits/wrappers**, how verified, and limitations. Separate verified native support, documented but untested support, and no evidence. Lack of native emission is not permission to add an integration layer.

## Suggested commit sequence

1. Compatibility fixtures, workspace, toolchain/dependency pins, packaged empty shell.
2. Core identity, coverage, records, and reducer tests.
3. cmux transport/authentication/topology with fake-server tests.
4. Event reconciliation, chunk assembly, lifecycle, replay/recovery tests.
5. Rune status panel, connection/onboarding states, search and stable navigation.
6. Exact-surface focus and native validation.
7. Synthetic scenario tooling, packaged-app validation results, agent-emission findings.

## Definition of done

- A reproducible `.app` satisfies the step-1 native shell, observation, and exact-focus gates on a recorded macOS/cmux/Rune combination.
- Headless tests verify atomic status replacement and conservative recovery; native tests verify real placement and focus behavior.
- Every unknown, stale, denied, and unsupported state is visible; no complete-coverage claim is made for stock cmux.
- Compatibility limitations and failed/unexecuted cases are recorded, not silently counted as passes.
- DESIGN.md remains the product contract; this plan does not pull delivery steps 2–6 into the spike.

## Implementation references

- [Rune background example](https://github.com/anomalyco/rune/blob/a990f2b9ad5f2644a9b69ee7c245f4829a0343c5/examples/background/src/main.rs)
- [Rune launcher example](https://github.com/anomalyco/rune/blob/a990f2b9ad5f2644a9b69ee7c245f4829a0343c5/examples/launcher/src/main.rs)
- [Rune dependency setup](https://github.com/anomalyco/rune/blob/a990f2b9ad5f2644a9b69ee7c245f4829a0343c5/crates/rune/README.md#depending-on-rune)
- [Rune development macOS packaging](https://github.com/anomalyco/rune/blob/a990f2b9ad5f2644a9b69ee7c245f4829a0343c5/scripts/mac-app.md)
- [cmux socket API](https://cmux.com/docs/api)
- [cmux event contract at inspected revision](https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/docs/events.md)
- [cmux status serialization at inspected revision](https://github.com/manaflow-ai/cmux/blob/426550de431b551e5ebd7159722e25b3f979bdad/Sources/CmuxEventPublishing.swift)
- [cmux 0.65.1 release notes](https://cmux.com/docs/changelog/0.65.1)
