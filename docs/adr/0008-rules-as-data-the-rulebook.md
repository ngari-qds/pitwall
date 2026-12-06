# ADR-0008: Rules as data: the rulebook

**Status:** Accepted (Phase 5/7) · **Date:** 2026-10-12

## Context

BRAIN's submission rules differ by region, delay, user type and alpha class, change over time, and contradict themselves in places.

## Decision

Thresholds live in a versioned rulebook (TOML with a source reference per entry, shipped in the `pw-rulebook` crate) with an in-app editor and user overrides (`rule_override`, kept as history with a reason). BRAIN's `/check` is always authoritative; the rulebook only predicts and explains, and an entry is flagged as stale when BRAIN's check reports a different limit for the account.

TOML rather than YAML: a TOML parser is already in the dependency tree, the format is unambiguous for numbers, and it reads well for flat lists of entries.

## Consequences

- Lints and the IS ladder read thresholds instead of hardcoding them (today's lints use documented defaults).
- The IS ladder ships empty: its table differs by user type, so it is filled in from the account's own checks.
- The Setup Sheet (docs/SETTINGS-ADVISOR.md) reads its hard rules (L0), category priors and setting priors (L1) from the rulebook.

## Alternatives considered

- **Hardcoded thresholds**: silently wrong when BRAIN changes a rule.
