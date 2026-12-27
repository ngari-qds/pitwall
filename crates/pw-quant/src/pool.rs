//! Pool-level tools (roadmap Phase 8): clustering your alphas by the correlation of their daily
//! PnL, and combining a selection of them the way a SuperAlpha would, by several weighting rules.
//!
//! Clustering is average-linkage agglomeration on the distance `1 − ρ`, stopped when the closest
//! two clusters are less correlated than a threshold. The leaf order it produces puts correlated
//! alphas next to each other, which is what makes a heatmap readable.
//!
//! The combo simulator works on date-aligned daily PnL (a missing day counts as zero). With
//! `os_only`, each alpha contributes only from its out-of-sample start, as a SuperAlpha component
//! does after submission.

use serde::{Deserialize, Serialize};

use crate::osmosis::{AlphaInput, Constraints, Method, allocate};
use crate::stats::Moments;

/// Clusters of a correlation matrix (row-major, `n × n`; NaN treated as 0).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clustering {
    /// Members of each cluster, largest first.
    pub clusters: Vec<Vec<usize>>,
    /// Average pairwise correlation inside each cluster (1 for a single alpha).
    pub mean_correlation: Vec<f64>,
    /// Every index once, correlated alphas adjacent.
    pub order: Vec<usize>,
}

fn rho(m: &[f64], n: usize, i: usize, j: usize) -> f64 {
    let r = m[i * n + j];
    if r.is_finite() { r } else { 0.0 }
}

fn mean_link(m: &[f64], n: usize, a: &[usize], b: &[usize]) -> f64 {
    let mut s = 0.0;
    for &i in a {
        for &j in b {
            s += rho(m, n, i, j);
        }
    }
    s / (a.len() * b.len()) as f64
}

