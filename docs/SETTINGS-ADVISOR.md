# The Settings Advisor ("Setup Sheet")

You asked for a tool that can look at a dataset and decide the best universe, neutralization or any
other setting. This is that tool, built so that it does **not** become parameter fitting.

**Principle: statistics decide, AI explains.** A recommendation moves away from the documented prior
only when evidence beats noise. Every simulation the advisor spends is counted, cached and reused.

## 1. What it produces

For a dataset or field, in a given region and delay, the **Setup Sheet** contains:

| Setting | Example value | Basis chip | Reason (one line) |
| --- | --- | --- | --- |
| Universe | TOP3000 (verify on TOP1000) | DATA | Coverage is 95% in TOP3000; cap-bucket Sharpe is spread evenly, so the sub-universe margin is comfortable. |
| Neutralization | SECTOR | PRIOR + TESTED | Option surface fields are priced sector by sector; sector beat market by 0.31 ± 0.12 across both base signals. |
| Decay | 0–2 | PRIOR | Medium-speed field; turnover is already within the band. |
| Truncation | 0.08 | PRIOR | Recommended range 0.05–0.10. |
| Backfill window | `ts_backfill(x, 5)` | DATA | The field updates daily and has short gaps; long backfills inject stale values. |
| Lookback windows | 60–63 for changes | DATA | Field is pre-smoothed; 5-day deltas mostly measure noise. |
| NaN handling | OFF | PRIOR | Avoids ambiguous zeros with `ts_zscore`. |
| Pasteurization | ON | PRIOR | Default; switch off only with deliberate `pasteurize()` use. |
| Max Trade / Max Position | per region rule | RULE | Mandatory in ASI, JPN, HKG, KOR, TWN. |
| Risk neutralization to try next | SLOW (low turnover) | PRIOR | Then compare retention with SLOW_AND_FAST. |

The basis chips are `RULE` (hard constraint), `PRIOR` (documented guidance), `DATA` (the field's measured
properties), `YOURS` (your own out-of-sample history) and `TESTED` (a pre-registered experiment). Each
recommendation carries a confidence (high, medium, low) and a **"don't tune"** list: settings where
evidence says the choice does not matter, so searching them only adds trials.

## 2. Five layers of evidence

### L0: Hard rules (`RULE`)

From the rulebook. Never overridden.

- Field availability per region, delay and universe (catalog). Which delays and regions exist comes from
  `OPTIONS /simulations`, not from documentation, since the docs disagree with themselves (D0 is listed
  for USA, EUR and CHN in one article, while another describes JPN D0).
- Max Trade must be ON in ASI, JPN, HKG, KOR and TWN.
- GLB is D1 only. Region-agnostic alphas are D1 only, use SMALL / MEDIUM / LARGE universes, cannot turn
  on max-trade and max-position together, and need fields present in at least two regions.
- IND caps turnover at 40%. Python alphas read matrix and group fields (not vector fields) and cannot run in GLB.
- Fast-D1 fields (`*_fast_d1`) exist only in USA, run at delay 1, and must beat their D1 twin.
- Legal ranges: integer decay ≥ 0; truncation between 0 and 1.

### L1: Documented priors (`PRIOR`)

Versioned in the rulebook with source references. Examples:

| Data category | Prior neutralization |
| --- | --- |
| Fundamental, analyst, earnings, short interest | Industry |
| News, social media | Subindustry (industry if the news is broad) |
| Insiders, sentiment | Industry or subindustry |
| Institutions | Sector or industry |
| Options | Market or sector (ratio-to-SPY or ratio-to-ETF fields: market) |
| Price-volume | Market or sector (industry or subindustry often hurt) |
| Macro | Sector, market or industry |
| Model | Depends on subcategory: test it |

Other priors: in multi-country regions (EUR, ASI, GLB, AMR), neutralize by country first, then use
`group_cartesian_product(country, industry)` in code. Use larger groups in small liquid universes and
smaller groups in large illiquid ones. Truncation 0.05–0.10. Windows of 5, 10 or 21 for fast signals and
63, 121 or 252 for slow ones. D0 and high-turnover signals belong in liquid universes (TOP1000, TOP2000,
TOPSP500, MINVOL10M). Choose risk neutralization by turnover: SLOW for low turnover, FAST or
SLOW_AND_FAST for high turnover, and test STATISTICAL separately. Regional notes: KOR and HKG turnover
below 30%; TWN margin at least 10 bps; AMR needs margin; CHN needs higher returns; JPN has weak momentum
and strong seasonality; EUR TOPCS1600 performance should come from the top 40% by capitalization.

### L2: The field's measured properties (`DATA`)

Free metadata first, then cheap probes.

| Evidence | How | Cost |
| --- | --- | --- |
| Coverage per universe | Query `/data-fields` for each universe in the region | 0 simulations |
| Type (MATRIX / VECTOR / GROUP), date coverage, description | Catalog | 0 |
| Crowding: alpha count, user count; dataset value score; pyramid multiplier; theme | Catalog | 0 |
| Update frequency | Probe `ts_std_dev(x, N) != 0 ? 1 : 0` at N = 5, 22, 66, compared with coverage | 3 |
| Non-zero coverage, bounds, median, distribution | The other documented probes (`x != 0`, `abs(x) > X`, `ts_median(x, 1000) > X`, `scale_down` bands) | 3–6 |
| Group concentration and cap profile | One base-signal simulation with visualization ON: `coverage-by-sector`, `sharpe-by-capitalization` | 1 |

