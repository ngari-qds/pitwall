# ADR-0012: One owner per stateful concern

**Status:** Accepted (refined) · **Date:** 2026-10-12

## Context

Session renewal, quota accounting and the simulation queue must stay correct under concurrency and survive crashes. The summary proposed one tokio actor per concern.

## Decision

Each stateful concern has a single owner with a narrow API, but the mechanism fits the concern: the session manager uses a single-flight async mutex plus a file lock (renewal must also coordinate across processes, which an in-process actor cannot do); the governor uses atomics and a semaphore; the queue uses the SQLite journal as its source of truth, so state survives a crash by construction. Long-running loops (queue, sync) will be tokio tasks.

## Consequences

- Concurrency tests cover the hard cases: ten simultaneous 401s cause one renewal; two processes renew once; a crash mid-send orphans a job instead of re-sending it.
- Holding a `std::sync::Mutex` guard across another lock attempt deadlocks; one such bug was caught by the test suite during development, so lock scopes are kept explicit.

## Alternatives considered

- **Pure actors everywhere**: an actor cannot coordinate with another process; the journal already serialises the queue.
