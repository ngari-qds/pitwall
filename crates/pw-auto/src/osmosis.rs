//! Osmosis allocation over your submitted alphas (ROADMAP 8.3): every method side by side on the
//! same date-aligned daily PnL, a recommendation with its reasons, a weekly limit on how much moves,
//! plans you keep, and applying the points through the session with a dry run first.

use std::collections::{BTreeMap, BTreeSet};

use pw_quant::Moments;
use pw_quant::osmosis::{self, Allocation, AlphaInput, Constraints, Method};
use pw_session::{SessionError, SessionManager};
use pw_store::catalog::ScopeKey;
use pw_store::knowledge::OsmosisPlan;
use pw_store::osmosis::OsmosisAlpha;
use pw_store::{Store, StoreError, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The test period every method is scored on (the last six months of the two-year window).
pub const TEST_DAYS: usize = 126;

#[derive(Debug, thiserror::Error)]
pub enum OsmosisError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, OsmosisError>;

/// What to compare and under which rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub constraints: Constraints,
    pub methods: Vec<Method>,
    /// Largest share of the scope's points that may move in one week (0.5 = half).
    pub max_change: f64,
    /// Allocate to the scope's SuperAlphas too. Off: regular alphas only (the main allocation);
    /// SuperAlphas holding points now are cleared with every other holder.
    #[serde(default)]
    pub include_super: bool,
    /// The tiered pick: only this many alphas get points, out-of-sample quality first (an
    /// out-of-sample Sharpe above 0 with returns above turnover and drawdown), then in-sample
    /// quality (BRAIN's Sharpe and fitness bars, the same returns test), then the rest by their
    /// Sharpe and fitness percentiles. `None`: every alpha.
    #[serde(default)]
    pub pick: Option<usize>,
    /// The correlation cap: the set is thinned (least correlated with the others first) so no two
    /// alphas' daily PnL correlate more than this. `None`: no cap.
    #[serde(default)]
    pub max_correlation: Option<f64>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            constraints: Constraints::default(),
            methods: all_methods(),
            max_change: 0.5,
            include_super: false,
            pick: None,
            max_correlation: None,
        }
    }
}

