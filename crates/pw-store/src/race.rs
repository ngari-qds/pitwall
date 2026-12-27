//! Race Control (roadmap Phase 4): simulations you start yourself, and the submit flow's record.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store, StoreError, from_json, now_ms, to_json};

/// A simulation you started from the Workbench (origin `human`), with its result once known.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualTrial {
    pub id: String,
    /// `REGULAR` or `SUPER` (a SuperAlpha's identity hash starts with `super:`).
    pub kind: String,
    /// The expression, or a SuperAlpha's `selection: …` and `combo: …` lines.
    pub expression: String,
    pub canonical_hash: String,
    pub settings: Value,
    pub state: String,
    pub alpha_id: Option<String>,
    pub error: Option<Value>,
    /// What you called it, if anything.
    pub label: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub margin: Option<f64>,
    /// The alpha's status on BRAIN (UNSUBMITTED, ACTIVE…), once mirrored.
    pub status: Option<String>,
    /// Where it came from: `workbench`, `invent`, `templates`, `superalpha`, `campaign`, `checks`
    /// (robustness and settings experiments) or `import`.
    #[serde(default)]
    pub source: String,
    /// The campaign that ran it, for a campaign's simulation.
    #[serde(default)]
    pub campaign: Option<String>,
    /// The hypothesis it is filed under, if any.
    #[serde(default)]
    pub hypothesis: Option<String>,
}

/// Where a simulation came from, as the Queue's tabs group them.
const SOURCE_SQL: &str = "CASE
    WHEN tc.campaign_id IS NOT NULL THEN 'campaign'
    WHEN e.canonical_hash LIKE 'super:%' THEN 'superalpha'
    WHEN t.origin = 'import' THEN 'import'
    WHEN t.origin = 'advisor' OR t.kind <> 'selection' THEN 'checks'
    WHEN json_extract(t.capsule_json, '$.label') LIKE 'invent ·%' THEN 'invent'
    WHEN json_extract(t.capsule_json, '$.label') LIKE 'template ·%' THEN 'templates'
    ELSE 'workbench' END";

/// Counts of simulations by where they came from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCount {
    pub source: String,
    /// Waiting or with BRAIN now.
    pub active: u32,
    pub done: u32,
    pub failed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulationProcess {
    pub id: String,
    pub source: String,
    pub experiment_id: Option<String>,
    pub campaign_id: Option<String>,
    pub campaign: Option<String>,
    pub label: Option<String>,
    pub scope: Option<String>,
    pub updated_at: i64,
    pub created_at: i64,
    pub process_paused: bool,
    pub process_stopped: bool,
    pub waiting: u32,
    pub running: u32,
    pub done: u32,
    pub failed: u32,
    pub cancelled: u32,
}

/// One step of the submit flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewStep {
    /// BRAIN's submission checks (`/check`).
    Checks,
    /// Self-correlation against your submitted alphas.
    SelfCorrelation,
    /// Production correlation (consultants).
    ProdCorrelation,
    /// Merged performance before and after adding the alpha.
    Merged,
}

impl ReviewStep {
    fn columns(self) -> (&'static str, &'static str) {
        match self {
            ReviewStep::Checks => ("checks_json", "checks_at"),
            ReviewStep::SelfCorrelation => ("self_json", "self_at"),
            ReviewStep::ProdCorrelation => ("prod_json", "prod_at"),
            ReviewStep::Merged => ("merged_json", "merged_at"),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "checks" | "check" => ReviewStep::Checks,
            "selfCorrelation" | "self" => ReviewStep::SelfCorrelation,
            "prodCorrelation" | "prod" => ReviewStep::ProdCorrelation,
            "merged" => ReviewStep::Merged,
            _ => return None,
        })
    }
}

/// What has been fetched for an alpha's submission, and when.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRecord {
    pub alpha_id: String,
    pub checks: Option<Value>,
    pub checks_at: Option<i64>,
    pub self_correlation: Option<Value>,
    pub self_at: Option<i64>,
    pub prod_correlation: Option<Value>,
    pub prod_at: Option<i64>,
    pub merged: Option<Value>,
    pub merged_at: Option<i64>,
    pub submitted_at: Option<i64>,
    pub submit_result: Option<String>,
}

