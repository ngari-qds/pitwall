# ADR-0010: Ship an MCP server

**Status:** Accepted, implemented (amended 2026-10-15) · **Date:** 2026-10-12

## Context

Researchers already use AI agents (Claude Desktop, Claude Code). They should be able to use Pitwall's research database and governed BRAIN client from those agents.

## Decision

A Model Context Protocol server (`rmcp`) exposing read tools (ledger, alphas, catalog search, integrity statistics) and governed actions (enqueue simulations within budget). It refuses to serve while the session is locked, like the CLI.

## Consequences

- The same budgets, ledger and gate apply to agents as to people.

## Alternatives considered

- **AI only inside the app**: forces people to leave the tools they already use.

## Amendment (15 October 2026): a built-in stdio transport

`pw-mcp` implements the protocol itself instead of using `rmcp`: newline-delimited JSON-RPC 2.0 on
stdio, tools only (`initialize`, `ping`, `tools/list`, `tools/call`; protocol versions 2025-06-18,
2025-03-26 and 2024-11-05). That surface is a few hundred lines that are easy to audit, and it adds no
dependency to the binary that holds BRAIN credentials. If resources, prompts or the HTTP transport are
needed later, moving to `rmcp` remains open.

Governed actions are proposals rather than enqueued simulations: `propose_mission` drafts a mission
you start yourself, and `propose_candidate` waits in the campaign journal for your approval before it
is simulated within the campaign's budget. The AI privacy mode applies to what agents read.
