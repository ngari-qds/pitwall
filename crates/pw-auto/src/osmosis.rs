//! Osmosis allocation over your submitted alphas (ROADMAP 8.3): every method side by side on the
//! same date-aligned daily PnL, a recommendation with its reasons, a weekly limit on how much moves,
//! plans you keep, and applying the points through the session with a dry run first.

use std::collections::{BTreeMap, BTreeSet};

use pw_quant::Moments;
use pw_quant::osmosis::{self, Allocation, AlphaInput, Constraints, Method};
use pw_session::{SessionError, SessionManager};
use pw_store::catalog::ScopeKey;
use pw_store::knowledge::OsmosisPlan;
use pw_store::osmosis::{AllocationReview, OsmosisAlpha};
use pw_store::{Store, StoreError, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod methodology;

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
    /// Use the supplied November portfolio selection rule and its compact roster.
    pub november_review: bool,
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
            november_review: false,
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
    pub contribution: Option<Contribution>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    pub common_os_days: usize,
    pub rows: Vec<ContributionRow>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContributionRow {
    pub alpha_id: String,
    pub sharpe_delta: f64,
    pub drawdown_delta: f64,
    pub concentration_delta: f64,
    pub positive_windows: usize,
    pub windows: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub scope: ScopeKey,
    pub label: String,
    pub alphas: Vec<OsmosisAlpha>,
    /// Submitted alphas without daily PnL synced (excluded until synced).
    pub missing_pnl: Vec<String>,
    pub november_screen: Option<methodology::ScreenEvidence>,
    pub results: Vec<MethodResult>,
    pub recommended: Option<usize>,
    pub why: Vec<String>,
    /// Points the scope holds now, as last synced.
    pub current_total: i64,
    pub current_inner_correlation: Option<f64>,
    pub current_recent_sharpe: Option<f64>,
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
                os_sharpe: store.alpha_metric(&a.alpha_id, "os")?.and_then(|m| m.sharpe),
                is_sharpe: a.sharpe,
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
    let book = WeightedBook::new(inputs, weights)?;
    let values: Vec<f64> = book.days(last_n, i32::MIN).iter().map(|row| book.weighted(row)).collect();
    if values.len() < 20 { return None; }
    Moments::of(&values).map(|m| m.annual_sharpe())
}

struct WeightedBook<'a> {
    members: Vec<(&'a AlphaInput, f64)>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowBook {
    pub started_at: i64,
    pub baseline: Vec<(String, u32)>,
    pub challenger: Vec<(String, u32)>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowAllocation {
    pub book: ShadowBook,
    pub shared_days: usize,
    pub missing_pnl: usize,
    pub baseline_sharpe: Option<f64>,
    pub challenger_sharpe: Option<f64>,
    pub baseline_drawdown: f64,
    pub challenger_drawdown: f64,
    pub eligible_for_review: bool,
}

/// Pins both point books locally. Only dates after the snapshot can affect promotion evidence.
pub fn shadow_allocation(
    store: &Store, scope: &ScopeKey, challenger: Option<Vec<(String, u32)>>,
) -> Result<Option<ShadowAllocation>> {
    let key = format!("osmosis.shadow.{}", scope.label());
    let book: ShadowBook = if let Some(mut challenger) = challenger {
        let alphas = store.osmosis_alphas(scope, pw_sync::pnl::PNL)?;
        let baseline: Vec<_> = store.point_holders(scope)?.into_iter()
            .filter_map(|(id, points)| u32::try_from(points).ok().map(|points| (id, points)))
            .collect();
        challenger.retain(|(_, points)| *points > 0);
        let ids: BTreeSet<_> = challenger.iter().map(|(id, _)| id.as_str()).collect();
        if baseline.is_empty() || ids.len() < 10 || ids.len() != challenger.len()
            || challenger.iter().map(|(_, points)| u64::from(*points)).sum::<u64>() != 100_000
            || !ids.iter().all(|id| alphas.iter().any(|row| row.alpha_id == *id))
        {
            return Err(OsmosisError::Invalid("A shadow needs current scope points and a 100,000-point proposal across at least ten eligible scope alphas.".into()));
        }
        let book = ShadowBook { started_at: now_ms(), baseline, challenger };
        store.set_meta(&key, &serde_json::to_string(&book).map_err(|e| OsmosisError::Invalid(e.to_string()))?)?;
        book
    } else {
        let Some(raw) = store.meta(&key)? else { return Ok(None) };
        serde_json::from_str(&raw).map_err(|e| OsmosisError::Invalid(e.to_string()))?
    };
    let ids: BTreeSet<_> = book.baseline.iter().chain(&book.challenger).map(|(id, _)| id).collect();
    let mut inputs = Vec::with_capacity(ids.len());
    for id in &ids {
        if let Some(series) = store.series(id, pw_sync::pnl::PNL)? {
            inputs.push(AlphaInput {
                id: (*id).clone(), days: series.days, pnl: series.values,
                os_start: None, os_sharpe: None, is_sharpe: None, turnover: None, investability_ratio: None,
            });
        }
    }
    let missing_pnl = ids.len() - inputs.len();
    let union: Vec<_> = ids.into_iter().map(|id| (id.clone(), 1.0)).collect();
    let start = (book.started_at.div_euclid(86_400_000) + 1) as i32;
    let dates = WeightedBook::new(&inputs, &union).map_or_else(Vec::new, |joined| joined.days(126, start));
    let history = |points: &[(String, u32)]| {
        let total = points.iter().map(|(_, n)| f64::from(*n)).sum::<f64>();
        let weights: BTreeMap<_, _> = points.iter().map(|(id, n)| (id, f64::from(*n) / total)).collect();
        let weights: Vec<_> = union.iter().map(|(id, _)| weights.get(id).copied().unwrap_or(0.0)).collect();
        dates.iter().map(|row| row.iter().zip(&weights).map(|(value, weight)| value * weight).sum::<f64>()).collect::<Vec<_>>()
    };
    let baseline = history(&book.baseline);
    let challenger = history(&book.challenger);
    let sharpe = |pnl: &[f64]| {
        if pnl.len() < 30 { return None; }
        Moments::of(pnl).map(|m| m.annual_sharpe()).filter(|s| s.is_finite())
    };
    let drawdown = |pnl: &[f64]| {
        let (mut equity, mut peak, mut worst) = (0.0_f64, 0.0_f64, 0.0_f64);
        for value in pnl {
            equity += value;
            peak = peak.max(equity);
            worst = worst.max(peak - equity);
        }
        worst
    };
    let (baseline_sharpe, challenger_sharpe) = (sharpe(&baseline), sharpe(&challenger));
    let (baseline_drawdown, challenger_drawdown) = (drawdown(&baseline), drawdown(&challenger));
    let eligible_for_review = matches!((baseline_sharpe, challenger_sharpe), (Some(a), Some(b)) if b >= a + 0.05)
        && challenger_drawdown <= baseline_drawdown;
    Ok(Some(ShadowAllocation { book, shared_days: dates.len(), missing_pnl, baseline_sharpe, challenger_sharpe,
        baseline_drawdown, challenger_drawdown, eligible_for_review }))
}

impl<'a> WeightedBook<'a> {
    fn new(inputs: &'a [AlphaInput], weights: &[(String, f64)]) -> Option<Self> {
        let mut members = Vec::new();
        let total: f64 = weights.iter().map(|(_, w)| *w).sum();
        if !total.is_finite() || total <= 0.0 { return None; }
        for (id, weight) in weights.iter().filter(|(_, w)| *w > 0.0) {
            members.push((inputs.iter().find(|a| a.id == *id)?, weight / total));
        }
        Some(Self { members })
    }

    fn days(&self, count: usize, start: i32) -> Vec<Vec<f64>> {
        let Some((shortest, _)) = self.members.iter().min_by_key(|(a, _)| a.days.len()) else { return Vec::new() };
        let mut rows: Vec<_> = shortest.days.iter().rev().take_while(|d| **d >= start).filter_map(|d| {
            self.members.iter().map(|(a, _)| {
                let i = a.days.binary_search(d).ok()?;
                a.pnl.get(i).copied().filter(|v| v.is_finite())
            }).collect::<Option<Vec<_>>>()
        }).take(count).collect();
        rows.reverse();
        rows
    }

    fn weighted(&self, row: &[f64]) -> f64 {
        self.members.iter().zip(row).map(|((_, w), v)| w * v).sum()
    }
}

fn contribution(inputs: &[AlphaInput], points: &[(String, u32)]) -> Option<Contribution> {
    let weights: Vec<_> = points.iter().map(|(id, p)| (id.clone(), f64::from(*p))).collect();
    let book = WeightedBook::new(inputs, &weights)?;
    if book.members.len() < 2 { return None; }
    let start = book.members.iter().map(|(a, _)| a.os_start).collect::<Option<Vec<_>>>()?.into_iter().max()?;
    let rows = book.days(504, start);
    if rows.len() < 63 { return None; }
    let full: Vec<_> = rows.iter().map(|row| book.weighted(row)).collect();
    let annual = |x: &[f64]| Moments::of(x).map(|m| m.annual_sharpe()).filter(|v| v.is_finite());
    let drawdown = |values: &[f64]| {
        let mut pnl = 0.0_f64;
        let mut peak = 0.0_f64;
        let mut worst = 0.0_f64;
        for v in values { pnl += v; peak = peak.max(pnl); worst = worst.max(peak - pnl); }
        worst
    };
    let baseline_sharpe = annual(&full)?;
    let baseline_dd = drawdown(&full);
    let hhi: f64 = book.members.iter().map(|(_, w)| w * w).sum();
    let mut effect: Vec<_> = book.members.iter().enumerate().filter_map(|(i, (a, w))| {
        let remaining = 1.0 - w;
        if remaining <= 0.0 { return None; }
        let other: Vec<_> = rows.iter().zip(&full).map(|(row, weighted)| (weighted - w * row[i]) / remaining).collect();
        let mut windows = 0;
        let mut positive_windows = 0;
        for (with, without) in full.rchunks_exact(63).zip(other.rchunks_exact(63)) {
            if let (Some(with), Some(without)) = (annual(with), annual(without)) {
                windows += 1;
                positive_windows += usize::from(with > without);
            }
        }
        Some(ContributionRow {
            alpha_id: a.id.clone(), sharpe_delta: baseline_sharpe - annual(&other)?,
            drawdown_delta: baseline_dd - drawdown(&other), concentration_delta: hhi - (hhi - w*w) / (remaining*remaining),
            positive_windows, windows,
        })
    }).collect();
    effect.sort_by(|a,b| b.sharpe_delta.total_cmp(&a.sharpe_delta).then_with(|| a.alpha_id.cmp(&b.alpha_id)));
    Some(Contribution { common_os_days: rows.len(), rows: effect })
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
        let metrics = if tier == 1 {
            os.as_ref().unwrap_or(&is)
        } else {
            &is
        };
        rows.push((
            id.clone(),
            tier,
            metrics.sharpe.filter(|v| v.is_finite()).unwrap_or(0.0),
            metrics
                .fitness
                .or_else(|| {
                    metrics.returns.map(|r| {
                        r / (metrics.drawdown.unwrap_or(0.0).abs() + metrics.turnover.unwrap_or(0.0).abs())
                            .max(0.001)
                    })
                })
                .filter(|v| v.is_finite())
                .unwrap_or(0.0),
            why,
        ));
    }
    let mut out = Vec::with_capacity(rows.len());
    for tier in 1..=3 {
        let cohort: Vec<_> = rows.iter().filter(|r| r.1 == tier).collect();
        let mut sharpes: Vec<_> = cohort.iter().map(|r| r.2).collect();
        let mut fitness: Vec<_> = cohort.iter().map(|r| r.3).collect();
        sharpes.sort_by(f64::total_cmp);
        fitness.sort_by(f64::total_cmp);
        let percentile = |values: &[f64], score: f64| {
            if values.len() <= 1 {
                return 1.0;
            }
            let lower = values.partition_point(|v| *v < score);
            let upper = values.partition_point(|v| *v <= score);
            (lower + upper - 1) as f64 / (2 * (values.len() - 1)) as f64
        };
        out.extend(cohort.into_iter().map(|r| Tiered {
            alpha_id: r.0.clone(),
            tier,
            quality: (percentile(&sharpes, r.2) + percentile(&fitness, r.3)) / 2.0,
            why: r.4.clone(),
        }));
    }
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
    let mut retained = Vec::with_capacity(inputs.len());
    for alpha in inputs {
        let os = store.alpha_metric(&alpha.id, "os")?;
        let weak = os.is_some_and(|os| {
            os.sharpe.is_some_and(|s| s <= 0.0)
                || os.returns.is_some_and(|r| {
                    os.turnover.is_some_and(|t| r <= t) || os.drawdown.is_some_and(|d| r <= d.abs())
                })
        });
        if weak {
            bad_os += 1;
        } else {
            retained.push(alpha);
        }
    }
    let inputs = retained;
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
    let (inputs, alphas, missing) = inputs(store, scope, options.include_super || options.november_review)?;
    let current: BTreeMap<String, i64> = alphas
        .iter()
        .filter_map(|a| {
            a.current_points
                .filter(|p| *p > 0)
                .map(|p| (a.alpha_id.clone(), p))
        })
        .collect();
    let current_points: Vec<_> = current.iter().map(|(id, points)| (id.clone(), *points as f64)).collect();
    let current_recent_sharpe = book_sharpe(&inputs, &current_points, TEST_DAYS);
    let current_inner_correlation = weighted_inner_correlation(&inputs, &current_points);
    let (inputs, mut narrowed, methods, constraints, november_screen) = if options.november_review {
        let (selected, notes, screen) = methodology::pick(store, &alphas, &inputs, &options.constraints)?;
        (selected, notes, vec![Method::EqualWeight], methodology::constraints(&options.constraints), Some(screen))
    } else {
        let (selected, notes) = narrow(store, inputs, options)?;
        (selected, notes, options.methods.clone(), options.constraints.clone(), None)
    };
    let total = constraints.total_points;
    let mut results: Vec<MethodResult> = osmosis::compare(&inputs, &methods, &constraints)
        .into_iter()
        .zip(&methods)
        .map(|(r, m)| match r.map_err(|e| e.to_string()).and_then(|mut allocation| {
            if let Some(screen) = &november_screen {
                methodology::cap_provisional(&mut allocation, screen, &constraints)?;
                allocation.diagnostics.sharpe = book_sharpe(&inputs, &allocation.weights, constraints.window).unwrap_or(0.0);
            }
            Ok(allocation)
        }) {
            Ok(a) => MethodResult {
                method: m.clone(),
                label: if options.november_review {
                    if november_screen.as_ref().is_some_and(|s| s.is_only) {
                        "Pitwall Allocation Review · IS-only diversified proposal".into()
                    } else if november_screen.as_ref().is_some_and(|s| !s.provisional_selected.is_empty()) {
                        "Pitwall Allocation Review · equal core with capped provisional points".into()
                    } else { "Pitwall Allocation Review · equal points".into() }
                } else { m.label() },
                recent_sharpe: book_sharpe(&inputs, &a.points.iter().map(|(id, p)| (id.clone(), f64::from(*p))).collect::<Vec<_>>(), TEST_DAYS),
                moved: (!current.is_empty()).then(|| moved(&current, &a.points, total)),
                inner_correlation: inner_correlation(&inputs, &a),
                contribution: contribution(&inputs, &a.points),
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
                contribution: None,
            },
        })
        .collect();
    let (recommended, why) = if options.november_review {
        let ok = results.first().is_some_and(|r| r.allocation.is_some());
        if let Some(allocation) = results.first().and_then(|r| r.allocation.as_ref()) {
            narrowed.extend(methodology::stress(&inputs, &allocation.points));
        }
        let candidate = results.first().and_then(|r| r.allocation.as_ref()).and_then(|a| {
            methodology::small_reallocation(&inputs, a, &constraints, november_screen.as_ref()?)
        });
        if let Some(mut a) = candidate {
            a.diagnostics.sharpe = book_sharpe(&inputs, &a.weights, constraints.window).unwrap_or(0.0);
            results.push(MethodResult {
                method: Method::EqualWeight,
                label: "Pitwall Allocation Review · 500-point reallocation".into(),
                recent_sharpe: book_sharpe(&inputs, &a.weights, TEST_DAYS),
                moved: (!current.is_empty()).then(|| moved(&current, &a.points, total)),
                inner_correlation: inner_correlation(&inputs, &a),
                contribution: contribution(&inputs, &a.points),
                allocation: Some(a),
                error: None,
            });
            (Some(1), Vec::new())
        } else {
            if ok { narrowed.push("Kept the baseline allocation. The 500-point challenger needs shared history and must pass the held-out volatility, Sharpe and downside checks.".into()); }
            (ok.then_some(0), Vec::new())
        }
    } else { recommend(&results) };
    let mut why = why;
    why.extend(narrowed);
    if !missing.is_empty() {
        why.push(format!(
            "{} live alpha(s) here have no daily PnL fetched and are left out: fetch this region's PnL to include them.",
            missing.len()
        ));
    }
    let supers = alphas.iter().filter(|a| a.kind == "SUPER").count();
    if supers > 0 && !options.include_super && !options.november_review {
        why.push(format!(
            "{supers} SuperAlpha(s) here are left out (regular alphas are the allocation); include them if you want them to hold points."
        ));
    }
    Ok(Comparison {
        label: pw_store::osmosis::osmosis_label(scope),
        scope: scope.clone(),
        alphas,
        missing_pnl: missing,
        november_screen,
        results,
        recommended,
        why,
        current_total: current.values().sum(),
        current_inner_correlation,
        current_recent_sharpe,
        next_lock: next_lock(now_ms()),
    })
}

/// The mean absolute pairwise correlation of the daily PnL of the alphas an allocation gives points
/// to: how alike the chosen set is. A lower figure is a more diverse book. `None` with fewer than
/// two allocated alphas or too little shared history to correlate.
fn inner_correlation(inputs: &[AlphaInput], alloc: &Allocation) -> Option<f64> {
    let points: Vec<_> = alloc
        .points
        .iter()
        .map(|(id, points)| (id.clone(), f64::from(*points)))
        .collect();
    weighted_inner_correlation(inputs, &points)
}

fn weighted_inner_correlation(inputs: &[AlphaInput], weights: &[(String, f64)]) -> Option<f64> {
    let points: BTreeMap<_, _> = weights
        .iter()
        .filter(|(_, points)| *points > 0.0)
        .map(|(id, points)| (id.as_str(), *points))
        .collect();
    let chosen: Vec<_> = inputs
        .iter()
        .filter(|a| points.contains_key(a.id.as_str()))
        .cloned()
        .collect();
    if points.len() != chosen.len() {
        return None;
    }
    let (aligned, rows) = pw_quant::frontier::align(&chosen);
    if aligned.len() < 2 || rows.len() < 20 {
        return None;
    }
    let corr = pw_quant::frontier::correlations(&rows);
    let mut sum = 0.0;
    let mut total = 0.0;
    for a in 0..aligned.len() {
        for b in (a + 1)..aligned.len() {
            let weight = points[aligned[a].as_str()] * points[aligned[b].as_str()];
            sum += weight * corr[a][b].abs();
            total += weight;
        }
    }
    (total > 0.0).then(|| sum / total)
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
    // Compare the other methods using recent Sharpe and weighted inner correlation.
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
                "{} ranks first by recent Sharpe and inner correlation among the other methods ({:.2}).",
                r.label, top
            ));
            if let Some(ic) = r.inner_correlation {
                why.push(if tie_broken {
                    format!(
                        "Its chosen alphas are the least alike of the close methods — a points-weighted mean absolute pairwise correlation of {ic:.2} (lower is more diverse) — so it was preferred on a near-tie of Sharpe."
                    )
                } else {
                    format!(
                        "Its chosen alphas have a points-weighted mean absolute pairwise correlation of {ic:.2} (lower is more diverse)."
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
    let total = if options.november_review {
        methodology::constraints(&options.constraints).total_points
    } else {
        options.constraints.total_points
    };
    // Blending prior weights could reintroduce a position the Pitwall eligibility screen excluded.
    let limited = if options.november_review { a.points.clone() } else { limit_change(&current, &a.points, options.max_change, total) };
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
    /// Whether current points were read from BRAIN before calculating the diff.
    pub refreshed: bool,
    /// Every alpha holding points at the time of review.
    pub holding: Vec<(String, i64)>,
    /// (alpha, points now, points in the plan) for every alpha whose points change.
    pub changes: Vec<(String, i64, u32)>,
    /// Alphas whose points stay the same and require no write.
    pub unchanged: usize,
    /// Alphas outside the plan that hold points: cleared, and left at None.
    pub others_holding: Vec<(String, i64)>,
    /// Counts of successful removals and positive allocations during this attempt.
    pub cleared: usize,
    pub set: usize,
    /// Successful updates in all (`cleared + set`).
    pub patched: usize,
    pub failed: Vec<(String, String)>,
    /// Reserved for compatibility with clients that deserialize older apply reports.
    pub substituted: Vec<(String, String, u32)>,
    /// Points the scope holds afterwards (in a dry run: would hold).
    pub total_after: i64,
    pub verified: bool,
    pub completed_writes: usize,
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

#[derive(Default)]
struct Holdings {
    points: BTreeMap<String, i64>,
    active: BTreeSet<String>,
    unknown_points: bool,
}

/// Uses only holdings observed in the current listing, even when the mirror retains older rows.
async fn holders(
    session: &SessionManager,
    store: &Store,
    scope: &ScopeKey,
) -> Result<Holdings> {
    let scope = ScopeKey::new(&scope.instrument_type, &scope.region, scope.delay, "");
    let fresh = std::sync::Mutex::new(Holdings::default());
    let refresh = pw_sync::sync_alphas_observed(
        session,
        store,
        pw_sync::AlphaSyncOptions {
            set: pw_sync::AlphaSet::Submitted,
            scope: pw_store::alphas::AlphaScope {
                instrument_type: Some(scope.instrument_type.clone()),
                region: Some(scope.region.clone()),
                delay: Some(scope.delay),
                universe: None,
                status: None,
            },
            ..pw_sync::AlphaSyncOptions::default()
        },
        &|alpha| {
            let mut fresh = fresh.lock().unwrap();
            if alpha.status.as_deref() == Some("ACTIVE") { fresh.active.insert(alpha.id.clone()); }
            match alpha.extra.get("osmosisPoints") {
                Some(value) if value.is_null() || value.as_i64() == Some(0) => {}
                Some(value) => match value.as_i64() {
                    Some(points) if (1..=100_000).contains(&points) => {
                        fresh.points.insert(alpha.id.clone(), points);
                    }
                    _ => fresh.unknown_points = true,
                },
                None => fresh.unknown_points = true,
            }
        },
    )
    .await;
    match refresh {
        Ok(_) => {}
        Err(pw_sync::SyncError::Session(SessionError::Locked(s))) => {
            return Err(SessionError::Locked(s).into());
        }
        Err(e) => {
            return Err(OsmosisError::Invalid(format!("BRAIN's current holdings could not be verified: {e}")));
        }
    }
    let fresh = fresh.into_inner().unwrap();
    if fresh.unknown_points {
        return Err(OsmosisError::Invalid("BRAIN did not provide readable Osmosis points for every alpha in the scope".into()));
    }
    Ok(fresh)
}

/// Sets every alpha holding points in a scope to None (the first step before a new allocation),
/// unless `dry_run`; the report lists who held what.
pub async fn clear_scope(
    session: &SessionManager,
    store: &Store,
    scope: &ScopeKey,
    dry_run: bool,
) -> Result<ApplyReport> {
    let lease = if dry_run { None } else { Some(store.osmosis_lease(scope)?) };
    let now = holders(session, store, scope).await?.points;
    let mut report = ApplyReport {
        dry_run,
        refreshed: true,
        holding: now.iter().map(|(id, p)| (id.clone(), *p)).collect(),
        others_holding: now.iter().map(|(id, p)| (id.clone(), *p)).collect(),
        total_after: 0,
        ..ApplyReport::default()
    };
    if dry_run {
        return Ok(report);
    }
    for id in now.keys() {
        if let Some(lease) = &lease { lease.renew()?; }
        match set_points(session, store, id, None).await? {
            Ok(()) => report.cleared += 1,
            Err(e) => report.failed.push((id.clone(), format!("clearing: {e}"))),
        }
    }
    report.patched = report.cleared;
    let actual = holders(session, store, scope).await?.points;
    report.total_after = actual.values().sum();
    report.verified = actual.is_empty();
    Ok(report)
}

/// Reviews a point-in-time allocation, then applies only its changes and verifies live holdings.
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
    let target: BTreeMap<String, i64> = alloc.iter().map(|(id, points)| (id.clone(), i64::from(*points))).collect();
    if target.len() != alloc.len() || plan.allocations.as_array().map_or(0, Vec::len) != alloc.len() {
        return Err(OsmosisError::Invalid("The allocation contains duplicate or invalid entries".into()));
    }
    let total: u64 = alloc.iter().map(|(_, p)| u64::from(*p)).sum();
    let required = Constraints::default();
    if total != u64::from(required.total_points) {
        return Err(OsmosisError::Invalid(format!("A live Osmosis plan needs {} points. This plan has {total}.", required.total_points)));
    }
    let min_alphas = options.constraints.min_alphas.max(required.min_alphas);
    if alloc.len() < min_alphas {
        return Err(OsmosisError::Invalid(format!(
            "The plan covers {} alphas. Osmosis needs at least {min_alphas}.", alloc.len(),
        )));
    }
    if alloc.iter().any(|(_, p)| *p == 0 || *p > 100_000) {
        return Err(OsmosisError::Invalid(
            "every alpha in a plan holds 1 to 100,000 points".into(),
        ));
    }

    if !dry_run && plan.status != "draft" {
        return Err(OsmosisError::Invalid("Only an open draft can be reviewed or applied".into()));
    }
    let lease = store.osmosis_lease(&scope)?;
    let live = holders(session, store, &scope).await?;
    lease.renew()?;
    let now = live.points;
    let eligible: BTreeSet<_> = store.osmosis_alphas(&scope, pw_sync::pnl::PNL)?.into_iter().map(|a| a.alpha_id).collect();
    if let Some(id) = target.keys().find(|id| !eligible.contains(*id) || !live.active.contains(*id)) {
        return Err(OsmosisError::Invalid(format!("{id} is no longer eligible for this scope. Prepare a new plan.")));
    }
    let in_plan = |id: &str| alloc.iter().any(|(x, _)| x == id);
    let mut report = ApplyReport {
        dry_run,
        refreshed: true,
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
    report.changes.extend(report.others_holding.iter().map(|(id, points)| (id.clone(), *points, 0)));
    report.changes.sort_by_key(|(_, before, after)| (i64::from(*after) >= *before, *after));
    if plan.status != "draft" { return Ok(report); }
    let prior = store.osmosis_review(plan_id)?;
    let mut review = match prior {
        Some(prior) if !dry_run || (!prior.verified && (!prior.completed_writes.is_empty() || prior.in_flight.is_some())) => prior,
        _ if dry_run => AllocationReview {
            snapshot: now.clone(), expected: now.clone(), in_flight: None, completed_writes: Vec::new(), verified: false,
        },
        None => return Err(OsmosisError::Invalid("Dry-run this plan before applying it".into())),
        Some(_) => unreachable!(),
    };
    reconcile_review(&mut review, &now)?;
    store.save_osmosis_review(plan_id, &review)?;
    report.completed_writes = review.completed_writes.len();
    if dry_run { return Ok(report); }

    // Decreases precede increases, preserving the scope's point ceiling during a partial apply.
    for (id, _, points) in &report.changes {
        lease.renew()?;
        review.in_flight = Some((id.clone(), *points));
        store.save_osmosis_review(plan_id, &review)?;
        match set_points(session, store, id, (*points != 0).then_some(*points)).await? {
            Ok(()) => {
                record_points(&mut review, id, *points);
                store.save_osmosis_review(plan_id, &review)?;
                if *points == 0 { report.cleared += 1; } else { report.set += 1; }
            }
            Err(e) => {
                report.failed.push((id.clone(), e));
                break;
            }
        }
    }
    report.patched = report.cleared + report.set;
    let actual = holders(session, store, &scope).await?.points;
    lease.renew()?;
    report.total_after = actual.values().sum();
    report.verified = actual == target;
    if report.verified {
        reconcile_review(&mut review, &actual)?;
        review.verified = true;
        store.save_osmosis_review(plan_id, &review)?;
        report.failed.clear();
        store.mark_osmosis_applied(plan_id)?;
    } else if report.failed.is_empty() {
        report.failed.push(("Scope".into(), "Final holdings could not be verified against the reviewed allocation. Read the live holdings before resuming.".into()));
    }
    report.completed_writes = review.completed_writes.len();
    Ok(report)
}

fn record_points(review: &mut AllocationReview, id: &str, points: u32) {
    if points == 0 { review.expected.remove(id); }
    else { review.expected.insert(id.to_string(), i64::from(points)); }
    review.completed_writes.push((id.to_string(), points));
    review.in_flight = None;
}

fn reconcile_review(review: &mut AllocationReview, actual: &BTreeMap<String, i64>) -> Result<()> {
    if *actual == review.expected { return Ok(()); }
    if let Some((id, points)) = review.in_flight.clone() {
        let mut reconciled = review.clone();
        record_points(&mut reconciled, &id, points);
        if *actual == reconciled.expected {
            *review = reconciled;
            return Ok(());
        }
    }
    Err(OsmosisError::Invalid("Live points changed since the review. Review the scope again before writing points.".into()))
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
            os_sharpe: None,
            is_sharpe: None,
            turnover: None,
            investability_ratio: None,
        };
        let b = AlphaInput {
            id: "b".into(),
            days: (0..300).collect(),
            pnl: (0..300).map(|i| if i % 2 == 0 { 2.0 } else { -1.0 }).collect(),
            os_start: None,
            os_sharpe: None,
            is_sharpe: None,
            turnover: None,
            investability_ratio: None,
        };
        let s = book_sharpe(&[a, b], &[("a".into(), 0.5), ("b".into(), 0.5)], 126).unwrap();
        assert!(s > 0.0);
    }

    #[test]
    fn contribution_uses_only_shared_days_after_each_members_os_start() {
        let make = |id: &str, start, days: Vec<i32>| AlphaInput {
            id: id.into(),
            pnl: days.iter().map(|d| f64::from(d % 5 - 2) + if id == "a" { 0.5 } else { 0.0 }).collect(),
            days,
            os_start: start,
            os_sharpe: None,
            is_sharpe: None,
            turnover: None,
            investability_ratio: None,
        };
        let a = make("a", Some(0), (0..150).collect());
        let mut b = make("b", Some(60), (0..150).filter(|d| d % 10 != 0).collect());
        let points = vec![("a".into(), 50_000), ("b".into(), 50_000)];
        let report = contribution(&[a.clone(), b.clone()], &points).unwrap();
        assert_eq!(report.common_os_days, 81);
        assert_eq!(report.rows.len(), 2);
        assert_eq!(report.rows[0].alpha_id, "a");
        assert_eq!(report.rows[0].positive_windows, 1);
        b.os_start = None;
        assert!(contribution(&[a, b], &points).is_none());
    }

    #[test]
    fn inner_correlation_rises_with_an_alike_alpha() {
        let mk = |id: &str, f: &dyn Fn(usize) -> f64| AlphaInput {
            id: id.into(),
            days: (0..60).collect(),
            pnl: (0..60).map(|i| f(i as usize)).collect(),
            os_start: None,
            os_sharpe: None,
            is_sharpe: None,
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

}
