//! BRAIN's performance definitions, recomputed locally from daily PnL.
//!
//! These explain and pre-check results; BRAIN's `/check` endpoint decides. Definitions (BRAIN docs,
//! "Parameters in the Simulation results"): book size is a constant $20M; returns, drawdown and margin
//! are measured against half the book ($10M); Sharpe = √252 × mean / std of daily PnL; fitness =
//! Sharpe × √(|returns| / max(turnover, 0.125)).

use serde::{Deserialize, Serialize};

use crate::stats::{Moments, TRADING_DAYS};

/// BRAIN's constant book size in dollars.
pub const BOOK_SIZE: f64 = 20_000_000.0;

/// Summary statistics BRAIN reports, recomputed from daily PnL (dollars).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Summary {
    pub days: usize,
    /// Annualised Sharpe ratio.
    pub sharpe: f64,
    /// Annual return on half the book, as a fraction (0.12 = 12%).
    pub returns: f64,
    /// Largest peak-to-trough fall of cumulative PnL, as a fraction of half the book.
    pub drawdown: f64,
    pub pnl: f64,
}

/// Summarises a daily PnL series in dollars. Non-finite days are skipped.
pub fn summarize(daily_pnl: &[f64]) -> Option<Summary> {
    let m = Moments::of(daily_pnl)?;
    let half_book = BOOK_SIZE / 2.0;
    let mut cumulative = 0.0;
    let mut peak = 0.0_f64;
    let mut worst = 0.0_f64;
    for &x in daily_pnl.iter().filter(|x| x.is_finite()) {
        cumulative += x;
        peak = peak.max(cumulative);
        worst = worst.max(peak - cumulative);
    }
    Some(Summary {
        days: m.n,
        sharpe: m.annual_sharpe(),
        returns: m.mean * TRADING_DAYS / half_book,
        drawdown: worst / half_book,
        pnl: cumulative,
    })
}

/// BRAIN fitness: Sharpe × √(|returns| / max(turnover, 0.125)). Returns and turnover are fractions.
pub fn fitness(sharpe: f64, returns: f64, turnover: f64) -> f64 {
    sharpe * (returns.abs() / turnover.max(0.125)).sqrt()
}

/// Minimum sub-universe Sharpe for TOP-N universes: 0.75 × √(sub / universe) × Sharpe.
pub fn sub_universe_threshold(sharpe: f64, sub_universe_size: f64, universe_size: f64) -> f64 {
    0.75 * (sub_universe_size / universe_size).sqrt() * sharpe
}

