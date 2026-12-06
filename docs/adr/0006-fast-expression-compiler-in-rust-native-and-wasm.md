# ADR-0006: Fast Expression compiler in Rust, native and WASM

**Status:** Accepted (native implemented; WASM pending) · **Date:** 2026-10-12

## Context

Parsing, canonical hashing (deduplication) and linting must give the same answer in the editor, the queue and the CLI.

## Decision

`crates/pw-fx` is the single implementation: Pratt parser with recovery, analysis, canonical semantic and family hashes, and research-hygiene lints with fixes. The desktop app calls it over IPC on each edit (debounced); a WASM build for in-editor checking without IPC follows with the CodeMirror editor.

## Consequences

- The browser preview (no Rust core) uses a deliberately small checker and says so with a Preview badge; screenshots of the real app use the real compiler.
- Real-world use already improved the compiler: `//` comments now get a clear error and a fix to `/* */`.

## Alternatives considered

- **A JavaScript parser in the UI**: a second implementation that would drift from the one deduplicating simulations.
