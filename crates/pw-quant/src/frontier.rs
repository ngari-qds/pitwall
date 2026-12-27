//! Mean–variance analysis of a set of alphas from their daily PnL: the long-only efficient
//! frontier (weights never below zero, summing to one, as Osmosis points cannot be negative), the
//! tangency (maximum-Sharpe) portfolio on it, and a greedy "best n": the alphas that, added one at a
//! time, most raise an equal-weight book's Sharpe.
//!
//! Daily PnL is used as it is (dollars): Sharpe does not depend on the scale, and the frontier's
//! axes are annualised PnL and its volatility. Days are those every alpha covers; a day one alpha
//! has no record for counts as zero.

// Matrix arithmetic reads clearest with indices.
#![allow(clippy::needless_range_loop)]

use std::collections::BTreeSet;

use serde::Serialize;

use crate::osmosis::AlphaInput;

pub const TRADING_DAYS: f64 = 252.0;

/// Daily PnL of every alpha over the days all of them cover: `rows[t][i]`.
pub fn align(alphas: &[AlphaInput]) -> (Vec<String>, Vec<Vec<f64>>) {
    let usable: Vec<&AlphaInput> = alphas.iter().filter(|a| !a.days.is_empty()).collect();
    if usable.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let start = usable.iter().map(|a| a.days[0]).max().unwrap_or(0);
    let end = usable
        .iter()
        .map(|a| *a.days.last().unwrap_or(&0))
        .min()
        .unwrap_or(0);
    let days: Vec<i32> = usable
        .iter()
        .flat_map(|a| a.days.iter().copied().filter(|d| *d >= start && *d <= end))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut rows = vec![vec![0.0; usable.len()]; days.len()];
    for (i, a) in usable.iter().enumerate() {
        for (d, v) in a.days.iter().zip(&a.pnl) {
            if let Ok(t) = days.binary_search(d) {
                rows[t][i] = if v.is_finite() { *v } else { 0.0 };
            }
        }
    }
    (usable.iter().map(|a| a.id.clone()).collect(), rows)
}

/// Annualised means and covariance.
pub fn mean_cov(rows: &[Vec<f64>]) -> (Vec<f64>, Vec<Vec<f64>>) {
    let t = rows.len();
    let n = rows.first().map_or(0, Vec::len);
    let mut mean = vec![0.0; n];
    for r in rows {
        for i in 0..n {
            mean[i] += r[i] / t.max(1) as f64;
        }
    }
    let mut cov = vec![vec![0.0; n]; n];
    for r in rows {
        for i in 0..n {
            let di = r[i] - mean[i];
            for j in i..n {
                cov[i][j] += di * (r[j] - mean[j]) / (t.max(2) - 1) as f64;
            }
        }
    }
    for i in 0..n {
        for j in 0..i {
            cov[i][j] = cov[j][i];
        }
    }
    (
        mean.iter().map(|m| m * TRADING_DAYS).collect(),
        cov.iter()
            .map(|r| r.iter().map(|v| v * TRADING_DAYS).collect())
            .collect(),
    )
}

/// A portfolio on (or near) the frontier.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Portfolio {
    pub weights: Vec<f64>,
    /// Annualised PnL.
    pub ret: f64,
    /// Its annualised volatility.
    pub vol: f64,
    pub sharpe: f64,
}

fn portfolio(w: Vec<f64>, mu: &[f64], cov: &[Vec<f64>]) -> Portfolio {
    let ret: f64 = w.iter().zip(mu).map(|(a, b)| a * b).sum();
    let mut v = 0.0;
    for i in 0..w.len() {
        for j in 0..w.len() {
            v += w[i] * w[j] * cov[i][j];
        }
    }
    let vol = v.max(0.0).sqrt();
    Portfolio {
        sharpe: if vol > 0.0 { ret / vol } else { 0.0 },
        weights: w,
        ret,
        vol,
    }
}

