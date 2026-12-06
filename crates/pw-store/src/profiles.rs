//! Corrections to field profiles (see `pw_auto::profiles`), and the simulation results the
//! generator learns from.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{Result, Store, now_ms};

/// A stored correction: the kind and cadence you (or the AI) said a field has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldProfileRow {
    pub field_id: String,
    pub kind: Option<String>,
    pub cadence: Option<String>,
    /// `you` or `ai`.
    pub source: String,
    pub note: Option<String>,
    pub updated_at: i64,
}

impl Store {
    pub fn field_profiles(&self) -> Result<Vec<FieldProfileRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT field_id, kind, cadence, source, note, updated_at FROM field_profile ORDER BY field_id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FieldProfileRow {
                    field_id: r.get(0)?,
                    kind: r.get(1)?,
                    cadence: r.get(2)?,
                    source: r.get(3)?,
                    note: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Stores a correction. Yours always win over the AI's: an AI classification does not replace
    /// one you made. `kind` and `cadence` both `None` removes the correction.
    pub fn set_field_profile(
        &self,
        field_id: &str,
        kind: Option<&str>,
        cadence: Option<&str>,
        source: &str,
        note: Option<&str>,
    ) -> Result<()> {
        if kind.is_none() && cadence.is_none() {
            self.conn()
                .execute("DELETE FROM field_profile WHERE field_id = ?1", [field_id])?;
            return Ok(());
        }
        self.conn().execute(
            "INSERT INTO field_profile (field_id, kind, cadence, source, note, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (field_id) DO UPDATE SET kind = excluded.kind, cadence = excluded.cadence,
                source = excluded.source, note = excluded.note, updated_at = excluded.updated_at
             WHERE field_profile.source = 'ai' OR excluded.source = 'you'",
            params![field_id, kind, cadence, source, note, now_ms()],
        )?;
        Ok(())
    }

    /// Finished simulations with their in-sample Sharpe, newest first: `(expression, sharpe)`.
    pub fn trial_results(&self, limit: u32) -> Result<Vec<(String, f64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT e.source_text, m.sharpe
             FROM trial t
             JOIN expression e ON e.id = t.expression_id
             JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             WHERE t.state = 'done' AND m.sharpe IS NOT NULL
             ORDER BY t.updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
