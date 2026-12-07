# Target-agent OSC 7501 emission — step 7 research

Research date: **2026-12-07 (UTC)**. **Documentation/source inspection only; no agent execution.**

## Scope and classification

Read [DESIGN.md](DESIGN.md), [the spike plan, step 7](PLAN-01-RUST-RUNE-CMUX-SPIKE.md#7-package-exercise-and-record-results), [macOS validation](macos-validation.md#target-agent-emission-investigation), the root README, and [the cmux source pin](cmux-0.65.2-source.md). These require native emission without hooks, configuration edits, or wrappers, but **do not enumerate target agents**. This report therefore proposes a bounded initial investigation set, not a previously agreed support matrix:

- Claude Code and Codex: named in the design's linked protocol motivation.
- OpenCode and oh-my-pi: represented by cmux's linked agent-integration documentation; investigate the underlying programs separately from add-ons.
- Pi: a separate upstream program, not interchangeable with oh-my-pi.
- Copilot CLI: named in cmux's notification-hook documentation.
- Antigravity (`agy`), Grok Build (`grok`), and Muse (`muse`): commands wrapped by the pinned cmux shell integration.
- Gemini CLI and Cursor CLI: comparison candidates from the public adoption tracker, not explicit Monk requirements.

Rex, cmux, and Herdr Core are collectors/adapters, not agent emitters. Orca and T3 Code are later runtime-API candidates in the design; their status APIs do not prove that hosted agents emit OSC 7501. This is not an ecosystem-wide survey.

Classification used here:

- **Verified native:** actual execution of an identified stock agent build, with agent-originated OSC 7501 reports observed and hooks/wrappers excluded. **None in this investigation.** Source inspection alone does not earn this label.
- **Documented untested:** upstream documentation/release notes or pinned source describe emission in the agent itself; runtime behavior and the no-configuration-change path remain untested. Explicitly identified third-party-only documentation is weaker evidence.
- **No evidence:** no adequate evidence of stock native emission established in the bounded sources inspected. This means unknown, **not proven unsupported**. A proposed implementation is not a shipped implementation.

All versions below are researched releases/revisions, **not locally installed or tested versions**. A release carrying a feature is not a guarantee about every subsequent release, launch mode, terminal, or intermediary.

## Findings

| Program / researched version | Classification | Evidence and limitations |
| --- | --- | --- |
| **Claude Code 2.1.295**, tag `v2.1.295` | **Documented untested** | [Tagged upstream changelog][claude] explicitly adds “Program Status Protocol (OSC 7501) support” so terminals can show working, waiting, or done. This is an agent feature, not the cmux hook recipe. The entry does not establish exact state/kind coverage, probe behavior, flags, child records, or headless behavior. No public implementation was inspected here; no claim that all five states work. |
| **Codex CLI 0.163.0**, `rust-v0.163.0`, commit `83086188ae0614bd882818ff1aa23f3194962012` | **Documented untested**, with pinned native emitter source | [Release][codex-release] includes PR #52725; [emitter][codex-source] writes `ESC ] 7501 ; state=…:app=codex ESC \\` to stdout when stdout is a terminal, without requiring an OSC support reply. This revision's enum has **idle, working, blocked only**, plus clear. No `kind`, progress, message, title, child ID, done, or error is encoded. Separate iTerm2 OSC 21337 details are not OSC 7501 fields. The [PR's lifecycle wiring][codex-pr] refreshes from the TUI and clears around terminal handoffs/exit. No assertion about `codex exec` or later versions. |
| **OpenCode 2, v2.2.0**, commit `1097e2668b1e08ad63bdf0b1c4860b9bc01e420c` | **Documented untested**, with pinned agent reporting source | [Release][opencode-release] identifies the revision; [TUI source][opencode-source] calls the renderer's `setProgramStatus` for a root summary and per-pending-session records, with `app=opencode`. It computes idle/working/blocked, blocked kinds, optional titles/messages, and clears missing children/root on cleanup. **No done/error in this module.** This is built-in TUI code, not an installed cmux plugin. Renderer negotiation, actual wire writes and full call-path behavior were not traced or executed; do not infer universal default emission from this module alone. |
| **OpenCode 1 / `opencode-ai`** (no exact 1.x build inspected) | **No evidence** | The [adoption tracker][tracker] explicitly distinguishes OpenCode 2 from 1. No primary 1.x release/source evidence was established here. OpenCode 2 evidence must not be assigned to an arbitrary `opencode` executable, nor does oh-my-opencode integration prove native output. |
| **Pi v1.1.0**, revision `abe508e1b89912adde45528136c3221eb69acdd7` | **Documented untested** | [Tagged changelog][pi-changelog] adds OSC 7501; [revision-pinned terminal docs][pi-docs] describe working for run/compaction, blocked for dialog/login, done for a finished run, error for an unretried failure, and idle at startup/cancellation. Reports normally require the terminal's support-query reply; docs expose `PI_PROGRAM_STATUS=1` to force and `=0` to disable. The default probe path, not forcing an environment override, is the candidate for Monk's no-config requirement. Docs say tmux/screen do not forward reports at this revision. No local Pi session, including the research harness, is treated as emission evidence. |
| **oh-my-pi / omp v18.8.7**, commit `f261ed9faf16b61880b544f599876bface4ded0d` | **Documented untested** | [Upstream release][omp] explicitly adds OSC 7501 reporting for working, answer/approval waits, done and failure, and says `terminal.programStatus` turns it off. This is a feature of this fork's agent, not proof about upstream Pi or cmux's integration. Settings defaults, probe behavior and lifecycle paths were not independently inspected. |
| **Antigravity CLI 1.4.0**, commit `e8a400403c82b7eb27a333784dc3c37985aa622e` | **Documented untested** | [Upstream release][agy] explicitly adds OSC 7501 for working, input waits, done and failure, with support detection first. `AGY_CLI_OSC7501=off/on` disables/forces it; `AGY_CLI_OSC7501_MESSAGES=brief` suppresses details. Release documentation supports a default detection path without installing hooks. Neither detection timing nor field coverage was tested. Do not confuse the CLI with the IDE or cmux's `agy` wrapper. |
| **GitHub Copilot CLI 1.0.106**, tag `v1.0.106`, release-linked commit `e1928292498bd60d8b8730381ed3818e82453711` | **Documented untested** (protocol attribution partly secondary) | [Upstream release][copilot] says the interactive CLI reports program status to supporting terminals, including attention. It does **not name OSC 7501** in that entry. [Zellij's integration docs][zellij] explicitly list OSC 7501 from 1.0.106. Together these document a candidate; emitter source, exact fields, detection and opt-out behavior remain unverified. cmux's Copilot hook examples are unrelated evidence. |
| **Grok Build 1.0.52** (tracker's claimed first version; no revision established) | **Documented untested — third-party only** | [Tracker][tracker] says shipped in 1.0.52 on October 11. Its linked upstream [build changelog][grok] returned **HTTP 403** during this investigation. Thus this version/default-emission claim was not corroborated against primary release text or source. Not a verified native result; cmux's bundled `grok` wrapper cannot supply the missing evidence. |
| **Gemini CLI**, proposed PR #29918 head `881f7644a2bbacfe504d2752d210e5b71c7f0da3` (not a release) | **No evidence of released native support established** | [Upstream PR API][gemini] reports `state=closed`, `merged=false`, `merged_at=null`, closed 2026-11-08. Its body proposes interactive-TTY reports, but that is evidence of an attempt, not shipped behavior. No release containing a replacement implementation was established. No inference about all Gemini versions from this one closed PR. |
| **Cursor CLI** (no exact build established) | **No evidence** | [Tracker][tracker] reports no implementation/changelog mention, checked October 28. No primary emitter source or release claim was established in this investigation. This is a dated secondary lead, not a negative runtime test or a claim about Cursor IDE. |
| **Muse (`muse`)** (no exact agent build established) | **No evidence** | The inspected cmux source establishes a wrapper command, not stock agent emission. No upstream native emitter/release evidence was established in the bounded research. Identity/version and native capability remain open. |

## Attribution: cmux integration is not native agent output

The existing local compatibility research pins cmux **0.65.2 build 113** to source commit **`12023d89feb5425c766ba05e8d8e4cfc176e3991`**. That is a collector/source research baseline, not a tested agent matrix. At that exact revision:

- [Zsh integration, lines 558–599][cmux-zsh] installs shell functions/shims for `claude`, `agy`, `grok`, and `muse`, directing them to bundled executables. [Bash integration][cmux-bash] has corresponding installation logic (lines 514–563). The function named `claude` need not be the vendor's binary. These files were downloaded as text and inspected, **not sourced**.
- The current [notification documentation][cmux-notifications] explicitly configures Claude hooks calling `cmux notify`, and Copilot hooks calling `cmux notify` / `cmux set-status`. It also documents OSC 777 and OSC 99. None of those is native agent OSC 7501 evidence. This page is live documentation, not pinned to build 113.
- The [protocol announcement][motivation] says early Claude/Codex implementations were proofs of concept “via either plugins or forks.” That October 6 statement alone cannot establish stock release support. Later release/source references above are separate evidence.

Even an observed `program_status.changed` event identifies a terminal's parsed records, not the writer process. A hook or wrapper could print the same bytes. Sidebar badges, notifications, automatic integration, or a terminal supporting OSC 7501 are therefore insufficient attribution. We did not inspect every bundled wrapper and do not claim that they all emit (or never emit) OSC 7501 themselves.

## Method, evidence quality and limits

1. Searched repo requirements and references for a target list; none was explicit. Used the motivation, cmux integration docs/source, and a public adoption tracker to choose candidates and locate primary references.
2. Fetched official tagged changelogs, release pages, raw pinned source, and GitHub API metadata. Recursive tree queries for OpenCode v2.2.0, Pi v1.1.0 and the cmux pin returned `truncated=false`; they located source paths and revisions, **not an exhaustive semantic audit**. Inspected Codex's pinned emitter and implementation PR, OpenCode's reporting module, and Pi's pinned reporting documentation. No upstream tests were run.
3. Used [Are we OSC 7501 yet?][tracker] only as a secondary index/claim where marked. Its entries have older per-entry check dates; some claims are stale: for example, it describes Gemini PR #29918 as open, while the fetched upstream API says closed/unmerged. It lists OpenCode v2.2.0 as first shipped, whereas [Zellij docs][zellij] list 2.1.0. This report establishes reporting source in **2.2.0**, not the earliest OpenCode version. Also prefer the pinned Codex 0.163.0 three-state source over broad third-party descriptions of five states.
4. Release links/tag refs may change; full commit links are preferred for code. Pi's revision was resolved through the tree API; other full SHAs above came from release-linked commit URLs. A source revision is not binary provenance or proof that a distributed executable contains unchanged source. Missing exact revisions/builds are called out rather than guessed.
5. No agents were installed, launched (even for `--version`), prompted, authenticated, or queried. No user agent configuration/transcripts, shell startup files, cmux sockets, or live sessions were read or changed. Only repository docs and public web/source material were inspected; temporary source text was kept outside the repo. No runtime, macOS, SSH, tmux/screen, terminal negotiation, end-to-end Monk compatibility, or conformance claims result from this work.

**Conclusion:** there are credible native-emission candidates, but **zero execution-verified native agents in this report**. Start future validation with pinned Claude Code, Codex, and Pi builds; retain the state-coverage caveats. Missing emission is not permission to add a compatibility layer. This document records the research portion of step 7, not completion of packaging/native acceptance tests. The older “Not investigated” placeholder in `macos-validation.md` is not updated here because this task changes only this file.

## Future execution gate — not performed

With explicit user consent, in a disposable terminal and non-sensitive project:

- Record exact executable identity/version, distribution and digest, macOS/collector build, and the complete terminal path. Resolve aliases, shell functions, PATH shims and bundled wrappers before attribution; use the stock executable directly without editing persistent config. If wrapper/hook exclusion cannot be established, leave the result unverified.
- Exercise the unchanged/default configuration first. Record relevant reporting opt-outs without disclosing secrets. Any forced reporting flag/environment setting is a **separate opt-in test**, not a pass for the no-config path.
- Observe probe/reply ordering and sanitized agent-originated OSC 7501 records during startup, work, permission/question/auth waits where available, completion, failure, cancellation, child work and exit. Capture only structured protocol evidence, not transcript/scrollback or private OSC messages. A PTY capture harness, if used for research, must be disclosed and is not part of Monk or evidence of normal-launch end-to-end operation.
- Independently verify parsed collector events and Monk presentation in a normally launched session. Synthetic reports test the collector/Monk, not agent emission. Distinguish missing states, suppressed probes, filtering intermediaries and failed execution from proven absence of implementation. No feature reply should be synthesized by Monk.
- Promote only the executed build/path/cases to **verified native**, with evidence provenance and explicit unrun cases. Native emission still does not fix stock cmux's incomplete startup discovery or prove exact-surface navigation.

## Source references

All web references accessed/attempted 2026-12-07; live pages are not immutable snapshots.

[claude]: https://github.com/anthropics/claude-code/blob/v2.1.295/CHANGELOG.md
[codex-release]: https://github.com/openai/codex/releases/tag/rust-v0.163.0
[codex-source]: https://github.com/openai/codex/blob/83086188ae0614bd882818ff1aa23f3194962012/codex-rs/tui/src/terminal_program_status.rs
[codex-pr]: https://api.github.com/repos/openai/codex/pulls/52725/files
[opencode-release]: https://github.com/anomalyco/opencode/releases/tag/v2.2.0
[opencode-source]: https://github.com/anomalyco/opencode/blob/1097e2668b1e08ad63bdf0b1c4860b9bc01e420c/packages/tui/src/context/program-status.ts
[pi-changelog]: https://github.com/earendil-works/pi/blob/v1.1.0/packages/coding-agent/CHANGELOG.md
[pi-docs]: https://github.com/earendil-works/pi/blob/abe508e1b89912adde45528136c3221eb69acdd7/packages/coding-agent/docs/terminal-setup.md#program-status
[omp]: https://github.com/can1357/oh-my-pi/releases/tag/v18.8.7
[agy]: https://github.com/google-antigravity/antigravity-cli/releases/tag/1.4.0
[copilot]: https://github.com/github/copilot-cli/releases/tag/v1.0.106
[grok]: https://x.ai/changelog/build
[gemini]: https://api.github.com/repos/google-gemini/gemini-cli/pulls/29918
[tracker]: https://areweosc7501yet.com/
[zellij]: https://zellij.dev/documentation/inbox-integrations.html
[cmux-zsh]: https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Resources/shell-integration/cmux-zsh-integration.zsh#L558-L599
[cmux-bash]: https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Resources/shell-integration/cmux-bash-integration.bash#L514-L563
[cmux-notifications]: https://cmux.com/docs/notifications
[motivation]: https://mitchellh.com/writing/program-status-osc7501
