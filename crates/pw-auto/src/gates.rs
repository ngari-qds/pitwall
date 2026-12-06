//! The quality funnel's gates, in cost order (docs/AUTOMATION.md §6). Every gate returns a
//! [`GateRecord`] with what it measured, the threshold and the verdict; the runner stores them as
//! the candidate's funnel trail.

use pw_brain::Alpha;
use pw_store::Store;
use pw_store::campaigns::GateRecord;
use pw_store::integrity::CorrelationScope;

use crate::spec::Gates;

fn record(
    gate: &str,
    class: &str,
    value: Option<f64>,
    threshold: Option<f64>,
    passed: bool,
    detail: impl Into<String>,
) -> GateRecord {
    GateRecord {
        gate: gate.into(),
        class: class.into(),
        value,
        threshold,
        passed,
        detail: detail.into(),
        at: 0,
    }
}

/// Gates passed before simulating: the generator already guaranteed them, and they are recorded
/// so the trail is complete.
pub fn pre_simulation(structure: &str, fields: usize, max_fields: usize) -> Vec<GateRecord> {
    vec![
        record(
            "lint",
            "free",
            None,
            None,
            true,
            "parses and passes the compiler's error checks",
        ),
        record(
            "duplicate",
            "free",
            None,
            None,
            true,
            "never simulated before (request fingerprint)",
        ),
        record(
            "structure",
            "free",
            Some(fields as f64),
            Some(max_fields as f64),
            fields <= max_fields,
            format!("{structure}, {fields} data field(s)"),
        ),
    ]
}

/// Free gates on a simulated alpha: its IS statistics and BRAIN's own checks.
pub fn screen(g: &Gates, alpha: &Alpha) -> Vec<GateRecord> {
    let Some(is) = &alpha.in_sample else {
        return vec![record(
            "statistics",
            "free",
            None,
            None,
            false,
            "BRAIN returned no in-sample statistics",
        )];
    };
    let mut out = Vec::new();
    let sharpe = is.sharpe.unwrap_or(f64::NAN);
    out.push(record(
        "sharpe",
        "free",
        is.sharpe,
        Some(g.min_sharpe),
        sharpe >= g.min_sharpe,
        "IS Sharpe",
    ));
    let fitness = is.fitness.unwrap_or(f64::NAN);
    out.push(record(
        "fitness",
        "free",
        is.fitness,
        Some(g.min_fitness),
        fitness >= g.min_fitness,
        "IS fitness",
    ));
    let t = is.turnover.unwrap_or(f64::NAN);
    out.push(record(
        "turnover",
        "free",
        is.turnover,
        Some(g.max_turnover),
        t >= g.min_turnover && t <= g.max_turnover,
        format!(
            "between {:.0}% and {:.0}%",
            g.min_turnover * 100.0,
            g.max_turnover * 100.0
        ),
    ));
    // Always on: at its worst it may not lose more than it makes in a year.
    out.push(match crate::judge::drawdown_below_returns(is) {
        Some(ok) => record(
            "drawdown",
            "free",
            is.drawdown.map(f64::abs),
            is.returns,
            ok,
            "drawdown below returns",
        ),
        None => record(
            "drawdown",
            "free",
            is.drawdown.map(f64::abs),
            is.returns,
            true,
            "drawdown or returns not reported by BRAIN",
        ),
    });
    if let Some(min_bps) = g.min_margin_bps {
        let bps = is.margin.map(|m| m * 10_000.0);
        out.push(record(
            "margin",
            "free",
            bps,
            Some(min_bps),
            bps.is_some_and(|b| b >= min_bps),
            "profit per dollar traded, bps",
        ));
    }
    if g.sub_universe {
        let sub = is
            .checks
            .iter()
            .find(|c| c.name.to_ascii_uppercase().contains("SUB_UNIVERSE"));
        let num = |v: &Option<serde_json::Value>| v.as_ref().and_then(serde_json::Value::as_f64);
        out.push(match sub {
            Some(c) => record(
                "sub-universe",
                "free",
                num(&c.value),
                num(&c.limit),
                c.passed() != Some(false),
                "Sharpe in the smaller sub-universe, BRAIN's check",
            ),
            None => record(
                "sub-universe",
                "free",
                None,
                None,
                true,
                "not reported by BRAIN for this alpha",
            ),
        });
    }
    if g.reliability {
        let why = crate::judge::unreliable(is);
        out.push(record(
            "reliability",
            "free",
            crate::judge::two_year_sharpe(is),
            None,
            why.is_none(),
            why.unwrap_or_else(|| "the PnL looks like real data (no flat end, not a straight line)".into()),
        ));
    }
    if g.brain_checks {
        let failed: Vec<&str> = is
            .checks
            .iter()
            .filter(|c| c.passed() == Some(false))
            .map(|c| c.name.as_str())
            .collect();
        out.push(record(
            "brain-checks",
            "free",
            Some(failed.len() as f64),
            Some(0.0),
            failed.is_empty(),
            if failed.is_empty() {
                "BRAIN's checks pass".to_string()
            } else {
                format!("failed: {}", failed.join(", "))
            },
        ));
    }
    out
}