Probes run with neutralization NONE and decay 0, as BRAIN's own guide suggests. They are batched into a
single multi-simulation where possible and **cached per field × region × delay forever**. The result is
the field's **dossier**. A **quick dossier** costs 2 simulations (the frequency probe at N = 22 and
N = 66; coverage comes free from metadata); the full dossier adds the remaining probes. For large datasets,
one representative field per family of near-identical fields is probed by default. Frequency then drives backfill and window choices:

| Update frequency class | Backfill | Change windows |
| --- | --- | --- |
| Intraday / daily, dense | none, or ≤ 5 | 5–21 |
| Weekly | 10–20 | 21–63 |
| Monthly | 22–66 | 63–126 |
| Quarterly | 66–126 | 252 |

### L3: Your own history (`YOURS`)

For your submitted alphas that have out-of-sample data, Pitwall estimates the OS retention per
(data category × neutralization × universe size) cell, using empirical Bayes shrinkage toward the L1
prior so that thin cells don't swing the result. This answers "what has generalised **for you**", which
is better evidence than any in-sample comparison.

### L4: A pre-registered experiment (`TESTED`, optional)

Run only when L1–L3 leave a real choice open, and only with your approval of the stated cost.

**Design.** The point is to test settings for *the data*, not to tune an alpha.

- Two mechanical **base signals** per field: a level, `rank(ts_backfill(x, b))`, and a change,
  `ts_zscore(ts_backfill(x, b), w)`, with `b` and `w` from the frequency class. No hand-crafted logic.
- The sign comes from your hypothesis if you have one. Otherwise results are scored by |Sharpe| and the
  sign is reported as undetermined (sign is a degree of freedom too).
- Factor 1, neutralization: at most four candidates from L1.
- Factor 2, universe: decided mostly from the free cap-bucket profile; at most two candidates confirmed.
- Decay and truncation stay at prior values. They are not tuned at dataset level.
- Sequential fractional design: 2 signals × 4 neutralizations on the primary universe (one
  multi-simulation of 8), then the top two neutralizations × 2 universes × 2 signals (8 more). About 16
  simulations, once per dataset, reused by every future alpha on it.

**Decision rule, fixed before results arrive.**

1. Score each setting by its **minimum** Sharpe across the two base signals (maximin), so a setting
   cannot win on one lucky signal.
2. Move away from the prior **only** if the paired difference (Jobson–Korkie / Memmel test on daily PnL)
   exceeds one standard error on both signals. Otherwise keep the prior and mark the setting
   "don't tune".
3. For universe: prefer the **largest liquid** universe whose estimated sub-universe margin is positive
   and whose coverage is at least 70%. When Sharpe is comparable, prefer liquidity (capacity, the robust
   universe tests).
4. Report confidence: high (rules + data + test agree), medium (two agree), low (prior only).

Trials are logged as `advisor` kind under an advisor run. They never count toward your alpha's selection
family, and the advisor's own family is reported with its own deflated statistics.

## 3. Worked examples (what the sheet would say)

**Option6 implied volatility, USA, D1.** Coverage is about 95%, matrix only. Surface fields (slope,
level, curvature) → SECTOR; `*ivspyratio*` / `*ivetfratio*` fields → MARKET (the cross-asset adjustment
is already done). Backfill 5 days at most; forecast-R² fields are dense and need none. Change windows
around 60; don't stack `ts_mean` on constant-maturity fields; avoid `ts_corr` between mechanically linked
fields. Suggested gate: `trade_when(ts_mean(opt6_fcstr2imp, 60) > 0.5, signal, -1)`, flagged by the
"no exit" lint so you add an exit condition. Universe: TOP3000 for research, confirm on TOP1000 and
TOPSP500.

**A quarterly fundamental dataset, GLB, D1.** RULE: D1 only; sub-geography Sharpe ≥ 1 in AMER, APAC and
EMEA. PRIOR: country first, then `group_cartesian_product(country, industry)` in code; use ratios or
time-series normalisations because of currency and scale differences. DATA: quarterly updates → backfill
66–126, windows of 252. Universe: TOP3000 for iteration speed, MINVOL1M or TOPDIV3000 for final runs.
The sheet adds a per-geography breakdown to the result card.

**A news vector dataset, USA.** RULE: vector fields must go through a `vec_*` reducer
(`vec_count` for intensity, `vec_avg` for tone). DATA: raw turnover of the reducer is often 130–200% →
smooth with decay or `ts_decay_linear` / `ts_rank`. PRIOR: SUBINDUSTRY. Liquid universe (TOP1000 or
TOP2000) because of turnover. If a `_fast_d1` twin exists, the sheet schedules the D1 comparison BRAIN
requires and checks margin > 4 bps.

## 4. Where AI fits

The AI explains the sheet in plain language, points out conflicts between layers ("your history
disagrees with the prior for analyst data in EUR"), proposes which prior applies to unusual datasets
(for example, model datasets whose subcategory suggests a fundamental nature), and drafts the dossier
narrative. It cannot change the decision rule, the evidence, or the budget.

## 5. How we know the advisor works

- **Retrospective validation**: among your alphas with out-of-sample history, compare OS retention for
  settings that match the advisor's recommendation with those that don't. This is reported in the app
  and recalculated as OS data arrives.
- **Cost accounting**: simulations spent by the advisor vs simulations saved later (dedupe plus "don't
  tune" settings you no longer search).
- **Calibration of confidence**: high-confidence recommendations should agree with your OS history more
  often than low-confidence ones. If they don't, the confidence model is wrong and is shown as such.
