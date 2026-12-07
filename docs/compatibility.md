# Compatibility baseline — steps 0 and 1

## Current verdict

**Step 0 is complete for the explicitly limited preview baseline below; step 1's scaffold exit is validated.**

Step 0 uses the plan's documented limitation/gating path for terminal respawn identity;
replacement-safe identity is unsupported, not an acceptance-test pass. This does not
complete the later delivery steps or certify full cmux support.

Native builds, packaging and user-observed empty-shell behavior pass. Automation-mode
request/stream access, heartbeat, topology, synthetic status/chunks and user-triggered
prompt/focus lifecycle checks pass on the combination below. Password enforcement,
independent login, bad-password rejection and mode-change revocation also pass. This is a limited live
preview baseline, **not complete status discovery or replacement-safe identity**.
No webview or NSPopover is substituted.

| Component | Pin / environment | Evidence |
| --- | --- | --- |
| Rust | 1.100.1, edition 2024; workspace minimum 1.98 | Native workspace tests, Clippy, release build pass |
| Rune | `a990f2b9ad5f2644a9b69ee7c245f4829a0343c5` | Monk shell and isolated accessory examples build/package; user confirmed background lifetime and launcher shortcut/search/focus/dismissal |
| Cargo patches | All nine upstream workspace patches, same Rune URL/revision | Root manifest and Cargo.lock |
| Rune features in Monk | accessibility, embedded-fonts, metal-backend; defaults disabled | Native compilation and user-reported shell smoke |
| cmux | 0.65.2 build 113, tag `v0.65.2.2`, commit `12023d89feb5425c766ba05e8d8e4cfc176e3991` | Installed CMUXCommit and official release/tag/appcast mapping; see source note |
| macOS | 27.2.1 (26B131), arm64, Command Line Tools SDK 27.2 | Native tests/package; deployment target 14.0 |

Deployment target 14.0 does not establish that the app has been run on macOS 14.
Release metadata mapping is not a binary reproducibility attestation. x86_64,
other OS versions, display setups and other cmux releases remain untested.

## Evidence

- [Native test report](macos-test-results-2026-12-06.md): exact commands, environment,
  scope, user-observed shell behavior and fixture checks.
- [Installed cmux source mapping](cmux-0.65.2-source.md): build 113 is the recut
  `v0.65.2.2`, not original `v0.65.2` (build 111).
- [Pinned Password contract](cmux-password-contract.md): `auth.login`, independent
  connection authentication, denial/error semantics and revocation.
- [Rune examples build](rune-baseline-build.md): isolated pinned checkout,
  background and launcher accessory bundles, Ctrl+Alt+Cmd+K source delta and logs.
- [Validation matrix](macos-validation.md): later delivery cases remain separate
  from step 0's compatibility checks.
- `crates/monk-cmux/tests/fixtures/`: live projected capabilities/topology,
  status/chunk and prompt/focus lifecycle fixtures with sanitization/provenance.

Default-policy denial followed by successful Automation access was also reported
by the user: the external Python probe failed until they manually changed the
setting. This is a user-observed result, not a separately captured denial fixture.
Automation tests used a user-supplied explicit socket path from Ghostty. They do
not yet demonstrate socket access from a packaged Monk app or implicit discovery.

## Respawn decision — explicit compatibility gate

**Replacement-safe terminal identity is unsupported for the inspected cmux build.**
Step 0's allowed limitation/gating path is selected; do not claim the identity
acceptance test passes. The installed-build source preserves the surface UUID on
respawn, suppresses unconditional surface-close publication, and only emits status
removal for a nonempty store. Public inventory/status schemas expose no terminal
incarnation token. `removed` also occurs for moves. See the pinned source note.

Consequences for the preview:

- Do not advertise terminal-incarnation safety or persist acknowledgements keyed
  only by `(boot_id, surface UUID, record ID)`.
- Future adapter/core work must keep this limitation visible and gate any feature
  that requires distinguishing a silent same-UUID replacement. Requerying topology
  or assigning an invented generation does not repair it.
- Full replacement-safe support requires an observable upstream generation or
  unconditional replacement contract and verification. Source review here does
  not prove which incidental events might occur during every replacement path.
- No live respawn has been invoked. A destructive disposable-terminal test is not
  needed to *waive* this guarantee; it may be added with explicit consent as further
  evidence, but cannot turn an incidental event into a reliable public contract.

Stock cmux also has no complete status query. Quiet pre-existing surfaces remain
unknown, even with a healthy stream or complete topology. No status timeout,
transcript scraping or reconstruction from sidebar text is permitted.

## Toolchain and packaging corrections