/// Local gates once daily PnL is stored: deflated Sharpe against the family (which includes every
/// sibling the campaign tried), self-correlation against submitted alphas, and recent Sharpe.
/// The free local gates. A SuperAlpha is compared with your submitted SuperAlphas only: it
/// naturally tracks the regular alphas it combines.
pub fn local(
    g: &Gates,
    store: &Store,
    alpha_id: &str,
    superalpha: bool,
) -> pw_store::Result<Vec<GateRecord>> {
    let mut out = Vec::new();
    match store.family_integrity(alpha_id, pw_store::integrity::ASSUMED_IS_DAYS)? {
        Some(fi) => out.push(record(
            "integrity",
            "local",
            Some(fi.deflated),
            Some(g.min_deflated),
            fi.deflated >= g.min_deflated,
            format!(
                "deflated Sharpe over {:.1} effective tries in a family of {}",
                fi.effective_trials, fi.family_size
            ),
        )),
        None => out.push(record(
            "integrity",
            "local",
            None,
            Some(g.min_deflated),
            false,
            "no family to judge against",
        )),
    }
    let scope = if superalpha {
        CorrelationScope::SubmittedSuper
    } else {
        CorrelationScope::Submitted
    };
    match store.local_correlations(alpha_id, scope, 1)? {
        Some(top) => {
            let max = top.first().map(|c| c.rho.abs()).unwrap_or(0.0);
            out.push(record(
                "self-correlation",
                "local",
                Some(max),
                Some(g.max_self_correlation),
                max < g.max_self_correlation,
                top.first()
                    .map(|c| format!("highest against {} over {} days", c.alpha_id, c.observations))
                    .unwrap_or_else(|| "no submitted alpha with daily PnL to compare".into()),
            ));
        }
        None => out.push(record(
            "self-correlation",
            "local",
            None,
            Some(g.max_self_correlation),
            false,
            "daily PnL missing",
        )),
    }
    if g.min_positive_years.is_some() || g.min_year_sharpe.is_some() {
        out.push(stability(g, store, alpha_id)?);
    }
    if let Some(min_recent) = g.min_recent_sharpe {
        let recent = store.series(alpha_id, pw_sync::pnl::PNL)?.and_then(|s| {
            let tail = &s.values[s.values.len().saturating_sub(504)..];
            pw_quant::Moments::of(tail).map(|m| m.annual_sharpe())
        });
        out.push(record(
            "recent-sharpe",
            "local",
            recent,
            Some(min_recent),
            recent.is_some_and(|r| r >= min_recent),
            "Sharpe over the last two years of daily PnL",
        ));
    }
    if let Some(min_ratio) = g.min_holdout_ratio {
        out.push(holdout(min_ratio, store, alpha_id)?);
    }
    Ok(out)
}

/// Daily PnL days held out at the end: two years.
const HOLDOUT_DAYS: usize = 504;

/// The holdout of a daily PnL series: (earlier Sharpe, held-out Sharpe), or `None` when there is
/// not a year of earlier history to compare with.
pub fn holdout_sharpes(values: &[f64]) -> Option<(f64, f64)> {
    if values.len() < HOLDOUT_DAYS + 252 {
        return None;
    }
    let (earlier, recent) = values.split_at(values.len() - HOLDOUT_DAYS);
    let e = pw_quant::Moments::of(earlier)?.annual_sharpe();
    let r = pw_quant::Moments::of(recent)?.annual_sharpe();
    Some((e, r))
}

/// Whether a holdout keeps enough of the earlier Sharpe: the held-out years must be positive and
/// at least `min_ratio` of the earlier Sharpe (when the earlier Sharpe is itself positive).
pub fn holdout_holds(earlier: f64, recent: f64, min_ratio: f64) -> bool {
    recent > 0.0 && (earlier <= 0.0 || recent >= min_ratio * earlier)
}

