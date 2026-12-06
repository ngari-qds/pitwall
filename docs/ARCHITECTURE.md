# Architecture

Pitwall is a local-first desktop application: a **Rust core** that owns every piece of logic, state and
network access, a **React UI** rendered by the operating system's web view through **Tauri 2**, and
several thin "front doors" onto the same core (CLI, Python package, MCP server, language server).

```
┌──────────────────────────── Pitwall desktop process (Tauri 2) ────────────────────────────┐
│                                                                                            │
│  WebView (React + TS + autohub-ui)          Rust core (tokio runtime)                      │
│  ┌──────────────────────────────┐   typed   ┌──────────────────────────────────────────┐  │
│  │ Screens · tables · charts     │◄─ IPC ──►│ SessionActor ── keychain                 │  │
│  │ CodeMirror + fx-wasm linter   │ commands │ Governor (quota · rate · concurrency)    │  │
│  │ No secrets, no network        │ + events │ Queue / Orchestrator ── BRAIN API (HTTPS) │  │
│  └──────────────────────────────┘ + binary  │ Sync (catalog · alphas · recordsets)      │  │
│                                    channels │ Ledger · Quant kernels · Advisor          │  │
│                                             │ AI providers ── Claude API / local model  │  │
│                                             │ Store: SQLite (state) + DuckDB/Parquet    │  │
│                                             └──────────────────────────────────────────┘  │
└──────────────────────────────────────────────────────────────────────────────────────────┘
        ▲ same crates, same keychain session, same governor and ledger
        │
  pitwall CLI · pitwall Python package (PyO3) · MCP server · fx language server (VS Code etc.)
```

## 1. Decisions (ADR summaries)

Full records, including where the build refined a decision, are in [docs/adr/](adr/README.md). The
summaries below are the commitments.

| ADR | Decision | Alternatives considered | Why |
| --- | --- | --- | --- |
| 001 | **Rust for all core logic** | C++, Go, Python | Memory safety, fearless concurrency (tokio), excellent HTTP/serialisation (reqwest, serde), one toolchain for six desktop targets **and** WASM, native to Tauri. |
| 002 | **Tauri 2** desktop shell | Electron, Flutter, native Rust GUI (egui, iced, Slint), Wails | Small installers (~10–20 MB instead of ~150 MB), Rust backend, capability-based security for the web view, signed auto-update, and it lets us reuse the React design system unchanged. A native Rust GUI would mean rebuilding the design system. |
| 003 | **React 19 + TypeScript + Vite + Tailwind v3 + `autohub-ui`** | Svelte, Solid, Tailwind v4 | The kit is React and ships a Tailwind v3 preset. TanStack Router/Query/Table/Virtual for routing, server state and data grids; Zustand for UI-local state. |
| 004 | **SQLite for state, DuckDB + Parquet for analytics** | One engine for everything | SQLite (WAL, FTS5, `sqlite-vec`) is the right tool for many small transactional writes: queue journal, ledger, notes. DuckDB is the right tool for scans over millions of PnL points and for the user-facing SQL console. Each does what it is best at. |
| 005 | **OS keychain sessions, not pickle** | `.pkl`, plaintext JSON (ACE), custom encrypted file | See [SESSION-AND-SECURITY.md](SESSION-AND-SECURITY.md). Safe, cross-language (app, CLI and Python share it), and audited by the OS. |
| 006 | **Fast Expression compiler in Rust, compiled to native and WASM** | A JS parser in the UI | One source of truth for parsing, canonical hashing and linting. The WASM build lints on every keystroke in the editor (under 5 ms); the native build does dedupe, classification and the LSP. |
| 007 | **Typed IPC via `tauri-specta`** | Hand-written TS types | Rust types generate TypeScript bindings, so a breaking change fails the TS build. Large arrays (PnL) travel over binary channels as Arrow or raw `Float64Array`, not JSON. |
| 008 | **Rules as data (the rulebook)** | Thresholds hardcoded | BRAIN rules differ by region, delay, user type and alpha class, change over time, and contradict themselves in places. The rulebook is versioned TOML with source references and an in-app editor. The server's `/check` is always authoritative. |
| 009 | **AI behind a provider trait; Claude by default over raw HTTPS** | An SDK in a Node sidecar; calls from the web view | Keys and network stay in the core. No official Rust SDK exists, so we write a thin typed client for the Messages API. Local models plug into the same trait. |
| 010 | **Ship an MCP server** | AI only inside the app | Outside agents (Claude Desktop, Claude Code and others) can use your research database and the governed BRAIN client, with the same budgets, ledger and gate. |
| 011 | **No cloud backend** | A sync service | Policy (no alpha sharing), privacy, and zero running cost. Backup is an encrypted export the user controls. |
| 012 | **One actor per stateful concern** | Shared mutable state behind locks | Session, governor, queue and sync are tokio tasks owning their state and talking over channels. This keeps the single-flight re-login, quota accounting and resume-after-crash logic simple and testable. |

