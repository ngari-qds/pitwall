# Pitwall vs ACE Studio 2.4.9

ACE Studio 2.4.9 (No-Osmosis build) is a serious piece of work: about 45,000 lines of Python and
TypeScript, 287 backend tests, Alembic migrations, a signed and downgrade-protected updater, a redacting
support collector, and a carefully reasoned research philosophy. Pitwall should take its best ideas
openly. This page records what it does, where Pitwall agrees and differs, the defects found while
reading it, and the facts it settled about the BRAIN API.

Read from the source archive `ace-studio-2.4.9.zip`: `README.md`, `docs/`, `backend/app/**`,
`backend/vendor/**`, `frontend/src/**`.

## 1. The one real difference: who proposes candidates

ACE Studio automates candidate **generation**. LLM generation (Alpha Lab), template field-substitution
sweeps (Template Studio), genetic mutation and crossover with Pareto selection (Evolution Lab), and an
autonomous controller that can "create speculative metadata-grounded hypotheses, generate typed
candidates, simulate evidence … and reallocate strategy budget" (AutoPilot, Research Controller).

It does this with more care than most tools: frozen seeds, canonical ASTs, previews before spending
simulations, explicit budgets, and honest notes that in-sample search is not evidence. But these are the
features BRAIN's conduct guidance used to warn about ("do not use automation as a source for generating
alpha ideas"), and the first plan left them out.

**Update (14 October 2026):** automation is now a core goal ([ADR-0014](adr/0014-automation-as-governed-pre-registered-campaigns.md)).
Pitwall adopts the idea of automated generation and improves the accounting
([AUTOMATION.md](AUTOMATION.md)):
- campaigns are pre-registered and versioned;
- every try is a ledger trial, deflated against its whole family;
- candidates come from archetypes with an economic rationale, chosen by a bandit rewarded for surviving
  gates rather than for IS Sharpe;
- every candidate leaves a funnel trail and a dossier;
- all work resumes after a crash.

Genetic mutation over operator trees stays out, because it produces expressions with no economic
story.

Everything else is shared ground, and ACE Studio got a lot of it right.

## 2. Feature parity

Verdicts: **Adopt** (take the idea as is), **Improve** (take it and fix a weakness), **Pitwall-only**
(new in Pitwall), **Drop** (deliberately not ported).