/// Every method, none removed: the comparison shows them all.
pub fn all_methods() -> Vec<Method> {
    vec![
        Method::optimised_2y(),
        Method::OsBased { min_days: 63 },
        Method::Hrp,
        Method::EqualRisk,
        Method::EqualWeight,
        Method::MaxSharpe,
        Method::TurnoverBuckets,
        Method::Blend {
            methods: vec![Method::optimised_2y(), Method::Hrp, Method::EqualRisk],
        },
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodResult {
    pub method: Method,
    pub label: String,
    pub allocation: Option<Allocation>,
    pub error: Option<String>,
    /// Annualised Sharpe of the weighted book on the last [`TEST_DAYS`] days.
    pub recent_sharpe: Option<f64>,
    /// Share of the scope's points this allocation moves compared with now.
    pub moved: Option<f64>,
    /// Mean absolute pairwise correlation of the daily PnL of the alphas this method allocates: how
    /// alike the chosen set is (lower is more diverse). `None` with fewer than two allocated alphas
    /// or too little shared history.
    pub inner_correlation: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub scope: ScopeKey,
    pub label: String,
    pub alphas: Vec<OsmosisAlpha>,
    /// Submitted alphas without daily PnL synced (excluded until synced).
    pub missing_pnl: Vec<String>,
    pub results: Vec<MethodResult>,
    pub recommended: Option<usize>,
    pub why: Vec<String>,
    /// Points the scope holds now, as last synced.
    pub current_total: i64,
    /// The next weekly lock (Sunday 23:59 New York time; used from seven days later).
    pub next_lock: String,
}

/// Days since 1970-01-01 for a `YYYY-MM-DD` prefix.
pub fn parse_day(s: &str) -> Option<i32> {
    let s = s.get(..10)?;
    let y: i64 = s.get(..4)?.parse().ok()?;
    let m: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i32::try_from(era * 146_097 + doe - 719_468).ok()
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

/// The next Sunday 23:59 in New York (taken as UTC−5) after `now_ms`, as `YYYY-MM-DD 23:59 ET`.
pub fn next_lock(now_ms: i64) -> String {
    let local_days = (now_ms / 1000 - 5 * 3600).div_euclid(86_400);
    // 1970-01-01 was a Thursday; Sunday is weekday 3 in this count.
    let weekday = (local_days + 4).rem_euclid(7); // 0 = Sunday
    let until_sunday = (7 - weekday) % 7;
    let (y, m, d) = civil(local_days + until_sunday);
    format!("{y:04}-{m:02}-{d:02} 23:59 ET")
}

/// Allocator inputs for a scope, from the stored daily PnL: its live regular alphas, and its
/// SuperAlphas when `include_super`. Returns the inputs, every live alpha of the scope (both kinds),
/// and the allocated ones that have no daily PnL.
pub fn inputs(
    store: &Store,
    scope: &ScopeKey,
    include_super: bool,
) -> Result<(Vec<AlphaInput>, Vec<OsmosisAlpha>, Vec<String>)> {
    let alphas = store.osmosis_alphas(scope, pw_sync::pnl::PNL)?;
    let mut out = Vec::new();
    let mut missing = Vec::new();
    for a in alphas.iter().filter(|a| include_super || a.kind != "SUPER") {
        match store.series(&a.alpha_id, pw_sync::pnl::PNL)? {
            Some(s) if !s.days.is_empty() => out.push(AlphaInput {
                id: a.alpha_id.clone(),
                days: s.days.clone(),
                pnl: s.values.clone(),
                os_start: a.os_start.as_deref().and_then(parse_day),
                turnover: a.turnover,
                investability_ratio: a.investability_ratio,
            }),
            _ => missing.push(a.alpha_id.clone()),
        }
    }
    Ok((out, alphas, missing))
}

/// Annualised Sharpe of `weights` applied to the inputs over their last `last_n` shared days.
pub fn book_sharpe(inputs: &[AlphaInput], weights: &[(String, f64)], last_n: usize) -> Option<f64> {
    let days: BTreeSet<i32> = inputs.iter().flat_map(|a| a.days.iter().copied()).collect();
    let tail: Vec<i32> = days
        .into_iter()
        .rev()
        .take(last_n)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let first = *tail.first()?;
    let mut book: BTreeMap<i32, f64> = tail.iter().map(|d| (*d, 0.0)).collect();
    for (id, w) in weights {
        let Some(a) = inputs.iter().find(|a| &a.id == id) else {
            continue;
        };
        for (d, v) in a.days.iter().zip(&a.pnl) {
            if *d >= first
                && let Some(slot) = book.get_mut(d)
            {
                *slot += w * v;
            }
        }
    }
    let values: Vec<f64> = book.into_values().collect();
    Moments::of(&values).map(|m| m.annual_sharpe())
}

/// Share of `total` points that move between two allocations.
pub fn moved(current: &BTreeMap<String, i64>, next: &[(String, u32)], total: u32) -> f64 {
    let mut ids: BTreeSet<&str> = current.keys().map(String::as_str).collect();
    ids.extend(next.iter().map(|(id, _)| id.as_str()));
    let diff: i64 = ids
        .into_iter()
        .map(|id| {
            let a = current.get(id).copied().unwrap_or(0);
            let b = next
                .iter()
                .find(|(x, _)| x == id)
                .map(|(_, p)| i64::from(*p))
                .unwrap_or(0);
            (a - b).abs()
        })
        .sum();
    diff as f64 / (2.0 * f64::from(total.max(1)))
}

/// Moves at most `cap` of the points toward `target`, keeping exact totals.
pub fn limit_change(
    current: &BTreeMap<String, i64>,
    target: &[(String, u32)],
    cap: f64,
    total: u32,
) -> Vec<(String, u32)> {
    let m = moved(current, target, total);
    let current_total: i64 = current.values().sum();
    if m <= cap || current.is_empty() || current_total != i64::from(total) {
        return target.to_vec();
    }
    let lambda = (cap / m).clamp(0.0, 1.0);
    let mut ids: Vec<String> = current.keys().cloned().collect();
    for (id, _) in target {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    let weights: Vec<f64> = ids
        .iter()
        .map(|id| {
            let a = current.get(id).copied().unwrap_or(0) as f64;
            let b = target
                .iter()
                .find(|(x, _)| x == id)
                .map(|(_, p)| f64::from(*p))
                .unwrap_or(0.0);
            a + lambda * (b - a)
        })
        .collect();
    let keep: Vec<usize> = (0..ids.len()).filter(|i| weights[*i] >= 0.5).collect();
    let points = osmosis::to_points(&keep.iter().map(|i| weights[*i]).collect::<Vec<_>>(), total);
    keep.into_iter().map(|i| ids[i].clone()).zip(points).collect()
}

/// Every method on one scope, with a recommendation.
/// An alpha's tier for the pick: 1 out-of-sample quality, 2 in-sample quality, 3 the rest.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tiered {
    pub alpha_id: String,
    pub tier: u8,
    /// Within the tier: the average of its Sharpe and fitness percentiles (0 to 1).
    pub quality: f64,
    pub why: String,
}

/// Each alpha's tier and quality, best first.
pub fn tiers(store: &Store, ids: &[String]) -> Result<Vec<Tiered>> {
    let mut rows = Vec::new();
    for id in ids {
        let is = store.alpha_metric(id, "is")?.unwrap_or_default();
        let os = store.alpha_metric(id, "os")?;
        let clean = |m: &pw_store::alphas::Metrics| {
            let r = m.returns.unwrap_or(f64::NEG_INFINITY);
            r > m.turnover.unwrap_or(0.0) && r > m.drawdown.unwrap_or(0.0).abs()
        };
        let (tier, why) = match &os {
            Some(o) if o.sharpe.is_some_and(|x| x > 0.0) && clean(o) => (
                1,
                format!(
                    "out of sample: Sharpe {:.2}, returns above turnover and drawdown",
                    o.sharpe.unwrap_or(0.0)
                ),
            ),
            _ if is.sharpe.is_some_and(|x| x >= 1.25)
                && is.fitness.is_some_and(|x| x >= 1.0)
                && clean(&is) =>
            {
                (
                    2,
                    format!(
                        "in sample: Sharpe {:.2}, fitness {:.2}, returns above turnover and drawdown",
                        is.sharpe.unwrap_or(0.0),
                        is.fitness.unwrap_or(0.0)
                    ),
                )
            }
            _ => (
                3,
                "neither out-of-sample nor in-sample quality: ranked by Sharpe and fitness".to_string(),
            ),
        };
        rows.push((
            id.clone(),
            tier,
            is.sharpe.unwrap_or(0.0),
            is.fitness.unwrap_or(0.0),
            why,
        ));
    }
    let pct = |vals: Vec<f64>, x: f64| {
        if vals.len() <= 1 {
            return 1.0;
        }
        vals.iter().filter(|v| **v < x).count() as f64 / (vals.len() - 1) as f64
    };
    let sharpes: Vec<f64> = rows.iter().map(|r| r.2).collect();
    let fits: Vec<f64> = rows.iter().map(|r| r.3).collect();
    let mut out: Vec<Tiered> = rows
        .into_iter()
        .map(|(alpha_id, tier, sh, fi, why)| Tiered {
            quality: (pct(sharpes.clone(), sh) + pct(fits.clone(), fi)) / 2.0,
            alpha_id,
            tier,
            why,
        })
        .collect();
    out.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.quality.total_cmp(&a.quality))
            .then_with(|| a.alpha_id.cmp(&b.alpha_id))
    });
    Ok(out)
}

