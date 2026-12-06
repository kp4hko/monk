# Compatibility captures

`cmux-0.65.2-status.jsonl` is a projected live capture of user-emitted synthetic
reports on cmux 0.65.2 build 113. See its adjacent manifest for provenance,
checksum, lossy sanitization and outstanding source mapping. Verify it with
`python3 scripts/verify-cmux-compat.py` from the repository root.

`cmux-0.65.2-lifecycle.jsonl` captures prompt-triggered transient cleanup and
subsequent user-triggered focus dismissal. Verify with
`python3 scripts/verify-cmux-compat.py --scenario lifecycle`. Its adjacent manifest
records limitations: attached-terminal-process exit and Monk/RPC exact focus were
not tested.

`cmux-0.65.2-topology.json` contains projected capabilities and sequential
all-window inventory responses with consistent UUID-shaped pseudonyms; it is not
an atomic topology/status baseline.

`cmux-0.65.2-password.json` records boolean-only outcomes from the user-run secure
authentication probe: independent connections, one bad password, heartbeat and
revocation on the user's manual switch to Automation. No credentials/auth bodies
or raw errors are retained.

These fixtures do not establish recovery, respawn safety or Monk adapter behavior.
Do not treat source-contract examples as installed-build evidence.
See `docs/cmux-contract.md` for the recursive field allowlist.

Each reviewed fixture set must include a manifest recording:

- provenance (`live`, or explicitly `synthetic`), scenario and schema version;
- exact cmux release, build and matching source revision;
- OS version/architecture and manually selected access mode;
- request/stream ordering and whether it is bootstrap, replay or live;
- any sanitization-induced omissions or unsupported assumptions.

Capture capabilities, stream acknowledgement, window/workspace/surface topology,
root/child reports, empty and multi-chunk snapshots, and lifecycle (including moves
and empty/nonempty respawn). Preserve equality, ordering, root/null distinctions,
chunk boundaries and cross-frame ID joins with consistent pseudonyms. Include
quiet-surface and recovery cases. Never commit raw responses, passwords, auth
requests, socket paths, titles, cwd, initial commands, transcripts or ID mappings.

Sanitize by constructing new allowlisted objects, not by deleting a few known secret
keys. Review the projected output before sharing. Capture tools must not obtain
stored credentials or change cmux access settings.
