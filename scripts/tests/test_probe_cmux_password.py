"""Headless only: no installed cmux, terminal, settings or credentials accessed."""
import argparse
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import socket
import stat
import struct
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

SPEC = importlib.util.spec_from_file_location(
    "probe", Path(__file__).resolve().parents[1] / "probe-cmux-password.py")
p = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(p)
SECRET = "unit-test-only-secret"


def ok(result):
    return {"id": "probe", "ok": True, "result": result}


def error(code):
    return {"id": "probe", "ok": False,
            "error": {"code": code, "message": SECRET}}


class FakeConnection:
    instances = []
    reject_old = True

    def __init__(self, path):
        self.index = len(self.instances)
        self.instances.append(self)
        self.calls = []
        self.closed = False
        self.logged_in = False
        self.streaming = False

    def close(self):
        self.closed = True

    def request(self, method, params=None):
        if self.streaming:
            raise AssertionError("request on taken-over stream")
        self.calls.append((method, params))
        if method == "auth.login":
            if params["password"] != SECRET:
                return error("auth_failed")
            self.logged_in = True
            return ok({"authenticated": True})
        if self.index == 2:
            return ok({"access_mode": "automation"})
        if not self.logged_in:
            return error("auth_required")
        if len([c for c in self.calls if c[0] == "system.capabilities"]) > 2:
            if self.reject_old:
                return error("revoked")
            return ok({"access_mode": "automation"})
        return ok({"access_mode": "password"})

    def stream(self):
        self.streaming = True
        return {"type": "ack", "protocol": "cmux-events", "version": 1}

    def frame(self, deadline):
        return {"type": "heartbeat"}

    def await_eof(self, deadline):
        assert self.streaming


