# Architecture decision records

Each record states the context, the decision, its consequences and the alternatives. Status shows where
implementation stands; where the build diverged from the original summary in `ARCHITECTURE.md`, the
record says so and why.

| ADR | Decision | Status |
| --- | --- | --- |
| [0001](0001-rust-for-all-core-logic.md) | Rust for all core logic | Accepted |
| [0002](0002-tauri-2-as-the-desktop-shell.md) | Tauri 2 as the desktop shell | Accepted |
| [0003](0003-react-19-typescript-vite-and-tailwind-3-with-the-vendored-kit.md) | React 19, TypeScript, Vite and Tailwind 3 with the vendored kit | Accepted (updated) |
| [0004](0004-sqlite-for-state-duckdb-and-parquet-for-analytics.md) | SQLite for state, DuckDB and Parquet for analytics | Accepted (SQLite implemented; PnL refined by 0013; DuckDB with 2.3) |
| [0005](0005-sessions-in-the-os-credential-store-not-a-pickle.md) | Sessions in the OS credential store, not a pickle | Accepted, implemented |
| [0006](0006-fast-expression-compiler-in-rust-native-and-wasm.md) | Fast Expression compiler in Rust, native and WASM | Accepted (native implemented; WASM pending) |
| [0007](0007-typed-ipc-between-rust-and-the-web-view.md) | Typed IPC between Rust and the web view | Accepted (hand-written types now; generated later) |
| [0008](0008-rules-as-data-the-rulebook.md) | Rules as data: the rulebook | Accepted (Phase 5/7) |
| [0009](0009-ai-behind-a-provider-trait-claude-over-raw-https-by-default.md) | AI behind a provider trait; Claude over raw HTTPS by default | Accepted (Phase 10) |
| [0010](0010-ship-an-mcp-server.md) | Ship an MCP server | Accepted (Phase 10) |
| [0011](0011-no-cloud-backend.md) | No cloud backend | Accepted |
| [0012](0012-one-owner-per-stateful-concern.md) | One owner per stateful concern | Accepted (refined) |
| [0013](0013-daily-pnl-as-sqlite-blobs.md) | Daily PnL as one SQLite row per alpha, not Parquet (for now) | Accepted, implemented |
| [0014](0014-automation-as-governed-pre-registered-campaigns.md) | Automation as governed, pre-registered campaigns | Accepted (in progress) |
| [0015](0015-one-brain-account-per-device.md) | One BRAIN account per device | Accepted, implemented |
| [0016](0016-the-pit-crew-agents-with-deterministic-fallbacks.md) | The Pit Crew: role agents with deterministic fallbacks | Accepted (in progress) |
| [0017](0017-a-navigation-rail-and-step-flows.md) | A navigation rail and step flows | Accepted, implemented |
