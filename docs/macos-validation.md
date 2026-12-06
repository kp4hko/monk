# macOS validation — steps 0/1 scaffold

**Step 0 is closed for the limited preview baseline; step 1's scaffold exit passes.**
Replacement-safe identity remains explicitly unsupported under the plan's gating
option. Full delivery compatibility and the later matrix are not complete.
See [2026-12-06 results](macos-test-results-2026-12-06.md) for native builds/tests,
packaging, read-only cmux probes, and user-reported shell smoke tests. Unlisted
cases below remain unrun; successful compilation is not a desktop-behavior test.

Source: [delivery plan](PLAN-01-RUST-RUNE-CMUX-SPIKE.md), especially steps 0, 1,
5–7. Record failures and blockers alongside passes; never infer a native pass
from mocked tests, successful compilation, or an RPC success.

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
can pass. These later delivery gates are included for visibility, not claimed as
implemented by the step 0/1 scaffold.

| Area | Required cases and acceptance | Status |
| --- | --- | --- |
| Access | Missing cmux; default denial; Automation; Password; bad password; revoked access; normal independent app launch, including Finder. Distinct actionable states; secrets redacted | UNRUN |
| Inventory | Multiple windows/workspaces; identical labels; multiple surfaces in one pane; moves; closes; respawn. UUID routing; replacement cannot inherit state/acknowledgements | UNRUN |
| Status | Root/child; blocked child + idle root; 0/1/32/33/256 records (verify actual chunk boundaries); replacement; clear subtree/root; real prompt/process exit; focus dismissal; absent progress. Atomic complete sets, no invented text or timeout | UNRUN |
| Recovery | Disconnect; same-boot resume; retention gap; restart/boot change; incomplete chunks at every interruption boundary; local queue overflow; quiet unknown surface. Stale/unknown coverage remains explicit; health is not coverage | UNRUN |
| UI | Closed-panel lifetime; tray click and configurable shortcut/conflict; search; fixed numbering 1–9 and arrow/Return navigation; Escape/focus loss; Retina/mixed scales; Spaces; VoiceOver. Verify tray anchoring/clamping, search focus and active-display fallback | UNRUN |
| Focus | Exact surface (including shared pane); moved target; closed/replaced target; correct native window; inactive workspace/other window; minimized/fullscreen; Spaces. Observe actual foreground/input destination, not just RPC success; no fallback to another session | UNRUN |
| Non-interference | No agent configuration or transcript access; no hooks/wrappers or injected shell commands; no session changes on Monk quit | UNRUN |

Synthetic reports must be run explicitly by the tester inside the chosen cmux
terminal. Generator and capture/verification scripts now live under scripts/. Real lifecycle tests cannot
be replaced by synthetic status events. Keep passwords and full raw responses out
of committed logs. Opening/focusing the panel must not acknowledge blocked records.

## Target-agent emission investigation

Not investigated. For each target program, record exact name/version, whether it
emits OSC 7501 without hooks/config edits/wrappers, verification method, and
limitations. Classify as **verified native**, **documented but untested**, or
**no evidence**. Do not equate lack of investigation with lack of native support,
or use missing native emission as permission to add an integration layer.

## Completion rule

Step 0 is closed for the documented native baseline, with the explicit unsupported
respawn-incarnation gate; step 1's scaffold exit passes (worker plumbing is deferred
explicitly). See compatibility.md for scope and the native test report for evidence.
The full delivery still requires the remaining plan gates. Any failed, unsupported, or unrun case
remains explicit; stock cmux quiet pre-existing statuses may remain unknown.
