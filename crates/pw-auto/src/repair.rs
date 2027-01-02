//! Diagnostics and bounded, locally checked variants for observed BRAIN submission failures.

use std::collections::{HashMap, HashSet};

use pw_brain::{Settings, SimulationKind};
use pw_fx::{Catalog, ast::{Expr, ExprKind, StmtKind}};
use pw_store::{Store, alphas::CheckRow, series::Series};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryCheck {
    pub years: f64,
    pub observations: usize,
    pub problem: Option<String>,
}

pub fn history(series: Option<&Series>, minimum_years: u8) -> HistoryCheck {
    let Some(series) = series else {
        return HistoryCheck { years: 0.0, observations: 0, problem: Some("Daily PnL has not been fetched.".into()) };
    };
    let observations = series.len();
    let years = series.days.last().zip(series.days.first()).map_or(0.0, |(last, first)| f64::from(last - first) / 365.25);
    let mut magnitude = series.values.iter().map(|v| v.abs()).collect::<Vec<_>>();
    let total = magnitude.iter().sum::<f64>();
    magnitude.sort_unstable_by(|a, b| b.total_cmp(a));
    let epsilon = magnitude.first().copied().unwrap_or_default() * 1e-9;
    let mut run = 1;
    let mut longest = 1;
    for pair in series.values.windows(2) {
        run = if (pair[0] - pair[1]).abs() <= epsilon { run + 1 } else { 1 };
        longest = longest.max(run);
    }
    let problem = if years < f64::from(minimum_years) - 0.05 || observations < usize::from(minimum_years) * 180 {
        Some(format!("Only {years:.1} years and {observations} observations. The screen requires {minimum_years} years with regular records."))
    } else if series.days.windows(2).any(|days| days[1] - days[0] > 90) {
        Some("Daily PnL has a gap longer than 90 days.".into())
    } else if total == 0.0 || longest >= 126 {
        Some("Daily PnL is flat or repeats the same value for at least 126 observations.".into())
    } else if magnitude.iter().take(5).sum::<f64>() / total > 0.5 || magnitude.iter().filter(|v| **v > epsilon).count() * 10 < observations {
        Some("The PnL is dominated by a handful of jumps or has too few active days.".into())
    } else {
        None
    };
    HistoryCheck { years, observations, problem }
}

/// Counts actionable checks only. Informational matches and submission quotas are outside
/// signal quality, and missing or pending results never count as passes.
pub fn check_score(checks: &[CheckRow]) -> (usize, usize, usize) {
    let considered = checks.iter().filter(|check| crate::judge::counts(&check.name)
        && check.result.as_deref() != Some("NOT_APPLICABLE"));
    let (mut passed, mut known, mut failed) = (0, 0, 0);
    for check in considered {
        known += 1;
        passed += usize::from(check.result.as_deref() == Some("PASS"));
        failed += usize::from(check.result.as_deref() == Some("FAIL"));
    }
    (passed, known, failed)
}

