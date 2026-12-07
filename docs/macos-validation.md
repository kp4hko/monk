# macOS validation — Rust/Rune live preview

## Step 7 implementation and current result

Packaging and explicit synthetic scenarios are implemented. The packager now
writes `build-evidence.json` beside the signed app, with allowlisted build metadata,
Rune/lockfile pins and the final executable digest. See
[step-7 exercise instructions](step7-exercise.md) and
[agent-emission research](agent-emission.md). Neither synthetic reports nor source
research establishes native agent emission.

This implementation session runs on **Linux**, not macOS. Python tooling tests
(29), workspace tests (135 plus one doctest; two opt-in native tests ignored),
shell syntax and diff whitespace checks pass; changed packaging and synthetic timing have
**not been executed natively**. Previous results below retain their original scope
and provenance. Step 7 tooling is delivered; delivery-wide native acceptance is
**not complete**. No new native passes are claimed.


**Step 0 is closed for the limited preview baseline; step 1's scaffold exit passes.**
Replacement-safe identity remains explicitly unsupported under the plan's gating
option. Full delivery compatibility and the later matrix are not complete.
See [2026-12-06 results](macos-test-results-2026-12-06.md) for native builds/tests,
packaging, read-only cmux probes, and user-reported shell smoke tests. Unlisted
cases below remain unrun; successful compilation is not a desktop-behavior test.

Source: [delivery plan](PLAN-01-RUST-RUNE-CMUX-SPIKE.md), especially steps 0, 1,
5–7. Record failures and blockers alongside passes; never infer a native pass
from mocked tests, successful compilation, or an RPC success.

## Step 5 implementation — native acceptance pending

The shell now consumes the step-4 observer and implements the search/stable-target
panel. This is **not covered by the earlier empty-shell pass**. See
[Rune panel](rune-panel.md) for configuration and the complete native checklist.
Headless panel/worker/placement tests pass. Following the macOS-only Clippy fixes,
the user reports native build/automated tests and packaged-app launch pass. This
supersedes the earlier Linux Rune compilation limitation for the reported native
checks; exact commands/logs and current environment details have not been attached.
Step 6 exact-surface dispatch and cooperative native handoff were subsequently
user-tested as described below; earlier UI results alone do not certify focus.
See [focus implementation and contract](cmux-focus.md).

### Step 6 — complete for the user-tested limited preview

Step 6's exact logical-surface focus gate is complete for the packaged build/setup
exercised by the user: native workspace/window activation and keyboard handoff,
ordinary moves/closures, blocked-versus-done focus behavior, and session/process
non-interference pass by user report. The initial foreground failure and failed
RPC-only retry remain documented below; the cooperative native handoff resolved
the reported activation checklist. This is not a universal compatibility claim.
Exact current environment/revision logs remain unattached. Narrow in-flight races
are covered automatically, not claimed as native passes. Silent same-UUID respawn
is still unsupported under step 0's explicit limitation gate. Delivery-wide and
step-7 acceptance remain separate.

### Step 6 — validation checklist

Headless fake-server tests cover exact UUID routing (including a second window),
nullable reply window ID, route refresh/retry, absent/nonterminal targets, stale
boot/closed registry intents, closure during inventory, reply mismatches, bounded
retry policy, existing Password-authenticated connection reuse and normal
focus-dismissal reduction without acknowledgement. These are not native passes.

On macOS rebuild/package with `scripts/package-macos.sh`, launch Monk independently
of cmux (Finder/open, not as a cmux descendant), and record actual window selection
and keyboard input destination, not only RPC acceptance. Use disposable terminals;
no shell commands are injected by Monk.

| Required focus check | Changed-build result |
| --- | --- |
| Return, digit and click select exact UUID; identical labels; two surfaces in one pane | UNRUN |
| Inactive workspace; another window; minimized target window restored/raised | PASS, user reports workspace/window activation checklist fully works after cooperative handoff |
| Spaces and fullscreen foreground/input handoff, no Monk reopening | User reports workspace/window checklist fully works; no separate per-case logs attached |
| Move selected target while request is pending; only same surviving UUID retried | UNRUN natively |
| Close target; “Session no longer available”; never another surface | Ordinary closure check PASS, user-reported; pending-request race remains UNRUN natively |
| Permission/blocked status is not acknowledged by Monk focus; cmux dismissal events reduce normally | PASS, user-reported: blocked remains, separate done child disappears on focus (inspected in details) |
| Silent same-UUID respawn isolation | UNSUPPORTED by pinned cmux; remains gated, not a pass |

### User-reported step-6 results — initial surface.focus-only implementation