/// The holdout gate: the last two years of daily PnL, which the idea was not tuned on, must keep
/// at least `min_ratio` of the Sharpe the earlier years earned.
fn holdout(min_ratio: f64, store: &Store, alpha_id: &str) -> pw_store::Result<GateRecord> {
    let split = store
        .series(alpha_id, pw_sync::pnl::PNL)?
        .and_then(|s| holdout_sharpes(&s.values));
    Ok(match split {
        None => record(
            "holdout",
            "local",
            None,
            Some(min_ratio),
            // Too short to hold anything out: not failed, the other gates judge it.
            true,
            "under three years of daily PnL: nothing held out",
        ),
        Some((earlier, recent)) => {
            let ratio = if earlier > 0.0 {
                recent / earlier
            } else {
                recent.signum()
            };
            record(
                "holdout",
                "local",
                Some((ratio * 100.0).round() / 100.0),
                Some(min_ratio),
                holdout_holds(earlier, recent, min_ratio),
                format!(
                    "held-out last two years Sharpe {recent:.2} against {earlier:.2} before (keeps {:.0}% of it)",
                    (ratio * 100.0).max(0.0)
                ),
            )
        }
    })
}

/// Stability by year from daily PnL: enough calendar years with a positive Sharpe, and no year
/// below the floor. Years with too few days to judge are left out.
fn stability(g: &Gates, store: &Store, alpha_id: &str) -> pw_store::Result<GateRecord> {
    let Some(s) = store.series(alpha_id, pw_sync::pnl::PNL)? else {
        return Ok(record(
            "stability",
            "local",
            None,
            g.min_positive_years,
            false,
            "daily PnL missing",
        ));
    };
    let years: Vec<(i32, f64)> = pw_store::compare::yearly_sharpe(&s.days, &s.values)
        .into_iter()
        .filter_map(|y| Some((y.year, y.sharpe?)))
        .collect();
    if years.is_empty() {
        return Ok(record(
            "stability",
            "local",
            None,
            g.min_positive_years,
            false,
            "no full year of daily PnL",
        ));
    }
    let positive = years.iter().filter(|(_, s)| *s > 0.0).count() as f64 / years.len() as f64;
    let (worst_year, worst) = years
        .iter()
        .copied()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, 0.0));
    let share_ok = g.min_positive_years.is_none_or(|m| positive >= m);
    let floor_ok = g.min_year_sharpe.is_none_or(|m| worst >= m);
    Ok(record(
        "stability",
        "local",
        Some(positive),
        g.min_positive_years,
        share_ok && floor_ok,
        format!(
            "{} of {} years with a positive Sharpe; worst {worst_year} at {worst:.2}{}",
            years.iter().filter(|(_, s)| *s > 0.0).count(),
            years.len(),
            g.min_year_sharpe
                .map(|m| format!(" (floor {m:.2})"))
                .unwrap_or_default()
        ),
    ))
}

/// Whether every gate in `records` passed.
pub fn all_passed(records: &[GateRecord]) -> bool {
    records.iter().all(|r| r.passed)
}

/// The first gate that failed.
pub fn first_failure(records: &[GateRecord]) -> Option<String> {
    records.iter().find(|r| !r.passed).map(|r| r.gate.clone())
}