## 2. Crate and package map

```
next-gen/
├─ apps/
│  └─ desktop/                 Tauri 2 app: src-tauri/ (Rust glue, IPC, capabilities) + src/ (React screens)
├─ crates/
│  ├─ pw-brain/                Typed BRAIN API client: auth, simulations, alphas, recordsets, catalogs, errors
│  ├─ pw-session/              Session state machine, keychain, token refresh, auth gate (capability token)
│  ├─ pw-governor/             Daily quota, per-minute/second token buckets, concurrency permits, budgets
│  ├─ pw-queue/                Orchestrator: batching into multi-sims, journal, resume, polling, cancel
│  ├─ pw-fx/                   Fast Expression: lexer, parser, AST, canonicaliser, types, units, lints
│  ├─ pw-fx-wasm/              WASM bindings of pw-fx for the editor
│  ├─ pw-fx-lsp/               Language server (stdio) for VS Code and other editors
│  ├─ pw-store/                SQLite + DuckDB + Parquet, migrations, encryption at rest, export/import
│  ├─ pw-sync/                 Catalog sync, alpha sync, recordset fetch with budgets, diffing
│  ├─ pw-quant/                Numeric kernels: stats, Sharpe SE, DSR, PBO (CSCV), correlation, clustering, HRP
│  ├─ pw-ledger/               Hypotheses, trials, lineage, sealed holdouts, integrity reports
│  ├─ pw-rulebook/             Rule data + evaluator (thresholds, region rules, classifications)
│  ├─ pw-advisor/              Settings advisor: priors, evidence, experiment design, decision rules
│  ├─ pw-ai/                   Provider trait, Claude client, local provider, tool registry, privacy filter
│  ├─ pw-mcp/                  MCP server exposing the tool registry (official Rust SDK `rmcp`)
│  ├─ pw-lab/                  Operator Lab: reference operator semantics on synthetic or user data
│  ├─ pw-pyalpha/              Python-alpha pre-flight (static checks + optional local harness)
│  ├─ pw-cli/                  `pitwall` command-line tool
│  └─ pw-py/                   Python package via PyO3 + maturin
├─ packages/
│  ├─ ui/                      autohub-ui (vendored) + Pitwall components (DataTable, Chart, Heatmap, Editor …)
│  ├─ bindings/                Generated TS types from Rust (tauri-specta)
│  └─ fx-lang/                 CodeMirror 6 language package (Lezer grammar + WASM diagnostics)
├─ crates/pw-rulebook/rulebook/ Versioned TOML rules with source references
└─ docs/
```

## 3. Life of a simulation

