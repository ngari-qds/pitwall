# Research integrity: the core of Pitwall

Most alpha tooling makes it faster to try things. Trying more things makes the best in-sample Sharpe
look better whether or not anything real was found. Pitwall's main job is the reverse: **make every
simulation count, and make the cost of searching visible**, so what you submit holds up out of sample.

This follows BRAIN's own guidance: ground every alpha in an economic idea you can explain in a minute;
keep it simple; use reasonable parameters (5, 20, 60, 120, 252, not 37 or 14); check sub-universe,
super-universe and other regions; improve by refining the idea, not by adding parameters; and don't
use automation as a source of ideas. Pitwall turns that guidance into mechanics.

## 1. The Research Ledger

Every simulation belongs to a **hypothesis**, written before the first simulation.

### Hypothesis card

| Field | Prompt shown to you | Why it matters |
| --- | --- | --- |
| Idea | "Explain it to a colleague in one minute." | BRAIN's own test of an economic foundation. |
| Mechanism | "Why is this mispriced, and who is on the other side?" | Separates an anomaly story from a data-mining story. |
| Data rationale | "Why these fields? What do they measure?" | Required later for Power Pool descriptions anyway. |
| Expected sign | Long high / long low | A sign chosen *after* seeing results is a hidden extra trial. |
| Horizon class | Fast (1–5 days) / medium / slow (20–60+ days) | Compared later with the realised PnL horizon. A mismatch is an overfitting smell, per BRAIN's PnL Realization Horizon article. |
| Expected turnover band | < 10%, 10–20%, > 20% | Same reason, and it ties to Osmosis turnover buckets. |
| Scope | Regions × delays you intend to test | Declares the search space up front. |
| Kill criteria | For example "base version Sharpe < 0.8 in two neutralizations → stop" | Stops sunk-cost research. |
| Budget | Maximum simulations for this hypothesis | Pre-commitment against grinding one idea. |
| Test period | For example `P2Y` (consultants, 10-year IS) or `P1Y` (users) | Enables the sealed holdout (section 4). |
| Source | Paper, observation, your own prior work | Provenance. |

Hypotheses have a status: draft → active → parked / killed / graduated. A killed hypothesis keeps its
trials, because failed searches are part of the denominator.

### Trials

Every simulation is a **trial** row (see [DATA-MODEL.md](DATA-MODEL.md)) with lineage (`parent_trial_id`)
and a **kind**:

| Kind | Meaning | Counts towards selection N? |
| --- | --- | --- |
| `selection` | A variant you might choose. | **Yes** |
| `diagnostic` | A robustness check you committed not to pick from (plateau neighbour, ablation, universe ladder). | No, unless you later pick it. It is then converted to `selection` and N is recomputed. |
| `probe` | A data-characterisation simulation (dossier). | No |
| `advisor` | A pre-registered settings experiment. | Counted in the advisor's own family, not in your alpha's. |
| `confirm` | A re-simulation of an already-chosen variant (for example after the IS window rolls). | No |

Alphas simulated on the BRAIN website are imported during sync and attached to a hypothesis (or to
"Unfiled"), so trial counts stay honest even when you work outside the app.

## 2. Integrity metrics

All are computed locally from daily PnL (`/recordsets/daily-pnl`) and the ledger. Sharpe here is the
**daily** (non-annualised) ratio; BRAIN's Sharpe is `sqrt(252) × IR`. We convert back and forth
explicitly.

