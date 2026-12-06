# Native test results — 2026-12-06

## Environment

- Host: macOS 27.2.1 (26B131), arm64; session launched in Ghostty, independently of cmux (user-reported).
- SDK: 27.2, Command Line Tools; full Xcode not installed.
- Rust: 1.100.1 (20ddd0171, 2026-11-25), LLVM 23.1.5; Cargo 1.100.1.
- Active toolchain: repository override from `rust-toolchain.toml`, 1.100.1-aarch64-apple-darwin.
- Workspace minimum Rust: 1.98; actual tested compiler: 1.100.1. Earlier Linux evidence used 1.95.0 and is not the current native pin.
- HEAD: `8c12230fa3706a9de43c80160213bc16ba0126bc`; implementation files are untracked/dirty, not represented by HEAD alone.
- Cargo.lock SHA-256: `07acc7d5cd01a46a384599d429cc16f86eadc44a0343f937508719d0a19ddd5b`.
- Rune: `a990f2b9ad5f2644a9b69ee7c245f4829a0343c5`, all matching patches retained.
- cmux installed application plist: 0.65.2, build 113. Corresponding source revision is not yet established; the source research candidate is not assumed to match.
- Access mode: Automation. An explicit user-supplied socket path was used, not default-path discovery. Path omitted here.

## Automated checks

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS |
| `MACOSX_DEPLOYMENT_TARGET=14.0 cargo test --locked --workspace` | PASS: one unit smoke test and one doctest; app compiles but has no UI/reducer/integration tests |
| `MACOSX_DEPLOYMENT_TARGET=14.0 cargo clippy --locked --workspace --all-targets -- -D warnings` | PASS after replacing a manual range check in the macOS tray glyph with `Range::contains` |
| `bash -n scripts/package-macos.sh` | PASS |
| `./scripts/package-macos.sh` | PASS: release build, plist lint, ad-hoc signing and strict verification |
| Bundle metadata inspection | PASS: `LSUIElement=true`, `LSMinimumSystemVersion=14.0` |
| `git diff --check` | PASS for tracked diff; scaffold remains untracked |

Cargo emits manifest warnings for the currently unused `monk-cmux` workspace dependency and the adapter's test-only use of `monk-core`. These are not Clippy failures; no warning-free-build claim is made.

Fresh final bundle: `target/monk-package.lIbSpA/Monk.app`. Not launched by the agent; interactive smoke results below concern the user's earlier packaged build.

## Read-only cmux probes

Raw API responses, topology labels, routing IDs, credentials and socket paths were not saved. Output was projected to the fields/counts below. Probes used bounded line reads and socket deadlines.

| Probe | Result |
| --- | --- |
| `system.capabilities` | PASS: `ok=true`, `protocol=cmux-socket`, `version=2`, `access_mode=automation` |
| Required advertised methods | Present: `window.list`, `workspace.list`, `surface.list`, `surface.focus`, `surface.respawn`; no focus/respawn invocation |
| Separate `events.stream` connection | PASS: first frame `ack`, protocol `cmux-events`, version 1, boot ID present |
| Ack recovery fields | `replay_count=0`, `resume.gap=false`, `restore_gap=false`; `restore_pending` absent |
| Heartbeat | PASS: received at configured 15-second interval, same boot as ack |
| All-window topology queries | PASS for current inventory: 1 window, 1 workspace, 2 surfaces, both terminal surfaces; surface/pane/window/workspace routing IDs parse as UUIDs |

Topology enumeration does not establish a status baseline. One-window inventory does not validate multi-window scenarios. No status events arrived during this short probe, and no synthetic status was emitted. Probes do not establish independently launched Monk app socket access; the app has no adapter yet.

## User-observed shell smoke test

User reported that the earlier packaged app has no Dock icon, the tray remains usable, and Open, Escape, focus-loss dismissal and Quit work. These are manual user-reported passes, not agent-driven desktop automation. The minimal glyph lint fix does not change window lifecycle behavior, but the final fresh bundle has not been interactively retested.

## User-run synthetic OSC capture

The user explicitly ran `scripts/cmux-status-fixtures.py` in a disposable cmux terminal after the external listener acknowledged its subscription. The listener selected only that terminal via a unique synthetic marker; no other terminal records were saved. The listener has now been stopped.

Verified **1,233 event frames forming 336 complete snapshots**: every chunk index/count, metadata consistency, unique record IDs and total record counts passed. All chunks contained at most 32 records. Observed boundaries: empty/1/32 records each in one chunk, 33 in two chunks, and 256 in eight chunks. An idle root coexisted with a blocked permission child with absent progress; progress 42 disappeared after report replacement; parent clear removed descendants while preserving a sibling. The final explicit root clear produced an empty snapshot. No capture failures or omitted test events were recorded.

