//! A daily clean-up of what holds no value, so overnight research does not fill the disk.
//!
//! An *unpromising* result is an alpha Pitwall simulated that was never submitted, whose in-sample
//! Sharpe is weak either way round (|Sharpe| below your minimum, or unknown), and that finished more
//! than a few days ago. Its bulky parts go: daily PnL and other series, record sets, yearly
//! statistics, submission checks, correlations and tags. What makes Pitwall's statistics right stays:
//! the alpha with its headline statistics, its trial (so the same request is never simulated again)
//! and its expression (so family counts and deflated Sharpe still see every trial).
//!
//! Old logs are trimmed too: task logs of finished jobs, the API call log and AI request previews
//! beyond two weeks, and finished queue jobs beyond a week (their trials stay).

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{Result, Store, now_ms};

const POLICY_KEY: &str = "cleanup.policy";
const LAST_KEY: &str = "cleanup.last";
const REPORT_KEY: &str = "cleanup.report";
const DAY_MS: i64 = 86_400_000;
/// Logs older than this go.
const LOG_DAYS: i64 = 14;
/// Finished queue jobs older than this go (their trials stay).
const JOB_DAYS: i64 = 7;

/// What the daily clean-up removes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CleanupPolicy {
    pub enabled: bool,
    /// An unsubmitted alpha with |in-sample Sharpe| below this is unpromising.
    pub min_sharpe: f64,
    /// Only results older than this many days (recent ones stay to look at).
    pub older_than_days: u32,
}

impl Default for CleanupPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            min_sharpe: 1.0,
            older_than_days: 3,
        }
    }
}

/// What one clean-up removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    /// Unpromising alphas whose bulky parts were removed.
    pub alphas: u64,
    /// Rows removed, by what they were (empty ones left out).
    pub removed: Vec<(String, u64)>,
    pub at: i64,
}

/// The alphas the policy calls unpromising (`?1` the cut-off, `?2` the minimum |Sharpe|).
const UNPROMISING: &str = "SELECT a.alpha_id FROM alpha a
     WHERE a.alpha_id IN (SELECT alpha_id FROM trial WHERE alpha_id IS NOT NULL AND state = 'done' AND updated_at < ?1)
       AND (a.status IS NULL OR UPPER(a.status) = 'UNSUBMITTED')
       AND a.date_submitted IS NULL
       AND NOT EXISTS (SELECT 1 FROM alpha_metric m WHERE m.alpha_id = a.alpha_id AND m.period = 'is'
                       AND m.sharpe IS NOT NULL AND ABS(m.sharpe) >= ?2)";

const LOCAL_SIMULATIONS: &str = "SELECT a.alpha_id FROM alpha a
    WHERE a.date_submitted IS NULL
      AND (UPPER(a.status) = 'UNSUBMITTED' OR (a.status IS NULL AND EXISTS (
          SELECT 1 FROM trial t WHERE t.alpha_id = a.alpha_id AND t.state = 'done')))";

/// Bulky rows about an alpha: table, the column naming the alpha, and what they are.
const BULKY: &[(&str, &str, &str)] = &[
    ("alpha_series", "alpha_id", "daily PnL and other series"),
    ("alpha_series_v14", "alpha_id", "older series"),
    ("alpha_recordset", "alpha_id", "record sets"),
    ("yearly_stat", "alpha_id", "yearly statistics"),
    ("alpha_check", "alpha_id", "submission checks"),
    ("alpha_tag", "alpha_id", "alpha tags"),
    ("correlation", "alpha_a", "correlations"),
    ("correlation", "alpha_b", "correlations"),
];

impl Store {
    pub fn local_simulation_count(&self) -> Result<u64> {
        Ok(self.read().query_row(
            &format!("SELECT COUNT(*) FROM ({LOCAL_SIMULATIONS})"),
            [], |row| row.get::<_, i64>(0),
        )? as u64)
    }

    /// Removes local simulation records while keeping the trial ledger and all submitted alphas.
    pub fn delete_local_simulations(&self) -> Result<u64> {
        self.tx(|tx| {
            for column in ["alpha_a", "alpha_b"] {
                tx.execute(&format!("DELETE FROM correlation WHERE {column} IN ({LOCAL_SIMULATIONS})"), [])?;
            }
            Ok(tx.execute(&format!("DELETE FROM alpha WHERE alpha_id IN ({LOCAL_SIMULATIONS})"), [])? as u64)
        })
    }

