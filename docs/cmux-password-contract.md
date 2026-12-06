# Password-mode probe contract — cmux 0.65.2 build 113

Source pin: `12023d89feb5425c766ba05e8d8e4cfc176e3991`, tag `v0.65.2.2`.
See [release mapping](cmux-0.65.2-source.md). This is source evidence, not a live authentication pass.

## Wire contract

The method is **`auth.login`**, not `socket.auth.login`:

```json
{"id":"login","method":"auth.login","params":{"password":"<entered locally, never logged>"}}
```

Requests and responses are newline-terminated JSON. Authentication is connection-local: independently authenticate the request connection and the connection later taken over by `events.stream`. Password mode also requires a same-UID peer. No username or challenge is required.

Allowlisted outcomes:

| Condition | Result |
| --- | --- |
| Protected request before login | `ok=false`, `error.code=auth_required` |
| Wrong password | `ok=false`, `error.code=auth_failed` |
| Missing/non-string password | `invalid_params` |
| Password mode without configured password | `auth_unconfigured` |
| Correct password | `ok=true`, `result.authenticated=true` |

Outside Password mode, `auth.login` may return `authenticated=true, required=false` **without verifying a password**. Thus success alone is not evidence: require initial `auth_required` on both connections, and verify authenticated `system.capabilities.access_mode=password`.

Default-policy denial may instead be a localized plain-text line followed by close. Never log the entire line or arbitrary JSON errors. `auth.status` is account authentication, not socket authentication.

## Revocation

Mode changes, effective password changes while in Password mode, or stopping the listener rotate the authorization generation. A stream checks authorization before ack/replay/live/heartbeats; a revocation wake-up path ends the stream without a dedicated password-revoked frame. EOF/disconnect is therefore expected, but does not independently prove its cause. Rewriting the same password need not rotate generation. No time-based password TTL was found; the 15-second stream heartbeat is not a TTL.

The native test should correlate EOF/failure on both already-authenticated connections with a user-confirmed mode change, then verify a fresh Automation connection. Do not send further commands on a socket taken over by `events.stream`. Do not automatically retry passwords or change settings.

## Credential handling

A probe must obtain the password solely via interactive `getpass` with terminal echo disabled; fail closed if secure input is unavailable. Never accept passwords via chat, command-line args, environment, settings files, Keychain, clipboard, logs or tool input. Keep it in memory only; Python does not guarantee erasing immutable strings. Avoid the cmux CLI's credential-discovery behavior by using a direct socket.

Require explicit socket path, verify socket type/owner and peer UID/executable before sending credentials, use bounded JSON framing and deadlines, and print only allowlisted outcomes. A single generated wrong password is sufficient for the explicitly authorized bad-password test; do not loop guesses. Do not persist request bodies or arbitrary server messages. User manually selects modes, sets a password and triggers revocation.

## Pinned implementation evidence

- [Login/auth-required handler](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/TerminalController%2BSocketClientCapability.swift#L800-L953)
- [Same-UID authorization](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Transport/SocketClientAuthorization.swift#L64-L95)
- [Non-password login acknowledgement](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Coordinator/System/ControlCommandCoordinator%2BSystemMisc.swift#L9-L16)
- [Generation/revision state](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Server/SocketConnectionAuthorizationState.swift#L27-L169)
- [Stream authorization/revocation](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Sources/CmuxEventStream.swift#L17-L146)
- [Password authorization state](https://github.com/manaflow-ai/cmux/blob/12023d89feb5425c766ba05e8d8e4cfc176e3991/Packages/macOS/CmuxControlSocket/Sources/CmuxControlSocket/Model/SocketPasswordAuthorization.swift#L5-L49)