| Metric | Definition | Shown as |
| --- | --- | --- |
| Sharpe standard error | Non-normal-adjusted (Lo 2002; Mertens 2002): `SE ≈ sqrt((1 − γ₃·SR + (γ₄ − 1)/4 · SR²) / T)`, with γ₃ skewness and γ₄ kurtosis of daily PnL. | A ± band next to every Sharpe. |
| Probabilistic Sharpe (PSR) | `Φ((SR − SR₀)·sqrt(T − 1) / sqrt(1 − γ₃·SR + (γ₄ − 1)/4 · SR²))`: the probability that the true Sharpe exceeds SR₀. | Percentage. |
| **Deflated Sharpe (DSR)** | PSR evaluated at SR₀ = the expected maximum Sharpe of N unskilled trials: `SR₀ = sqrt(V[SRₙ]) · ((1 − γ)·Φ⁻¹(1 − 1/N) + γ·Φ⁻¹(1 − 1/(N·e)))`, with γ ≈ 0.5772, N = effective selection trials in the hypothesis family, and V the variance of their Sharpes (Bailey & López de Prado 2014). | **"IS Sharpe 2.10 → deflated 0.71 (N = 34 effective)"** on every result card. |
| Effective number of trials | Trials are correlated, so N counts clusters of trial PnLs, not raw count. Optimal-number-of-clusters clustering (López de Prado & Lewis 2019), cross-checked with the eigenvalue participation ratio `(Σλ)² / Σλ²`. | "34 effective of 61 trials" |
| **Probability of backtest overfitting (PBO)** | Combinatorially symmetric cross-validation (Bailey, Borwein, López de Prado & Zhu 2017): split the daily PnL matrix of a family's selection trials into S = 16 blocks; for each of the C(16, 8) = 12,870 train/test splits, take the best train trial and find its rank in test. PBO is the share of splits where that rank falls below the median. | Gauge 0–100%, with the performance-degradation scatter. |
| Minimum track record length | Observations needed for PSR ≥ 95% at the observed SR. | "Needs 3.1 years; has 8.0." |
| Haircut Sharpe | Multiple-testing-adjusted Sharpe (Harvey & Liu 2015) using Holm or BHY on the family's p-values. | Secondary view for the sceptical. |
| Paired Sharpe difference | Is variant B really better than A? Jobson–Korkie test with the Memmel (2003) correction, using the two daily PnL series and their correlation. | "B beats A by 0.12 ± 0.19: not significant." Shown whenever you compare two variants. |

Requirements: at least two selection trials for DSR, at least four for PBO, and daily PnL fetched for
each (API calls, not simulations, cached forever).

**As built (v0.1): DSR before daily PnL.** `pitwall alphas integrity <id>` and the Alphas screen's
integrity panel already deflate every synced alpha against its expression family (all alphas you own
with the same structure, whatever their fields and constants, including ones made on the website). Until
daily PnL is synced (v0.2) they work from BRAIN's annualised IS Sharpe, assume normal daily returns over
1,260 trading days, and count every family member as an independent trial. The first two assumptions
flatter the result (real PnL has fat tails); the third is strict (variants are correlated, so the true N
is smaller). Every assumption is printed next to the number. The formula is pw-quant's
`deflated_from_annual`, checked against an independent scipy computation.

**As built (v0.2): exact DSR from daily PnL.** Once an alpha's daily PnL is synced (`pitwall alphas pnl`,
or the app's Sync PnL / Fetch daily PnL), the same command and panel switch to the exact computation
and label it "from daily PnL":

- PSR and DSR use the alpha's own daily PnL moments: its Sharpe, skewness and (Pearson) kurtosis over
  every synced day.
- The spread of the family's Sharpes uses each member's daily Sharpe where its PnL is synced, and its
  annualised IS Sharpe ÷ √252 otherwise.
- The number of trials is the **participation ratio** of the correlation matrix of the members' daily
  PnL, date-aligned over the last 1,008 shared days. That is (Σλ)² / Σλ² of its eigenvalues, which
  equals k² / Σρᵢⱼ² for k members. Members without synced PnL are added as independent tries, which
  keeps the estimate strict. At most 400 members enter the matrix; the rest also count as independent.

The assumptions list states the observation count, the moments, the effective N and how many members
were counted as independent, so the figure can always be reproduced.

## 3. Robustness instruments

Each instrument states its **simulation cost before running**. All runs are `diagnostic` trials.