    pub fn cleanup_policy(&self) -> Result<CleanupPolicy> {
        let mut p: CleanupPolicy = self
            .meta(POLICY_KEY)?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        p.min_sharpe = p.min_sharpe.clamp(0.0, 5.0);
        p.older_than_days = p.older_than_days.clamp(1, 90);
        Ok(p)
    }

    pub fn set_cleanup_policy(&self, policy: CleanupPolicy) -> Result<CleanupPolicy> {
        self.set_meta(POLICY_KEY, &serde_json::to_string(&policy)?)?;
        self.cleanup_policy()
    }

    /// The last clean-up's report, if one ran.
    pub fn last_cleanup(&self) -> Result<Option<CleanupReport>> {
        Ok(self.meta(REPORT_KEY)?.and_then(|v| serde_json::from_str(&v).ok()))
    }

    /// How many alphas the policy calls unpromising now (what a clean-up would thin).
    pub fn unpromising_count(&self, policy: &CleanupPolicy) -> Result<u64> {
        let cutoff = now_ms() - i64::from(policy.older_than_days) * DAY_MS;
        Ok(self.read().query_row(
            &format!("SELECT COUNT(*) FROM ({UNPROMISING})"),
            params![cutoff, policy.min_sharpe],
            |r| r.get::<_, i64>(0),
        )? as u64)
    }