| Area | ACE Studio 2.4.9 | Pitwall | Verdict |
| --- | --- | --- | --- |
| App shape | Local FastAPI server on `127.0.0.1:8766` + browser (Vite in dev); PyInstaller `onedir` build, Windows-first | Single native process (Tauri 2) with no open port; six signed desktop targets | Improve |
| Login gate | Frontend shell not mounted; backend returns `401 SESSION_REQUIRED`; pre-auth allowlist; destructive "Sign out & lock" | Same gate enforced in the core with a capability token; same Sign out & lock semantics | Adopt |
| Session storage | `~/secrets/session.pkl` (**unpickled at startup**); BRAIN password in plaintext `platform-brain.json`; LLM keys in plaintext `ace_keys.json` | OS keychain for password, token and AI keys; typed session record; imports and offers to delete the plaintext files | Improve |
| Biometrics | Two-step web flow (begin → open URL → finish); warns that re-authentication can invalidate the active session | Same flow plus advance warning before the biometric window closes, single-flight refresh across processes | Adopt + improve |
| Catalog | Concept stored once, availability per (instrument, region, delay, universe); resumable persisted sync plans; request ceiling; missing-only / stale-only refresh; JSON backup | Adopts the concept/availability split and resumable plans | Adopt |
| Data Explorer | Filters, semantic retrieval, field intelligence, date coverage, MATRIX / VECTOR / GROUP awareness | Same, plus local embedding search, catalog diffs, field dossiers from probes | Adopt + improve |
| Market Transfer Lab | Exact field intersections across regions and D0/D1, persisted studies | Becomes **Transfer Studies** in Phase 7 (region-agnostic and D0/D1 work) | Adopt |
| Hypotheses | Mechanism, expected sign, horizon, falsification rule, data requirements; revisions; notebook | Same fields, plus budgets, kill criteria and a sealed test period; trials counted per hypothesis | Adopt + improve |
| Candidate generation | LLM generation, templates, Evolution Lab, AutoPilot, autonomous controller | Campaigns: archetypes with rationale, bandit over archetype × data, AI proposer; every try counted and deflated; funnel trail and dossiers (see [AUTOMATION.md](AUTOMATION.md)). No genetic programming over operator trees | Improve |
| Alpha replication by ID | Extracts the durable mechanism from one of your alphas and checks transfer to new fields | AI feature in Phase 10: mechanism extraction from your own alphas, every proposal a counted trial | Adopt |
| Expression identity | Canonical AST fingerprint + configuration fingerprint; "Alpha DNA" structural family | Canonical hash in `pw-fx`; structural family added and used as a second view of effective N | Adopt |
| Simulation cache | Fresh / Prefer cache / Cache only modes | Same three modes; Prefer cache is the default | Adopt |
| Multi-simulation failures | Retries only the failed child; successful siblings never resubmitted | Same | Adopt |
| Long `Retry-After` | Evidence requests use deadlines and never sleep through an hour-long `Retry-After` | Governor defers the item and keeps the queue moving | Adopt |
| Job durability | Background threads in memory (lost on process exit) except catalog and AutoPilot checkpoints | Every job journalled; resumes by polling saved `Location` URLs | Improve |
| Exactly-once | Honestly documents that an in-flight request whose response never arrived cannot be guaranteed exactly-once | Same limit, made explicit; reconciliation by matching the canonical hash against alphas created after the send time | Adopt the honesty |
| Gates | Internal pass gate (Sharpe 2.69 / 1.58, Fitness 1.5 / 1.0, turnover < 0.70); clearly labelled as not a promise | Rulebook for explanations; server `/check` decides | Adopt |
| Inversion candidates | Strong negative results kept as "inversion candidates"; the negation must be simulated before it counts | Same, and the negation is counted as a selection trial | Adopt + improve |
| Test-period retention | Pairs a full-period run with a test-period run; signed retention labels (≥ 80% strong, 60–80% moderate) | Sealed holdout protocol, plus these retention labels on the unsealed view | Adopt + improve |
| Overfitting statistics | Block bootstrap, PSR, DSR, CSCV PBO | Same set, implemented to the published formulas (section 3) | Improve |
| Robustness | Evidence matrix kept decomposed (no single opaque score); sensitivity lab; expression debugger with sub-expression simulation | Same principle; plateau, ablation, ladders, rank test | Adopt |
| Research memory | Failure motifs by region and structural family; reproducibility capsule (version, seed, snapshots) | Capsule fields added to every trial (app, rulebook and catalog-snapshot versions) | Adopt |
| My Alphas | All-history ledger beyond the 1,000-offset limit by bisecting time windows | Same technique in Phase 2 sync | Adopt |
| Portfolio | Pareto frontier, diversified builder, portfolio evolution, combined-PnL backtest | Pool map and HRP-style allocation; no evolutionary search over portfolios | Improve / Drop the evolution |
| Osmosis | Removed from this build; earlier builds maximised combined Sharpe with SLSQP on two years of PnL | Shrinkage + HRP on OS-period PnL, change limits per week (Phase 8) | Improve |
| SuperAlpha | Separate selection / combo vocabulary, validation, previews | Same separation in `pw-fx` scopes, plus a PnL-level combo simulator | Adopt |
| Operator Atlas | Live signatures, examples, user notes; bundled offline seed | Operator catalog from the account; user notes; **no bundled BRAIN content** | Adopt (without bundling) |
| LLM providers | OpenAI-compatible, Anthropic, Google SDKs; deterministic-call cache | Provider trait (Claude default, local models); privacy modes; transmission log | Improve |
| Updates | Ed25519 signed manifests, pinned keys, downgrade and replay protection, rollback snapshot | Tauri signed updater **plus** downgrade / replay protection and rollback (Phase 12) | Adopt |
| Support reports | User-triggered, redacted, preview of the exact payload before sending | Same preview pattern for opt-in crash reports | Adopt |
| Performance | Own review found repeated DB initialisation, no row virtualisation, ~556 kB eager bundle, WebGL backgrounds (three.js, ogl, postprocessing), DB under OneDrive | Virtualised tables from day one; route-level code splitting; no decorative WebGL; warns if the data folder is inside a synced folder | Improve |
| Design | "Terminal-corporate" amber-on-graphite theme | Your AutoHub design language, Day and Night, WCAG AA | Different by design |

## 3. Defects found while reading the code

Shared constructively; several of these are easy to fix in ACE Studio too.

1. **Deflated Sharpe in robustness evidence is always ≈ 1.0.**
   `experiment_core/robustness.py` calls
   `deflated_sharpe(sr, n=len(series), trials=max(1, len(series)))`, where `sr` is BRAIN's
   **annualised** Sharpe and `n` is the number of **daily** observations. Two errors compound: the
   number of trials is set to the number of PnL days, and an annualised ratio is tested against a daily
   sample size. Reproduced with the same formulas at n = 2,520:

   | BRAIN Sharpe | ACE "deflated Sharpe" | Correct daily PSR vs 0 |
   | --- | --- | --- |
   | 0.30 | 1.000000 | 0.83 |
   | 0.80 | 1.000000 | 0.99 |
   | 2.00 | 1.000000 | 1.00 |

   Fix: convert to a daily ratio (`SR / sqrt(252)`), use the number of *strategy trials* in the family,
   and pass the measured skewness and kurtosis of the series.

2. **The DSR formula is a simplification.** The expected maximum uses `Φ⁻¹(1 − 1/(N + 1)) / sqrt(n − 1)`,
   i.e. the null variance of a single Sharpe estimate and no Euler–Mascheroni term, instead of the
   variance across the actual trials as in Bailey & López de Prado (2014). Skewness and kurtosis default
   to normal everywhere.