/// A score for ordering survivors (higher is better): fitness, tempered by correlation.
pub fn score(alpha: &Alpha, max_corr: Option<f64>) -> f64 {
    let is = alpha.in_sample.as_ref();
    let fitness = is.and_then(|s| s.fitness).unwrap_or(0.0);
    let sharpe = is.and_then(|s| s.sharpe).unwrap_or(0.0);
    (0.6 * fitness + 0.4 * sharpe) * (1.0 - max_corr.unwrap_or(0.0).clamp(0.0, 1.0) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(sharpe: f64, fitness: f64, turnover: f64, failed: bool) -> Alpha {
        serde_json::from_value(serde_json::json!({
            "id": "A1",
            "is": {
                "sharpe": sharpe, "fitness": fitness, "turnover": turnover, "margin": 0.0006,
                "checks": [{"name": "LOW_SHARPE", "result": if failed { "FAIL" } else { "PASS" }}]
            }
        }))
        .unwrap()
    }

    /// The drawdown gate is always on: a drawdown at or above the returns fails it, whatever the
    /// campaign's gates say.
    #[test]
    fn the_drawdown_must_stay_below_the_returns() {
        let with = |returns: f64, drawdown: f64| -> Alpha {
            serde_json::from_value(serde_json::json!({
                "id": "A3",
                "is": {"sharpe": 1.8, "fitness": 1.3, "turnover": 0.2, "returns": returns,
                       "drawdown": drawdown, "checks": [{"name": "LOW_SHARPE", "result": "PASS"}]}
            }))
            .unwrap()
        };
        let gate = |a: &Alpha| {
            screen(&Gates::default(), a)
                .into_iter()
                .find(|r| r.gate == "drawdown")
                .unwrap()
        };
        assert!(gate(&with(0.12, 0.05)).passed);
        let deep = gate(&with(0.06, 0.09));
        assert!(!deep.passed);
        assert_eq!((deep.value, deep.threshold), (Some(0.09), Some(0.06)));
        assert!(!gate(&with(0.06, 0.06)).passed, "equal is not below");
        assert!(!all_passed(&screen(&Gates::default(), &with(0.06, 0.09))));
        assert!(gate(&alpha(1.8, 1.3, 0.2, false)).detail.contains("not reported"));
    }

    #[test]
    fn screening_reports_every_measure() {
        let g = Gates {
            min_margin_bps: Some(5.0),
            ..Gates::default()
        };
        let good = screen(&g, &alpha(1.8, 1.3, 0.2, false));
        assert!(all_passed(&good), "{good:?}");
        assert_eq!(good.len(), 8);
        let sub = good.iter().find(|r| r.gate == "sub-universe").unwrap();
        assert!(sub.passed && sub.detail.contains("not reported"));
        let bad = screen(&g, &alpha(1.8, 1.3, 0.9, true));
        assert_eq!(first_failure(&bad).as_deref(), Some("turnover"));
        assert!(!bad.iter().find(|r| r.gate == "brain-checks").unwrap().passed);
        assert!(!all_passed(&pre_simulation("wide", 3, 2)));
        assert!(
            score(&alpha(2.0, 1.5, 0.2, false), Some(0.0)) > score(&alpha(2.0, 1.5, 0.2, false), Some(0.8))
        );
        // BRAIN's sub-universe check, failed: its own gate fails with BRAIN's numbers.
        let weak: Alpha = serde_json::from_value(serde_json::json!({
            "id": "A2",
            "is": {"sharpe": 1.8, "fitness": 1.3, "turnover": 0.2, "checks": [
                {"name": "LOW_SUB_UNIVERSE_SHARPE", "result": "FAIL", "value": 0.4, "limit": 0.9}
            ]}
        }))
        .unwrap();
        let r = screen(&Gates::default(), &weak);
        let sub = r.iter().find(|r| r.gate == "sub-universe").unwrap();
        assert_eq!(
            (sub.passed, sub.value, sub.threshold),
            (false, Some(0.4), Some(0.9))
        );
    }

    #[test]
    fn stability_wants_most_years_positive_and_no_year_below_the_floor() {
        use pw_store::series::{Series, day_number};
        let store = Store::open_in_memory().unwrap();
        store.upsert_alpha(&alpha(1.8, 1.3, 0.2, false), None).unwrap();
        // Five years: four good, one bad.
        let start = day_number("2020-01-01").unwrap();
        let days: Vec<i32> = (0..5 * 365).map(|i| start + i).collect();
        let values: Vec<f64> = days
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let year = i / 365;
                let wiggle = if i % 2 == 0 { 1.0 } else { -0.6 };
                if year == 2 { -wiggle - 0.1 } else { wiggle }
            })
            .collect();
        store
            .put_series(
                "A1",
                pw_sync::pnl::PNL,
                &Series::new(days, values).unwrap(),
                "test",
            )
            .unwrap();
        let g = Gates::default();
        let r = stability(&g, &store, "A1").unwrap();
        assert!(r.passed, "{r:?}");
        assert_eq!(r.value, Some(0.8));
        let strict = Gates {
            min_year_sharpe: Some(0.0),
            ..Gates::default()
        };
        let r = stability(&strict, &store, "A1").unwrap();
        assert!(!r.passed && r.detail.contains("2022"), "{r:?}");
        assert!(!stability(&g, &store, "NONE").unwrap().passed);
    }

    #[test]
    fn the_holdout_keeps_enough_of_the_earlier_sharpe() {
        assert!(holdout_holds(2.0, 1.2, 0.5), "kept 60%");
        assert!(!holdout_holds(2.0, 0.6, 0.5), "kept 30%: faded");
        assert!(!holdout_holds(1.0, -0.2, 0.5), "negative held-out years");
        assert!(
            holdout_holds(-0.3, 0.4, 0.5),
            "a weak start and a positive holdout"
        );
        // Under three years: nothing to hold out.
        assert!(holdout_sharpes(&vec![0.01; 600]).is_none());
        // A steady series keeps its Sharpe; one that dies at the end does not.
        let wave = |n: usize, a: f64| {
            (0..n)
                .map(|i| a + 0.01 * ((i % 7) as f64 - 3.0))
                .collect::<Vec<f64>>()
        };
        let mut steady = wave(1000, 0.002);
        let (e, r) = holdout_sharpes(&steady).unwrap();
        assert!(holdout_holds(e, r, 0.5), "{e} {r}");
        steady.truncate(496);
        steady.extend(wave(504, -0.001));
        let (e, r) = holdout_sharpes(&steady).unwrap();
        assert!(!holdout_holds(e, r, 0.5), "{e} {r}");
    }
}