/// The inputs the options keep: the tiered pick, then the correlation cap; and what was left out.
pub fn narrow(
    store: &Store,
    inputs: Vec<AlphaInput>,
    options: &Options,
) -> Result<(Vec<AlphaInput>, Vec<String>)> {
    let mut why = Vec::new();
    // Never allocate to an alpha whose out-of-sample record is already bad: it has proved weak
    // live, and allocating to it wastes the scope's points. Alphas not yet out of sample are kept
    // (they are judged in-sample). This always runs, whatever the pick and correlation options.
    let mut bad_os = 0usize;
    let mut inputs = inputs;
    inputs.retain(|a| match store.alpha_metric(&a.id, "os").ok().flatten() {
        Some(os) => {
            let clean = os.returns.unwrap_or(f64::NEG_INFINITY) > os.turnover.unwrap_or(0.0)
                && os.returns.unwrap_or(f64::NEG_INFINITY) > os.drawdown.unwrap_or(0.0).abs();
            let good = os.sharpe.is_some_and(|s| s > 0.0) && clean;
            if !good {
                bad_os += 1;
            }
            good
        }
        None => true,
    });
    if bad_os > 0 {
        why.push(format!(
            "{bad_os} alpha(s) left out for a weak out-of-sample record (negative Sharpe, or returns below turnover or drawdown)."
        ));
    }
    if options.pick.is_none() && options.max_correlation.is_none() {
        return Ok((inputs, why));
    }
    let ids: Vec<String> = inputs.iter().map(|a| a.id.clone()).collect();
    let ranked = tiers(store, &ids)?;
    let mut order: Vec<String> = ranked.iter().map(|t| t.alpha_id.clone()).collect();
    if let Some(cap) = options.max_correlation {
        let (aligned, rows) = pw_quant::frontier::align(&inputs);
        if aligned.len() >= 2 && rows.len() >= 20 {
            let corr = pw_quant::frontier::correlations(&rows);
            let at = |id: &str| aligned.iter().position(|x| x == id);
            // Least correlated with the rest first, within each tier.
            let avg = |i: usize| {
                corr[i]
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, c)| c.abs())
                    .sum::<f64>()
                    / (aligned.len() - 1) as f64
            };
            let tier = |id: &str| ranked.iter().find(|t| t.alpha_id == id).map_or(3, |t| t.tier);
            order.sort_by(|a, b| {
                tier(a)
                    .cmp(&tier(b))
                    .then_with(|| at(a).map_or(1.0, avg).total_cmp(&at(b).map_or(1.0, avg)))
            });
            let mut kept: Vec<String> = Vec::new();
            let mut dropped = 0;
            for id in order {
                let ok = match at(&id) {
                    Some(i) => kept.iter().filter_map(|k| at(k)).all(|j| corr[i][j].abs() <= cap),
                    None => true,
                };
                if ok {
                    kept.push(id);
                } else {
                    dropped += 1;
                }
            }
            if dropped > 0 {
                why.push(format!(
                    "The correlation cap of {cap:.2} left out {dropped} alpha(s) whose daily PnL follows one already kept."
                ));
            }
            order = kept;
        }
    }
    if let Some(n) = options.pick
        && order.len() > n
    {
        let tier = |id: &str| ranked.iter().find(|t| t.alpha_id == id).map_or(3, |t| t.tier);
        order.sort_by(|a, b| {
            let qa = ranked
                .iter()
                .find(|t| &t.alpha_id == a)
                .map_or(0.0, |t| t.quality);
            let qb = ranked
                .iter()
                .find(|t| &t.alpha_id == b)
                .map_or(0.0, |t| t.quality);
            tier(a).cmp(&tier(b)).then_with(|| qb.total_cmp(&qa))
        });
        let tiers_kept: Vec<u8> = order.iter().take(n).map(|id| tier(id)).collect();
        why.push(format!(
            "The tiered pick keeps {n} of {}: {} by out-of-sample quality, {} by in-sample quality, {} by Sharpe and fitness.",
            order.len(),
            tiers_kept.iter().filter(|t| **t == 1).count(),
            tiers_kept.iter().filter(|t| **t == 2).count(),
            tiers_kept.iter().filter(|t| **t == 3).count()
        ));
        order.truncate(n);
    }
    let keep: BTreeSet<String> = order.into_iter().collect();
    Ok((inputs.into_iter().filter(|a| keep.contains(&a.id)).collect(), why))
}

/// The efficient frontier of a scope's alphas (from their daily PnL), with the tangency portfolio
/// and the greedy best n; `None` with fewer than two alphas sharing 60 days.
pub fn frontier(
    store: &Store,
    scope: &ScopeKey,
    include_super: bool,
) -> Result<Option<pw_quant::frontier::Frontier>> {
    let (inputs, _, _) = inputs(store, scope, include_super)?;
    Ok(pw_quant::frontier::frontier(&inputs, 30))
}