3. **The PBO is an approximation.** `cscv_pbo` evaluates at most 32 rotated contiguous half-splits, not the
   C(S, S/2) combinations of CSCV. It says so in its docstring; the UI should too.

4. **`pickle.load` on the session file.** A tampered `session.pkl` executes code when ACE starts. Together
   with the plaintext password and AI-key files, this is the main security gap.

5. **A local HTTP server holds an authenticated BRAIN session.** I found CORS for the dev origin, but no
   allowlist on the `Host` header. CORS does not stop DNS-rebinding attacks or simple cross-site requests
   to `127.0.0.1`. Worth adding a strict Host check and a per-launch token. Pitwall avoids the open port
   entirely.

6. **Jobs live in process memory.** Closing the backend loses running work, except where a feature wrote
   its own checkpoints.

## 4. What ACE Studio settled about the BRAIN API

These answers move several Pitwall unknowns (see [LIMITATIONS.md §6](LIMITATIONS.md#6-unknowns-to-settle-in-the-phase-0-spikes))
from "verify" to "observed in ACE Studio". They still get confirmed in the Phase 0 spike.

| Question | What ACE Studio's code does |
| --- | --- |
| How to list your own alphas | `GET /users/self/alphas?limit=50&offset=…&order=-dateCreated&hidden=true\|false&status!=UNSUBMITTED&type=REGULAR&dateCreated>=…&dateCreated<…` with header `Accept: application/json;version=4.0` |
| Pagination ceiling | A practical ~1,000-offset limit. ACE bisects the date window whenever `count > 900`. |
| Field pagination and dataset filter | `GET /data-fields?…&dataset.id=<id>&limit=<n>&offset=<k>` with the same versioned `Accept` header; occasional bodies without `results` are retried. |
| Account activity | `/users/self/activities/simulations`, `/submissions`, `/pyramid-alphas`, `/pyramid-multipliers`, `/operators`, `/data-fields`, `/data-sets`, and `/users/self/alphas/summary`. Some return 403 / 404 on some accounts, so availability is probed and remembered. |
| Does re-authenticating invalidate other sessions? | ACE warns that it can. Pitwall's single-flight, cross-process refresh is therefore required, not optional. |
| Long waits | Evidence endpoints can answer `429` with `Retry-After: 3600`. |
| Daily simulation limit | ACE's overview shows "remaining out of 5,000". The real limit still comes from the headers. |

## 5. What Pitwall adds that ACE Studio doesn't have

- Native single-process desktop app on six targets, no localhost server, keychain secrets.
- A hypothesis-first ledger in which every simulation (including ones made on the website) is a counted
  trial, with deflated Sharpe, effective N, PBO and paired Sharpe tests computed to the published
  formulas.
- Sealed holdouts with contamination tracking.
- The settings advisor with pre-registered decision rules ("statistics decide, AI explains").
- A Fast Expression compiler in Rust shared by the editor (WASM), the language server, the CLI and the
  Python package.
- A crash-safe journalled queue with a governor that respects quota, rate limits and concurrency across
  every front door.
- Personal IS → OS calibration that measures whether your habits, and Pitwall's features, actually help.
- WCAG AA in both themes, virtualised data from the start, performance budgets enforced in CI.

## 6. Migrating from ACE Studio

Pitwall imports ACE Studio's data (see [ROADMAP.md](ROADMAP.md) epic 2.8): on first run in the
welcome flow, any time in Settings → From ACE Studio, or with `pitwall import-ace [folder]` (it says
what it would import; `--yes` imports). It finds ACE Studio folders in the usual places under your home
folder, or takes the folder you name. ACE Studio's files are only read. Importing again adds only rows
added since the last import.

- `data/ace_studio_v2.db`, `sim_results`: each simulation becomes a trial under an "Imported from ACE
  Studio" hypothesis, dated when ACE Studio ran it, with ACE Studio's metrics and alpha id, so your
  earlier search counts in the deflated Sharpe and the effective number of trials. Only the settings
  ACE Studio recorded are kept (scope and neutralization; decay and truncation when present), and an
  imported trial is never reused as a stand-in for a new simulation. SuperAlphas (`selection -> combo`)
  are recognised. Expressions Pitwall cannot parse are listed and left out.
- `template_assets`: templates, with `{field}` and `{field2}` mapped to `{f1}` and `{f2}`; a template with
  any other slot is listed and left out.
- `saved_hypotheses`: drafts (idea, mechanism, sign, horizon, falsification as kill criteria) that you can
  complete and seal.
- `~/secrets/ace_keys.json`: AI keys move into the OS keychain and their providers are set up (Claude
  becomes the default when no provider had a key). Pitwall then offers to delete the plaintext key file
  and `~/secrets/platform-brain.json`; the BRAIN password in it is never read, as you sign in to Pitwall
  yourself.
- `~/secrets/session.pkl` is **never read** (it would have to be unpickled). You sign in once instead.
- Not imported yet: hypothesis revisions, notebook entries, ACE Studio's catalog tables (Pitwall fetches
  the catalog from BRAIN) and operator notes.