The user reports the changed build/package and independent launch succeeded.
Return, digits and clicks select the intended surface; harmless typed markers
confirm input delivery when cmux is active. Workspace/window testing confirmed:

| Scenario | User-reported result |
| --- | --- |
| cmux window already focused | PASS: selected pane changes correctly |
| cmux window minimized | PASS: restores and selects intended pane |
| Another window focused, or nonminimized cmux window not visible | FAIL: target pane changes in background, cmux remains unfocused/not visible |

**The foreground activation gate fails on that build.** Exact selection is not a
complete native focus pass. Specific Spaces/fullscreen, identical-label/tab cases,
environment details and logs were not supplied; do not infer them from this report.

Follow-up implementation adds explicit `window.focus` for the owning UUID returned
by successful `surface.focus`, on the same connection. Pinned source already attempts
activation during surface focus, so this is a targeted retry, not a proven cure.
The user rebuilt/launched that follow-up and repeated the obscured-window case:
**FAIL, unchanged behavior**. Explicit `window.focus` did not repair foregrounding.

The next implementation uses native macOS 14+ cooperative activation. Rune's launcher
is explicitly nonactivating: keyboard focus does not make Monk the active app. On
selection, Monk requests its own activation, retains the authenticated request
socket's exact `NSRunningApplication` peer on the main thread, and yields activation
before allowing the RPCs. The panel is no longer explicitly hidden before this
handoff. After exact surface/window acceptance, Monk submits a cooperative activation
request for that retained app, then hides. It never searches by app/bundle name,
launches another instance, requests Accessibility/Automation permission or uses
AppleScript. Dismissal/foreground changes cancel an unfinished handoff rather than
stealing focus back. Native API rejection is visible.

The user now reports **the workspace/window activation checklist fully works**
on the cooperative-handoff build, plus successful moved-target and ordinary
closed-target checks. This supersedes the earlier foreground failure for that
reported checklist. This is user-observed native behavior, not an inference from
RPC acceptance; exact per-case logs/environment details have not been attached.
The ordinary move/close passes do not certify a move/close during a pending RPC.
The user subsequently confirmed the blocked/permission case behaves as expected:
it remains blocked/Needs You after focus. They inspected child-record details and
confirmed the separate done record is dismissed on focus as expected. After quitting
and restarting Monk, all terminals are discovered but their statuses remain unknown
until a new event arrives; this is the expected in-memory-only baseline behavior.
The user also confirmed cmux's terminals and the running fixture continue unaffected
while Monk is quit: session/process non-interference PASS, user-reported. The cmux
blocked indicator while Monk is stopped was not separately confirmed.
Escape/dismissal during a pending handoff and idle no-activation behavior also
remain unconfirmed.

### User-reported step-5 native results

| Check | Result |
| --- | --- |
| Build and automated tests | PASS, user-reported; logs/individual command outcomes not attached |
| Launch packaged `.app` | PASS, user-reported |
| No Dock icon; closed-panel lifetime; Quit | PASS, user-reported |
| Tray activation and Ctrl+Alt+Cmd+K focus search | PASS, user-reported |
| Escape and click-outside dismissal | PASS, user-reported |
| Search and arrows | PASS, user-reported |
| Digits, Return and clicks | PASS for reaching the explicit step-6 focus-not-implemented gate; not a focus pass |
| Status updates preserve numbered targets | PASS, user-reported |
| Closed targets after reopening | PASS, user clarified the closed terminal disappeared after reopening |
| Same-opening closed-target slot | UNRUN natively: manipulating another window dismisses Monk on focus loss, as designed. Headless closure/tombstone tests pass; no native pass claimed |
| Synthetic status display | PASS for user-observed record details, many working children and known-working session summary. Blocked-child/idle-root grouping and final confirmed-empty display not yet individually confirmed |
| Progress visibility and replacement | PASS, user observed 42% → unknown → 0% during execution after the layout change, using the progress fixture. General text fit beyond the observed progress remains unverified |
| Packaged-app disconnection/reconnection | PASS for user-observed cmux quit/relaunch: Monk showed “cmux not found” while cmux was closed, then returned to Connected automatically. Stale-record presentation and complete coverage are not established by this check |
| Packaged-app Password entry | UNRUN |
| Mixed-scale placement, primary-display fallback, Spaces/fullscreen | UNRUN |
| VoiceOver | SKIPPED at user request; accessibility acceptance is not claimed |

Current macOS/cmux versions, display setup, Monk revision/dirty state and test date
were not supplied with this report; do not silently inherit the baseline host's
versions. Shortcut conflicts and native focus handoff remain unverified.

## Reproduction and evidence