impl Store {
    /// A compact progress row per submitted batch or campaign, independent of result pagination.
    pub fn simulation_processes(&self) -> Result<Vec<SimulationProcess>> {
        let conn = self.read();
        let mut statement = conn.prepare(&format!(
            "WITH history AS (
                SELECT {SOURCE_SQL} AS source, tc.campaign_id, tc.campaign_name,
                       json_extract(t.capsule_json, '$.experimentId') AS experiment_id,
                       json_extract(t.capsule_json, '$.label') AS label, t.state, t.updated_at, t.created_at,
                       json_extract(t.settings_json, '$.region') || ' D' || json_extract(t.settings_json, '$.delay')
                           || ' · ' || json_extract(t.settings_json, '$.universe') AS scope,
                       COALESCE(c.status = 'paused', 0) OR pause.key IS NOT NULL AS paused,
                       COALESCE(c.status = 'stopped', 0) OR COALESCE(pause.value = 'stopped', 0) AS stopped
                FROM trial t
                JOIN expression e ON e.id = t.expression_id
                LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                LEFT JOIN campaign c ON c.id = tc.campaign_id
                LEFT JOIN meta pause ON pause.key = 'queue.pause.' || json_extract(t.capsule_json, '$.experimentId')
                WHERE t.state IN ('planned', 'queued', 'running') OR tc.campaign_id IS NOT NULL
                    OR json_extract(t.capsule_json, '$.experimentId') IS NOT NULL
               ), processes AS (
               SELECT history.*, COALESCE('campaign:' || campaign_id, 'batch:' || experiment_id, 'source:' || source) AS process_id
               FROM history
               )
               SELECT process_id, MIN(source), MIN(experiment_id), MIN(campaign_id), MIN(campaign_name), MIN(label),
                      MAX(paused), SUM(state IN ('planned', 'queued')), SUM(state = 'running'),
                      SUM(state = 'done'), SUM(state = 'failed'), SUM(state = 'cancelled'),
                      CASE WHEN COUNT(DISTINCT scope) > 1 THEN 'Cross-scope' ELSE MIN(scope) END, MAX(updated_at), MAX(stopped), MIN(created_at)
               FROM processes
               WHERE NOT EXISTS (SELECT 1 FROM meta WHERE key = 'queue.dismiss.' || process_id)
               GROUP BY 1 ORDER BY (SUM(state IN ('planned', 'queued', 'running')) > 0) DESC, MAX(updated_at) DESC, 1"
        ))?;
        let rows = statement.query_map([], |row| Ok(SimulationProcess {
            id: row.get(0)?,
            source: row.get(1)?,
            experiment_id: row.get(2)?,
            campaign_id: row.get(3)?,
            campaign: row.get(4)?,
            label: row.get(5)?,
            process_paused: row.get(6)?,
            waiting: row.get(7)?,
            running: row.get(8)?,
            done: row.get(9)?,
            failed: row.get(10)?,
            cancelled: row.get(11)?,
            scope: row.get(12)?,
            updated_at: row.get(13)?,
            process_stopped: row.get(14)?,
            created_at: row.get(15)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Dismisses a settled job card while leaving its alpha and experiment history intact.
    pub fn dismiss_simulation_process(&self, id: &str) -> Result<()> {
        let process = self.simulation_processes()?.into_iter().find(|process| process.id == id)
            .ok_or_else(|| StoreError::Invalid("Simulation process does not exist".into()))?;
        if process.waiting != 0 || process.running != 0 {
            return Err(StoreError::Refused("Stop or finish the process before deleting its card".into()));
        }
        self.set_meta(&format!("queue.dismiss.{id}"), "1")
    }

    pub fn cancel_simulation_process_waiting(&self, experiment_id: &str) -> Result<usize> {
        let ids = {
            let conn = self.read();
            let mut statement = conn.prepare(
                "SELECT id FROM trial WHERE state = 'queued'
                    AND json_extract(capsule_json, '$.experimentId') = ?1",
            )?;
            let rows = statement.query_map([experiment_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        if ids.is_empty() { return Ok(0); }
        self.cancel_queued(None, &ids)
    }

    /// Your Workbench simulations, newest first.
    pub fn manual_trials(&self, limit: u32) -> Result<Vec<ManualTrial>> {
        self.manual_trials_for_label(None, limit)
    }

    pub fn manual_trials_for_label(&self, label: Option<&str>, limit: u32) -> Result<Vec<ManualTrial>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT t.id, e.source_text, e.canonical_hash, t.settings_json, t.state, t.alpha_id, t.error_json,
                    json_extract(t.capsule_json, '$.label'), t.created_at, t.updated_at,
                    m.sharpe, m.fitness, m.turnover, m.returns, m.drawdown, m.margin, a.status
             FROM trial t JOIN expression e ON e.id = t.expression_id
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             LEFT JOIN alpha a ON a.alpha_id = t.alpha_id
             WHERE t.origin = 'human' AND (?2 IS NULL OR json_extract(t.capsule_json, '$.label') = ?2)
             ORDER BY t.created_at DESC, t.id LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit, label], |r| {
                Ok((
                    ManualTrial {
                        id: r.get(0)?,
                        kind: if r.get::<_, String>(2)?.starts_with("super:") {
                            "SUPER".into()
                        } else {
                            "REGULAR".into()
                        },
                        expression: r.get(1)?,
                        canonical_hash: r.get(2)?,
                        settings: Value::Null,
                        state: r.get(4)?,
                        alpha_id: r.get(5)?,
                        error: None,
                        label: r.get(7)?,
                        created_at: r.get(8)?,
                        updated_at: r.get(9)?,
                        sharpe: r.get(10)?,
                        fitness: r.get(11)?,
                        turnover: r.get(12)?,
                        returns: r.get(13)?,
                        drawdown: r.get(14)?,
                        margin: r.get(15)?,
                        status: r.get(16)?,
                        source: "workbench".into(),
                        campaign: None,
                        hypothesis: None,
                    },
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut t, settings, error)| {
                t.settings = from_json(&settings)?;
                t.error = error.map(|e| from_json(&e)).transpose()?;
                Ok(t)
            })
            .collect()
    }

    /// Where a simulation came from (the Queue's tabs: `workbench`, `invent`, `templates`,
    /// `superalpha`, `campaign`, `checks`, `import`) and, for a campaign's, the campaign's name.
    pub fn trial_source(&self, trial_id: &str) -> Result<(String, Option<String>)> {
        Ok(self.read().query_row(
            &format!(
                "SELECT {SOURCE_SQL}, tc.campaign_name
                 FROM trial t JOIN expression e ON e.id = t.expression_id
                 LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                 WHERE t.id = ?1"
            ),
            [trial_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Simulations for the Queue: only those waiting or with BRAIN (`active`), or the recent ones
    /// from one source (`workbench`, `invent`, `templates`, `superalpha`, `campaign`, `checks`,
    /// `import`), newest first.
    pub fn queue_trials(&self, source: Option<&str>, active: bool, limit: u32) -> Result<Vec<ManualTrial>> {
        self.queue_trial_page(source, active, None, 0, limit)
    }

    /// Persisted outcomes for exactly one Queue job, with completed results first.
    pub fn queue_process_results(&self, id: &str, offset: u32, limit: u32) -> Result<Vec<ManualTrial>> {
        self.queue_trial_page(None, id.starts_with("source:"), Some(id), offset, limit)
    }

    fn queue_trial_page(&self, source: Option<&str>, active: bool, process: Option<&str>, offset: u32, limit: u32) -> Result<Vec<ManualTrial>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT * FROM (SELECT body.*, MAX(CASE WHEN state='done' THEN abs(sharpe) END) OVER () AS peak_sharpe FROM (
               SELECT t.id, e.source_text, e.canonical_hash, t.settings_json, t.state, t.alpha_id, t.error_json,
                      json_extract(t.capsule_json, '$.label'), t.created_at, t.updated_at,
                      m.sharpe, m.fitness, m.turnover, m.returns, m.drawdown, m.margin, a.status,
                      {SOURCE_SQL} AS source, tc.campaign_name, h.title,
                      COALESCE('campaign:' || tc.campaign_id, 'batch:' || json_extract(t.capsule_json, '$.experimentId'), 'source:' || ({SOURCE_SQL})) AS process_id
               FROM trial t JOIN expression e ON e.id = t.expression_id
               LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
               LEFT JOIN alpha a ON a.alpha_id = t.alpha_id
               LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
               LEFT JOIN hypothesis h ON h.id = t.hypothesis_id
               WHERE (?2 = 0 OR t.state IN ('planned', 'queued', 'running'))
                 AND (?4 IS NOT NULL OR t.id NOT IN (SELECT trial_id FROM trial_dismissed))
             ) AS body
             WHERE (?1 IS NULL OR source = ?1)
               AND (?4 IS NULL OR (process_id = ?4 AND NOT EXISTS (SELECT 1 FROM meta WHERE key = 'queue.dismiss.' || ?4)))
             )
             ORDER BY CASE WHEN ?4 IS NOT NULL THEN CASE WHEN state = 'done' AND sharpe IS NOT NULL THEN 0 WHEN state = 'done' THEN 1 ELSE 2 END END,
                      CASE WHEN ?4 IS NOT NULL AND state = 'done' THEN CAST((peak_sharpe - abs(sharpe)) * 10 + 0.000000001 AS INTEGER) END,
                      CASE WHEN ?4 IS NOT NULL AND state = 'done' THEN abs(fitness) END DESC NULLS LAST,
                      CASE WHEN ?4 IS NOT NULL AND state = 'done' THEN turnover END ASC NULLS LAST,
                      CASE WHEN ?4 IS NOT NULL AND state = 'done' THEN abs(sharpe) END DESC, created_at DESC, id LIMIT ?3 OFFSET ?5"
        ))?;
        let rows = stmt
            .query_map(params![source, i64::from(active), limit, process, offset], |r| {
                Ok((
                    ManualTrial {
                        id: r.get(0)?,
                        kind: if r.get::<_, String>(2)?.starts_with("super:") {
                            "SUPER".into()
                        } else {
                            "REGULAR".into()
                        },
                        expression: r.get(1)?,
                        canonical_hash: r.get(2)?,
                        settings: Value::Null,
                        state: r.get(4)?,
                        alpha_id: r.get(5)?,
                        error: None,
                        label: r.get(7)?,
                        created_at: r.get(8)?,
                        updated_at: r.get(9)?,
                        sharpe: r.get(10)?,
                        fitness: r.get(11)?,
                        turnover: r.get(12)?,
                        returns: r.get(13)?,
                        drawdown: r.get(14)?,
                        margin: r.get(15)?,
                        status: r.get(16)?,
                        source: r.get(17)?,
                        campaign: r.get(18)?,
                        hypothesis: r.get(19)?,
                    },
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut t, settings, error)| {
                t.settings = from_json(&settings)?;
                t.error = error.map(|e| from_json(&e)).transpose()?;
                Ok(t)
            })
            .collect()
    }

    /// How many simulations each source has waiting or with BRAIN, done and failed.
    pub fn queue_sources(&self) -> Result<Vec<SourceCount>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT source, SUM(state IN ('planned', 'queued', 'running')), SUM(state = 'done'), SUM(state = 'failed')
             FROM (SELECT {SOURCE_SQL} AS source, t.state AS state
                   FROM trial t JOIN expression e ON e.id = t.expression_id
                   LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                   WHERE t.id NOT IN (SELECT trial_id FROM trial_dismissed))
             GROUP BY source ORDER BY source"
        ))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SourceCount {
                    source: r.get(0)?,
                    active: r.get::<_, i64>(1)? as u32,
                    done: r.get::<_, i64>(2)? as u32,
                    failed: r.get::<_, i64>(3)? as u32,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// A finished result shows no potential: it is terminal (not still waiting or running), it does
    /// not clear the bars (Sharpe ≥ 1.25, fitness ≥ 1, turnover 1–70%, a drawdown below its returns),
    /// and it is not a live alpha. These are what a cleanup removes from the Queue's view. Joins
    /// `trial t`, `alpha_metric m` (period 'is') and `alpha a` are assumed.
    const NO_POTENTIAL: &str = "t.state NOT IN ('planned', 'queued', 'running')
        AND NOT (
            COALESCE(
                m.sharpe >= 1.25 AND m.fitness >= 1.0 AND m.turnover BETWEEN 0.01 AND 0.7
                AND m.returns IS NOT NULL AND m.drawdown IS NOT NULL AND abs(m.drawdown) < m.returns,
                0)
            OR a.status IS 'ACTIVE')";

    /// How many finished no-potential results a cleanup would clear (of a source, or of all), not
    /// counting ones already dismissed.
    pub fn no_potential_count(&self, source: Option<&str>) -> Result<u32> {
        let conn = self.read();
        let n: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM trial t
                   JOIN expression e ON e.id = t.expression_id
                   LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
                   LEFT JOIN alpha a ON a.alpha_id = t.alpha_id
                   LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                 WHERE {no_potential}
                   AND t.id NOT IN (SELECT trial_id FROM trial_dismissed)
                   AND (?1 IS NULL OR ({source_sql}) = ?1)",
                no_potential = Self::NO_POTENTIAL,
                source_sql = SOURCE_SQL,
            ),
            params![source],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u32)
    }

    /// Clears from the Queue's view every finished no-potential result — of one source, or of all —
    /// by recording its id in `trial_dismissed`. The trial ledger itself is untouched (it is
    /// append-only): a result still waiting or running, one that clears the bars, and a live alpha
    /// are all kept. Returns how many were newly dismissed.
    pub fn dismiss_no_potential(&self, source: Option<&str>) -> Result<usize> {
        let conn = self.conn();
        let n = conn.execute(
            &format!(
                "INSERT OR IGNORE INTO trial_dismissed (trial_id, at)
                 SELECT t.id, ?2 FROM trial t
                   JOIN expression e ON e.id = t.expression_id
                   LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
                   LEFT JOIN alpha a ON a.alpha_id = t.alpha_id
                   LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                 WHERE {no_potential}
                   AND (?1 IS NULL OR ({source_sql}) = ?1)",
                no_potential = Self::NO_POTENTIAL,
                source_sql = SOURCE_SQL,
            ),
            params![source, now_ms()],
        )?;
        Ok(n)
    }

    /// Brings back every result a cleanup cleared from view. Returns how many.
    pub fn restore_dismissed(&self) -> Result<usize> {
        Ok(self.conn().execute("DELETE FROM trial_dismissed", [])?)
    }

    /// Cancels a queued trial's job when it has not reached BRAIN yet.
    /// Cancels, in one go, simulations not yet sent to BRAIN: the listed ones, or else every one
    /// from a source (`workbench`, `invent`, `templates`, `superalpha`, `campaign`, `checks`), or
    /// else every one except the campaigns' (those are paused or stopped with their campaign). A
    /// batch sent as one multi-simulation is cancelled whole. Nothing with BRAIN is touched.
    /// Returns how many simulations were cancelled.
    pub fn cancel_queued(&self, source: Option<&str>, trial_ids: &[String]) -> Result<usize> {
        let wanted: std::collections::HashSet<String> = if trial_ids.is_empty() {
            let conn = self.read();
            let mut stmt = conn.prepare(&format!(
                "SELECT id FROM (
                   SELECT t.id AS id, {SOURCE_SQL} AS source
                   FROM trial t JOIN expression e ON e.id = t.expression_id
                   LEFT JOIN trial_campaign tc ON tc.trial_id = t.id
                   WHERE t.state IN ('planned', 'queued')
                 ) WHERE (?1 IS NULL AND source <> 'campaign') OR source = ?1"
            ))?;
            stmt.query_map([source], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        } else {
            trial_ids.iter().cloned().collect()
        };
        if wanted.is_empty() {
            return Ok(0);
        }
        let jobs: Vec<(String, String)> = {
            let conn = self.read();
            let mut stmt = conn
                .prepare("SELECT id, trial_ids_json FROM queue_job WHERE state IN ('queued', 'orphaned')")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut cancelled = 0;
        for (job, ids) in jobs {
            let ids: Vec<String> = from_json(&ids)?;
            if !ids.iter().any(|t| wanted.contains(t)) {
                continue;
            }
            match self.cancel_job(&job) {
                Ok(()) => cancelled += ids.len(),
                // Sent meanwhile: it is BRAIN's now.
                Err(StoreError::Refused(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(cancelled)
    }

    pub fn cancel_manual_trial(&self, trial_id: &str) -> Result<()> {
        let job: Option<String> = self
            .read()
            .query_row(
                "SELECT j.id FROM queue_job j, json_each(j.trial_ids_json) t
                 WHERE t.value = ?1 AND j.state IN ('queued', 'orphaned') LIMIT 1",
                [trial_id],
                |r| r.get(0),
            )
            .optional()?;
        match job {
            Some(j) => self.cancel_job(&j),
            None => Err(StoreError::Refused(
                "only a simulation that has not been sent to BRAIN can be cancelled".into(),
            )),
        }
    }

    pub fn review_record(&self, alpha_id: &str) -> Result<ReviewRecord> {
        let row = self
            .read()
            .query_row(
                "SELECT checks_json, checks_at, self_json, self_at, prod_json, prod_at, merged_json, merged_at,
                        submitted_at, submit_result
                 FROM submission_review WHERE alpha_id = ?1",
                [alpha_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<i64>>(7)?,
                        r.get::<_, Option<i64>>(8)?,
                        r.get::<_, Option<String>>(9)?,
                    ))
                },
            )
            .optional()?;
        let parse = |s: Option<String>| s.map(|s| from_json::<Value>(&s)).transpose();
        Ok(match row {
            None => ReviewRecord {
                alpha_id: alpha_id.into(),
                ..ReviewRecord::default()
            },
            Some((c, ca, sj, sa, pj, pa, mj, ma, sub, res)) => ReviewRecord {
                alpha_id: alpha_id.into(),
                checks: parse(c)?,
                checks_at: ca,
                self_correlation: parse(sj)?,
                self_at: sa,
                prod_correlation: parse(pj)?,
                prod_at: pa,
                merged: parse(mj)?,
                merged_at: ma,
                submitted_at: sub,
                submit_result: res,
            },
        })
    }

    /// Records one fetched step of the submit flow.
    pub fn save_review_step(&self, alpha_id: &str, step: ReviewStep, value: &Value) -> Result<()> {
        let (col, at) = step.columns();
        let now = now_ms();
        self.conn().execute(
            &format!(
                "INSERT INTO submission_review (alpha_id, {col}, {at}, updated_at) VALUES (?1, ?2, ?3, ?3)
                 ON CONFLICT (alpha_id) DO UPDATE SET {col} = excluded.{col}, {at} = excluded.{at},
                    updated_at = excluded.updated_at"
            ),
            params![alpha_id, to_json(value)?, now],
        )?;
        Ok(())
    }

    pub fn mark_submitted(&self, alpha_id: &str, result: &str) -> Result<()> {
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO submission_review (alpha_id, submitted_at, submit_result, updated_at) VALUES (?1, ?2, ?3, ?2)
             ON CONFLICT (alpha_id) DO UPDATE SET submitted_at = excluded.submitted_at,
                submit_result = excluded.submit_result, updated_at = excluded.updated_at",
            params![alpha_id, now, result],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{NewExpression, NewTrial, Origin, TrialKind};

    /// Records a trial for `code` in `state`; when `alpha` is given, attaches an alpha of that
    /// status (and, if present, its in-sample metrics as sharpe/fitness/turnover/returns/drawdown).
    #[allow(clippy::type_complexity)]
    fn seed(
        store: &Store,
        code: &str,
        state: &str,
        alpha: Option<(&str, &str, Option<(f64, f64, f64, f64, f64)>)>,
    ) -> String {
        let e = store
            .intern_expression(&NewExpression {
                canonical_hash: code.into(),
                family_hash: code.into(),
                canonical_text: code.into(),
                source_text: code.into(),
                ..NewExpression::default()
            })
            .unwrap();
        let id = store
            .record_trial(&NewTrial {
                hypothesis_id: None,
                expression_id: e,
                settings_json: r#"{"region":"USA","delay":1}"#.into(),
                request_hash: format!("r:{code}"),
                kind: TrialKind::Selection,
                origin: Origin::Human,
                parent_trial_id: None,
                negation_of: None,
                capsule: serde_json::json!({}),
            })
            .unwrap();
        let conn = store.conn();
        match alpha {
            Some((aid, status, metrics)) => {
                conn.execute(
                    "INSERT INTO alpha (alpha_id, status, raw_json, synced_at) VALUES (?1, ?2, '{}', 0)",
                    params![aid, status],
                )
                .unwrap();
                if let Some((sh, fi, tu, re, dd)) = metrics {
                    conn.execute(
                        "INSERT INTO alpha_metric (alpha_id, period, sharpe, fitness, turnover, returns, drawdown, as_of)
                         VALUES (?1, 'is', ?2, ?3, ?4, ?5, ?6, 0)",
                        params![aid, sh, fi, tu, re, dd],
                    )
                    .unwrap();
                }
                conn.execute(
                    "UPDATE trial SET state = ?2, alpha_id = ?3 WHERE id = ?1",
                    params![id, state, aid],
                )
                .unwrap();
            }
            None => {
                conn.execute("UPDATE trial SET state = ?2 WHERE id = ?1", params![id, state])
                    .unwrap();
            }
        }
        id
    }

    /// Clearing no-potential results hides them from the Queue's view (kept in the append-only
    /// ledger); results with potential, live alphas and anything still running stay. Restore brings
    /// them back.
    #[test]
    fn no_potential_results_are_dismissed_from_view_not_the_ledger() {
        let store = Store::open_in_memory().unwrap();
        let good = seed(
            &store,
            "rank(close)",
            "done",
            Some(("A1", "UNSUBMITTED", Some((1.6, 1.2, 0.1, 0.12, 0.03)))),
        );
        // Bad metrics but a live alpha: potential, kept.
        let live = seed(
            &store,
            "rank(volume)",
            "done",
            Some(("A2", "ACTIVE", Some((0.5, 0.5, 0.1, 0.05, 0.2)))),
        );
        let weak = seed(
            &store,
            "rank(open)",
            "done",
            Some(("A3", "UNSUBMITTED", Some((0.3, 0.4, 0.1, 0.05, 0.2)))),
        );
        let failed = seed(&store, "rank(high)", "failed", None);
        let waiting = seed(&store, "rank(low)", "queued", None);

        assert_eq!(
            store.no_potential_count(None).unwrap(),
            2,
            "the weak result and the failed one"
        );
        assert_eq!(store.queue_trials(None, false, 100).unwrap().len(), 5);

        assert_eq!(store.dismiss_no_potential(None).unwrap(), 2);
        assert_eq!(
            store.no_potential_count(None).unwrap(),
            0,
            "nothing left to clear"
        );

        let shown: Vec<String> = store
            .queue_trials(None, false, 100)
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert!(shown.contains(&good) && shown.contains(&live) && shown.contains(&waiting));
        assert!(
            !shown.contains(&weak) && !shown.contains(&failed),
            "no-potential ones are hidden: {shown:?}"
        );

        // The ledger still holds all five: dismissing never deletes a trial.
        let n: i64 = store
            .read()
            .query_row("SELECT COUNT(*) FROM trial", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 5);

        assert_eq!(store.restore_dismissed().unwrap(), 2);
        assert_eq!(
            store.queue_trials(None, false, 100).unwrap().len(),
            5,
            "restored to view"
        );
    }

    #[test]
    fn pausing_a_simulation_process_blocks_only_its_jobs_until_resumed() {
        let store = Store::open_in_memory().unwrap();
        let trials = [
            (seed(&store, "rank(close)", "planned", None), "one"),
            (seed(&store, "rank(volume)", "planned", None), "two"),
        ];
        let jobs: Vec<_> = trials.iter().map(|(id, process)| {
            store.conn().execute(
                "UPDATE trial SET capsule_json = json_object('experimentId', ?2, 'label', 'ladder rung 1') WHERE id = ?1",
                params![id, process],
            ).unwrap();
            store.enqueue("Regular", std::slice::from_ref(id), &serde_json::json!([{}]), 100).unwrap()
        }).collect();
        store.pause_simulation_process("one", true).unwrap();
        assert_eq!(store.queue_counts().unwrap().sims_held, 1);
        assert!(store.dismiss_simulation_process("batch:one").is_err());
        let processes = store.simulation_processes().unwrap();
        assert_eq!(processes.len(), 2);
        assert!(processes.iter().any(|p| p.experiment_id.as_deref() == Some("one") && p.process_paused));
        assert_eq!(store.claim_next(now_ms()).unwrap().unwrap().id, jobs[1]);
        assert!(store.claim_next(now_ms()).unwrap().is_none());
        store.pause_simulation_process("one", false).unwrap();
        assert_eq!(store.claim_next(now_ms()).unwrap().unwrap().id, jobs[0]);
    }

    #[test]
    fn settled_process_cards_survive_until_dismissed() {
        let store = Store::open_in_memory().unwrap();
        let id = seed(&store, "rank(close)", "done", None);
        store.conn().execute(
            "UPDATE trial SET capsule_json = json_object('experimentId', 'finished') WHERE id = ?1",
            [&id],
        ).unwrap();
        let cards = store.simulation_processes().unwrap();
        assert_eq!((cards.len(), cards[0].done, cards[0].waiting), (1, 1, 0));
        let waiting = seed(&store, "rank(open)", "queued", None);
        store.conn().execute(
            "UPDATE trial SET capsule_json = json_object('experimentId', 'other') WHERE id = ?1",
            [&waiting],
        ).unwrap();
        store.stop_simulation_process("other").unwrap();
        let other = store.simulation_processes().unwrap().into_iter()
            .find(|process| process.id == "batch:other").unwrap();
        assert_eq!(other.waiting, 1);
        assert!(other.process_paused && other.process_stopped);
        let results = store.queue_process_results("batch:finished", 0, 20).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(store.queue_process_results("batch:other", 0, 20).unwrap()[0].id, waiting);
        store.dismiss_simulation_process("batch:finished").unwrap();
        assert!(store.queue_process_results("batch:finished", 0, 20).unwrap().is_empty());
        assert!(store.simulation_processes().unwrap().iter().all(|p| p.id != "batch:finished"));
        assert_eq!(store.trial(&id).unwrap().state, "done");
    }

    /// Offspring pairs link a finished child to its finished parent with both metrics, filtered by
    /// the settings' region — the raw material the learning log is built from.
    #[test]
    fn offspring_pairs_link_a_child_to_its_parent_by_region() {
        let store = Store::open_in_memory().unwrap();
        let expr = |code: &str| {
            store
                .intern_expression(&NewExpression {
                    canonical_hash: code.into(),
                    family_hash: code.into(),
                    canonical_text: code.into(),
                    source_text: code.into(),
                    ..NewExpression::default()
                })
                .unwrap()
        };
        let trial = |expr_id: String, parent: Option<&str>| {
            store
                .record_trial(&NewTrial {
                    hypothesis_id: None,
                    expression_id: expr_id,
                    settings_json: r#"{"region":"USA","delay":1}"#.into(),
                    request_hash: crate::new_id(),
                    kind: TrialKind::Selection,
                    origin: Origin::Human,
                    parent_trial_id: parent.map(str::to_string),
                    negation_of: None,
                    capsule: serde_json::json!({}),
                })
                .unwrap()
        };
        let parent = trial(expr("ts_mean(close, 5)"), None);
        let child = trial(expr("ts_rank(close, 5)"), Some(&parent));
        let conn = store.conn();
        for (aid, tid, sh) in [("PA", &parent, 1.0_f64), ("CA", &child, 1.6_f64)] {
            conn.execute(
                "INSERT INTO alpha (alpha_id, status, raw_json, synced_at) VALUES (?1, 'UNSUBMITTED', '{}', 0)",
                params![aid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO alpha_metric (alpha_id, period, sharpe, fitness, as_of) VALUES (?1, 'is', ?2, 1.0, 0)",
                params![aid, sh],
            )
            .unwrap();
            conn.execute(
                "UPDATE trial SET state = 'done', alpha_id = ?2 WHERE id = ?1",
                params![tid, aid],
            )
            .unwrap();
        }
        drop(conn);
        let pairs = store.offspring_pairs(Some("USA"), 0, 100).unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(
            (pairs[0].parent.sharpe, pairs[0].child.sharpe),
            (Some(1.0), Some(1.6))
        );
        assert_eq!(
            (pairs[0].region.as_str(), pairs[0].parent_expr.as_str()),
            ("USA", "ts_mean(close, 5)")
        );
        assert!(
            store.offspring_pairs(Some("EUR"), 0, 100).unwrap().is_empty(),
            "filtered by region"
        );
    }
}
