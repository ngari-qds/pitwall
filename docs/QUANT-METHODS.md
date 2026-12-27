# Deterministic alpha and allocation research

| Method | Hypothesis and comparison |
| --- | --- |
| Ratio to a related field | Relative value between fields with comparable units. Compare the raw ratio, its change, and its rank. Measure missing coverage and check denominator stability. |
| Difference and crossover | A signed spread or deviation from a trailing mean can isolate change from the level. Compare with the same fields and ranking settings. |
| Change divided by volatility | Standardise a move by its own recent variation. Compare with raw change and check low-volatility instruments for unstable weights. |
| Simple field, lookback or neutralization change | Test whether different data, horizons or peer groups reduce PnL overlap. The field and settings changes can preserve expression complexity. |
| Quality and correlation weighting | Use risk-adjusted return, downside variation and a peer-correlation penalty. Compare with equal weights and inverse volatility on identical candidate pools. |
| Correlation-aware portfolio sizing | Compare equal risk, hierarchical risk parity, OS-based weights and the existing holdout-tested optimiser separately by region and delay. Review weighted absolute inner correlation, points concentration, turnover and holdout Sharpe together. |

Use daily or weekly windows for liquid price and volume data, and longer windows for sparse or quarterly
data. In the same region and delay, match dates and account for differing universes. Prefer common
out-of-sample dates for portfolio judgments. Use in-sample quality as a fallback for alphas with sparse or
unavailable OS evidence and keep that distinction in the allocation report. Keep the evaluation
period separate from the period used to choose parameters and weights.

Equal weighting is a baseline for every scope because fitted weights can be sensitive to
estimation error. Hierarchical risk parity uses clusters of similar returns to spread the risk budget.
Pitwall uses covariance shrinkage in existing optimisers. Compare allocation methods against equal and
inverse-volatility weights over the same holdout and check the result across several windows before
choosing a method for a scope. [Equal-weight benchmark](https://academic.oup.com/rfs/article-abstract/22/5/1915/1592901)
[Hierarchical risk parity](https://papers.ssrn.com/sol3/abstract_id=2708678)
[Covariance shrinkage](https://www.ledoit.net/Improved_JEF2003.pdf)

## Layered alpha discovery

The deterministic candidate path adapts scoped matrix or vector fields, chooses a lookback that fits the field's cadence, and compiles each candidate against the available operators. Risk-adjusted drift can add backfill and output bounding. Relative acceleration compares the movement of two cross-sectional ranks over short and long windows. Template Studio exposes these patterns for explicit field and dataset binding. The campaign generator records its chosen method and uses existing experiment outcomes to update its search. [Formulaic alpha research](https://arxiv.org/abs/1601.00991), [predictor interactions in empirical asset pricing](https://www.nber.org/papers/w25398)

SuperAlpha combo generation can compare fast and slow return evidence, size weights against the more volatile horizon, or penalise peer crowding across two correlation windows. Reducers must receive data derived from `self_corr`. Candidate generation checks the operator catalogue and syntax. Simulation and shared PnL are the evidence for the resulting portfolio. [Dynamic combinations of formulaic alphas](https://arxiv.org/abs/2406.18394), [complementarity in factor discovery](https://arxiv.org/abs/2306.12964)

Start the November Osmosis review from the OS summary metrics. Run the portfolio checks after daily PnL is available. Rank correlation and recent Pearson can disagree with full-window Pearson. Joint loss frequency adds a separate downside observation. A narrower recent window makes regime changes more visible and makes the estimate less stable.