/// Substitutes local assignments in statement order. Grouping and canonical equality preserve
/// precedence and identity. The length cap prevents exponential expansion of repeated bindings.
pub fn inline(expression: &str) -> Option<String> {
    const MAX_BYTES: usize = 12_000;
    let original = pw_fx::canonical(expression)?;
    let parsed = pw_fx::parse(expression);
    let (last, assignments) = parsed.program.stmts.split_last()?;
    let StmtKind::Expr(result) = &last.kind else { return None; };
    if assignments.is_empty() { return None; }
    let expand = |expr: &Expr, locals: &HashMap<String, String>| {
        let mut pieces = Vec::new();
        expr.walk(&mut |node| {
            if let ExprKind::Ident(name) = &node.kind && locals.contains_key(name) {
                pieces.push((node.span.start, node.span.end, name.clone()));
            }
        });
        let mut text = expression.get(expr.span.start..expr.span.end)?.to_owned();
        for (from, to, name) in pieces.into_iter().rev() {
            let replacement = &locals[&name];
            if text.len() + replacement.len() + 2 > MAX_BYTES { return None; }
            text.replace_range(from - expr.span.start..to - expr.span.start, &format!("({replacement})"));
        }
        Some(text)
    };
    let mut locals = HashMap::new();
    for statement in assignments {
        let StmtKind::Assign { name, value } = &statement.kind else { return None; };
        locals.insert(name.name.clone(), expand(value, &locals)?);
    }
    let text = expand(result, &locals)?;
    let formatted = pw_fx::format(&text).ok()?.split_whitespace().collect::<Vec<_>>().join(" ");
    let final_text = match pw_fx::canonical(&formatted) {
        Some(canonical) if canonical.hash == original.hash => formatted,
        _ if !text.contains(['\n', '\r']) && pw_fx::canonical(&text)?.hash == original.hash => text,
        _ => return None,
    };
    Some(final_text)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairVariant {
    pub name: String,
    pub why: String,
    pub expression: String,
    pub settings: Settings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub check: CheckRow,
    pub diagnosis: String,
    pub variants: Vec<RepairVariant>,
    pub field_research: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairPlan {
    pub failures: Vec<Failure>,
    pub inline_expression: Option<String>,
    pub settings: Option<Settings>,
    pub history: HistoryCheck,
    pub action: &'static str,
    pub sign_control: Option<RepairVariant>,
}

pub fn plan(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> pw_store::Result<RepairPlan> {
    if !store.repair_eligible(alpha_id)? {
        return Ok(RepairPlan {
            failures: Vec::new(),
            inline_expression: None,
            settings: None,
            history: history(None, 6),
            action: "ineligible",
            sign_control: None,
        });
    }
    let alpha = store.alpha(alpha_id)?;
    let source = alpha.regular.as_ref().and_then(|code| code.code.as_deref());
    let sharpe = alpha.in_sample.as_ref().and_then(|s| s.sharpe);
    let returns = alpha.in_sample.as_ref().and_then(|s| s.returns);
    let negative = returns.is_some_and(|value| value < 0.0) || sharpe.is_some_and(|value| value < 0.0);
    let positive = returns.is_some_and(|value| value > 0.0) && sharpe.is_some_and(|value| value > 0.0);
    let action = if negative { "negate" } else if positive { "repair" } else { "unverified" };
    let settings = alpha.settings.filter(|settings| settings.language.eq_ignore_ascii_case("FASTEXPR"));
    let sign_control = if action == "negate" {
        source.zip(settings.as_ref()).and_then(|(source, settings)| {
            let expression = crate::judge::with_last(source, |last| Some(format!("-({last})")))?;
            let scoped = crate::catalog::ScopedCatalog::new(store, catalog, settings).ok()?;
            pw_fx::check(&expression, &scoped, &Default::default()).is_simulatable().then(|| RepairVariant {
                name: "Simulate the inverse".into(), why: "Check the realized inverse before repairing its submission checks.".into(), expression, settings: settings.clone(),
            })
        })
    } else { None };
    let mut failures = Vec::new();
    for check in store.alpha_checks(alpha_id)?.into_iter().filter(|c| action == "repair" && matches!(c.result.as_deref(), Some("FAIL" | "WARN" | "WARNING"))) {
        let name = check.name.to_ascii_uppercase();
        let mut methods = Vec::new();
        let mut changes = Vec::new();
        let mut field_research = false;
        let diagnosis = if name.contains("CORRELATION") {
            field_research = true;
            "Test a different data family or economic horizon against the correlated alpha. Review the new production and self-correlation together."
        } else if name.contains("UNIVERSE") || name.contains("_GLB_") || name.contains("SUB_PERIOD") {
            field_research = true;
            methods.extend([
                ("Industry ranks", "Test whether within-industry relative scores generalize across the eligible names.", "group_rank({x}, industry)"),
                ("Sector residual", "Remove sector-level exposure that can be concentrated in one part of the universe.", "group_neutralize({x}, sector)"),
                ("Bound extremes before ranking", "Reduce the influence of a few tail observations on the smaller universe.", "rank(winsorize({x}, std=3))"),
                ("Partial industry neutralization", "Test whether removing part of the industry component retains the signal across slices.", "0.5 * {x} + 0.5 * group_neutralize({x}, industry)"),
            ]);
            changes.push(("Concentration cap", "Reduce the maximum weight of individual securities."));
            "The signal failed in a different market slice. Compare coverage and exposure by size, group and liquidity, and retest on both slices."
        } else if name.contains("CONCENTRAT") || name.contains("LONG_COUNT") || name.contains("SHORT_COUNT") {
            methods.extend([
                ("Cross-sectional rank", "Spread the raw signal across the cross-section.", "rank({x})"),
                ("Bounded standardized weights", "Limit dominant standardized outliers before scaling.", "clamp(zscore({x}), lower=-3, upper=3)"),
                ("Within-sector rank", "Spread the signal within peer groups.", "group_rank({x}, sector)"),
            ]);
            changes.push(("Concentration cap", "Reduce the maximum weight of individual securities."));
            "Position weights or side counts were too concentrated. Check missing values and instrument coverage before changing scaling."
        } else if name.contains("HIGH_TURNOVER") || name.contains("LOW_FITNESS") {
            methods.extend([
                ("Short smoothing", "Reduce day-to-day noise while retaining a short reaction horizon.", "ts_mean({x}, 5)"),
                ("Two-week trend", "See whether the slower part of the signal carries the return.", "ts_decay_linear({x}, 10)"),
                ("Limit daily changes", "Check whether smaller day-to-day position changes retain the edge.", "hump({x}, hump=0.01)"),
                ("Median filter", "Test whether isolated outlier days cause unnecessary position changes.", "ts_median({x}, 5)"),
            ]);
            changes.push(("More simulation decay", "Retest with smoother positions and compare the return and turnover together."));
            "Measure the cost of trading faster against the return it adds. Fitness can also fail because the underlying return or Sharpe is weak."
        } else if name.contains("LOW_TURNOVER") {
            methods.extend([
                ("Five-day change", "Test recent innovations rather than a slowly changing level.", "rank(ts_delta({x}, 5))"),
                ("Short relative position", "Respond to movement in the signal over a shorter window.", "rank(ts_rank({x}, 10))"),
            ]);
            changes.push(("Less simulation decay", "Allow the same signal to update faster."));
            "The signal trades too infrequently. Check when the data actually updates and whether carry-forward hides newer information."
        } else if name.contains("SHARPE") && ["2_YEAR", "2YEAR", "TWO_YEAR", "2Y"].iter().any(|marker| name.contains(marker)) {
            methods.extend([
                ("Control with slower updates", "Test a small turnover reduction against an untouched two-year evaluation window.", "ts_mean({x}, 5)"),
                ("Control with robust ranks", "Check whether the weak window is driven by a few extreme cross-sectional observations.", "rank({x})"),
            ]);
            "Compare the latest two years against earlier observations. Inspect gaps, flat stretches, and changes in the signs of annual returns before tuning."
        } else if name.contains("SHARPE") || name.contains("RETURN") || name.contains("MARGIN") || name.contains("DRAWDOWN") {
            field_research = true;
            methods.extend([
                ("Smoothed ranks", "Check whether the directional edge persists after reducing noise.", "rank(ts_mean({x}, 10))"),
                ("Recent change", "Test whether acceleration carries more recent information than the level.", "rank(ts_delta({x}, 20))"),
                ("Group-adjusted signal", "Test whether a broad group movement was covering up weak security selection.", "group_neutralize(rank({x}), industry)"),
            ]);
            "Inspect yearly and recent PnL before retuning. Test a small number of economically justified variants and reserve a holdout."
        } else if name.contains("BIAS") || name.contains("LOOKAHEAD") || name.contains("LOOK_AHEAD") {
            "Inspect data publication lags, revisions, and each time operator. A backtest with future information must be repaired at its source before retesting."
        } else if name.contains("UNIT") || name.contains("NAN") || name.contains("COVERAGE") {
            field_research = true;
            "Check input units, vector-to-matrix conversion, and availability in this exact scope. A wrapper cannot restore missing source data or make incompatible units meaningful."
        } else {
            "Review the named check and its measured value on BRAIN. Eligibility, quota and upload failures need an account or rule change rather than an expression variant."
        };
        let mut variants = Vec::new();
        if let (Some(source), Some(settings)) = (source, settings.as_ref()) && catalog.knows_operators() {
            let scoped = crate::catalog::ScopedCatalog::new(store, catalog, settings)?;
            let mut seen = HashSet::new();
            for (label, why, template) in methods {
                let Some(expression) = crate::judge::with_last(source, |last| Some(template.replace("{x}", &format!("({last})")))) else { continue; };
                let checked = pw_fx::check(&expression, &scoped, &Default::default());
                if checked.is_simulatable() && checked.canonical.is_some_and(|identity| seen.insert(identity.hash)) {
                    variants.push(RepairVariant { name: label.into(), why: why.into(), expression, settings: settings.clone() });
                }
            }
            for (label, why) in changes {
                let mut changed = settings.clone();
                match label {
                    "Concentration cap" => changed.truncation = if changed.truncation > 0.0 { changed.truncation.min(0.05) } else { 0.05 },
                    "More simulation decay" => changed.decay = changed.decay.max((changed.decay.saturating_add(4)).min(40)),
                    _ => changed.decay = changed.decay.saturating_sub(3),
                }
                if changed != *settings && crate::race::settings_problems_for(store, &changed, SimulationKind::Regular)
                    .is_ok_and(|problems| problems.is_empty()) {
                    variants.push(RepairVariant { name: label.into(), why: why.into(), expression: source.into(), settings: changed });
                }
            }
            if name.contains("CORRELATION") {
                variants.extend(crate::decorrelate::goal_variants(source, &scoped, &HashMap::new(), crate::decorrelate::Goal::Correlation, None)
                    .into_iter().filter(|variant| variant.method == "rewrite").take(5)
                    .map(|variant| RepairVariant { name: variant.change, why: variant.why, expression: variant.expression, settings: settings.clone() }));
            }
        }
        failures.push(Failure { check, diagnosis: diagnosis.into(), variants, field_research });
    }
    let series = store.series(alpha_id, pw_sync::pnl::PNL)?;
    Ok(RepairPlan { failures, action, sign_control, inline_expression: (action == "repair").then(|| settings.as_ref().and_then(|_| source.and_then(inline))).flatten(), settings, history: history(series.as_ref(), 6) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inlining_preserves_precedence_and_assignment_order() {
        let source = "a = x + 1; a = a * 3; b = rank(a); b - a";
        let result = inline(source).unwrap();
        assert!(!result.contains(';') && !result.contains('\n'));
        assert_eq!(pw_fx::canonical(&result).unwrap().hash, pw_fx::canonical(source).unwrap().hash);
    }

    #[test]
    fn flat_and_sparse_history_cannot_qualify() {
        let days = (0..1650).map(|i| i * 3 / 2).collect::<Vec<_>>();
        let flat = Series::new(days.clone(), vec![0.1; days.len()]).unwrap();
        assert!(history(Some(&flat), 6).problem.is_some());
        let active = Series::new(days.clone(), (0..days.len()).map(|i| (i % 23) as f64 - 10.0).collect()).unwrap();
        assert!(history(Some(&active), 6).problem.is_none());
        assert!(history(Some(&active), 8).problem.is_some());
    }
}
