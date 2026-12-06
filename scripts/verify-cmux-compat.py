#!/usr/bin/env python3
"""Verify projected compatibility evidence, not a Monk adapter implementation."""

import argparse
import collections
import hashlib
import json
from pathlib import Path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify(path, scenario='status'):
    frames = [json.loads(line) for line in path.read_text().splitlines()]
    require(not any(f['type'] in ('capture_failed', 'omitted') for f in frames),
            'capture contains failures or omitted test events')
    groups = collections.OrderedDict()
    last_seq = -1
    for frame in frames:
        if frame['type'] != 'event':
            continue
        seq = frame['seq']
        require(type(seq) is int and seq > last_seq, 'non-increasing sequence')
        last_seq = seq
        payload = frame['payload']
        groups.setdefault(payload['snapshot_id'], []).append(payload)
    snapshots = []
    for chunks in groups.values():
        first = chunks[0]
        count, total = first['snapshot_count'], first['records_total']
        require(type(count) is int and 1 <= count <= 8, 'invalid chunk count')
        require(type(total) is int and 0 <= total <= 256, 'invalid record total')
        require(len(chunks) == count, 'incomplete snapshot')
        require([c['snapshot_index'] for c in chunks] == list(range(count)),
                'missing, repeated or reordered chunk')
        for chunk in chunks:
            require(all(chunk[k] == first[k] for k in
                        ('snapshot_count', 'records_total', 'event', 'id', 'record')),
                    'inconsistent chunk metadata')
            require(len(chunk['records']) <= 32, 'oversized record chunk')
        records = [r for c in chunks for r in c['records']]
        require(len(records) == total, 'snapshot total mismatch')
        require(len({r['id'] for r in records}) == total, 'duplicate record IDs')
        snapshots.append((first, records))
    require(snapshots, 'no complete snapshots')
    if scenario == 'lifecycle':
        drops = [(i, rs) for i, (p, rs) in enumerate(snapshots)
                 if p['event'] == 'transient_drop']
        require(len(drops) == 1, 'expected one transient cleanup')
        index, records = drops[0]
        require(index > 0, 'missing pre-cleanup snapshot')
        before = {r['id']: r for r in snapshots[index - 1][1]}
        after = {r['id']: r for r in records}
        expected = {'': 'idle', 'monk-compat/child': 'working',
                    'monk-compat/batch/000': 'blocked',
                    'monk-compat/parent': 'done',
                    'monk-compat/parent/child': 'error'}
        require({k: r['state'] for k, r in before.items()} == expected,
                'pre-cleanup states differ from scenario')
        retained = {k: r for k, r in before.items()
                    if r['state'] not in ('working', 'blocked')}
        require(after == retained, 'transient cleanup changed retained records')
        dismissals = [(i, rs) for i, (p, rs) in enumerate(snapshots)
                      if p['event'] == 'dismissed']
        require(len(dismissals) == 1 and dismissals[0][0] > index,
                'expected subsequent focus dismissal')
        require(dismissals[0][1] == [after['']],
                'focus dismissal did not preserve only the idle root')
        require(snapshots[-1][0]['event'] == 'dismissed',
                'unexpected events after dismissal')
        return len(groups)
    require(any(any(r['id'] == '' and r['state'] == 'idle' for r in rs) and
                any(r['id'] == 'monk-compat/child' and r['state'] == 'blocked' and
                    r['kind'] == 'permission' and r['progress'] is None for r in rs)
                for _, rs in snapshots), 'idle-root/blocked-child case missing')
    reports = [p['record'] for p, _ in snapshots
               if p['event'] == 'report' and p['id'] == 'monk-compat/child']
    require(any(a['state'] == 'working' and a['progress'] == 42 and
                b['state'] == 'working' and b['progress'] is None
                for a, b in zip(reports, reports[1:])), 'progress replacement missing')
    subtree = [rs for p, rs in snapshots
               if p['event'] == 'clear' and p['id'] == 'monk-compat/parent']
    require(subtree and all(not r['id'].startswith('monk-compat/parent')
                            for r in subtree[0]), 'subtree clear failed')
    require(any(r['id'] == 'monk-compat/child' for r in subtree[0]),
            'subtree clear removed sibling')
    for total, count in ((0, 1), (1, 1), (32, 1), (33, 2), (256, 8)):
        require(any(len(rs) == total and p['snapshot_count'] == count
                    for p, rs in snapshots), f'boundary {total} missing')
    require(snapshots[-1][0]['event'] == 'clear' and not snapshots[-1][1],
            'final explicit clear missing')
    return len(groups)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--scenario', choices=('status', 'lifecycle'), default='status')
    parser.add_argument('capture', nargs='?', type=Path)
    args = parser.parse_args()
    if args.capture is None:
        args.capture = (Path(__file__).resolve().parents[1] /
                        f'crates/monk-cmux/tests/fixtures/cmux-0.65.2-{args.scenario}.jsonl')
    manifest_path = args.capture.with_suffix('.manifest.json')
    if manifest_path.exists():
        manifest = json.loads(manifest_path.read_text())
        require(hashlib.sha256(args.capture.read_bytes()).hexdigest() == manifest['sha256'],
                'fixture checksum mismatch')
    count = verify(args.capture, args.scenario)
    if args.scenario == 'lifecycle':
        print(f'PASS: {count} complete snapshots; transient cleanup, completion '
              'persistence, subsequent focus dismissal, idle root retained')
    else:
        print(f'PASS: {count} complete snapshots; root/child, replacement, subtree clear, '
              '0/1/32/33/256 boundaries, final empty')


if __name__ == '__main__':
    main()
