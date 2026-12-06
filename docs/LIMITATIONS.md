# What we can build, and what we can't

This page answers the first question honestly: what is possible on top of WorldQuant BRAIN, and
where the hard walls are. Every limit below comes from the BRAIN documentation and the ACE library
you supplied (`Read this First` knowledge dump, `ace_lib.py`, `helpful_functions.py`,
`how_to_use.ipynb`). The **Source** column names the BRAIN article each fact comes from, so it can be
checked again when the platform changes.

---

## 1. What we can build

| Capability | Why it is possible |
| --- | --- |
| A desktop workstation (Windows, macOS, Linux) with a Rust core and a React UI in your design system | Nothing about BRAIN ties research to the browser; the API supports the full simulate → inspect → submit loop. |
| Sessions that persist across restarts, so you never type credentials while a session is valid | `/authentication` returns a JWT with an expiry of up to 14,400 s, and `GET /authentication` reports how long it has left. |
| A strict login gate: the app does nothing until a valid BRAIN session exists | Enforced in the Rust core, not only in the UI. |
| A fast local database of everything you do: alphas, PnL, tests, correlations, notes, papers, hypotheses | Your own simulation results can be stored locally; ACE itself saves PnL and stats to disk. |
| A Fast Expression compiler: parser, type checker, linter, canonicaliser, language server | The language is small and documented (data fields, operators, `;`, `/* */`, ternary, keyword arguments); the operator catalog comes from `GET /operators`. |
| Duplicate-free simulation (semantic, not just exact-string) | BRAIN counts duplicate simulations against your quota; it recommends a local hash cache. We go further with canonical ASTs. |
| A crash-safe simulation queue that respects quotas, concurrency and rate limits | `POST /simulations` returns a `Location`; progress uses `Retry-After`; quota and rate-limit headers are on the responses. |
| Research-integrity tooling: trial counting, deflated Sharpe, overfitting probability, sealed test periods | Needs only your daily PnL (`/recordsets/daily-pnl`) and an honest count of trials, which the app keeps. |
| A dataset → settings advisor (universe, neutralization, decay, backfill windows, NaN handling) | Field metadata (coverage per universe, type, alpha and user counts) is in the API; documented priors exist per data category; a small, budgeted experiment can confirm them. |
| Pool-level tools: correlation map, pyramid and diversity planner, Genius progress, Osmosis allocator, SuperAlpha workbench | Daily PnL of your own alphas, the diversity endpoint, `PATCH /alphas/{id}` for Osmosis points, and the super-selection endpoint. |
| AI as critic, explainer, clerk and librarian (plus an MCP server so outside agents can use the same tools) | BRAIN's own docs recommend LLMs for Fast Expression → Python translation and for finding related fields. |
| A shared session, quota governor and ledger across the app, a CLI, a Python package and the MCP server | One Rust core, several front doors. |

## 2. Hard platform limits

These cannot be engineered away. The product is designed around them.

