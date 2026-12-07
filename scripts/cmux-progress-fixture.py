#!/usr/bin/env python3
"""Show 42%, missing, then explicit 0% progress for 20 seconds each.

Run directly inside a disposable cmux terminal. Replaces its root status and
clears ALL program-status records in that terminal afterward, including on Ctrl+C.
Does not connect to cmux sockets or change settings.
"""

import os
import sys
import time


def emit(value):
    sys.stdout.write("\x1b]7501;" + value + "\x1b\\")
    sys.stdout.flush()


def main():
    if not sys.stdout.isatty() or not os.environ.get("CMUX_SURFACE_ID"):
        sys.exit("Run directly inside a disposable cmux terminal, not a pipe.")

    print("This test replaces root status and clears ALL statuses in THIS terminal.")
    try:
        for label, status in [
            ("42% progress", "state=working:progress=42"),
            ("Missing progress (expect unknown, not 0%)", "state=working"),
            ("Explicit 0%", "state=working:progress=0"),
        ]:
            print(label, "— inspect Monk now; waiting 20 seconds", flush=True)
            emit(status)
            time.sleep(20)
    except KeyboardInterrupt:
        print("\nInterrupted; clearing statuses.", flush=True)
    finally:
        emit("state=clear")


if __name__ == "__main__":
    main()
