# cmux 0.65.2 (113): installed metadata and source pin

## Conclusion

The installed `/Applications/cmux.app` identifies itself as **0.65.2, build 113**, with **`CMUXCommit=12023d89f`**. Official GitHub evidence resolves that prefix to **`12023d89feb5425c766ba05e8d8e4cfc176e3991`**, the commit targeted by **`v0.65.2.2`**. That release's appcast explicitly advertises marketing version **0.65.2 / build 113**.

Use **`12023d89feb5425c766ba05e8d8e4cfc176e3991`** as the metadata-supported source research pin for this installation—not the original `v0.65.2` tag, and not the earlier candidate `426550de431b551e5ebd7159722e25b3f979bdad`.

This establishes a consistent metadata/release mapping, **not cryptographic proof that the installed executable was built from an unmodified checkout**. No release DMG was downloaded or compared, no binary reproducibility/signature attestation was performed, and no live API compatibility was tested. The terminal-incarnation safety gate remains unresolved at this release pin.

## Evidence and reproducibility

Only installed bundle metadata, official upstream GitHub API/raw source/release assets, and existing project documentation were inspected. No cmux executable was run; no socket, runtime, settings, credentials, user configuration, or passwords were queried or changed. Source downloads were placed in a temporary directory, not vendored into this repository.

### Installed metadata

Read `/Applications/cmux.app/Contents/Info.plist` using `/usr/libexec/PlistBuddy` and Python `plistlib` (selected metadata keys only):

```text
CFBundleIdentifier          com.cmuxterm.app
CFBundleShortVersionString  0.65.2
CFBundleVersion             113
CMUXCommit                  12023d89f
LSMinimumSystemVersion      14.0
```

Minimal read-only reproduction:

```sh
/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' /Applications/cmux.app/Contents/Info.plist
/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' /Applications/cmux.app/Contents/Info.plist
/usr/libexec/PlistBuddy -c 'Print :CMUXCommit' /Applications/cmux.app/Contents/Info.plist
```

### Official release/tag chain

