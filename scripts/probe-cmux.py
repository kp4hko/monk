#!/usr/bin/env python3
"""Read-only external cmux access probe; prints only allowlisted fields.

Run from the repository root in Terminal.app or Ghostty launched independently of cmux:
    python3 scripts/probe-cmux.py
    python3 scripts/probe-cmux.py --socket /path/to/cmux.sock

Does not change settings, authenticate, or read stored credentials.
"""

import argparse
import json
import socket
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--socket", default="/tmp/cmux.sock", help="Explicit socket path")
    args = parser.parse_args()

    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(5)
            connection.connect(args.socket)
            connection.sendall(
                b'{"id":"probe","method":"system.capabilities","params":{}}\n'
            )
            with connection.makefile("rb") as reader:
                line = reader.readline(65537)
    except (OSError, ValueError) as error:
        # Do not expose paths or arbitrary server text in diagnostics.
        print(type(error).__name__ + ": connection failed", file=sys.stderr)
        return 1

    if len(line) > 65536:
        print("Response exceeds the 64 KiB probe limit.", file=sys.stderr)
        return 1
    if not line.endswith(b"\n"):
        print("No complete response; possible access denial or disconnection.", file=sys.stderr)
        return 1

    try:
        response = json.loads(line)
    except (ValueError, UnicodeDecodeError):
        print("Non-JSON response; possible access denial.", file=sys.stderr)
        return 1

    if not isinstance(response, dict) or response.get("id") != "probe":
        print("Unexpected response envelope.", file=sys.stderr)
        return 1

    result = response.get("result")
    if response.get("ok") is not True or not isinstance(result, dict):
        print("Request unsuccessful; raw error details omitted.", file=sys.stderr)
        return 1

    # Restrict values as well as keys: never echo arbitrary server-supplied text.
    protocol = result.get("protocol")
    version = result.get("version")
    mode = result.get("access_mode")
    print(json.dumps({
        "ok": True,
        "protocol": protocol if protocol == "cmux-socket" else "unknown",
        "version": version if type(version) is int and 0 <= version <= 1000 else None,
        "access_mode": mode if mode in (
            "off", "cmuxOnly", "automation", "password", "allowAll"
        ) else "unknown",
    }, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
