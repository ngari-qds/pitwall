# Pitwall (working name)

**A next-generation alpha research workstation for WorldQuant BRAIN.** It is a fast, local-first desktop
app (Windows, macOS, Linux) with a Rust core and a React UI in the AutoHub design language, built to
raise the *quality* of research rather than its volume.

> On a race team, the pit wall is where engineers read telemetry and make the calls. That is the job
> here: clear instruments, honest numbers, deliberate decisions.

**Status:** Phases 0 and 1 in progress. The core crates, the `pitwall` CLI and a first desktop app run
today. See [what is done](docs/ROADMAP.md#status-12-october-2026) and [run it](#run-it).

## What it is

- **A research ledger, not an alpha farm.** Every simulation is a counted trial of a hypothesis you
  wrote first. Every result shows how much of its Sharpe survives the search that produced it (deflated
  Sharpe, probability of backtest overfitting, sealed holdouts).
- **A dataset → settings advisor.** For any dataset it recommends universe, neutralization, backfill,
  windows, decay and NaN handling, with reasons, confidence and a "don't tune" list. Statistics decide;
  AI explains.
- **A Fast Expression compiler.** Parser, type checker, research-hygiene linter, formatter, language
  server, and semantic dedupe so you never pay quota for the same simulation twice.
- **A crash-safe simulation queue** that respects BRAIN's quotas, rate limits and concurrency, and resumes
  after a crash or an expired session without losing or repeating a simulation.
- **A local warehouse** of every alpha, PnL series, check and correlation, with instant tables and charts,
  and pool-level tools: correlation map, pyramid planner, Genius tracker, Osmosis allocator, SuperAlpha
  workbench.
- **Sessions that don't nag.** OS-keychain credentials and tokens: no typing credentials while a session
  is valid, and no use of the app without one.
- **AI as critic, explainer, clerk and librarian**, plus an MCP server so outside agents can use the same
  governed tools.

## What it is not

Not an ungoverned alpha generator: Pitwall automates research through pre-registered **campaigns**
that count every simulation, gate every candidate and document every finding
([AUTOMATION.md](docs/AUTOMATION.md)). Not an auto-submitter. Not a scraper. Not a place to share
alphas. See [LIMITATIONS.md](docs/LIMITATIONS.md).

## Principles

1. **Hypothesis before simulation.** An idea you can explain in a minute, with a mechanism and an
   expected sign, written down first.
2. **Every simulation is a trial.** Searching inflates in-sample results; Pitwall counts the search and
   shows its cost.
3. **Robustness over peaks.** Plateaus, not knife edges. Rank tests, universe and neutralization
   ladders, region transfer.
4. **The server is the source of truth for tests.** Local checks explain; BRAIN's `/check` decides.
5. **A good API citizen.** Low intensity, honest headers, no scraping, nothing submitted without a human
   click.
6. **Your research stays on your machine.** Pitwall has no server and uploads nothing. Your data moves
   only between this computer and BRAIN; when you turn AI on, requests go straight from this computer
   to the AI provider you chose, with your own key, carrying only what your privacy mode allows, and
   every one is logged.
7. **Fast everywhere BRAIN isn't.** Simulation time belongs to BRAIN; everything around it should be
   instant.

## At a glance

```
React UI (autohub-ui, Day/Night)  ◄── typed IPC ──►  Rust core
                                                     ├─ session + keychain + login gate
                                                     ├─ BRAIN client · governor · crash-safe queue
                                                     ├─ Fast Expression compiler (native + WASM)
                                                     ├─ ledger · integrity statistics · settings advisor
                                                     ├─ SQLite (state) + DuckDB/Parquet (analytics)
                                                     └─ AI providers (Claude, OpenAI-compatible, local) · MCP server
Front doors on the same core: desktop app · CLI · Python package · VS Code (LSP) · MCP
```

| Layer | Choice |
| --- | --- |
| Core | Rust (tokio, reqwest, serde, rayon, faer / polars for numerics) |
| Desktop shell | Tauri 2 (Windows x64/arm64, macOS universal, Linux x64/arm64) |
| UI | React 19 + TypeScript + Vite + Tailwind v3 + `autohub-ui`; TanStack Router / Query / Table / Virtual; uPlot; CodeMirror 6 |
| Storage | SQLite (WAL, FTS5; SQLCipher and sqlite-vec planned) + DuckDB over zstd Parquet (Phase 2) |
| Secrets | OS keychain (no pickle, no plaintext) |
| AI | Provider trait: Claude Messages API over HTTPS, any OpenAI-compatible service (OpenAI, Gemini, DeepSeek, Mistral, Groq, xAI, OpenRouter, Together, LM Studio), or Ollama; a crew of agents with charters, a message board and an autopilot; MCP server |

## Run it

Prerequisites: Rust (the pinned toolchain installs itself), Node 22 with pnpm 10, and on Linux the
WebKitGTK and D-Bus development packages (`libwebkit2gtk-4.1-dev libdbus-1-dev`).

**On Linux (any distribution),** `scripts/setup-deps.sh` installs what is missing with your package
manager (pacman, apt, dnf or zypper), `scripts/install-package.sh` builds your distribution's own
package and installs it (or `scripts/install-local.sh` installs for your user only), and
`pitwall doctor` checks the machine end to end. [docs/INSTALL.md](docs/INSTALL.md) has the details;
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) covers building, testing and the mock BRAIN.

