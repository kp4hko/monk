#!/usr/bin/env python3
"""Manually test focus dismissal and non-interference in a disposable cmux terminal.

Clears all status records in THIS terminal. Switch to another application during
its initial ten-second delay, then inspect/focus the terminal through Monk while
this script remains running. Ctrl+C (or ten minutes) clears the synthetic records.
Emits OSC only; does not connect to sockets or change settings.
"""

import os
import sys
import time


def report(body):
    sys.stdout.write("\x1b]7501;" + body + "\x1b\\")
    sys.stdout.flush()


def main():
    if not sys.stdout.isatty() or not os.environ.get("CMUX_SURFACE_ID"):
        sys.exit("Run directly inside a disposable cmux terminal, not a pipe.")

    print("This test clears status records in THIS disposable terminal.")
    print("Switch to another application within 10 seconds.", flush=True)
    try:
        time.sleep(10)
    except KeyboardInterrupt:
        return

    try:
        report("state=clear")
        report("state=idle")
        report("state=blocked:id=monk-test/permission:kind=permission")
        report("state=done:id=monk-test/completed:kind=job")
        print("Reports emitted. Leave this running; Ctrl+C cleans up.", flush=True)
        time.sleep(600)
    except KeyboardInterrupt:
        pass
    finally:
        report("state=clear")


if __name__ == "__main__":
    main()