/// Euclidean projection onto `{w ≥ 0, Σw = 1}`.
pub fn project_simplex(v: &[f64]) -> Vec<f64> {
    let mut u = v.to_vec();
    u.sort_by(|a, b| b.total_cmp(a));
    let (mut css, mut theta) = (0.0, 0.0);
    for (k, x) in u.iter().enumerate() {
        css += x;
        let t = (css - 1.0) / (k + 1) as f64;
        if x - t > 0.0 {
            theta = t;
        }
    }
    v.iter().map(|x| (x - theta).max(0.0)).collect()
}

fn max_eigen(m: &[Vec<f64>]) -> f64 {
    let mut x = vec![1.0; m.len()];
    let mut lambda = 0.0;
    for _ in 0..60 {
        let y: Vec<f64> = m
            .iter()
            .map(|r| r.iter().zip(&x).map(|(a, b)| a * b).sum())
            .collect();
        let norm = y.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
        let xn = x.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
        lambda = norm / xn;
        x = y.iter().map(|v| v / norm).collect();
    }
    lambda
}

/// Long-only weights maximising `μ'w − (γ/2)·w'Σw` (projected gradient ascent on the simplex).
fn optimise(mu: &[f64], cov: &[Vec<f64>], gamma: f64, l: f64, start: &[f64]) -> Vec<f64> {
    let mut w = start.to_vec();
    let step = 1.0 / (gamma * l + 1e-12);
    for _ in 0..400 {
        let grad: Vec<f64> = (0..mu.len())
            .map(|i| mu[i] - gamma * cov[i].iter().zip(&w).map(|(c, x)| c * x).sum::<f64>())
            .collect();
        let next = project_simplex(&w.iter().zip(&grad).map(|(x, g)| x + step * g).collect::<Vec<_>>());
        let moved: f64 = next.iter().zip(&w).map(|(a, b)| (a - b).abs()).sum();
        w = next;
        if moved < 1e-10 {
            break;
        }
    }
    w
}

/// One step of the greedy best-n.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BestN {
    pub n: usize,
    pub added: String,
    /// The equal-weight book's annualised Sharpe with the first `n` alphas.
    pub sharpe: f64,
}

/// The frontier and what sits on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frontier {
    pub ids: Vec<String>,
    pub days: usize,
    /// From minimum variance to maximum PnL.
    pub frontier: Vec<Portfolio>,
    pub tangency: Option<Portfolio>,
    pub equal_weight: Option<Portfolio>,
    /// Each alpha alone.
    pub singles: Vec<Portfolio>,
    pub best_n: Vec<BestN>,
}

fn equal_sharpe(rows: &[Vec<f64>], picked: &[usize]) -> f64 {
    let book: Vec<f64> = rows
        .iter()
        .map(|r| picked.iter().map(|i| r[*i]).sum::<f64>())
        .collect();
    crate::stats::Moments::of(&book).map_or(0.0, |m| m.annual_sharpe())
}

