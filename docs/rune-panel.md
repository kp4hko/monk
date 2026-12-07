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

Step 6 now dispatches click, Return and numbered actions using the frozen
identity, resolved again against the observer registry and fresh all-window
inventory. After two failed user foreground tests, the panel now remains visible
until native cooperative activation is submitted (or cmux's own activation dismisses
it), rather than hiding before dispatch. Completion never reopens the panel.
Failures are retained for the next explicit opening. No acknowledgement is sent.
See [exact-surface focus](cmux-focus.md). Native input handoff remains unvalidated;
previous step-5 passes exercised the former not-implemented gate, not this code.

## Behavior

- Main-thread-owned menu-bar item with three rounded count chips, left to right:
  yellow `need you`, green `working`, grey `no status / unknown`. Counts match the
  panel summary, including zero, and chips widen for multiple digits. No M icon
  or separate count title. Non-template RGBA artwork retains semantic colors,
  with 18-point logical height and explicit 1×/2× representations. The hover
  tooltip is status-only: `Monk — Connected` (or the other short connection state).
  The accessibility label retains exact counts and connection/coverage diagnostics.
  Initial zero counts do not establish coverage; the tooltip says Connecting.
  Explicit Open/Retry/Quit. Accessory, windowless, keep-running Rune lifecycle;
  retained launcher-panel window. Clicking the menu-bar chips toggles the panel:
  open when hidden, dismiss when already open (clearing password entry and tray
  highlight through the normal dismissal path). Open Monk and the global shortcut
  remain explicit reveal actions. Escape/focus loss hide it. Native validation
  must include repeated icon clicks and focus-loss ordering without reopening.
- 420-point panel with content-fitted height, capped at 620 points (or the
  display's available work-area height if smaller). Rune's `fit_content_height`
  follows the natural root height as search/results/messages change; only the
  middle contents viewport shrinks and scrolls at the cap, leaving search and
  footer controls outside the scroll area. The scroll viewport uses its natural
  content basis with shrinking enabled, not `grow()` (whose zero flex basis
  collapses it inside an auto-height root). The height budget is sampled from the
  display, not the current fitted viewport, so a short panel can grow again.
  Tray activation samples current `Tray::rect()` and display work areas. Physical top-down pixels
  are clamped, then converted to display-local logical coordinates for Rune
  `OverlayPlacement::Rect`. Global origins are not scaled or flipped again.
- **Display policy:** anchor to the tray's uniquely identified display. If geometry
  is absent/ambiguous, use the primary display explicitly, not the pointer or a
  supposed keyboard-active display. This same policy applies to the shortcut.
  Rune's mixed-scale physical rectangles can overlap; in that case we decline to
  guess a tray display and use the primary display. No placement notice is shown.
  Mixed-scale/Spaces behavior
  is an outstanding native test, not a claimed active-display implementation.
- Ctrl+Alt+Cmd+K opens and focuses search. Registration errors appear in the panel,
  tray accessibility label and stderr; the tray remains available.
- Case-insensitive label search (terminal/workspace/window); arrows enter navigate
  mode, Return activates selection, digits 1–9 in navigate mode / Cmd+1–9 from
  search target stable identities. Tab toggles search. Digits typed while search
  owns input remain searchable text. Click selects and invokes the same action.
- Opening freezes target order. Live status/details update without reassigning
  numbers or admitting new arrivals. Confirmed closure leaves an unavailable row,
  even if an equal key reappears during that opening. Changed search or a new
  opening deliberately rebuilds ordering. A reconnect/boot reset can invalidate
  existing targets; no index or label is used to substitute another terminal.
- Compact panel: `Monk — Connected`, unchanged search, yellow `need you`, green
  `working`, and grey `no status / unknown` (unknown + stale + confirmed empty).
  Source lines show runtime and health only. Session rows show number,
  workspace/terminal, category-colored status (not a category label), and known
  percentage inline. Unknown progress and the separate selected-progress line
  are omitted. Stale rows retain a short last-known marker.
- Selection uses the system accent color at 30% opacity. Hovering a session opens
  Rune's native macOS help tooltip with its identity, coverage, health, child
  counts, focus/acknowledgement safety flags, and full record diagnostics.
  No persistent details, preview warning, or placement footer is displayed.
  Missing progress is still unknown, not 0%; source sequence is not elapsed time.
  No acknowledgement action is installed. Native tooltip sizing/long-record
  readability, status contrast and live accent updates need macOS validation;
  Linux tests cover the headless formatting only.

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
   lifetime and updating tray count chips; inspect 0, single/multiple-digit
   counts, 1×/Retina rendering, and legibility on light/dark menu bars and while
   highlighted. These native appearance checks remain outstanding. Quit leaves
   cmux unchanged.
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
   Verify primary-display fallback, including tray-geometry ambiguity (no visible
   placement notice).
6. VoiceOver tray label, search/password labels, source health, records, unavailable
   rows, selected row, Retry and Quit. UI clipping/contrast/keyboard focus must be
   inspected on the actual 420-point native panel. Check short/empty results
   shrink the window, long results stop at 620 points and scroll, clearing search
   can grow it again, and password/error rows participate in fitting. Repeat on a
   small display to verify the lower work-area cap. Native content-fit geometry
   tests are included in `macos.rs` but are not run by the Linux workspace suite.

Desktop validation and step-6 foreground input handoff remain open gates.