pub fn compare(store: &Store, scope: &ScopeKey, options: &Options) -> Result<Comparison> {
    let (inputs, alphas, missing) = inputs(store, scope, options.include_super)?;
    let (inputs, narrowed) = narrow(store, inputs, options)?;
    let current: BTreeMap<String, i64> = alphas
        .iter()
        .filter_map(|a| {
            a.current_points
                .filter(|p| *p > 0)
                .map(|p| (a.alpha_id.clone(), p))
        })
        .collect();
    let total = options.constraints.total_points;
    let results: Vec<MethodResult> = osmosis::compare(&inputs, &options.methods, &options.constraints)
        .into_iter()
        .zip(&options.methods)
        .map(|(r, m)| match r {
            Ok(a) => MethodResult {
                method: m.clone(),
                label: m.label(),
                recent_sharpe: book_sharpe(&inputs, &a.weights, TEST_DAYS),
                moved: (!current.is_empty()).then(|| moved(&current, &a.points, total)),
                inner_correlation: inner_correlation(&inputs, &a),
                allocation: Some(a),
                error: None,
            },
            Err(e) => MethodResult {
                method: m.clone(),
                label: m.label(),
                allocation: None,
                error: Some(e.to_string()),
                recent_sharpe: None,
                moved: None,
                inner_correlation: None,
            },
        })
        .collect();
    let (recommended, why) = recommend(&results);
    let mut why = why;
    why.extend(narrowed);
    if !missing.is_empty() {
        why.push(format!(
            "{} live alpha(s) here have no daily PnL fetched and are left out: fetch this region's PnL to include them.",
            missing.len()
        ));
    }
    let supers = alphas.iter().filter(|a| a.kind == "SUPER").count();
    if supers > 0 && !options.include_super {
        why.push(format!(
            "{supers} SuperAlpha(s) here are left out (regular alphas are the allocation); include them if you want them to hold points."
        ));
    }
    Ok(Comparison {
        label: pw_store::osmosis::osmosis_label(scope),
        scope: scope.clone(),
        alphas,
        missing_pnl: missing,
        results,
        recommended,
        why,
        current_total: current.values().sum(),
        next_lock: next_lock(now_ms()),
    })
}

/// The mean absolute pairwise correlation of the daily PnL of the alphas an allocation gives points
/// to: how alike the chosen set is. A lower figure is a more diverse book. `None` with fewer than
/// two allocated alphas or too little shared history to correlate.
fn inner_correlation(inputs: &[AlphaInput], alloc: &Allocation) -> Option<f64> {
    let chosen: Vec<&str> = alloc
        .points
        .iter()
        .filter(|(_, p)| *p > 0)
        .map(|(id, _)| id.as_str())
        .collect();
    if chosen.len() < 2 {
        return None;
    }
    let (aligned, rows) = pw_quant::frontier::align(inputs);
    if aligned.len() < 2 || rows.len() < 20 {
        return None;
    }
    let corr = pw_quant::frontier::correlations(&rows);
    let idx: Vec<usize> = chosen
        .iter()
        .filter_map(|id| aligned.iter().position(|a| a == id))
        .collect();
    if idx.len() < 2 {
        return None;
    }
    let mut sum = 0.0;
    let mut pairs = 0u32;
    for a in 0..idx.len() {
        for b in (a + 1)..idx.len() {
            sum += corr[idx[a]][idx[b]].abs();
            pairs += 1;
        }
    }
    (pairs > 0).then(|| sum / f64::from(pairs))
}

fn recommend(results: &[MethodResult]) -> (Option<usize>, Vec<String>) {
    let ok = |i: usize| results[i].allocation.is_some();
    let find = |f: &dyn Fn(&Method) -> bool| results.iter().position(|r| f(&r.method));
    let mut why = Vec::new();
    if let Some(i) = find(&|m| matches!(m, Method::Optimised2y { .. }))
        && ok(i)
    {
        let d = &results[i]
            .allocation
            .as_ref()
            .map(|a| a.diagnostics.clone())
            .unwrap_or_default();
        match (d.accepted, d.test_sharpe, d.baseline_test_sharpe) {
            (Some(true), Some(t), Some(b)) => {
                why.push(format!(
                    "The two-year optimised weights kept a Sharpe of {t:.2} on the six-month test period they were not fitted on, against {b:.2} for equal risk."
                ));
                return (Some(i), why);
            }
            (Some(false), Some(t), Some(b)) => why.push(format!(
                "The two-year optimised weights reached {t:.2} on the test period, not better than equal risk's {b:.2}, so they are not trusted."
            )),
            _ => {}
        }
    }
    // Otherwise the method with the best recent Sharpe among those that do not fit to returns.
    let robust = [
        |m: &Method| matches!(m, Method::Hrp),
        |m: &Method| matches!(m, Method::EqualRisk),
        |m: &Method| matches!(m, Method::Blend { .. }),
        |m: &Method| matches!(m, Method::OsBased { .. }),
    ];
    // Sharpes within this much of each other are a tie; the more diverse book then wins.
    const TIE: f64 = 0.05;
    let sharpe = |r: &MethodResult| r.recent_sharpe.unwrap_or(f64::MIN);
    // A book with no inner-correlation figure is treated as fully alike, so a measured, diverse one
    // is always preferred over it on a tie.
    let alike = |r: &MethodResult| r.inner_correlation.unwrap_or(1.0);
    let best = results
        .iter()
        .enumerate()
        .filter(|(_, r)| r.allocation.is_some() && robust.iter().any(|f| f(&r.method)))
        .max_by(|a, b| {
            // Bucket the Sharpe so near-equal methods compare equal, then prefer lower inner
            // correlation (a more diverse book). Bucketing keeps the order total and transitive.
            let (ba, bb) = ((sharpe(a.1) / TIE).round(), (sharpe(b.1) / TIE).round());
            ba.total_cmp(&bb).then_with(|| alike(b.1).total_cmp(&alike(a.1)))
        });
    match best {
        Some((i, r)) => {
            let top = sharpe(r);
            // Whether a method within a whisker of the top Sharpe was more diverse, so diversity,
            // not Sharpe alone, chose the winner.
            let tie_broken = results.iter().enumerate().any(|(j, o)| {
                j != i
                    && o.allocation.is_some()
                    && robust.iter().any(|f| f(&o.method))
                    && (sharpe(o) - top).abs() <= TIE
            });
            why.push(format!(
                "{} has the best Sharpe over the last six months among the methods that do not fit to past returns ({:.2}).",
                r.label, top
            ));
            if let Some(ic) = r.inner_correlation {
                why.push(if tie_broken {
                    format!(
                        "Its chosen alphas are the least alike of the close methods — a mean pairwise correlation of {ic:.2} (lower is more diverse) — so it was preferred on a near-tie of Sharpe."
                    )
                } else {
                    format!(
                        "Its chosen alphas have a mean pairwise correlation of {ic:.2} (lower is more diverse)."
                    )
                });
            }
            (Some(i), why)
        }
        None => {
            why.push("No method could allocate this scope; see each method's reason.".into());
            (None, why)
        }
    }
}

