# Monk — a protocol-native agent monitor

## Product

A keyboard-first macOS menubar app, similar to [cctop](https://cctop.app/), that answers:

1. Which sessions need me?
2. What is everything else doing?
3. How do I jump to the right pane?

Unlike cctop, Monk does not install agent hooks, read agent transcripts, or maintain agent-specific integrations. Programs report their own status using OSC 7501. Monk works equally well with coding agents, builds, deployments, and other reporting programs.

**Initial platform:** macOS 13+, SwiftUI/AppKit. Protocol and state-management code remain independent of the UI.

## Fundamental constraint

OSC 7501 is a program-to-terminal protocol, not a discovery or subscription API. It provides no way for a separate app to query terminal records. A menubar app cannot simply listen for every OSC on the machine.

**Initial integration: cmux.** Assume cmux exposes the required APIs for current OSC 7501 records, record/lifecycle changes, terminal identity, and exact-pane focus. Monk is a client of those APIs; cmux owns terminal parsing and protocol lifecycle semantics.

The MVP requires neither a PTY wrapper nor a Monk-specific bridge service. Existing reporting sessions in cmux are discovered on connection, without changing how agents are launched. Programs must emit OSC 7501 natively; non-emitting agents are explicitly unsupported, not guessed from screen contents.

Other terminal emulators come later through terminal adapters. Concrete cmux method names, transport details, and minimum supported version must be pinned during implementation rather than invented in this design.

## Experience

### Menubar

A compact monochrome glyph with a count of sessions needing attention. Optional semantic color:

- Red: an unacknowledged failure.
- Amber: a blocked session.
- Blue: an unseen completion.
- Green: work is running and nothing needs attention.
- Muted: idle or no sessions.

Always pair color with a symbol and text. Count sessions, not nested records, so one agent with ten workers does not dominate the badge.

### Panel

A roughly 420-point-wide popover; optionally pinnable as a floating window.

```text
 Monk                           2 need you   ⚙
 ────────────────────────────────────────────
 Search sessions…                          /

 NEEDS YOU
 1  ◇ api-service                 Permission
      Claude Code · cmux / api / pane 3
      Allow deployment to staging?        2m

 2  ✓ docs-site                         Done
      Codex · cmux / docs / pane 2
      Updated navigation and tests       35s

 WORKING
 3  ● payments                          42%
      Pi · cmux / payments / pane 1
      Running integration tests
      ▸ 2 child records

 IDLE
 4  ○ infra
      Terraform · cmux / infra / pane 1

 ────────────────────────────────────────────
 Sessions   Recent                 ⌘K Navigate
```

Each card has a title, reported app, trusted source terminal, status message, and time since its status changed. Do not label this time as process uptime. Show progress only when reported; otherwise use an indeterminate indicator.

An expandable detail view lists child records, connection health, record ID, and focus capability. If project or working-directory metadata is unavailable, fall back to terminal label; never infer a project from `msg`.

### Navigation

- Configurable global shortcut opens navigate mode.
- `1–9` focuses the corresponding visible session.
- Arrow keys select; Return focuses; Escape closes.
- `/` searches title, app, message, and available project metadata.
- “Next needing attention” cycles blocked, failed, and unseen-completed sessions.
- Snapshot the numbered order while navigate mode is open; incoming events must not move targets under the user's fingers.

Focus goes through cmux to the originating workspace and pane, then raises cmux. Revalidate the target before focusing; if the pane has closed, show “Session no longer available” rather than jumping to a different pane. Future terminal adapters must declare their focus capabilities explicitly.

### Notifications

Off by default or explicitly enabled during onboarding. Notify on entry into `blocked`, `done`, or `error`, and on a blocked-kind change. Repeated messages and progress updates do not repeatedly alert. Coalesce bursts per source and rate-limit desktop notifications.

Clicking a notification focuses the source. Never offer an “Approve” action: OSC 7501 describes state but does not authorize or implement interaction.

### Recent

Store optional, bounded local history of session labels and trusted project locations. Messages are not persisted by default. Opening a recent item opens its known project or terminal application; it does not claim to resume an agent conversation. Do not store transient pane handles as durable resume links.

Worktree cleanup, token accounting, conversation history, model details, and costs are outside the initial scope: OSC 7501 does not carry them.

## Architecture

```text
 Reporting programs
       │ OSC 7501 over their existing PTYs
       ▼
 cmux — parsing, records, lifecycle, pane identity
       │ existing cmux API
       ▼
 CmuxAdapter — snapshot, changes, health, focus
       │ normalized terminal events
       ▼
 Monk state store
 ├─ source registry
 ├─ per-pane records
 ├─ attention reducer
 └─ notification policy
       │
       ▼
 Menubar / panel / history
       │ focus(workspace, pane)
       └──────────────────────────► CmuxAdapter → cmux
```

### Source identity

The primary key is `(cmuxInstance, paneIncarnation, recordId)`, not `app`, title, cwd, PID, or socket connection. Root uses an internal empty record ID. Use cmux's stable IDs and retain workspace/window references for focus. Reconnection must not change identity; a closed pane's replacement must not inherit its records or acknowledgement state.

Keep these categories separate:

- **Reported:** state, ID, app, title, message, kind, progress. Untrusted program input.
- **Source metadata:** terminal app, window/tab/pane handles, lifecycle, connection health, optional cwd. Supplied by the collector, not by OSC message text.
- **Presentation:** effective inherited app, attention, acknowledgement, grouping, user aliases.

Do not assume hierarchical records are separate processes or actual agent subagents. They are records grouped by path.

### Terminal adapter boundary

Keep a small internal interface, implemented first by `CmuxAdapter`:

- Connect and report API compatibility and connection health.
- Obtain a complete snapshot of panes, metadata, and current records.
- Observe record replacement/removal and pane lifecycle changes.
- Focus a source-owned workspace/pane target and return success or failure.

These are internal responsibilities, not proposed cmux wire-method names. Use cmux's existing transport, authentication, and API framing; do not introduce a parallel daemon or event protocol.

Snapshot and subscription must form a consistent view. Use cmux's ordering/revision facilities where available; otherwise buffer changes during bootstrap and reconcile against a fresh snapshot. On an ordering gap or uncertain state, resynchronize rather than guess. Reconnection replaces the source snapshot atomically without replaying existing attention states as new notifications.

cmux is authoritative for record removal and terminal lifecycle. Monk does not independently time out records, reparse terminal output, or send feature-detection replies.

### Connection and onboarding

1. Detect cmux and connect to its API.
2. Check the required capabilities and explain any version or permission issue.
3. Populate existing sessions from a snapshot, then follow live changes.
4. Offer a synthetic OSC 7501 test in cmux to verify reporting and exact-pane focus.

If cmux is absent, show “Open cmux to monitor sessions.” If disconnected, retain a visibly stale last-known view and retry with bounded backoff. Quitting Monk never changes running sessions. Avoid duplicate alerts with cmux's own notifications; document notification ownership and let the user choose which application alerts.

### Multiplexers and SSH

The MVP's navigation unit is a cmux pane. Nested tmux/zellij sessions are not independently addressable unless cmux explicitly exposes their identities and focus routing; do not claim inner-pane support.

Remote programs can report through an SSH PTY in cmux if intermediate layers preserve OSC 7501. Focus returns to that local cmux pane. Remote host identity is shown only when supplied by cmux metadata, never inferred from reported text. Broader remote and nested-multiplexer support comes later.

## Protocol behavior

Follow the semantics of the published [OSC 7501 specification, revision 0.4](https://www.superlogical.com/rex/docs/build/program-status). **cmux implements the wire parser and protocol enforcement; Monk consumes its parsed records.** The rules below define integration expectations, not a second parser in Monk.

- cmux recognizes OSC 7501 framing and colon-separated key/value reports.
- Each valid report replaces its record completely; omitted fields disappear.
- Require a recognized state. Unknown keys are ignored; duplicate keys use the last value; malformed pairs follow the specification's skip rules.
- `clear` removes the addressed record and descendants; root clear removes all records.
- Resolve `app` from the nearest ancestor when absent. Inheritance is computed, not copied into stored child records.
- Missing progress is indeterminate, never zero.
- Preserve records across alternate-screen switches. RIS clears all; DECSTR does not.
- On attached-process exit or OSC 133 prompt start, drop `working` and `blocked`; preserve `done` and `error`. Do not invent per-record process ownership: OSC 7501 supplies no PID.
- There is no status heartbeat and no timeout-to-idle. Collector health is separate: on disconnection, show “Disconnected — last known state,” rather than pretending the program is still known to be running.
- Respect the 4096-byte sequence cap, base64 and decoded-text limits, ID limits, and bounded record count. Support 256 records per terminal, with least-recently-updated eviction at capacity.
- Validate the complete report before mutating state. Reject invalid UTF-8, invalid base64, and forbidden decoded controls as specified. Render text literally and neutralize bidi/invisible formatting outside the grid.
- Only reply to feature detection, never to report contents. A collector answers only for states and kinds it implements.

## Attention is not protocol state

Store `state` separately from `attentionGeneration` and `acknowledgedGeneration`.

A new relevant transition creates an attention generation. An explicit dismiss or verified source interaction acknowledges that generation. Merely opening Monk does not acknowledge every session. Focusing a terminal alone does not clear a permission request.

- `blocked` stays in Needs You while blocked, even if its notification has been seen.
- Acknowledged `done` and `error` leave Needs You but remain visible as results until replaced, cleared, or removed by the terminal's presentation policy.
- A subsequent report that genuinely re-enters an attention state can alert again.
- Persisted history never resurrects active records after restart without a live source snapshot.

For grouping, compute a display priority over all records: unacknowledged error, blocked, unseen done, working, idle. This is Monk UI policy, not OSC semantics. Never let an idle root hide a blocked child. Display both the chosen summary and child-state counts.

## Privacy and safety

No transcript scraping, agent configuration edits, analytics, or session uploads. Do not log OSC messages by default; they can contain secrets. Offer a setting to hide messages in notifications.

Treat every reported label as spoofable. Always show its collector-provided terminal origin. Never execute commands, follow paths, construct shell invocations, or choose focus targets from `msg`, `title`, or `app`. Focus targets come from the source registry and are validated on use.

Bound API queues, source counts, records, decoded display fields, and history. Coalesce UI updates while preserving ordered state transitions and attention changes. Validate API responses defensively without duplicating cmux's terminal parser.

## Delivery plan

### 1. cmux integration spike

Pin cmux's concrete API contract and minimum version. Implement `CmuxAdapter`, snapshot/bootstrap reconciliation, live updates, and exact workspace/pane focus. Use synthetic OSC 7501 reports to verify root/child records, lifecycle, and reconnection. Establish which target agents emit OSC 7501 natively.

### 2. cmux-first MVP

Ship the native menubar panel, attention reducer, search, keyboard navigation, connection health, and opt-in notifications. Onboarding connects to cmux and discovers existing sessions—no wrapper command, agent plugin, or agent configuration edit.

### 3. Polish

Add notification coordination guidance, optional recent-project history, accessibility improvements, and robust API compatibility diagnostics.

### 4. Other terminal emulators

Add adapters behind the same internal interface, based on each terminal's actual APIs. Declare discovery, status, lifecycle, and focus capabilities explicitly. A PTY wrapper is not part of the current plan; reconsider only if a future terminal cannot expose the required data. No agent-specific compatibility layer in the core product.

## Acceptance tests

- Two panes using identical app names, titles, and record IDs remain separate.
- A blocked child remains visible under an idle root; clearing a parent removes its subtree.
- A report omitting an old message or progress removes it.
- cmux integration fixtures cover parsed record replacement, removal, inherited app, unknown states, and safe display of untrusted text; wire-parser conformance remains cmux's responsibility.
- A command that emits once and runs silently for an hour remains working.
- Done/error survive command exit; working/blocked do not. Collector loss is shown distinctly from command exit.
- Progress updates do not spam notifications; a new blocked kind can notify.
- Snapshot/reconnect does not duplicate sessions or replay old notifications as new transitions.
- Navigate-mode numbering stays stable while records change.
- Unsupported agents show “No status reported,” never an inferred busy state.
- Existing cmux sessions appear on initial connection without relaunching agents.
- Focus selects the correct cmux workspace and pane; a closed target fails safely.
- cmux absence, incompatible API versions, and disconnects produce actionable UI states.
- No agent configuration, launch commands, or transcript files are touched; quitting Monk leaves cmux sessions unchanged.

## References

- Product reference: https://cctop.app/
- Normative protocol: https://www.superlogical.com/rex/docs/build/program-status
- Motivation: https://mitchellh.com/writing/program-status-osc7501
