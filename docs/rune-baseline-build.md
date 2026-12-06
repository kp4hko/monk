# Native Rune baseline build

## Isolation and inputs

- Revision: `a990f2b9ad5f2644a9b69ee7c245f4829a0343c5` (official cached Cargo checkout).
- Run commands from the monk repository root. Local root: `target/step0-rune-examples` (`B` below); detached, independent clone: `$B/source`; Cargo artifacts: `$B/cargo-target`; bundles: `$B/bundles`.
- Rust **1.100.1**, host `aarch64-apple-darwin`; macOS 27.2.1; Command Line Tools SDK 27.2. Deployment target **14.0**.
- No cached source, monk manifests, toolchain files, or Cargo configuration edited. The cache's pre-existing untracked `.cargo-ok` is untouched. Apps were not installed; they were subsequently launched from target for user checks (see runtime note below).
- Read: Rune `AGENTS.md`, root README, example index, both example manifests and full sources, workspace profiles/patches and `.cargo/config.toml`, `crates/rune/README.md` dependency/offline/launch/tooling guidance, `crates/rune-mac/README.md`, `scripts/mac-app` / `mac_app_install.py`, and shortcut documentation/implementation.
- Both examples use Rune defaults plus `keys-overlay` (which enables release `tooling`), including native Metal, embedded fonts and accessibility. Workspace-local vendored patches remain intact; `--locked` preserves the upstream lockfile. Existing Cargo caches supply dependencies; Cargo also refreshed registry/git metadata. No extra system packages installed.

## Exact preparation and source delta

```sh
B="$PWD/target/step0-rune-examples"
mkdir -p "$B"
git clone --no-hardlinks --no-checkout \
  "$HOME/.cargo/git/checkouts/rune-c9b805e9ed8a3730/a990f2b" \
  "$B/source" > "$B/clone.log" 2>&1
git -C "$B/source" checkout --detach \
  a990f2b9ad5f2644a9b69ee7c245f4829a0343c5 >> "$B/clone.log" 2>&1
```

Only tracked source change, in `examples/launcher/src/main.rs`:

```diff
-            .global_shortcut("cmd+space", |s, _| {
+            .global_shortcut("ctrl+alt+cmd+k", |s, _| {
```

This avoids the default Spotlight chord without changing system settings. The original source comments, displayed “⌘Space to search” hint and recording script intentionally remain upstream; the **native binding is ⌃⌥⌘K**. Exact applicable patch: `$B/launcher-shortcut.patch` (apply with `git -C "$B/source" apply "$B/launcher-shortcut.patch"` on a fresh clone only).

## Build and packaging commands

Local reproducible drivers: `$B/build.sh` and `$B/package.py`. The build driver runs:

```sh
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="$B/cargo-target"
cd "$B/source"
rustc +1.100.1 -Vv
cargo +1.100.1 build --locked --release -p background -p launcher \
  --config 'profile.release.build-override.strip="none"' \
  --config 'profile.dev.build-override.strip="none"'
python3 "$B/package.py"
```

The `build-override.strip="none"` overrides are CLI-only; no manifest workaround. Initial asynchronous invocation, from monk root:

```sh
nohup /bin/bash target/step0-rune-examples/build.sh \
  > target/step0-rune-examples/nohup.log 2>&1 &
echo $! > target/step0-rune-examples/build.pid
```

Initial driver PID: **34457** (now completed). All build/verification logs are local under `$B`: `clone.log`, `build.log`, `nohup.log`, `verification.log`; `build.exit` records the final exit code. Re-run the driver with `bash "$B/build.sh"` (overwrites build/verification logs).

Packaging does **not** use upstream `mac-app`: that installer targets `~/Applications` and normally launches the result. Instead `package.py` copies each release executable to `Contents/MacOS`, writes the plist and `PkgInfo`, includes license/notices in `Contents/Resources`, then runs:

