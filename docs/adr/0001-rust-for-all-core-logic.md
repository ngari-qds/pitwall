# ADR-0001: Rust for all core logic

**Status:** Accepted · **Date:** 2026-10-12

## Context

Pitwall's core (the BRAIN client, session, quota governor, Fast Expression compiler, statistics and storage) must be fast, safe under concurrency, and shared by a desktop app, a CLI, a Python package and an MCP server on Windows, macOS and Linux. Part of it (the compiler) should also run in a browser engine.

## Decision

All core logic is Rust, organised as a Cargo workspace of small crates (`crates/pw-*`). Front ends call into it; none reimplements it.

## Consequences

- One implementation of every rule: the CLI, the app and later the Python package give identical answers.
- tokio, reqwest (rustls) and serde cover the network and data work; the type system carries the login gate (`Capability`).
- `unsafe_code = "forbid"` workspace-wide; clippy runs with `-D warnings` in CI.
- Contributors need Rust. The toolchain is pinned in `rust-toolchain.toml` (1.97) with a declared minimum of 1.90.

## Alternatives considered

- **C++**: comparable speed, much weaker safety and packaging story across six targets.
- **Go**: good networking, but no first-class WASM story for the editor and a weaker fit with Tauri.
- **Python**: what ACE Studio uses; slow for the statistics and impossible to ship as a small signed binary.
