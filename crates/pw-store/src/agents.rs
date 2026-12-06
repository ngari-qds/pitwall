//! Research runs by Pitwall's agents (see `pw_auto::agents`): the run, the sources its Scout read,
//! the log of what each agent did, and the hypotheses and simulations it made.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

/// A research run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchRun {
    pub id: String,
    /// What to research; empty: Pitwall chose from your coverage gaps.
    pub topic: String,
    /// Where simulations run: `{instrumentType, region, delay, universe}`.
    pub scope: Value,
    /// `running`, `waiting` (for simulations), `done`, `stopped`, `failed`.
    pub status: String,
    /// The agent whose turn it is: `scout`, `strategist`, `engineer`, `analyst`, `scribe`, `done`.
    pub stage: String,
    pub round: i64,
    pub max_rounds: i64,
    pub budget_sims: i64,
    pub sims_used: i64,
    /// The latest word on it.
    pub note: Option<String>,
    pub report_md: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchSource {
    pub url: String,
    pub title: Option<String>,
    /// A short passage that supports the mechanism.
    pub quote: Option<String>,
    pub mechanism: Option<String>,
    pub fetched_at: i64,
}

/// A simulation a run made, with its in-sample result once it is done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchTrial {
    pub trial_id: String,
    pub hypothesis_id: Option<String>,
    pub expression: String,
    /// `planned`, `queued`, `running`, `done`, `failed`, `cancelled`.
    pub state: String,
    pub alpha_id: Option<String>,
    pub error: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchStep {
    pub id: i64,
    pub role: String,
    pub at: i64,
    pub message: String,
    pub data: Option<Value>,
}

const RUN_COLUMNS: &str = "id, topic, scope_json, status, stage, round, max_rounds, budget_sims, sims_used, note, \
     report_md, created_at, updated_at";

fn run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(ResearchRun, String)> {
    Ok((
        ResearchRun {
            id: r.get(0)?,
            topic: r.get(1)?,
            scope: Value::Null,
            status: r.get(3)?,
            stage: r.get(4)?,
            round: r.get(5)?,
            max_rounds: r.get(6)?,
            budget_sims: r.get(7)?,
            sims_used: r.get(8)?,
            note: r.get(9)?,
            report_md: r.get(10)?,
            created_at: r.get(11)?,
            updated_at: r.get(12)?,
        },
        r.get(2)?,
    ))
}

