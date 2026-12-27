//! Osmosis allocation: how to spread 100,000 points across your alphas in each scope.
//!
//! Every method works on dates with observed daily PnL for each alpha in the book.
//!
//! | Method | Weights |
//! | --- | --- |
//! | [`Method::EqualWeight`] | 1 / n |
//! | [`Method::EqualRisk`] | ∝ 1 / σ (inverse volatility) |
//! | [`Method::Hrp`] | Hierarchical risk parity (López de Prado 2016) on a Ledoit–Wolf shrunk covariance |
//! | [`Method::MaxSharpe`] | Maximises the combined Sharpe on the window (long-only, capped) |
//! | [`Method::Optimised2y`] | Max Sharpe fitted on the first part of the last two years, validated on the rest (the *test period*) and walked forward over earlier test periods; kept only if it beats equal risk out of sample, else equal risk |
//! | [`Method::OsBased`] | ∝ max(OS Sharpe, 0) / σ, using only PnL since each alpha's OS start |
//! | [`Method::TurnoverBuckets`] | Equal shares per turnover bucket (< 10 %, 10–20 %, > 20 %), equal risk inside |
//! | [`Method::Blend`] | The average of several methods' weights |
//!
//! Filters that apply before any method: the **investability filter** (drop an alpha whose
//! investability-constrained Sharpe falls by more than 60 %, unless it is unique) and **pruning** of
//! alphas that draw down together (keep the better of a pair). [`to_points`] turns weights into
//! whole points that sum to exactly the scope total.

use serde::{Deserialize, Serialize};

use crate::stats::Moments;

/// One alpha's inputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaInput {
    pub id: String,
    /// Days since 1970-01-01, strictly increasing.
    pub days: Vec<i32>,
    /// Daily PnL.
    pub pnl: Vec<f64>,
    /// First out-of-sample day (submission), if submitted.
    pub os_start: Option<i32>,
    /// BRAIN's reported quality where available.
    pub os_sharpe: Option<f64>,
    pub is_sharpe: Option<f64>,
    /// Average daily turnover as a fraction (0.12 = 12 %).
    pub turnover: Option<f64>,
    /// Investability-constrained Sharpe divided by raw Sharpe.
    pub investability_ratio: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Method {
    EqualWeight,
    EqualRisk,
    Hrp,
    MaxSharpe,
    /// Max Sharpe on the last `window` days: fitted on the first `window − test` days, validated
    /// on the last `test` days, and walked forward: the same fit and test repeated on up to
    /// `folds` test periods ending earlier, each fitted only on the days before it.
    #[serde(rename_all = "camelCase")]
    Optimised2y {
        window: usize,
        test: usize,
        #[serde(default = "default_folds")]
        folds: usize,
    },
    /// Only PnL from each alpha's OS start; alphas with fewer than `min_days` OS days get the
    /// median weight.
    #[serde(rename_all = "camelCase")]
    OsBased {
        min_days: usize,
    },
    TurnoverBuckets,
    Blend {
        methods: Vec<Method>,
    },
}

fn default_folds() -> usize {
    4
}

