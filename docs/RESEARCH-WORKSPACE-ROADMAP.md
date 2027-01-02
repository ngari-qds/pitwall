# Pitwall research workspace roadmap

See the [Pitwall Research Pilot roadmap](RESEARCH-PILOT-ROADMAP.md) for the app-wide research agent.

## What is available today

**Repair and comparison update.** Alpha Repair surfaces BRAIN failures and warnings on cached unsubmitted runs or runs above Pitwall’s potential threshold. Its scope filters and alternating scope order make it easier to review different regions, delays and universes. Test the inverse first for a negative non-CHN run. Use China Factor Lab for CHN sign tests. Refresh submission checks after verifying the saved direction. Queue selected controls, then open Compare performance to compare the original and repair on the same dates. Start with exposure, turnover and drawdown changes. Expand optional holdout and factor controls only when the question needs them. BRAIN remains the source of check status and thresholds. [WorldQuant Quantcepts, *How to Assess an Alpha*](https://www.youtube.com/watch?v=GwmJNyRA-0k)

**Implementation update.** Alpha Repair has an inbox and access from the sidebar, alpha detail, screening, Queue results and submission review. The inbox reads saved BRAIN failures and omits recorded trust exclusions by default. Selected repairs can be queued explicitly. Experiment Compare, available from Research, Decorrelation and Pool map, combines saved settings and structural overlap with actual shared daily P&L. Data Health reports catalog ages, missing P&L, field coverage and known impacted alphas. The Problems drawer now includes System Health. The account menu includes workspace shortcuts and Appearance can regenerate the per-account quota-ring doodle.

Experiment Compare currently provides signed Pearson, exponential-weighted correlation, lead–lag by matched observation offset, common losses, downside and lagged stress states, distance correlation, and deterministic moving-block intervals for paired daily changes. The factor comparison fits ordinary and robust regressions and a first-principal-component diagnostic on prior observations. The shadow comparison replaces the original in a scope-matched reference book, with a fixed diagonal covariance sensitivity and an optional prior-sample cluster-balanced comparison. It does not change allocations. Supply the actual held-out dates when interpreting the results as out of sample. Coverage, shape and source requirements are stricter than a simple comparison of cumulative P&L.

**Open dependencies.** Full holdings and execution overlap require authorized record schemas. Data Health shows explicit template field references and scoped campaign field or dataset selections. Automatically selected and inherited dependencies still need execution lineage. DCC requires a held-out comparison that improves over the exponential-weighted baseline. Continue measuring the larger-catalog performance and visual behavior on installed builds.

Open **Alphas → select an alpha → Repair checks**. The **Repair submission checks** drawer reads saved BRAIN failures, shows the measured value and limit when available, and offers a diagnosis and compatible variants. For an unsubmitted candidate, start with **Alphas → Screen unsubmitted**, then open the result. If no failures are shown, use **Review & submit** to fetch the submission checks, then reopen **Repair checks**.

Subuniverse failures have specific suggestions. High and low turnover have different suggestions. A two-year Sharpe failure goes through the general performance branch today. Expression variants depend on the saved alpha type, settings, fields, and available operators. The panel proposes experiments and opens variants in Workbench. A new simulation and the corresponding BRAIN check establish whether a repair worked.

## 1. Make Alpha Repair easy to find

- Add **Alpha Repair** as an Alphas subpage, with a sidebar shortcut, a failed-check badge on the alpha list, and entry points from the alpha detail, unsubmitted screening, Queue results, and the submission checklist. Keep the existing drawer as the in-context entry point.
- Show the original check name, measured value, threshold, source, and last fetched time. Give pending, missing, stale, failed, and ignored their own states. Use trusted candidates by default and make exclusions inspectable.
- Give two-year Sharpe a dedicated diagnosis showing recent versus earlier performance, coverage, and flat or sparse periods. For subuniverse failures, compare the same signal across market slices and show breadth and concentration when available. For turnover, compare a small decay or update-frequency sweep at comparable settings. Route leakage, units, missing data, and account eligibility to the relevant investigation.
- Let users select a few variants, queue them together, compare with the original, and recheck on BRAIN. Keep lineage, simulation costs, and impact on other checks. Require an explicit action for simulation and submission.

## 2. Add panels that answer distinct questions

| Panel | Where it belongs | What it answers |
| --- | --- | --- |
| **Alpha Repair** | Alphas | Which check failed, why might it have failed, and what is the smallest useful retest? |
| **Evidence & Robustness** | Alpha detail and Research | Which years, regimes, and universes carry the result? How much of the comparison is genuinely out of sample? |
| **Experiment Compare** | Research | What changed from the parent, and did it help under comparable settings? Show expression and settings diffs, matched PnL, and a trade-off table. |
| **Signal Families** | Portfolio → Pool map | Which alphas share datasets, economic exposures, positions, or PnL? Extend the existing pool view with cluster membership and side-by-side evidence. |
| **Data Health** | Data | Which fields are stale, sparse, missing, or unavailable in this scope? Show impacted templates, missions, and alphas. |
| **System Health** | Account menu | Is a delay coming from BRAIN, the queue, the AI provider, or this PC? Extend Problems with lightweight diagnostics for memory pressure, disk headroom, and background activity. |

## 3. Build decorrelation in order of evidence and cost

### First pass

- **Matched-date comparisons** using daily PnL. Add lead–lag overlap, common loss days, downside and regime correlation, and paired block-bootstrap intervals for the change from the original. Show shared dates, sample size, and uncertainty. Never zero-fill missing days. [Stationary bootstrap](https://users.ssc.wisc.edu/~bhansen/718/Politis%20Romano.pdf) · [Extreme correlation](https://solnik.people.ust.hk/Articles/A6-JoFLongin.pdf)
- **Small expression edits** through branch removal, partial neutralization, and matched-peer spreads by industry, size, or liquidity where those data exist. Generate a few interpretable variants, deduplicate them, and preserve lag, scope, and baseline settings when possible. [Statistical Arbitrage in the U.S. Equities Market](https://math.nyu.edu/~avellane/AvellanedaLeeStatArb20090616.pdf)
- **Family-level screening** using correlation clusters, shared fields and datasets, and portfolio marginal contribution. Keep directional correlation visible. Show the incumbent a variant could replace and whether a candidate adds diversification to the pool at comparable risk. [Mantegna](https://arxiv.org/abs/cond-mat/9802256) · [Tasche](https://arxiv.org/abs/0708.2542)

### Second pass

- **Walk-forward factor residuals** using a small known factor set, robust regression as a comparison, and lagged fit parameters. Offer a principal-component residual as a diagnostic after the simpler factor model. Report factor exposure removed and whether correlation rebounds out of sample. [Factor Models for Alpha Streams](https://arxiv.org/abs/1406.3396)
- **Nonlinear dependence** using distance correlation on a shortlist. Add trade or holdings overlap by side, name, and date when authorized position data exists. Keep structural overlap available when daily PnL is missing, with the evidence source visible. [Distance covariance](https://arxiv.org/abs/1010.0297)
- **Allocation with covariance shrinkage** using scope-specific matrices, cluster weight caps, and shadow comparisons before any live allocation. Use an exponentially weighted correlation estimate as a simple dynamic baseline. Consider DCC only if it improves held-out evidence over that baseline. [Ledoit and Wolf](https://www.ledoit.net/ole1_abstract.htm) · [Engle](https://escholarship.org/uc/item/56j4143f)

Evaluate each method against the original on the same held-out dates. Report correlation to the relevant reference pool, Sharpe, turnover, drawdown, breadth, and expression cost. Rank with the simplest passing candidate visible. Keep core methods deterministic and usable without an LLM. BRAIN checks remain the submission authority.

## 4. Organize the sidebar and account avatar

- **Link separators** should be faint, inset hairlines inside a section, with little vertical spacing. **Section separators** should span farther, use a stronger border token, and have more space above and below. Keep the active accent rail visually distinct, provide tooltips in collapsed mode, and verify contrast in both light and dark themes.
- **Default navigation** should keep Pit Wall, Mission Control, Workbench, Research, Queue, Alphas, Portfolio, and Data. Add Alpha Repair as the first new shortcut. Offer Competitions, Experiment Compare, Data Health, and Signal Families as optional pins or group shortcuts. Put System Health, Settings, Notifications, and Appearance in the account menu. Expose every destination through command search and honor feature locks for all shortcuts.
- **Account doodles** should use a locally generated random seed saved per BRAIN account. Render a small set of geometric strokes and an accessible accent palette in the center of the simulation quota ring. The avatar stays stable across restarts, changes with the account, and can be regenerated under Appearance. Keep the account ID and quota text accessible in collapsed mode. Generate it locally without an image service and keep the visual seed separate from credentials.

## Suggested release order

1. Ship the Alpha Repair entry points, failed-check filters, and separate two-year Sharpe diagnosis. Add the two separator styles and the optional avatar.
2. Ship Experiment Compare with matched-date PnL, branch ablation, lead–lag overlap, and uncertainty intervals.
3. Extend Pool map and Data with Signal Families, Data Health, and holdings overlap where available. Add System Health to the account menu.
4. Add advanced factor and allocation methods after verifying measurable out-of-sample gains over the simpler methods. Measure responsiveness with a large alpha catalog and keep local PnL analysis off the UI thread.

## 5. China Alpha Factor Lab (owner only)

The first slice is **Workbench → China Factor Lab**. Inspect a cached regular CHN equity alpha, generate a final-expression sign inverse, and compare it with a separately simulated and saved inverse. The lab checks body and complete saved settings, then compares directly sourced daily P&L on shared dates after the owner confirms compatible additive units. It previews simple, deduplicated variants whose data fields are present in the matching scope and which pass the local expression compiler. This slice consumes zero simulations and makes no claims about CHN entitlement, exchange execution or realized holdings.

The [living CHN research plan](CHINA-ALPHA-FACTOR-LAB.md) tracks all ten research families, their data gates and falsification tests, initial experiment costs, integration work, and the requirements for protected jobs and artifacts. The first follow-up is a data and simulator capability audit on the owner account. Compare already-cached runs before requesting new ones. Evolve the lab independently from the public Alpha Repair, Experiment Compare and Decorrelation features.
