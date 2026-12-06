//! Inference on Sharpe ratios under selection: how much of a result survives the search behind it.
//!
//! **Units.** Every Sharpe ratio here is a *per-observation* (daily) ratio, mean / std of daily PnL.
//! BRAIN reports annualised Sharpe (√252 × daily); convert with [`crate::stats::daily_from_annual`]
//! before calling these functions. Mixing the two is the classic mistake that makes PSR ≈ 1 for every
//! strategy.
//!
//! References: Lo (2002) and Mertens (2002) for the standard error; Bailey & López de Prado (2012) for
//! PSR and minimum track record length; Bailey & López de Prado (2014) for the deflated Sharpe ratio;
//! Jobson & Korkie (1981) with Memmel's (2003) correction for comparing two Sharpe ratios.

use serde::Serialize;

use crate::normal;
use crate::stats::{Moments, daily_from_annual};

/// Euler–Mascheroni constant.
const EULER_GAMMA: f64 = 0.577_215_664_901_532_9;

/// Variance factor of the Sharpe estimator under non-normal returns: 1 − γ₃·SR + (γ₄ − 1)/4 · SR².
fn variance_factor(sr: f64, skew: f64, kurtosis: f64) -> f64 {
    (1.0 - skew * sr + (kurtosis - 1.0) / 4.0 * sr * sr).max(f64::MIN_POSITIVE)
}

/// Standard error of a daily Sharpe estimate from `n` observations (non-normality adjusted).
pub fn sharpe_standard_error(sr: f64, n: usize, skew: f64, kurtosis: f64) -> f64 {
    if n < 2 {
        return f64::INFINITY;
    }
    (variance_factor(sr, skew, kurtosis) / (n as f64 - 1.0)).sqrt()
}

/// Probabilistic Sharpe ratio: probability that the true Sharpe exceeds `benchmark`.
pub fn probabilistic_sharpe(sr: f64, benchmark: f64, n: usize, skew: f64, kurtosis: f64) -> f64 {
    if n < 2 {
        return f64::NAN;
    }
    let z = (sr - benchmark) * (n as f64 - 1.0).sqrt() / variance_factor(sr, skew, kurtosis).sqrt();
    normal::cdf(z)
}

/// Expected maximum Sharpe among `effective_trials` independent unskilled trials whose Sharpe estimates
/// have variance `trial_variance` (the "false strategy" benchmark of the deflated Sharpe ratio).
pub fn expected_max_sharpe(effective_trials: f64, trial_variance: f64) -> f64 {
    if effective_trials <= 1.0 || trial_variance.is_nan() || trial_variance <= 0.0 {
        return 0.0;
    }
    let n = effective_trials;
    trial_variance.sqrt()
        * ((1.0 - EULER_GAMMA) * normal::quantile(1.0 - 1.0 / n)
            + EULER_GAMMA * normal::quantile(1.0 - 1.0 / (n * std::f64::consts::E)))
}

/// Result of a deflated-Sharpe evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Deflated {
    /// Observed daily Sharpe of the selected trial.
    pub sharpe: f64,
    /// Benchmark: expected maximum daily Sharpe of the family under the null.
    pub benchmark: f64,
    /// Deflated Sharpe ratio: PSR evaluated at the benchmark, in [0, 1].
    pub dsr: f64,
    /// PSR against zero, for comparison.
    pub psr_zero: f64,
    pub effective_trials: f64,
    pub observations: usize,
}

/// Deflated Sharpe ratio of the selected trial `selected` given the daily Sharpe ratios of every
/// selection trial in its family and the number of *effective* (independent) trials.
///
/// `selected` must contain the selected trial's daily PnL; its moments supply SR, skewness and kurtosis.
pub fn deflated_sharpe(selected: &Moments, family_sharpes: &[f64], effective_trials: f64) -> Deflated {
    let sr = selected.sharpe();
    let finite: Vec<f64> = family_sharpes.iter().copied().filter(|x| x.is_finite()).collect();
    let variance = if finite.len() >= 2 {
        let mean = finite.iter().sum::<f64>() / finite.len() as f64;
        finite.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (finite.len() as f64 - 1.0)
    } else {
        0.0
    };
    let benchmark = expected_max_sharpe(effective_trials, variance);
    Deflated {
        sharpe: sr,
        benchmark,
        dsr: probabilistic_sharpe(sr, benchmark, selected.n, selected.skew, selected.kurtosis),
        psr_zero: probabilistic_sharpe(sr, 0.0, selected.n, selected.skew, selected.kurtosis),
        effective_trials,
        observations: selected.n,
    }
}

/// Minimum number of observations needed for PSR(`benchmark`) ≥ `confidence`. Infinite when the
/// observed Sharpe does not exceed the benchmark.
pub fn min_track_record_length(sr: f64, benchmark: f64, skew: f64, kurtosis: f64, confidence: f64) -> f64 {
    if sr <= benchmark {
        return f64::INFINITY;
    }
    let z = normal::quantile(confidence);
    1.0 + variance_factor(sr, skew, kurtosis) * (z / (sr - benchmark)).powi(2)
}

