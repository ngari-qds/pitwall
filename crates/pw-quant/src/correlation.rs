//! PnL correlations: pairwise, pool-wide, and the effective number of independent trials.

use serde::Serialize;

/// Pearson correlation computed on the days where both series are finite.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Correlation {
    pub rho: f64,
    pub observations: usize,
}

/// Pearson correlation over common finite observations. `None` with fewer than 3 or a constant series.
pub fn pearson(a: &[f64], b: &[f64]) -> Option<Correlation> {
    let mut n = 0usize;
    let (mut sa, mut sb) = (0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        if x.is_finite() && y.is_finite() {
            n += 1;
            sa += x;
            sb += y;
        }
    }
    if n < 3 {
        return None;
    }
    let (ma, mb) = (sa / n as f64, sb / n as f64);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        if x.is_finite() && y.is_finite() {
            let (dx, dy) = (x - ma, y - mb);
            sab += dx * dy;
            saa += dx * dx;
            sbb += dy * dy;
        }
    }
    if saa == 0.0 || sbb == 0.0 {
        return None;
    }
    Some(Correlation {
        rho: (sab / (saa * sbb).sqrt()).clamp(-1.0, 1.0),
        observations: n,
    })
}

/// Correlation of the last `window` observations of two aligned series (BRAIN's self-correlation looks
/// at roughly the last four years: `window = 4 * 252`).
pub fn trailing_pearson(a: &[f64], b: &[f64], window: usize) -> Option<Correlation> {
    let n = a.len().min(b.len());
    let start = n.saturating_sub(window);
    pearson(&a[a.len() - (n - start)..], &b[b.len() - (n - start)..])
}

/// Pearson correlation of two dated daily series on the days they share (a merge join), using at most
/// the last `window` shared days. Day numbers must be strictly increasing in each series.
pub fn dated_pearson(
    a_days: &[i32],
    a: &[f64],
    b_days: &[i32],
    b: &[f64],
    window: Option<usize>,
) -> Option<Correlation> {
    let (xa, xb) = aligned_pnl(a_days, a, b_days, b);
    let start = window.map_or(0, |w| xa.len().saturating_sub(w));
    pearson(&xa[start..], &xb[start..])
}

