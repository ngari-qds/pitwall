//! BRAIN's record sets beyond daily PnL, kept as BRAIN serves them (yearly statistics first): one
//! table of rows per alpha and set, replaced when fetched again.

use pw_brain::RecordTable;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::{Result, Store, StoreError, now_ms};

/// A stored record set and when it was fetched.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSet {
    pub table: RecordTable,
    pub fetched_at: i64,
}

impl Store {
    /// Stores (or replaces) one record set of an alpha.
    pub fn put_recordset(&self, alpha_id: &str, name: &str, table: &RecordTable) -> Result<()> {
        let body = serde_json::to_string(table).map_err(|e| StoreError::Invalid(e.to_string()))?;
        self.conn().execute(
            "INSERT INTO alpha_recordset (alpha_id, name, body, fetched_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (alpha_id, name) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
            params![alpha_id, name, body, now_ms()],
        )?;
        Ok(())
    }

    pub fn recordset(&self, alpha_id: &str, name: &str) -> Result<Option<StoredSet>> {
        let row: Option<(String, i64)> = self
            .read()
            .query_row(
                "SELECT body, fetched_at FROM alpha_recordset WHERE alpha_id = ?1 AND name = ?2",
                params![alpha_id, name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(body, fetched_at)| {
            serde_json::from_str(&body)
                .map(|table| StoredSet { table, fetched_at })
                .map_err(|e| StoreError::Invalid(format!("record set {name} of {alpha_id}: {e}")))
        })
        .transpose()
    }

    /// Alphas in a scope without the named record set, newest first: the queue for its sync.
    pub fn alphas_missing_recordset_in(
        &self,
        name: &str,
        scope: &crate::alphas::AlphaScope,
        limit: u32,
    ) -> Result<Vec<String>> {
        let (cond, mut args) = scope.sql(2);
        let sql = format!(
            "SELECT a.alpha_id FROM alpha a
             WHERE NOT EXISTS (SELECT 1 FROM alpha_recordset s WHERE s.alpha_id = a.alpha_id AND s.name = ?1){cond}
             ORDER BY a.date_created DESC, a.alpha_id LIMIT ?2"
        );
        args.insert(0, rusqlite::types::Value::Integer(i64::from(limit)));
        args.insert(0, rusqlite::types::Value::Text(name.to_string()));
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }
}
