#!/usr/bin/env python3
"""Run manually inside the disposable cmux compatibility-test terminal.

Clears status records in THIS terminal, emits transient and completion states,
and returns to the shell prompt without clearing the final reports. Does not
connect to a socket, change settings, or access other terminals.
"""

import argparse
import os
import re
import sys
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--marker', required=True)
    args = parser.parse_args()
    if not re.fullmatch(r'monk-compat/probe-[a-f0-9]{12}', args.marker):
        parser.error('expected unique compatibility probe marker')
    if not sys.stdout.isatty() or not os.environ.get('CMUX_SURFACE_ID'):
        parser.error('run inside the disposable cmux terminal')

    def report(body):
        sys.stdout.write('\x1b]7501;' + body + '\x1b\\')
        sys.stdout.flush()
        time.sleep(0.2)

    report('state=idle:id=' + args.marker)
    report('state=clear')
    report('state=idle')
    report('state=working:id=monk-compat/child')
    report('state=blocked:id=monk-compat/batch/000:kind=permission')
    report('state=done:id=monk-compat/parent')
    report('state=error:id=monk-compat/parent/child')

    print('Waiting three seconds, then returning to the shell prompt.')
    print('After the prompt returns, switch to Ghostty; do not refocus this terminal yet.')
    time.sleep(3)


if __name__ == '__main__':
    main()
