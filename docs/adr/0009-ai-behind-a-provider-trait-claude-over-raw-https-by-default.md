# ADR-0009: AI behind a provider trait; Claude over raw HTTPS by default

**Status:** Accepted (Phase 10) · **Date:** 2026-10-12

## Context

AI features (red-teaming hypotheses, drafting descriptions, explaining results) must not move secrets or research into the web view, and must work with local models too.

## Decision

An `AiProvider` trait in the core. The default implementation calls the Anthropic Messages API over HTTPS from Rust (no official Rust SDK). Every call is logged in `ai_call_log`, including a payload preview, so users can see exactly what left the machine. Default privacy mode: metadata only (ROADMAP decision D4).

## Consequences

- API keys stay in the OS credential store, like the BRAIN password.

## Alternatives considered

- **SDK in a Node sidecar**: a second runtime holding keys.
- **Calls from the web view**: keys in JavaScript.
