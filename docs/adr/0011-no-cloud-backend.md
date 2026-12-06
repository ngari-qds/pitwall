# ADR-0011: No cloud backend

**Status:** Accepted · **Date:** 2026-10-12

## Context

Alphas are private research; BRAIN's terms forbid sharing them. A sync service would also cost money to run and be a breach target.

## Decision

Pitwall is local-first. All data lives in the user's app-data directory, one database per BRAIN account. Backup is an encrypted export the user controls.

## Consequences

- No accounts, no servers, no running cost. Multi-device and team features (Phase 14) need a separate decision.

## Alternatives considered

- **A sync service**: policy, privacy and cost problems.
