# ADR-0015: One BRAIN account per device

**Status:** Accepted, implemented · **Date:** 2026-10-15

## Context

The owner requires that a device can never be used with a second BRAIN account. Account separation
keeps research records, quotas and conduct clean.

## Decision

- The first account that signs in owns the device, per BRAIN host (realm).
- The binding is stored in three places: the OS credential store (`pitwall.device`), the session
  folder, and the user's configuration folder. It is enforced while any copy survives; when copies
  disagree, the oldest binding wins.
- Another email is refused before anything is sent to BRAIN. Another user id is refused after
  authentication, that session is signed out at BRAIN, and nothing is stored.
- A saved session of another account is not restored. Signing out does not free the device.
- The app has no unbind command.

## Consequences

- Tests and the mock use their own realm (`127.0.0.1:<port>`), so testing never binds the real BRAIN.
- Someone who controls the machine can still remove every copy (for example by reinstalling the OS
  and wiping the keychain). The binding stops casual and accidental account switching; it is not
  a guarantee against a determined owner of the hardware.

## Alternatives considered

- **A single copy in the data folder**: deleting the folder would free the device.
- **Server-side enforcement**: Pitwall has no backend ([ADR-0011](0011-no-cloud-backend.md)).
