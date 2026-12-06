# Sessions, the login gate, and security

## Requirements (yours, restated)

1. If a valid session exists, opening the app must **not** ask for credentials.
2. The app must be **unusable without a valid BRAIN session**.
3. Session handling should be "pkl files or the best approach".

This document is the best approach, and explains why it is not pickle.

## 1. What BRAIN's authentication actually does

From the BRAIN API documentation and `ace_lib.py`:

| Fact | Detail |
| --- | --- |
| Sign in | `POST /authentication` with HTTP Basic (`email:password`). Optional body `{"expiry": 1..14400}` sets the token lifetime in seconds. |
| Success | `201 Created`, `Set-Cookie: t=<JWT>; httponly; secure`, body `{user:{id}, token:{expiry}, permissions:[…]}` |
| Check | `GET /authentication` → `200` with remaining `token.expiry` and `permissions`, or `204` if not authenticated. |
| Sign out | `DELETE /authentication` invalidates the JWT. |
| Biometrics | `401` with `WWW-Authenticate: persona` and `Location: /authentication/persona?inquiry=…`. The user completes Persona in a browser; the client then `POST`s to that location until it gets `201`. |
| Captcha | After too many failed attempts, a `401` whose body requires a `recaptcha` field. |
| Biometric cadence | Every 4 h (Gold), 6 h (Expert), 12 h (Master), 24 h (Grand Master). |
| ACE's approach | Plaintext `~/secrets/platform-brain.json` holding email and password; re-login when fewer than 2,000 s remain; a process-local lock. |

## 2. Why not pickle

| Problem | Consequence |
| --- | --- |
| Unpickling runs code chosen by whoever wrote the file | Any process or download that can write the `.pkl` gets code execution in your research environment. |
| Secrets in plaintext on disk | Backups, sync folders and other software can read your BRAIN password. |
| Python-only, version-fragile | A Rust app, a CLI and a notebook cannot share it safely; a `requests` upgrade can break loading. |
| No integrity or expiry semantics | You cannot tell a stale session from a tampered one. |

The goal behind the request (never log in again while a session is valid, across tools) is right. The
mechanism should be the operating system's credential store.

## 3. Design

### 3.1 What is stored, and where

| Item | Store | Notes |
| --- | --- | --- |
| BRAIN email, "remember me", last biometric time | `session/profile.json` in the data directory, written atomically | Not secret. It lives outside the per-account database because it is needed before the account is known. |
| BRAIN password | OS keychain: service `pitwall.brain`, account = email (lower-cased) | macOS Keychain, Windows Credential Manager (DPAPI), Linux Secret Service with a kernel keyutils cache. Through the `keyring` crate. |
| Current JWT + expiry + issued-at | OS keychain: service `pitwall.brain.token` | Shared by the app, CLI, Python package and MCP server. |
| Database encryption key | OS keychain: service `pitwall.db.<user_id>` | Generated on first run; used by SQLCipher (ROADMAP 1.4, not yet enabled). |
| AI provider keys | OS keychain: service `pitwall.ai.<provider>` | Never logged, never sent to the web view. |
| Session metadata (user id, permissions, Genius level, last biometric time) | SQLite | Used for the UI and the governor; contains no secrets. |

"Stay signed in" is offered at sign-in (checked by default in the app, `--no-remember` in the CLI). If
declined, the password is never stored; the JWT still persists, so restarts within its lifetime need no
login.

**No usable credential store** (for example, Linux without a Secret Service): signing in still works,
but only for the running process. Nothing is written to disk in its place, and the app says "This run
only" and why. A file "encrypted" with a key stored next to it would only look safe.

### 3.2 Session state machine (`pw-session`)

```
            ┌──────────────┐  no credential stored
 start ───► │  Restoring   │ ──────────────────────────────► SignedOut ──(user signs in)──┐
            └──────┬───────┘                                                              │
     token in      │ GET /authentication                                                  ▼
     keychain      ▼                                                               Authenticating
            200 and expiry > floor ──► Active ◄──────────────── 201 ────────────────┤  POST /authentication
            204, or expiry ≤ floor ──► Refreshing ──► Authenticating                 │
                                                                                     ├─ 401 persona  ──► BiometricRequired
 Active: background timer ── expiry ≤ refresh threshold ──► Refreshing               │      (open browser, poll POST Location)
 Active: any call returns 401 ──────────────────────────► Refreshing (single-flight) ├─ 401 recaptcha ──► CaptchaRequired
 BiometricRequired / CaptchaRequired / failure ──────────► Locked (UI overlay)       └─ 401 bad creds ──► SignedOut (clear password)
 Locked ── success ──► Active (queue resumes polling)
```

- **Refresh threshold**: re-authenticate when fewer than 30 minutes remain (ACE uses about 33 minutes).
  Always request the maximum `expiry` (14,400 s).
- **Biometric lead time**: track the last successful biometric time and the cadence for the user's
  level. Fifteen minutes before the window closes, show a banner: "Biometric check due in 15 min. The
  queue will pause until it's done." You can complete it early, at a moment that suits you.
