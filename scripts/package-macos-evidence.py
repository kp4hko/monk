#!/usr/bin/env python3
"""Write allowlisted local build evidence; never embed it in the signed bundle."""

import argparse
import hashlib
import json
from pathlib import Path
import plistlib
import re
import subprocess


def command(root, *args):
    return subprocess.check_output(args, cwd=root).decode("utf-8").strip()


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def rune_pin(lock):
    # Cargo-generated lockfiles use single-line basic strings for these fields.
    # Read only package identity fields, without requiring Python 3.11/tomllib.
    matches = []
    for block in re.split(r"(?m)^\[\[package\]\]\s*$", lock)[1:]:
        fields = {}
        for key in ("name", "version", "source"):
            match = re.search(r'^' + key + r' = ("[^\n]*")\s*$', block, re.M)
            if match:
                fields[key] = json.loads(match[1])
        if fields.get("name") == "rune":
            matches.append(fields)
    if len(matches) != 1:
        raise ValueError("Expected exactly one Rune package in Cargo.lock")
    fields = matches[0]
    source = fields.get("source", "")
    revision = source.rsplit("#", 1)[-1]
    if not source.startswith("git+") or not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise ValueError("Expected a resolved Rune git pin in Cargo.lock")
    return {"version": fields["version"], "revision": revision}


def write_evidence(root, app, host):
    with (app / "Contents/Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    lockfile = root / "Cargo.lock"
    evidence = {
        "schema_version": 1,
        "version": info["CFBundleShortVersionString"],
        "build": info["CFBundleVersion"],
        "bundle_id": info["CFBundleIdentifier"],
        "deployment_target": info["LSMinimumSystemVersion"],
        "host": host,
        "macos": {
            "version": command(root, "sw_vers", "-productVersion"),
            "build": command(root, "sw_vers", "-buildVersion"),
        },
        "sdk_version": command(root, "xcrun", "--sdk", "macosx", "--show-sdk-version"),
        "rustc_version": command(root, "rustc", "--version"),
        "cargo_version": command(root, "cargo", "--version"),
        "git": {
            "revision": command(root, "git", "rev-parse", "HEAD"),
            # Include tracked and untracked changes, but never serialize paths or diffs.
            "dirty": bool(command(root, "git", "status", "--porcelain", "--untracked-files=normal")),
        },
        "lockfile_sha256": sha256(lockfile),
        "packaged_executable_sha256": sha256(app / "Contents/MacOS/Monk"),
        "rune": rune_pin(lockfile.read_text(encoding="utf-8")),
        "signing": {"kind": "ad-hoc", "notarized": False},
    }
    # Exclusive creation preserves the packaging script's no-overwrite contract.
    with (app.parent / "build-evidence.json").open("x", encoding="utf-8") as stream:
        json.dump(evidence, stream, indent=2, sort_keys=True)
        stream.write("\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("app", type=Path)
    parser.add_argument("host")
    args = parser.parse_args()
    write_evidence(args.root, args.app, args.host)