    /// Removes the bulky parts of unpromising results and old logs (see the module docs).
    pub fn clean_unpromising(&self, policy: &CleanupPolicy) -> Result<CleanupReport> {
        let now = now_ms();
        let cutoff = now - i64::from(policy.older_than_days) * DAY_MS;
        let mut report = CleanupReport {
            at: now,
            ..CleanupReport::default()
        };
        self.tx(|tx| {
            let exists = |table: &str| -> rusqlite::Result<bool> {
                tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [table],
                    |r| r.get(0),
                )
            };
            tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS cleanup_ids (alpha_id TEXT PRIMARY KEY); DELETE FROM cleanup_ids;")?;
            report.alphas = tx.execute(
                &format!("INSERT OR IGNORE INTO cleanup_ids {UNPROMISING}"),
                params![cutoff, policy.min_sharpe],
            )? as u64;
            let alphas = report.alphas;
            let removed = &mut report.removed;
            let mut add = |label: &str, n: usize| {
                if n > 0 {
                    match removed.iter_mut().find(|(l, _)| l == label) {
                        Some((_, c)) => *c += n as u64,
                        None => removed.push((label.to_string(), n as u64)),
                    }
                }
            };
            if alphas > 0 {
                for (table, column, label) in BULKY {
                    if exists(table)? {
                        let n = tx.execute(
                            &format!("DELETE FROM {table} WHERE {column} IN (SELECT alpha_id FROM cleanup_ids)"),
                            [],
                        )?;
                        add(label, n);
                    }
                }
            }
            let logs = now - LOG_DAYS * DAY_MS;
            add(
                "logs of finished jobs",
                tx.execute(
                    "DELETE FROM task_log WHERE at < ?1 AND task_id IN
                       (SELECT id FROM task WHERE state IN ('done', 'failed', 'cancelled'))",
                    [logs],
                )?,
            );
            add("API call log", tx.execute("DELETE FROM api_call_log WHERE ts < ?1", [logs])?);
            add(
                "AI request previews",
                tx.execute(
                    "UPDATE ai_call_log SET payload_preview = NULL WHERE ts < ?1 AND payload_preview IS NOT NULL",
                    [logs],
                )?,
            );
            add(
                "finished queue jobs",
                tx.execute(
                    "DELETE FROM queue_job WHERE state IN ('done', 'failed', 'cancelled', 'orphaned') AND created_at < ?1",
                    [now - JOB_DAYS * DAY_MS],
                )
                .unwrap_or(0),
            );
            tx.execute_batch("DROP TABLE IF EXISTS cleanup_ids;")?;
            Ok(())
        })?;
        self.set_meta(LAST_KEY, &now.to_string())?;
        self.set_meta(REPORT_KEY, &serde_json::to_string(&report)?)?;
        // Freed pages are reused; the file itself shrinks when a lot was freed.
        let (pages, free): (i64, i64) = {
            let conn = self.conn();
            let pages = conn
                .pragma_query_value(None, "page_count", |r| r.get(0))
                .unwrap_or(0);
            let free = conn
                .pragma_query_value(None, "freelist_count", |r| r.get(0))
                .unwrap_or(0);
            (pages, free)
        };
        if pages > 0 && free * 4 > pages {
            let _ = self.conn().execute_batch("VACUUM");
        }
        Ok(report)
    }

    /// The clean-up, when the policy is on and a day passed since the last one.
    pub fn cleanup_if_due(&self) -> Result<Option<CleanupReport>> {
        let policy = self.cleanup_policy()?;
        if !policy.enabled {
            return Ok(None);
        }
        let last: i64 = self.meta(LAST_KEY)?.and_then(|v| v.parse().ok()).unwrap_or(0);
        if now_ms() - last < DAY_MS {
            return Ok(None);
        }
        self.clean_unpromising(&policy).map(Some)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn alpha(store: &Store, id: &str, status: &str, sharpe: f64) {
        let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": id, "type": "REGULAR", "status": status,
            "settings": serde_json::to_value(pw_brain::Settings::usa_default()).unwrap(),
            "regular": {"code": "rank(close)"}, "is": {"sharpe": sharpe}
        }))
        .unwrap();
        store.upsert_alpha(&a, None).unwrap();
        let conn = store.conn();
        conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        conn.execute(
            "INSERT INTO trial (id, expression_id, settings_json, request_hash, kind, origin, state, alpha_id, created_at, updated_at)
             VALUES (?1, 'e', '{}', ?1, 'selection', 'auto', 'done', ?2, 0, 0)",
            params![format!("t-{id}"), id],
        )
        .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    }

    #[test]
    fn deleting_local_simulations_preserves_submissions_and_trial_history() {
        let store = Store::open_in_memory().unwrap();
        alpha(&store, "LOCAL", "UNSUBMITTED", 2.0);
        alpha(&store, "LIVE", "ACTIVE", 2.0);
        alpha(&store, "DATED", "UNSUBMITTED", 2.0);
        alpha(&store, "OLD", "DECOMMISSIONED", 2.0);
        store.conn().execute(
            "UPDATE alpha SET date_submitted = '2026-12-01' WHERE alpha_id = 'DATED'", [],
        ).unwrap();
        let pnl = crate::series::Series::new(vec![1, 2, 3], vec![0.1, -0.2, 0.3]).unwrap();
        store.put_series("LOCAL", "pnl", &pnl, "daily-pnl").unwrap();
        assert_eq!(store.local_simulation_count().unwrap(), 1);
        assert_eq!(store.delete_local_simulations().unwrap(), 1);
        assert_eq!(store.alpha_count().unwrap(), 3);
        assert_eq!(store.local_simulation_count().unwrap(), 0);
        assert!(store.series("LOCAL", "pnl").unwrap().is_none());
        assert_eq!(store.trial("t-LOCAL").unwrap().alpha_id.as_deref(), Some("LOCAL"));
    }

    #[test]
    fn weak_old_unsubmitted_results_lose_their_bulk_and_keep_their_record() {
        let store = Store::open_in_memory().unwrap();
        alpha(&store, "WEAK", "UNSUBMITTED", 0.4);
        alpha(&store, "FLIP", "UNSUBMITTED", -1.6);
        alpha(&store, "LIVE", "ACTIVE", 0.2);
        let s = crate::series::Series::new(vec![1, 2, 3], vec![0.1, -0.2, 0.3]).unwrap();
        for id in ["WEAK", "FLIP", "LIVE"] {
            store.put_series(id, "pnl", &s, "daily-pnl").unwrap();
        }
        let policy = CleanupPolicy::default();
        assert_eq!(
            store.unpromising_count(&policy).unwrap(),
            1,
            "only the weak unsubmitted one"
        );
        let r = store.clean_unpromising(&policy).unwrap();
        assert_eq!(r.alphas, 1);
        assert!(
            r.removed
                .iter()
                .any(|(l, n)| l == "daily PnL and other series" && *n == 1),
            "{r:?}"
        );
        assert!(store.series("WEAK", "pnl").unwrap().is_none());
        assert!(
            store.series("FLIP", "pnl").unwrap().is_some(),
            "a strong negative can be flipped"
        );
        assert!(
            store.series("LIVE", "pnl").unwrap().is_some(),
            "submitted alphas stay whole"
        );
        assert_eq!(store.alpha_count().unwrap(), 3, "every alpha keeps its record");
        assert_eq!(store.last_cleanup().unwrap().unwrap().alphas, 1);
        assert!(store.cleanup_if_due().unwrap().is_none(), "once a day");
        store
            .set_cleanup_policy(CleanupPolicy {
                enabled: false,
                ..policy
            })
            .unwrap();
        assert!(!store.cleanup_policy().unwrap().enabled);
    }
}