/// Deflated Sharpe ratio from annualised summary statistics, for when the daily PnL is not available
/// yet. Assumes normally distributed daily returns (skewness 0, kurtosis 3) over `observations`
/// trading days. Fat tails and negative skew make the true figure lower, so treat the result as an
/// upper bound until the PnL record set is synced.
pub fn deflated_from_annual(
    selected_annual: f64,
    observations: usize,
    family_annual: &[f64],
    effective_trials: f64,
) -> Deflated {
    let moments = Moments {
        n: observations,
        mean: daily_from_annual(selected_annual),
        std: 1.0,
        skew: 0.0,
        kurtosis: 3.0,
    };
    let family: Vec<f64> = family_annual.iter().map(|s| daily_from_annual(*s)).collect();
    deflated_sharpe(&moments, &family, effective_trials)
}

/// Comparison of two Sharpe ratios measured on the same days.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SharpeDifference {
    /// Daily Sharpe of A minus daily Sharpe of B.
    pub difference: f64,
    /// Standard error of the difference.
    pub standard_error: f64,
    pub z: f64,
    /// Two-sided p-value for "no difference".
    pub p_value: f64,
    pub correlation: f64,
    pub observations: usize,
}

/// Jobson–Korkie test with Memmel's correction, on the days where both series are finite.
/// Returns `None` with fewer than 3 common observations or a constant series.
pub fn compare_sharpes(a: &[f64], b: &[f64]) -> Option<SharpeDifference> {
    let (xa, xb): (Vec<f64>, Vec<f64>) = a
        .iter()
        .zip(b)
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .map(|(x, y)| (*x, *y))
        .unzip();
    let n = xa.len();
    if n < 3 {
        return None;
    }
    let ma = Moments::of(&xa)?;
    let mb = Moments::of(&xb)?;
    if ma.std == 0.0 || mb.std == 0.0 {
        return None;
    }
    let rho = crate::correlation::pearson(&xa, &xb)?.rho;
    let (s1, s2) = (ma.sharpe(), mb.sharpe());
    let theta = (2.0 * (1.0 - rho) + 0.5 * (s1 * s1 + s2 * s2 - 2.0 * s1 * s2 * rho * rho)) / n as f64;
    let se = theta.max(0.0).sqrt();
    let difference = s1 - s2;
    let z = if se > 0.0 { difference / se } else { 0.0 };
    Some(SharpeDifference {
        difference,
        standard_error: se,
        z,
        p_value: 2.0 * (1.0 - normal::cdf(z.abs())),
        correlation: rho,
        observations: n,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn psr_reference_value() {
        // PSR(SR*=0) for SR=0.1 daily, n=1000, skew=-0.5, kurtosis=6; computed independently with scipy.
        let p = probabilistic_sharpe(0.1, 0.0, 1000, -0.5, 6.0);
        assert!((p - 0.998_916_464_213_788).abs() < 1e-12, "{p}");
    }

    #[test]
    fn deflated_from_annual_matches_an_independent_computation() {
        // Family Sharpes 0.5, 0.6, …, 2.1 (annual); the best one selected; 1,260 days; computed with scipy.
        let family: Vec<f64> = (0..17).map(|i| 0.5 + f64::from(i) / 10.0).collect();
        let d = deflated_from_annual(2.1, 1260, &family, 17.0);
        assert!(
            (d.benchmark - 0.058_152_485_970_501_02).abs() < 1e-12,
            "{}",
            d.benchmark
        );
        assert!((d.dsr - 0.995_591_331_473_959_2).abs() < 1e-9, "{}", d.dsr);
        assert!(
            (d.psr_zero - 0.999_998_519_286_035).abs() < 1e-9,
            "{}",
            d.psr_zero
        );
        // The luck benchmark here is ≈ 0.92 annualised: a member below it is more likely luck than skill.
        assert!((d.benchmark * 252f64.sqrt() - 0.923_142_095_988_709_7).abs() < 1e-9);
        assert!(deflated_from_annual(0.8, 1260, &family, 17.0).dsr < 0.5);
        assert!(deflated_from_annual(1.0, 1260, &family, 17.0).dsr > 0.5);
    }

    #[test]
    fn expected_max_grows_with_trials() {
        let one = expected_max_sharpe(1.0, 0.01);
        let ten = expected_max_sharpe(10.0, 0.01);
        let hundred = expected_max_sharpe(100.0, 0.01);
        assert_eq!(one, 0.0);
        assert!(ten > 0.0 && hundred > ten);
        // Reference: sqrt(0.01) * ((1-γ)Φ⁻¹(0.99) + γΦ⁻¹(1 - 1/(100e))) via scipy.
        assert!((hundred - 0.253_060_289_320_168_5).abs() < 1e-12, "{hundred}");
    }

    #[test]
    fn min_track_record_reference_value() {
        let t = min_track_record_length(0.1, 0.0, 0.0, 3.0, 0.95);
        // 1 + (1 + 0.5*0.01) * (1.6448536269514722 / 0.1)^2
        assert!((t - 272.907_117_136_589).abs() < 1e-9, "{t}");
        assert!(min_track_record_length(0.05, 0.1, 0.0, 3.0, 0.95).is_infinite());
    }

    #[test]
    fn identical_series_have_no_difference() {
        let a: Vec<f64> = (0..300).map(|i| ((i * 7919) % 101) as f64 - 48.0).collect();
        let d = compare_sharpes(&a, &a).unwrap();
        assert_eq!(d.difference, 0.0);
        assert!((d.p_value - 1.0).abs() < 1e-12);
    }
}
