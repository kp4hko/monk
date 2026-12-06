#!/usr/bin/env python3
"""Bounded, opt-in capture of synthetic Monk compatibility status events only.

Run outside cmux. Does not authenticate, change settings, or send terminal input.
Selects one terminal after its addressed record equals the supplied marker. No raw
responses or routing IDs are saved; unknown record IDs cause the event to be omitted.
"""

import argparse
import json
import socket
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--socket', required=True)
    parser.add_argument('--output', required=True)
    parser.add_argument('--marker', required=True)
    parser.add_argument('--seconds', type=int, default=600)
    args = parser.parse_args()
    if not 1 <= args.seconds <= 1800:
        parser.error('seconds must be between 1 and 1800')
    allowed_ids = {'', args.marker, 'monk-compat/child', 'monk-compat/parent',
                   'monk-compat/parent/child'}
    allowed_ids.update(f'monk-compat/batch/{i:03}' for i in range(256))
    states = {'idle', 'working', 'blocked', 'done', 'error'}
    events = {'report', 'clear', 'prompt_start', 'transient_drop',
              'dismissed', 'removed', 'adopted'}
    snapshots = {}
    target = None
    boot = None
    deadline = time.monotonic() + args.seconds

    def number(value):
        return value if type(value) in (int, float) and 0 <= value <= 2**53 else None

    def record(value):
        if not isinstance(value, dict) or value.get('id') not in allowed_ids:
            raise ValueError('record outside synthetic allowlist')
        state = value.get('state')
        if state not in states:
            raise ValueError('unrecognized state')
        kind = value.get('kind')
        return {'id': value['id'], 'state': state,
                'kind': kind if kind in (None, 'permission', 'question', 'auth') else 'unknown',
                'progress': number(value.get('progress')),
                'updated_seq': number(value.get('updated_seq'))}

    # Exclusive, private output. Never overwrite an existing capture.
    import os
    fd = os.open(args.output, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, 'w', buffering=1) as output:
        written = 0

        def emit(value):
            nonlocal written
            line = json.dumps(value, allow_nan=False) + '\n'
            written += len(line.encode())
            if written > 16 * 1024 * 1024:
                raise ValueError('capture byte limit')
            output.write(line)

        emit({'type': 'manifest', 'provenance': 'live', 'schema': 1,
              'scope': 'explicit synthetic marker; one terminal; status only'})
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
                connection.settimeout(20)
                connection.connect(args.socket)
                request = {'id': 'monk-compat', 'method': 'events.stream',
                           'params': {'names': ['program_status.changed'],
                                      'include_heartbeats': True}}
                connection.sendall(json.dumps(request).encode() + b'\n')
                with connection.makefile('rb') as reader:
                    frames = 0
                    while time.monotonic() < deadline:
                        line = reader.readline(65537)
                        frames += 1
                        if frames > 20000 or len(line) > 65536 or not line.endswith(b'\n'):
                            raise ValueError('capture limit or connection closed')
                        value = json.loads(line)
                        if not isinstance(value, dict):
                            raise ValueError('invalid envelope')
                        if frames == 1:
                            if (value.get('type') != 'ack' or
                                value.get('protocol') != 'cmux-events' or
                                value.get('version') != 1):
                                raise ValueError('unexpected acknowledgement')
                            boot = value.get('boot_id')
                            resume = value.get('resume') or {}
                            emit({'type': 'ack', 'protocol': 'cmux-events', 'version': 1,
                                  'replay_count': number(value.get('replay_count')),
                                  'resume': {k: resume[k] for k in ('gap', 'restore_gap', 'restore_pending')
                                             if type(resume.get(k)) is bool}})
                            continue
                        if value.get('boot_id') != boot:
                            raise ValueError('boot changed')
                        if value.get('type') == 'heartbeat':
                            emit({'type': 'heartbeat'})
                            continue
                        if value.get('type') != 'event':
                            raise ValueError('unexpected stream frame')
                        if value.get('name') != 'program_status.changed':
                            continue
                        payload = value.get('payload')
                        if not isinstance(payload, dict):
                            raise ValueError('invalid payload')
                        if target is None:
                            if payload.get('id') != args.marker:
                                continue
                            target = value.get('surface_id')
                            if not isinstance(target, str):
                                raise ValueError('missing surface')
                            emit({'type': 'target_selected', 'surface_id': 'test-surface'})
                        if value.get('surface_id') != target:
                            continue
                        if payload.get('payload_truncated') or value.get('payload_truncated'):
                            raise ValueError('truncated event')
                        if payload.get('event') not in events:
                            raise ValueError('unknown lifecycle event')
                        records = payload.get('records')
                        if not isinstance(records, list) or len(records) > 256:
                            raise ValueError('invalid records')
                        if (payload.get('id') not in allowed_ids | {None} or
                            any(not isinstance(r, dict) or r.get('id') not in allowed_ids for r in records)):
                            emit({'type': 'omitted', 'reason': 'non_synthetic_records'})
                            continue
                        snapshot = payload.get('snapshot_id')
                        if not isinstance(snapshot, str) or len(snapshots) >= 4096:
                            raise ValueError('invalid snapshot or capture limit')
                        if snapshot not in snapshots:
                            snapshots[snapshot] = f'snapshot-{len(snapshots) + 1}'
                        emit({'type': 'event', 'boot_id': 'boot-1',
                              'surface_id': 'test-surface', 'seq': number(value.get('seq')),
                              'name': 'program_status.changed', 'payload': {
                                  'event': payload['event'], 'id': payload.get('id'),
                                  'record': record(payload['record']) if payload.get('record') is not None else None,
                                  'records': [record(r) for r in records],
                                  'records_total': number(payload.get('records_total')),
                                  'snapshot_id': snapshots[snapshot],
                                  'snapshot_index': number(payload.get('snapshot_index')),
                                  'snapshot_count': number(payload.get('snapshot_count'))}})
                    emit({'type': 'capture_complete', 'reason': 'time_limit'})
        except (OSError, ValueError, TypeError, KeyError) as error:
            emit({'type': 'capture_failed', 'error_class': type(error).__name__})
            return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
