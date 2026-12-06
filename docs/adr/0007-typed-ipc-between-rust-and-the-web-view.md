# ADR-0007: Typed IPC between Rust and the web view

**Status:** Accepted (hand-written types now; generated later) · **Date:** 2026-10-12

## Context

Every IPC command and event must have one definition of its shape. The summary proposed `tauri-specta` to generate TypeScript from Rust.

## Decision

For v0.1 the command surface is small (11 commands, 1 event): Rust DTOs live in `apps/desktop/src-tauri/src/core.rs` with explicit `camelCase` serde, and `apps/desktop/src/ipc/types.ts` mirrors them. Code generation (tauri-specta or `ts-rs`) is adopted when the surface grows in Phase 4. Large numeric arrays will use binary channels, not JSON.

## Consequences

- A mismatch is caught by tests on both sides rather than by the compiler, for now.
- The DTO layer decouples the UI from internal types (for example, it converts compiler offsets from UTF-8 bytes to UTF-16 so the web view can select spans correctly).

## Alternatives considered

- **Generated bindings from day one**: worth it later, premature for 11 commands.