fn aligned_pnl(a_days: &[i32], a: &[f64], b_days: &[i32], b: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let (mut i, mut j) = (0, 0);
    let (mut xa, mut xb) = (Vec::new(), Vec::new());
    while i < a_days.len().min(a.len()) && j < b_days.len().min(b.len()) {
        match a_days[i].cmp(&b_days[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                xa.push(a[i]);
                xb.push(b[j]);
                i += 1;
                j += 1;
            }
        }
    }
    (xa, xb)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PnlDependence {
    pub observations: usize,
    pub spearman: Option<f64>,
    pub recent_pearson: Option<f64>,
    pub joint_loss_rate: f64,
    pub expected_joint_loss_rate: f64,
}

fn midranks(values: &[f64]) -> Vec<f64> {
    let mut indices: Vec<_> = (0..values.len()).collect();
    indices.sort_unstable_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut ranks = vec![0.0; indices.len()];
    let mut start = 0;
    while start < indices.len() {
        let mut end = start + 1;
        while end < indices.len() && values[indices[start]] == values[indices[end]] {
            end += 1;
        }
        let rank = (start + end - 1) as f64 / 2.0;
        for &i in &indices[start..end] { ranks[i] = rank; }
        start = end;
    }
    ranks
}

/// Rank dependence, trailing Pearson and joint negative PnL frequency on shared finite dates.
pub fn dated_dependence(a_days: &[i32], a: &[f64], b_days: &[i32], b: &[f64]) -> Option<PnlDependence> {
    let (a, b) = aligned_pnl(a_days, a, b_days, b);
    let (a, b): (Vec<_>, Vec<_>) = a.into_iter().zip(b)
        .filter(|(x, y)| x.is_finite() && y.is_finite()).unzip();
    let start = a.len().saturating_sub(1_000);
    let (a, b) = (&a[start..], &b[start..]);
    let observations = a.len();
    if observations < 20 { return None; }
    let joint = a.iter().zip(b).filter(|(x, y)| **x < 0.0 && **y < 0.0).count();
    Some(PnlDependence {
        observations,
        spearman: pearson(&midranks(a), &midranks(b)).map(|c| c.rho),
        recent_pearson: trailing_pearson(a, b, 63).map(|c| c.rho),
        joint_loss_rate: joint as f64 / observations as f64,
        expected_joint_loss_rate: (a.iter().filter(|x| **x < 0.0).count() as f64 / observations as f64)
            * (b.iter().filter(|x| **x < 0.0).count() as f64 / observations as f64),
    })
}

/// Symmetric matrix (row-major) of [`dated_pearson`] over every pair of dated series. Pairs that share
/// too few days get NaN, which [`effective_trials`] treats as uncorrelated.
pub fn dated_correlation_matrix(series: &[(&[i32], &[f64])], window: Option<usize>) -> Vec<f64> {
    let k = series.len();
    let mut m = vec![f64::NAN; k * k];
    for i in 0..k {
        m[i * k + i] = 1.0;
        for j in (i + 1)..k {
            let r = dated_pearson(series[i].0, series[i].1, series[j].0, series[j].1, window)
                .map_or(f64::NAN, |c| c.rho);
            m[i * k + j] = r;
            m[j * k + i] = r;
        }
    }
    m
}

/// Symmetric correlation matrix (row-major, `series.len()²`) of aligned series. Pairs without enough
/// common data get NaN off the diagonal.
pub fn correlation_matrix(series: &[&[f64]]) -> Vec<f64> {
    let k = series.len();
    let mut m = vec![f64::NAN; k * k];
    for i in 0..k {
        m[i * k + i] = 1.0;
        for j in (i + 1)..k {
            let r = pearson(series[i], series[j]).map_or(f64::NAN, |c| c.rho);
            m[i * k + j] = r;
            m[j * k + i] = r;
        }
    }
    m
}

/// Effective number of independent trials from a correlation matrix, by the participation ratio of its
/// eigenvalues: (Σλ)² / Σλ² = k² / ‖C‖²_F. Equals k for uncorrelated trials and 1 for identical ones.
/// NaN entries (pairs without overlap) are treated as uncorrelated.
pub fn effective_trials(matrix: &[f64], k: usize) -> f64 {
    if k == 0 {
        return 0.0;
    }
    let frob2: f64 = matrix
        .iter()
        .take(k * k)
        .map(|r| if r.is_finite() { r * r } else { 0.0 })
        .sum();
    if frob2 <= 0.0 {
        k as f64
    } else {
        (k * k) as f64 / frob2
    }
}

/// BRAIN's self-correlation rule: an alpha passes if no correlation reaches `cutoff`, or if its Sharpe is
/// at least `1 + margin` times the Sharpe of every alpha it is correlated with at or above the cutoff.
/// `others` are `(correlation, sharpe)` pairs.
pub fn passes_correlation_rule(sharpe: f64, others: &[(f64, f64)], cutoff: f64, margin: f64) -> bool {
    others
        .iter()
        .filter(|(rho, _)| *rho >= cutoff)
        .all(|(_, other)| sharpe >= other * (1.0 + margin))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfect_and_anti_correlation() {
        let a: Vec<f64> = (0..50).map(f64::from).collect();
        let b: Vec<f64> = a.iter().map(|x| 2.0 * x + 1.0).collect();
        let c: Vec<f64> = a.iter().map(|x| -x).collect();
        assert!((pearson(&a, &b).unwrap().rho - 1.0).abs() < 1e-12);
        assert!((pearson(&a, &c).unwrap().rho + 1.0).abs() < 1e-12);
    }

    #[test]
    fn skips_missing_days() {
        let a = [1.0, 2.0, f64::NAN, 4.0, 5.0];
        let b = [2.0, 4.0, 100.0, 8.0, f64::NAN];
        let c = pearson(&a, &b).unwrap();
        assert_eq!(c.observations, 3);
        assert!((c.rho - 1.0).abs() < 1e-12);
    }

    #[test]
    fn effective_trials_bounds() {
        let ident = [1.0, 0.0, 0.0, 1.0];
        assert!((effective_trials(&ident, 2) - 2.0).abs() < 1e-12);
        let same = [1.0, 1.0, 1.0, 1.0];
        assert!((effective_trials(&same, 2) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn correlation_rule_matches_brain_example() {
        // BRAIN's example: an earlier alpha with Sharpe 3.18; a correlated one needs at least 3.5.
        assert!(!passes_correlation_rule(3.4, &[(0.8, 3.18)], 0.7, 0.10));
        assert!(passes_correlation_rule(3.5, &[(0.8, 3.18)], 0.7, 0.10));
        assert!(passes_correlation_rule(1.0, &[(0.69, 3.18)], 0.7, 0.10));
    }

    #[test]
    fn dated_pearson_aligns_on_shared_days() {
        // b starts two days later and skips day 5; on shared days it is exactly 2a + 1.
        let a_days = [1, 2, 3, 4, 5, 6, 7, 8];
        let a = [0.5, -1.0, 2.0, 0.3, 9.0, -0.7, 1.1, 0.2];
        let b_days = [3, 4, 6, 7, 8, 9];
        let b = [5.0, 1.6, -0.4, 3.2, 1.4, 100.0];
        let r = dated_pearson(&a_days, &a, &b_days, &b, None).unwrap();
        assert_eq!(r.observations, 5);
        assert!((r.rho - 1.0).abs() < 1e-12);
        // The window keeps only the last shared days.
        assert_eq!(
            dated_pearson(&a_days, &a, &b_days, &b, Some(3))
                .unwrap()
                .observations,
            3
        );
        // Disjoint series have no correlation.
        assert!(dated_pearson(&[1, 2, 3], &[1.0, 2.0, 3.0], &[4, 5, 6], &[1.0, 2.0, 3.0], None).is_none());
    }

    #[test]
    fn dated_matrix_feeds_effective_trials() {
        let d: Vec<i32> = (0..100).collect();
        let x: Vec<f64> = (0..100).map(|i| ((i * 37) % 17) as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| v * 3.0).collect();
        let z: Vec<f64> = (0..100).map(|i| ((i * 11) % 13) as f64).collect();
        let m = dated_correlation_matrix(&[(&d, &x), (&d, &y), (&d, &z)], None);
        assert!((m[1] - 1.0).abs() < 1e-12);
        let n = effective_trials(&m, 3);
        assert!(n > 1.0 && n < 3.0, "two identical trials and one other: {n}");
    }
}
