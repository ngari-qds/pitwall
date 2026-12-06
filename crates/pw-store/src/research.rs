//! Views over the research ledger: each hypothesis with its trials, decisions, notes and how much of
//! its best Sharpe survives the search that produced it (deflated Sharpe over the hypothesis's own
//! trials, and the probability of backtest overfitting once enough of them have daily PnL), and the
//! inbox of trials run without a hypothesis.

use std::collections::{BTreeSet, HashMap};

use rusqlite::params_from_iter;
use serde::Serialize;

use crate::integrity::{ASSUMED_IS_DAYS, CORRELATION_DAYS, MAX_CORRELATED_MEMBERS, Method};
use crate::ledger::{Decision, Hypothesis, TrialCounts};
use crate::series::Series;
use crate::{Result, Store};

/// Fewer daily observations than this are not a basis for moments.
const MIN_DAYS: usize = 60;
/// CSCV blocks; C(10, 5) = 252 splits.
const PBO_BLOCKS: usize = 10;
/// The probability of backtest overfitting needs at least this many trials with daily PnL.
pub const PBO_MIN_TRIALS: usize = 4;
/// … and at least this many days they all share.
const PBO_MIN_DAYS: usize = 200;
/// At most this many trials enter CSCV (the best ones).
const PBO_MAX_TRIALS: usize = 50;

/// One trial as the ledger shows it: what was tested, how, and what came back.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerTrial {
    pub id: String,
    /// `selection`, `diagnostic`, `probe`, `advisor` or `confirm`.
    pub kind: String,
    pub origin: String,
    pub state: String,
    pub created_at: i64,
    /// Run after the hypothesis's holdout was looked at.
    pub post_unseal: bool,
    /// Filed under the hypothesis after it ran (not run under it).
    pub filed: bool,
    pub expression: String,
    pub family_hash: String,
    /// `USA·D1·TOP3000 · SUBINDUSTRY · decay 4`.
    pub settings: String,
    pub alpha_id: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub label: Option<String>,
    pub parent_trial_id: Option<String>,
}

/// How much of a hypothesis's best result survives its own search.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisIntegrity {
    pub best_trial: String,
    pub alpha_id: Option<String>,
    pub expression: String,
    /// Annualised in-sample Sharpe of the best selection trial.
    pub sharpe: f64,
    pub method: Method,
    /// Selection trials with a result.
    pub with_results: usize,
    /// Selection trials that reached BRAIN, results or not.
    pub attempts: u32,
    /// Annualised Sharpe the best of the effective number of unskilled tries would reach.
    pub luck_benchmark: f64,
    /// Probability the best Sharpe beats the luck benchmark.
    pub deflated: f64,
    /// Probability it beats zero, ignoring the search.
    pub psr_zero: f64,
    pub effective_trials: f64,
    /// Probability of backtest overfitting by CSCV, once enough trials have daily PnL.
    pub pbo: Option<f64>,
    pub pbo_splits: Option<usize>,
    /// Share of CSCV splits whose in-sample winner loses money out of sample.
    pub probability_of_loss: Option<f64>,
    pub assumptions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Everything about one hypothesis.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisView {
    pub hypothesis: Hypothesis,
    pub counts: TrialCounts,
    /// What a draft still needs before it can be sealed.
    pub missing_for_seal: Vec<&'static str>,
    pub over_budget: bool,
    pub trials: Vec<LedgerTrial>,
    pub decisions: Vec<Decision>,
    pub notes: Vec<Note>,
    pub integrity: Option<HypothesisIntegrity>,
}

/// One hypothesis in the list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisCard {
    pub hypothesis: Hypothesis,
    pub counts: TrialCounts,
    pub best_sharpe: Option<f64>,
    pub best_alpha: Option<String>,
    pub over_budget: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerOverview {
    pub hypotheses: Vec<HypothesisCard>,
    /// Your trials run without a hypothesis and not filed yet (campaign trials excluded).
    pub unfiled: u32,
}

/// Which trials to list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrialScope<'a> {
    Hypothesis(&'a str),
    /// Run without a hypothesis, not filed, not from a campaign.
    Unfiled,
}