/// The numbers an explanation may use: per method, its Sharpe figures, how much it moves and what
/// it left out.
pub fn facts(c: &Comparison) -> Value {
    json!({
        "scope": c.label,
        "alphas": c.alphas.len(),
        "missingPnl": c.missing_pnl.len(),
        "pointsHeldNow": c.current_total,
        "recommended": c.recommended.map(|i| c.results[i].label.clone()),
        "reasons": c.why,
        "nextLock": c.next_lock,
        "methods": c.results.iter().map(|r| {
            let d = r.allocation.as_ref().map(|a| &a.diagnostics);
            json!({
                "method": r.label,
                "error": r.error,
                "windowSharpe": d.map(|d| d.sharpe),
                "recentSharpe": r.recent_sharpe,
                "fitSharpe": d.and_then(|d| d.fit_sharpe),
                "testSharpe": d.and_then(|d| d.test_sharpe),
                "equalRiskTestSharpe": d.and_then(|d| d.baseline_test_sharpe),
                "acceptedOnTest": d.and_then(|d| d.accepted),
                "pointsMovedShare": r.moved,
                "innerCorrelation": r.inner_correlation,
                "excluded": d.map(|d| d.excluded.len()),
                "alphasAllocated": r.allocation.as_ref().map(|a| a.points.len()),
            })
        }).collect::<Vec<_>>(),
    })
}

/// Saves the chosen method's allocation (limited to `max_change`) as a draft plan.
pub fn save_plan(store: &Store, comparison: &Comparison, index: usize, options: &Options) -> Result<String> {
    let r = comparison
        .results
        .get(index)
        .ok_or_else(|| OsmosisError::Invalid("no such method in the comparison".into()))?;
    let a = r.allocation.as_ref().ok_or_else(|| {
        OsmosisError::Invalid(format!(
            "{} could not allocate: {}",
            r.label,
            r.error.clone().unwrap_or_default()
        ))
    })?;
    let current: BTreeMap<String, i64> = comparison
        .alphas
        .iter()
        .filter_map(|x| {
            x.current_points
                .filter(|p| *p > 0)
                .map(|p| (x.alpha_id.clone(), p))
        })
        .collect();
    let total = options.constraints.total_points;
    let limited = limit_change(&current, &a.points, options.max_change, total);
    let allocations: Vec<Value> = limited
        .iter()
        .map(|(id, p)| json!({"alphaId": id, "points": p, "previous": current.get(id).copied().unwrap_or(0)}))
        .collect();
    let metrics = json!({
        "sharpe": a.diagnostics.sharpe,
        "fitSharpe": a.diagnostics.fit_sharpe,
        "testSharpe": a.diagnostics.test_sharpe,
        "baselineTestSharpe": a.diagnostics.baseline_test_sharpe,
        "recentSharpe": r.recent_sharpe,
        "moved": moved(&current, &limited, total),
        "limitedBy": (limited != a.points).then_some(options.max_change),
        "excluded": a.diagnostics.excluded,
        "notes": a.diagnostics.notes,
        "why": comparison.why,
    });
    let params = json!({ "scope": comparison.scope, "method": r.method, "options": options });
    Ok(store.save_osmosis_plan(
        &comparison.next_lock,
        &r.label,
        &params,
        &Value::Array(allocations),
        &metrics,
    )?)
}

/// What applying a plan did (or, in a dry run, would do).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub dry_run: bool,
    /// Whether the scope's points were read from BRAIN just before (otherwise the mirror's were used).
    pub refreshed: bool,
    /// Every alpha in the scope that holds points now, with its points. Each is set to None first.
    pub holding: Vec<(String, i64)>,
    /// (alpha, points now, points in the plan) for every alpha whose points change.
    pub changes: Vec<(String, i64, u32)>,
    /// Alphas whose points stay the same (they are cleared and set again).
    pub unchanged: usize,
    /// Alphas outside the plan that hold points: cleared, and left at None.
    pub others_holding: Vec<(String, i64)>,
    /// Alphas set to None, then alphas set to the plan's points.
    pub cleared: usize,
    pub set: usize,
    /// Successful updates in all (`cleared + set`).
    pub patched: usize,
    pub failed: Vec<(String, String)>,
    /// (planned alpha, the alpha that took its points instead, points): an alpha that would not take
    /// its allocation (decommissioned since the plan, or refused) had its points given to the next
    /// eligible alpha in the scope rather than wasted.
    pub substituted: Vec<(String, String, u32)>,
    /// Points the scope holds afterwards (in a dry run: would hold).
    pub total_after: i64,
}