/// Thresholds for the IS-ladder test. Values come from the rulebook, never from code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LadderRule {
    /// Sharpe below which the test fails at any rung (and overall).
    pub fail: f64,
    /// Pass threshold for the most recent N years, as `(years, sharpe)` from 2 years upward.
    pub pass: Vec<(u32, f64)>,
    /// Pass thresholds are multiplied by this factor when turnover is below `low_turnover_below`.
    pub low_turnover_factor: f64,
    pub low_turnover_below: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LadderDecision {
    Fail,
    Pass,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LadderStep {
    pub years: u32,
    pub sharpe: f64,
    pub fail_threshold: f64,
    pub pass_threshold: f64,
    pub decision: LadderDecision,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LadderOutcome {
    pub passed: bool,
    pub whole_period_sharpe: f64,
    pub steps: Vec<LadderStep>,
}

/// Evaluates the IS ladder on daily PnL (oldest first). "Most recent N years" is approximated as the last
/// N × 252 observations; BRAIN uses calendar years, so expect small differences near the thresholds.
pub fn is_ladder(daily_pnl: &[f64], turnover: f64, rule: &LadderRule) -> Option<LadderOutcome> {
    let whole = Moments::of(daily_pnl)?.annual_sharpe();
    let factor = if turnover < rule.low_turnover_below {
        rule.low_turnover_factor
    } else {
        1.0
    };
    let mut steps = Vec::new();
    if whole < rule.fail {
        return Some(LadderOutcome {
            passed: false,
            whole_period_sharpe: whole,
            steps,
        });
    }
    let per_year = TRADING_DAYS as usize;
    for &(years, pass) in &rule.pass {
        let window = years as usize * per_year;
        if window > daily_pnl.len() {
            break;
        }
        let sharpe = Moments::of(&daily_pnl[daily_pnl.len() - window..])?.annual_sharpe();
        let pass_threshold = pass * factor;
        let decision = if sharpe < rule.fail {
            LadderDecision::Fail
        } else if sharpe > pass_threshold {
            LadderDecision::Pass
        } else {
            LadderDecision::Continue
        };
        steps.push(LadderStep {
            years,
            sharpe,
            fail_threshold: rule.fail,
            pass_threshold,
            decision,
        });
        if decision != LadderDecision::Continue {
            return Some(LadderOutcome {
                passed: decision == LadderDecision::Pass,
                whole_period_sharpe: whole,
                steps,
            });
        }
    }
    // Every rung was between the thresholds: the whole period already cleared the fail threshold.
    Some(LadderOutcome {
        passed: true,
        whole_period_sharpe: whole,
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitness_matches_brain_definition() {
        // Sharpe 1.5, returns 10%, turnover 5% (floored at 12.5%).
        assert!((fitness(1.5, 0.10, 0.05) - 1.5 * (0.10f64 / 0.125).sqrt()).abs() < 1e-12);
        assert!((fitness(2.0, 0.2, 0.5) - 2.0 * (0.4f64).sqrt()).abs() < 1e-12);
    }

    #[test]
    fn sub_universe_threshold_matches_brain_example() {
        // BRAIN's worked example: 0.75 × √(1000/3000) × 2.73 ≈ 1.18.
        assert!((sub_universe_threshold(2.73, 1000.0, 3000.0) - 1.182).abs() < 1e-3);
    }

    #[test]
    fn summary_of_a_simple_path() {
        let pnl = [100_000.0, -50_000.0, 200_000.0, -300_000.0, 100_000.0];
        let s = summarize(&pnl).unwrap();
        assert!((s.pnl - 50_000.0).abs() < 1e-6);
        // Peak 250k, trough -50k: drawdown 300k / 10M.
        assert!((s.drawdown - 0.03).abs() < 1e-12);
        assert!((s.returns - 10_000.0 * 252.0 / 10_000_000.0).abs() < 1e-12);
    }

    fn rule() -> LadderRule {
        LadderRule {
            fail: 1.58,
            pass: vec![
                (2, 2.38),
                (3, 2.38),
                (4, 2.38),
                (5, 2.38),
                (6, 2.22),
                (7, 2.06),
                (8, 1.90),
                (9, 1.74),
                (10, 1.58),
            ],
            low_turnover_factor: 0.85,
            low_turnover_below: 0.30,
        }
    }

    /// Daily PnL with a chosen annual Sharpe: alternating ±1 plus a drift.
    fn series(days: usize, annual_sharpe: f64) -> Vec<f64> {
        let daily = annual_sharpe / TRADING_DAYS.sqrt();
        (0..days)
            .map(|i| daily + if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect()
    }

    #[test]
    fn ladder_passes_fails_and_continues() {
        let strong = is_ladder(&series(2520, 3.0), 0.5, &rule()).unwrap();
        assert!(strong.passed);
        assert_eq!(strong.steps.len(), 1);

        let weak = is_ladder(&series(2520, 1.2), 0.5, &rule()).unwrap();
        assert!(!weak.passed);
        assert!(weak.steps.is_empty());

        // Between thresholds at every rung until the low-turnover factor makes it pass.
        let mid = is_ladder(&series(2520, 2.2), 0.5, &rule()).unwrap();
        let mid_low = is_ladder(&series(2520, 2.2), 0.1, &rule()).unwrap();
        assert!(mid.steps.len() > 1);
        assert_eq!(mid_low.steps.len(), 1);
        assert_eq!(mid_low.steps[0].decision, LadderDecision::Pass);
    }
}