Before testing, record date, Monk revision/dirty state, macOS version/build,
architecture, Xcode/SDK, `rustc -Vv`, Cargo version, deployment target, lockfile
revision, Rune commit and matching upstream workspace patches, cmux installed
version/build and corresponding source revision. Attach commands, actual results,
and sanitized evidence to each row. Record display scaling and Spaces setup for
UI/focus tests. The initial native environment and results are recorded in the
linked report; broader display/Spaces checks remain outstanding.

Native-tested combination:

- Rune `a990f2b9ad5f2644a9b69ee7c245f4829a0343c5`, Rust 1.100.1.
- cmux 0.65.2 build 113, source `12023d89feb5425c766ba05e8d8e4cfc176e3991`
  (tag `v0.65.2.2`); see cmux-0.65.2-source.md.

Run from any directory:

```sh
/path/to/monk/scripts/package-macos.sh
# Optional positive integer bundle build number:
MONK_BUILD_NUMBER=2 /path/to/monk/scripts/package-macos.sh
# Use the exact fresh path printed by the script:
open "/printed/target/path/monk-package.XXXXXX/Monk.app"
```

Requires macOS 14+, native Rust/Cargo, Xcode command-line tools, and Python 3.
The script uses the repository manifest and Cargo metadata target directory,
`cargo build --locked --release`, an explicit native target, and deployment target
14.0. It expects package and binary `monk-app`. It fails if the workspace or lock
is absent, never generates dependency pins, and creates a fresh output directory
on every successful build. It accepts no destination and does not replace an
installed app. Failed packaging may leave an inspectable partial output directory.

Verify the printed bundle's plist and signature independently:

```sh
plutil -p "/printed/path/Monk.app/Contents/Info.plist"
codesign --verify --strict --verbose=2 "/printed/path/Monk.app"
codesign -dv --verbose=4 "/printed/path/Monk.app"
```

Expected metadata: `dev.monk.app`, `LSUIElement=true`, minimum macOS 14.0,
short version from the package's numeric major.minor.patch (prerelease/build suffix
omitted), build number from `MONK_BUILD_NUMBER` (default 1). The script ad-hoc
signs and verifies locally. This is **not** Developer ID signing, notarization,
Gatekeeper approval, a universal binary, or a release pipeline. `--locked`
constrains dependency resolution; identical output bytes across SDKs/toolchains
are not promised. The empty shell must not require unbundled runtime resources;
if Rune requires resources/frameworks, packaging them is an additional gate.

## Step 0/1 prerequisites and native shell

| Gate | Required evidence / acceptance | Status |
| --- | --- | --- |
| Compatibility capture | Sanitized allowlisted capabilities, stream acknowledgement, topology, status/chunks and lifecycle captures from the installed cmux build | PASS for baseline — projected capabilities/topology, ack, status/chunks and prompt/focus lifecycle fixtures saved; broader lifecycle/recovery cases remain later gates |
| External access/auth | Independently launched app; Automation and Password; authenticate request and stream sockets separately; never retrieve stored password or change settings automatically | PASS for baseline — external Ghostty request/stream probes pass in Automation and Password, bad password rejected, manual mode-change revokes both connections; default denial user-observed. Production Monk transport remains later work |
| Rune background example | Build pinned upstream background example; native status item and windowless accessory lifetime | PASS — isolated accessory build/package; user confirmed tray, note persistence across close/reopen, no Dock icon, Quit |
| Rune launcher example | Build pinned upstream launcher example; focused launcher panel and global shortcut from an accessory `.app`; no webview/NSPopover substitution | PASS — user confirmed Ctrl+Alt+Cmd+K, focused search, Return, Escape and click-outside dismissal; one-chord source delta documented |
| Pins and headless scaffold | Working Rune commit, all matching workspace patches, lockfile, toolchain; core/adapter tests without a desktop | PASS — pinned dependencies/patches/lockfile and Rust 1.100.1 build/test/package; upstream accessory examples and shortcut pass user checks |
| Respawn identity | Determine replacement/incarnation contract; reused surface UUID must not inherit records or acknowledgements. If indistinguishable, document and gate as unsupported, not passed | RESOLVED AS UNSUPPORTED — installed-build source verified; explicit compatibility gate documented in compatibility.md. No live respawn or replacement-safe identity pass claimed |
| Packaged empty shell | Build/sign/verify bundle; launch normally without cmux shell environment; no Dock icon; remains alive with panel closed; Quit works | PASS — automated build/sign/verify plus user-reported shell smoke; final lint-only rebuild not interactively retested |

## Step 3 Rust-client smoke validation