/// Average-linkage clustering: merges the most correlated pair of clusters while their average
/// correlation is at least `threshold`.
pub fn cluster(matrix: &[f64], n: usize, threshold: f64) -> Clustering {
    let mut groups: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    if matrix.len() != n * n {
        return Clustering {
            mean_correlation: vec![1.0; n],
            order: (0..n).collect(),
            clusters: groups,
        };
    }
    loop {
        let mut best: Option<(usize, usize, f64)> = None;
        for a in 0..groups.len() {
            for b in (a + 1)..groups.len() {
                let r = mean_link(matrix, n, &groups[a], &groups[b]);
                if best.is_none_or(|(_, _, x)| r > x) {
                    best = Some((a, b, r));
                }
            }
        }
        match best {
            Some((a, b, r)) if r >= threshold => {
                let moved = groups.remove(b);
                groups[a].extend(moved);
            }
            _ => break,
        }
    }
    groups.sort_by(|x, y| y.len().cmp(&x.len()).then(x[0].cmp(&y[0])));
    let mean_correlation = groups
        .iter()
        .map(|g| {
            if g.len() < 2 {
                return 1.0;
            }
            let mut s = 0.0;
            let mut k = 0;
            for (x, &i) in g.iter().enumerate() {
                for &j in &g[x + 1..] {
                    s += rho(matrix, n, i, j);
                    k += 1;
                }
            }
            s / f64::from(k)
        })
        .collect();
    let order = groups.iter().flatten().copied().collect();
    Clustering {
        clusters: groups,
        mean_correlation,
        order,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComboMethod {
    EqualWeight,
    /// Weights ∝ max(Sharpe, 0): better alphas count more.
    IrWeighted,
    /// Weights ∝ max(Sharpe, 0) / (1 + mean positive correlation with the others): the same, with
    /// duplicates of one idea discounted.
    CorrelationPenalised,
    /// Hierarchical risk parity on a shrunk covariance.
    Hrp,
}

pub const COMBO_METHODS: [ComboMethod; 4] = [
    ComboMethod::EqualWeight,
    ComboMethod::IrWeighted,
    ComboMethod::CorrelationPenalised,
    ComboMethod::Hrp,
];

impl ComboMethod {
    pub fn label(self) -> &'static str {
        match self {
            ComboMethod::EqualWeight => "Equal weight",
            ComboMethod::IrWeighted => "Sharpe-weighted",
            ComboMethod::CorrelationPenalised => "Correlation-penalised",
            ComboMethod::Hrp => "Hierarchical risk parity",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Combo {
    pub method: ComboMethod,
    pub label: &'static str,
    pub weights: Vec<(String, f64)>,
    /// Annualised Sharpe of the combined daily PnL.
    pub sharpe: f64,
    /// Largest fall from a peak of cumulative PnL, as a fraction of the total absolute daily PnL
    /// (scale-free, so combos of different sizes compare).
    pub drawdown: f64,
    pub days: usize,
    /// Sharpe of the best single component, for comparison.
    pub best_single: f64,
}

/// Date-aligned PnL over the last `window` days of the union of dates.
fn aligned(alphas: &[AlphaInput], window: usize, os_only: bool) -> (Vec<i32>, Vec<Vec<f64>>) {
    let mut days: Vec<i32> = alphas.iter().flat_map(|a| a.days.iter().copied()).collect();
    days.sort_unstable();
    days.dedup();
    if days.len() > window {
        days = days.split_off(days.len() - window);
    }
    let cols = alphas
        .iter()
        .map(|a| {
            let mut v = vec![0.0; days.len()];
            for (d, x) in a.days.iter().zip(&a.pnl) {
                if os_only && a.os_start.is_some_and(|s| *d < s) {
                    continue;
                }
                if let Ok(i) = days.binary_search(d)
                    && x.is_finite()
                {
                    v[i] = *x;
                }
            }
            v
        })
        .collect();
    (days, cols)
}

fn annual_sharpe(x: &[f64]) -> f64 {
    Moments::of(x).map_or(0.0, |m| m.annual_sharpe())
}

fn pearson(a: &[f64], b: &[f64]) -> f64 {
    crate::correlation::pearson(a, b).map_or(0.0, |c| c.rho)
}

fn drawdown(pnl: &[f64]) -> f64 {
    let total: f64 = pnl.iter().map(|x| x.abs()).sum();
    if total <= 0.0 {
        return 0.0;
    }
    let (mut c, mut peak, mut worst) = (0.0_f64, 0.0_f64, 0.0_f64);
    for x in pnl {
        c += x;
        peak = peak.max(c);
        worst = worst.max(peak - c);
    }
    worst / total
}

/// Combines alphas by one rule over the last `window` days.
pub fn combine(alphas: &[AlphaInput], method: ComboMethod, window: usize, os_only: bool) -> Option<Combo> {
    if alphas.len() < 2 {
        return None;
    }
    let (days, cols) = aligned(alphas, window, os_only);
    if days.len() < 20 {
        return None;
    }
    let sharpes: Vec<f64> = cols.iter().map(|c| annual_sharpe(c)).collect();
    let n = alphas.len();
    let raw: Vec<f64> = match method {
        ComboMethod::EqualWeight => vec![1.0; n],
        ComboMethod::IrWeighted => sharpes.iter().map(|s| s.max(0.0)).collect(),
        ComboMethod::CorrelationPenalised => (0..n)
            .map(|i| {
                let others: f64 = (0..n)
                    .filter(|j| *j != i)
                    .map(|j| pearson(&cols[i], &cols[j]).max(0.0))
                    .sum::<f64>()
                    / (n - 1) as f64;
                sharpes[i].max(0.0) / (1.0 + others)
            })
            .collect(),
        ComboMethod::Hrp => {
            let inputs: Vec<AlphaInput> = alphas
                .iter()
                .zip(&cols)
                .map(|(a, c)| AlphaInput {
                    id: a.id.clone(),
                    days: days.clone(),
                    pnl: c.clone(),
                    os_start: None,
                    os_sharpe: None,
                    is_sharpe: None,
                    turnover: None,
                    investability_ratio: None,
                })
                .collect();
            let c = Constraints {
                total_points: 100_000,
                min_alphas: 2,
                max_weight: 1.0,
                min_weight: 0.0,
                window,
                min_investability: 0.0,
                unique_below: 0.0,
                prune_drawdown_corr: None,
                max_alphas: None,
                min_points: 1,
            };
            let a = allocate(&inputs, &Method::Hrp, &c).ok()?;
            alphas
                .iter()
                .map(|x| {
                    a.weights
                        .iter()
                        .find(|(id, _)| *id == x.id)
                        .map_or(0.0, |(_, w)| *w)
                })
                .collect()
        }
    };
    let sum: f64 = raw.iter().sum();
    let w: Vec<f64> = if sum > 0.0 {
        raw.iter().map(|x| x / sum).collect()
    } else {
        vec![1.0 / n as f64; n]
    };
    let combined: Vec<f64> = (0..days.len())
        .map(|t| (0..n).map(|i| w[i] * cols[i][t]).sum())
        .collect();
    Some(Combo {
        method,
        label: method.label(),
        weights: alphas.iter().map(|a| a.id.clone()).zip(w).collect(),
        sharpe: annual_sharpe(&combined),
        drawdown: drawdown(&combined),
        days: days.len(),
        best_single: sharpes.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    })
}

/// Every combo method, best Sharpe first.
pub fn compare_combos(alphas: &[AlphaInput], window: usize, os_only: bool) -> Vec<Combo> {
    let mut out: Vec<Combo> = COMBO_METHODS
        .iter()
        .filter_map(|m| combine(alphas, *m, window, os_only))
        .collect();
    out.sort_by(|a, b| b.sharpe.total_cmp(&a.sharpe));
    out
}

/// The anti-overfit re-run of a SuperAlpha (docs/AUTOMATION.md §7): its components combined by
/// equal weight over their whole history, then again with each contributing only from its
/// out-of-sample start (a day counts once at least one component is out of sample on it, its weight
/// shared among those that are). A component chosen for its in-sample record adds nothing it did
/// not earn after submission to the second; when the second keeps little of the first, the gain
/// was the selection fitting history.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsRerun {
    pub components: usize,
    /// Components whose out-of-sample start falls inside their history.
    pub with_os: usize,
    /// Equal-weight Sharpe over every day of the components' history.
    pub full_sharpe: f64,
    pub full_days: usize,
    /// Equal-weight Sharpe of the out-of-sample contributions only.
    pub os_sharpe: f64,
    pub os_days: usize,
    /// The best single component's Sharpe from its out-of-sample start (20 days or more).
    pub best_single_os: Option<f64>,
    /// `os_sharpe / full_sharpe`, 0 when the full Sharpe is not positive.
    pub retention: f64,
}

/// Re-runs an equal-weight combo of `alphas` with each counted only from its OS start (an alpha
/// without one never counts). `None` with fewer than two components or 20 days of history.
pub fn os_rerun(alphas: &[AlphaInput]) -> Option<OsRerun> {
    if alphas.len() < 2 {
        return None;
    }
    let (days, cols) = aligned(alphas, usize::MAX, false);
    if days.len() < 20 {
        return None;
    }
    let n = alphas.len() as f64;
    let full: Vec<f64> = (0..days.len())
        .map(|t| cols.iter().map(|c| c[t]).sum::<f64>() / n)
        .collect();
    let mut os = Vec::new();
    for (t, d) in days.iter().enumerate() {
        let live: Vec<f64> = alphas
            .iter()
            .zip(&cols)
            .filter(|(a, _)| a.os_start.is_some_and(|s| *d >= s))
            .map(|(_, c)| c[t])
            .collect();
        if !live.is_empty() {
            os.push(live.iter().sum::<f64>() / live.len() as f64);
        }
    }
    let with_os = alphas
        .iter()
        .filter(|a| a.os_start.is_some_and(|s| a.days.last().is_some_and(|l| *l >= s)))
        .count();
    let best_single_os = alphas
        .iter()
        .filter_map(|a| {
            let s = a.os_start?;
            let x: Vec<f64> = a
                .days
                .iter()
                .zip(&a.pnl)
                .filter(|(d, v)| **d >= s && v.is_finite())
                .map(|(_, v)| *v)
                .collect();
            (x.len() >= 20).then(|| annual_sharpe(&x))
        })
        .reduce(f64::max);
    let full_sharpe = annual_sharpe(&full);
    let os_sharpe = if os.len() >= 2 { annual_sharpe(&os) } else { 0.0 };
    Some(OsRerun {
        components: alphas.len(),
        with_os,
        full_sharpe,
        full_days: days.len(),
        os_sharpe,
        os_days: os.len(),
        best_single_os,
        retention: if full_sharpe > 0.0 {
            os_sharpe / full_sharpe
        } else {
            0.0
        },
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn noise(seed: u64, n: usize) -> Vec<f64> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((s >> 33) as f64 / (1u64 << 31) as f64) - 0.5
            })
            .collect()
    }

    fn input(id: &str, pnl: Vec<f64>) -> AlphaInput {
        AlphaInput {
            id: id.into(),
            days: (0..pnl.len() as i32).collect(),
            pnl,
            os_start: None,
            os_sharpe: None,
            is_sharpe: None,
            turnover: None,
            investability_ratio: None,
        }
    }

    #[test]
    fn the_out_of_sample_rerun_keeps_a_real_edge_and_drops_a_fitted_one() {
        // Real: the same steady edge before and after each component's OS start.
        let real: Vec<AlphaInput> = (0..4)
            .map(|i| {
                let mut a = input(
                    &format!("r{i}"),
                    noise(10 + i, 800).iter().map(|e| e + 0.08).collect(),
                );
                a.os_start = Some(400 + 50 * i as i32);
                a
            })
            .collect();
        let r = os_rerun(&real).unwrap();
        assert_eq!((r.components, r.with_os), (4, 4));
        assert_eq!(r.os_days, 400, "from the first OS start on");
        assert!(r.retention > 0.7, "{r:?}");
        // Fitted: an edge only before submission, noise after.
        let fitted: Vec<AlphaInput> = (0..4)
            .map(|i| {
                let pnl = noise(20 + i, 800)
                    .iter()
                    .enumerate()
                    .map(|(t, e)| if t < 500 { e + 0.08 } else { *e })
                    .collect();
                let mut a = input(&format!("f{i}"), pnl);
                a.os_start = Some(500);
                a
            })
            .collect();
        let f = os_rerun(&fitted).unwrap();
        assert!(f.full_sharpe > 1.0 && f.retention < 0.5, "{f:?}");
        // No OS start anywhere: nothing out of sample to judge.
        let none = os_rerun(&[input("a", noise(1, 100)), input("b", noise(2, 100))]).unwrap();
        assert_eq!((none.os_days, none.with_os, none.best_single_os), (0, 0, None));
        assert!(os_rerun(&[input("a", noise(1, 100))]).is_none());
    }

    #[test]
    fn correlated_alphas_cluster_together() {
        // 0 and 1 are near copies, 2 and 3 are near copies, the groups are independent.
        let a = noise(1, 500);
        let b = noise(2, 500);
        let series: Vec<Vec<f64>> = vec![
            a.clone(),
            a.iter().zip(noise(3, 500)).map(|(x, e)| x + 0.1 * e).collect(),
            b.clone(),
            b.iter().zip(noise(4, 500)).map(|(x, e)| x + 0.1 * e).collect(),
            noise(5, 500),
        ];
        let refs: Vec<&[f64]> = series.iter().map(Vec::as_slice).collect();
        let m = crate::correlation::correlation_matrix(&refs);
        let c = cluster(&m, 5, 0.5);
        assert_eq!(c.clusters.len(), 3);
        assert!(c.clusters.iter().any(|g| {
            let mut g = g.clone();
            g.sort();
            g == [0, 1]
        }));
        assert!(c.clusters.iter().any(|g| {
            let mut g = g.clone();
            g.sort();
            g == [2, 3]
        }));
        assert!(c.mean_correlation[0] > 0.9);
        let pos = |i: usize| c.order.iter().position(|x| *x == i).unwrap();
        assert_eq!(pos(0).abs_diff(pos(1)), 1, "neighbours in the heatmap order");
    }

    #[test]
    fn combos_diversify_and_penalise_duplicates() {
        let drift = |seed: u64| noise(seed, 600).iter().map(|x| x + 0.05).collect::<Vec<f64>>();
        let a = drift(10);
        let dup: Vec<f64> = a.iter().zip(noise(11, 600)).map(|(x, e)| x + 0.05 * e).collect();
        let alphas = vec![
            input("A", a),
            input("A2", dup),
            input("B", drift(12)),
            input("C", drift(13)),
        ];
        let all = compare_combos(&alphas, 504, false);
        assert_eq!(all.len(), 4);
        let eq = all.iter().find(|c| c.method == ComboMethod::EqualWeight).unwrap();
        assert!(
            eq.sharpe > eq.best_single,
            "independent edges add up: {} vs {}",
            eq.sharpe,
            eq.best_single
        );
        let pen = all
            .iter()
            .find(|c| c.method == ComboMethod::CorrelationPenalised)
            .unwrap();
        let w = |id: &str| pen.weights.iter().find(|(x, _)| x == id).unwrap().1;
        assert!(
            w("A") < w("B") || w("A2") < w("B"),
            "a duplicated idea counts less"
        );
        assert!((pen.weights.iter().map(|(_, x)| x).sum::<f64>() - 1.0).abs() < 1e-9);
        // Out-of-sample only: components before their start contribute nothing.
        let mut late = alphas.clone();
        for a in &mut late {
            a.os_start = Some(550);
        }
        assert_eq!(
            combine(&late, ComboMethod::EqualWeight, 504, true).unwrap().days,
            504
        );
        assert!(combine(&alphas[..1], ComboMethod::EqualWeight, 504, false).is_none());
    }
}