```sh
# For each bundle APP:
plutil -lint "$APP/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
codesign -d --verbose=4 "$APP"
file "$APP/Contents/MacOS/$EXE"
otool -L "$APP/Contents/MacOS/$EXE"
vtool -show-build "$APP/Contents/MacOS/$EXE"
```

Metadata: executable/name/display name, unique IDs `dev.rune.step0.background` / `dev.rune.step0.launcher`, `APPL`, plist format 6.0, version `0.0.1` / build `1`, English development region, `MacOSX`, minimum macOS `14.0`, `LSUIElement=true`, high-resolution support, `NSPrincipalClass=NSApplication`, source revision and native shortcut annotation. No nonexistent icon reference, microphone permission, sandbox entitlements or distribution signing claims. Winit preserves bundle `LSUIElement` when no activation policy is explicitly selected; background additionally supports explicit `.accessory()` through its flag.

## Results

**Complete:** Cargo release build finished in **1m 39s**; build + packaging driver exited **0** (`$B/build.exit`). Both bundles exist and passed plist lint and strict/deep signature verification:

- `$B/bundles/Rune Background.app`
- `$B/bundles/Rune Launcher.app`

Both executables are arm64, ad-hoc signed with the expected bundle identifiers; `LC_BUILD_VERSION` reports macOS minimum **14.0**, SDK **27.2**. `otool -L` lists only Apple system libraries/frameworks (no Homebrew/custom dylibs to bundle). SHA-256 hashes and full evidence are in `$B/verification.log`. Upstream unused-dependency/import/dead-code warnings were nonfatal. No executable was run; GUI/runtime checks below remain outstanding.

## User-observed native checks

The user confirmed: background ring-and-dot tray, text entry, close/reopen with text preserved, no Dock icon, and Quit through tray all worked. For launcher, Ctrl+Alt+Cmd+K, focused search, Return, Escape and click-outside dismissal all worked. These are user-observed passes, not desktop automation. Background tick progression and the optional HUD were not explicitly confirmed. The startup display-link warning did not prevent the tested launcher interactions.

## Availability review and additional checks

- Source review: background logs tray creation failure; its HUD tracks `Availability` and failure reason via `on_availability`. Capsule exposes availability through stdin commands. This does not prove availability on this desktop.
- Launcher uses deferred `.global_shortcut`; Rune prints registration errors once and stores them for `AppHandle::take_shortcut_errors`. Carbon uses exclusive registration and maps `eventHotKeyExistsErr` (`-9878`) to `ShortcutError::Conflict`; owner lookup can identify enabled macOS symbolic hotkeys. The example itself does **not** drain errors, show a conflict UI, retry, or select a fallback chord. No claim that ⌃⌥⌘K is free until native registration runs.
- Initial builds did not exercise the GUI. Both bundles were subsequently launched through `open`; the user interaction results are recorded above. Launcher stderr reports `display link creation failed: -6661`, but the process remains alive; whether rendering/focus works requires user observation. No shortcut-registration failure was identified in the startup log. Runtime logs are under `$B/runtime/`. Ad-hoc signing is local only, not notarization; Gatekeeper distribution acceptance is not promised.
- **Later, only with user approval**, from monk root:

  ```sh
  open "target/step0-rune-examples/bundles/Rune Background.app" --args --accessory --tray
  open "target/step0-rune-examples/bundles/Rune Launcher.app"
  ```

- Check background has a menu-bar item and no Dock icon, Open Window works, closing preserves ticks/note state, HUD toggles and Quit works. LaunchServices does not provide an interactive stdin channel; use tray controls for this launch.
- Check launcher Notes window, ⌃⌥⌘K panel from another app, search/Return/Escape, focus-loss dismissal, no Dock icon, quit, and that Spotlight ⌘Space remains unaffected. Inspect native stderr/Console for shortcut errors if the chord does not work. The displayed upstream shortcut hint is stale by design. Icon monogram fallbacks on macOS and demo-only represented paths under `/tmp/rune-notes` are expected.
