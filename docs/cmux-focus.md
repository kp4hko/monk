# Exact-focus adapter (step 6)

API: `monk_cmux::focus::focus(&mut RequestConnection, &TerminalKey,
&CancellationToken) -> Result<FocusResult, FocusError>` (async, Unix).

The app worker must resolve the intent against the **current core registry** first
and establish that the existing authenticated observer request connection belongs
to the key's runtime/boot. Prefer that socket, not a newly discovered connection;
never use the event-stream socket. The adapter does not reconnect, authenticate,
query boot, mutate core, acknowledge records, or consume dismissal events. Keep
processing those events normally. Do not retry a cancelled/timed-out focus: it may
already have executed even though its reply was lost.

Each attempt uses bounded existing all-window topology enumeration and finds only
the requested terminal surface UUID. It sends `surface.focus` with explicit
`window_id`, `workspace_id`, `surface_id` UUIDs, never indices, refs, pane focus,
selected-target defaults, or another surface. Only a structured `RequestFailed`
from **focus** permits one fresh complete inventory and one same-UUID retry,
even if the route is unchanged. Inventory errors are propagated, not retried by
this module (existing transport admission handling for list calls still applies).
Second focus failure is propagated. No partial inventory is used.

`FocusError::Unavailable` means a successful inventory lacks that terminal
(including replacement with a different UUID or a nonterminal). It displays
“Session no longer available”. `FocusError::Adapter(Error)` preserves redacted
transport/auth/schema/cancellation/rejection classifications. A server rejection
alone is not evidence that the session closed.

## Observer and panel orchestration

`observe_with_focus` accepts a bounded `FocusRequest` channel carrying a
`FocusIntent` and one-shot result. It resolves against the current reducer, drains
queued events first and uses its existing authenticated request socket. Stream
frames and assembly expiry continue to be reduced during focus queries. An observed
`surface.closed` cancels a held query before it can focus; cancelling closes that
request socket and observation reconnects conservatively. Queued activations do not
carry across disconnected sessions. Before native handoff or a mutating focus RPC,
the observer enumerates inventory on the request socket. Denial, disconnect, or timeout
in that read-only phase permits one replacement request connection, capability/authentication
handshake, and fresh inventory. The original stream, status baselines and cursor remain
intact and continue processing frames. On macOS the replacement is pinned to the original
request peer PID. Authentication failures are not retried. Once `surface.focus` has been
sent, uncertain transport failures never replay that activation. Persistent failures still
return through observer recovery. Focus has a 15-second total bound in addition
to per-request deadlines. Adapter synchronization/transport failures return through
normal observer recovery; focus rejection is not connection loss by itself.

After surface selection, the observer now awaits `raise_window`, issuing
`window.focus` with the **nonnull window UUID returned by that focus**, on the same
connection. It checks the returned window UUID and does not retry/fall back on errors.
A null window cannot establish the exact foreground destination and fails explicitly.
Pinned window focus calls `AppDelegate.focusMainWindow` and the visibility controller
(unhide, deminiaturize, make-key/order-front, app activation). Ordinary surface focus
already calls this path but ignores its Boolean result. The explicit second call is
a targeted retry after a user-reported background-selection failure, **not evidence
of corrected native activation**; macOS activation acceptance is not verified by RPC.
See [native results](macos-validation.md). Source:
[window handler](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Window/ControlCommandCoordinator%2BWindow.swift),
[visibility controller](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/App/MainWindowVisibilityController.swift).

Both surface-only focus and the explicit window retry have now failed the
user's obscured/nonminimized-window foreground test. Exact pane selection and
minimized restoration passed. The native foreground gate remains failed, not waived.

The app now permits one outstanding activation and implements a main-thread native
handoff (`monk-app/src/native_activation.rs`). Rune's launcher is a nonactivating
panel; its key focus does not give Monk app-activation rights. On explicit result
selection Monk calls `NSApplication.activate`. Before any focus RPC, the observer
sends a `FocusPreparation` containing its request-socket peer PID (captured from the
kernel at connection time, not looked up again on a potentially stale socket) and waits
for readiness while still reducing stream frames. On the main thread Monk resolves
and retains that exact `NSRunningApplication` (no bundle lookup/launch), waits up to
two seconds for its own activation, and yields activation to the peer. Only then
can mutating focus RPCs run (read-only inventory/recovery happens before preparation). After exact surface/window acceptance, if the user has not dismissed
or switched away, Monk calls `target.activateFromApplication_options(Monk, empty)`
and hides. It does not activate all windows. A cmux-caused focus loss is normal:
if the retained peer is already active, completion needs no further activation.
Terminated peers and refused handoffs fail explicitly. Completion never reopens
Monk. No native object crosses threads; no AppleScript or AX permission is used.

The native changes still require compilation and testing on macOS; headless tests
do not certify cooperative activation or actual keyboard delivery. Neither the
worker nor the panel sends acknowledgement updates. Same-UUID respawn remains
unsupported rather than being repaired by fresh inventory.

## Pinned reply contract

Source pin: `12023d89feb5425c766ba05e8d8e4cfc176e3991` (0.65.2 build 113).

- [surfaceFocus dispatch](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator%2BSurface.swift)
- [surfaceFocusResult serializer](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator%2BSurfaceJumpToLastPrompt.swift)
- [ControlSurfaceFocusResolution](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlSurfaceFocusResolution.swift)

Success emits `workspace_id`, `workspace_ref`, `surface_id`, `surface_ref`,
`window_id`, `window_ref`. **No `focused` boolean or pane ID.** The adapter projects
required workspace/surface UUIDs, and required-but-nullable window UUID. Returned
workspace/surface must equal the explicit request; nonnull window must also match.
Null window is source-valid and retained as `None`, not invented from inventory.
Refs/unknown fields are ignored. Missing/malformed/mismatched IDs are
`Adapter(Incompatible)` with no retry. `FocusResult` returns those IDs and the
original key; success means RPC acceptance, not verified foreground/input handoff.

## Identity and validation limits

Only `Incarnation::Unverified` keys are supported. Invalid/nil surface UUIDs and
unsupported verified-incarnation keys yield `Adapter(InvalidConfiguration)` before
any request. Runtime/boot are caller obligations, not inferred from inventory.
A silent **same-UUID respawn cannot be detected**, including between inventory and
focus; this may focus the replacement process. Thus this implements exact logical
UUID routing, **not replacement-safe process identity**. See
[release-pin identity research](cmux-0.65.2-source.md). No persistent acknowledgement
or incarnation safety claim follows from successful focus.

`crates/monk-cmux/tests/focus.rs` uses synthetic Unix servers only. Native window
activation, keyboard handoff, moves, tabs, and focus-dismissed status still need
macOS validation; no real surfaces are touched by these tests.