class ProbeTests(unittest.TestCase):
    def setUp(self):
        FakeConnection.instances = []
        FakeConnection.reject_old = True

    def test_full_flow_and_private_report(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "report.json")
            out = io.StringIO()
            with patch.object(p, "Connection", FakeConnection), \
                    patch.object(p, "secure_password", return_value=SECRET), \
                    patch("builtins.input", return_value=""), \
                    contextlib.redirect_stdout(out):
                result = p.main(["--socket", "fake", "--output", path,
                                 "--test-bad-password", "--wait-heartbeat", "--revocation"])
            self.assertEqual(result, 0)
            report_text = Path(path).read_text()
            self.assertEqual(out.getvalue(), report_text)
            self.assertNotIn(SECRET, report_text)
            report = json.loads(report_text)
            self.assertEqual(set(report), set(p.OUTCOMES))
            self.assertTrue(all(v is True for v in report.values()))
            self.assertEqual(stat.S_IMODE(os.stat(path).st_mode), 0o600)
        first, stream, fresh = FakeConnection.instances
        passwords = [params["password"] for method, params in first.calls if method == "auth.login"]
        self.assertEqual(len(passwords), 2)
        self.assertNotEqual(passwords[0], SECRET)
        self.assertEqual(passwords[1], SECRET)
        self.assertEqual(stream.calls[1], ("auth.login", {"password": SECRET}))
        self.assertFalse(any(m == "auth.login" for m, _ in fresh.calls))
        self.assertTrue(all(c.closed for c in FakeConnection.instances))

    def test_revocation_must_not_accept_old_success(self):
        FakeConnection.reject_old = False
        report = dict.fromkeys(p.OUTCOMES, False)
        args = argparse.Namespace(socket="fake", test_bad_password=False,
                                  wait_heartbeat=False, revocation=True)
        with patch.object(p, "Connection", FakeConnection), \
                patch.object(p, "secure_password", return_value=SECRET), \
                patch("builtins.input", return_value=""):
            with self.assertRaises(p.ProbeError):
                p.probe(args, report)
        self.assertFalse(report["passed"])
        self.assertTrue(all(c.closed for c in FakeConnection.instances))

    def test_output_exclusive_and_errors_sanitized(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "exists"
            path.write_text("untouched")
            with patch.object(p, "probe") as run, contextlib.redirect_stdout(io.StringIO()) as out:
                self.assertEqual(p.main(["--socket", "fake", "--output", str(path)]), 1)
                run.assert_not_called()
            self.assertEqual(path.read_text(), "untouched")
            self.assertNotIn(str(path), out.getvalue())
        with patch.object(p, "probe", side_effect=ValueError(SECRET)), \
                contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(p.main(["--socket", "fake"]), 1)
        self.assertNotIn(SECRET, out.getvalue())

    def test_initial_denial_required_before_password_prompt(self):
        args = argparse.Namespace(socket="fake", test_bad_password=False,
                                  wait_heartbeat=False, revocation=False)
        report = dict.fromkeys(p.OUTCOMES, False)
        with patch.object(p, "Connection", FakeConnection), \
                patch.object(FakeConnection, "request", return_value=ok({"access_mode": "automation"})), \
                patch.object(p, "secure_password") as prompt:
            with self.assertRaises(p.ProbeError):
                p.probe(args, report)
            prompt.assert_not_called()
        self.assertTrue(all(c.closed for c in FakeConnection.instances))

    def test_peer_failure_closes_before_any_send(self):
        sock = Mock()
        info = argparse.Namespace(st_mode=stat.S_IFSOCK, st_uid=os.getuid())
        with patch.object(p.socket, "socket", return_value=sock), \
                patch.object(p.os, "lstat", return_value=info), \
                patch.object(p, "verify_peer", side_effect=p.ProbeError):
            with self.assertRaises(p.ProbeError):
                p.Connection("fake")
        sock.close.assert_called_once()
        sock.sendall.assert_not_called()

    def test_missing_socket_argument(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            p.main([])

    def test_no_tty_and_getpass_warning_fail_closed(self):
        with patch.object(p.os, "open", side_effect=OSError(SECRET)), \
                patch.object(p.getpass, "getpass") as prompt:
            with self.assertRaises(p.ProbeError):
                p.secure_password()
            prompt.assert_not_called()
        import warnings
        def insecure(*args):
            warnings.warn("unsafe", p.getpass.GetPassWarning)
            return SECRET
        with patch.object(p.os, "open", return_value=42), \
                patch.object(p.os, "isatty", return_value=True), \
                patch.object(p.os, "close") as close, \
                patch("termios.tcgetattr"), patch.object(p.getpass, "getpass", insecure):
            with self.assertRaises(p.ProbeError):
                p.secure_password()
            close.assert_called_once_with(42)

    def test_secure_tty_password_input(self):
        with patch.object(p.os, "open", return_value=42), \
                patch.object(p.os, "isatty", return_value=True), \
                patch.object(p.os, "close") as close, \
                patch("termios.tcgetattr") as attributes, \
                patch.object(p.getpass, "getpass", return_value=SECRET):
            self.assertEqual(p.secure_password(), SECRET)
            attributes.assert_called_once_with(42)
            close.assert_called_once_with(42)

    def test_peer_checks(self):
        sock = Mock()
        sock.getsockopt.return_value = struct.pack("=i", 123)
        libc = Mock()
        def peer(fd, uid, gid):
            uid._obj.value = os.getuid()
            return 0
        libc.getpeereid.side_effect = peer
        info = argparse.Namespace(st_mode=stat.S_IFSOCK, st_uid=os.getuid())
        with patch.object(p.sys, "platform", "darwin"), \
                patch.object(p.os, "lstat", return_value=info), \
                patch.object(p.ctypes, "CDLL", return_value=libc), \
                patch.object(p.subprocess, "run", return_value=argparse.Namespace(
                    returncode=0, stdout=(p.EXECUTABLE + "\n").encode())) as ps:
            p.verify_peer(sock, "fake")
            sock.getsockopt.assert_called_with(0, 2, 4)
            self.assertEqual(ps.call_args.args[0], ["/bin/ps", "-p", "123", "-o", "comm="])
            ps.return_value.stdout = b"/wrong/program\n"
            with self.assertRaises(p.ProbeError):
                p.verify_peer(sock, "fake")
            info.st_mode = stat.S_IFLNK
            with self.assertRaises(p.ProbeError):
                p.verify_peer(sock, "fake")


class WireTests(unittest.TestCase):
    def setUp(self):
        client, self.server = socket.socketpair()
        self.conn = p.Connection.__new__(p.Connection)
        self.conn.sock = client
        self.conn.buffer = bytearray()
        self.addCleanup(client.close)
        self.addCleanup(self.server.close)

    def test_login_framing(self):
        self.server.sendall(json.dumps(ok({"authenticated": True})).encode() + b"\n")
        self.assertTrue(p.authenticated(self.conn.request("auth.login", {"password": SECRET})))
        wire = self.server.recv(4096)
        self.assertEqual(wire.count(b"\n"), 1)
        self.assertEqual(json.loads(wire), {"id": "probe", "method": "auth.login",
                                           "params": {"password": SECRET}})

    def test_fragment_and_coalesced_frames(self):
        self.conn.buffer.extend(b'{"type":')
        self.server.sendall(b'"event"}\n{"type":"heartbeat"}\n')
        self.assertEqual(self.conn.frame(time.monotonic() + 1)["type"], "event")
        self.assertEqual(self.conn.frame(time.monotonic() + 1)["type"], "heartbeat")

    def test_malformed_oversize_and_deadline(self):
        for data in (b'not-json\n', b'[]\n', b'x' * (p.LIMIT + 1),
                     b'x' * (p.LIMIT + 1) + b'\n'):
            self.conn.buffer = bytearray(data)
            with self.assertRaises(p.ProbeError):
                self.conn.frame(time.monotonic() + 1)
        self.conn.buffer.clear()
        with self.assertRaises(p.ProbeError):
            self.conn.frame(time.monotonic() - 1)

    def test_revocation_drains_until_eof(self):
        self.server.sendall(b'{"type":"status","secret":"ignored"}\n{"type":"heartbeat"}\n')
        self.server.shutdown(socket.SHUT_WR)
        self.conn.await_eof(time.monotonic() + 1)

    def test_partial_eof_is_not_valid_frame(self):
        self.server.sendall(b'{"incomplete":')
        self.server.shutdown(socket.SHUT_WR)
        with self.assertRaises(p.ProbeError):
            self.conn.frame(time.monotonic() + 1)


if __name__ == "__main__":
    unittest.main()
