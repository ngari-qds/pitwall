//! Integrity statistics over the warehouse: how much of an alpha's Sharpe survives the search that
//! produced it, and which of your alphas it duplicates.
//!
//! Two methods, chosen per alpha and stated in the result:
//!
//! * **Daily PnL** (exact): the alpha's own daily PnL gives the observation count, skewness and
//!   kurtosis; family members with daily PnL contribute their daily Sharpe, and the correlations
//!   between them give the effective number of independent trials.
//! * **Annualised Sharpe** (approximate): before PnL is synced, BRAIN's annualised IS Sharpe ratios
//!   with normal returns over [`ASSUMED_IS_DAYS`], and every family member counted as independent.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::series::{Series, day_number};
use crate::{Result, Store, StoreError};

/// In-sample length assumed while daily PnL is not synced: five years of trading days.
pub const ASSUMED_IS_DAYS: usize = 1260;
/// Self-correlation window: the last four years of shared trading days, as BRAIN uses.
pub const CORRELATION_DAYS: usize = 4 * 252;
/// Family members whose correlations are computed for the effective trial count. Beyond this the
/// remainder count as independent (strict), and the result says so.
pub const MAX_CORRELATED_MEMBERS: usize = 400;
/// The series name holding daily PnL (see `pw_sync::pnl`).
const PNL: &str = "pnl";
/// Fewer daily observations than this are not a basis for moments.
const MIN_DAYS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    DailyPnl,
    AnnualisedSharpe,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyIntegrity {
    pub alpha_id: String,
    pub family_hash: String,
    pub method: Method,
    /// Alphas in the warehouse with the same expression structure (any fields, any constants).
    pub family_size: usize,
    /// Family members whose daily PnL is synced.
    pub family_with_pnl: usize,
    /// 1 is the best in-sample Sharpe in the family.
    pub rank: usize,
    /// Annualised in-sample Sharpe.
    pub sharpe: f64,
    pub family_best: f64,
    /// Annualised Sharpe the best of the family's effective number of unskilled tries would reach.
    pub luck_benchmark: f64,
    /// Probability the Sharpe beats the luck benchmark: the deflated Sharpe ratio.
    pub deflated: f64,
    /// Probability the Sharpe beats zero, ignoring the search (what most tools show).
    pub psr_zero: f64,
    pub observations: usize,
    pub effective_trials: f64,
    pub skew: f64,
    pub kurtosis: f64,
    /// Plain-language statements of every assumption behind the numbers.
    pub assumptions: Vec<String>,
}

/// Another of your alphas and how closely its daily PnL tracks this one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Correlated {
    pub alpha_id: String,
    pub rho: f64,
    pub observations: usize,
    pub sharpe: Option<f64>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CorrelationScope {
    /// Every alpha in the same region (the default).
    #[default]
    SameRegion,
    /// Only alphas you have submitted (status ACTIVE), as BRAIN's self-correlation check does.
    Submitted,
    /// Every alpha with daily PnL.
    All,
    /// Only SuperAlphas you have submitted: what a new SuperAlpha competes with (it naturally
    /// tracks the regular alphas it combines).
    SubmittedSuper,
}

fn daily_sharpe(s: &Series) -> Option<f64> {
    pw_quant::Moments::of(&s.values).map(|m| m.sharpe())
}