const UNFILED: &str = "t.hypothesis_id IS NULL AND f.trial_id IS NULL AND t.state <> 'planned'
    AND t.kind = 'selection' AND NOT EXISTS (SELECT 1 FROM trial_campaign c WHERE c.trial_id = t.id)";

fn settings_summary(json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("?").to_string();
    format!(
        "{}·D{}·{} · {} · decay {}",
        text("region"),
        v.get("delay")
            .and_then(serde_json::Value::as_i64)
            .map_or("?".into(), |d| d.to_string()),
        text("universe"),
        text("neutralization"),
        v.get("decay")
            .and_then(serde_json::Value::as_i64)
            .map_or("?".into(), |d| d.to_string()),
    )
}

impl Store {
    /// Trials in a scope, newest first, with their results.
    pub fn ledger_trials(&self, scope: &TrialScope<'_>, limit: u32) -> Result<Vec<LedgerTrial>> {
        let (filter, args): (&str, Vec<String>) = match scope {
            TrialScope::Hypothesis(id) => (
                "(t.hypothesis_id = ?1 OR f.hypothesis_id = ?1)",
                vec![id.to_string()],
            ),
            TrialScope::Unfiled => (UNFILED, Vec::new()),
        };
        let sql = format!(
            "SELECT t.id, t.kind, t.origin, t.state, t.created_at,
                    t.post_unseal = 1 OR (h.unsealed_at IS NOT NULL AND t.created_at >= h.unsealed_at),
                    f.trial_id IS NOT NULL, e.source_text, e.family_hash, t.settings_json, t.alpha_id,
                    COALESCE(m.sharpe, json_extract(t.capsule_json, '$.result.sharpe')),
                    COALESCE(m.fitness, json_extract(t.capsule_json, '$.result.fitness')),
                    COALESCE(m.turnover, json_extract(t.capsule_json, '$.result.turnover')),
                    COALESCE(m.returns, json_extract(t.capsule_json, '$.result.returns')),
                    json_extract(t.capsule_json, '$.label'),
                    t.parent_trial_id
             FROM trial t JOIN expression e ON e.id = t.expression_id
             LEFT JOIN trial_filing f ON f.trial_id = t.id
             LEFT JOIN hypothesis h ON h.id = COALESCE(t.hypothesis_id, f.hypothesis_id)
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             WHERE {filter}
             ORDER BY t.created_at DESC, t.id LIMIT {}",
            limit.clamp(1, 5000)
        );
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args), |r| {
                Ok(LedgerTrial {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    origin: r.get(2)?,
                    state: r.get(3)?,
                    created_at: r.get(4)?,
                    post_unseal: r.get(5)?,
                    filed: r.get(6)?,
                    expression: r.get(7)?,
                    family_hash: r.get(8)?,
                    settings: settings_summary(&r.get::<_, String>(9)?),
                    alpha_id: r.get(10)?,
                    sharpe: r.get(11)?,
                    fitness: r.get(12)?,
                    turnover: r.get(13)?,
                    returns: r.get(14)?,
                    label: r.get(15)?,
                    parent_trial_id: r.get(16)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every hypothesis with its counts and best result, and how many trials wait to be filed.
    pub fn ledger_overview(&self) -> Result<LedgerOverview> {
        let mut cards = Vec::new();
        for h in self.hypotheses()? {
            let counts = self.hypothesis_trial_counts(&h.id)?;
            let best = self
                .ledger_trials(&TrialScope::Hypothesis(&h.id), 5000)?
                .into_iter()
                .filter(|t| t.kind == "selection")
                .filter_map(|t| t.sharpe.map(|s| (s, t.alpha_id)))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            cards.push(HypothesisCard {
                over_budget: h.draft.budget_sims.is_some_and(|b| counts.total > b),
                counts,
                best_sharpe: best.as_ref().map(|b| b.0),
                best_alpha: best.and_then(|b| b.1),
                hypothesis: h,
            });
        }
        let unfiled: u32 = self.read().query_row(
            &format!(
                "SELECT COUNT(*) FROM trial t LEFT JOIN trial_filing f ON f.trial_id = t.id WHERE {UNFILED}"
            ),
            [],
            |r| r.get(0),
        )?;
        Ok(LedgerOverview {
            hypotheses: cards,
            unfiled,
        })
    }

    /// One hypothesis with its trials, decisions, notes and integrity.
    pub fn hypothesis_view(&self, id: &str) -> Result<HypothesisView> {
        let hypothesis = self.hypothesis(id)?;
        let counts = self.hypothesis_trial_counts(id)?;
        let trials = self.ledger_trials(&TrialScope::Hypothesis(id), 5000)?;
        let integrity = self.hypothesis_integrity(&trials, counts.selection)?;
        Ok(HypothesisView {
            missing_for_seal: if hypothesis.sealed_at.is_none() {
                hypothesis.draft.missing_for_seal()
            } else {
                Vec::new()
            },
            over_budget: hypothesis.draft.budget_sims.is_some_and(|b| counts.total > b),
            decisions: self.decisions(id)?,
            notes: self
                .notes_for_hypothesis(id)?
                .into_iter()
                .map(|(id, body, created_at, updated_at)| Note {
                    id,
                    body,
                    created_at,
                    updated_at,
                })
                .collect(),
            hypothesis,
            counts,
            trials,
            integrity,
        })
    }

    /// The deflated Sharpe of the best selection trial against every selection trial of the
    /// hypothesis, by daily PnL when the best one has it; and PBO by CSCV once enough trials do.
    fn hypothesis_integrity(
        &self,
        trials: &[LedgerTrial],
        attempts: u32,
    ) -> Result<Option<HypothesisIntegrity>> {
        let results: Vec<&LedgerTrial> = trials
            .iter()
            .filter(|t| t.kind == "selection" && t.sharpe.is_some_and(f64::is_finite))
            .collect();
        let Some(best) = results.iter().copied().max_by(|a, b| {
            a.sharpe
                .unwrap_or(f64::MIN)
                .total_cmp(&b.sharpe.unwrap_or(f64::MIN))
        }) else {
            return Ok(None);
        };
        let sharpe = best.sharpe.unwrap_or_default();
        let annual: Vec<f64> = results.iter().filter_map(|t| t.sharpe).collect();
        let ids: Vec<String> = results
            .iter()
            .filter_map(|t| t.alpha_id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let with_pnl: Vec<(String, Series)> = self
            .series_many(&ids, "pnl")?
            .into_iter()
            .filter(|(_, s)| s.len() >= MIN_DAYS)
            .collect();
        let pnl: HashMap<&str, &Series> = with_pnl.iter().map(|(id, s)| (id.as_str(), s)).collect();
        let mut assumptions = vec![format!(
            "The search is this hypothesis's {} selection trial(s) with a result{}; diagnostic, probe and \
             confirmation trials do not count.",
            results.len(),
            if attempts as usize > results.len() {
                format!(" ({attempts} reached BRAIN)")
            } else {
                String::new()
            }
        )];
        let own = best.alpha_id.as_deref().and_then(|a| pnl.get(a).copied());
        let (method, d) = match own.and_then(|s| pw_quant::Moments::of(&s.values).map(|m| (s, m))) {
            Some((_, moments)) => {
                let mut daily: Vec<f64> = Vec::new();
                for t in &results {
                    match t.alpha_id.as_deref().and_then(|a| pnl.get(a)) {
                        Some(s) => daily.extend(pw_quant::Moments::of(&s.values).map(|m| m.sharpe())),
                        None => daily.extend(t.sharpe.map(pw_quant::daily_from_annual)),
                    }
                }
                let correlated: Vec<(&[i32], &[f64])> = with_pnl
                    .iter()
                    .take(MAX_CORRELATED_MEMBERS)
                    .map(|(_, s)| (s.days.as_slice(), s.values.as_slice()))
                    .collect();
                let k = correlated.len();
                let matrix =
                    pw_quant::correlation::dated_correlation_matrix(&correlated, Some(CORRELATION_DAYS));
                let independent = results.len().saturating_sub(k);
                let effective =
                    (pw_quant::correlation::effective_trials(&matrix, k) + independent as f64).max(1.0);
                assumptions.push(format!(
                    "Uses the best trial's {} days of daily PnL (skewness {:.2}, kurtosis {:.2}); {effective:.1} \
                     effective independent tries from the correlations of {k} trials' PnL{}.",
                    moments.n,
                    moments.skew,
                    moments.kurtosis,
                    if independent > 0 {
                        format!(", the other {independent} counted as independent (strict)")
                    } else {
                        String::new()
                    }
                ));
                (
                    Method::DailyPnl,
                    pw_quant::deflated_sharpe(&moments, &daily, effective),
                )
            }
            None => {
                assumptions.push(format!(
                    "Daily returns treated as normal over {ASSUMED_IS_DAYS} trading days and every trial as an \
                     independent try, because the best trial's daily PnL is not synced; both make this an \
                     approximation (fetch its PnL for the exact figure)."
                ));
                (
                    Method::AnnualisedSharpe,
                    pw_quant::deflated_from_annual(sharpe, ASSUMED_IS_DAYS, &annual, results.len() as f64),
                )
            }
        };
        let pbo = pbo_of(&with_pnl);
        match &pbo {
            Some(p) => assumptions.push(format!(
                "The probability of backtest overfitting compares {} trials over {} days they all share, in \
                 {} block splits.",
                p.trials,
                p.days,
                p.splits
            )),
            None => assumptions.push(format!(
                "The probability of backtest overfitting needs at least {PBO_MIN_TRIALS} trials with daily PnL \
                 sharing {PBO_MIN_DAYS} days; {} have PnL.",
                with_pnl.len()
            )),
        }
        Ok(Some(HypothesisIntegrity {
            best_trial: best.id.clone(),
            alpha_id: best.alpha_id.clone(),
            expression: best.expression.clone(),
            sharpe,
            method,
            with_results: results.len(),
            attempts,
            luck_benchmark: pw_quant::annual_from_daily(d.benchmark),
            deflated: d.dsr,
            psr_zero: d.psr_zero,
            effective_trials: d.effective_trials,
            pbo: pbo.as_ref().map(|p| p.pbo),
            pbo_splits: pbo.as_ref().map(|p| p.splits),
            probability_of_loss: pbo.as_ref().map(|p| p.loss),
            assumptions,
        }))
    }
}

struct PboResult {
    pbo: f64,
    splits: usize,
    loss: f64,
    trials: usize,
    days: usize,
}

/// CSCV over the trials' PnL on the days they all share (the last four years at most).
fn pbo_of(series: &[(String, Series)]) -> Option<PboResult> {
    if series.len() < PBO_MIN_TRIALS {
        return None;
    }
    let mut chosen: Vec<&Series> = series.iter().map(|(_, s)| s).collect();
    chosen.sort_by(|a, b| {
        let sa = pw_quant::Moments::of(&a.values).map_or(f64::MIN, |m| m.sharpe());
        let sb = pw_quant::Moments::of(&b.values).map_or(f64::MIN, |m| m.sharpe());
        sb.total_cmp(&sa)
    });
    chosen.truncate(PBO_MAX_TRIALS);
    let mut common: BTreeSet<i32> = chosen[0].days.iter().copied().collect();
    for s in &chosen[1..] {
        let days: BTreeSet<i32> = s.days.iter().copied().collect();
        common = common.intersection(&days).copied().collect();
    }
    let days: Vec<i32> = common.into_iter().rev().take(CORRELATION_DAYS).rev().collect();
    if days.len() < PBO_MIN_DAYS {
        return None;
    }
    let aligned: Vec<Vec<f64>> = chosen
        .iter()
        .map(|s| {
            let by_day: HashMap<i32, f64> = s.days.iter().copied().zip(s.values.iter().copied()).collect();
            days.iter()
                .map(|d| by_day.get(d).copied().unwrap_or(f64::NAN))
                .collect()
        })
        .collect();
    let refs: Vec<&[f64]> = aligned.iter().map(Vec::as_slice).collect();
    let p = pw_quant::pbo::cscv(&refs, PBO_BLOCKS).ok()?;
    Some(PboResult {
        pbo: p.pbo,
        splits: p.splits,
        loss: p.probability_of_loss,
        trials: p.trials,
        days: days.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_as_one_line() {
        let s = settings_summary(
            r#"{"region":"USA","delay":1,"universe":"TOP3000","neutralization":"SUBINDUSTRY","decay":4}"#,
        );
        assert_eq!(s, "USA·D1·TOP3000 · SUBINDUSTRY · decay 4");
        assert_eq!(settings_summary("not json"), "?·D?·? · ? · decay ?");
    }
}
