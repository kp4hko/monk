#!/bin/bash
# Local, ad-hoc-signed development bundle; not a distribution/notarization pipeline.
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
fail() { printf 'package-macos: %s\n' "$*" >&2; exit 1; }

[[ "$(uname -s)" == Darwin ]] || fail 'macOS 14+ is required.'
for tool in cargo rustc python3 codesign plutil sw_vers xcrun git; do
    command -v "$tool" >/dev/null || fail "Required tool not found: $tool"
done
OS_VERSION="$(sw_vers -productVersion)"
[[ "${OS_VERSION%%.*}" -ge 14 ]] || fail 'macOS 14+ is required.'
[[ -f "$ROOT/Cargo.toml" && -f "$ROOT/Cargo.lock" ]] || fail 'Workspace Cargo.toml and committed Cargo.lock are required; this scaffold does not create them.'

cd "$ROOT"
export MACOSX_DEPLOYMENT_TARGET=14.0
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
HOST="$(rustc -vV | python3 -c 'import sys; print(next(line.split(": ", 1)[1].strip() for line in sys.stdin if line.startswith("host: ")))')"
case "$HOST" in
    aarch64-apple-darwin|x86_64-apple-darwin) ;;
    *) fail "Expected a native macOS Rust toolchain, got $HOST" ;;
esac
BUILD_NUMBER="${MONK_BUILD_NUMBER:-1}"
[[ "$BUILD_NUMBER" =~ ^[1-9][0-9]*$ ]] || fail 'MONK_BUILD_NUMBER must be a positive integer.'

METADATA="$(cargo metadata --locked --no-deps --format-version 1 --manifest-path "$ROOT/Cargo.toml")"
INFO="$(printf '%s' "$METADATA" | python3 -c '
import json, re, sys
m = json.load(sys.stdin)
p = next((p for p in m["packages"] if p["name"] == "monk-app" and p["id"] in m["workspace_members"]), None)
if p is None or not any(t["name"] == "monk-app" and "bin" in t["kind"] for t in p["targets"]):
    sys.exit("Workspace must contain package monk-app with binary monk-app")
v = p["version"].split("-", 1)[0].split("+", 1)[0]
if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", v):
    sys.exit("Expected a three-component package version")
print(m["target_directory"])
print(v)
')"
TARGET_DIR="${INFO%$'\n'*}"
VERSION="${INFO##*$'\n'}"

# Explicit host target also makes the artifact path independent of build.target config.
cargo build --locked --release --manifest-path "$ROOT/Cargo.toml" \
    --package monk-app --bin monk-app --target "$HOST"
BINARY="$TARGET_DIR/$HOST/release/monk-app"
[[ -f "$BINARY" && -x "$BINARY" ]] || fail "Missing executable: $BINARY"

# Never accept a destination or remove/replace an existing bundle. mktemp atomically
# reserves a fresh directory, even with a custom Cargo target_directory.
OUT="$(mktemp -d "$TARGET_DIR/monk-package.XXXXXX")"
APP="$OUT/Monk.app"
mkdir -p "$APP/Contents/MacOS"
cp "$BINARY" "$APP/Contents/MacOS/Monk"
chmod 755 "$APP/Contents/MacOS/Monk"
python3 - "$APP/Contents/Info.plist" "$VERSION" "$BUILD_NUMBER" <<'PY'
import plistlib, sys
with open(sys.argv[1], "xb") as f:
    plistlib.dump({
        "CFBundleIdentifier": "dev.monk.app",
        "CFBundleName": "Monk",
        "CFBundleDisplayName": "Monk",
        "CFBundleExecutable": "Monk",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": sys.argv[2],
        "CFBundleVersion": sys.argv[3],
        "LSMinimumSystemVersion": "14.0",
        "LSUIElement": True,
        "NSHighResolutionCapable": True,
    }, f)
PY
plutil -lint "$APP/Contents/Info.plist"
codesign --sign - "$APP"
codesign --verify --strict --verbose=2 "$APP"
# Hash the final signed executable, and keep evidence outside the sealed bundle.
python3 "$ROOT/scripts/package-macos-evidence.py" "$ROOT" "$APP" "$HOST"
printf '\nAd-hoc development bundle (not notarized): %s\n' "$APP"
printf 'Build evidence (outside signed bundle): %s\n' "$OUT/build-evidence.json"
printf 'Launch independently of cmux with: open "%s"\n' "$APP"