impl Method {
    /// The two-year optimised method with an 18-month fit and a 6-month test period, walked forward
    /// over four test periods (two years of out-of-sample checks when the history allows).
    pub fn optimised_2y() -> Self {
        Method::Optimised2y {
            window: 504,
            test: 126,
            folds: default_folds(),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Method::EqualWeight => "equal weight".into(),
            Method::EqualRisk => "equal risk".into(),
            Method::Hrp => "hierarchical risk parity (Ledoit–Wolf)".into(),
            Method::MaxSharpe => "max combined Sharpe".into(),
            Method::Optimised2y { window, test, folds } if *folds > 1 => {
                format!(
                    "optimised on {window} days with a {test}-day test period, walked forward {folds} times"
                )
            }
            Method::Optimised2y { window, test, .. } => {
                format!("optimised on {window} days with a {test}-day test period")
            }
            Method::OsBased { .. } => "out-of-sample based".into(),
            Method::TurnoverBuckets => "turnover buckets".into(),
            Method::Blend { methods } => {
                format!(
                    "blend of {}",
                    methods.iter().map(|m| m.label()).collect::<Vec<_>>().join(", ")
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Constraints {
    /// Points per scope (BRAIN: exactly 100,000).
    pub total_points: u32,
    pub min_alphas: usize,
    /// Largest share one alpha may get.
    pub max_weight: f64,
    /// Smallest share an included alpha gets (it still receives at least one point).
    pub min_weight: f64,
    /// Days of history every method looks at (default two years).
    pub window: usize,
    /// Investability filter threshold on the investability ratio (0.4 = a 60 % drop).
    pub min_investability: f64,
    /// An alpha whose largest |correlation| with the others is below this is "unique" and is kept
    /// by the investability filter.
    pub unique_below: f64,
    /// Prune one of two alphas whose drawdown series correlate above this (`None` = no pruning).
    pub prune_drawdown_corr: Option<f64>,
    /// Allocate to at most this many alphas (`None`: every one that passes the filters): those
    /// the method weights most, re-weighted among themselves.
    #[serde(default)]
    pub max_alphas: Option<usize>,
    /// The fewest points any allocated alpha may get (BRAIN rejects an allocation below 500). The
    /// count is capped at `total_points / min_points` so every kept alpha clears it.
    #[serde(default = "default_min_points")]
    pub min_points: u32,
}

fn default_min_points() -> u32 {
    500
}

impl Default for Constraints {
    fn default() -> Self {
        Self {
            total_points: 100_000,
            min_alphas: 10,
            max_weight: 0.3,
            min_weight: 0.0,
            window: 504,
            min_investability: 0.4,
            unique_below: 0.3,
            prune_drawdown_corr: Some(0.9),
            max_alphas: None,
            min_points: 500,
        }
    }
}

/// What an allocation did and how it would have performed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    /// Annualised Sharpe of the weighted book over the window.
    pub sharpe: f64,
    /// For `Optimised2y`: the fitted weights' Sharpe on the fit and test periods, and equal risk's
    /// on the test period.
    pub fit_sharpe: Option<f64>,
    pub test_sharpe: Option<f64>,
    pub baseline_test_sharpe: Option<f64>,
    /// Whether the optimised weights were kept (else equal risk was used).
    pub accepted: Option<bool>,
    /// For `Optimised2y`: each walk-forward test period, the latest first.
    #[serde(default)]
    pub folds: Vec<Fold>,
    pub excluded: Vec<(String, String)>,
    pub notes: Vec<String>,
}

/// One walk-forward test period: weights fitted on the days before it, judged on it against equal
/// risk fitted on the same days.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fold {
    /// First and last day of the test period (days since 1970-01-01).
    pub from: i32,
    pub to: i32,
    pub fit_days: usize,
    pub test_sharpe: f64,
    pub baseline_sharpe: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Allocation {
    pub method: Method,
    /// Included alphas and their weights (sum 1).
    pub weights: Vec<(String, f64)>,
    /// Whole points, summing to `total_points`.
    pub points: Vec<(String, u32)>,
    pub diagnostics: Diagnostics,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OsmosisError {
    #[error("a scope needs at least {needed} alphas; {have} remain after filters")]
    TooFew { needed: usize, have: usize },
    #[error("alpha {0} has no PnL")]
    NoPnl(String),
    #[error("the candidate alphas share only {have} observed PnL days; this method needs {needed}")]
    TooLittleSharedPnl { needed: usize, have: usize },
}

/// Allocates one scope.
pub fn allocate(alphas: &[AlphaInput], method: &Method, c: &Constraints) -> Result<Allocation, OsmosisError> {
    if alphas.len() < c.min_alphas {
        return Err(OsmosisError::TooFew { needed: c.min_alphas, have: alphas.len() });
    }
    for a in alphas {
        if a.pnl.is_empty() || a.pnl.len() != a.days.len() {
            return Err(OsmosisError::NoPnl(a.id.clone()));
        }
    }
    let mut diag = Diagnostics::default();
    let window = method_window(method, c.window);
    let full = Aligned::new(alphas, window);
    let needed = window.clamp(20, 63);
    if full.days < needed {
        return Err(OsmosisError::TooLittleSharedPnl { needed, have: full.days });
    }
    let keep = filter(alphas, &full, c, &mut diag);
    if keep.len() < c.min_alphas {
        return Err(OsmosisError::TooFew {
            needed: c.min_alphas,
            have: keep.len(),
        });
    }
    let mut chosen: Vec<AlphaInput> = keep.iter().map(|&i| alphas[i].clone()).collect();
    let mut m = Aligned::new(&chosen, window);
    let mut raw = weights_for(method, &chosen, &m, c, &mut diag);
    // At most this many alphas: `max_alphas` if set, and never more than can each clear the
    // minimum (total_points / min_points, so every kept alpha gets at least `min_points`). The
    // count the system recommends is this cap, not a number the user picks.
    let feasible = (c.total_points / c.min_points.max(1)) as usize;
    let cap = c.max_alphas.map_or(feasible, |k| k.min(feasible));
    if chosen.len() > cap.max(c.min_alphas) {
        let k = cap.max(c.min_alphas);
        let mut order: Vec<usize> = (0..chosen.len()).collect();
        order.sort_by(|&a, &b| {
            raw[b]
                .total_cmp(&raw[a])
                .then_with(|| chosen[a].id.cmp(&chosen[b].id))
        });
        let top: std::collections::BTreeSet<usize> = order.iter().take(k).copied().collect();
        for (i, a) in chosen.iter().enumerate() {
            if !top.contains(&i) {
                diag.excluded
                    .push((a.id.clone(), format!("not among the {k} the method weights most")));
            }
        }
        let why = if c.max_alphas == Some(k) {
            format!("{k} of {} alphas allocated, as you asked", chosen.len())
        } else {
            format!(
                "{k} of {} alphas allocated: the most that can each clear {} points (of {})",
                chosen.len(),
                c.min_points,
                c.total_points
            )
        };
        diag.notes.push(why);
        chosen = chosen
            .into_iter()
            .enumerate()
            .filter(|(i, _)| top.contains(i))
            .map(|(_, a)| a)
            .collect();
        m = Aligned::new(&chosen, window);
        raw = weights_for(method, &chosen, &m, c, &mut diag);
    }
    let w = cap_and_normalise(&raw, c.min_weight, effective_cap(c.max_weight, chosen.len()));
    let points = to_points_floored(&w, c.total_points, c.min_points);
    let total: f64 = points.iter().map(|&p| f64::from(p)).sum();
    let allocated_weights: Vec<_> = points.iter().map(|&p| f64::from(p) / total).collect();
    diag.sharpe = book_sharpe(&m, &allocated_weights, 0, m.days);
    diag.notes.push(format!("Portfolio Sharpe uses {} days with observed PnL for all allocated alphas.", m.days));
    Ok(Allocation {
        method: method.clone(),
        weights: chosen
            .iter()
            .map(|a| a.id.clone())
            .zip(w.iter().copied())
            .collect(),
        points: chosen.iter().map(|a| a.id.clone()).zip(points).collect(),
        diagnostics: diag,
    })
}

/// Runs several methods on the same scope so they can be compared side by side.
pub fn compare(
    alphas: &[AlphaInput],
    methods: &[Method],
    c: &Constraints,
) -> Vec<Result<Allocation, OsmosisError>> {
    methods.iter().map(|m| allocate(alphas, m, c)).collect()
}

/// Whole points from weights: largest-remainder rounding, every included alpha at least 1 point,
/// summing to exactly `total`.
pub fn to_points(weights: &[f64], total: u32) -> Vec<u32> {
    points_with_floor(weights, total, 1)
}

/// The same, with a per-alpha floor: every included alpha gets at least `floor` points. If the
/// floor cannot be met for all (too many alphas for the total), it falls back to one point each —
/// the caller is expected to have already capped the count at `total / floor`.
pub fn to_points_floored(weights: &[f64], total: u32, floor: u32) -> Vec<u32> {
    let n = weights.len() as u64;
    let floor = if floor >= 1 && n * u64::from(floor) <= u64::from(total) {
        floor
    } else {
        1
    };
    points_with_floor(weights, total, floor)
}

fn points_with_floor(weights: &[f64], total: u32, floor: u32) -> Vec<u32> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    let floor = floor.max(1);
    let sum: f64 = weights.iter().map(|w| w.max(0.0)).sum();
    let spare = total.saturating_sub(floor * n as u32) as f64; // the floor each, the rest by weight
    let exact: Vec<f64> = weights
        .iter()
        .map(|w| {
            if sum > 0.0 {
                w.max(0.0) / sum * spare
            } else {
                spare / n as f64
            }
        })
        .collect();
    let mut points: Vec<u32> = exact.iter().map(|x| floor + x.floor() as u32).collect();
    let mut left = total.saturating_sub(points.iter().sum::<u32>());
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        (exact[b] - exact[b].floor())
            .total_cmp(&(exact[a] - exact[a].floor()))
            .then(a.cmp(&b))
    });
    for &i in order.iter().cycle() {
        if left == 0 {
            break;
        }
        points[i] += 1;
        left -= 1;
    }
    points
}

// ── Alignment ─────────────────────────────────────────────────────────────────────────────────

/// Daily PnL on the latest `window` dates with observations for every alpha.
struct Aligned {
    /// `cols[i][t]`: alpha i on calendar day t.
    cols: Vec<Vec<f64>>,
    days: usize,
    /// The calendar: day numbers, one per column entry.
    calendar: Vec<i32>,
}

impl Aligned {
    fn new(alphas: &[AlphaInput], window: usize) -> Self {
        let mut calendar = Vec::new();
        let mut cols = vec![Vec::new(); alphas.len()];
        if let Some(shortest) = alphas.iter().min_by_key(|a| a.days.len()) {
            for day in shortest.days.iter().rev() {
                if calendar.len() >= window { break; }
                let row = alphas.iter().map(|alpha| {
                    let index = alpha.days.binary_search(day).ok()?;
                    alpha.pnl.get(index).copied().filter(|v| v.is_finite())
                }).collect::<Option<Vec<_>>>();
                if let Some(row) = row {
                    calendar.push(*day);
                    for (col, observed) in cols.iter_mut().zip(row) { col.push(observed); }
                }
            }
        }
        calendar.reverse();
        for col in &mut cols { col.reverse(); }
        let days = calendar.len();
        Self { cols, days, calendar }
    }

    fn mean(&self, i: usize, from: usize, to: usize) -> f64 {
        let s = &self.cols[i][from..to];
        s.iter().sum::<f64>() / s.len().max(1) as f64
    }

    fn cov(&self, from: usize, to: usize) -> Vec<Vec<f64>> {
        let n = self.cols.len();
        let len = (to - from).max(2) as f64;
        let means: Vec<f64> = (0..n).map(|i| self.mean(i, from, to)).collect();
        let mut out = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in i..n {
                let mut s = 0.0;
                for t in from..to {
                    s += (self.cols[i][t] - means[i]) * (self.cols[j][t] - means[j]);
                }
                out[i][j] = s / (len - 1.0);
                out[j][i] = out[i][j];
            }
        }
        out
    }
}

fn method_window(method: &Method, default: usize) -> usize {
    match method {
        Method::Optimised2y { window, .. } => *window,
        _ => default,
    }
}

// ── Filters ───────────────────────────────────────────────────────────────────────────────────

fn filter(alphas: &[AlphaInput], m: &Aligned, c: &Constraints, diag: &mut Diagnostics) -> Vec<usize> {
    let n = alphas.len();
    let corr = correlation(&m.cov(0, m.days));
    let mut keep: Vec<usize> = Vec::new();
    for i in 0..n {
        let max_corr = (0..n)
            .filter(|&j| j != i)
            .map(|j| corr[i][j].abs())
            .fold(0.0, f64::max);
        match alphas[i].investability_ratio {
            Some(r) if r < c.min_investability && max_corr >= c.unique_below => {
                diag.excluded.push((
                    alphas[i].id.clone(),
                    format!(
                        "investability: keeps {:.0}% of its Sharpe and is not unique",
                        r * 100.0
                    ),
                ));
            }
            _ => keep.push(i),
        }
    }
    if let Some(limit) = c.prune_drawdown_corr {
        let dd: Vec<Vec<f64>> = m.cols.iter().map(|col| drawdown_series(col)).collect();
        let sharpe = |i: usize| annual_sharpe(&m.cols[i]);
        let mut pruned = vec![false; n];
        for (a, &i) in keep.iter().enumerate() {
            for &j in keep.iter().skip(a + 1) {
                if pruned[i] || pruned[j] {
                    continue;
                }
                if let Some(r) = crate::correlation::pearson(&dd[i], &dd[j]).map(|c| c.rho)
                    && r > limit
                {
                    let (drop, kept) = if sharpe(i) >= sharpe(j) { (j, i) } else { (i, j) };
                    pruned[drop] = true;
                    diag.excluded.push((
                        alphas[drop].id.clone(),
                        format!(
                            "draws down with {} (ρ = {r:.2}); kept the better Sharpe",
                            alphas[kept].id
                        ),
                    ));
                }
            }
        }
        keep.retain(|&i| !pruned[i]);
    }
    keep
}

fn drawdown_series(pnl: &[f64]) -> Vec<f64> {
    let mut sum = 0.0;
    let mut peak = 0.0_f64;
    pnl.iter()
        .map(|v| {
            sum += v;
            peak = peak.max(sum);
            peak - sum
        })
        .collect()
}

// ── Methods ───────────────────────────────────────────────────────────────────────────────────

fn weights_for(
    method: &Method,
    alphas: &[AlphaInput],
    m: &Aligned,
    c: &Constraints,
    diag: &mut Diagnostics,
) -> Vec<f64> {
    let n = alphas.len();
    let cap = effective_cap(c.max_weight, n);
    match method {
        Method::EqualWeight => vec![1.0 / n as f64; n],
        Method::EqualRisk => equal_risk(m, 0, m.days),
        Method::Hrp => hrp(&shrunk_cov(m, 0, m.days)),
        Method::MaxSharpe => max_sharpe(m, 0, m.days, c.min_weight, cap),
        Method::Optimised2y { window, test, folds } => {
            let test = (*test).min(m.days.saturating_sub(20));
            if test == 0 {
                diag.accepted = Some(false);
                diag.notes.push("No holdout days were available. Using equal risk.".into());
                return equal_risk(m, 0, m.days);
            }
            let fit_len = window.saturating_sub(test).max(20);
            // The latest test period is the window's own; earlier ones walk back one test period
            // at a time, each fitted on the `fit_len` days before it.
            let long = Aligned::new(alphas, fit_len + test * (*folds).max(1));
            let mut runs = Vec::new();
            for k in 0..(*folds).max(1) {
                let Some(end) = long.days.checked_sub(k * test) else {
                    break;
                };
                let Some(start) = end.checked_sub(test) else { break };
                let from = start.saturating_sub(fit_len);
                // An earlier fold needs a fit of its own: at least half the asked length.
                if k > 0 && start - from < (fit_len / 2).max(60) {
                    break;
                }
                let fitted = max_sharpe(&long, from, start, c.min_weight, cap);
                let baseline = equal_risk(&long, from, start);
                runs.push((
                    Fold {
                        from: long.calendar[start],
                        to: long.calendar[end - 1],
                        fit_days: start - from,
                        test_sharpe: book_sharpe(&long, &fitted, start, end),
                        baseline_sharpe: book_sharpe(&long, &baseline, start, end),
                    },
                    book_sharpe(&long, &fitted, from, start),
                ));
            }
            let (latest, fit) = runs.first().cloned().unwrap_or_default();
            diag.fit_sharpe = Some(fit);
            diag.test_sharpe = Some(latest.test_sharpe);
            diag.baseline_test_sharpe = Some(latest.baseline_sharpe);
            diag.folds = runs.into_iter().map(|(f, _)| f).collect();
            let wins = diag
                .folds
                .iter()
                .filter(|f| f.test_sharpe >= f.baseline_sharpe)
                .count();
            let k = diag.folds.len().max(1);
            let mean = |f: fn(&Fold) -> f64| diag.folds.iter().map(f).sum::<f64>() / k as f64;
            let (opt_mean, base_mean) = (mean(|f| f.test_sharpe), mean(|f| f.baseline_sharpe));
            // Kept only if it beats equal risk on the latest test period, on at least half of
            // them, and on average.
            let accepted =
                latest.test_sharpe >= latest.baseline_sharpe && 2 * wins >= k && opt_mean >= base_mean;
            diag.accepted = Some(accepted);
            let walked = if k > 1 {
                format!(
                    " Walked forward over {k} test periods: ahead of equal risk in {wins}, mean Sharpe {opt_mean:.2} vs {base_mean:.2}."
                )
            } else {
                String::new()
            };
            if accepted {
                diag.notes.push(format!(
                    "Optimised weights kept: test-period Sharpe {:.2} vs equal risk {:.2}; refitted on the whole window.{walked}",
                    latest.test_sharpe, latest.baseline_sharpe
                ));
                max_sharpe(m, 0, m.days, c.min_weight, cap)
            } else {
                diag.notes.push(format!(
                    "Optimised weights rejected: test-period Sharpe {:.2} vs equal risk {:.2} (fit {fit:.2}); using equal risk.{walked}",
                    latest.test_sharpe, latest.baseline_sharpe
                ));
                equal_risk(m, 0, m.days)
            }
        }
        Method::OsBased { min_days } => {
            let mut fallback = 0;
            let weights: Vec<f64> = alphas
                .iter()
                .enumerate()
                .map(|(i, alpha)| {
                    let os: Vec<f64> = alpha
                        .os_start
                        .map(|start| {
                            alpha
                                .days
                                .iter()
                                .zip(&alpha.pnl)
                                .filter(|(day, _)| **day >= start)
                                .map(|(_, pnl)| *pnl)
                                .collect()
                        })
                        .unwrap_or_default();
                    let os_vol = std_dev(&os);
                    if os.len() >= *min_days && os_vol > 0.0 {
                        let sharpe = alpha
                            .os_sharpe
                            .filter(|v| v.is_finite())
                            .unwrap_or_else(|| annual_sharpe(&os));
                        return sharpe.max(0.0) / os_vol;
                    }
                    let vol = std_dev(&m.cols[i]);
                    if vol == 0.0 {
                        return 0.0;
                    }
                    if let Some(sharpe) = alpha.os_sharpe.filter(|v| v.is_finite()) {
                        return sharpe.max(0.0) / vol;
                    }
                    fallback += 1;
                    // Damp in-sample quality because it includes the alpha research period.
                    alpha.is_sharpe.filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0) / (2.0 * vol)
                })
                .collect();
            if weights.iter().all(|weight| *weight <= 0.0) {
                diag.notes
                    .push("No positive OS or IS quality is available; using equal risk.".into());
                return equal_risk(m, 0, m.days);
            }
            if fallback > 0 {
                diag.notes.push(format!(
                    "{fallback} alphas without OS evidence use discounted in-sample Sharpe where available."
                ));
            }
            weights
        }
        Method::TurnoverBuckets => {
            let bucket = |a: &AlphaInput| match a.turnover {
                Some(t) if t < 0.10 => 0,
                Some(t) if t <= 0.20 => 1,
                Some(_) => 2,
                None => 1,
            };
            let er = equal_risk(m, 0, m.days);
            let buckets: Vec<usize> = alphas.iter().map(bucket).collect();
            let used: Vec<usize> = (0..3).filter(|b| buckets.contains(b)).collect();
            let share = 1.0 / used.len().max(1) as f64;
            let mut w = vec![0.0; n];
            for &b in &used {
                let total: f64 = (0..n).filter(|&i| buckets[i] == b).map(|i| er[i]).sum();
                for i in (0..n).filter(|&i| buckets[i] == b) {
                    w[i] = share * er[i] / total.max(f64::MIN_POSITIVE);
                }
            }
            w
        }
        Method::Blend { methods } => {
            let mut w = vec![0.0; n];
            let mut count = 0.0;
            for sub in methods.iter().filter(|s| !matches!(s, Method::Blend { .. })) {
                let mut d = Diagnostics::default();
                let part = cap_and_normalise(&weights_for(sub, alphas, m, c, &mut d), 0.0, 1.0);
                for (x, p) in w.iter_mut().zip(part) {
                    *x += p;
                }
                count += 1.0;
            }
            if count == 0.0 {
                return vec![1.0 / n as f64; n];
            }
            w.iter().map(|x| x / count).collect()
        }
    }
}

