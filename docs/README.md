# Documentation

## Product and implementation

- [Design](DESIGN.md) — product contract and architecture.
- [Delivery 1 implementation plan](PLAN-01-RUST-RUNE-CMUX-SPIKE.md) — steps 0–7.
- [Step 0 compatibility baseline](compatibility.md) — tested pins, closure decision and unsupported respawn-identity gate.
- [Core state](core-state.md) — step 2 reducer, coverage and attention boundary.
- [cmux client](cmux-client.md) — step 3 transport/authentication/topology, headless command and pending native validation.
- [cmux observation](cmux-observation.md) — step 4 subscription, atomic snapshots, topology reconciliation and replay/recovery; native validation pending.

- [Rune panel](rune-panel.md) — step 5 shell, observer wiring, search/stable navigation, configuration and outstanding native gates.

## Validation and evidence

- [Step-7 exercise](step7-exercise.md) — reproducible packaging/build evidence, explicit synthetic scenarios and remaining native gates.
- [Agent emission](agent-emission.md) — version-pinned native-emission research; no runtime-verified agents yet.

- [Native test results](macos-test-results-2026-12-06.md) — automated checks and user-confirmed native behavior.
- [Step-4 native checks](macos-step4-results-2026-12-06.md) — agent-run macOS tests, real read-only observation/reconnect, and pending interactive scenarios.
- [macOS validation matrix](macos-validation.md) — baseline results and outstanding later-delivery gates.
- [Rune baseline builds](rune-baseline-build.md) — isolated example builds, source delta and user checks. Temporary artifacts/logs under `target/` have been deleted; this file retains the historical procedure/results.
- [Sanitized fixtures](../crates/monk-cmux/tests/fixtures/README.md) — retained under their owning adapter crate for later regression tests.

## cmux contracts

- [Installed release/source mapping](cmux-0.65.2-source.md) — cmux 0.65.2 build 113, tag `v0.65.2.2`.
- [Stream backpressure limitation](cmux-stream-backpressure.md) — pinned-source bulk replay EOF mechanism and conservative recovery gate.
- [Password contract](cmux-password-contract.md) — authentication, peer checks and revocation semantics.
- [Initial source research](cmux-contract.md) — historical candidate findings; use the installed-build mapping and compatibility baseline for current decisions.

## Tools

Maintained probes, generators and verifiers live in `../scripts/`:

- `probe-cmux.py` — read-only external request/access check.
- `probe-cmux-password.py` — secure interactive authentication/revocation check.
- `capture-cmux-compat.py` — allowlisted synthetic-status capture.
- `cmux-status-fixtures.py`, `cmux-lifecycle-fixture.py` — user-run reports in a disposable terminal.
- `verify-cmux-compat.py` — verify retained status/lifecycle evidence.
- `package-macos.sh` — build a local ad-hoc-signed Monk app and adjacent allowlisted `build-evidence.json`.

Run tool commands from the repository root. See each script's help/docstring before
use; report generators clear status only in the explicitly chosen test terminal.
Never enter passwords through chat, command-line arguments or saved files.
