# Step 7 — package and exercise the limited preview

Use disposable cmux terminals only. This is a repeatable manual protocol, not an
automatic desktop acceptance test. Record failures/unrun cases in
[macos-validation.md](macos-validation.md), alongside the exact build evidence.
The existing step-4 captures validate the old generator's wire behavior; they do
not certify a fresh packaged build or the revised generator's timing.

## Build and independent launch

```sh
scripts/package-macos.sh
# Optional: MONK_BUILD_NUMBER=2 scripts/package-macos.sh
```

Use the printed fresh `Monk.app` path; launch from Finder or `open` from a terminal
outside cmux. No shell environment should be required. The script keeps the stable
`dev.monk.app` identifier, accessory flag, package version/build and macOS 14 minimum.
It signs ad-hoc and verifies locally. It is not Developer ID signed/notarized, a
universal binary or a byte-for-byte reproducible release pipeline.

Keep the adjacent `build-evidence.json`: version/build, native target, OS/SDK,
Rust/Cargo, revision/dirty boolean, Cargo.lock hash, resolved Rune revision, final
signed executable hash and signing classification. Git and a repository checkout
are required. The file contains no environment dump, source paths, raw diffs,
passwords, labels or terminal contents. It is local evidence, not an attestation;
a dirty boolean cannot reconstruct uncommitted source. Attach the reviewed source
revision/diff separately if needed, not private files. Earlier native build
results do not prove this changed evidence writer executes on macOS.

Record date, installed cmux version/build/source, access mode, displays/scaling,
Spaces/fullscreen setup and actual case results separately. Never copy passwords,
full raw socket responses or transcripts into the report.

## Synthetic reports (explicit user action only)

Inside the **chosen disposable cmux terminal**, run the repository script directly:

```sh
python3 /path/to/monk/scripts/cmux-status-fixtures.py \
  --marker monk-compat/probe-012345abcdef --hold-seconds 5
```

Choose a new 12-digit lowercase hex suffix for each capture. This marker format is
compatible with `capture-cmux-compat.py` / `verify-cmux-compat.py`; consult their
`--help` for capture options. The generator requires a TTY plus `CMUX_SURFACE_ID`,
rejects redirection/pipes, and clears **all** records in this terminal. It emits
only OSC 7501 on stdout; guidance is on stderr. No socket calls, commands injected
by Monk, shell/config edits, agent hooks or transcript access are involved.
`--report-delay` defaults to 0.03 seconds. Neither this delay nor setting it to zero
is a reliable queue-overflow test. Ctrl-C clears records before returning (forced
termination cannot guarantee cleanup).

Inspect these stages in Monk; use capture verification to count snapshots, not
visual timing or the number of child rows alone:

1. Probe marker, then confirmed empty (zero records), distinct from unknown.
2. Idle root + blocked permission child: session remains Needs You; missing
   progress is indeterminate. Opening/focusing must not acknowledge permission.
3. Same child replaced with working/42%, then working without progress: old
   progress must disappear rather than merge.
4. Parent + blocked descendant; clear the parent subtree while unrelated records
   survive. Root clear removes everything.
5. Exactly 1, 32, 33 and 256 records, with a clear between batches. At the pinned
   release's observed 32-record chunk size, final snapshots use 1/1/2/8 chunks.
   Building N reports also produces intermediate complete snapshots: do not claim
   that a batch is one report or that individual chunks are visible states.
6. Final clear is confirmed empty/current, never a manufactured unknown baseline.

Hold a stage longer if necessary to inspect record IDs/children in details. Real
shell prompt cleanup can change records after the script returns; do not mistake
that lifecycle event for a generator report. Freshly discovered quiet terminals
remain unknown indefinitely, even with Connected health.

## Real lifecycle and focus — separate tests

Run `cmux-lifecycle-fixture.py --marker monk-compat/probe-<12 hex digits>` manually
in the disposable terminal. It intentionally leaves reports when returning to the
real shell prompt. Observe working/blocked transient cleanup, then switch away
and focus the terminal: done/error dismissal should come from cmux events, with
idle root retained. This is not a test of attached terminal-process exit/respawn.

For **real attached shell/process exit**, only with explicit tester consent, use
a disposable terminal running its ordinary shell, emit reports, then manually
exit that shell normally. Observe closure/inventory and no remaining focus target.
Never automate killing sessions. Silent same-UUID respawn remains unsupported;
incidental events cannot establish a replacement identity contract.

Use `cmux-focus-fixture.py` and the [step-6 checklist](cmux-focus.md) to verify
actual input destination, current route after a move, closure without fallback,
other/minimized/fullscreen windows and Spaces. An RPC success is not a native pass.
Quit Monk while the disposable fixture is active: cmux/session processes must
continue unchanged. Restart Monk: inventory returns, but quiet prior status is
unknown until a new complete event arrives.

## Recovery, UI and evidence gates

Use the established [step-4 harness/results](macos-step4-results-2026-12-06.md)
for controlled stream interruption/replay and overflow, not arbitrary bulk status
spam or a forced cmux restart. A restart affects sessions and requires explicit
consent. No full coverage claim may follow a heartbeat, reconnect or topology pass.
Repeat packaged stale/unknown presentation checks separately from headless replay.

Complete each native matrix case individually, particularly packaged Password
entry/revocation, identical labels/shared panes, placement on mixed-scale displays,
shortcut conflicts, Spaces/fullscreen, VoiceOver (previously skipped), and pending
focus races. Do not silently promote earlier grouped or user-reported checks into
new per-case passes. Record actual observed UI, foreground/input target, outcome,
provenance and sanitized evidence per case.

Agent emission is a separate investigation: [agent-emission.md](agent-emission.md).
Synthetic success is not evidence that any stock agent emits OSC 7501. No adapter,
wrapper, hook, parser or agent configuration is added to compensate for missing
native support.

## Headless tooling checks

```sh
python3 -m unittest discover -s scripts/tests
bash -n scripts/package-macos.sh
```

These verify generator bytes, guards, interruption cleanup, boundary scenarios,
and allowlisted evidence generation. They do not execute codesign, Rune or macOS
window behavior. The current Linux run passed 29 Python tests and shell syntax;
native step-7 rerun remains outstanding.