impl Store {
    /// The deflated Sharpe of `alpha_id` against its expression family, by daily PnL when synced and
    /// by annualised Sharpe otherwise. `None` when the alpha has no in-sample Sharpe or no parsed code.
    pub fn family_integrity(&self, alpha_id: &str, assumed_days: usize) -> Result<Option<FamilyIntegrity>> {
        let row: Option<(Option<String>, Option<f64>)> = self
            .read()
            .query_row(
                "SELECT a.family_hash, m.sharpe FROM alpha a
                 LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
                 WHERE a.alpha_id = ?1",
                [alpha_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (family, sharpe) = row.ok_or_else(|| StoreError::NotFound(format!("alpha {alpha_id}")))?;
        let (Some(family), Some(sharpe)) = (family, sharpe) else {
            return Ok(None);
        };
        let members = self.family_members(&family)?;
        let annual: Vec<f64> = members.iter().filter_map(|(_, s)| *s).collect();
        let n = annual.len().max(1);
        let rank = 1 + annual.iter().filter(|s| **s > sharpe).count();
        let best = annual.iter().copied().fold(sharpe, f64::max);
        let family_note =
            "The family is every alpha you own with the same expression structure, whatever its fields \
                           and constants, including alphas made outside Pitwall once synced."
                .to_string();

        let own = self.series(alpha_id, PNL)?.filter(|s| s.len() >= MIN_DAYS);
        let Some(own) = own else {
            // Approximate: annualised Sharpe, normal returns, every member independent.
            let d = pw_quant::deflated_from_annual(sharpe, assumed_days, &annual, n as f64);
            let mut assumptions = vec![
                format!(
                    "Daily returns are treated as normal over {assumed_days} trading days, because this alpha's \
                     daily PnL is not synced yet. Fat tails and negative skew lower the true figure; run a PnL \
                     sync for the exact value."
                ),
                format!(
                    "All {n} alphas in the family count as independent tries. Variants are usually correlated, \
                     so the true number is smaller and this errs on the strict side."
                ),
                family_note,
            ];
            if n < 2 {
                assumptions.push(
                    "This is the only alpha in its family, so there is no search to deflate for.".into(),
                );
            }
            return Ok(Some(FamilyIntegrity {
                alpha_id: alpha_id.to_string(),
                family_hash: family,
                method: Method::AnnualisedSharpe,
                family_size: n,
                family_with_pnl: 0,
                rank,
                sharpe,
                family_best: best,
                luck_benchmark: pw_quant::annual_from_daily(d.benchmark),
                deflated: d.dsr,
                psr_zero: d.psr_zero,
                observations: assumed_days,
                effective_trials: d.effective_trials,
                skew: 0.0,
                kurtosis: 3.0,
                assumptions,
            }));
        };

        // Exact: the alpha's own daily PnL; members' daily Sharpe where synced; effective trials from
        // the correlations of members with PnL (members without PnL count as independent).
        let moments = pw_quant::Moments::of(&own.values)
            .ok_or_else(|| StoreError::Invalid("daily PnL without variation".into()))?;
        let ids: Vec<String> = members.iter().map(|(id, _)| id.clone()).collect();
        let with_pnl: Vec<(String, Series)> = self
            .series_many(&ids, PNL)?
            .into_iter()
            .filter(|(_, s)| s.len() >= MIN_DAYS)
            .collect();
        let pnl_ids: std::collections::HashSet<&str> = with_pnl.iter().map(|(id, _)| id.as_str()).collect();
        let mut family_daily: Vec<f64> = with_pnl.iter().filter_map(|(_, s)| daily_sharpe(s)).collect();
        family_daily.extend(
            members
                .iter()
                .filter(|(id, _)| !pnl_ids.contains(id.as_str()))
                .filter_map(|(_, s)| s.map(pw_quant::daily_from_annual)),
        );
        let correlated: Vec<(&[i32], &[f64])> = with_pnl
            .iter()
            .take(MAX_CORRELATED_MEMBERS)
            .map(|(_, s)| (s.days.as_slice(), s.values.as_slice()))
            .collect();
        let k = correlated.len();
        let matrix = pw_quant::correlation::dated_correlation_matrix(&correlated, Some(CORRELATION_DAYS));
        let independent = members.len().saturating_sub(k);
        let effective = (pw_quant::correlation::effective_trials(&matrix, k) + independent as f64).max(1.0);
        let d = pw_quant::deflated_sharpe(&moments, &family_daily, effective);

        let mut assumptions = vec![
            format!(
                "Uses this alpha's {} days of daily PnL: skewness {:.2}, kurtosis {:.2} (a normal distribution has 0 and 3).",
                moments.n, moments.skew, moments.kurtosis
            ),
            format!(
                "Effective number of independent tries: {effective:.1} out of {} family members, from the correlations \
                 of daily PnL over the last {} shared days.",
                members.len(),
                CORRELATION_DAYS
            ),
        ];
        if independent > 0 {
            assumptions.push(format!(
                "{independent} family members without synced PnL{} count as independent tries (strict).",
                if with_pnl.len() > MAX_CORRELATED_MEMBERS {
                    format!(
                        ", including {} beyond the {MAX_CORRELATED_MEMBERS} compared,",
                        with_pnl.len() - MAX_CORRELATED_MEMBERS
                    )
                } else {
                    String::new()
                }
            ));
        }
        assumptions.push(family_note);
        Ok(Some(FamilyIntegrity {
            alpha_id: alpha_id.to_string(),
            family_hash: family,
            method: Method::DailyPnl,
            family_size: members.len().max(1),
            family_with_pnl: with_pnl.len(),
            rank,
            sharpe,
            family_best: best,
            luck_benchmark: pw_quant::annual_from_daily(d.benchmark),
            deflated: d.dsr,
            psr_zero: d.psr_zero,
            observations: moments.n,
            effective_trials: effective,
            skew: moments.skew,
            kurtosis: moments.kurtosis,
            assumptions,
        }))
    }

    /// `(alpha_id, IS Sharpe)` of every alpha in a family.
    pub fn family_members(&self, family_hash: &str) -> Result<Vec<(String, Option<f64>)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, m.sharpe FROM alpha a
             LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             WHERE a.family_hash = ?1 ORDER BY a.alpha_id",
        )?;
        let rows = stmt
            .query_map([family_hash], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Local self-correlation (roadmap 2.6): Pearson correlation of daily PnL over the last four years
    /// shared with each other alpha in `scope`, strongest first, at most `top`. Results are also stored
    /// (method `local_4y`). `None` when this alpha's daily PnL is not synced.
    ///
    /// Series are streamed one at a time, so memory stays flat however many alphas there are.
    pub fn local_correlations(
        &self,
        alpha_id: &str,
        scope: CorrelationScope,
        top: usize,
    ) -> Result<Option<Vec<Correlated>>> {
        let Some(own) = self.series(alpha_id, PNL)? else {
            return Ok(None);
        };
        let region: Option<String> = self
            .read()
            .query_row("SELECT region FROM alpha WHERE alpha_id = ?1", [alpha_id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten();
        let filter = match scope {
            CorrelationScope::SameRegion => "AND a.region IS ?2",
            CorrelationScope::Submitted => "AND a.status = 'ACTIVE' AND ?2 = ?2",
            CorrelationScope::All => "AND ?2 = ?2",
            CorrelationScope::SubmittedSuper => "AND a.status = 'ACTIVE' AND a.type = 'SUPER' AND ?2 = ?2",
        };
        let mut found = Vec::new();
        {
            let conn = self.read();
            let mut stmt = conn.prepare(&format!(
                "SELECT s.alpha_id, s.days, s.data, m.sharpe, a.status FROM alpha_series s
                 JOIN alpha a ON a.alpha_id = s.alpha_id
                 LEFT JOIN alpha_metric m ON m.alpha_id = s.alpha_id AND m.period = 'is'
                 WHERE s.name = 'pnl' AND s.alpha_id <> ?1 {filter}"
            ))?;
            let mut rows = stmt.query(params![alpha_id, region])?;
            while let Some(r) = rows.next()? {
                let other: String = r.get(0)?;
                let days: Vec<u8> = r.get(1)?;
                let data: Vec<u8> = r.get(2)?;
                let series = crate::series::decode_blobs(&days, &data)?;
                if let Some(c) = pw_quant::correlation::dated_pearson(
                    &own.days,
                    &own.values,
                    &series.days,
                    &series.values,
                    Some(CORRELATION_DAYS),
                ) {
                    found.push(Correlated {
                        alpha_id: other,
                        rho: c.rho,
                        observations: c.observations,
                        sharpe: r.get(3)?,
                        status: r.get(4)?,
                    });
                }
            }
        }
        found.sort_by(|a, b| {
            b.rho
                .abs()
                .total_cmp(&a.rho.abs())
                .then_with(|| a.alpha_id.cmp(&b.alpha_id))
        });
        let window_end = own.days.last().map(|d| crate::series::date_string(*d));
        for c in found.iter().take(top) {
            self.put_correlation(
                alpha_id,
                &c.alpha_id,
                crate::alphas::CorrelationMethod::Local4y,
                c.rho,
                window_end.as_deref(),
            )?;
        }
        found.truncate(top);
        Ok(Some(found))
    }
}

/// Day number of an ISO date, re-exported for callers that build series.
pub fn day(date: &str) -> Option<i32> {
    day_number(date)
}