fn plan_allocations(plan: &OsmosisPlan) -> Vec<(String, u32)> {
    plan.allocations
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((
                a.get("alphaId")?.as_str()?.to_string(),
                u32::try_from(a.get("points")?.as_u64()?).ok()?,
            ))
        })
        .collect()
}

/// One `osmosisPoints` update; `None` clears the alpha's points.
async fn set_points(
    session: &SessionManager,
    store: &Store,
    id: &str,
    points: Option<u32>,
) -> Result<std::result::Result<(), String>> {
    let body = json!({ "osmosisPoints": points });
    let result = session
        .run(|c| {
            let id = id.to_string();
            let body = body.clone();
            async move { c.set_properties(&id, &body).await }
        })
        .await;
    // A light touch on the API: points change at most weekly, there is no hurry.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    match result {
        Ok(_) => {
            store.set_osmosis_points(id, points.map(i64::from))?;
            Ok(Ok(()))
        }
        Err(SessionError::Locked(s)) => Err(SessionError::Locked(s).into()),
        Err(e) => Ok(Err(e.to_string())),
    }
}

/// The scope's other alphas that could stand in for one that will not take its allocation: active
/// and able to hold points (`osmosis_alphas` already drops Fast-D1), regular (not a SuperAlpha, which
/// is allocated only when chosen), with a clean out-of-sample record (or none yet), and none already
/// spoken for by the plan. Best first, by the same tiering the pick uses.
fn eligible_substitutes(store: &Store, scope: &ScopeKey, exclude: &BTreeSet<String>) -> Result<Vec<String>> {
    let good_os = |id: &str| match store.alpha_metric(id, "os").ok().flatten() {
        Some(os) => {
            let r = os.returns.unwrap_or(f64::NEG_INFINITY);
            os.sharpe.is_some_and(|s| s > 0.0)
                && r > os.turnover.unwrap_or(0.0)
                && r > os.drawdown.unwrap_or(0.0).abs()
        }
        // Not out of sample yet: judged in-sample, so allowed to stand in.
        None => true,
    };
    let ids: Vec<String> = store
        .osmosis_alphas(scope, pw_sync::pnl::PNL)?
        .into_iter()
        .filter(|a| a.kind.eq_ignore_ascii_case("REGULAR"))
        .map(|a| a.alpha_id)
        .filter(|id| !exclude.contains(id) && good_os(id))
        .collect();
    Ok(tiers(store, &ids)?.into_iter().map(|t| t.alpha_id).collect())
}

/// Who holds points in a scope right now, as BRAIN says (re-read first; the mirror if that fails),
/// and whether the re-read worked.
async fn holders(
    session: &SessionManager,
    store: &Store,
    scope: &ScopeKey,
) -> Result<(bool, BTreeMap<String, i64>)> {
    // Who holds points in this scope right now, as BRAIN says (points may have moved elsewhere).
    let refresh = pw_sync::sync_alphas(
        session,
        store,
        pw_sync::AlphaSyncOptions {
            set: pw_sync::AlphaSet::Submitted,
            scope: pw_store::alphas::AlphaScope {
                instrument_type: Some(scope.instrument_type.clone()),
                region: Some(scope.region.clone()),
                delay: Some(scope.delay),
                // A region-and-delay scope re-reads every universe in it.
                universe: (!scope.universe.is_empty()).then(|| scope.universe.clone()),
                // Live and decommissioned: an alpha decommissioned since the last fetch drops out.
                status: None,
            },
            ..pw_sync::AlphaSyncOptions::default()
        },
        &|_| {},
    )
    .await;
    let refreshed = match refresh {
        Ok(_) => true,
        Err(pw_sync::SyncError::Session(SessionError::Locked(s))) => {
            return Err(SessionError::Locked(s).into());
        }
        Err(e) => {
            tracing::warn!("could not re-read the scope's points before applying; using the mirror: {e}");
            false
        }
    };
    // Every point-holder in the scope, whatever its status: a decommissioned alpha can still hold
    // part of the 100,000-point budget, and the clear must zero it too or the count reads low.
    let now: BTreeMap<String, i64> = store.point_holders(scope)?.into_iter().collect();
    Ok((refreshed, now))
}

/// Sets every alpha holding points in a scope to None (the first step before a new allocation),
/// unless `dry_run`; the report lists who held what.
pub async fn clear_scope(
    session: &SessionManager,
    store: &Store,
    scope: &ScopeKey,
    dry_run: bool,
) -> Result<ApplyReport> {
    let (refreshed, now) = holders(session, store, scope).await?;
    let mut report = ApplyReport {
        dry_run,
        refreshed,
        holding: now.iter().map(|(id, p)| (id.clone(), *p)).collect(),
        others_holding: now.iter().map(|(id, p)| (id.clone(), *p)).collect(),
        total_after: 0,
        ..ApplyReport::default()
    };
    if dry_run {
        return Ok(report);
    }
    for id in now.keys() {
        match set_points(session, store, id, None).await? {
            Ok(()) => report.cleared += 1,
            Err(e) => report.failed.push((id.clone(), format!("clearing: {e}"))),
        }
    }
    report.patched = report.cleared;
    report.total_after = store
        .osmosis_alphas(scope, pw_sync::pnl::PNL)?
        .iter()
        .filter_map(|a| a.current_points)
        .sum();
    Ok(report)
}

