# Pinned cmux stream backpressure limitation

Pin: cmux 0.65.2 build 113, source `12023d89feb5425c766ba05e8d8e4cfc176e3991`.
This limits replay continuity under backpressure, not the availability of the partial
live preview. No upstream code or installed application was modified.

## Native observations

After a deliberately paused standalone Monk observer resumed, bulk same-boot replay
repeatedly ended with transport EOF before a coherent prefix could commit. A separate
read-only native worker reproducer using cursor 5459 consumed roughly 500–900 events
before EOF on individual attempts, leaving the committed cursor unchanged. Fast Python
frame draining could consume the same retained history. These are native observations,
not proof of the server's failing errno.

The deliberately non-reading Python probe stopped after two buffered heartbeats before
reaching events; that probe was inconclusive and **does not establish a native
`slow_consumer` error-frame pass**. A later corrected live-only probe drained through
heartbeats and buffered data until actual EOF: nine frames, approximately 8,310 decoded
bytes, after a 2,048-report live burst. A parallel fast capture saw 2,054 target status events
and reached its sentinel. No explicit `slow_consumer` frame was received. Do not equate
transport EOF with that explicit error, or infer the server's pending queue size from EOF.

## Pinned source mechanism

- [`TerminalController.swift:2430–2436`](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/TerminalController.swift#L2430-L2436)
  creates the async socket reader/writer, whose initialization sets nonblocking mode.
- [`TerminalController.swift:2625–2641`](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/TerminalController.swift#L2625-L2641)
  bridges directly to synchronous `handleEventsStreamRequest` without first restoring
  blocking mode or cancelling the async sources.
- [`CmuxEventStream.swift:64–74,149–153`](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/CmuxEventStream.swift#L64-L74)
  writes acknowledgement/replay via synchronous `transport.writeAll`; a failed write
  ends the stream.
- [`SocketTransport+IO.swift:12–30`](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Transport/SocketTransport%2BIO.swift#L12-L30)
  retries partial writes and EINTR, but returns false on EAGAIN/EWOULDBLOCK.
- [`TerminalController.swift:2453–2456`](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/TerminalController.swift#L2453-L2456)
  subsequently cancels sources and shuts down/closes the descriptor.

Thus send-buffer backpressure on this nonblocking legacy bridge has a concrete
source-supported immediate-EOF mechanism. Runtime syscall instrumentation was not used;
the exact errno of the observed EOFs is not claimed.

## Monk's conservative handling

Ordinary same-boot interruption still retries from the committed prefix, rebuilding
unfinished snapshots. If **three consecutive disconnects interrupt advertised replay
without advancing that prefix**, the worker classifies local synchronization loss.
The next acknowledgement discards unsafe replay as baseline evidence and moves to its
high-water with stale/unknown coverage. It refreshes topology and waits for complete
subsequent snapshots. Numeric cursor advancement alone never repairs coverage.
Applied-prefix progress or a non-replay failure resets the stall count. The existing
bounded reconnect backoff remains in effect.

The native bulk-replay reproducer now recovers to connected, reconciled, unknown status
instead of looping. A second native run with the input queue deliberately limited to one
frame observed two local overflow failures and recovered conservatively. This is native
real-traffic evidence with an intentionally lowered bound, not a claim that the default
64-frame queue naturally overflowed. Both paths have deterministic worker regressions.
A final continuous native run then waited in unknown coverage after local overflow; a
user-emitted uniquely marked idle report established a complete current baseline and
passed the recovery assertion before normal test cancellation.

Small replay interruption checks at all 0–8 chunk boundaries already passed. Those passes
do not certify arbitrary bulk replay continuity. Explicit server slow-consumer signaling
remains a native acceptance gap after the executed EOF-producing overload check. Its
conservative invalidation path is covered end-to-end with a fake Unix server, including
known-to-stale degradation, ignored unsafe replay and complete fresh-baseline recovery.
All step-4 deterministic exit tests pass; the full native matrix is not all green. A
reproducible genuine error frame is required to pass that signaling gate. An upstream
fix/new build requires a new compatibility pin and validation.
