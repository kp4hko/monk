#!/usr/bin/env python3
"""Emit synthetic OSC 7501 only in a user-selected disposable cmux terminal.

This clears all program-status records in THIS terminal, including at the end.
Does not connect to cmux, run shell commands, modify settings, or access files.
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
        parser.error('run directly inside the disposable cmux terminal, not Ghostty or a pipe')

    def report(state, record_id=None, **fields):
        pairs = ['state=' + state]
        if record_id is not None:
            pairs.append('id=' + record_id)
        pairs.extend(f'{key}={value}' for key, value in fields.items())
        sys.stdout.write('\x1b]7501;' + ':'.join(pairs) + '\x1b\\')
        sys.stdout.flush()
        time.sleep(0.03)

    print('Synthetic status test: clears status records in THIS disposable terminal.')
    report('idle', args.marker)
    time.sleep(1)
    try:
        report('clear')
        print('Root idle + blocked child (permission, indeterminate progress)')
        report('idle')
        report('blocked', 'monk-compat/child', kind='permission')
        time.sleep(2)
        print('Progress replacement: 42, then omitted')
        report('working', 'monk-compat/child', progress=42)
        report('working', 'monk-compat/child')
        time.sleep(1)
        print('Subtree clear')
        report('idle', 'monk-compat/parent')
        report('blocked', 'monk-compat/parent/child', kind='question')
        report('clear', 'monk-compat/parent')
        report('clear')
        for count in (1, 32, 33, 256):
            print(f'Building {count}-record snapshot')
            for i in range(count):
                report('working', f'monk-compat/batch/{i:03}')
            time.sleep(1)
            report('clear')
        print('Finished. Final status should be confirmed empty.')
    finally:
        report('clear')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
