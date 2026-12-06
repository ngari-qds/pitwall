# ADR-0005: Sessions in the OS credential store, not a pickle

**Status:** Accepted, implemented · **Date:** 2026-10-12

## Context

ACE Studio keeps the BRAIN session in `session.pkl`: a plaintext bearer token that also executes code when loaded. The requirement is: never ask to sign in while a session exists, and nothing works without one.

## Decision

`crates/pw-session` keeps the token, and the password only with "stay signed in", in the OS credential store (macOS Keychain, Windows Credential Manager, Secret Service on Linux). `profile.json` holds the email and nothing secret. A valid token is reused with no network call; an expiring or rejected one is renewed silently, single-flight within and across processes (a mutex plus a lock file and a re-read of the stored token). Every BRAIN call needs a `Capability` that only an active session can create.

## Consequences

- The app reopens signed in (verified end to end with GNOME Keyring), and the CLI shares the same session.
- A remembered password that BRAIN rejects is forgotten and never retried, so Pitwall cannot trigger BRAIN's captcha by itself.
- Where the OS has no usable credential store, signing in still works for that run, and the UI says the session will not survive a restart. Nothing is written to disk instead.

## Alternatives considered

- **Pickle**: code execution on load, plaintext token.
- **Encrypted file with a machine-derived key**: obfuscation, not protection; the key sits next to the file.