impl Store {
    /// Starts a run at the Scout's turn.
    pub fn create_research_run(
        &self,
        topic: &str,
        scope: &Value,
        budget_sims: i64,
        max_rounds: i64,
    ) -> Result<String> {
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO research_run (id, topic, scope_json, status, stage, max_rounds, budget_sims, note,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, 'running', 'scout', ?4, ?5, 'Waiting for the Scout', ?6, ?6)",
            params![
                id,
                topic.trim(),
                to_json(scope)?,
                max_rounds.max(0),
                budget_sims.max(0),
                now
            ],
        )?;
        Ok(id)
    }

    pub fn research_run(&self, id: &str) -> Result<ResearchRun> {
        let row = self
            .read()
            .query_row(
                &format!("SELECT {RUN_COLUMNS} FROM research_run WHERE id = ?1"),
                [id],
                run_from_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("research run {id}")))?;
        let (mut run, scope) = row;
        run.scope = from_json(&scope)?;
        Ok(run)
    }

    /// Every run, newest first.
    pub fn research_runs(&self) -> Result<Vec<ResearchRun>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM research_run ORDER BY created_at DESC"
        ))?;
        let rows = stmt
            .query_map([], run_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut run, scope)| {
                run.scope = from_json(&scope)?;
                Ok(run)
            })
            .collect()
    }

    /// Moves a run to `stage` with `status` and a note.
    pub fn set_research_stage(&self, id: &str, stage: &str, status: &str, note: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE research_run SET stage = ?2, status = ?3, note = ?4, updated_at = ?5 WHERE id = ?1",
            params![id, stage, status, note, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("research run {id}")));
        }
        Ok(())
    }

    pub fn set_research_round(&self, id: &str, round: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE research_run SET round = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, round, now_ms()],
        )?;
        Ok(())
    }

    /// Counts simulations against the run's budget.
    pub fn add_research_sims(&self, id: &str, n: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE research_run SET sims_used = sims_used + ?2, updated_at = ?3 WHERE id = ?1",
            params![id, n, now_ms()],
        )?;
        Ok(())
    }

    pub fn set_research_report(&self, id: &str, report_md: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE research_run SET report_md = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, report_md, now_ms()],
        )?;
        Ok(())
    }

    /// The topic a run researched (the Scout's choice when you gave none).
    pub fn set_research_topic(&self, id: &str, topic: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE research_run SET topic = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, topic.trim(), now_ms()],
        )?;
        Ok(())
    }

    /// What the run's agents handed each other (an object).
    pub fn research_memory(&self, id: &str) -> Result<Value> {
        let raw: String = self
            .read()
            .query_row("SELECT memory_json FROM research_run WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("research run {id}")))?;
        from_json(&raw)
    }

    /// Sets one entry of the run's memory.
    pub fn remember_research(&self, id: &str, key: &str, value: &Value) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE research_run SET memory_json = json_set(memory_json, '$.' || ?2, json(?3)), updated_at = ?4
             WHERE id = ?1",
            params![id, key, to_json(value)?, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("research run {id}")));
        }
        Ok(())
    }

    /// The simulations a run made, oldest first, with their in-sample results.
    pub fn research_trials(&self, run_id: &str) -> Result<Vec<ResearchTrial>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT t.id, t.hypothesis_id, e.source_text, t.state, t.alpha_id, t.error_json,
                    m.sharpe, m.fitness, m.turnover, m.returns, m.drawdown, t.created_at
             FROM research_link l
             JOIN trial t ON t.id = l.ref
             JOIN expression e ON e.id = t.expression_id
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             WHERE l.run_id = ?1 AND l.kind = 'trial'
             ORDER BY t.created_at, t.id",
        )?;
        let rows = stmt
            .query_map([run_id], |r| {
                Ok(ResearchTrial {
                    trial_id: r.get(0)?,
                    hypothesis_id: r.get(1)?,
                    expression: r.get(2)?,
                    state: r.get(3)?,
                    alpha_id: r.get(4)?,
                    error: r.get(5)?,
                    sharpe: r.get(6)?,
                    fitness: r.get(7)?,
                    turnover: r.get(8)?,
                    returns: r.get(9)?,
                    drawdown: r.get(10)?,
                    created_at: r.get(11)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn delete_research_run(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM research_run WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Keeps a source (once per URL per run). Returns whether it was new.
    pub fn add_research_source(&self, run_id: &str, s: &ResearchSource) -> Result<bool> {
        Ok(self.conn().execute(
            "INSERT OR IGNORE INTO research_source (run_id, url, title, quote, mechanism, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![run_id, s.url, s.title, s.quote, s.mechanism, s.fetched_at],
        )? > 0)
    }

    pub fn research_sources(&self, run_id: &str) -> Result<Vec<ResearchSource>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT url, title, quote, mechanism, fetched_at FROM research_source WHERE run_id = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([run_id], |r| {
                Ok(ResearchSource {
                    url: r.get(0)?,
                    title: r.get(1)?,
                    quote: r.get(2)?,
                    mechanism: r.get(3)?,
                    fetched_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records what an agent did in a run.
    pub fn log_research(&self, run_id: &str, role: &str, message: &str, data: Option<&Value>) -> Result<()> {
        let data = data.map(to_json).transpose()?;
        self.conn().execute(
            "INSERT INTO research_step (run_id, role, at, message, data_json) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![run_id, role, now_ms(), message, data],
        )?;
        Ok(())
    }

    pub fn research_steps(&self, run_id: &str, limit: u32) -> Result<Vec<ResearchStep>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, role, at, message, data_json FROM research_step WHERE run_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![run_id, limit], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<(i64, String, i64, String, Option<String>)>>>()?;
        rows.into_iter()
            .map(|(id, role, at, message, data)| {
                Ok(ResearchStep {
                    id,
                    role,
                    at,
                    message,
                    data: data.map(|d| from_json(&d)).transpose()?,
                })
            })
            .collect()
    }

    /// Links a hypothesis or a trial to the run that made it.
    pub fn link_research(&self, run_id: &str, kind: &str, reference: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO research_link (run_id, kind, ref) VALUES (?1, ?2, ?3)",
            params![run_id, kind, reference],
        )?;
        Ok(())
    }

    pub fn research_links(&self, run_id: &str, kind: &str) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT ref FROM research_link WHERE run_id = ?1 AND kind = ?2 ORDER BY rowid")?;
        let rows = stmt
            .query_map(params![run_id, kind], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_run_keeps_its_sources_steps_memory_and_links() {
        let s = Store::open_in_memory().unwrap();
        let id = s
            .create_research_run("", &json!({"region": "USA", "delay": 1}), 20, 2)
            .unwrap();
        let run = s.research_run(&id).unwrap();
        assert_eq!(
            (run.status.as_str(), run.stage.as_str(), run.budget_sims),
            ("running", "scout", 20)
        );
        s.set_research_topic(&id, "  short-term reversal ").unwrap();
        let src = ResearchSource {
            url: "https://arxiv.org/abs/1".into(),
            title: Some("Reversal".into()),
            quote: Some("losers rebound".into()),
            mechanism: Some("liquidity provision".into()),
            fetched_at: 1,
        };
        assert!(s.add_research_source(&id, &src).unwrap());
        assert!(!s.add_research_source(&id, &src).unwrap(), "once per URL");
        s.log_research(&id, "scout", "read 1 page", Some(&json!({"n": 1})))
            .unwrap();
        s.remember_research(&id, "summary", &json!("liquidity")).unwrap();
        s.remember_research(&id, "verdicts", &json!([{"trialId": "t"}]))
            .unwrap();
        s.add_research_sims(&id, 3).unwrap();
        s.set_research_stage(&id, "strategist", "running", "Strategist is working")
            .unwrap();
        s.link_research(&id, "hypothesis", "h1").unwrap();
        s.link_research(&id, "hypothesis", "h1").unwrap();
        let run = s.research_run(&id).unwrap();
        assert_eq!(run.topic, "short-term reversal");
        assert_eq!((run.sims_used, run.stage.as_str()), (3, "strategist"));
        assert_eq!(
            s.research_memory(&id).unwrap(),
            json!({"summary": "liquidity", "verdicts": [{"trialId": "t"}]})
        );
        assert_eq!(s.research_sources(&id).unwrap(), vec![src]);
        assert_eq!(s.research_steps(&id, 10).unwrap()[0].data, Some(json!({"n": 1})));
        assert_eq!(s.research_links(&id, "hypothesis").unwrap(), ["h1"]);
        assert!(s.research_trials(&id).unwrap().is_empty());
        assert_eq!(s.research_runs().unwrap().len(), 1);
        s.delete_research_run(&id).unwrap();
        assert!(s.research_runs().unwrap().is_empty());
        assert!(
            s.research_sources(&id).unwrap().is_empty(),
            "with everything it held"
        );
    }
}
