# Monk — a protocol-native agent monitor

## Product

A keyboard-first macOS menubar app, similar to [cctop](https://cctop.app/), that answers:

1. Which sessions need me?
2. What is everything else doing?
3. How do I jump to the right pane?

Unlike cctop, Monk does not install agent hooks, read agent transcripts, or maintain agent-specific integrations. Programs report their own status using OSC 7501. Monk works equally well with coding agents, builds, deployments, and other reporting programs.

**Initial platform:** macOS 14+ ([cmux's minimum](https://cmux.com/docs/getting-started#requirements)). Build Monk in Rust with [Rune](https://github.com/anomalyco/rune): a native macOS status item and a Rune-rendered panel, without a webview. Keep adapters and state management independent of Rune so they can be tested without a desktop session.

## Fundamental constraint

OSC 7501 is a program-to-terminal protocol, not a discovery or subscription API. It provides no way for a separate app to query terminal records. A menubar app cannot simply listen for every OSC on the machine.

**Initial integration: cmux.** cmux owns OSC parsing and record lifecycle. [cmux 0.65.1](https://cmux.com/docs/changelog/0.65.1) documents `program_status.changed` on its live event stream; it is the starting point for the cmux preview spike, not evidence of complete-discovery support. The [socket API](https://cmux.com/docs/api) supports terminal discovery and exact surface focus. The [event contract](https://github.com/manaflow-ai/cmux/blob/main/docs/events.md#event-catalog) exposes `id`, `state`, `kind`, `progress`, and `updated_seq`, but deliberately omits OSC `app`, `title`, and `msg`.

**Stock cmux supports a live preview, not complete discovery.** Each change carries the current records for that terminal, possibly in chunks. There is no documented query for all current OSC 7501 records, and bounded replay cannot recover a quiet terminal whose last change is no longer retained. Listing surfaces tells Monk what exists, not what those surfaces last reported. Complete cmux coverage would require an upstream snapshot of current records with a cursor that can be used to resume the same stream. Monk does not maintain cmux and does not gate its MVP on that change arriving. A richer cmux panel also requires opt-in access to the omitted text; it is not required for the structured-status MVP.

**Delivery order: cmux preview → Rex → polish → Herdr Core → multiplexers → emulators → VS Code Agent Host → Orca → T3 Code.** Rex and Herdr Core expose current-record queries and live updates, making them the planned path to complete startup and recovery without waiting for cmux changes. These are documented capabilities, not completed integration tests: verify supported builds, ordering, recovery, and macOS navigation before claiming full support. Coverage is per runtime, not machine-wide; adding Rex or Herdr does not resolve unknown statuses inside cmux.

Neither mode needs a PTY wrapper, a Monk-specific bridge, or changes to how agents launch. Programs must emit OSC 7501 natively. Monk does not infer status from screen contents, transcripts, or sidebar display strings. Rex and Herdr Core follow cmux through adapters. VS Code Agent Host, Orca, and T3 Code are later candidates, evaluated in that order after multiplexers and emulators, whose agent/session APIs would broaden the OSC-only scope; they are not MVP dependencies.

## Experience

### Menubar

A native status item in the macOS system menu bar (the same area as battery and clock, with no fixed position), separate from the cmux sidebar. Use a monochrome glyph and a count of sessions known to need attention. When coverage is incomplete, label the view as partial and distinguish an unknown count from a confirmed zero. Optional semantic color:

- Red: an unacknowledged failure.
- Amber: a blocked session.
- Blue: an unseen completion.
- Green: work is running and nothing needs attention in a complete view.
- Muted: idle, no sessions, or no known active state. Distinguish partial coverage or disconnection in the label.

Always pair color with a symbol and text. Count sessions, not nested records, so one agent with ten workers does not dominate the badge.

### Panel

A roughly 420-point-wide Rune launcher panel positioned below the status item, not an AppKit `NSPopover`. On click, anchor it using `Tray::rect()`; on global shortcut, open it with keyboard focus and fall back to placement on the active display if the item is unavailable. Escape or focus loss dismisses it; a pinnable floating window is optional polish.

Example with stock cmux data. Labels come from available terminal/workspace metadata, not OSC text:

```text
 Monk                     2 known to need you
 ────────────────────────────────────────────
 Search sessions…                          /

 NEEDS YOU
 1  ◇ api-service                 Permission
      cmux / api / pane 3                 2m

 2  ✓ docs-site                         Done
      cmux / docs / pane 2               35s

 WORKING
 3  ● payments                          42%
      cmux / payments / pane 1
      ▸ 2 child records

 STATUS UNKNOWN
 4  — infra
      cmux / infra / pane 1

 ────────────────────────────────────────────
 Partial coverage                    ⌘K Navigate
```

Each card identifies its source and shows any known state, blocked kind, and reported progress. Missing progress on `working` or `blocked` is indeterminate, never zero. Show time since a status transition only when Monk has a reliable event time for that transition; `updated_seq` is not a timestamp, and discovery time is not process uptime. If a future API exposes OSC `app`, `title`, or `msg`, show them as optional, untrusted fields distinct from source metadata.

An expandable detail view lists child records, connection health, record IDs, and focus capability. Fall back to the terminal label when project metadata is unavailable. “Status unknown” means Monk lacks a current baseline; “No current status reported” means cmux has confirmed an empty record set, not that the program is idle or incapable of reporting.

### Navigation

- Configurable global shortcut opens navigate mode.
- `1–9` focuses the corresponding visible session.
- Arrow keys select; Return focuses; Escape closes.
- `/` searches available terminal/workspace labels and project metadata. Include reported app, title, and message only if the adapter actually exposes them.
- “Next needing attention” cycles blocked, failed, and unseen-completed sessions.
- Snapshot the numbered order while navigate mode is open; incoming events must not move targets under the user's fingers.

Focus the exact `surface_id` via `surface.focus`, not just the split pane: a pane can contain multiple surfaces. Revalidate the target and its current route through cmux before focusing. Verify that the command raises the correct cmux window from Monk; if the target has closed, show “Session no longer available” rather than falling back to another surface. Future adapters must declare their focus capabilities explicitly.

### Notifications

Off by default. Use `rune-notify` from the bundled app after the user opts in. Notify on observed entry into `blocked`, `done`, or `error`, and on a blocked-kind change. Bootstrap, replay, and the first complete view after a gap establish a baseline without alerting. Repeated reports and progress updates do not repeatedly alert. Coalesce bursts per source and rate-limit desktop notifications.

Clicking a notification revalidates and focuses the exact source. Use source labels and state by default; omit OSC messages unless available and explicitly enabled. Never offer an “Approve” action: OSC 7501 describes state but does not authorize or implement interaction.

### Recent

Store optional, bounded local history of session labels and trusted project locations. Messages are not persisted by default. Opening a recent item opens its known project or terminal application; it does not claim to resume an agent conversation. Do not store transient surface handles as durable resume links.

Worktree cleanup, token accounting, conversation history, model details, and costs are outside the initial scope: OSC 7501 does not carry them.

## Architecture

```text
 Reporting programs
       │ OSC 7501 over their existing PTYs
       ▼
 cmux / Rex / Herdr Core — parsing, records, lifecycle, terminal identity
       │ runtime-specific queries + event streams
       ▼
 CmuxAdapter / RexAdapter / HerdrCoreAdapter
       │ topology, current/live status, health, focus capabilities
       │ normalized events and coverage
       ▼
 Monk core (Rust, no Rune dependency)
 ├─ source registry and per-surface records
 ├─ attention reducer
 └─ notification policy
       │
       ▼
 Rune status item / panel / history
       │ focus(surface)
       └──────────────────────────► source adapter → owning runtime
```

### Rust and Rune boundary

Run socket I/O and reconnect logic off the UI thread. Feed bounded, normalized updates into the Rust core; Rune consumes view state and dispatches user intents. Run Rune's event loop and status item on the macOS main thread, keeping the accessory app alive with no panel open. Start from Rune's [background and launcher examples](https://github.com/anomalyco/rune/blob/dev/examples/README.md#desktop-input-windows-and-overlays). Use headless Rune tests for layout and keyboard navigation, and test actual menu-bar placement, focus, Spaces, multiple displays, and VoiceOver on macOS.

Rune is pre-release. Pin a tested git revision and its matching workspace Cargo patches. Rune's development installer is not a release pipeline; build, sign, and notarize the distributable `.app` separately.

### Source identity

Namespace records by adapter/runtime instance, terminal incarnation, and record ID. Each adapter must define restart and replacement detection; connection-local sequence numbers are not durable identities. For cmux, key records by process (`boot_id`), terminal surface incarnation, and record ID. Use the cmux surface UUID as the routing handle, and track workspace, window, and pane as mutable location metadata. Root uses an internal empty record ID. Reconnecting to the same boot does not change identity; a surface move updates its route without creating a duplicate. Apply cmux's removal events, and verify how the supported build signals respawn or replacement so a new terminal never inherits old records or acknowledgement state even if a routing handle is reused.

Keep these categories separate:

- **Reported:** state, record ID, kind, progress, and optional OSC app, title, and message. Treat them as untrusted program input.
- **Source metadata:** terminal app, surface and location handles, lifecycle, connection health, optional cwd. Supplied by the collector, not by OSC message text.
- **Presentation:** status coverage, effective inherited app when available, attention, acknowledgement, grouping, user aliases.

Group child records by path. Do not assume they represent separate processes or agent subagents.

### Terminal adapter boundary

Each adapter reports capabilities separately: topology discovery, live status, complete status snapshot, reported text, and exact-terminal focus. Complete coverage and UI focus are independent capabilities. Unknown cmux sources remain unknown even when other adapters have complete coverage; a global count is complete only when all monitored sources have current baselines.

For `CmuxAdapter`, use cmux's supported Unix socket discovery and authentication. Use `system.capabilities` and workspace/surface queries (`workspace.list`, `surface.list`) on the request connection. Subscribe to `program_status.changed` and topology/lifecycle events via `events.stream` on a separate connection; the subscription takes over that socket. Do not add a parallel daemon or use the on-disk event log as a source of current truth.

**Stock cmux:** Subscribe before querying topology and buffer events during discovery. Reconcile surface IDs with the queries and lifecycle events, and re-query topology if their ordering leaves a route ambiguous. Start surfaces as unknown and use each complete `program_status.changed` snapshot as a baseline for its surface. Assemble chunks by `snapshot_id` and validate indices and totals before applying them atomically. Use `boot_id`, `seq`, and cmux's resume acknowledgement to catch up within the same boot. Commit the cursor only through fully applied events; a filtered stream can legitimately skip sequence numbers. On a replay gap, boot change, or unrecoverable loss, refresh topology and invalidate affected status baselines. Do not count stale records as current or apply partial chunks. A quiet surface may stay unknown indefinitely; show that rather than guessing.

**Snapshot-capable cmux (optional future upgrade, not an MVP dependency):** Obtain authoritative current records tied to a `boot_id` and stream cursor, then replay newer changes and follow live events. If the cursor cannot be resumed, fetch a new snapshot. Replace the baseline atomically, including empty record sets, without raising notifications for pre-existing states.

cmux is authoritative for record removal and terminal lifecycle. Monk does not time out program records, reparse terminal output, or send feature-detection replies.

### Adapter research and implementation requirements

Findings below are from official documentation and published API/source contracts, not local integration tests. Pin tested versions and inspect installed capabilities/schemas; repository main may differ from released builds.

#### Rex — next adapter, planned complete coverage

- `com.superlogical.terminal.program_status` queries records already held by a terminal, including quiet terminals that reported before Monk started. Discover sessions/blocks through `session.attach_all`, `session.view`, and `session.list_blocks`; account for detached blocks and their focus limitations.
- `session.attach_all` with `event_scope: all` starts server-wide events and returns the session inventory with a sequence boundary. Consume `terminal.program_status_changed` and `terminal.program_status_removed`, plus topology/lifecycle changes.
- Subscribe and buffer before querying terminal records. Verify that each status query's response watermark consistently separates its baseline from later events; apply only newer events for that terminal. Authoritative per-terminal baselines are sufficient; one global status snapshot is not required.
- Rex documents ordered events and disconnects slow consumers rather than silently skipping events. Reconnect and rebuild baselines through queries. Durable replay is unnecessary when current records can be queried; coverage is incomplete during recovery.
- `session.focus_block` selects the exact block and makes its Rex window active in the server model. Separately verify selecting the right session and raising the native macOS window from Monk; server focus alone does not establish that guarantee.
- Inspect the installed status schema for optional text fields and record semantics before enabling richer display.

Sources: [Server API](https://www.superlogical.com/rex/docs/automate/server-api), [method reference](https://www.superlogical.com/rex/docs/reference/api), [Lua/block methods](https://www.superlogical.com/rex/docs/reference/lua), [events](https://www.superlogical.com/rex/docs/reference/events).

#### Herdr Core — following Rex and polish, planned complete coverage

- Integrate **Herdr Core**, used by the Herdr app, not the separate Herdr TUI server/API. Their sessions and contracts are not interchangeable.
- `terminal.list` / `terminal.get` expose stored root `status`, additional `records`, `reported`, and `status_ms`. Records include structured status and optional `app`, `title`, and `msg`. Silence does not erase stored status; never-reporting programs are unreported, not inferred idle. `status_ms` describes a root-state change, not uptime or last terminal output.
- `events.subscribe` returns `{seq, terminals}` as the initial baseline, followed by sequenced updates. A `status` event carries replacement status fields, not a patch to the records map.
- On lag, `missed` supplies a fresh snapshot: replace cached state and discard events at or below its sequence boundary. Reconnect with a fresh subscription baseline; sequence numbers restart with the core process. Plain-mode subscriptions dedicate their connection to notifications; use another connection for queries.
- Attach-stream `FOCUS` frames concern terminal viewers, not desktop app navigation. The researched Core schema does not establish an API to raise Herdr and select a particular pane. Investigate an app-level route; complete status coverage alone does not establish full Monk navigation.
- The API is preview. Inspect `hc schema` / `rpc.discover` and handshake capabilities from the installed build.

Sources: [Core API/event contract](https://github.com/herdrdev/herdr-core/blob/master/schema/README.md), [OpenRPC schema](https://github.com/herdrdev/herdr-core/blob/master/schema/hc.openrpc.json), [Core versus TUI](https://herdr.dev/getting-started).

#### Orca and T3 Code — candidates after VS Code Agent Host

These expose runtime-specific agent state rather than a common OSC record contract. Supporting them would explicitly broaden Monk beyond protocol-native terminal monitoring. They discover state within their own runtimes, not arbitrary agents elsewhere.

- **Orca:** documented JSON CLI (`orca agent list`, agent details) and plugin inventory APIs read existing/last-known state; plugin `agent.status.changed` supplies updates. CLI terminal switching and plugin `terminal.focus` are navigation candidates. The public plugin contract does not document an atomic status snapshot/replay cursor. Treat events as invalidations, re-query inventory, and reconcile after reconnect and periodically; validate freshness, host coverage, truncation, and missing-agent semantics before claiming complete coverage. Blocked/waiting status is not a complete pending-approval queue. Richer internal RPCs are version-coupled, not a supported external monitoring contract. A forwarding plugin requires an explicit installation/consent decision, not a hidden Monk bridge.
- **T3 Code:** its documented external MCP interface supports read-only thread inventory/details (`t3_thread_list`, `t3_thread_read`), run waits, and milestone subscriptions including needs-input and settled outcomes. Follow pagination and re-read current thread state after gaps; milestone retention is bounded and restart-sensitive, not a complete replication stream. Map thread/run state, approvals/questions, archived/settled state, and background work deliberately rather than treating them as OSC states. Returned web links are navigation candidates; exact native-window focus is unverified. First-party HTTP/RPC snapshot/sequence subscriptions are richer but require a deliberate version-pinned integration if used instead of external MCP.

Sources: [Orca CLI](https://orca.dev/docs/cli/reference), [Orca plugin API](https://github.com/stablyai/orca/blob/main/skill-guides/orca-plugin-authoring/references/host-api.md), [Orca events](https://github.com/stablyai/orca/blob/main/skill-guides/orca-plugin-authoring/references/events.md), [T3 external clients](https://github.com/pingdotgg/t3code/blob/main/docs/user/outside-agents.md), [T3 MCP contracts](https://github.com/pingdotgg/t3code/blob/main/packages/contracts/src/orchestratorMcp.ts).

#### IDE AI sessions — no universal extension-status API

These findings concern native IDE agent/chat sessions, not programs running in integrated terminals. No documented, generic host API was established for observing every AI coding extension across VS Code, IntelliJ IDEA, PyCharm, Cursor, Windsurf, and Zed. An installed or activated extension, visible tool window, status-bar label, or shared sessions UI does not establish semantic agent status. OSC 7501 does not expose native chat sessions or make integrated-terminal records externally readable by itself.

Supporting IDE session APIs would explicitly broaden Monk beyond OSC-only monitoring, like Orca and T3 Code. VS Code Agent Host is the strongest direct-adapter candidate from this research. Other approaches generally require agent-specific contracts, hooks, companion plugins, or launch proxies; none is implicitly authorized by this research or changes the delivery order. Evaluate VS Code Agent Host after multiplexers and emulators, before Orca and T3 Code. Findings are documentation/source research, not local integration tests. Current Cursor and Windsurf documentation includes redirects and product/version differences; verify contracts against the installed build rather than assuming successor documentation applies to older releases.

**VS Code Agent Host — promising direct protocol adapter, limited to host-managed sessions**

- Agent Host Protocol (AHP) is an external, agent-agnostic JSON-RPC protocol with session inventory, subscriptions, initial state snapshots, and ordered actions. A possible `VsCodeAgentHostAdapter` would connect to an accessible, authenticated host that already owns the user's sessions. Starting a separate `code agent host` does not prove access to existing IDE sessions; verify endpoint discovery, permissions, and installed-version support first.
- Fetch the session catalogue through `listSessions`, following pagination where supported, and track `root/sessionAdded`, `root/sessionRemoved`, and `root/sessionSummaryChanged`. Subscribe to the root channel before listing, buffer changes, and verify catalogue/query ordering under concurrent creation, removal, and updates. Root catalogue notifications are ephemeral and are not replayed: re-list after reconnect. Session/chat subscriptions provide snapshots followed by ordered actions, with reconnect replay or fresh snapshots; verify the negotiated version's recovery boundaries and host identity across restart.
- Session statuses include `InProgress`, `InputNeeded`, `Idle`, and `Error`. They are bit flags, not mutually exclusive values; `InputNeeded` includes `InProgress`. Detailed pending requests distinguish tool confirmation, questions, and authentication. Do not equate idle with successful completion: use structured turn outcomes, and keep unread, archived, pending-input, and execution state separate. Summary notifications may be coalesced; do not promise lossless attention transitions from catalogue changes alone.
- Coverage is only the connected host's sessions. Legacy Local/extension-host chats and arbitrary extensions' private webviews are not automatically included. The proposed `chatSessionsProvider` extension API contributes a provider's own sessions; it is not a stable external observer API for every provider. Cursor and Windsurf being VS Code forks does not establish AHP support.
- Verify exact-session navigation and native-window raising separately; a session resource URI or subscription does not establish a desktop focus route. Keep the adapter read-only: do not create/resume sessions, submit prompts, respond to pending approvals, or register tools merely to observe status. Prefer summary/status fields, minimize richer session subscriptions, and do not reconstruct state from conversation text or persist prompt/tool payloads incidentally exposed by the protocol.

Sources: [Agent Host architecture, scope, and standalone host](https://code.visualstudio.com/docs/agents/concepts/agent-host), [AHP catalogue and notifications](https://microsoft.github.io/agent-host-protocol/specification/root-channel.html), [session status and requests](https://microsoft.github.io/agent-host-protocol/reference/session.html), [reconnect lifecycle](https://microsoft.github.io/agent-host-protocol/specification/lifecycle.html), [proposed session-provider API](https://github.com/microsoft/vscode/blob/main/src/vscode-dts/vscode.proposed.chatSessionsProvider.d.ts).

**IntelliJ IDEA and PyCharm — no qualifying generic AI-session observer established**

- JetBrains states that AI Assistant does not provide APIs for third-party plugins. IntelliJ Platform tool-window/content APIs can enumerate and activate UI containers, but tabs need not correspond to conversations and visibility is not working/blocked/done state. A companion plugin could supply IPC and some navigation, but would still need a supported semantic status source; private AI Assistant/Junie classes would be version-coupled integrations, not a generic solution.
- The bundled IDE MCP server exposes project/code/search/execution tools, not a documented AI-session inventory, lifecycle subscription, or exact-chat focus API. AI Assistant consuming MCP tools is also a different direction of integration.
- Custom ACP agent configuration is a possible opt-in proxy boundary, not passive discovery of all existing IDE chats. Junie hooks are harness-specific and differ between CLI and ACP modes; do not assume completion or permission hooks fire in every host. Permission hooks can influence approval behavior, so a future monitoring exception must prove it cannot approve, deny, or otherwise change the workflow accidentally. Neither hooks nor a companion plugin is part of the current plan.

Sources: [JetBrains public API statement](https://platform.jetbrains.com/t/service-listener-in-ai-assistant-plugin-for-checking-agent-installments/5107), [tool-window SDK](https://plugins.jetbrains.com/docs/intellij/tool-windows.html), [IDEA MCP server](https://www.jetbrains.com/help/idea/mcp-server.html), [PyCharm MCP server](https://www.jetbrains.com/help/pycharm/mcp-server.html), [custom ACP agents](https://www.jetbrains.com/help/ai-assistant/acp.html), [Junie hooks and host limitations](https://junie.jetbrains.com/docs/junie-cli-hooks.html).

**Cursor and Windsurf — hooks are instrumentation, not complete local-session discovery**

- **Cursor:** local Agent hooks document session start/end, prompt submission, tool activity, and `stop` outcomes such as completed/aborted/error, correlated by conversation/generation IDs. No supported local list-all/current-status snapshot plus recovery contract was established. A pre-tool hook is not proof that an approval dialog is open, and stop describes an agent loop/turn rather than necessarily a completed task. Cloud/background-agent APIs are separate runtime sources; their inventory does not establish coverage of local IDE conversations, and waiting for background work is not waiting for human approval.
- **Windsurf:** Cascade hooks document `pre_user_prompt`, tool pre/post events, and `post_cascade_response`, correlated by trajectory/execution IDs. These can instrument activity and response completion but do not establish authoritative approval-wait status or quiet-session discovery/recovery. Analytics and post-response transcript exports are not substitutes for live status. Do not read transcripts to fill missing state.
- Both require explicit hook installation/configuration and a forwarding destination for Monk. Without an authoritative current-state query, missed callbacks leave coverage unknown; silence cannot establish idle or completion. Defer local support under the present no-hooks/no-bridge policy. Any future exception must declare partial coverage, reconcile after loss where possible, and verify exact-conversation focus independently.

Sources: [Cursor hooks](https://cursor.com/docs/hooks), [Cursor cloud-agent API](https://cursor.com/docs/cloud-agent/api/endpoints), [Cascade hook contract](https://docs.windsurf.com/zh/windsurf/cascade/hooks), [Windsurf analytics](https://docs.windsurf.com/windsurf/accounts/api-reference/cascade-analytics).

**Zed and ACP — agent integration is not an editor-wide observer API**

- No supported external API was established for enumerating all existing Zed agent threads, subscribing to their semantic status, and focusing an exact thread. The public extension API and documented CLI do not establish that contract. Opening the Agent Panel or activating Zed is not exact-session navigation.
- ACP normally connects an editor client to an agent subprocess over stdio. On a connection it controls, a client/proxy can track prompt turns, updates, permission requests, and stop reasons. Optional `session/list` enumerates sessions known to that agent, not every session in the editor, and its standard metadata is not an authoritative live status snapshot. Do not load/resume a session merely to monitor it or assume a second connection is a passive observer.
- An explicitly configured ACP forwarding proxy could expose status for traffic passing through it, but changes agent launches and introduces a Monk-specific bridge. It would not discover arbitrary already-running Zed/JetBrains sessions. ACP support alone therefore does not qualify either IDE as a direct source. MCP tool support and terminal bells likewise do not supply a semantic session-status feed.

Sources: [Zed extension API](https://github.com/zed-industries/zed/blob/main/crates/extension_api/src/extension_api.rs), [Zed CLI](https://zed.dev/docs/reference/cli), [ACP transports and roles](https://agentclientprotocol.com/protocol/v1/transports), [ACP prompt lifecycle](https://agentclientprotocol.com/protocol/v1/prompt-turn), [ACP session listing](https://agentclientprotocol.com/protocol/v1/session-list).

#### Codex Desktop and Claude Desktop — deferred direct app sources

These are agent-specific desktop sources, not OSC 7501 collectors. Supporting them would explicitly broaden Monk's scope like Orca and T3 Code. Public documentation and upstream reports establish research candidates, not tested integrations. Neither changes the delivery order or blocks the cmux → Rex MVP.

**Codex Desktop — promising status schema, existing-runtime access unverified**

- The documented Codex App Server exposes `thread/list`, `thread/read`, `thread/loaded/list`, `thread/status/changed`, and turn completion events. Thread runtime states include `notLoaded`, `idle`, `systemError`, and `active` with flags such as `waitingOnApproval`. These are agent/thread states, not OSC records; map them deliberately rather than equating idle with done or a tool error with session failure.
- Connecting to a separately launched `codex app-server` does not establish access to Desktop's live runtime. Stored threads may be visible while their active turns belong to another app-server instance. An upstream issue reports this existing-Desktop-thread attachment gap; it is evidence of a limitation to investigate, not a normative API guarantee.
- Before promoting an adapter, establish a supported, authenticated external connection to the app-server that owns existing Desktop sessions. Verify quiet-session discovery, notification subscription scope, snapshot/update ordering, reconnect reconciliation, pending-approval visibility, and runtime identity across restart. Do not resume or load threads merely to monitor them: those operations can change runtime state and do not prove attachment to Desktop's active turn.
- Exact thread navigation and native-window raising remain separate, unverified capabilities. Do not infer live status from stored history, rollout files, database timestamps, or Desktop labels to fill the attachment gap.

Sources: [App Server API](https://developers.openai.com/codex/app-server/), [upstream existing-Desktop-thread attachment report](https://github.com/openai/codex/issues/25914).

**Claude Desktop — no qualifying existing-session status contract established**

- Distinguish the Code tab, Cowork, and ordinary chat; an integration for one does not establish coverage of the others. The researched Code-tab documentation does not establish an external current-status snapshot plus subscription API for existing Desktop sessions. Claude Code SDKs, hooks, and agent-facing tools are not automatically a passive external monitoring contract.
- Cowork documents OpenTelemetry export for Team and Enterprise plans, requiring explicit organization configuration and a compatible Desktop build. Settings are loaded when a session starts, so enabling export does not establish coverage of already-running sessions. This Cowork monitoring configuration explicitly excludes Code-tab sessions.
- Cowork events describe prompts, model responses, API requests/errors, tool results, and permission decisions. A permission decision event does not establish an observable queue of requests awaiting approval; a response or successful tool result does not necessarily mean the task is done. No authoritative current-status snapshot, replay/recovery boundary, or complete lifecycle contract was established from this telemetry interface. Silence must not be interpreted as idle or completed.
- Enterprise Compliance APIs provide session metadata and transcripts, but explicitly document no server-side lifecycle `status` for local sessions, including local Cowork and Claude Code sessions. They are not a substitute for live local status and their transcript surface is outside Monk's privacy boundary.
- Defer direct support until a qualifying external contract exists. Any future opt-in telemetry adapter would require an explicit product exception for configuration and collection, metadata-only privacy review, partial-coverage labeling, and separate validation of exact-session navigation. Do not introduce transcript scraping, hooks, or a forwarding helper implicitly.

Sources: [Claude Code Desktop](https://code.claude.com/docs/en/desktop), [Cowork monitoring and event contract](https://claude.com/docs/cowork/monitoring), [Compliance session coverage and local-status limitations](https://platform.claude.com/docs/en/manage-claude/compliance-sessions).

#### Zellij and tmux — multiplexer source candidates

Evaluate `ZellijAdapter` and `TmuxAdapter` as direct sources, not merely OSC passthrough layers. Multiplexers own their panes' PTYs and can collect OSC 7501 independently of the outer terminal; a supported adapter could therefore monitor panes inside Ghostty even when Ghostty does not expose status. No PTY wrapper or agent hooks are inherently required. Pin and test supported releases rather than assuming upstream documentation matches installed builds.

- **Zellij:** native OSC 7501 parsing and probe replies are documented. Verify whether external CLI/plugin APIs expose authoritative current OSC records, live changes, removal, and terminal lifecycle. Preserve raw reported status separately from Inbox states inferred from output, command duration, bells, and notifications; consuming those inferred states would require an explicit expansion of the OSC-only scope. If access requires a forwarding plugin, make installation and consent an explicit product decision rather than introducing a hidden bridge.
- **tmux:** upstream documents `pane_program_state`, `pane_program_name`, and `pane_program_message` formats. Verify release availability and whether queries expose full root/child records, progress, blocked kind, and lifecycle semantics or only a per-pane summary. Evaluate control-mode format subscriptions and current-state queries for discovery and recovery. Subscriptions are rate-limited and may coalesce transitions; polling or format changes must not be presented as a lossless status event stream.
- **Coverage and recovery:** test quiet panes that reported before Monk started, concurrent snapshot/update ordering, pane respawn, server restart, detach/reattach, and reconnect. Declare reduced field support and synchronization limitations explicitly; parsing OSC alone does not establish a complete external status API.
- **Navigation:** identify sources by multiplexer instance and pane incarnation. Selecting an exact inner pane and raising its attached outer terminal window/tab are separate capabilities. Handle detached sessions and multiple attached clients explicitly; do not claim exact Ghostty navigation until a reliable route is verified.
- **Nested sources:** when a multiplexer also forwards status to a monitored outer runtime, avoid counting the same work twice. Define source ownership and grouping explicitly rather than matching untrusted reported labels.

Sources: [Zellij OSC 7501 and Inbox](https://zellij.dev/documentation/inbox.html#osc-7501), [Zellij compatibility](https://zellij.dev/documentation/compatibility.html), [tmux upstream manual](https://github.com/tmux/tmux/blob/master/tmux.1).

#### Additional terminal emulators and runtimes — shared requirements

The following candidates are researched from official documentation and upstream source, not local integration tests. OSC parsing, current-record access, live updates, and exact native-window focus are separate capabilities. Pin supported releases and inspect installed schemas before promising support; live documentation can describe unreleased builds. Keep adapters behind the existing interface. A PTY wrapper and an agent-specific compatibility layer remain outside the plan. TUIOS is a multiplexer/runtime source like Zellij and tmux, included below for its external status contract.

**Promotion gates for every candidate:** discover quiet pre-existing reports without relaunching programs; recover after loss; distinguish unknown from confirmed empty; validate all exposed record fields and lifecycle behavior; prove OSC provenance or declare a scope change; test native navigation separately. Declare sampled status, reduced records, bridge requirements, and navigation limitations independently. Reuse complete-coverage acceptance tests where applicable; none of these candidates is supported merely because it appears in this research.

#### TUIOS — direct records and sequenced runtime events

- Runs on macOS inside an existing terminal and parses OSC 7501 itself, independently of that terminal's support. Its documentation identifies protocol revision 0.2; verify required revision 0.4 behavior rather than assuming parity.
- `get-agent-state` and `list-agents` expose `program_status` records; OSC-derived aggregate state has `source: "program"`. A harness hook can override the aggregate while the OSC records remain readable. Consume those records, not hook-derived agent state or Inbox summaries.
- The Unix-socket `subscribe` stream provides daemon-global `seq`, `boot_id`, lifecycle and `agent-state` events, bounded replay through `after_seq`, and explicit `gap` markers. Re-query current records after gaps or boot changes.
- Verify that every record mutation, including a child, text, or progress change that leaves the aggregate unchanged, produces an observable invalidation. An aggregate-state event stream is not automatically a full record-change stream. Verify snapshot/event ordering; use reconciliation polling or label the limitation if necessary.
- Validate exact inner-pane selection separately from raising the attached outer terminal, including detached sessions and multiple clients. Apply the duplicate-source policy in **Zellij and tmux — multiplexer source candidates** when TUIOS also reports a summary to a monitored host terminal.

Sources: [program status and lifecycle](https://tuios.dev/docs/program-status), [event stream and recovery](https://tuios.dev/docs/control-protocol/event-stream), [repository and macOS installation](https://github.com/Gaurav-Gosain/tuios).

#### Contour — direct daemon API, release-gated

- The documented daemon control API exposes per-pane `programStatus` through `contour ls --json`, plus `pane.programStatusChanged`, pane creation/closure, and client attachment events through `contour events --follow --json`. In-process mode has no control socket; parsing there does not establish an external source.
- Filter records by `origin: "program"`; integration/hook records share the status API but are outside Monk's OSC-only scope. The documented OSC implementation supports revision 0.4 with a 64-record limit, not the reference protocol's 256-record capacity.
- Inspect `contour api list` / `describe` and connection grants. Token-authenticated reads of program status require `screen`, which also permits sensitive screen/block access; explain that permission instead of treating it as status-only access. The owner's Unix socket has broader authority.
- On `events.dropped` or reconnect, invalidate baselines and re-query. Verify the snapshot/subscription boundary, status replacement semantics, daemon identity, and native macOS pane/window focus; do not infer replay guarantees from the presence of events.
- The researched release notes place the daemon-first generation under 0.9.0 unreleased. Gate the adapter on a verified release or explicitly supported development build rather than equating published docs with installed availability.

Sources: [control API, events, origins, and permissions](https://contour-terminal.org/control-api/), [OSC protocol](https://contour-terminal.org/vt-extensions/program-status/), [release notes](https://contour-terminal.org/release-notes/).

#### kitty — full snapshots; live delivery needs an explicit choice

- OSC 7501 support is listed in the 0.50.0 changelog. Authorized remote control (`kitten @ --to SOCKET ls`) exposes the OS-window/tab/pane hierarchy and each pane's `program_status` records. Inspect the supported version's schema for optional fields, inherited app values, and lifecycle behavior; do not infer report times or process ownership from pane metadata.
- `on_program_status_change` watchers receive a complete record list. These callbacks run inside kitty, not on an external subscription socket. A live adapter would require an explicitly installed, opt-in watcher forwarding over local IPC. That is a product exception to the no-Monk-specific-bridge default, not an invisible implementation detail.
- Without a watcher, poll authoritative snapshots and label the adapter as sampled current status: transitions between polls can be missed. No documented atomic snapshot-plus-stream cursor was established. With a watcher, verify installation coverage for existing and newly created panes, ordering, closure, and reconnect reconciliation.
- `focus-window --match id:ID` is a candidate for selecting the exact pane/tab and raising its OS window. Verify it from the packaged Monk app on macOS and namespace IDs by runtime instance. Enable only the necessary remote-control permissions with user consent.

Sources: [changelog](https://sw.kovidgoyal.net/kitty/changelog/), [remote control and authorization](https://sw.kovidgoyal.net/kitty/remote-control/), [watchers](https://sw.kovidgoyal.net/kitty/launch/#watching-launched-windows), [snapshot serialization](https://github.com/kovidgoyal/kitty/blob/master/kitty/window.py), [record representation](https://github.com/kovidgoyal/kitty/blob/master/kitty/program_status.py).

#### diri, termio, and iTerm2 — aggregated-status candidates, not full-record adapters yet

- **diri:** `dirijor session list/get/inspect --json` query existing sessions; `events subscribe --all --json` supports filtering and `--since-seq`; `focus TARGET` selects a session's pane. Native OSC parsing is implemented, but full raw-record export and unambiguous OSC provenance were not established in the public CLI contract. Verify normalized-state mappings, replay gaps, restart identity, and whether hook/blocker detail is mixed in. The researched implementation clears OSC records on process exit, including done/error, so do not import cmux's retention assumptions. Verify the supported app's OS requirement separately from Monk's macOS 14 minimum.
- **termio:** documented `termio tab list --json` / `tab watch --json` provide current status and initial snapshot rows followed by NDJSON changes and heartbeats; `tab focus` documents selecting the tab and bringing the app forward. Watch requires the app and filters to done/needs-you by default: explicitly request all supported relevant states. Listing is project-scoped by default; `list --all` broadens inventory, but does not by itself establish global watch coverage. Website `tab` commands and repository `session` terminology differ; inspect the installed CLI. Full records, rich OSC fields, and externally visible provenance remain unverified. Do not consume transcript paths, on-screen prompts, stall heuristics, or hook-derived results to fill missing OSC data.
- **iTerm2:** parses and stores per-ID OSC records, but documented external interfaces expose a representative session status: `it2 session get-status`, the session `status` variable, and Python `VariableMonitor`. The representative prioritizes blocked before error/done/working/idle and maps blocked to waiting; it is not Monk's reducer or the full record collection. Other protocols, hooks, triggers, and scripts can write the same status, so this interface alone cannot establish OSC provenance. Child/text/progress changes may not change the monitored variable. Full OSC support needs a richer API; accepting mixed-origin session summaries requires an explicit scope decision. Python-based event delivery would also require an authorized helper. Verify exact session activation and native app raising separately.

Sources: [diri CLI](https://diri.sh/docs/cli/), [diri OSC implementation and lifecycle](https://github.com/cristicretu/diri/pull/737), [termio CLI contract](https://termio.sh/docs/cli), [termio OSC implementation](https://github.com/termio-sh/termio/pull/713), [iTerm2 session status and aggregation](https://iterm2.com/documentation-session-status.html), [iTerm2 variable monitoring](https://iterm2.com/python-api/variables.html), [iTerm2 CLI](https://iterm2.com/documentation-utilities.html).

#### Deferred — no qualifying external OSC status contract established

- **Ghostty:** libghostty-vt can parse OSC 7501, but the researched app stream handler ignores program-status notifications. Library support is not an API into existing Ghostty sessions. Monitor a supported multiplexer inside Ghostty instead; do not claim stock Ghostty as a direct source.
- **WezTerm:** the researched OSC parser has no 7501 semantic handler. OSC 1337 user variables and Lua `user-var-changed` are a different protocol and would require producer/configuration changes, not a transparent adapter.
- **Alacritty and Rio:** no qualifying OSC 7501 record snapshot/event API was established in the checked official parser/API documentation. Generic IPC, titles, shell integration, and progress protocols are insufficient.
- **foot and Windows Terminal:** no qualifying contract was established, and neither is a native macOS target. Revisit only with a deliberate platform expansion.

These are research findings, not permanent claims of upstream non-support. Recheck when releases add capabilities; lack of support does not authorize screen/transcript scraping or agent hooks.

Sources: [Ghostty app handler](https://github.com/ghostty-org/ghostty/blob/main/src/termio/stream_handler.zig), [WezTerm OSC parser](https://github.com/wezterm/wezterm/blob/main/wezterm-escape-parser/src/osc.rs), [Alacritty IPC](https://alacritty.org/cmd-alacritty-msg.html), [Rio sequence support](https://rioterm.com/docs/escape-sequence-support), [foot](https://codeberg.org/dnkl/foot), [Windows Terminal OSC dispatch](https://github.com/microsoft/terminal/blob/main/src/terminal/parser/OutputStateMachineEngine.cpp).

### Connection and onboarding

Detect each enabled runtime and explain its coverage and navigation capabilities separately. Rex and Herdr should populate existing records before following live changes; if verification fails, show unknown coverage rather than silently degrading to a complete-looking view. Native app navigation remains a separate capability gate.

For the initial cmux integration:

1. Detect cmux and check socket access from a normally launched Monk app. cmux's [default `cmuxOnly` policy blocks external clients](https://github.com/manaflow-ai/cmux/issues/3089). If necessary, direct the user to cmux Settings → Automation to opt into Automation or Password mode; never change settings or enable unrestricted access on the user's behalf.
2. Check capabilities and explain version or permission issues. On stock cmux, show “Live preview — existing status may be unknown.” With a snapshot-capable version, populate existing reports before following live changes.
3. Offer a synthetic OSC 7501 test in cmux to verify reporting and exact-surface focus.

If cmux is absent, show “Open cmux to monitor sessions.” If disconnected, retain a visibly stale last-known view and retry with bounded backoff. Quitting Monk never changes running sessions. Avoid duplicate alerts with cmux's own notifications; document notification ownership and let the user choose which application alerts.

### Multiplexers and SSH

The navigation unit is the owning runtime's terminal: a cmux surface, Rex terminal block, or Herdr Core terminal. Validate focus capabilities separately for each. For cmux, a program running over plain SSH can report if intermediate layers preserve OSC 7501; focus returns to its local terminal surface. Do not claim support for inner tmux/zellij panes or `cmux ssh-tmux` mirrors until the target build is verified to expose both their reports and focus routes. Show remote host identity only when supplied by cmux metadata.

## Protocol behavior

Use the published [OSC 7501 specification, revision 0.4](https://www.superlogical.com/rex/docs/build/program-status) as the reference. [cmux documents revision 0.3](https://github.com/manaflow-ai/cmux/blob/main/docs/program-status.md); verify the required behavior in the supported build rather than assuming exact parity. **cmux implements the wire parser and protocol enforcement; Monk consumes the parsed subset its API exposes.** The rules below are integration expectations, not a second parser in Monk.

- cmux recognizes OSC 7501 framing and colon-separated key/value reports.
- Each valid report replaces its record completely; omitted fields disappear.
- Require a recognized state. Unknown keys are ignored; duplicate keys use the last value; malformed pairs follow the specification's skip rules.
- `clear` removes the addressed record and descendants; root clear removes all records.
- If an adapter exposes OSC `app`, resolve absent values from the nearest ancestor without copying them into stored child records. Stock cmux does not expose the field in its status events.
- Missing progress is indeterminate, never zero.
- Preserve records across alternate-screen switches. RIS clears all; DECSTR does not.
- On attached-process exit or OSC 133 prompt start, cmux drops `working` and `blocked` and preserves `done` and `error`. cmux separately dismisses `done` and `error` on pane focus; Monk follows the resulting event. Do not invent per-record process ownership: OSC 7501 supplies no PID.
- There is no status heartbeat and no timeout-to-idle. Collector health is separate: on disconnection, show “Disconnected — last known state,” rather than pretending the program is still known to be running.
- Respect the 4096-byte sequence cap, base64 and decoded-text limits, ID limits, and bounded record count. Support 256 records per terminal, with least-recently-updated eviction at capacity.
- Validate the complete report before mutating state. Reject invalid UTF-8, invalid base64, and forbidden decoded controls as specified. Render text literally and neutralize bidi/invisible formatting outside the grid.
- Only reply to feature detection, never to report contents. A collector answers only for states and kinds it implements.

## Attention is not protocol state

Store `state` separately from `attentionGeneration` and `acknowledgedGeneration`.

A new relevant transition creates an attention generation. In Monk, an explicit dismiss acknowledges that generation. Merely opening Monk or focusing a terminal does not acknowledge a permission request. If cmux removes a record, that removal reflects cmux's lifecycle policy, not a Monk acknowledgement.

- `blocked` stays in Needs You while blocked, even if its notification has been seen.
- Acknowledging `done` or `error` in Monk removes it from Needs You but does not remove the record. When cmux emits `dismissed` on pane focus, remove the records cmux removed; do not keep them as live results.
- A subsequent report that genuinely re-enters an attention state can alert again.
- Persisted history never resurrects active records. Current state must come from cmux.

For grouping, compute a display priority over all records: unacknowledged error, blocked, unseen done, working, idle. This is Monk UI policy, not OSC semantics. Never let an idle root hide a blocked child. Display both the chosen summary and child-state counts.

## Privacy and safety

No transcript scraping, agent configuration edits, analytics, or session uploads. If OSC messages become available, keep them out of logs, history, and notifications by default; they can contain secrets.

Treat every reported label as spoofable. Always show its collector-provided terminal origin. Never execute commands, follow paths, construct shell invocations, or choose focus targets from `msg`, `title`, or `app`. Focus targets come from the source registry and are validated on use.

Bound API queues, source counts, records, decoded display fields, and history. Coalesce UI updates while preserving ordered state transitions and attention changes. Validate API responses defensively without duplicating cmux's terminal parser.

## Delivery plan

### 1. Rust + Rune spike on stock cmux

Build the real status item, anchored panel, global shortcut, and exact-surface focus. Test from a packaged accessory app on macOS. Pin the tested Rune revision and cmux release. Use synthetic OSC 7501 reports to verify root/child records, chunking, lifecycle, access modes, and reconnect behavior. Identify which target agents emit OSC 7501 natively. The stock-cmux build is a live preview with incomplete coverage, not the MVP.

### 2. Rex — first planned full-MVP adapter

Implement `RexAdapter` using existing current-record queries and event subscriptions. Verify snapshot/event ordering, discovery of quiet pre-existing sessions, lifecycle, reconnect recovery, and exact native-app navigation against a pinned release. This is the path to full MVP, not a wait for a cmux snapshot API. Ship the Rune panel, structured search, keyboard navigation, attention reducer, connection health, and opt-in notifications once these acceptance gates pass. Keep cmux available with explicit preview/partial-coverage labeling.

### 3. Polish

Add a pinnable panel, optional recent-project history, and notification coordination before expanding to Herdr Core. Enable rich OSC text per adapter after its schema and privacy behavior are verified; cmux still requires opt-in upstream exposure. Apply the same gates to later adapters. Never reconstruct text from sidebar strings.

### 4. Herdr Core — second planned full adapter

Implement `HerdrCoreAdapter` using subscription snapshots, replacement status events, and `missed` recovery. Verify root/child and text semantics, identity across core restart, and quiet-session discovery. Resolve native Herdr app navigation separately; if unavailable, label the adapter as complete-status but navigation-limited rather than claiming the full experience. Do not substitute Herdr TUI's different API.

### 5. Zellij and tmux — multiplexer source adapters

Evaluate `ZellijAdapter` and `TmuxAdapter` as direct OSC sources independent of the outer emulator, including Ghostty. Verify status coverage, lifecycle, and recovery against pinned releases; test exact inner-pane selection separately from outer-window navigation. Decide OSC provenance, any opt-in forwarding bridge, and duplicate-source ownership explicitly using the multiplexer research requirements above.

### 6. Additional terminal emulators and terminal runtimes

Prioritize TUIOS and Contour for direct record APIs, with Contour gated on a verified release or supported development build. Evaluate kitty next if sampled polling or an opt-in watcher bridge is acceptable; consider diri, termio, and iTerm2 only after proving OSC provenance and deciding whether reduced, aggregated status is sufficient. Apply the research promotion gates for coverage, recovery, lifecycle, and separate native navigation before claiming support; none of these candidates blocks the cmux → Rex MVP.

Defer Ghostty, WezTerm, Alacritty, Rio, foot, and Windows Terminal until a qualifying external OSC status contract is established; foot and Windows Terminal also require a deliberate platform expansion.

### 7. Evaluate VS Code Agent Host

After multiplexers and emulators, evaluate a `VsCodeAgentHostAdapter`. Decide explicitly whether to broaden the OSC-only scope. Verify read-only access to the existing session-owning Agent Host, authentication, state mappings, catalogue reconciliation, session subscription recovery, and exact-session native navigation; coverage must exclude unsupported extension-host/private chats explicitly. This candidate does not block the MVP. Keep IntelliJ IDEA/PyCharm, local Cursor/Windsurf, and Zed deferred until a qualifying observer contract exists or an explicit product decision permits hooks, companion plugins, or ACP proxies.

### 8. Evaluate Orca

After VS Code Agent Host, evaluate Orca's supported external APIs, state mappings, authentication, inventory reconciliation, and navigation. Decide explicitly whether any forwarding plugin or version-coupled internal integration is acceptable. Apply the non-OSC scope decision and coverage requirements independently; evaluating AHP does not automatically authorize Orca support. Orca does not block the MVP.

### 9. Evaluate T3 Code

After Orca, evaluate T3 Code's external MCP interface, state mappings, authentication, pagination, bounded milestone recovery, and navigation. Decide explicitly whether a version-pinned first-party HTTP/RPC integration is acceptable instead. Apply the non-OSC scope decision and coverage requirements independently. T3 Code does not block the MVP.

## Acceptance tests

**Stock-cmux preview and MVP**

- Surfaces using identical labels and record IDs remain separate, even when they share a pane. A surface move updates routing without duplicating it; a replaced terminal inherits no status or acknowledgement.
- A blocked child remains visible under an idle root. Clearing a parent removes its subtree, and replacing a report removes omitted progress. Incomplete chunks never change the displayed records.
- An observed `working` record remains working while the program runs silently and the connection is healthy. Prompt start or process exit removes transient records; `done`/`error` survive command exit and are removed when cmux dismisses them on focus.
- Replay and new baselines do not create duplicate notifications. Progress-only updates do not alert; a live blocked-kind change can.
- In stock cmux, a quiet, already-running surface stays unknown until a complete status arrives. A disconnect looks stale, and a replay gap or cmux restart never silently restores old records or implies an empty system.
- The status item appears in the macOS menu bar with no panel open. Clicking it anchors the panel correctly on multiple displays; the global shortcut opens navigation, search receives keyboard focus, and numbered targets stay stable while records change. Verify dismissal and focus handoff on macOS.
- Focus selects the exact cmux surface and raises the correct window from a separately launched Monk. A closed target fails safely. Missing cmux, denied socket access, and incompatible capabilities show distinct, actionable states.
- No agent configuration, launch commands, or transcript files are touched; quitting Monk leaves cmux sessions unchanged.

**Complete-coverage adapters: Rex and Herdr Core; future snapshot-capable cmux**

- Discover a reporting session that started before Monk and sends nothing further, without relaunching it. Recover the same state after a replay gap by fetching a new snapshot. Neither bootstrap nor recovery duplicates sessions or generates alerts for existing state.
- A confirmed empty record set is distinct from unknown coverage. Once coverage is complete, the attention count includes all current reporting surfaces.
- Exercise each snapshot/event boundary with concurrent updates, removals, and terminal creation/closure; no update may disappear or resurrect a removed record. Validate lag/reconnect recovery against the tested runtime, not just mocks.
- Test mixed runtimes: complete Rex/Herdr coverage never turns an unknown cmux surface into a confirmed empty one. Report capability and coverage separately per source.
- A full adapter must focus the correct terminal and raise the correct native app/window from Monk. If Herdr app navigation is unresolved, expose that limitation explicitly despite complete status coverage.
- When rich text is enabled, verify report replacement, app inheritance, and literal rendering of untrusted text. Wire-parser conformance remains the owning runtime's responsibility.

## References

- Product reference: https://cctop.app/
- Normative protocol: https://www.superlogical.com/rex/docs/build/program-status
- Motivation: https://mitchellh.com/writing/program-status-osc7501
- cmux: [Socket API](https://cmux.com/docs/api), [event contract](https://github.com/manaflow-ai/cmux/blob/main/docs/events.md), [0.65.1 release notes](https://cmux.com/docs/changelog/0.65.1), [upstream status API request](https://github.com/manaflow-ai/cmux/issues/18397)
- Rune: [Repository and dependency setup](https://github.com/anomalyco/rune), [desktop examples](https://github.com/anomalyco/rune/blob/dev/examples/README.md#desktop-input-windows-and-overlays), [macOS bundling notes](https://github.com/anomalyco/rune/blob/dev/scripts/mac-app.md)