```
User presses Simulate (Cmd+Enter)
 │
 ├─ UI: fx-wasm has already parsed and linted the expression; settings come from the Setup Sheet
 ├─ IPC → core: enqueue(trial{hypothesis_id, expression, settings, kind, origin})
 │
 ├─ pw-session: require(CapabilityToken)            ← the gate; fails when locked
 ├─ pw-fx: canonical AST → semantic hash (expression + normalised settings)
 ├─ pw-store: hash seen before? ── yes → link trial to the existing alpha, cost 0 sims, done
 ├─ pw-ledger: hypothesis budget left? sealed-holdout rules respected?
 ├─ pw-governor: daily quota reserve OK? concurrency permit? rate bucket?
 │
 ├─ pw-queue: put into a batch keyed by (type, instrumentType, region, delay, language)
 │            flush when 10 items, or after a short linger, or when the user asks
 ├─ pw-brain: POST /simulations → 201 + Location           (journal write before and after)
 ├─ pw-queue: poll Location, honouring Retry-After exactly  (journal write on every state change)
 │            COMPLETE/WARNING → children → alpha ids; ERROR → code location → editor diagnostic
 ├─ pw-sync: GET /alphas/{id} (stats, train/test, checks); lazily daily-pnl; visualization if requested
 ├─ pw-quant: local self-correlation vs your pool; deflated Sharpe for the hypothesis family
 └─ UI event: result card streams in; the queue meter and quota meter update
```

If the app is killed at any point, the journal has the simulation's `Location` URL. On restart, after
the session is restored, the queue resumes polling instead of re-simulating. The rule is **zero lost
and zero duplicated simulations**.

One window cannot be closed by any client: a `POST /simulations` that reached BRAIN but whose response
never arrived (crash or network drop mid-request). The journal marks such a job `sent_unconfirmed`
before the request goes out. On restart it is **reconciled, never blindly resent**: Pitwall lists your
alphas created after the send time and matches them by canonical hash. Only when no match appears after
BRAIN's typical completion time is the job offered back to you for an explicit re-send. ACE Studio
documents the same limit; Pitwall makes it visible and keeps it out of the automatic path.

## 4. Concurrency model

- One tokio runtime in the core. Actors: `SessionActor`, `Governor`, `QueueActor`, `SyncActor`,
  `AiActor`. Each owns its state and receives typed messages.
- **Single-flight re-login.** Every HTTP call goes through `pw-brain`. On a 401, it asks
  `SessionActor` for a fresh token. Concurrent requests wait on the same future, so only one
  re-authentication happens. The same idea as ACE's `_relogin_lock`, but async and cross-process (see
  the session doc).
- **Cross-process coordination.** The CLI, Python package and MCP server share the keychain entry.
  Refresh is guarded by an OS advisory file lock plus compare-and-swap on the stored token, so two
  processes never re-authenticate at the same moment.
- CPU-heavy work (correlation matrices, PBO combinations, clustering) runs on a `rayon` pool so it never
  blocks the async network loop.

## 5. Storage layout

