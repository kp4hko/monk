"""Headless packaging contract tests: no macOS, Rust build, or signing required."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPTS = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("evidence", SCRIPTS / "package-macos-evidence.py")
EVIDENCE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(EVIDENCE)
PIN = "a" * 40
LOCK = f'''version = 3

[[package]]
name = "unrelated"
version = "1.0.0"

[[package]]
name = "rune"
version = "0.0.1"
source = "git+https://example.invalid/rune?rev={PIN}#{PIN}"
'''

STUB = r'''import json, os, pathlib, sys
name = pathlib.Path(sys.argv[0]).name
args = sys.argv[1:]
root = pathlib.Path(os.environ["FIXTURE_ROOT"])
if name == "uname":
    print("Darwin")
elif name == "sw_vers":
    print("14.5" if args == ["-productVersion"] else "23F79")
elif name == "xcrun":
    print("/private/secret-sdk-path" if args[-1] == "--show-sdk-path" else "14.5")
elif name == "rustc":
    print("rustc 1.85.0 (test)" if args == ["--version"] else "host: aarch64-apple-darwin")
elif name == "cargo":
    if args[0] == "metadata":
        print(json.dumps({"target_directory": str(root / "target with spaces"),
              "workspace_members": ["app"], "packages": [{"id": "app", "name": "monk-app",
              "version": "0.2.3-beta+test", "targets": [{"name": "monk-app", "kind": ["bin"]}]}]}))
    elif args[0] == "build":
        binary = root / "target with spaces/aarch64-apple-darwin/release/monk-app"
        binary.parent.mkdir(parents=True, exist_ok=True)
        binary.write_bytes(b"executable before signing")
        binary.chmod(0o755)
    else:
        print("cargo 1.85.0 (test)")
elif name == "codesign":
    app = pathlib.Path(args[-1])
    assert not (app / "build-evidence.json").exists()
    if args[0] == "--sign":
        with (app / "Contents/MacOS/Monk").open("ab") as stream:
            stream.write(b" signed")
    else:
        assert args == ["--verify", "--strict", "--verbose=2", str(app)]
        if os.environ.get("FAIL_VERIFY"):
            sys.exit(1)
elif name == "git":
    if args == ["rev-parse", "HEAD"]:
        print("b" * 40)
    else:
        assert args == ["status", "--porcelain", "--untracked-files=normal"]
        if os.environ.get("DIRTY"):
            print("?? secret-path-DO-NOT-COLLECT")
elif name != "plutil":
    raise AssertionError(name)
'''


class PackagingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "scripts").mkdir()
        for name in ("package-macos.sh", "package-macos-evidence.py"):
            shutil.copyfile(SCRIPTS / name, self.root / "scripts" / name)
        (self.root / "Cargo.toml").write_text("[workspace]\n")
        (self.root / "Cargo.lock").write_text(LOCK)
        tools = self.root / "tools"
        tools.mkdir()
        for name in ("uname", "cargo", "rustc", "codesign", "plutil", "sw_vers", "xcrun", "git"):
            path = tools / name
            path.write_text(f"#!{sys.executable}\n" + STUB)
            path.chmod(0o755)
        (tools / "python3").symlink_to(sys.executable)
        self.env = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ["PATH"],
                        FIXTURE_ROOT=str(self.root), MONK_BUILD_NUMBER="42",
                        TOP_SECRET="secret-value-DO-NOT-COLLECT")
        self.env.pop("DIRTY", None)
        self.env.pop("FAIL_VERIFY", None)

    def package(self, success=True):
        result = subprocess.run(["/bin/bash", str(self.root / "scripts/package-macos.sh")],
                                env=self.env, capture_output=True, text=True)
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result

    def outputs(self):
        return sorted((self.root / "target with spaces").glob("monk-package.*"))

    def test_evidence_and_fresh_signed_bundle(self):
        self.package()
        first = self.outputs()[0]
        raw = (first / "build-evidence.json").read_text()
        evidence = json.loads(raw)
        self.assertEqual(set(evidence), {
            "schema_version", "version", "build", "bundle_id", "deployment_target", "host",
            "macos", "sdk_version", "rustc_version", "cargo_version", "git",
            "lockfile_sha256", "packaged_executable_sha256", "rune", "signing",
        })
        self.assertEqual(evidence["version"], "0.2.3")
        self.assertEqual(evidence["build"], "42")
        self.assertEqual(evidence["bundle_id"], "dev.monk.app")
        self.assertEqual(evidence["deployment_target"], "14.0")
        self.assertEqual(evidence["host"], "aarch64-apple-darwin")
        self.assertEqual(evidence["macos"], {"version": "14.5", "build": "23F79"})
        self.assertEqual(evidence["sdk_version"], "14.5")
        self.assertEqual(evidence["rustc_version"], "rustc 1.85.0 (test)")
        self.assertEqual(evidence["cargo_version"], "cargo 1.85.0 (test)")
        self.assertEqual(evidence["git"], {"revision": "b" * 40, "dirty": False})
        self.assertEqual(evidence["rune"], {"version": "0.0.1", "revision": PIN})
        self.assertEqual(evidence["signing"], {"kind": "ad-hoc", "notarized": False})
        self.assertEqual(evidence["lockfile_sha256"], hashlib.sha256(LOCK.encode()).hexdigest())
        binary = first / "Monk.app/Contents/MacOS/Monk"
        self.assertEqual(binary.read_bytes(), b"executable before signing signed")
        self.assertEqual(evidence["packaged_executable_sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
        self.assertEqual({str(p.relative_to(first / "Monk.app")) for p in (first / "Monk.app").rglob("*") if p.is_file()},
                         {"Contents/Info.plist", "Contents/MacOS/Monk"})
        with (first / "Monk.app/Contents/Info.plist").open("rb") as stream:
            info = plistlib.load(stream)
        self.assertTrue(info["LSUIElement"])
        self.assertTrue(info["NSHighResolutionCapable"])
        for forbidden in (str(self.root), "secret", "SDKROOT", "TOP_SECRET", "diff"):
            self.assertNotIn(forbidden, raw)
        self.env["DIRTY"] = "1"
        self.package()
        self.assertEqual(len(self.outputs()), 2)
        self.assertEqual((first / "build-evidence.json").read_text(), raw)
        second = next(p for p in self.outputs() if p != first)
        dirty_raw = (second / "build-evidence.json").read_text()
        self.assertIs(json.loads(dirty_raw)["git"]["dirty"], True)
        self.assertNotIn("secret-path", dirty_raw)
        with patch.dict(os.environ, self.env), self.assertRaises(FileExistsError):
            EVIDENCE.write_evidence(self.root, first / "Monk.app", "aarch64-apple-darwin")
        self.assertEqual((first / "build-evidence.json").read_text(), raw)

    def test_failed_verification_does_not_emit_evidence(self):
        self.env["FAIL_VERIFY"] = "1"
        self.package(success=False)
        self.assertFalse((self.outputs()[0] / "build-evidence.json").exists())

    def test_invalid_build_number_rejected_before_output(self):
        self.env["MONK_BUILD_NUMBER"] = "0"
        self.package(success=False)
        self.assertEqual(self.outputs(), [])

    def test_rune_pin_requires_one_resolved_git_package(self):
        self.assertEqual(EVIDENCE.rune_pin(LOCK)["revision"], PIN)
        for lock in ("", LOCK + LOCK, LOCK.replace("git+", "registry+"), LOCK.replace("#" + PIN, "#short")):
            with self.subTest(lock=lock), self.assertRaises(ValueError):
                EVIDENCE.rune_pin(lock)


if __name__ == "__main__":
    unittest.main()
