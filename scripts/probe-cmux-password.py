#!/usr/bin/env python3
"""Interactive STEP0 probe. Never discovers credentials or changes cmux settings.

Run locally in a secure terminal (e.g. Ghostty), with --socket explicitly set.
Only fixed boolean outcomes are emitted; server text is never included.
"""
import argparse
import ctypes
import getpass
import json
import os
import secrets
import socket
import stat
import struct
import subprocess
import sys
import time
import warnings
from contextlib import ExitStack

LIMIT = 64 * 1024
NORMAL = 5.0
HEARTBEAT = 22.0
REVOCATION = 8.0
EXECUTABLE = "/Applications/cmux.app/Contents/MacOS/cmux"
OUTCOMES = (
    "request_peer_verified", "stream_peer_verified",
    "request_auth_required", "stream_auth_required", "bad_password_tested",
    "bad_password_rejected", "request_authenticated", "stream_authenticated",
    "password_mode_confirmed", "stream_ack_confirmed", "heartbeat_requested",
    "heartbeat_received", "revocation_requested", "mode_change_confirmed",
    "old_request_rejected", "old_stream_eof", "automation_peer_verified",
    "new_automation_succeeded", "passed",
)


class ProbeError(Exception):
    """Intentionally carries no external details."""


class Disconnected(ProbeError):
    pass


def secure_password():
    # getpass can fall back to echoing stdin: prohibit that path, even with -Wignore.
    try:
        import termios
        fd = os.open("/dev/tty", os.O_RDWR | getattr(os, "O_NOCTTY", 0))
        try:
            if not os.isatty(fd):
                raise ProbeError()
            termios.tcgetattr(fd)
        finally:
            os.close(fd)
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            password = getpass.getpass("cmux Password (not recorded): ")
        if not password:
            raise ProbeError()
        return password
    except (OSError, EOFError, termios.error, getpass.GetPassWarning):
        raise ProbeError() from None


def verify_peer(sock, path):
    info = os.lstat(path)
    if not stat.S_ISSOCK(info.st_mode) or info.st_uid != os.getuid():
        raise ProbeError()
    if sys.platform != "darwin":
        raise ProbeError()
    # Python builds need not expose socket.getpeereid; use the native function.
    libc = ctypes.CDLL(None, use_errno=True)
    uid, gid = ctypes.c_uint(), ctypes.c_uint()
    getpeereid = libc.getpeereid
    getpeereid.argtypes = [ctypes.c_int, ctypes.POINTER(ctypes.c_uint),
                          ctypes.POINTER(ctypes.c_uint)]
    getpeereid.restype = ctypes.c_int
    if getpeereid(sock.fileno(), ctypes.byref(uid), ctypes.byref(gid)) != 0:
        raise ProbeError()
    if uid.value != os.getuid():
        raise ProbeError()
    pid = struct.unpack("=i", sock.getsockopt(0, 2, 4))[0]  # LOCAL_PEERPID
    if pid <= 0:
        raise ProbeError()
    result = subprocess.run(
        ["/bin/ps", "-p", str(pid), "-o", "comm="],
        capture_output=True, timeout=NORMAL, check=False,
    )
    if result.returncode != 0 or result.stdout.rstrip(b"\n") != EXECUTABLE.encode():
        raise ProbeError()


class Connection:
    def __init__(self, path):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.buffer = bytearray()
        try:
            info = os.lstat(path)
            if not stat.S_ISSOCK(info.st_mode) or info.st_uid != os.getuid():
                raise ProbeError()
            self.sock.settimeout(NORMAL)
            self.sock.connect(path)
            verify_peer(self.sock, path)
        except BaseException:
            self.close()
            raise

    def close(self):
        self.sock.close()

    def _timeout(self, deadline):
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise ProbeError()
        self.sock.settimeout(remaining)

    def frame(self, deadline):
        while True:
            end = self.buffer.find(b"\n")
            if end >= 0:
                if end > LIMIT:
                    raise ProbeError()
                line = bytes(self.buffer[:end])
                del self.buffer[:end + 1]
                try:
                    value = json.loads(line)
                except (ValueError, UnicodeError, RecursionError):
                    raise ProbeError() from None
                if not isinstance(value, dict):
                    raise ProbeError()
                return value
            if len(self.buffer) > LIMIT:
                raise ProbeError()
            self._timeout(deadline)
            data = self.sock.recv(min(4096, LIMIT + 1 - len(self.buffer)))
            if not data:
                if self.buffer:
                    raise ProbeError()
                raise Disconnected()
            self.buffer.extend(data)

    def request(self, method, params=None):
        deadline = time.monotonic() + NORMAL
        body = {"id": "probe", "method": method, "params": params or {}}
        data = (json.dumps(body, separators=(",", ":")) + "\n").encode()
        if len(data) - 1 > LIMIT:
            raise ProbeError()
        self._timeout(deadline)
        self.sock.sendall(data)
        reply = self.frame(deadline)
        if reply.get("id") != "probe":
            raise ProbeError()
        return reply

    def stream(self):
        deadline = time.monotonic() + NORMAL
        self._timeout(deadline)
        self.sock.sendall(b'{"id":"stream","method":"events.stream","params":{"names":["program_status.changed"],"include_heartbeats":true}}\n')
        return self.frame(deadline)

    def await_eof(self, deadline):
        # Drain queued event/status/heartbeat frames silently, with one total deadline.
        while True:
            try:
                self.frame(deadline)
            except Disconnected:
                return
            except (ConnectionResetError, BrokenPipeError):
                return