The user confirmed all checks in the external-terminal checklist passed as
expected: native workspace tests/Clippy/formatting, explicit multi-window/workspace
terminal inventory and browser filtering, implicit discovery, missing explicit
path without fallback, restricted-access denial and Password-required reporting.
See [cmux client](cmux-client.md) for scope and provenance. No new environment
manifest or raw captures were supplied. This is not a Finder-launched app test,
a successful live Rust Password login/revocation test, or a full inventory
lifecycle/respawn pass. Those cases and the grouped delivery matrix remain open.

## Required native matrix (plan step 7)

Every case in a grouped row must receive its own result/evidence before that row
can pass. **PARTIAL** means some prior cases passed, not that every listed case
passed. Detailed per-case evidence and limitations are in the reports above and
[step-4 results](macos-step4-results-2026-12-06.md). The step-7 changed tools still
require a fresh packaged run with its build evidence attached.

| Area | Required cases and acceptance | Status |
| --- | --- | --- |
| Access | Missing cmux; default denial; Automation; Password; bad password; revoked access; normal independent app launch, including Finder. Distinct actionable states; secrets redacted | PARTIAL: prior external probes/Rust client pass; packaged missing/reconnect and independent launch user-reported pass; packaged Password entry/revocation and explicit Finder case UNRUN |
| Inventory | Multiple windows/workspaces; identical labels; multiple surfaces in one pane; moves; closes; respawn. UUID routing; replacement cannot inherit state/acknowledgements | PARTIAL: prior multi-window/workspace inventory and staged moves/closes pass; identical labels/shared-pane cases UNRUN; silent same-UUID respawn UNSUPPORTED |
| Status | Root/child; blocked child + idle root; 0/1/32/33/256 records (verify actual chunk boundaries); replacement; clear subtree/root; real prompt/process exit; focus dismissal; absent progress. Atomic complete sets, no invented text or timeout | PARTIAL: prior live capture/verifier covers synthetic sets/chunks/replacement/clear, real prompt and focus dismissal; UI progress and blocked/done behavior user-reported pass. Attached terminal-process exit UNRUN; changed generator native rerun UNRUN |
| Recovery | Disconnect; same-boot resume; retention gap; restart/boot change; incomplete chunks at every interruption boundary; local queue overflow; quiet unknown surface. Stale/unknown coverage remains explicit; health is not coverage | PARTIAL: prior headless native observer/replay checks pass including interruption boundaries, gap, restart, overflow and quiet unknown; packaged reconnect/quiet unknown user-reported pass. Packaged stale rendering and fault matrix UNRUN; explicit server slow-consumer signal unverified |
| UI | Closed-panel lifetime; tray click and configurable shortcut/conflict; search; fixed numbering 1–9 and arrow/Return navigation; Escape/focus loss; Retina/mixed scales; Spaces; VoiceOver. Verify tray anchoring/clamping, search focus and active-display fallback | PARTIAL: step-5 user-reported basic interaction passes above; shortcut conflict, mixed scales/placement and display fallback UNRUN; VoiceOver SKIPPED by user, not passed |
| Focus | Exact surface (including shared pane); moved target; closed/replaced target; correct native window; inactive workspace/other window; minimized/fullscreen; Spaces. Observe actual foreground/input destination, not just RPC success; no fallback to another session | PARTIAL: limited-preview step-6 user-reported gate passes above; shared-pane/identical-label, pending-request races and separate Spaces/fullscreen logs outstanding; silent replacement UNSUPPORTED |
| Non-interference | No agent configuration or transcript access; no hooks/wrappers or injected shell commands; no session changes on Monk quit | PARTIAL: no-session/process-change on Monk quit user-reported PASS; tools are OSC-only by source/test, no agent integration added. Native agent runtime attribution/audit UNRUN |

Synthetic reports must be run explicitly by the tester inside the chosen cmux
terminal. Generator and capture/verification scripts now live under scripts/. Real lifecycle tests cannot
be replaced by synthetic status events. Keep passwords and full raw responses out
of committed logs. Opening/focusing the panel must not acknowledge blocked records.

## Target-agent emission investigation

See [agent-emission.md](agent-emission.md) for version-pinned public-source
research, methods and limitations. Several agents have documented but untested
native emitters; **none has execution-verified native emission in this work**.
No explicit target list existed, so the report labels its bounded candidate set.
No hooks, wrappers, agent configuration edits or integration layer were added.
No evidence means unknown, not proven unsupported.

## Completion rule

Step 0 is closed for the documented native baseline, with the explicit unsupported
respawn-incarnation gate; step 1's scaffold exit passes (worker plumbing is deferred
explicitly). See compatibility.md for scope and the native test report for evidence.
The full delivery still requires the remaining plan gates. Any failed, unsupported, or unrun case
remains explicit; stock cmux quiet pre-existing statuses may remain unknown.