/// Checks the plan against BRAIN's rules and, unless `dry_run`, applies it the way Osmosis works:
/// the scope's points are read from BRAIN, every alpha in the scope that holds points is set to None
/// first (so the scope never holds more than 100,000 on the way), then each alpha in the plan is
/// set to its points. If a clear fails, nothing is set; applying again finishes the job.
pub async fn apply(
    session: &SessionManager,
    store: &Store,
    plan_id: &str,
    dry_run: bool,
) -> Result<ApplyReport> {
    let plan = store
        .osmosis_plans()?
        .into_iter()
        .find(|p| p.id == plan_id)
        .ok_or_else(|| OsmosisError::Invalid(format!("no Osmosis plan {plan_id}")))?;
    let scope: ScopeKey = serde_json::from_value(plan.params.get("scope").cloned().unwrap_or(Value::Null))
        .map_err(|e| OsmosisError::Invalid(format!("plan scope: {e}")))?;
    let options: Options = serde_json::from_value(plan.params.get("options").cloned().unwrap_or(Value::Null))
        .unwrap_or_default();
    let alloc = plan_allocations(&plan);
    let total: u64 = alloc.iter().map(|(_, p)| u64::from(*p)).sum();
    if total != u64::from(options.constraints.total_points) {
        return Err(OsmosisError::Invalid(format!(
            "the plan holds {total} points, not {}",
            options.constraints.total_points
        )));
    }
    if alloc.len() < options.constraints.min_alphas {
        return Err(OsmosisError::Invalid(format!(
            "the plan covers {} alphas; Osmosis needs at least {}",
            alloc.len(),
            options.constraints.min_alphas
        )));
    }
    if alloc.iter().any(|(_, p)| *p == 0 || *p > 100_000) {
        return Err(OsmosisError::Invalid(
            "every alpha in a plan holds 1 to 100,000 points".into(),
        ));
    }

    let (refreshed, now) = holders(session, store, &scope).await?;
    let in_plan = |id: &str| alloc.iter().any(|(x, _)| x == id);
    let mut report = ApplyReport {
        dry_run,
        refreshed,
        holding: now.iter().map(|(id, p)| (id.clone(), *p)).collect(),
        others_holding: now
            .iter()
            .filter(|(id, _)| !in_plan(id))
            .map(|(id, p)| (id.clone(), *p))
            .collect(),
        total_after: i64::try_from(total).unwrap_or(i64::MAX),
        ..ApplyReport::default()
    };
    for (id, p) in &alloc {
        let before = now.get(id).copied().unwrap_or(0);
        if before == i64::from(*p) {
            report.unchanged += 1;
        } else {
            report.changes.push((id.clone(), before, *p));
        }
    }
    if dry_run {
        return Ok(report);
    }

    // First every holder to None, then the plan.
    for id in now.keys() {
        match set_points(session, store, id, None).await? {
            Ok(()) => report.cleared += 1,
            Err(e) => report.failed.push((id.clone(), format!("clearing: {e}"))),
        }
    }
    if report.failed.is_empty() {
        // Substitutes for any alpha that will not take its points: the scope's other eligible alphas,
        // best first, each used once and never one already in the plan.
        let mut used: BTreeSet<String> = alloc.iter().map(|(id, _)| id.clone()).collect();
        let mut pool = eligible_substitutes(store, &scope, &used)?.into_iter();
        for (id, p) in &alloc {
            match set_points(session, store, id, Some(*p)).await? {
                Ok(()) => report.set += 1,
                Err(e) => {
                    // The planned alpha would not take its points (decommissioned since the plan, or
                    // refused). Give them to the next eligible alpha instead of leaving the scope
                    // short; only when none can take them is it a failure.
                    let mut placed = false;
                    for sub in pool.by_ref() {
                        if used.contains(&sub) {
                            continue;
                        }
                        used.insert(sub.clone());
                        match set_points(session, store, &sub, Some(*p)).await? {
                            Ok(()) => {
                                report.set += 1;
                                report.substituted.push((id.clone(), sub, *p));
                                placed = true;
                                break;
                            }
                            Err(_) => continue,
                        }
                    }
                    if !placed {
                        report.failed.push((
                            id.clone(),
                            format!("{e}; no eligible alpha could take its {p} points instead"),
                        ));
                    }
                }
            }
        }
    }
    report.patched = report.cleared + report.set;
    report.total_after = store
        .osmosis_alphas(&scope, pw_sync::pnl::PNL)?
        .iter()
        .filter_map(|a| a.current_points)
        .sum();
    if report.failed.is_empty() {
        store.mark_osmosis_applied(plan_id)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_and_change_limits() {
        assert_eq!(parse_day("1970-01-02"), Some(1));
        assert_eq!(parse_day("2026-10-15T10:00:00-04:00"), Some(20_741));
        // Thursday 15 October 2026, noon UTC: the next lock is Sunday the 18th.
        assert_eq!(
            next_lock(20_741 * 86_400_000 + 12 * 3_600_000),
            "2026-10-18 23:59 ET"
        );
        // Sunday 18 October, 20:00 New York: still that Sunday.
        assert_eq!(next_lock(20_745 * 86_400_000 + 3_600_000), "2026-10-18 23:59 ET");

        let current: BTreeMap<String, i64> = (0..10).map(|i| (format!("A{i}"), 10_000)).collect();
        let target: Vec<(String, u32)> = (0..10)
            .map(|i| (format!("A{i}"), if i == 0 { 55_000 } else { 5_000 }))
            .collect();
        assert!((moved(&current, &target, 100_000) - 0.45).abs() < 1e-9);
        let limited = limit_change(&current, &target, 0.2, 100_000);
        assert_eq!(limited.iter().map(|(_, p)| u64::from(*p)).sum::<u64>(), 100_000);
        assert!(moved(&current, &limited, 100_000) <= 0.2 + 1e-4);
        assert_eq!(
            limit_change(&current, &target, 0.5, 100_000),
            target,
            "within the limit: unchanged"
        );
    }

    #[test]
    fn recent_sharpe_of_a_book() {
        let a = AlphaInput {
            id: "a".into(),
            days: (0..300).collect(),
            pnl: (0..300).map(|i| 1.0 + (i % 3) as f64).collect(),
            os_start: None,
            turnover: None,
            investability_ratio: None,
        };
        let b = AlphaInput {
            id: "b".into(),
            days: (0..300).collect(),
            pnl: (0..300).map(|i| if i % 2 == 0 { 2.0 } else { -1.0 }).collect(),
            os_start: None,
            turnover: None,
            investability_ratio: None,
        };
        let s = book_sharpe(&[a, b], &[("a".into(), 0.5), ("b".into(), 0.5)], 126).unwrap();
        assert!(s > 0.0);
    }

    #[test]
    fn inner_correlation_rises_with_an_alike_alpha() {
        let mk = |id: &str, f: &dyn Fn(usize) -> f64| AlphaInput {
            id: id.into(),
            days: (0..60).collect(),
            pnl: (0..60).map(|i| f(i as usize)).collect(),
            os_start: None,
            turnover: None,
            investability_ratio: None,
        };
        // b is a copy of a (correlation 1); c swings on a different clock.
        let a = mk("a", &|i| (i % 5) as f64 - 2.0);
        let b = mk("b", &|i| (i % 5) as f64 - 2.0);
        let c = mk("c", &|i| if i % 2 == 0 { 1.0 } else { -1.0 });
        let inputs = vec![a, b, c];
        let alloc = |ids: &[&str]| Allocation {
            method: pw_quant::osmosis::Method::EqualRisk,
            weights: ids
                .iter()
                .map(|id| ((*id).to_string(), 1.0 / ids.len() as f64))
                .collect(),
            points: ids.iter().map(|id| ((*id).to_string(), 100)).collect(),
            diagnostics: pw_quant::osmosis::Diagnostics::default(),
        };
        let all = inner_correlation(&inputs, &alloc(&["a", "b", "c"])).unwrap();
        let diverse = inner_correlation(&inputs, &alloc(&["a", "c"])).unwrap();
        assert!(
            all > diverse,
            "the alike third alpha raises inner correlation: {all} vs {diverse}"
        );
        // A single allocated alpha has no pair to correlate.
        assert!(inner_correlation(&inputs, &alloc(&["a"])).is_none());
    }

    /// A failed allocation's stand-ins: active regular alphas of the scope with a clean (or not-yet)
    /// out-of-sample record, best first, never a SuperAlpha, a bad-OS alpha, or one already in the plan.
    #[test]
    fn substitutes_are_the_scope_s_other_eligible_alphas() {
        let store = Store::open_in_memory().unwrap();
        // (id, kind, status, os) — os None means not out of sample yet.
        let rows: &[(&str, &str, &str, Option<Value>)] = &[
            (
                "INPLAN",
                "REGULAR",
                "ACTIVE",
                Some(json!({"sharpe": 2.0, "returns": 0.3, "turnover": 0.1, "drawdown": 0.05})),
            ),
            (
                "GOOD_HI",
                "REGULAR",
                "ACTIVE",
                Some(json!({"sharpe": 1.5, "returns": 0.3, "turnover": 0.1, "drawdown": 0.05})),
            ),
            (
                "GOOD_LO",
                "REGULAR",
                "ACTIVE",
                Some(json!({"sharpe": 0.4, "returns": 0.2, "turnover": 0.1, "drawdown": 0.05})),
            ),
            ("NO_OS", "REGULAR", "ACTIVE", None),
            (
                "BAD_OS",
                "REGULAR",
                "ACTIVE",
                Some(json!({"sharpe": -0.5, "returns": 0.01, "turnover": 0.2, "drawdown": 0.3})),
            ),
            (
                "A_SUPER",
                "SUPER",
                "ACTIVE",
                Some(json!({"sharpe": 2.0, "returns": 0.3, "turnover": 0.1, "drawdown": 0.05})),
            ),
            (
                "GONE",
                "REGULAR",
                "DECOMMISSIONED",
                Some(json!({"sharpe": 2.0, "returns": 0.3, "turnover": 0.1, "drawdown": 0.05})),
            ),
        ];
        for (id, kind, status, os) in rows {
            let mut v = json!({
                "id": id, "type": kind, "status": status, "dateCreated": "2025-01-02T00:00:00Z",
                "dateSubmitted": "2025-03-01T00:00:00Z",
                "settings": {
                    "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
                    "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                    "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
                },
                "regular": {"code": format!("rank(ts_delta(close_{id}, 5))")},
                "is": {"sharpe": 1.6, "fitness": 1.2, "turnover": 0.1, "returns": 0.12, "drawdown": 0.03}
            });
            if let Some(o) = os {
                v["os"] = o.clone();
            }
            let a: pw_brain::Alpha = serde_json::from_value(v).unwrap();
            store.upsert_alpha(&a, None).unwrap();
        }
        let scope = ScopeKey::new("EQUITY", "USA", 1, "");
        let exclude: BTreeSet<String> = std::iter::once("INPLAN".to_string()).collect();
        let subs = eligible_substitutes(&store, &scope, &exclude).unwrap();
        // Good and not-yet-OS alphas only; the bad-OS one, the SuperAlpha, the decommissioned one and
        // the in-plan one are all out.
        assert_eq!(subs, vec!["GOOD_HI", "GOOD_LO", "NO_OS"], "{subs:?}");
    }
}