The initial Linux-only 1.95.0 pin did not compile Rune's macOS-gated code. The
pinned source uses `Option::map_or_default`, stabilized in Rust 1.98. The workspace
therefore requires 1.98 and pins the tested development compiler to 1.100.1.

Native diagnostics also matched the proc-macro Mach-O stripping issue
[rust-lang/rust#157750](https://github.com/rust-lang/rust/issues/157750). The root
manifest sets `[profile.release.build-override] strip = "none"`; this applies to
build-time artifacts, not a claim about stripping the shipped executable. Native
release packaging now passes with that configuration.

Cargo does not inherit dependency workspace patches. On a Rune bump, compare the
entire upstream patch table, update all revisions together, regenerate Cargo.lock,
and repeat native checks. Packaging uses locked builds and explicit deployment
target 14.0. Signing is ad-hoc only; no notarization/distribution claim is made.

## Step-0 closure

- Rune accessory example interactions passed with user confirmation; optional
  HUD/tick and broader display/accessibility checks are not claimed.
- The user ran the secure Password probe locally. Both connections enforced login,
  both independently authenticated, one generated bad password was rejected, and
  the stream acknowledged/delivered a heartbeat. After the user's manual switch to
  Automation, the old request connection was rejected and the old stream reached
  EOF; a fresh Automation connection succeeded. Every probe outcome passed.
- Sanitized evidence is retained in
  `crates/monk-cmux/tests/fixtures/cmux-0.65.2-password.json`. The agent did not
  obtain the password or change settings. No credentials were persisted by the probe.
- Default denial is user-observed, not an independently captured fixture. Native
  app/socket orchestration, implicit discovery, password rotation, replay/recovery,
  full desktop focus and broader UI tests remain later implementation/validation
  work. The currently tested access mode at probe completion is Automation.

No remaining step-0 blocker is known for this limited baseline. Retain all gates
above; do not extend these results to other builds or claim complete discovery.

Step 2's desktop-independent core reducer, normalized adapter boundary, coverage,
attention, and view projection are implemented; see [core state](core-state.md) for
the contract and headless tests. Verified-incarnation tests do not certify stock
cmux respawn: unverified incarnations cannot be acknowledged and explicitly lack
replacement-safe focus. The preview can still resolve exact surface UUID routes.

Step 3's headless request transport, per-connection authentication, source-derived
socket discovery and all-window topology are implemented; see [cmux client](cmux-client.md).
Typed wire decoding and fake Unix-server regression tests use the pinned contract
and sanitized live inventory fixture. The user subsequently confirmed the native
Rust-client checklist passed: workspace checks, multi-window/workspace inventory,
implicit discovery from an external terminal, exclusive missing-path handling,
denial and Password-required reporting. See the client note for evidence limits.
Finder-launched packaged-app discovery remains pending. Live Rust Password login,
independent stream authentication, observer reconciliation and revocation now pass.
Step 4's stream subscription/reconciliation and bounded worker channels are now
implemented. Native chunk/lifecycle, same-boot replay, retention gap, workspace and
cross-window moves, closure, restart, Password-mode observation/revocation and default-bound
overflow/stress checks are recorded in
[step-4 results](macos-step4-results-2026-12-06.md). The step-5 app is now wired to the adapter; see [Rune panel](rune-panel.md).
Its changed native UI, Finder-launched access and secure password entry have not
yet been validated on macOS; earlier empty-shell passes do not certify them.
A newly investigated pinned-server backpressure limitation can interrupt bulk replay;
Monk conservatively invalidates coverage after three incomplete replay disconnects with
no committed-prefix progress rather than looping forever or claiming continuity. See
[stream backpressure](cmux-stream-backpressure.md). Step 6 exact logical surface-UUID focus is now implemented through the observer's
current registry and authenticated request connection, with fresh all-window routes,
one bounded same-surface retry, closure cancellation and no acknowledgement.
See [focus contract](cmux-focus.md) and [native checklist](macos-validation.md).
Step 6 is complete for the user-tested limited preview: the cooperative native
handoff passes the user's packaged-app workspace/window activation and input
checklist, ordinary moves/closures, status dismissal and session/process
non-interference checks. This is user-observed behavior, not inferred from RPC
acceptance or headless tests. Current environment/revision logs remain unattached;
narrow in-flight races are automated-only. Silent same-UUID respawn remains
unsupported under the existing explicit limitation gate.
Delivery-wide native acceptance is
not complete: an executed native overload probe returned EOF rather than explicit server
slow-consumer signaling. That signaling gate remains unverified, not silently counted as a
pass; deterministic end-to-end handling passes. The fixture tools remain compatibility
tooling, not a second OSC parser.