**On macOS** run `scripts/install-local.sh` too; **on Windows** run
`powershell -ExecutionPolicy Bypass -File scripts\install-local.ps1`. To hand Pitwall to others, tag a
version and the Release workflow builds installers for every system: see [docs/INSTALL.md](docs/INSTALL.md).

```bash
pnpm install

# The CLI. Sign in once; every later command (and the desktop app) reuses the session.
cargo run -p pw-cli -- login
cargo run -p pw-cli -- status
cargo run -p pw-cli -- catalog sync --fields --region USA
cargo run -p pw-cli -- catalog search "news sentiment"
cargo run -p pw-cli -- alphas sync                    # submitted alphas; live ones with daily PnL
cargo run -p pw-cli -- alphas sync --set unsubmitted --since 2026-01-01 --min-sharpe 1
cargo run -p pw-cli -- alphas list --sort sharpe --min-sharpe 1.25
cargo run -p pw-cli -- alphas pnl                     # daily PnL for alphas that lack it (API calls, no simulations)
cargo run -p pw-cli -- alphas integrity <ALPHA_ID>    # deflated Sharpe against its expression family
cargo run -p pw-cli -- alphas correlated <ALPHA_ID>   # your alphas whose daily PnL tracks it, last 4 years
cargo run -p pw-cli -- doctor                         # keychain, network, session and database checks
cargo run -p pw-cli -- probe                          # read-only API discovery report you can share
echo 'rank(-ts_mean(returns, 20))' | cargo run -p pw-cli -- fx lint     # offline, no sign-in

# The desktop app (development mode, hot reload)
pnpm --filter @pitwall/desktop tauri dev

# Installable bundles for this OS (release build)
pnpm --filter @pitwall/desktop tauri build

# Try everything without a BRAIN account, against the built-in mock
MOCK_ALPHAS=200 cargo run -p pw-mock-brain --example serve   # http://127.0.0.1:8787; researcher@example.com / mock-password
PITWALL_BRAIN_URL=http://127.0.0.1:8787 PITWALL_HOME=/tmp/pitwall-demo pnpm --filter @pitwall/desktop tauri dev

# The UI alone in a browser (in-memory preview core; password "preview")
pnpm --filter @pitwall/desktop dev

# Checks
cargo test && cargo clippy --all-targets -- -D warnings
cargo test -p pitwall-desktop
pnpm -r typecheck && pnpm -r test     # includes WCAG contrast tests for both themes
```

