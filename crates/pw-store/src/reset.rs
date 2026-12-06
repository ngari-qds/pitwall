//! Starting over with what came from BRAIN: the alphas fetched from it, their statistics, record
//! sets, checks and correlations, the catalog (operators, datasets, fields and their history), what
//! the account may use, the account figures, and the sync jobs that fetched them, removed in one
//! transaction. Your own work stays: the alphas Pitwall simulated (with their statistics and
//! series), hypotheses and trials, campaigns and missions, templates, notes, waivers, the queue's
//! history, settings, AI keys (in the OS keychain) and backups. Fetch again from the Data screen
//! afterwards.

use rusqlite::params;
use serde::Serialize;

use crate::{Result, Store, now_ms};

/// Rows about an alpha, by table and the column naming it, children before parents: removed for
/// alphas fetched from BRAIN, kept for the ones Pitwall simulated.
const ALPHA_TABLES: &[(&str, &str, &str)] = &[
    ("alpha_check", "alpha_id", "submission checks"),
    ("alpha_metric", "alpha_id", "alpha statistics"),
    ("alpha_series", "alpha_id", "daily PnL and other series"),
    ("alpha_series_v14", "alpha_id", "older series"),
    ("alpha_recordset", "alpha_id", "record sets"),
    ("alpha_tag", "alpha_id", "alpha tags"),
    ("yearly_stat", "alpha_id", "yearly statistics"),
    ("submission_review", "alpha_id", "fetched review results"),
    ("alpha", "alpha_id", "alphas"),
];

/// The alphas Pitwall simulated (a trial names them): kept by a reset.
const SIMULATED: &str = "SELECT alpha_id FROM trial WHERE alpha_id IS NOT NULL";

/// Tables that hold only what was fetched from BRAIN, children before parents.
const FETCHED_TABLES: &[(&str, &str)] = &[
    ("correlation", "correlations"),
    ("datafield_availability", "field availability"),
    ("datafield", "data fields"),
    ("dataset_availability", "dataset availability"),
    ("dataset", "datasets"),
    ("operator", "operators"),
    ("catalog_change", "catalog changes"),
    ("catalog_snapshot", "catalog snapshots"),
    ("settings_options", "what the account may use"),
];

/// Settings that only remember a fetch (where the last one stopped, account figures).
const FETCHED_META_PREFIXES: &[&str] = &["sync.", "brain.", "recall."];

/// What a reset removed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetReport {
    /// What was removed and how many rows, in order (empty ones left out).
    pub removed: Vec<(String, u64)>,
    /// Sync jobs removed (with their logs).
    pub sync_jobs: u64,
    pub at: i64,
}

impl Store {
    /// Removes everything fetched from BRAIN, keeping your own work (see the module docs). Refused
    /// while simulations are with BRAIN or sync jobs run, so nothing is written back half-way.
    pub fn clear_fetched(&self) -> Result<ResetReport> {
        let busy: i64 = self.conn().query_row(
            "SELECT (SELECT COUNT(*) FROM queue_job WHERE state IN ('sending', 'sent'))
                  + (SELECT COUNT(*) FROM task WHERE kind LIKE 'sync.%' AND state = 'running')",
            [],
            |r| r.get(0),
        )?;
        if busy > 0 {
            return Err(crate::StoreError::Refused(
                "simulations are with BRAIN or a sync is running: stop them (Queue, Data) or wait, then reset".into(),
            ));
        }
        let mut report = ResetReport {
            at: now_ms(),
            ..ResetReport::default()
        };
        self.tx(|tx| {
            let exists = |table: &str| -> rusqlite::Result<bool> {
                tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [table],
                    |r| r.get(0),
                )
            };
            for (table, column, label) in ALPHA_TABLES {
                if !exists(table)? {
                    continue;
                }
                let n = tx.execute(
                    &format!("DELETE FROM {table} WHERE {column} NOT IN ({SIMULATED})"),
                    [],
                )? as u64;
                if n > 0 {
                    report.removed.push(((*label).to_string(), n));
                }
            }
            for (table, label) in FETCHED_TABLES {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [table],
                    |r| r.get(0),
                )?;
                if !exists {
                    continue;
                }
                let n = tx.execute(&format!("DELETE FROM {table}"), [])? as u64;
                if n > 0 {
                    report.removed.push(((*label).to_string(), n));
                }
            }
            report.sync_jobs = tx.execute("DELETE FROM task WHERE kind LIKE 'sync.%'", [])? as u64;
            for prefix in FETCHED_META_PREFIXES {
                tx.execute(
                    "DELETE FROM meta WHERE key LIKE ?1",
                    params![format!("{prefix}%")],
                )?;
            }
            Ok(())
        })?;
        // Give the space back to the disk.
        let _ = self.conn().execute_batch("VACUUM");
        Ok(report)
    }
}

/// What a full reset removed from the database.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WipeReport {
    /// Rows removed per table (empty tables left out).
    pub tables: Vec<(String, u64)>,
    pub rows: u64,
    pub at: i64,
}

