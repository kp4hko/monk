# Step 5 — Rune shell and panel

## Implementation and evidence boundary

The step-2 core projection and step-4 observation worker now feed the native
Rune shell. This is **not yet a complete native step-5 acceptance pass**.
Linux workspace tests/Clippy cover the panel model, ordered worker delivery and
physical placement math. After the macOS-only Clippy fixes, the user reports
native build/automated tests, packaged launch, tray/shortcut/search/navigation,
dismissal and lifetime checks pass. See `macos-validation.md` for the precise
user-reported scope and remaining cases. A prior Linux Rune API-check attempt
was killed compiling upstream Rune; it is not evidence against the later native
report. Environment details and native command logs are still outstanding.

Exact-surface execution belongs to step 6: click, Return and numbered actions
currently revalidate the frozen identity and explicitly say focus is not yet
implemented. They do not call cmux, acknowledge records, claim focus success, or
hide the panel. Native input handoff cannot pass until step 6 is implemented.

## Behavior

- Main-thread-owned native template tray, count/title, tooltip/accessibility label,
  explicit Open/Retry/Quit. Accessory, windowless, keep-running Rune lifecycle;
  retained launcher-panel window. Escape/focus loss hide it.
- 420-point panel, up to 620 points high, scrollable content. Tray activation
  samples current `Tray::rect()` and display work areas. Physical top-down pixels
  are clamped, then converted to display-local logical coordinates for Rune
  `OverlayPlacement::Rect`. Global origins are not scaled or flipped again.
- **Display policy:** anchor to the tray's uniquely identified display. If geometry
  is absent/ambiguous, use the primary display explicitly, not the pointer or a
  supposed keyboard-active display. This same policy applies to the shortcut.
  Rune's mixed-scale physical rectangles can overlap; in that case we decline to
  guess a tray display and show the fallback notice. Mixed-scale/Spaces behavior
  is an outstanding native test, not a claimed active-display implementation.
- Ctrl+Alt+Cmd+K opens and focuses search. Registration errors appear in the panel,
  tray tooltip/accessibility label and stderr; the tray remains available.
- Case-insensitive label search (terminal/workspace/window); arrows enter navigate
  mode, Return activates selection, digits 1–9 in navigate mode / Cmd+1–9 from
  search target stable identities. Tab toggles search. Digits typed while search
  owns input remain searchable text. Click selects and invokes the same action.
- Opening freezes target order. Live status/details update without reassigning
  numbers or admitting new arrivals. Confirmed closure leaves an unavailable row,
  even if an equal key reappears during that opening. Changed search or a new
  opening deliberately rebuilds ordering. A reconnect/boot reset can invalidate
  existing targets; no index or label is used to substitute another terminal.
- Preview notice, known attention/working counts, unknown/stale counts, confirmed
  empty count, per-source health/coverage/capabilities and record/child details.
  Missing progress is unknown, not 0%; source sequence is not elapsed time.
  Stock cmux's unverified incarnation/focus safety and absent reported text are
  visible. No acknowledgement action is installed.

## Configuration and authentication

Optional `~/.config/monk/config.json`, resolved using the real account home, not
shell variables, works the same for Finder and terminal launches:

```json
{
  "shortcut": "ctrl+alt+cmd+k",
  "socket": "/absolute/path/to/cmux.sock"
}
```

Omit `socket` for the step-3 validated discovery policy. An explicit path is
exclusive. Configuration is size-bounded and rejects unknown fields, including
passwords. Restart Monk after editing it. No cmux settings are changed/read.
Missing, denied, authentication-required/failed, incompatible, connecting and
disconnected states have actionable copy. Ambiguous discovery asks for an
explicit socket. Retry performs discovery anew and intentionally resets in-memory
observation/cursor knowledge; automatic reconnect remains inside the existing
observer and preserves its conservative replay rules.

In Password mode, the panel offers a secure Rune field. Return submits to a
bounded command queue and restarts observation using that in-memory password for
both connections. The field is cleared after submission/dismissal; the worker's
zeroizing Password is retained only until replaced or Monk exits. No credential
arguments, environment variables, preference scraping or plaintext storage.
Native secure-entry/VoiceOver behavior still needs validation.

## Worker boundary

A background Tokio thread owns discovery/socket I/O; no Rune/native object crosses
the boundary. The observer reduces every transition before sending ordered states
on a 32-entry bounded channel. A 150 ms main-thread Rune timer runs even hidden,
draining up to 64 observations in order per poll; only rendering is coalesced.
Closure transitions therefore cannot disappear behind a final snapshot. Observer
backpressure/loss rules remain in force. Failure without a boot does not erase
last-known records; health invalidates their currentness. Quit cancels I/O, closes
the receiver and joins the worker, without modifying cmux sessions.

## Validation still required on macOS

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
./scripts/package-macos.sh
# Open the fresh path printed by the packaging script, independently of cmux.
```

Record results in `macos-validation.md` with the environment/dirty revision:

1. Finder launch, implicit and explicit discovery; no Dock icon, closed-panel
   lifetime and updating tray counts; Quit leaves cmux unchanged.
2. Tray click, shortcut, focused search, Escape, click-outside dismissal, repeat
   reveal without flashes; registration conflict visible without losing tray.
3. Search/arrow/digit/Return/click paths, identical labels, frozen ordering during
   live updates, arrival, closure, move and boot reset. Activation must currently
   report the step-6 gate, not claim success.
4. Unknown versus confirmed empty, blocked child under idle root, stale status on
   disconnect, recovery/gap, absent/denied/Password-required/bad-password states;
   password entry on both sockets and no credential in logs/config.
5. Tray-relative positioning on Retina and mixed-scale monitors, negative origins,
   menu-bar/Dock placements, small work areas, changing displays, Spaces/fullscreen.
   Verify the explicit primary-display fallback, including tray-geometry ambiguity.
6. VoiceOver tray label, search/password labels, source health, records, unavailable
   rows, selected row, Retry and Quit. UI clipping/contrast/keyboard focus must be
   inspected on the actual 420-point native panel.

Desktop validation and step-6 foreground input handoff remain open gates.
