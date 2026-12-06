# Step 3 — cmux requests and topology

Implemented in `crates/monk-cmux`, against cmux **0.65.2 build 113**, source
`12023d89feb5425c766ba05e8d8e4cfc176e3991`. This uses the previous steps' live
fixtures and core boundary, not the older research candidate as a release pin.

## Run the read-only headless client

```sh
cargo run --locked -p monk-cmux --example inventory -- --socket /absolute/cmux.sock
# Or omit --socket for source-derived implicit discovery:
cargo run --locked -p monk-cmux --example inventory
```

Run independently of cmux (e.g. another terminal). The command prints only the
terminal count and UUID routes, never titles or whole responses. It performs no
focus, status injection, setting changes or shell commands. Choose Automation
mode manually in cmux for this smoke command. Password mode produces an actionable
`AuthenticationRequired` result; this command deliberately has no credential
arguments, environment inputs or prompt. Password API tests use fake servers;
the existing secure Python probe remains the native Password-mode validation tool.

## API and boundaries

- `SocketConfig::resolve`: an explicit absolute path is exclusive, including on
  failure. Without it, probe `~/.local/state/cmux` stable sockets and bounded
  stable/nightly/RC/staging/dev marker discovery, plus legacy `/tmp` sockets and
  markers from the pinned source. No `CMUX_SOCKET_PATH`, inherited capabilities,
  or shell environment is read. The caller supplies the real account home;
  the example gets it from the account database. Application Support is not
  probed. Stale missing targets are ignored; unsafe evidence fails closed.
  Distinct sockets are ambiguous, not arbitrarily ranked. Select an explicit
  path to resolve ambiguity. Filesystem discovery is synchronous and should run
  on a worker, not the UI thread.
- Socket paths must be owned Unix sockets, not final-component symlinks. Markers
  must be bounded, owned regular files, not group/world writable or symlinks;
  inode checks and nonblocking/no-follow opens constrain replacement races.
  Parent aliases remain allowed for macOS `/tmp`.
- `RequestConnection::connect`: verifies connected peer UID independently of
  filesystem ownership. Safe nix bindings provide macOS `getpeereid`; Linux uses
  peer credentials. Unsupported peer-identity platforms fail closed. These checks
  establish same-user ownership, **not executable identity**: unlike the native
  Python password probe, this API does not verify the cmux executable. Only use
  a trusted socket; same-user malicious-process resistance is not claimed.
- Requests have monotonic numeric IDs, typed results, strict response correlation,
  error-code classification and bounded newline framing (1 MiB default, 16 MiB
  configuration ceiling). Unknown fields are ignored. Legacy `ERROR:` denial
  lines are recognized before JSON decoding; arbitrary malformed replies are
  incompatible. Diagnostics contain fixed copy, never server text/paths/payloads.
- Each request has one total deadline, including writes and fragmented reads.
  One request is outstanding per socket. Deadline, cancellation, dropped request
  futures, malformed replies, oversize and transport loss close the socket. A
  late reply cannot be consumed by a later request. Framed authentication and
  application errors can leave the connection usable; no automatic password
  retries occur. Dropping the connection closes it.
- `Password` owns zeroizing in-memory storage with redacted Debug output, no
  persistence/serialization API. Encoded request buffers are also zeroized.
  This is not a guarantee of erasing all allocator/OS copies. Obtain passwords
  only through secure interactive input, never cmux settings, logs, environment,
  command-line arguments, saved files, or chat. `authenticate` invokes `auth.login`
  on **this socket only**. `capabilities(password, cancel)` attempts login once
  only after `auth_required`. A future stream connection must do this independently.
- Capabilities require protocol `cmux-socket`, version 2, and all four inventory/
  exact-focus methods. Do not require `events.stream` in that methods list: stream
  availability/protocol must be checked via its acknowledgement in step 4.