/// The frontier of `alphas` (at least two with shared days; at least 60 shared days).
pub fn frontier(alphas: &[AlphaInput], points: usize) -> Option<Frontier> {
    let (ids, rows) = align(alphas);
    if ids.len() < 2 || rows.len() < 60 {
        return None;
    }
    let n = ids.len();
    let (mu, cov) = mean_cov(&rows);
    let l = max_eigen(&cov).max(1e-12);
    // γ from very risk-averse (minimum variance) to almost indifferent (maximum PnL), on a log scale.
    let scale = mu.iter().map(|m| m.abs()).fold(0.0, f64::max).max(1e-12) / l;
    let points = points.clamp(5, 60);
    let mut start = vec![1.0 / n as f64; n];
    let mut frontier = Vec::new();
    for k in 0..points {
        let x = k as f64 / (points - 1) as f64;
        let gamma = (1e4f64.ln() * (1.0 - x) + 1e-3f64.ln() * x).exp() * (1.0 / scale.max(1e-300)).min(1e300);
        let w = optimise(&mu, &cov, gamma, l, &start);
        start.clone_from(&w);
        let p = portfolio(w, &mu, &cov);
        if frontier
            .last()
            .is_none_or(|q: &Portfolio| (q.vol - p.vol).abs() > 1e-9 || (q.ret - p.ret).abs() > 1e-9)
        {
            frontier.push(p);
        }
    }
    // The efficient part only: returns rising with risk.
    frontier.sort_by(|a, b| a.vol.total_cmp(&b.vol));
    let mut efficient: Vec<Portfolio> = Vec::new();
    for p in frontier {
        if efficient.last().is_none_or(|q| p.ret >= q.ret) {
            efficient.push(p);
        }
    }
    let tangency = efficient
        .iter()
        .max_by(|a, b| a.sharpe.total_cmp(&b.sharpe))
        .cloned();
    let equal_weight = Some(portfolio(vec![1.0 / n as f64; n], &mu, &cov));
    let singles = (0..n)
        .map(|i| {
            let mut w = vec![0.0; n];
            w[i] = 1.0;
            portfolio(w, &mu, &cov)
        })
        .collect();
    // Greedy best-n: start from the best alone, add whichever raises the book's Sharpe most.
    let mut picked: Vec<usize> = Vec::new();
    let mut best_n = Vec::new();
    let mut left: Vec<usize> = (0..n).collect();
    while !left.is_empty() && picked.len() < 25 {
        let (k, s) = left
            .iter()
            .map(|i| {
                let mut with = picked.clone();
                with.push(*i);
                (*i, equal_sharpe(&rows, &with))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        picked.push(k);
        left.retain(|x| *x != k);
        best_n.push(BestN {
            n: picked.len(),
            added: ids[k].clone(),
            sharpe: s,
        });
    }
    Some(Frontier {
        ids,
        days: rows.len(),
        frontier: efficient,
        tangency,
        equal_weight,
        singles,
        best_n,
    })
}

/// Pairwise correlations of daily PnL over the shared days, `corr[i][j]`.
pub fn correlations(rows: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let (_, cov) = mean_cov(rows);
    let n = cov.len();
    let mut out = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            let d = (cov[i][i] * cov[j][j]).sqrt();
            out[i][j] = if d > 0.0 { cov[i][j] / d } else { 0.0 };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(id: &str, f: impl Fn(usize) -> f64) -> AlphaInput {
        AlphaInput {
            id: id.into(),
            days: (0..300).collect(),
            pnl: (0..300).map(f).collect(),
            os_start: None,
            os_sharpe: None,
            is_sharpe: None,
            turnover: None,
            investability_ratio: None,
        }
    }

    fn noise(seed: u64) -> impl Fn(usize) -> f64 {
        move |t| {
            let mut x = (t as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ seed;
            x ^= x >> 31;
            x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            ((x >> 11) as f64 / (1u64 << 53) as f64) - 0.5
        }
    }

    #[test]
    fn the_frontier_rises_and_its_tangency_beats_every_single_alpha() {
        let a = input("a", |t| 0.05 + noise(1)(t));
        let b = input("b", |t| 0.04 + noise(2)(t));
        let c = input("c", |t| 0.02 + 2.0 * noise(3)(t));
        let f = frontier(&[a, b, c], 20).unwrap();
        assert_eq!(f.ids.len(), 3);
        assert!(
            f.frontier
                .windows(2)
                .all(|w| w[1].vol >= w[0].vol && w[1].ret >= w[0].ret)
        );
        let t = f.tangency.as_ref().unwrap();
        assert!((t.weights.iter().sum::<f64>() - 1.0).abs() < 1e-6);
        assert!(t.weights.iter().all(|w| *w >= 0.0));
        assert!(
            f.singles.iter().all(|s| t.sharpe >= s.sharpe - 1e-6),
            "{t:?} {:?}",
            f.singles
        );
        // Best n starts with the best single alpha, and the noisy one is never first.
        let best = f
            .singles
            .iter()
            .zip(&f.ids)
            .max_by(|x, y| x.0.sharpe.total_cmp(&y.0.sharpe))
            .unwrap()
            .1;
        assert_eq!(&f.best_n[0].added, best);
        assert_ne!(f.best_n[0].added, "c");
        assert!(f.best_n.len() == 3);
        assert!(
            project_simplex(&[0.5, 0.5, 0.5])
                .iter()
                .all(|w| (w - 1.0 / 3.0).abs() < 1e-9)
        );
    }
}