| Instrument | What it does | Cost |
| --- | --- | --- |
| **Plateau map** | For each numeric parameter in the AST (windows, thresholds), simulates the neighbours on a canonical grid `5, 10, 21, 42, 63, 126, 252`. Plateau score = worst neighbour / centre. Flags knife-edge parameters. | 2 per parameter, batched |
| **Ablation** | Generates simplified variants from the AST: drop one additive or multiplicative term, unwrap one operator. Shows which parts carry the PnL. Dead parts are candidates for removal (Occam; BRAIN rewards fewer operators and fields per alpha). | 1 per removable node, capped |
| **Universe ladder** | Liquidity profile from visualization `sharpe-by-capitalization` (free if visualization was on), optionally confirmed on smaller universes. Estimates the sub-universe test margin with `0.75 · sqrt(sub/universe) · SR`. | 0–3 |
| **Neutralization ladder** | Market → sector → industry → subindustry (or country → country×industry in multi-country regions). Reports the stability of Sharpe across the ladder, not just the best rung. | 3–4 |
| **Risk and investability retention** | Ratio of risk-neutralised to raw Sharpe, and of investability-constrained to raw Sharpe, from the stats BRAIN already returns. BRAIN recommends ranking alphas by these ratios. | 0 |
| **Rank test** | `rank(alpha)` must keep a positive Sharpe (BRAIN's RankSharpe test and EUR TOPCS1600 guidance). Detects value-level fragility. | 1 |
| **Time stability** | Yearly stats, the recent-two-year Sharpe, and the IS-ladder margin per rung, computed locally from daily PnL with the rulebook thresholds. | 0 |
| **Horizon check** | Realised PnL horizon (from daily PnL autocorrelation of the alpha's returns) vs the declared horizon class. | 0 |
| **Delay and region transfer** | D0 alphas should keep some D1 performance. Fast-D1 alphas are compared with their D1 twin (BRAIN requires the Fast-D1 version to be better). Ideas are re-tested in other regions, which is BRAIN's strongest robustness signal. | 1 each |

## 4. Sealed holdout protocol

BRAIN's Test Period setting (the final 0–5 years of IS for users, 0–6 years for consultants) splits
statistics into train and test without changing the simulation. Pitwall turns it into a real holdout:

1. **Seal.** When a hypothesis becomes active, it gets a test period (for example `P2Y`). Every trial is
   simulated with that same `testPeriod`.
2. **Hide.** The UI shows train statistics only. Test-period statistics, and the test segment of every
   PnL chart, are masked. The data is stored, just not shown.
3. **Freeze.** You choose a final candidate and record why (a `decision` row).
4. **Unseal.** A one-way event. Test statistics appear, side by side with what the train period
   predicted (including deflated Sharpe).
5. **Contamination.** Any new selection trial on that hypothesis after unsealing is marked
   `post_unseal`. The holdout is "spent", and the result card says so.

BRAIN's hidden semi-out-of-sample period (the latest two years) stays the final arbiter after
submission. BRAIN only lets you submit with the test period shown, which fits step 4.

## 5. Personal calibration (closing the loop)

Once submitted alphas accumulate out-of-sample history, Pitwall measures **your own IS → OS
retention**:

- Retention `r = SR_OS / SR_IS` per alpha with at least six months of OS data. The median and spread
  are shown, by data category, region, horizon class, and **by origin**: with or without AI help, with
  or without advisor settings, with or without a sealed holdout.
- Every new result card shows "Expected OS Sharpe ≈ r̃ × IS Sharpe", with shrinkage toward a prior when
  your history is short.
- This is the north-star metric. It tells you, from your own data, whether a habit or a Pitwall feature
  actually helps.

## 6. Research hygiene lints

These run in the editor (from `pw-fx`) and on result cards. Severity is info, warning or error. Each
can be dismissed with a reason, which is logged.

| Lint | Trigger | Source of the rule |
| --- | --- | --- |
| Non-canonical window | A window outside a configurable canonical set (default: 1–3, 5, 10, 20–22, 40–42, 60–66, 120–126, 250–252, 500–504, 756, 1000) | BRAIN: restrict parameter search to simple, reasonable values |
| Branch heavy | More than two `if_else` or ternary branches | BRAIN: too many if/else is overfitting |
| Size multiplier | `rank(cap)`, `rank(-assets)`, `1 - rank(cap)` and similar | BRAIN: hurts the sub-universe test |
| Sequential neutralization | `group_neutralize(group_neutralize(x, a), b)` | BRAIN: the second partially undoes the first; use `group_cartesian_product` |
| Unneutralized | Settings neutralization `NONE` with no `group_neutralize` in the code | BRAIN: always pick a neutralization |
| Ambiguous zero | NaN handling `ON` with `ts_zscore`, `ts_rank` and similar | BRAIN: NaN becomes 0, which is indistinguishable from "at mean" |
| No exit | `trade_when(event, alpha, -1)` | BRAIN: use exit triggers (stop-loss) with `trade_when` |
| Vector misuse | A vector field used without a `vec_*` reducer | BRAIN: the most common simulation error |
| Unit mismatch | Adding price to volume, and similar | BRAIN unit handling |
| Window vs update frequency | `ts_delta(x, 5)` on a quarterly field (mostly zeros) | Field dossier frequency class |
| Cross-dataset blend without rationale | More than one dataset category and no rationale on the hypothesis | BRAIN: don't bolt one source onto another without economic sense |
| Dataset-specific | For example a long `ts_mean` on already-smoothed Option6 constant-maturity fields; more than 5 days of backfill on Option6; `ts_corr` between mechanically related Option6 fields | BRAIN Option6 dataset guide; extensible by you |
| Power Pool / ATOM eligibility | Operator count (excluding `ts_backfill` / `group_backfill`) above 8, more than 3 unique non-group fields, more than one dataset | BRAIN Power Pool and ATOM rules |

## 7. Pre-submission checklist

The single fire-orange **Submit** button stays disabled until each item is green or explicitly waived
with a written reason:

1. A hypothesis is attached, and its idea fits in a minute.
2. The holdout is unsealed and the test period looks consistent with train.
3. Every server check passes (`GET /alphas/{id}/check`).
4. Deflated Sharpe ≥ 0.95 (configurable), or the reason it is lower is recorded.
5. No knife-edge parameters (plateau) and no dead terms (ablation), or each is acknowledged.
6. Self-correlation confirmed by the API: below 0.7, or Sharpe at least 10% above every correlated alpha.
7. Production correlation checked (consultants).
8. Merged-performance impact (`before-and-after-performance`) reviewed.
9. A description is written. It is mandatory for Power Pool (at least 100 characters: idea, data
   rationale, operator rationale) and for SuperAlphas (selection and combo descriptions).
10. "Is this the best version?" Sibling trials are listed with paired-difference tests. BRAIN advises
    against submitting the first passing version, and also against polishing one idea for too long.

## 8. Quality KPIs (computed locally, never uploaded)

| KPI | Direction |
| --- | --- |
| Median IS → OS Sharpe retention of submitted alphas | ↑ (north star) |
| Submissions per 1,000 simulations ("yield"; BRAIN exposes your yield rate to other consultants' SuperAlpha selections) | ↑ |
| Effective selection trials per submitted alpha | ↓ at equal or better retention |
| Share of submissions with a hypothesis written before the first trial | → 100% |
| Share of submissions with deflated Sharpe ≥ 0.95 | ↑ |
| Median self-correlation of new submissions; pyramids covered; distinct fields and operators overall | correlation ↓, coverage ↑ |
| Average distinct operators and fields per alpha (lower is better in BRAIN's Genius tie-breakers) | ↓ |
| Duplicate simulations prevented | Reported |

## 9. What we will deliberately not build

- Ungoverned generation: grammar enumeration or genetic programming over operators, or generators
  whose tries are not counted. (Governed automation is built: see [AUTOMATION.md](AUTOMATION.md).
  Archetypes carry an economic rationale, every try is a trial, and deflation covers the whole search.)
- Fine-grained brute-force grids over windows, decays, truncations and neutralizations. Refinement
  uses the canonical grid and looks for plateaus, not peaks.
- Automatic submission.
- Noise injection or "decorrelation tricks" to beat correlation tests.
- Shortening the IS period, or filtering signals to make a backtest look better.

These break BRAIN's conduct rules, and they make research worse.