impl Store {
    /// Empties the database: every table, the research record (trials, sealed hypotheses,
    /// decisions) included, as on a new system. Settings whose key starts with one of `keep`
    /// stay (e.g. `ai.` to keep the AI providers). The schema, its integrity rules and the file
    /// stay, so the app keeps working with the database open; the triggers that guard the record
    /// are set aside for this one transaction and put back as they were.
    pub fn wipe_all(&self, keep: &[&str]) -> Result<WipeReport> {
        let mut report = WipeReport {
            at: now_ms(),
            ..WipeReport::default()
        };
        self.tx(|tx| {
            tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
            let objects = |kind: &str| -> rusqlite::Result<Vec<(String, String)>> {
                let mut q = tx.prepare(
                    "SELECT name, COALESCE(sql, '') FROM sqlite_master WHERE type = ?1 AND name NOT LIKE 'sqlite_%'",
                )?;
                let rows = q.query_map([kind], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect()
            };
            let triggers = objects("trigger")?;
            let tables = objects("table")?;
            // Full-text indexes are virtual tables; their shadow tables (`x_data`, `x_idx`, …) are
            // theirs to manage.
            let virtuals: Vec<String> = tables
                .iter()
                .filter(|(_, sql)| sql.to_ascii_uppercase().starts_with("CREATE VIRTUAL TABLE"))
                .map(|(n, _)| n.clone())
                .collect();
            for (name, _) in &triggers {
                tx.execute_batch(&format!("DROP TRIGGER \"{name}\""))?;
            }
            for (name, _) in &tables {
                if virtuals.iter().any(|v| v == name || name.starts_with(&format!("{v}_"))) {
                    continue;
                }
                let n = if name == "meta" && !keep.is_empty() {
                    let kept: Vec<String> = keep.iter().map(|k| format!("key NOT LIKE '{}%'", k.replace('\'', "''"))).collect();
                    tx.execute(&format!("DELETE FROM meta WHERE {}", kept.join(" AND ")), [])?
                } else {
                    tx.execute(&format!("DELETE FROM \"{name}\""), [])?
                } as u64;
                if n > 0 {
                    report.rows += n;
                    report.tables.push((name.clone(), n));
                }
            }
            for v in &virtuals {
                // An index over another table empties with 'delete-all'; one holding its own text
                // with a plain delete.
                if tx
                    .execute(&format!("INSERT INTO \"{v}\"(\"{v}\") VALUES('delete-all')"), [])
                    .is_err()
                {
                    tx.execute(&format!("DELETE FROM \"{v}\""), [])?;
                }
            }
            for (_, sql) in &triggers {
                if !sql.is_empty() {
                    tx.execute_batch(sql)?;
                }
            }
            Ok(())
        })?;
        let _ = self.conn().execute_batch("VACUUM");
        Ok(report)
    }
}

/// What a full reset removed: the database's rows and the files kept beside it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FullReset {
    pub database: WipeReport,
    /// Backups, exports and every other file Pitwall kept for this account.
    pub files: u64,
    pub bytes: u64,
}