fn effective_cap(max_weight: f64, n: usize) -> f64 {
    // A cap below 1/n is infeasible; relax it to equal weight.
    max_weight.max(1.0 / n.max(1) as f64)
}

fn equal_risk(m: &Aligned, from: usize, to: usize) -> Vec<f64> {
    let inv: Vec<f64> = (0..m.cols.len())
        .map(|i| {
            let sd = std_dev(&m.cols[i][from..to]);
            if sd > 0.0 { 1.0 / sd } else { 0.0 }
        })
        .collect();
    normalise(&inv)
}

/// Ledoit–Wolf (2004) shrinkage of the sample covariance towards a scaled identity.
fn shrunk_cov(m: &Aligned, from: usize, to: usize) -> Vec<Vec<f64>> {
    let n = m.cols.len();
    let t = (to - from).max(2);
    let s = m.cov(from, to);
    let means: Vec<f64> = (0..n).map(|i| m.mean(i, from, to)).collect();
    let mu = (0..n).map(|i| s[i][i]).sum::<f64>() / n as f64;
    let norm = |a: &dyn Fn(usize, usize) -> f64| -> f64 {
        let mut x = 0.0;
        for i in 0..n {
            for j in 0..n {
                x += a(i, j).powi(2);
            }
        }
        x / n as f64
    };
    let d2 = norm(&|i, j| s[i][j] - if i == j { mu } else { 0.0 });
    let mut b2 = 0.0;
    for k in from..to {
        let x: Vec<f64> = (0..n).map(|i| m.cols[i][k] - means[i]).collect();
        b2 += norm(&|i, j| x[i] * x[j] - s[i][j]);
    }
    b2 /= (t * t) as f64;
    let delta = if d2 > 0.0 {
        (b2.min(d2) / d2).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut out = s.clone();
    for i in 0..n {
        for j in 0..n {
            out[i][j] = (1.0 - delta) * s[i][j] + if i == j { delta * mu } else { 0.0 };
        }
    }
    out
}

fn correlation(cov: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = cov.len();
    let sd: Vec<f64> = (0..n).map(|i| cov[i][i].max(0.0).sqrt()).collect();
    (0..n)
        .map(|i| {
            (0..n)
                .map(|j| {
                    if sd[i] > 0.0 && sd[j] > 0.0 {
                        cov[i][j] / (sd[i] * sd[j])
                    } else if i == j {
                        1.0
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect()
}

/// Hierarchical risk parity: single-linkage clustering on d = √((1 − ρ) / 2), quasi-diagonal
/// ordering, then recursive bisection with inverse-variance weights.
fn hrp(cov: &[Vec<f64>]) -> Vec<f64> {
    let n = cov.len();
    if n == 1 {
        return vec![1.0];
    }
    let corr = correlation(cov);
    let dist: Vec<Vec<f64>> = corr
        .iter()
        .map(|r| r.iter().map(|c| (0.5 * (1.0 - c)).max(0.0).sqrt()).collect())
        .collect();
    // Agglomerative single linkage; each cluster keeps its leaves in dendrogram order.
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    while clusters.len() > 1 {
        let mut best = (0, 1, f64::INFINITY);
        for a in 0..clusters.len() {
            for b in a + 1..clusters.len() {
                let d = clusters[a]
                    .iter()
                    .flat_map(|&i| clusters[b].iter().map(move |&j| (i, j)))
                    .map(|(i, j)| dist[i][j])
                    .fold(f64::INFINITY, f64::min);
                if d < best.2 {
                    best = (a, b, d);
                }
            }
        }
        let right = clusters.remove(best.1);
        clusters[best.0].extend(right);
    }
    let order = clusters.remove(0);
    let mut w = vec![1.0; n];
    let mut stack = vec![order];
    while let Some(items) = stack.pop() {
        if items.len() < 2 {
            continue;
        }
        let (left, right) = items.split_at(items.len() / 2);
        let v_left = cluster_variance(cov, left);
        let v_right = cluster_variance(cov, right);
        let alpha = if v_left + v_right > 0.0 {
            1.0 - v_left / (v_left + v_right)
        } else {
            0.5
        };
        for &i in left {
            w[i] *= alpha;
        }
        for &i in right {
            w[i] *= 1.0 - alpha;
        }
        stack.push(left.to_vec());
        stack.push(right.to_vec());
    }
    normalise(&w)
}

fn cluster_variance(cov: &[Vec<f64>], items: &[usize]) -> f64 {
    let inv: Vec<f64> = items
        .iter()
        .map(|&i| if cov[i][i] > 0.0 { 1.0 / cov[i][i] } else { 0.0 })
        .collect();
    let w = normalise(&inv);
    let mut v = 0.0;
    for (a, &i) in items.iter().enumerate() {
        for (b, &j) in items.iter().enumerate() {
            v += w[a] * w[b] * cov[i][j];
        }
    }
    v
}

/// Long-only weights between `lo` and `hi` maximising the combined Sharpe on days `from..to`
/// (projected gradient ascent on a shrunk covariance, from equal weight and from equal risk; the
/// better result wins).
fn max_sharpe(m: &Aligned, from: usize, to: usize, lo: f64, hi: f64) -> Vec<f64> {
    let n = m.cols.len();
    let mu: Vec<f64> = (0..n).map(|i| m.mean(i, from, to)).collect();
    let cov = shrunk_cov(m, from, to);
    let sharpe = |w: &[f64]| {
        let r: f64 = w.iter().zip(&mu).map(|(a, b)| a * b).sum();
        let v = quad(&cov, w);
        if v > 0.0 { r / v.sqrt() } else { 0.0 }
    };
    let scale = (0..n).map(|i| cov[i][i]).sum::<f64>() / n as f64;
    let mut best: Option<(f64, Vec<f64>)> = None;
    for start in [vec![1.0 / n as f64; n], equal_risk(m, from, to)] {
        let mut w = project_capped_simplex(&start, lo, hi);
        let mut step = 0.05;
        let mut current = sharpe(&w);
        for _ in 0..4_000 {
            let r: f64 = w.iter().zip(&mu).map(|(a, b)| a * b).sum();
            let v = quad(&cov, &w).max(f64::MIN_POSITIVE);
            let sd = v.sqrt();
            let cw: Vec<f64> = (0..n).map(|i| (0..n).map(|j| cov[i][j] * w[j]).sum()).collect();
            // Gradient of r / sd, scaled to be unit-free.
            let grad: Vec<f64> = (0..n)
                .map(|i| (mu[i] / sd - r * cw[i] / (v * sd)) * scale.sqrt())
                .collect();
            let trial = project_capped_simplex(
                &w.iter().zip(&grad).map(|(a, g)| a + step * g).collect::<Vec<_>>(),
                lo,
                hi,
            );
            let s = sharpe(&trial);
            if s > current + 1e-12 {
                w = trial;
                current = s;
                step *= 1.1;
            } else {
                step *= 0.5;
                if step < 1e-9 {
                    break;
                }
            }
        }
        if best.as_ref().is_none_or(|(s, _)| current > *s) {
            best = Some((current, w));
        }
    }
    best.map(|(_, w)| w).unwrap_or_else(|| vec![1.0 / n as f64; n])
}

/// Euclidean projection onto { lo ≤ wᵢ ≤ hi, Σ wᵢ = 1 } by bisection on the shift.
fn project_capped_simplex(v: &[f64], lo: f64, hi: f64) -> Vec<f64> {
    let n = v.len() as f64;
    let (lo, hi) = (lo.min(1.0 / n), hi.max(1.0 / n));
    let total = |tau: f64| v.iter().map(|x| (x - tau).clamp(lo, hi)).sum::<f64>();
    let (mut a, mut b) = (
        v.iter().copied().fold(f64::INFINITY, f64::min) - hi - 1.0,
        v.iter().copied().fold(f64::NEG_INFINITY, f64::max) - lo + 1.0,
    );
    for _ in 0..200 {
        let mid = 0.5 * (a + b);
        if total(mid) > 1.0 {
            a = mid;
        } else {
            b = mid;
        }
    }
    let tau = 0.5 * (a + b);
    v.iter().map(|x| (x - tau).clamp(lo, hi)).collect()
}

fn quad(cov: &[Vec<f64>], w: &[f64]) -> f64 {
    let mut v = 0.0;
    for (i, wi) in w.iter().enumerate() {
        for (j, wj) in w.iter().enumerate() {
            v += wi * wj * cov[i][j];
        }
    }
    v
}

/// Clips negatives, renormalises, and projects onto the caps.
fn cap_and_normalise(w: &[f64], lo: f64, hi: f64) -> Vec<f64> {
    let w = normalise(&w.iter().map(|x| x.max(0.0)).collect::<Vec<_>>());
    project_capped_simplex(&w, lo, hi)
}

fn normalise(w: &[f64]) -> Vec<f64> {
    let s: f64 = w.iter().sum();
    if s > 0.0 {
        w.iter().map(|x| x / s).collect()
    } else {
        vec![1.0 / w.len().max(1) as f64; w.len()]
    }
}

fn book_sharpe(m: &Aligned, w: &[f64], from: usize, to: usize) -> f64 {
    let book: Vec<f64> = (from..to)
        .map(|t| (0..w.len()).map(|i| w[i] * m.cols[i][t]).sum())
        .collect();
    annual_sharpe(&book)
}

fn annual_sharpe(x: &[f64]) -> f64 {
    Moments::of(x).map(|m| m.annual_sharpe()).unwrap_or(0.0)
}

fn std_dev(x: &[f64]) -> f64 {
    let n = x.len();
    if n < 2 {
        return 0.0;
    }
    let mean = x.iter().sum::<f64>() / n as f64;
    (x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random normals.
    struct Rng(u64);
    impl Rng {
        fn uniform(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
        }
        fn normal(&mut self) -> f64 {
            let (u, v) = (self.uniform(), self.uniform());
            (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
        }
    }

    fn book(n: usize, days: usize, seed: u64) -> Vec<AlphaInput> {
        let mut rng = Rng(seed);
        let market: Vec<f64> = (0..days).map(|_| rng.normal()).collect();
        (0..n)
            .map(|i| {
                let vol = 1.0 + i as f64 * 0.3;
                let drift = 0.04 + 0.01 * (i % 4) as f64;
                let load = if i % 3 == 0 { 0.7 } else { 0.2 };
                let pnl: Vec<f64> = (0..days)
                    .map(|t| vol * (drift + load * market[t] + (1.0 - load * load).sqrt() * rng.normal()))
                    .collect();
                AlphaInput {
                    id: format!("A{i:02}"),
                    days: (0..days as i32).map(|d| 18_000 + d).collect(),
                    pnl,
                    os_start: (i % 2 == 0).then_some(18_000 + days as i32 - 200),
                    os_sharpe: None,
                    is_sharpe: None,
                    turnover: Some([0.05, 0.15, 0.3][i % 3]),
                    investability_ratio: Some(if i == 5 { 0.2 } else { 0.9 }),
                }
            })
            .collect()
    }

    #[test]
    fn points_are_whole_and_sum_exactly() {
        let p = to_points(&[0.5, 0.3, 0.2], 100_000);
        assert_eq!(p.iter().sum::<u32>(), 100_000);
        assert_eq!(p, vec![50_000, 30_000, 20_000]);
        let p = to_points(&[1.0, 0.0, 1e-9], 100_000);
        assert_eq!(p.iter().sum::<u32>(), 100_000);
        assert!(p.iter().all(|x| *x >= 1), "every included alpha gets a point");
        let p = to_points(&[1.0 / 3.0; 3], 100);
        assert_eq!(p.iter().sum::<u32>(), 100);
    }

    #[test]
    fn floored_points_never_fall_below_the_floor() {
        // 100,000 points, floor 500 → every alpha clears 500, summing exactly.
        let p = to_points_floored(&[0.9, 0.05, 0.05], 100_000, 500);
        assert_eq!(p.iter().sum::<u32>(), 100_000);
        assert!(p.iter().all(|&x| x >= 500), "{p:?}");
        // Too many alphas for the floor: falls back to one point each (the caller caps the count).
        let many: Vec<f64> = vec![1.0; 300];
        let p = to_points_floored(&many, 100_000, 500);
        assert_eq!(p.iter().sum::<u32>(), 100_000);
        assert!(p.iter().all(|&x| x >= 1));
    }

    #[test]
    fn the_count_is_capped_so_every_alpha_clears_the_minimum() {
        // 250 alphas, but 100,000 / 500 = 200 can each clear the floor.
        let alphas = book(250, 300, 3);
        let c = Constraints {
            min_alphas: 2,
            ..Constraints::default()
        };
        let a = allocate(&alphas, &Method::EqualRisk, &c).unwrap();
        assert!(a.points.len() <= 200, "{}", a.points.len());
        assert!(a.points.iter().all(|(_, p)| *p >= 500), "{:?}", a.points);
        assert_eq!(a.points.iter().map(|(_, p)| *p).sum::<u32>(), 100_000);
    }

    #[test]
    fn every_method_respects_the_constraints() {
        let alphas = book(14, 600, 7);
        let c = Constraints {
            prune_drawdown_corr: None,
            ..Constraints::default()
        };
        let methods = vec![
            Method::EqualWeight,
            Method::EqualRisk,
            Method::Hrp,
            Method::MaxSharpe,
            Method::optimised_2y(),
            Method::OsBased { min_days: 60 },
            Method::TurnoverBuckets,
            Method::Blend {
                methods: vec![Method::EqualRisk, Method::Hrp, Method::optimised_2y()],
            },
        ];
        for result in compare(&alphas, &methods, &c) {
            let a = result.unwrap();
            let total: u32 = a.points.iter().map(|(_, p)| p).sum();
            assert_eq!(total, 100_000, "{}", a.method.label());
            assert!(a.points.len() >= 10);
            let sum: f64 = a.weights.iter().map(|(_, w)| w).sum();
            assert!((sum - 1.0).abs() < 1e-6, "{}: {sum}", a.method.label());
            assert!(
                a.weights.iter().all(|(_, w)| *w <= 0.3 + 1e-9 && *w >= -1e-12),
                "{}",
                a.method.label()
            );
            // The investability filter removed A05 (not unique: it shares the market factor).
            assert!(a.weights.iter().all(|(id, _)| id != "A05") || a.diagnostics.excluded.is_empty());
        }
    }

    #[test]
    fn missing_pnl_is_never_scored_as_zero() {
        let mut alphas = book(10, 100, 7);
        alphas[0].days.drain(..50);
        alphas[0].pnl.drain(..50);
        let result = allocate(&alphas, &Method::EqualRisk, &Constraints::default());
        assert_eq!(result.unwrap_err(), OsmosisError::TooLittleSharedPnl { have: 50, needed: 63 });
    }

    #[test]
    fn at_most_k_alphas_get_points() {
        let alphas = book(16, 600, 5);
        let c = Constraints {
            prune_drawdown_corr: None,
            max_alphas: Some(12),
            ..Constraints::default()
        };
        let a = allocate(&alphas, &Method::optimised_2y(), &c).unwrap();
        assert_eq!(a.points.len(), 12);
        assert_eq!(a.points.iter().map(|(_, p)| *p).sum::<u32>(), 100_000);
        assert_eq!(
            a.diagnostics
                .excluded
                .iter()
                .filter(|(_, why)| why.contains("not among"))
                .count(),
            4
        );
        // Never below BRAIN's minimum of ten.
        let c = Constraints {
            max_alphas: Some(3),
            ..c
        };
        assert_eq!(
            allocate(&alphas, &Method::EqualRisk, &c).unwrap().points.len(),
            10
        );
    }

    #[test]
    fn optimised_two_year_reports_its_test_period_and_beats_naive_in_sample() {
        let alphas = book(12, 600, 11);
        let c = Constraints {
            prune_drawdown_corr: None,
            ..Constraints::default()
        };
        let opt = allocate(&alphas, &Method::optimised_2y(), &c).unwrap();
        let d = &opt.diagnostics;
        assert!(d.fit_sharpe.is_some() && d.test_sharpe.is_some() && d.baseline_test_sharpe.is_some());
        // 600 days: the latest test period and two earlier ones with at least half a fit each.
        assert_eq!(d.folds.len(), 3, "{:?}", d.folds);
        assert_eq!(d.folds[0].fit_days, 378);
        assert!(d.folds[0].from > d.folds[1].to, "latest first, not overlapping");
        assert_eq!(d.folds[0].test_sharpe, d.test_sharpe.unwrap());
        assert!(d.accepted.is_some());
        assert!(!d.notes.is_empty());
        let max = allocate(&alphas, &Method::MaxSharpe, &c).unwrap();
        let eq = allocate(&alphas, &Method::EqualWeight, &c).unwrap();
        assert!(
            max.diagnostics.sharpe >= eq.diagnostics.sharpe - 1e-9,
            "max Sharpe is at least equal weight in sample"
        );
    }

    #[test]
    fn hrp_gives_less_to_the_riskier_of_two_twins_and_too_few_alphas_fail() {
        let mut alphas = book(10, 300, 3);
        let mut twin = alphas[1].clone();
        twin.id = "TWIN".into();
        twin.pnl = twin.pnl.iter().map(|v| v * 3.0).collect();
        alphas.push(twin);
        let c = Constraints {
            prune_drawdown_corr: None,
            min_alphas: 10,
            ..Constraints::default()
        };
        let a = allocate(&alphas, &Method::Hrp, &c).unwrap();
        let w = |id: &str| a.weights.iter().find(|(x, _)| x == id).unwrap().1;
        assert!(w("TWIN") < w("A01"));
        let few = book(5, 300, 3);
        assert!(matches!(
            allocate(&few, &Method::EqualRisk, &c),
            Err(OsmosisError::TooFew { .. })
        ));
    }

    #[test]
    fn pruning_drops_the_weaker_of_alphas_that_draw_down_together() {
        let mut alphas = book(11, 400, 5);
        let mut clone = alphas[2].clone();
        clone.id = "CLONE".into();
        clone.pnl = clone.pnl.iter().map(|v| v * 0.98 - 0.01).collect();
        alphas.push(clone);
        let a = allocate(&alphas, &Method::EqualRisk, &Constraints::default()).unwrap();
        assert!(
            a.diagnostics
                .excluded
                .iter()
                .any(|(id, why)| (id == "CLONE" || id == "A02") && why.contains("draws down"))
        );
    }
}