A compact subset of 16 complete snapshots is retained at `crates/monk-cmux/tests/fixtures/cmux-0.65.2-status.jsonl`, alongside a provenance/checksum manifest. Run `python3 scripts/verify-cmux-compat.py` to verify it. This is a **projected live capture**, not raw wire data: routes/timestamps/text are omitted, IDs anonymized, and unallowlisted record kinds are mapped to `unknown`. That mapping does not prove a wire-level kind value or absence. Selected snapshots introduce sequence gaps; this is not a continuous replay fixture.

These are runtime-contract checks, not tests of a Monk reducer or adapter (neither is implemented). The explicit final clear does not verify shell-prompt or process-exit cleanup.

## User-run prompt and focus lifecycle capture

A separate subscription was acknowledged before the user ran `scripts/cmux-lifecycle-fixture.py` in the same disposable terminal. Nine complete one-chunk snapshots were captured. Before cleanup, the records were idle root, working child, blocked permission child, done parent and error descendant. Returning to the shell prompt produced `transient_drop`: working/blocked disappeared while idle/done/error were retained unchanged. The user then refocused the test terminal and returned to Ghostty; cmux emitted `dismissed`, retaining only the unchanged idle root. Both checks passed; no capture failures or omitted test events occurred. The listener has been stopped.

Evidence: `crates/monk-cmux/tests/fixtures/cmux-0.65.2-lifecycle.jsonl` and its provenance/checksum manifest. Verify with `python3 scripts/verify-cmux-compat.py --scenario lifecycle`. The same lossy allowlist/anonymization rules as the status capture apply. This verifies user-triggered prompt cleanup and focus dismissal, not attached-terminal-process exit or Monk-initiated exact focus. The disposable terminal still holds an idle root record; the agent did not inject a cleanup command or close it.

## Installed source pin and Rune example validation

Installed `CMUXCommit=12023d89f` maps through official tag `v0.65.2.2` and its build-113 appcast to `12023d89feb5425c766ba05e8d8e4cfc176e3991`. See `cmux-0.65.2-source.md`; fixture manifests now record that source pin. Projected all-window topology/capabilities responses are saved as `crates/monk-cmux/tests/fixtures/cmux-0.65.2-topology.json` (sequential queries, not an atomic snapshot).

The pinned Rune background and launcher examples were built in an isolated checkout with Rust 1.100.1, packaged as accessory apps and launched normally. The only tracked source change was the launcher chord from Cmd+Space to Ctrl+Alt+Cmd+K. The user confirmed background tray, note preservation across closing/reopening, no Dock icon and tray Quit; launcher shortcut, focused search, Return, Escape and click-outside dismissal passed. Background ticks/HUD and broader display/accessibility behavior were not explicitly tested. Launcher logged `display link creation failed: -6661` but remained alive and passed the reported interactions. Build commands, bundles, logs and source delta are in `rune-baseline-build.md`.

The installed-build source confirms no reliable observable incarnation contract. Step 0's allowed limitation/gating path is selected: replacement-safe identity and persistent route-keyed acknowledgements are unsupported, not counted as passed. No live respawn was invoked. User-observed default-policy denial before manually enabling Automation is also recorded; it was not independently captured as a denial fixture.

## Password-mode validation and step-0 closure

The user manually selected Password mode, ran `scripts/probe-cmux-password.py` in Ghostty, entered the password locally via secure getpass, and manually switched back to Automation when prompted. The private boolean-only report had **every outcome true**: request/stream peer checks, auth-required before login on both connections, one generated bad-password rejection, independent successful logins, confirmed Password mode, stream ack and heartbeat, rejection of the old request connection, EOF on the old stream after the mode change, and success of a fresh Automation connection. The agent read only the sanitized report; no credential or auth body was received. Evidence is retained in `crates/monk-cmux/tests/fixtures/cmux-0.65.2-password.json`.

**Step 0 is closed for the limited preview baseline**, using the plan's documented unsupported/gating path for respawn identity. Step 1's scaffold exit passes with worker plumbing explicitly deferred. This closure does not certify complete status discovery, replacement-safe identity, production Monk socket orchestration or later delivery acceptance tests.

## Remaining later-delivery gates

- Release/source mapping and the explicit unsupported respawn-identity decision are recorded; any future replacement-safe claim needs an observable contract and verification.
- Default denial is user-observed; Password-mode login/bad-password/heartbeat/mode-change revocation now pass. Password rotation and app-level production transport remain later work; no credentials were obtained or settings changed by the agent.
- Upstream accessory example builds and user-observed shortcut/focus behavior now pass; broader UI/shortcut-conflict cases remain later validation.
- Status/chunk and prompt/focus lifecycle fixtures are captured; attached-terminal-process exit, replay/recovery and respawn remain unverified.
- Verify exact native cmux focus separately; no surfaces were focused, respawned, created or closed by these probes.
- Native UI matrix (multiple displays/Spaces/VoiceOver), later adapter/reducer implementation and substantive integration tests remain outstanding.

These results close step 0 for the explicitly limited compatibility baseline and validate step 1's scaffold exit. They do not imply complete status coverage or completion of later delivery gates.