| # | Limit | Source | What we do about it |
| --- | --- | --- | --- |
| L1 | **No BRAIN data on your machine.** The data matrices (prices, fundamentals, every field) stay on WorldQuant's servers. BrainLabs gives consultants Python access to field values, but only inside BrainLabs. | BRAIN Labs; Brain Python Alphas; Consultant Dos and Don'ts ("do not distribute… BRAIN Elements") | We do not build a local BRAIN backtester. "Fast" means everything *around* a simulation: zero-wait UI, deduplication, batching, instant analytics on the outputs you already own. A local **Operator Lab** runs on synthetic or your own public data to teach operator semantics, and is labelled "not BRAIN". |
| L2 | **Positions are not exposed; only aggregates.** Through the documented API you get PnL, yearly stats, turnover, coverage, and the visualization breakdowns (by sector, industry and cap bucket), not per-instrument weights. | BRAIN API → record sets | Local re-implementations of tests that need positions (RankSharpe, the exact sub-universe test, weight concentration) are *estimates* used to explain results. Pass/fail always comes from `GET /alphas/{id}/check`. |
| L3 | **Every new insight that needs a simulation costs quota.** There is a daily simulation limit; duplicates count; multi-simulation children count. A warning appears below 1,000 remaining. | Understanding simulation limits | A quota governor with per-hypothesis budgets, semantic dedupe, and reuse of earlier results. Probes and advisor experiments run once per dataset and are cached permanently. The UI always shows what an action will cost in simulations. |
| L4 | **Throughput is capped by BRAIN, not by us.** About 3 concurrent simulations for regular users; consultants can run up to 8 concurrent multi-simulations of 2–10 alphas each, and all alphas in one batch must share region, delay, language and instrument type. SuperAlphas cannot be batched. | Consultant Simulation Features; BRAIN API `/simulations`; ACE notebook | The orchestrator packs compatible work into multi-simulations and never exceeds the limits the user's permissions allow. Our defaults sit below the maximum. |
| L5 | **Sessions expire, and biometrics need a human.** JWT expiry is at most 14,400 s (4 h). Depending on Genius level, biometric sign-in (Persona) is required every 4, 6, 12 or 24 h and has to be completed in a browser. Failed attempts can trigger a reCAPTCHA. | BRAIN API `/authentication`; Brain Genius (biometrics cadence) | "Never log in again" becomes: **never type credentials again while a session or a stored credential is valid**. Silent re-authentication with the OS-keychain credential; a guided biometric step with advance warning; the queue pauses and resumes without losing work. See [SESSION-AND-SECURITY.md](SESSION-AND-SECURITY.md). |
| L6 | **Access differs by person and over time.** Genius levels unlock about 50% / 61% / 78% / 100% of data fields and 45% / 63% / 78% / 100% of operators, plus extra regions. Consultants get a 10-year IS window, users get 5 years. Levels can go down and take access away. | Brain Genius; Parameters in the Simulation results | Nothing is hardcoded. Capabilities are discovered from `OPTIONS /simulations`, `/operators`, `/data-sets`, `/data-fields` and the permissions in `GET /authentication`. Features degrade gracefully for non-consultants. |
| L7 | **Submission rules change and the docs contradict themselves.** Examples: the D1 consultant Sharpe cutoff is written as 1.58 in one place and 1.59 in the IS-ladder table; the CHN D1 Sharpe cutoff appears as both 2.07 and 2.08, and the D0 one as 3.49 and 3.5. | Consultant Submission Tests; China Alphas; Finding Consultant Alphas | Thresholds live in a versioned, editable **rulebook** used only for explanations and pre-checks. The server's `/check` result always wins. When they disagree, the rulebook entry is flagged as stale. |
| L8 | **Parts of the API we rely on are not formally documented.** Correlations, `/check`, `/submit`, `PATCH /alphas`, `/data-sets`, `/data-fields`, `/operators` and super-selection appear in the official ACE library but not on the API documentation page. Listing your own alphas appears in neither. | BRAIN API page vs `ace_lib.py` | Contract tests against recorded fixtures, feature flags per endpoint, graceful degradation, and a Phase 0 spike to verify each endpoint before we depend on it. See [BRAIN-API.md](BRAIN-API.md). |
| L9 | **Production correlation is rationed** ("consultants may be limited to a certain number of correlation requests per hour") and needs the API. Self-correlation uses a four-year PnL window. | Finding Consultant Alphas; Clear these tests before submitting | A local self-correlation engine on your stored daily PnL gives instant estimates; the API is called only when you ask (an alpha's review or Check submission), never automatically. |
| L10 | **The IS window rolls forward two or three times a year.** Stored statistics go stale, and SuperAlpha results mix component IS and OS periods. | What is a SuperAlpha? | Every stored result records the IS window it was simulated on. The app flags stale comparisons and offers budgeted re-simulation of the alphas that matter. |
| L11 | **Visualization data expires after one week**, and turning it on slows simulations. | Visualization Tool | We fetch visualization record sets once, store them locally, and only request visualization where it saves a later simulation (the advisor uses cap-bucket Sharpe to choose a universe without extra runs). |
| L12 | **Python alphas are limited.** Matrix fields only; no GLB region, no vector fields, no multi-simulation; return must be a float32 vector; only `from brain.alphas import alpha` may be imported in the alpha cell. | Brain Python Alphas; How to translate Fast Expression into Python | A local pre-flight harness catches these errors before a remote simulation is spent. |
| L13 | **SuperAlpha combos can only be approximated locally.** The real combo works at position level (A × D × I), applies settings to the final weights, and caps the total operator count at 8,000. | Combo Expression; Selection Expression | The local combo simulator works at PnL level for triage and ranking only. The "Run selection" endpoint is cheap and exact for selection counts. |

## 3. Policy limits (terms of use and conduct)

These are not technical, but breaking them puts the user's account at risk, so they shape the product.

| # | Rule (paraphrased) | Source | Consequence for the product |
| --- | --- | --- | --- |
| P1 | Programmatic access is tolerated **at low intensity**; scripts must not put excessive load on the server. | How to Use the Brain Platform; Consultant Dos and Don'ts | Conservative defaults, honour `Retry-After` and rate-limit headers, a global token bucket, no background crawling, and a visible API-usage dashboard. |
| P2 | **No spidering or screen scraping.** | Consultant Dos and Don'ts | API only. The app never parses the BRAIN website. |
| P3 | **Do not share alpha code with anyone** (official teams excepted), and do not publish alpha details. | Consultant Dos and Don'ts | No community alpha pool, no cloud sync of expressions, no "share this alpha" button. "For everyone" means open tooling and better research method, not shared signals. Any future team mode works only inside official BRAIN teams, and only after WorldQuant confirms it is acceptable. |
| P4 | **Automation must still produce alphas that make financial sense.** The earlier guidance said not to use automation as a *source* of alpha ideas. The owner's decision (14 October 2026) is that WorldQuant now encourages automation; please replace this row's paraphrase with the current wording once you have it. | Consultant Dos and Don'ts (earlier wording); owner's decision | Automated search is a core feature, built as governed, pre-registered **campaigns** ([AUTOMATION.md](AUTOMATION.md), [ADR-0014](adr/0014-automation-as-governed-pre-registered-campaigns.md)). Candidates come from archetypes with an economic rationale, never from grammars that enumerate operators. Every automated simulation is counted and deflated against. Submission stays manual. |
| P5 | **Do not redistribute BRAIN materials** (documentation, data, "BRAIN Elements") without written permission. | Consultant Dos and Don'ts | The app ships no BRAIN documentation or field catalog. Each install pulls metadata from the user's own account at run time. The rulebook stores numbers and our own wording, with a source reference. |
| P6 | **Do not add noise to beat correlation tests**, and do not overfit by shortening the IS period, stacking parameters, or filtering signals. | Consultant Dos and Don'ts | These become lints and ledger warnings, not features. |
| P7 | Keep account credentials private. | Consultant Dos and Don'ts | Credentials live only in the OS keychain. They never reach the web view, logs, the AI provider or the MCP server. |

> **Before public distribution**, email BRAIN support describing the tool: a local, user-initiated,
> rate-limited client that does not scrape or share alphas. Ask for written confirmation. This is
> cheap insurance for every future user. See [ROADMAP.md](ROADMAP.md) → Phase 0.

## 4. Engineering limits

| # | Limit | Mitigation |
| --- | --- | --- |
| E1 | "Any OS" in practice means **Windows 10/11, macOS 12+ and mainstream Linux, on x86-64 and ARM64**. BSD, ChromeOS (outside its Linux container) and mobile are not targets. | Tauri 2 builds all six desktop targets from one codebase. |
| E2 | Tauri uses each OS's web view (WebView2, WKWebView, WebKitGTK). WebKitGTK on Linux is the slowest for heavy charts. | Canvas or WebGL charts (uPlot, custom heatmaps), virtualised tables, heavy maths in Rust. A Linux performance budget is checked in CI. |
| E3 | **Unsigned apps trigger warnings** (Gatekeeper on macOS, SmartScreen on Windows). Signing costs money and admin work: an Apple Developer ID, and a Windows certificate or Azure Trusted Signing. | Budgeted in Phase 12. Dev builds stay unsigned. |
| E4 | Auto-update needs signing keys and a release host. | Tauri updater with signed manifests on GitHub Releases. |
| E5 | The **`autohub-ui` package is marked `"license": "UNLICENSED"`** (private). | Fine for a private app. If Pitwall is open-sourced, the kit must be relicensed or re-implemented. The fonts (Barlow, Barlow Condensed, JetBrains Mono) are SIL OFL and fine. |
| E6 | The kit is **light-only** and built for a marketplace, not a data-dense workstation. It has no tables, charts, code editor, dialogs, tooltips or command palette. | We extend it in the same language: a derived "Night" theme and about 15 new components. See [UI.md](UI.md). |
| E7 | No official Anthropic SDK for Rust. | The Rust core calls the Claude Messages API over raw HTTPS behind a provider trait. See [AI.md](AI.md). |
| E8 | **Research agents read the open web.** arXiv and Semantic Scholar rate-limit anonymous use; many publishers block automated reads or put papers behind logins; the provider's own web search exists only where the provider offers it. | Sources Pitwall cannot open are dropped and said in the run's log; an abstract page is enough for a mechanism; the Scout works from what it could read. |
| E9 | **A full Chrome may hang when run headless** on a machine without a desktop session bus (seen in containers). | Chrome's headless shell is preferred when installed (`PITWALL_BROWSER` names any browser); a browser that hangs or fails falls back to a plain read after 40 s. |
| E10 | The research agents need an AI provider; there is no rules-only research run. | The run stops at the Scout and says so; the rest of Pitwall works without AI. |
| E11 | A page rendered in the headless browser loads its own scripts and images; requests those make are subject to the browser's own private-network protections, not Pitwall's checks (the page itself is checked). | The browser is used only for pages that read empty without it, with a throwaway profile (no cookies, no extensions, no saved sign-ins). |

## 5. Requests I changed or narrowed, and why

| You asked for | What I recommend instead | Why |
| --- | --- | --- |
| Session management with `.pkl` files | **OS keychain** (macOS Keychain, Windows Credential Manager, Linux Secret Service) for the credential and token, plus a typed, versioned session record in the local database. | Unpickling a file can execute arbitrary code, so a tampered `.pkl` is a code-execution hole. Pickle also stores secrets in plaintext, works only from Python, and breaks across library versions. ACE stores your password in plaintext JSON at `~/secrets/platform-brain.json`; we import it once and then offer to delete it. |
| "Never need to log in when a session exists" | Never type credentials while a session or a stored credential is valid. Biometric checks still need you in a browser on BRAIN's schedule. | L5. The app warns before the biometric window closes so it never interrupts a run unexpectedly. |
| "Cannot use the app while not logged in" | Done as asked: a hard gate enforced in the core. | Trade-off to accept knowingly: if BRAIN is down, the app is unusable, including reading your own notes. An optional "offline read-only" mode can be added later if you want it (it stays off unless you decide otherwise). |
| "Better than ace-studio" | A feature-by-feature comparison against ACE Studio 2.4.9, with every idea worth keeping adopted and its automated candidate generation deliberately left out. | See [ACE-STUDIO-COMPARISON.md](ACE-STUDIO-COMPARISON.md). |
| AI that "decides the best universe or neutralization" for a dataset | **Statistics decide; AI explains.** The advisor combines documented priors, the field's measured properties, your own out-of-sample history, and an optional, pre-registered experiment of about a dozen simulations. AI writes the explanation and challenges it. | A model picking settings from vibes is parameter fitting with extra steps. See [SETTINGS-ADVISOR.md](SETTINGS-ADVISOR.md). |
| Rust or C++ | **Rust** throughout the core. | Memory safety without a garbage collector, first-class async networking, one toolchain that cross-compiles to all targets and to WASM (for in-editor linting), and native Tauri integration. C++ would bring no advantage here. |

## 6. Unknowns to settle in the Phase 0 spikes

Items marked **(observed)** were answered by reading ACE Studio's code (see
[ACE-STUDIO-COMPARISON.md §4](ACE-STUDIO-COMPARISON.md#4-what-ace-studio-settled-about-the-brain-api)).
They still get a confirming spike, but we can build against them now.

1. Does re-authenticating with a password reset the biometric clock, or only a Persona check?
2. Does a new `POST /authentication` invalidate tokens held by other processes (app vs CLI vs Python)?
   **(observed: it can.** Single-flight, cross-process refresh is required.)
3. What is the exact endpoint and pagination for listing your own alphas (simulated and submitted)?
   **(observed:** `/users/self/alphas` with `limit`, `offset`, `order`, `hidden`, `status`, `type` and
   `dateCreated` range filters, a versioned `Accept` header, and a practical ~1,000-offset ceiling worked
   around by bisecting date windows.)
4. Does `/data-fields` support filtering by dataset and full pagination beyond `limit=50`?
   **(observed:** `dataset.id=<id>` with `limit` / `offset`.)
5. What are the field names for `maxPosition`, SuperAlpha component activation, and the Python `lookback` in the simulation payload?
6. Does `GET /alphas/{id}` include out-of-sample statistics, and how often are they updated?
7. Which rate-limit headers appear on which endpoints, and what HTTP status is returned when the limit is exceeded?
   **(partly observed:** `429` with `Retry-After` values as long as 3,600 s on evidence endpoints.)
8. Are ETags or `If-Modified-Since` honoured for catalog endpoints, so syncs can be incremental?
9. Is per-instrument data (positions or weights) available anywhere in the API for your own alphas?
