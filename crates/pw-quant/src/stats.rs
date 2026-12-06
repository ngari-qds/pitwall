//! Descriptive statistics of a return or PnL series.

use serde::Serialize;

/// Trading days per year used to annualise daily statistics (BRAIN uses 252).
pub const TRADING_DAYS: f64 = 252.0;

/// Moments of a series, ignoring non-finite values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Moments {
    pub n: usize,
    pub mean: f64,
    /// Sample standard deviation (n − 1 denominator).
    pub std: f64,
    /// Skewness γ₃ = m₃ / m₂^{3/2} (population moments).
    pub skew: f64,
    /// Kurtosis γ₄ = m₄ / m₂² (not excess: 3 for a normal distribution).
    pub kurtosis: f64,
}

impl Moments {
    /// Computes moments of the finite values in `xs`. Returns `None` with fewer than 2 values.
    pub fn of(xs: &[f64]) -> Option<Self> {
        let mut n = 0usize;
        let mut sum = 0.0;
        for &x in xs.iter().filter(|x| x.is_finite()) {
            n += 1;
            sum += x;
        }
        if n < 2 {
            return None;
        }
        let nf = n as f64;
        let mean = sum / nf;
        let (mut m2, mut m3, mut m4) = (0.0, 0.0, 0.0);
        for &x in xs.iter().filter(|x| x.is_finite()) {
            let d = x - mean;
            let d2 = d * d;
            m2 += d2;
            m3 += d2 * d;
            m4 += d2 * d2;
        }
        let std = (m2 / (nf - 1.0)).sqrt();
        let (pm2, pm3, pm4) = (m2 / nf, m3 / nf, m4 / nf);
        let (skew, kurtosis) = if pm2 > 0.0 {
            (pm3 / pm2.powf(1.5), pm4 / (pm2 * pm2))
        } else {
            (0.0, 3.0)
        };
        Some(Self {
            n,
            mean,
            std,
            skew,
            kurtosis,
        })
    }

    /// Per-period (daily) Sharpe ratio, mean / std. Zero when the series is constant.
    pub fn sharpe(&self) -> f64 {
        if self.std > 0.0 { self.mean / self.std } else { 0.0 }
    }

    /// Annualised Sharpe ratio, √252 × daily Sharpe (BRAIN's definition).
    pub fn annual_sharpe(&self) -> f64 {
        self.sharpe() * TRADING_DAYS.sqrt()
    }
}

/// Converts BRAIN's annualised Sharpe into a daily (per-observation) Sharpe.
pub fn daily_from_annual(sharpe: f64) -> f64 {
    sharpe / TRADING_DAYS.sqrt()
}

/// Converts a daily Sharpe into BRAIN's annualised Sharpe.
pub fn annual_from_daily(sharpe: f64) -> f64 {
    sharpe * TRADING_DAYS.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_of_a_known_series() {
        let m = Moments::of(&[1.0, 2.0, 3.0, 4.0, 10.0]).unwrap();
        assert_eq!(m.n, 5);
        assert!((m.mean - 4.0).abs() < 1e-12);
        assert!((m.std - 3.535_533_905_932_737_6).abs() < 1e-12);
        // scipy.stats.skew / kurtosis(fisher=False), biased.
        assert!((m.skew - 1.138_419_957_660_616_7).abs() < 1e-12);
        assert!((m.kurtosis - 2.788).abs() < 1e-12);
    }

    #[test]
    fn ignores_missing_values_and_handles_degenerate_series() {
        let m = Moments::of(&[1.0, f64::NAN, 3.0]).unwrap();
        assert_eq!(m.n, 2);
        assert!(Moments::of(&[1.0]).is_none());
        let flat = Moments::of(&[2.0, 2.0, 2.0]).unwrap();
        assert_eq!(flat.sharpe(), 0.0);
    }

    #[test]
    fn annualisation_round_trips() {
        assert!((annual_from_daily(daily_from_annual(1.58)) - 1.58).abs() < 1e-12);
    }
}