/// Starts this account over as on a new system: every task stopped, the database emptied (see
/// [`Store::wipe_all`]; `keep` names settings to keep), and every file kept for the account
/// removed — its backups, the exports, anything else in its folder — except the open database
/// itself. The sign-in (kept elsewhere, in the session folder and the OS keychain) is not touched.
pub fn reset_everything(
    store: &Store,
    db: &std::path::Path,
    home: &std::path::Path,
    keep: &[&str],
) -> Result<FullReset> {
    // Runners stop at their next heartbeat, which finds their task gone.
    store.conn().execute(
        "UPDATE task SET state = 'cancelled', lease_owner = NULL, lease_until = NULL
         WHERE state IN ('queued', 'waiting', 'paused', 'running')",
        [],
    )?;
    let database = store.wipe_all(keep)?;
    let mut out = FullReset {
        database,
        ..FullReset::default()
    };
    let mut remove = |path: &std::path::Path| {
        let bytes = if path.is_dir() {
            crate::relocate::folder_bytes(path)
        } else {
            std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
        };
        let gone = if path.is_dir() {
            std::fs::remove_dir_all(path)
        } else {
            std::fs::remove_file(path)
        };
        if gone.is_ok() {
            out.files += 1;
            out.bytes += bytes;
        }
    };
    // Everything in the account's folder but the database (and its write-ahead files).
    let name = db.file_name().and_then(|n| n.to_str()).unwrap_or("pitwall.db");
    if let Some(dir) = db.parent()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for e in entries.flatten() {
            let file = e.file_name();
            if !file.to_string_lossy().starts_with(name) {
                remove(&e.path());
            }
        }
    }
    let exports = home.join("exports");
    if exports.exists() {
        remove(&exports);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_reset_leaves_only_the_empty_database() {
        let home = tempfile::tempdir().unwrap();
        let db = crate::paths::account_db(home.path(), "XY1");
        let store = Store::open(&db).unwrap();
        store.set_meta("probe", "x").unwrap();
        store.backup(&db, crate::backup::BackupKind::Manual).unwrap();
        std::fs::create_dir_all(home.path().join("exports")).unwrap();
        std::fs::write(home.path().join("exports/a.csv"), "x\n").unwrap();
        std::fs::create_dir_all(home.path().join("session")).unwrap();
        std::fs::write(home.path().join("session/s.json"), "{}").unwrap();
        let task = store
            .create_task(&crate::tasks::NewTask {
                kind: "sync.alphas".into(),
                title: "t".into(),
                params: serde_json::json!({}),
                priority: 0,
                parent_id: None,
                subject_id: None,
                not_before: 0,
            })
            .unwrap();
        let r = reset_everything(&store, &db, home.path(), &[]).unwrap();
        assert!(r.files >= 2, "{r:?}");
        assert!(!crate::backup::backups_dir(&db).exists(), "backups gone");
        assert!(!home.path().join("exports").exists(), "exports gone");
        assert!(home.path().join("session/s.json").exists(), "the sign-in stays");
        assert!(db.exists(), "the database stays, empty");
        assert!(store.meta("probe").unwrap().is_none());
        assert!(store.task(&task).is_err());
        // It keeps working.
        store.set_meta("probe", "y").unwrap();
    }

    #[test]
    fn a_full_reset_empties_everything_and_keeps_the_rules() {
        let store = Store::open_in_memory().unwrap();
        let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": "A1", "type": "REGULAR", "status": "ACTIVE",
            "settings": serde_json::to_value(pw_brain::Settings::usa_default()).unwrap(),
            "regular": {"code": "rank(close)"}, "is": {"sharpe": 1.5}
        }))
        .unwrap();
        store.upsert_alpha(&a, None).unwrap();
        store.set_meta("ai.settings", "{}").unwrap();
        store.set_meta("sync.alphas.until", "2026-01-01").unwrap();
        let h = store
            .create_hypothesis(&crate::ledger::HypothesisDraft {
                title: "gone".into(),
                ..Default::default()
            })
            .unwrap();
        let r = store.wipe_all(&["ai."]).unwrap();
        assert!(r.rows >= 2, "{r:?}");
        assert_eq!(store.alpha_count().unwrap(), 0);
        assert!(store.hypotheses().unwrap().is_empty(), "{h}");
        assert_eq!(
            store.meta("ai.settings").unwrap().as_deref(),
            Some("{}"),
            "kept as asked"
        );
        assert!(store.meta("sync.alphas.until").unwrap().is_none());
        // The integrity rules are back: a sealed record still cannot be deleted afterwards.
        let triggers: i64 = store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(triggers > 5);
        // And it still works as a database.
        store.upsert_alpha(&a, None).unwrap();
        assert_eq!(store.alpha_count().unwrap(), 1);
        // With nothing kept, the settings go too.
        store.wipe_all(&[]).unwrap();
        assert!(store.meta("ai.settings").unwrap().is_none());
    }

    #[test]
    fn a_reset_removes_what_was_fetched_and_keeps_your_work() {
        let store = Store::open_in_memory().unwrap();
        let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": "A1", "type": "REGULAR", "status": "ACTIVE",
            "settings": serde_json::to_value(pw_brain::Settings::usa_default()).unwrap(),
            "regular": {"code": "rank(close)"}, "is": {"sharpe": 1.5}
        }))
        .unwrap();
        store.upsert_alpha(&a, None).unwrap();
        store.set_meta("sync.alphas.until", "2026-01-01").unwrap();
        store.set_meta("ai.settings", "{}").unwrap();
        let h = store
            .create_hypothesis(&crate::ledger::HypothesisDraft {
                title: "kept".into(),
                ..Default::default()
            })
            .unwrap();
        // An alpha Pitwall simulated (a trial names it) stays.
        let mine: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": "MINE", "type": "REGULAR", "status": "UNSUBMITTED",
            "settings": serde_json::to_value(pw_brain::Settings::usa_default()).unwrap(),
            "regular": {"code": "rank(volume)"}, "is": {"sharpe": 0.5}
        }))
        .unwrap();
        store.upsert_alpha(&mine, None).unwrap();
        {
            let conn = store.conn();
            conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
            conn.execute(
                "INSERT INTO trial (id, expression_id, settings_json, request_hash, kind, origin, state, alpha_id, created_at, updated_at)
                 VALUES ('t-mine', 'e-mine', '{}', 'rh', 'selection', 'auto', 'done', 'MINE', 0, 0)",
                [],
            )
            .unwrap();
            conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        }
        let r = store.clear_fetched().unwrap();
        assert!(r.removed.iter().any(|(l, n)| l == "alphas" && *n == 1), "{r:?}");
        assert_eq!(
            store.alpha_count().unwrap(),
            1,
            "the alpha Pitwall simulated stays"
        );
        assert!(store.meta("sync.alphas.until").unwrap().is_none());
        assert_eq!(
            store.meta("ai.settings").unwrap().as_deref(),
            Some("{}"),
            "settings stay"
        );
        assert!(store.hypothesis(&h).is_ok(), "your research stays");
    }
}
