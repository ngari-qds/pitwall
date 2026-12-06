//! Probability of backtest overfitting by combinatorially symmetric cross-validation (CSCV).
//!
//! Bailey, Borwein, López de Prado & Zhu (2017). The daily PnL of N selection trials is split into S
//! contiguous blocks. For **every** way of choosing S/2 blocks as "in-sample" (C(S, S/2) splits; 12,870
//! for S = 16) the best in-sample trial is found and its rank out-of-sample is recorded. PBO is the share
//! of splits in which the in-sample winner lands at or below the out-of-sample median.
//!
//! Performance is measured by the Sharpe ratio of each trial on the chosen blocks.

use serde::Serialize;

/// Result of a CSCV run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pbo {
    /// Probability of backtest overfitting, in [0, 1].
    pub pbo: f64,
    /// Number of train/test splits evaluated.
    pub splits: usize,
    pub trials: usize,
    pub blocks: usize,
    /// Mean logit of the out-of-sample relative rank of the in-sample winner.
    pub mean_logit: f64,
    /// Slope of out-of-sample on in-sample Sharpe of the winners (negative = performance degrades).
    pub degradation_slope: f64,
    /// Share of splits where the in-sample winner loses money out of sample.
    pub probability_of_loss: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PboError {
    TooFewTrials,
    OddBlockCount,
    TooFewObservations,
    UnequalLengths,
}

impl std::fmt::Display for PboError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PboError::TooFewTrials => "PBO needs at least two selection trials",
            PboError::OddBlockCount => "the number of blocks must be even and at least 2",
            PboError::TooFewObservations => "each block needs at least two observations",
            PboError::UnequalLengths => "all trials must cover the same days",
        })
    }
}

impl std::error::Error for PboError {}

/// Running sums for one trial in one block.
#[derive(Clone, Copy, Default)]
struct Sums {
    n: f64,
    s: f64,
    ss: f64,
}

impl std::ops::AddAssign for Sums {
    fn add_assign(&mut self, o: Self) {
        self.n += o.n;
        self.s += o.s;
        self.ss += o.ss;
    }
}

impl Sums {
    fn sharpe(self) -> f64 {
        if self.n < 2.0 {
            return 0.0;
        }
        let mean = self.s / self.n;
        let var = (self.ss - self.n * mean * mean) / (self.n - 1.0);
        if var > 0.0 { mean / var.sqrt() } else { 0.0 }
    }
}

/// Runs CSCV over `trials` (each the aligned daily PnL of one selection trial; non-finite days are
/// skipped) split into `blocks` contiguous blocks. `blocks` must be even; 16 is the usual choice.
pub fn cscv(trials: &[&[f64]], blocks: usize) -> Result<Pbo, PboError> {
    let k = trials.len();
    if k < 2 {
        return Err(PboError::TooFewTrials);
    }
    if blocks < 2 || !blocks.is_multiple_of(2) || blocks > 24 {
        return Err(PboError::OddBlockCount);
    }
    let t = trials[0].len();
    if trials.iter().any(|x| x.len() != t) {
        return Err(PboError::UnequalLengths);
    }
    if t < blocks * 2 {
        return Err(PboError::TooFewObservations);
    }

    // Per-trial, per-block sums. Blocks differ in length by at most one observation.
    let mut sums = vec![Sums::default(); k * blocks];
    for (i, series) in trials.iter().enumerate() {
        for b in 0..blocks {
            let (lo, hi) = (b * t / blocks, (b + 1) * t / blocks);
            let cell = &mut sums[i * blocks + b];
            for &x in series[lo..hi].iter().filter(|x| x.is_finite()) {
                cell.n += 1.0;
                cell.s += x;
                cell.ss += x * x;
            }
        }
    }

    let half = blocks / 2;
    let mut logits = Vec::new();
    let mut is_sr = Vec::new();
    let mut os_sr = Vec::new();
    let mut train = vec![Sums::default(); k];
    let mut test = vec![Sums::default(); k];

    for mask in 0u32..(1u32 << blocks) {
        if mask.count_ones() as usize != half {
            continue;
        }
        for i in 0..k {
            train[i] = Sums::default();
            test[i] = Sums::default();
            for b in 0..blocks {
                let cell = sums[i * blocks + b];
                if mask & (1 << b) != 0 {
                    train[i] += cell;
                } else {
                    test[i] += cell;
                }
            }
        }
        let train_sr: Vec<f64> = train.iter().map(|s| s.sharpe()).collect();
        let test_sr: Vec<f64> = test.iter().map(|s| s.sharpe()).collect();
        // In-sample winner; ties resolve to the lowest index (deterministic).
        let best = (0..k).fold(0, |best, i| if train_sr[i] > train_sr[best] { i } else { best });
        // Out-of-sample rank of the winner, 1 = worst, with ties counted half.
        let below = test_sr.iter().filter(|&&x| x < test_sr[best]).count() as f64;
        let ties = test_sr.iter().filter(|&&x| x == test_sr[best]).count() as f64 - 1.0;
        let rank = below + 1.0 + ties / 2.0;
        let omega = rank / (k as f64 + 1.0);
        logits.push((omega / (1.0 - omega)).ln());
        is_sr.push(train_sr[best]);
        os_sr.push(test_sr[best]);
    }

    let splits = logits.len();
    let pbo = logits.iter().filter(|&&l| l <= 0.0).count() as f64 / splits as f64;
    let mean_logit = logits.iter().sum::<f64>() / splits as f64;
    let probability_of_loss = os_sr.iter().filter(|&&x| x < 0.0).count() as f64 / splits as f64;
    Ok(Pbo {
        pbo,
        splits,
        trials: k,
        blocks,
        mean_logit,
        degradation_slope: slope(&is_sr, &os_sr),
        probability_of_loss,
    })
}

fn slope(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| (a - mx) * (b - my)).sum();
    let sxx: f64 = x.iter().map(|a| (a - mx).powi(2)).sum();
    if sxx > 0.0 { sxy / sxx } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_inputs() {
        let a = [0.0; 64];
        assert_eq!(cscv(&[&a], 16), Err(PboError::TooFewTrials));
        assert_eq!(cscv(&[&a, &a], 15), Err(PboError::OddBlockCount));
        assert_eq!(cscv(&[&a[..10], &a[..10]], 16), Err(PboError::TooFewObservations));
        assert_eq!(cscv(&[&a[..40], &a[..41]], 16), Err(PboError::UnequalLengths));
    }

    #[test]
    fn counts_all_combinations() {
        let a: Vec<f64> = (0..160).map(|i| ((i * 37) % 11) as f64 - 5.0).collect();
        let b: Vec<f64> = (0..160).map(|i| ((i * 53) % 13) as f64 - 6.0).collect();
        let r = cscv(&[&a, &b], 16).unwrap();
        assert_eq!(r.splits, 12_870);
        assert!((0.0..=1.0).contains(&r.pbo));
    }

    #[test]
    fn a_dominant_trial_is_not_overfit() {
        // Trial 0 earns steadily; trial 1 is noise. The winner should stay above median out of sample.
        let good: Vec<f64> = (0..320).map(|i| 1.0 + ((i * 7) % 5) as f64 * 0.1).collect();
        let noise: Vec<f64> = (0..320).map(|i| ((i * 7919) % 17) as f64 - 8.0).collect();
        let r = cscv(&[&good, &noise], 8).unwrap();
        assert!(r.pbo < 0.05, "{r:?}");
    }
}