- **Single-flight**: within a process, an async mutex; across processes, an OS advisory lock on
  `session/session.lock` plus a re-read of the keychain token under the lock, so the second process
  adopts the fresh token instead of signing in again. Tested: ten concurrent 401s cause one sign-in, and
  two processes renewing at once cause one sign-in.
- **As built (v0.1):** renewal runs at start-up, on use (any call within the refresh threshold, or any
  401), and every 30 seconds in the desktop app, which also locks the window as soon as an unremembered
  token runs out. The biometric lead-time banner is still to come (ROADMAP 1.2).

### 3.3 Startup sequence (the "no login" path)

1. Read `profile.json` and the token from the keychain. No profile: show **Sign in**.
2. If the token has more than 5 minutes left by its recorded expiry, the session is **Active** at once,
   **without a network call**. That keeps start-up instant and lets the app open offline on local data.
   A token BRAIN has revoked is caught by the first request (401) and renewed then, transparently.
3. Otherwise, if a password is stored, sign in silently. On `201`, the session is **Active**.
4. Persona required at start-up: show **Locked** (`biometricRequired`) with **Verify with biometrics**.
   Nothing opens by itself; the click asks BRAIN for a fresh Persona link and opens it, and Pitwall
   polls and continues by itself. Captcha required: show **Locked** with the reason; the user signs in
   once on the website.
5. Wrong remembered password: forget it and show **Locked** (with the email filled in) so the user types
   the new one. Pitwall never retries a rejected password on its own: repeated failures earn a captcha.
6. BRAIN unreachable and the token expired: **Locked** with the reason; the next action retries.

**A session ending while in use** behaves the same way. A silent renewal with the remembered password
still happens; but when BRAIN answers it with a biometric check, Pitwall does not start that check on
its own. The session is **Locked** (`biometricRequired`), every queued and running task is put on hold
at once (it waits for sign-in, keeps its checkpoint, and is queued again after), and the lock screen
offers **Verify with biometrics**: only that click opens the check. The click always asks BRAIN for a
new link, so the link you open has never sat unused and expired in the background.

### 3.4 The gate (requirement 2)

The gate lives in the core, not just in the UI:

- `pw-session` hands out a `Capability` only in the `Active` state (its constructor is private to the crate). Every core service that touches
  BRAIN **or** the research database (store queries, ledger, AI tools, MCP tools, exports) takes this
  token as an argument. Without it, the call fails with `Locked`.
- The UI router shows only the Sign-in / Locked screens unless the core reports `Active`.
- Mid-session expiry: the UI dims behind a Locked overlay, simulations already running on BRAIN keep
  running, the queue stops sending new ones, and polling resumes after re-authentication using the
  journalled `Location` URLs. No work is lost.
- The MCP server and CLI refuse to serve tools while the session is not `Active`.

**Trade-off:** if BRAIN is unreachable, the app cannot open your own notes either. An "offline
read-only" mode can be added as a setting if you ever want it. It is not planned.

### 3.5 Multiple accounts

Each BRAIN user id gets its own folder, database, keys and keychain entries. Switching accounts locks
the current workspace and restores the other. Data never mixes.

### 3.6 Migrating from ACE

On first run, Pitwall offers to import `~/secrets/platform-brain.json` (ACE's plaintext credential file)
into the keychain, then **offers to delete the plaintext file**. It also offers to import an existing ACE
`simulation_cache.parquet` and saved PnL / stats files into the warehouse.

## 4. Threat model

| Threat | Control |
| --- | --- |
| Malware or another user reads the credential file | No credential file exists; the keychain enforces OS-level access control. |
| A tampered session file executes code | No pickle or executable serialisation; session data is typed and schema-validated. |
| A compromised web view (XSS via an alpha name, a paper or AI output) | Strict CSP (no remote scripts, styles or connections; remote https images and audio only, for cover art and the music player), least-privilege Tauri capabilities, no secrets over IPC, the core validates every command, and rendered Markdown is sanitised. |
| A token leaks through logs or crash reports | Log scrubber; crash reports are opt-in and contain no headers or bodies. |
| A malicious update | Signed update manifests; the signing key is kept offline. |
| A stolen laptop | SQLCipher database encryption with the key in the OS keychain (protected by the OS login); recommend full-disk encryption. |
| An AI provider receives sensitive data | Privacy modes with per-feature consent and a local transmission log. See [AI.md](AI.md). |
| The app overloads BRAIN and gets the account flagged | Governor: honours `Retry-After` and rate-limit headers, conservative concurrency, quota reserve, circuit breaker. |
| A supply-chain compromise in dependencies | `cargo-deny`, `cargo-audit`, `pnpm audit`, lockfiles, SBOM, minimal dependency policy. |

## One account per device

Since 15 October 2026 a device belongs to the first BRAIN account that signs in on it
([ADR-0015](adr/0015-one-brain-account-per-device.md)). The binding is kept per BRAIN host in three
places: the OS credential store (service `pitwall.device`), `device-binding.json` in the session folder,
and `device-binding.json` in the user's configuration folder. While any copy survives, it is enforced.

- Another email is refused before any request reaches BRAIN.
- Another user id is refused right after authentication, and that session is signed out at once.
- Signing out does not free the device, and there is no unbind command.