- `topology::enumerate` queries every window, every explicitly UUID-addressed
  workspace and every surface, excluding nonterminal types. Required fields,
  UUID routes, duplicate identities and contradictory routes fail the entire
  pass, never return a plausible empty view. Unknown optional fields are ignored.
  Aggregate bounds include nonterminals and empty parents: 256 windows, 4,096
  workspaces, 65,536 surfaces and 65,536 total inventory entries.
- `TerminalSurface::to_update` emits only `TopologyUpsert` for a caller-supplied
  runtime/boot, with **Unverified** incarnation. Inventory supplies neither boot
  nor terminal process generation. It cannot certify closure during a move,
  establish status coverage, or safely acknowledge a silent same-UUID respawn.
- `Error::health`, `Error::message` and `health_message` expose absent, denied,
  authentication-required/failed, incompatible, connecting and disconnected states
  with actionable fixed copy. Request connectivity is not live-stream health.

No background app worker, channel orchestration, subscription, atomic topology
reconciliation, retries/replay, or focus execution is introduced in this step.
Sequential topology is non-atomic: step 4 must subscribe first and reconcile it.
Quiet terminals remain unknown; no complete snapshot or text capability is inferred.

## Validation

```sh
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

Headless Unix tests cover fragmented/multibyte/coalesced framing, inclusive line
bounds, oversized requests/replies, malformed JSON/envelopes/required fields,
wrong request IDs, plain-text denial, EOF, timeouts, cancellation and future-drop
socket teardown; independent authentication on two sockets; multiple windows,
workspaces, shared panes, browser filtering, route validation, nil/duplicate IDs,
aggregate bounds, explicit-path isolation, marker safety and ambiguity. A scripted
server replays the sanitized live inventory fixture through the real transport.
These are fake-server regression passes, **not new native compatibility passes**.

### Native Rust-client validation — user-confirmed

After following the step-3 checklist, the user reported that every check passed
exactly as expected. This is user-observed evidence, not agent-executed native
validation; no new raw captures, exact counts, or environment/version manifest
were supplied. The intended baseline remains the pinned combination above.

| Check | Result |
| --- | --- |
| Native workspace tests, Clippy and formatting | PASS — user-confirmed |
| Explicit trusted socket, multiple windows/workspaces including inactive routes, terminal count and browser filtering | PASS — user-confirmed |
| Implicit discovery from an external terminal | PASS — user-confirmed |
| Missing explicit socket reports absent without fallback | PASS — user-confirmed |
| Restricted/default access from an external terminal reports denial | PASS — user-confirmed |
| Password mode without credentials reports authentication required | PASS — user-confirmed |

Step 3's headless real-client inventory/access smoke gate is user-confirmed.
This does not certify stream health or complete status coverage. Still pending:
Finder-launched packaged-app discovery/access once the app is wired to the adapter,
while native Rust Password login, bad-password, independent stream authentication,
observer reconciliation and revocation now pass through the development-only
`check_password` example below. See `macos-step4-results-2026-12-06.md` for the native
fixed-outcome evidence. Packaged-app validation remains separate.

### Interactive Rust Password-mode check

Manually select Password access in cmux, using a password you know. From an external
terminal, run `cargo run --locked -p monk-cmux --example check_password`. Never paste
credentials into chat or put them in environment variables/arguments. The example verifies
the socket peer's executable before prompting, then pins every later socket to that
kernel-reported PID before any credential can be sent. It uses the existing fail-closed
Python getpass input routine through an anonymous pipe; all actual socket operations are Rust.
It tests unauthenticated rejection, one deliberately wrong password, independent request/
stream authentication, heartbeat and the full observer. Follow its prompt to manually
restore Automation access, then press Enter to test revocation of the two old connections
and fresh unauthenticated Automation access. Only fixed diagnostic outcomes reach stdout;
the password prompt is on the controlling terminal and never echoed. The probe never changes
settings or retrieves stored credentials.
