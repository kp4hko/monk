#!/usr/bin/env python3
"""User-run disposable-terminal validation; never run through terminal injection.

With --allow-move, creates one temporary cmux window, moves ONLY this terminal
out and back, then closes the owned window if no foreign surfaces are present.
Emits/clears synthetic OSC statuses in THIS terminal and attempts server overload.
Never reads saved credentials, changes settings, sends terminal-input RPCs, or
records raw responses. Must run inside a disposable cmux terminal in Automation.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import pwd
import queue
import secrets
import signal
import socket
import subprocess
import sys
import threading
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
METHODS = {'system.capabilities', 'window.list', 'workspace.list', 'surface.list',
           'window.create', 'window.close', 'surface.move'}


class CheckError(Exception):
    pass


def require(value):
    if not value:
        raise CheckError()


def ident(value):
    return str(uuid.UUID(value))


def emit(state, record=None):
    body = 'state=' + state + (':id=' + record if record is not None else '')
    sys.stdout.write('\x1b]7501;' + body + '\x1b\\')
    sys.stdout.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--allow-move', action='store_true', required=True)
    args = parser.parse_args()
    del args
    require(sys.platform == 'darwin' and sys.stdout.isatty())
    target = ident(os.environ.get('CMUX_SURFACE_ID'))
    root = ROOT / 'target/native-step4-final-validation'
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    require(root.stat().st_uid == os.getuid() and root.stat().st_mode & 0o777 == 0o700)
    result_path = root / 'native-ui-check.json'
    # Never overwrite earlier evidence, even on a failed run.
    for attempt in range(2, 100):
        if not result_path.exists():
            break
        result_path = root / f'native-ui-check-{attempt}.json'
    result_file = result_path.open('x')
    os.chmod(result_path, 0o600)
    report = {'stage': 'startup', 'move_passed': False, 'slow_consumer_observed': False,
              'slow_probe_outcome': 'not_started', 'burst_reports': 2048,
              'target_removed_sets': 0, 'target_adopted_sets': 0,
              'target_status_events': 0, 'capture_reached_end': False,
              'temporary_window_closed': False, 'rust_monitor_stopped': False}
    spec = importlib.util.spec_from_file_location('password_probe', ROOT / 'scripts/probe-cmux-password.py')
    probe = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(probe)
    path = str(Path(pwd.getpwuid(os.getuid()).pw_dir) / '.local/state/cmux/cmux.sock')
    rpc = probe.Connection(path)
    monitor = None
    capture = None
    slow = None
    capture_thread = None
    slow_thread = None
    stop = threading.Event()
    drain = threading.Event()
    temporary = None
    original = None
    owned = set()
    marker = 'monk-compat/probe-' + secrets.token_hex(6)

    def call(method, params=None):
        require(method in METHODS)
        deadline = time.monotonic() + 5
        while True:
            reply = rpc.request(method, params)
            if reply.get('ok') is True:
                require(isinstance(reply.get('result'), dict))
                return reply['result']
            error = reply.get('error', {})
            delay = error.get('data', {}).get('retry_after_ms')
            if (method not in {'window.list', 'workspace.list', 'surface.list'} or
                    error.get('code') != 'rate_limited' or type(delay) is not int or
                    not 1 <= delay <= 30000 or time.monotonic() + delay / 1000 >= deadline):
                report['last_failed_method'] = method
                report['last_error_class'] = error.get('code') if error.get('code') in {
                    'not_found', 'invalid_params', 'unavailable', 'internal_error',
                    'method_not_found', 'confirmation_required', 'rate_limited',
                    'not_supported', 'machine_mismatch'} else 'other'
                raise CheckError()
            time.sleep(delay / 1000)

    def inventory_once():
        rows = {}
        windows = call('window.list')['windows']
        require(len(windows) <= 64)
        for window in windows:
            wid = ident(window['id'])
            workspaces = call('workspace.list', {'window_id': wid})['workspaces']
            require(len(workspaces) <= 256)
            for workspace in workspaces:
                ws = ident(workspace['id'])
                surfaces = call('surface.list', {'window_id': wid, 'workspace_id': ws})['surfaces']
                require(len(surfaces) <= 1024)
                for surface in surfaces:
                    sid = ident(surface['id'])
                    require(sid not in rows)
                    rows[sid] = (wid, ws)
        return rows

    def inventory():
        # Creation/detachment invalidates the server's published read mirrors.
        # Retry inconsistent snapshots instead of mistaking them for an atomic
        # inventory; real RPC errors remain failures with fixed classifications.
        deadline = time.monotonic() + 8
        while True:
            try:
                return inventory_once()
            except CheckError:
                if 'last_failed_method' in report or time.monotonic() >= deadline:
                    raise
                report['inconsistent_inventory_retries'] = report.get('inconsistent_inventory_retries', 0) + 1
                time.sleep(.15)

    lines = queue.Queue(maxsize=16384)
    log = None

    def wait_line(prefix, seconds=25):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            require(monitor.poll() is None)
            try:
                line = lines.get(timeout=min(.5, max(.01, deadline - time.monotonic())))
            except queue.Empty:
                continue
            if line.startswith(prefix):
                return
        raise CheckError()

    def read_monitor():
        size = 0
        for line in monitor.stdout:
            size += len(line)
            if size > 2 * 1024 * 1024:
                return
            log.write(line)
            log.flush()
            try:
                lines.put_nowait(line)
            except queue.Full:
                return

    def watch_capture(ready):
        try:
            while not stop.is_set():
                try:
                    frame = capture.frame(time.monotonic() + 2)
                except socket.timeout:
                    continue
                if frame.get('type') != 'event' or frame.get('surface_id', '').lower() != target:
                    continue
                payload = frame.get('payload', {})
                if frame.get('name') != 'program_status.changed':
                    continue
                report['target_status_events'] += 1
                event = payload.get('event')
                if event == 'removed':
                    report['target_removed_sets'] += 1
                if event == 'adopted':
                    report['target_adopted_sets'] += 1
                if payload.get('id') == marker + '/end':
                    report['capture_reached_end'] = True
        except BaseException:
            report['capture_ended_before_stop'] = not stop.is_set()
        finally:
            ready.set()

    def watch_slow():
        count = size = 0
        report['slow_probe_outcome'] = 'waiting'
        try:
            drain.wait(45)
            deadline = time.monotonic() + 30
            while count < 20000 and size < 32 * 1024 * 1024:
                frame = slow.frame(deadline)
                count += 1
                size += len(json.dumps(frame))
                if frame.get('type') == 'error':
                    if frame.get('error', {}).get('code') == 'slow_consumer':
                        report['slow_consumer_observed'] = True
                        report['slow_probe_outcome'] = 'slow_consumer'
                    else:
                        report['slow_probe_outcome'] = 'other_error'
                    return
                # Heartbeats never terminate draining; buffered events may follow.
            report['slow_probe_outcome'] = 'budget_exhausted'
        except probe.Disconnected:
            report['slow_probe_outcome'] = 'transport_eof'
        except socket.timeout:
            report['slow_probe_outcome'] = 'timeout'
        except BaseException:
            report['slow_probe_outcome'] = 'protocol_or_io_failure'
        finally:
            report['slow_frames_drained'] = count
            report['slow_approx_bytes_drained'] = size

    try:
        require(call('system.capabilities').get('access_mode') == 'automation')
        initial = inventory()
        require(target in initial)
        original = initial[target]
        # Do not detach the sole terminal from an otherwise empty workspace.
        require(sum(route == original for route in initial.values()) >= 2)
        report['stage'] = 'observer_bootstrap'
        log = (root / (result_path.stem + '-observer.log')).open('x')
        env = os.environ.copy()
        env['MONK_LIVE_MOVE_RECORD'] = marker
        monitor = subprocess.Popen([str(ROOT / 'target/debug/examples/observe'), '--socket', path],
                                   env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                   stderr=subprocess.STDOUT, text=True, start_new_session=True)
        monitor_thread = threading.Thread(target=read_monitor, daemon=True)
        monitor_thread.start()
        wait_line('topology added=')
        capture = probe.Connection(path)
        ack = capture.stream()
        require(ack.get('type') == 'ack' and ack.get('replay_count') == 0)
        ready = threading.Event()
        capture_thread = threading.Thread(target=watch_capture, args=(ready,), daemon=True)
        capture_thread.start()
        print('Native validation: clears synthetic status in THIS disposable terminal; moves it out and back.')
        emit('clear')
        emit('idle', marker)
        wait_line('target_baseline_tracked=true')
        report['stage'] = 'create_destination'
        created = call('window.create', {'focus': False})
        temporary = ident(created['window_id'])
        require(temporary not in {route[0] for route in initial.values()})
        report['stage'] = 'destination_inventory'
        time.sleep(.25)
        deadline = time.monotonic() + 8
        while True:
            after_create = inventory()
            owned = {sid for sid, route in after_create.items() if route[0] == temporary}
            if owned or time.monotonic() >= deadline:
                break
            time.sleep(.15)
        report['owned_destination_surfaces'] = len(owned)
        require(owned and target not in owned)
        report['stage'] = 'outbound_move'
        call('surface.move', {'surface_id': target, 'window_id': temporary, 'focus': False})
        report['stage'] = 'outbound_inventory'
        require(inventory()[target][0] == temporary)
        report['stage'] = 'outbound_observer'
        wait_line('target_window_changed_same_identity=true')
        wait_line('target_current_baseline_after_window_change=true')
        report['outbound_same_identity_current'] = True
        report['stage'] = 'return_move'
        call('surface.move', {'surface_id': target, 'workspace_id': original[1], 'focus': False})
        report['stage'] = 'return_inventory'
        require(inventory()[target] == original)
        report['stage'] = 'return_observer'
        wait_line('target_window_changed_same_identity=true')
        wait_line('target_current_baseline_after_window_change=true')
        report['return_same_identity_current'] = True
        report['move_passed'] = True
        print('cross_window_same_identity_and_current_baseline=true')

        report['stage'] = 'slow_consumer_probe'
        slow = probe.Connection(path)
        slow.sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
        ack = slow.stream()
        require(ack.get('type') == 'ack' and ack.get('replay_count') == 0 and
                not ack.get('resume', {}).get('restore_pending'))
        slow_thread = threading.Thread(target=watch_slow, daemon=True)
        slow_thread.start()
        body = ''.join('\x1b]7501;state=' + ('working' if i % 2 == 0 else 'idle') + '\x1b\\'
                       for i in range(report['burst_reports']))
        sys.stdout.write(body)
        sys.stdout.flush()
        emit('idle', marker + '/end')
        time.sleep(2)
        drain.set()
        slow_thread.join(35)
        require(not slow_thread.is_alive())
        print('server_overload_probe_outcome=' + report['slow_probe_outcome'])
        print('No EOF/timeout is counted as a slow_consumer signaling pass.')
        report['stage'] = 'completed'
    except BaseException:
        report['check_failed'] = True
        print('native_ui_check_failed=true; inspect the fixed-outcome report (no private response logged).')
    finally:
        drain.set()
        try:
            if temporary is not None:
                rows = inventory()
                if target in rows and rows[target][0] == temporary:
                    call('surface.move', {'surface_id': target, 'workspace_id': original[1], 'focus': False})
                    rows = inventory()
                remaining = {sid for sid, route in rows.items() if route[0] == temporary}
                if target in rows and rows[target] == original and remaining <= owned:
                    call('window.close', {'window_id': temporary})
                    report['temporary_window_closed'] = True
                else:
                    report['cleanup_needs_manual_attention'] = True
        except BaseException:
            report['cleanup_needs_manual_attention'] = True
        emit('clear')
        stop.set()
        for connection in (capture, slow):
            if connection is not None:
                try:
                    connection.sock.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
                connection.close()
        for thread in (capture_thread, slow_thread):
            if thread is not None:
                thread.join(4)
        if monitor is not None:
            if monitor.poll() is None:
                monitor.send_signal(signal.SIGTERM)
            try:
                monitor.wait(timeout=5)
            except subprocess.TimeoutExpired:
                monitor.kill()
                monitor.wait()
            monitor_thread.join(4)
            report['rust_monitor_stopped'] = True
        if log is not None:
            log.close()
        rpc.close()
        json.dump(report, result_file, sort_keys=True)
        result_file.write('\n')
        result_file.close()
        print('native_ui_check_finished=true; leave the terminal open and reply done.')
    return 0 if report['move_passed'] and not report.get('check_failed') else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (Exception, KeyboardInterrupt):
        print('native_ui_check_refused=true (requires a disposable cmux terminal and a new private report).')
        sys.exit(1)