| Evidence | Observed value |
| --- | --- |
| [Original release API](https://api.github.com/repos/manaflow-ai/cmux/releases/tags/v0.65.2) | Release ID `414419301`; published `2026-10-16T00:55:40Z`; `target_commitish: main` (not an exact source pin) |
| [Original tag ref](https://api.github.com/repos/manaflow-ai/cmux/git/ref/tags/v0.65.2) | Annotated tag object `bf2ef6296e4e2a828f2b135fb5386c783bb33e11` |
| [Original tag object](https://api.github.com/repos/manaflow-ai/cmux/git/tags/bf2ef6296e4e2a828f2b135fb5386c783bb33e11) | Commit `9d01f956c51cd895e10e7d56b6dd7b5f6fcce625`; tag verification reports unsigned |
| [Original release appcast](https://github.com/manaflow-ai/cmux/releases/download/v0.65.2/appcast.xml) | All three entries: `shortVersionString=0.65.2`, `version=111`—not installed build 113 |
| [Installed commit prefix lookup](https://api.github.com/repos/manaflow-ai/cmux/commits/12023d89f) | Full SHA `12023d89feb5425c766ba05e8d8e4cfc176e3991`; subject `Release v0.65.2.2: relay TLS uses the OS trust store` |
| [Build-113 release API](https://api.github.com/repos/manaflow-ai/cmux/releases/tags/v0.65.2.2) | Release ID `425504204`; published `2026-10-27T13:33:33Z` |
| [Build-113 tag ref](https://api.github.com/repos/manaflow-ai/cmux/git/ref/tags/v0.65.2.2) | Annotated tag object `245a19e007cb05ac4cce8b887d3271201d7cbf2f` |
| [Build-113 tag object](https://api.github.com/repos/manaflow-ai/cmux/git/tags/245a19e007cb05ac4cce8b887d3271201d7cbf2f) | Commit **`12023d89feb5425c766ba05e8d8e4cfc176e3991`** |
| [Build-113 release appcast](https://github.com/manaflow-ai/cmux/releases/download/v0.65.2.2/appcast.xml) | All three entries: `shortVersionString=0.65.2`, `version=113`; release-notes/enclosure URLs point to `v0.65.2.2` |

The build-113 commit message explicitly says:

> Re-cut of v0.65.2.1 with the iroh endpoint fix. MARKETING_VERSION stays
> 0.65.2; CURRENT_PROJECT_VERSION 112 -> 113 for Sparkle.

Its API patch changes `CURRENT_PROJECT_VERSION` from `112` to `113` in `cmux.xcodeproj/project.pbxproj`, retaining `MARKETING_VERSION = 0.65.2`. Thus the apparently conflicting marketing version and release tag are explained by upstream evidence, not guessed from version ordering. Tags/releases/assets can change; the full commit SHA is the source pin used below.

## Respawn/incarnation contract at build 113

All links in this section are pinned to `12023d89feb5425c766ba05e8d8e4cfc176e3991`.

1. **Logical identity survives replacement.** [`respawnTerminalSurface`, lines 11–149](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/Workspace%2BTerminalRespawn.swift#L11-L149) describes replacing the terminal process while preserving pane/tab identity. It calls cleanup with `origin: "terminal_respawn"` and **`publishSurfaceClosedEvent: false`** (lines 86–99), tears down the old surface, constructs a replacement using **the same `panelId`**, then calls **`adoptStableSurfaceId(oldPanel.stableSurfaceId)`** and rebinds the existing tab.
2. **Status removal is conditional.** [`discardClosedPanelLifecycleState`, lines 455–565](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/Workspace%2BPanelLifecycle.swift#L455-L565) guards surface-close publication with that boolean and calls `clearProgramStatusPanel`. [`clearProgramStatusPanel`, lines 106–122](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/Workspace%2BProgramStatus.swift#L106-L122) removes the store but returns before publishing unless `removedStore` exists and its records are nonempty. An empty/absent store therefore supplies **no `program_status.changed/removed` signal through this path**.
3. **`removed` is not a respawn discriminator.** [Move adoption, lines 72–85](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/Workspace%2BProgramStatus.swift#L72-L85) pairs source-workspace `removed` with destination-workspace `adopted`. Closure/detachment also uses this cleanup. Treating every `removed` as a new incarnation would conflate moves and replacement.
4. **Inspected RPC schemas expose routing, not a process generation.** [`surface.list`, lines 150–195](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator%2BSurface.swift#L150-L195) serializes surface/pane IDs, topology and terminal metadata, without an incarnation/generation field. [`surface.respawn` success, lines 480–489](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator%2BSurface.swift#L480-L489) returns workspace/surface/window IDs and refs plus type—no generation. A caller knowing its own successful respawn is not a replacement notification for an independent observer.
5. **Status snapshots do not repair identity or quiet startup.** [Serializer, lines 5–96](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/CmuxEventPublishing.swift#L5-L96) emits 32-record chunks with a fresh `snapshot_id` per snapshot, not per process. Records expose only `id`, `state`, `kind`, `progress`, `updated_seq`; no generation or OSC text. [Pinned event documentation, lines 343–374](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/docs/events.md#L343-L374) confirms there is no dedicated program-status snapshot query.

**Consequence:** `(boot_id, surface UUID, record ID)` cannot establish terminal-process incarnation from this inspected contract. A silent same-UUID respawn can occur after status becomes empty while an external client still retains acknowledgements. A later same-ID record must not inherit those acknowledgements. Inventory refresh, stable surface ID, event sequence and snapshot UUID do not supply the missing generation.

This is a source-supported limitation of the inspected local replacement path and public schemas, **not proof that no incidental event ever occurs**, nor an exhaustive audit of every API. The function separately routes SSH-owned surfaces through `respawnSSHTuiSurface`; remote/cloud/PTY replacement behavior was not established here. Internal session-generation bookkeeping is not, by itself, a public terminal-incarnation contract.

## Comparison with the earlier candidate

Fetched the same six files from the original tag commit, build-113 pin and candidate `426550de431b551e5ebd7159722e25b3f979bdad`; compared raw bytes and inspected the changed files' unified diffs. No whole-repository equivalence is claimed.

| File | Original tag vs build 113 | Build 113 vs candidate |
| --- | --- | --- |
| `Sources/Workspace+TerminalRespawn.swift` | Identical | Candidate adds `stableSurfaceId: oldPanel.stableSurfaceId` to the ordinary `TerminalPanel` initializer; both still adopt the stable ID afterward |
| `Sources/Workspace+PanelLifecycle.swift` | Identical | Identical |
| `Sources/Workspace+ProgramStatus.swift` | Identical | Candidate adds `noteProgramStatusIdle(...)` for the agent-chat registry; no change to the nonempty-store removal guard |
| `Sources/CmuxEventPublishing.swift` | Identical | Identical |
| `docs/events.md` | Identical | Identical |
| `Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/Surface/ControlCommandCoordinator+Surface.swift` | Identical | Candidate adds browser-profile creation parameters/errors and a browser-REPL close denial; inspected list and respawn response schemas are unchanged |

Candidate files can be reviewed at the [candidate commit](https://github.com/manaflow-ai/cmux/tree/426550de431b551e5ebd7159722e25b3f979bdad). The earlier [cmux-contract.md](cmux-contract.md) remains candidate research; this note provides the installed-build mapping and targeted release-pin verification, not blanket validation of that document's other claims.

**Result:** the candidate's constructor difference does not fix the missing observable incarnation contract. The same close-event suppression, conditional status removal, reused routing identity and lack of an exposed generation remain at build 113. Keep replacement-safe persistent acknowledgements unsupported pending an upstream observable generation/unconditional replacement contract and native validation. A limited live preview must also retain unknown status for quiet pre-existing surfaces. No runtime tests or compatibility gates were passed by this research.