Per BRAIN user, under the OS app-data directory (for example `~/Library/Application Support/Pitwall/`
on macOS, `%APPDATA%\Pitwall\` on Windows, `~/.local/share/pitwall/` on Linux):

```
accounts/<brain_user_id>/
  pitwall.db             SQLite (WAL): ledger, alphas, catalog, queue journal, notes, settings
  analytics.duckdb       DuckDB: views and materialised aggregates
  pnl/region=USA/delay=1/part-*.parquet      zstd Parquet, one row per (alpha_id, date)
  recordsets/…           visualization and other record sets as Parquet
  papers/                imported PDFs (content-addressed)
  exports/               encrypted backups
```

Encryption at rest: SQLCipher for SQLite, with the key held in the OS keychain. For DuckDB, its native
database encryption (version 1.4 and later) is evaluated in the Phase 0 spike; the fallback is relying
on OS full-disk encryption and keeping the most sensitive data in the SQLite file. The full schema is in
[DATA-MODEL.md](DATA-MODEL.md).

## 6. Performance budgets (checked in CI on all three OSes)

| Interaction | Budget |
| --- | --- |
| Cold start to authenticated home, session valid | < 1.5 s |
| Lint and highlight on keystroke (WASM) | < 5 ms for a 2,000-character expression |
| Semantic dedupe lookup | < 1 ms |
| Filter or sort a 50,000-alpha table | < 50 ms |
| Render a 2,520-day PnL chart with 20 series | < 16 ms per frame |
| One new alpha vs a pool of 5,000 (correlation) | < 20 ms |
| Full 5,000 × 5,000 correlation matrix (2,520 days) | < 5 s, multithreaded |
| PBO via CSCV, 50 trials, 16 blocks (12,870 splits) | < 2 s |
| Memory in typical use | < 500 MB |
| Installer size | < 40 MB |

The speed that matters most is **research wall-clock time**: no waiting on the UI, no duplicate
simulations, no reformatting results by hand, and no reloading notebooks after a session dies.
Simulation time itself belongs to BRAIN.

## 7. Cross-platform build and release

| Target | Web view | Installers | Notes |
| --- | --- | --- | --- |
| Windows 10/11 x64, arm64 | WebView2 (evergreen) | MSI, NSIS `.exe` | Authenticode signing (OV certificate or Azure Trusted Signing) |
| macOS 12+ (universal: Intel + Apple Silicon) | WKWebView | `.dmg`, `.app` | Developer ID signing + notarisation |
| Linux x64, arm64 | WebKitGTK 4.1 | AppImage, `.deb`, `.rpm` | Optional Flatpak later |

- CI: GitHub Actions matrix using `tauri-action`, Rust and pnpm caching, artifacts per target.
- Releases: signed update manifest (Tauri updater); stable and beta channels.
- Supply chain: `cargo-deny` (licenses, advisories), `cargo-audit`, `pnpm audit`, CycloneDX SBOM,
  pinned toolchains, and reproducible-build checks where feasible.
- The CLI ships separately via `cargo-dist` (Homebrew, scoop, shell installer). The Python package ships
  as `maturin` wheels for the same six targets.

## 8. Security model (summary)

- The web view loads only bundled code, under a strict CSP (remote https images and audio are the only
  outside content: cover art and the music player). Its Tauri capabilities are least-privilege:
  it can call our commands, nothing else. No `shell`, no arbitrary filesystem access.
- Secrets never cross IPC: no password, no JWT, no AI key ever reaches the web view.
- Biometric sign-in opens in the system browser (or an isolated window with no IPC bridge).
- Every IPC command validates its input; the core treats the UI as untrusted.
- Logs pass through a scrubber (no tokens, cookies or `Authorization` headers).
- Details and the threat model are in [SESSION-AND-SECURITY.md](SESSION-AND-SECURITY.md).

## 9. Testing strategy

| Layer | How |
| --- | --- |
| BRAIN client | Contract tests against recorded, sanitised fixtures. A **mock BRAIN server** (axum) reproduces `Retry-After`, rate limits, multi-sim parents and children, persona 401s, and injected 5xx errors. |
| Queue | Chaos tests: kill the process at random points across 1,000 simulated jobs and assert zero lost and zero duplicated simulations. |
| Fast Expression | A golden corpus (every example in the BRAIN docs plus your own expressions), property tests (`proptest`: parse → print → parse is stable), fuzzing (`cargo-fuzz`). |
| Numerics | Reference vectors for DSR, PBO and Sharpe standard error. Calibration test: our Sharpe, fitness, returns and drawdown recomputed from daily PnL must match BRAIN's reported values on synced alphas within tolerance. |
| UI | Vitest for components; Playwright end-to-end tests against the dev server with mocked IPC; screenshot regression for both themes; axe accessibility checks. |
| Performance | Criterion benchmarks for kernels; a Playwright trace budget for key screens; run on all three OSes. |

## 10. Observability (local only)

- Structured logs (`tracing`) with rotation, scrubbed of secrets.
- An **API citizenship dashboard**: calls per endpoint, status codes, rate-limit headroom over time, and
  simulations per day vs the quota.
- An AI usage log: provider, model, feature, tokens, estimated cost, privacy mode, and what was sent.
- Crash reports are opt-in, privacy-preserving, and contain no expressions or PnL. No product telemetry
  by default.
