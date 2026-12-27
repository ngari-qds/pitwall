//! Reading the promising unsubmitted alphas that a harvest fetched: regular alphas BRAIN has not
//! submitted, at or above the Sharpe and fitness thresholds, whatever made them. Pitwall's own
//! simulated alphas stay identifiable (`pitwall`: a local trial produced them) and merge here when
//! they pass the same thresholds.

use rusqlite::params;

use crate::{Result, Store};

/// A promising unsubmitted alpha, with what the harvest needs to understand and act on it.
#[derive(Debug, Clone, PartialEq)]
pub struct HarvestRow {
    pub alpha_id: String,
    pub code: String,
    pub region: String,
    pub universe: String,
    pub delay: u8,
    pub neutralization: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    /// A local Pitwall simulation produced it (it has a trial here), so it is one of yours.
    pub pitwall: bool,
}

impl Store {
    /// Regular unsubmitted alphas at or above the in-sample Sharpe and fitness thresholds, best
    /// Sharpe first, at most `limit`. This is the harvest's own view: whatever a fetch or a sync
    /// stored, filtered to the promising ones the user asked to see (never every unsubmitted
    /// alpha). `pitwall` marks the ones a local simulation made.
    pub fn harvested_alphas(&self, min_sharpe: f64, min_fitness: f64, limit: u32) -> Result<Vec<HarvestRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, a.code, upper(COALESCE(a.region, '')), upper(COALESCE(a.universe, '')),
                    a.delay, a.neutralization, m.sharpe, m.fitness, m.turnover, m.returns,
                    EXISTS (SELECT 1 FROM trial t WHERE t.alpha_id = a.alpha_id)
             FROM alpha a
             JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             WHERE upper(COALESCE(a.status, 'UNSUBMITTED')) = 'UNSUBMITTED'
               AND a.date_submitted IS NULL
               AND a.delay BETWEEN 0 AND 255
               AND upper(COALESCE(a.type, 'REGULAR')) = 'REGULAR'
               AND a.code IS NOT NULL AND a.code != ''
               AND m.sharpe IS NOT NULL AND m.sharpe >= ?1
               AND m.fitness IS NOT NULL AND m.fitness >= ?2
             ORDER BY m.sharpe DESC, a.alpha_id
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![min_sharpe, min_fitness, limit], |r| {
                Ok(HarvestRow {
                    alpha_id: r.get(0)?,
                    code: r.get(1)?,
                    region: r.get(2)?,
                    universe: r.get(3)?,
                    delay: r.get(4)?,
                    neutralization: r.get(5)?,
                    sharpe: r.get(6)?,
                    fitness: r.get(7)?,
                    turnover: r.get(8)?,
                    returns: r.get(9)?,
                    pitwall: r.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
