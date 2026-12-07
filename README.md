# Monk

A planned macOS 14+ menu-bar live preview of stock cmux terminal status, using
Rust and Rune. See the [design](docs/DESIGN.md),
[delivery plan](docs/PLAN-01-RUST-RUNE-CMUX-SPIKE.md), and
[documentation index](docs/README.md).

## Current state

**Step 0's limited compatibility baseline is closed; step 1's scaffold exit passes.**
The step-5 Rune panel is now wired to the step-4 observer, with headless navigation
and worker tests; its changed native shell still needs macOS validation. Exact-surface
focus execution remains step 6, explicitly unavailable in the panel. See the
[panel implementation and native checklist](docs/rune-panel.md).
The three-crate workspace, pinned Rune/toolchain/patches/lockfile,
macOS packaging, native Rune examples and external cmux access checks have been
exercised. Sanitized live status/chunk, topology and lifecycle evidence is retained;
Password authentication and mode-change revocation pass.

See [compatibility.md](docs/compatibility.md) for the exact tested combination and
scope, and [macOS validation](docs/macos-validation.md) for remaining delivery tests.
Replacement-safe respawn identity is explicitly unsupported/gated, not passed.

## Workspace commands

The workspace separates `monk-core` (headless state), `monk-cmux`
(headless adapter), and `monk-app` (macOS Rune UI). Step 2's core reducer and
step 3's request/authentication/topology client have headless regression tests.
See [core state](docs/core-state.md) and [cmux client](docs/cmux-client.md).
The app uses the observer through bounded ordered updates; see [Rune panel](docs/rune-panel.md)
for configuration, authentication and navigation.

```sh
# From the repository root:
cargo metadata --locked --no-deps --format-version 1
cargo fmt --all -- --check
cargo test --workspace --locked
# Read-only cmux inventory (Automation mode; no credential arguments):
cargo run --locked -p monk-cmux --example inventory -- --socket /absolute/cmux.sock
# On macOS 14+:
cargo build --locked -p monk-app --bin monk-app
./scripts/package-macos.sh
```

Packaging requires native Rust/Cargo, Xcode command-line tools, and Python 3.
The script resolves the repository root itself, obtains the target directory
from Cargo metadata, and builds the native `monk-app` release binary with
`--locked` and deployment target 14.0. It expects existing committed dependency
pins; it does not create them. A custom Cargo target directory is respected.

Each invocation creates a fresh `monk-package.XXXXXX/Monk.app` under the Cargo
target directory and prints its exact path and launch command. No destination
argument is accepted and no existing app is overwritten. Bundle metadata uses
`dev.monk.app`, `LSUIElement`, the package version's numeric major.minor.patch,
and build number 1 (override with `MONK_BUILD_NUMBER=2`). Signing is local
**ad-hoc**, followed by strict signature verification; it is not notarization
or a production distribution pipeline. Locked builds do not promise byte-for-byte
reproducibility across different SDKs or toolchains.

The planned app is a live preview, not complete status coverage: quiet existing
cmux sessions can remain unknown. Event streaming/recovery, app worker channels
and keyboard navigation are implemented; native panel acceptance and exact-surface
focus remain outstanding. The Rust client's native inventory/access and step-4
recovery/Password checks have recorded results; Finder-launched app access and the
changed panel remain unverified. Fake-server tests alone are not a live compatibility claim.
Broader recovery/UI/focus acceptance tests remain outstanding; the baseline does
not imply complete coverage or safe terminal-incarnation detection.