| Path | What it is |
| --- | --- |
| `crates/pw-fx` | Fast Expression compiler: parser, analysis, canonical hashes, lints with fixes |
| `crates/pw-quant` | Integrity statistics: PSR, deflated Sharpe, effective trials, PBO (CSCV), MinTRL |
| `crates/pw-brain` | Typed BRAIN API client |
| `crates/pw-mock-brain` | An in-process BRAIN stand-in for tests and demos |
| `crates/pw-governor` | Quota reserve, pacing, concurrency, circuit breaker |
| `crates/pw-session` | Sessions in the OS credential store and the login gate |
| `crates/pw-store` | SQLite system of record with integrity rules enforced by triggers |
| `crates/pw-sync` | Incremental alpha sync into the warehouse, with semantic and family hashes |
| `crates/pw-cli` | The `pitwall` command line |
| `packages/ui` | The vendored `autohub-ui` design system with accessible ink colours and a Night theme |
| `apps/desktop` | The Tauri desktop app (React UI in `src/`, Rust shell in `src-tauri/`) |

## Documents

| Document | What it covers |
| --- | --- |
| [docs/LIMITATIONS.md](docs/LIMITATIONS.md) | What we can build, what we can't, and why. Start here. |
| [docs/INSTALL.md](docs/INSTALL.md) | Installing and packaging on any Linux distribution, macOS and Windows (built releases or from source), the icon, keychain and GPU notes, where data lives, and distributing signed installers without the code |
| [docs/LICENSING.md](docs/LICENSING.md) | Licences: build so only people you allow can use the app, issue one per BRAIN account with `pitwall license`, renew and end access |
| [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) | Building and testing from source on any system, the mock BRAIN walkthrough, checking a real account |
| [docs/ACE-STUDIO-COMPARISON.md](docs/ACE-STUDIO-COMPARISON.md) | Feature-by-feature comparison with ACE Studio 2.4.9, defects found, API facts it settled |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Phases 0–14, epics, exit criteria, estimates, risks, decisions needed, the first two weeks |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Decisions (ADRs), crate map, life of a simulation, performance budgets, builds, testing |
| [docs/SESSION-AND-SECURITY.md](docs/SESSION-AND-SECURITY.md) | Sessions without pickle, the login gate, threat model |
| [docs/RESEARCH-INTEGRITY.md](docs/RESEARCH-INTEGRITY.md) | Ledger, deflated metrics, sealed holdouts, robustness instruments, lints, checklist |
| [docs/AUTOMATION.md](docs/AUTOMATION.md) | Long Run: automated research campaigns, resumable tasks, generator, quality funnel, dossiers, AI agents |
| [docs/SETTINGS-ADVISOR.md](docs/SETTINGS-ADVISOR.md) | How a dataset's settings are recommended without parameter fitting |
| [docs/AI.md](docs/AI.md) | AI roles, features, privacy modes, MCP server, evaluation |
| [docs/UI.md](docs/UI.md) | The design system applied: themes, accessibility fix, screens, charts, components |
| [docs/BRAIN-API.md](docs/BRAIN-API.md) | The BRAIN API contract as Pitwall uses it, with verification status |
| [docs/DATA-MODEL.md](docs/DATA-MODEL.md) | The local database schema |
| [docs/adr/](docs/adr/README.md) | Architecture decision records 0001–0014 |

## Inputs this plan is based on

- The BRAIN knowledge dump ("Read this First"): platform mechanics, settings, submission tests, regions,
  risk neutralization, SuperAlphas, Genius, Osmosis, simulation limits, the API, Python alphas.
- The official ACE library (`ace_lib.py`, `helpful_functions.py`, `how_to_use.ipynb`).
- The `autohub-ui` design system (tokens, components, DESIGN.md).

No BRAIN documentation is copied into this repository. Facts are cited by article title and paraphrased.
