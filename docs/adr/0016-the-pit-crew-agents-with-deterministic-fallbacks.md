# ADR-0016: The Pit Crew: role agents with deterministic fallbacks

**Status:** Accepted (in progress) · **Date:** 2026-10-15

## Context

The owner wants to open Pitwall, say what they want (or let it recommend), and start the work with
one button. They asked for Pitwall's own AI agent design rather than a copy of a shared pipeline.

## Decision

- Seven role agents work on top of the deterministic Long Run engine: Strategist, Engineer,
  Scrutineer, Analyst, Scribe, Librarian and Team Principal ([AUTOMATION.md §9](../AUTOMATION.md)).
- Each has a frozen prompt, an allowed subset of the governed tool registry, a JSON output schema
  and a token budget.
- Each has a deterministic fallback, so missions run without any AI provider.
- Agent outputs are validated (schema, catalog, `pw-fx`, numbers) before use, logged, and journaled
  with reasons.
- A **mission** (an intent or "recommend") becomes a plan you can edit, and **Start** runs it.
- Providers sit behind the `pw-ai` trait ([ADR-0009](0009-ai-behind-a-provider-trait-claude-over-raw-https-by-default.md)):
  Claude over raw HTTPS with tool use, or a local runtime. External agents use the MCP server.

## Consequences

- No feature depends on an AI key. AI improves proposals, critique and writing, but cannot bypass
  counting, gates or budgets.
- Prompts and schemas are versioned in code. An agent's decision record keeps the prompt version, the
  model and the token use.

## Alternatives considered

- **One general autonomous agent**: hard to bound, hard to audit, and it fails as a whole.
- **AI only through MCP**: leaves users without an external agent with nothing.