def required(reply):
    return (reply.get("ok") is False and isinstance(reply.get("error"), dict)
            and reply["error"].get("code") == "auth_required")


def authenticated(reply):
    return (reply.get("ok") is True and isinstance(reply.get("result"), dict)
            and reply["result"].get("authenticated") is True)


def mode(reply, expected):
    return (reply.get("ok") is True and isinstance(reply.get("result"), dict)
            and reply["result"].get("access_mode") == expected)


def require(value):
    if not value:
        raise ProbeError()
    return True


def probe(args, report):
    with ExitStack() as stack:
        def connect():
            conn = Connection(args.socket)
            stack.callback(conn.close)
            return conn

        request = connect()
        report["request_peer_verified"] = True
        stream = connect()
        report["stream_peer_verified"] = True
        report["request_auth_required"] = require(required(request.request("system.capabilities")))
        report["stream_auth_required"] = require(required(stream.request("system.capabilities")))
        password = secure_password()
        try:
            if args.test_bad_password:
                wrong = secrets.token_urlsafe(48)
                if wrong == password:
                    raise ProbeError()
                report["bad_password_tested"] = True
                reply = request.request("auth.login", {"password": wrong})
                del wrong
                report["bad_password_rejected"] = require(
                    reply.get("ok") is False and isinstance(reply.get("error"), dict)
                    and reply["error"].get("code") == "auth_failed")
            report["request_authenticated"] = require(authenticated(
                request.request("auth.login", {"password": password})))
            report["stream_authenticated"] = require(authenticated(
                stream.request("auth.login", {"password": password})))
        finally:
            # This drops our reference, not a promise of memory erasure in Python.
            password = None
        report["password_mode_confirmed"] = require(mode(
            request.request("system.capabilities"), "password"))
        ack = stream.stream()
        report["stream_ack_confirmed"] = require(
            ack.get("type") == "ack" and ack.get("protocol") == "cmux-events"
            and type(ack.get("version")) is int and ack["version"] == 1)
        if args.wait_heartbeat:
            deadline = time.monotonic() + HEARTBEAT
            while stream.frame(deadline).get("type") != "heartbeat":
                pass
            report["heartbeat_received"] = True
        if args.revocation:
            input("Manually change cmux from Password to Automation, then press Enter: ")
            report["mode_change_confirmed"] = True
            # No password is used again, and the stream is never sent another command.
            try:
                reply = request.request("system.capabilities")
                rejected = reply.get("ok") is False and isinstance(reply.get("error"), dict)
            except (Disconnected, ConnectionResetError, BrokenPipeError):
                rejected = True
            report["old_request_rejected"] = require(rejected)
            stream.await_eof(time.monotonic() + REVOCATION)
            report["old_stream_eof"] = True
            fresh = connect()
            report["automation_peer_verified"] = True
            report["new_automation_succeeded"] = require(mode(
                fresh.request("system.capabilities"), "automation"))
        report["passed"] = True


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", required=True, help="explicit cmux Unix socket path")
    parser.add_argument("--output", help="new private sanitized JSON report (must not exist)")
    parser.add_argument("--test-bad-password", action="store_true")
    parser.add_argument("--revocation", action="store_true")
    parser.add_argument("--wait-heartbeat", action="store_true", help="wait at most 22 seconds")
    args = parser.parse_args(argv)
    report = dict.fromkeys(OUTCOMES, False)
    report["heartbeat_requested"] = args.wait_heartbeat
    report["revocation_requested"] = args.revocation
    fd = None
    try:
        if args.output:
            fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL
                         | getattr(os, "O_NOFOLLOW", 0), 0o600)
        probe(args, report)
    except (Exception, KeyboardInterrupt):
        # No exception strings/tracebacks: OS, JSON and server details may be sensitive.
        report["passed"] = False
    data = json.dumps(report, sort_keys=True) + "\n"
    if fd is not None:
        try:
            with os.fdopen(fd, "w") as output:
                output.write(data)
        except (Exception, KeyboardInterrupt):
            report["passed"] = False
            try:
                os.unlink(args.output)
            except OSError:
                pass
            data = json.dumps(report, sort_keys=True) + "\n"
    print(data, end="")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
