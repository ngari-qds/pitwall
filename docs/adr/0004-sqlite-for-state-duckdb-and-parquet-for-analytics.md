# ADR-0004: SQLite for state, DuckDB and Parquet for analytics

**Status:** Accepted (SQLite implemented; DuckDB in Phase 2) · **Date:** 2026-10-12

## Context

Pitwall stores two kinds of data: many small transactional records (the simulation journal, the research ledger, notes, the catalog) and wide numeric series (daily PnL for thousands of alphas).

## Decision

`pitwall.db` (SQLite, WAL, FTS5) per BRAIN account is the system of record, implemented in `crates/pw-store` with forward-only migrations versioned by `user_version`. DuckDB over Parquet joins in Phase 2 for PnL and the SQL console.

## Consequences

- Research-integrity rules live in the database as triggers, so no code path can bypass them (sealed hypotheses are frozen, trials are never deleted, decisions are append-only). Tests attack each rule with raw SQL.
- A database written by a newer build is refused rather than opened.
- SQLCipher encryption (ROADMAP 1.4) is not enabled yet; it needs a vendored OpenSSL build on every target.

## Alternatives considered

- **One engine for everything**: SQLite is slow for multi-million-row scans; DuckDB is a poor fit for many small writes and triggers.
