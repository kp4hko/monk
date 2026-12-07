#!/usr/bin/env python3
"""Emit synthetic OSC 7501 in an explicitly selected disposable cmux terminal.

Clears ALL status records in this terminal, including on completion/interruption.
Stdout contains OSC bytes only; instructions go to stderr. No socket access,
shell commands, configuration edits, transcript reads, or other-terminal writes.
"""

import argparse
import math
import os
import re
import sys
import time


def nonnegative_seconds(value):
    value = float(value)
    if not math.isfinite(value) or value < 0:
        raise argparse.ArgumentTypeError('expected finite nonnegative seconds')
    return value


def scenarios(marker):
    """Yield (description, reports, hold) without side effects or OSC parsing."""
    yield 'Probe marker', [f'state=idle:id={marker}'], True
    yield 'Confirmed empty (0 records)', ['state=clear'], True
    yield 'Idle root + blocked permission child; absent progress', [
        'state=idle',
        'state=blocked:id=monk-compat/child:kind=permission',
    ], True
    yield 'Replace child with working at 42 percent', [
        'state=working:id=monk-compat/child:progress=42',
    ], True
    yield 'Replace child, omitting progress (indeterminate, not 42 percent)', [
        'state=working:id=monk-compat/child',
    ], True
    yield 'Subtree before clear', [
        'state=idle:id=monk-compat/parent',
        'state=blocked:id=monk-compat/parent/child:kind=question',
    ], True
    yield 'Clear parent and descendants; unrelated records survive', [
        'state=clear:id=monk-compat/parent',
    ], True
    yield 'Root clear removes all records', ['state=clear'], True
    for count in (1, 32, 33, 256):
        yield f'Build {count} records (observe final complete set)', [
            f'state=working:id=monk-compat/batch/{i:03}' for i in range(count)
        ], True
        yield f'Clear {count} records to confirmed empty', ['state=clear'], True


def emit(body):
    sys.stdout.write('\x1b]7501;' + body + '\x1b\\')
    sys.stdout.flush()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--marker', required=True,
                        help='monk-compat/probe- followed by 12 lowercase hex digits')
    parser.add_argument('--hold-seconds', type=nonnegative_seconds, default=2,
                        help='pause after each stage for visual inspection (default: 2)')
    parser.add_argument('--report-delay', type=nonnegative_seconds, default=0.03,
                        help='delay between reports (default: 0.03; not an overflow test)')
    args = parser.parse_args(argv)
    if not re.fullmatch(r'monk-compat/probe-[a-f0-9]{12}', args.marker):
        parser.error('expected unique compatibility probe marker')
    if not sys.stdout.isatty() or not os.environ.get('CMUX_SURFACE_ID'):
        parser.error('run directly inside the disposable cmux terminal, not Ghostty or a pipe')

    print('WARNING: clears ALL status records in THIS disposable terminal.', file=sys.stderr)
    try:
        for description, reports, hold in scenarios(args.marker):
            print(description, file=sys.stderr)
            for body in reports:
                emit(body)
                time.sleep(args.report_delay)
            if hold:
                time.sleep(args.hold_seconds)
    except KeyboardInterrupt:
        print('Interrupted; clearing synthetic records.', file=sys.stderr)
        return 130
    finally:
        emit('state=clear')
    print('Finished: confirmed empty. Real prompt/exit/focus require separate tests.',
          file=sys.stderr)
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
