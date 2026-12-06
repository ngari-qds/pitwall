//! Write-ups of passing alphas: the rewrite with named steps and the description, then the
//! re-simulation that proves the rewrite is the same alpha. The draft itself is JSON owned by
//! `pw-auto`; the store keeps it with the state of the work.

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::{Result, Store, now_ms};

/// One alpha's write-up as stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteupRow {
    pub alpha_id: String,
    /// `drafted`, `queued`, `failed`, `mismatch`, `described` or `ready`.
    pub state: String,
    pub draft: serde_json::Value,
    pub from_ai: bool,
    /// Why the AI did not write it, or what it could not settle.
    pub note: Option<String>,
    /// The rewritten code that was queued.
    pub code: Option<String>,
    pub trial_id: Option<String>,
    /// The re-simulated alpha, once BRAIN created it.
    pub new_alpha_id: Option<String>,
    /// What happened at the last step (the comparison, an error).
    pub detail: Option<serde_json::Value>,
    pub created_at: i64,
    pub updated_at: i64,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WriteupRow> {
    let draft: String = r.get(2)?;
    let detail: Option<String> = r.get(8)?;
    Ok(WriteupRow {
        alpha_id: r.get(0)?,
        state: r.get(1)?,
        draft: serde_json::from_str(&draft).unwrap_or(serde_json::Value::Null),
        from_ai: r.get::<_, i64>(3)? != 0,
        note: r.get(4)?,
        code: r.get(5)?,
        trial_id: r.get(6)?,
        new_alpha_id: r.get(7)?,
        detail: detail.and_then(|d| serde_json::from_str(&d).ok()),
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
    })
}

const COLUMNS: &str =
    "alpha_id, state, draft, from_ai, note, code, trial_id, new_alpha_id, detail, created_at, updated_at";

impl Store {
    /// The write-up of an alpha, if one was started.
    pub fn writeup(&self, alpha_id: &str) -> Result<Option<WriteupRow>> {
        Ok(self
            .read()
            .query_row(
                &format!("SELECT {COLUMNS} FROM alpha_writeup WHERE alpha_id = ?1"),
                [alpha_id],
                row,
            )
            .optional()?)
    }

    /// Write-ups in these states, most recently changed first.
    pub fn writeups_in(&self, states: &[&str]) -> Result<Vec<WriteupRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM alpha_writeup ORDER BY updated_at DESC"
        ))?;
        let rows = stmt.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter(|w| states.is_empty() || states.contains(&w.state.as_str()))
            .collect())
    }

    /// Saves a (new or edited) draft: the write-up starts again from `drafted`.
    pub fn put_writeup_draft(
        &self,
        alpha_id: &str,
        draft: &serde_json::Value,
        from_ai: bool,
        note: Option<&str>,
    ) -> Result<()> {
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO alpha_writeup (alpha_id, state, draft, from_ai, note, created_at, updated_at)
             VALUES (?1, 'drafted', ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(alpha_id) DO UPDATE SET state = 'drafted', draft = excluded.draft,
                 from_ai = excluded.from_ai, note = excluded.note, code = NULL, trial_id = NULL,
                 new_alpha_id = NULL, detail = NULL, updated_at = excluded.updated_at",
            params![alpha_id, draft.to_string(), from_ai as i64, note, now],
        )?;
        Ok(())
    }

    /// Records that the rewritten code was queued as `trial_id`.
    pub fn set_writeup_queued(&self, alpha_id: &str, code: &str, trial_id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE alpha_writeup SET state = 'queued', code = ?2, trial_id = ?3, new_alpha_id = NULL,
                 detail = NULL, updated_at = ?4 WHERE alpha_id = ?1",
            params![alpha_id, code, trial_id, now_ms()],
        )?;
        Ok(())
    }

    /// Moves a write-up on: its state, the re-simulated alpha when known, and what happened.
    pub fn set_writeup_state(
        &self,
        alpha_id: &str,
        state: &str,
        new_alpha_id: Option<&str>,
        detail: Option<&serde_json::Value>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE alpha_writeup SET state = ?2, new_alpha_id = COALESCE(?3, new_alpha_id),
                 detail = ?4, updated_at = ?5 WHERE alpha_id = ?1",
            params![
                alpha_id,
                state,
                new_alpha_id,
                detail.map(|d| d.to_string()),
                now_ms()
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn a_writeup_moves_through_its_states_and_an_edit_starts_it_again() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.writeup("A1").unwrap().is_none());
        s.put_writeup_draft("A1", &json!({"title": "Spread"}), true, None)
            .unwrap();
        let w = s.writeup("A1").unwrap().unwrap();
        assert_eq!(w.state, "drafted");
        assert!(w.from_ai);
        assert_eq!(w.draft["title"], "Spread");
        s.set_writeup_queued("A1", "x = rank(close);\nx", "T1").unwrap();
        s.set_writeup_state("A1", "described", Some("A2"), Some(&json!({"same": true})))
            .unwrap();
        let w = s.writeup("A1").unwrap().unwrap();
        assert_eq!(
            (w.state.as_str(), w.trial_id.as_deref()),
            ("described", Some("T1"))
        );
        assert_eq!(w.new_alpha_id.as_deref(), Some("A2"));
        assert_eq!(s.writeups_in(&["described"]).unwrap().len(), 1);
        assert!(s.writeups_in(&["queued"]).unwrap().is_empty());
        // Editing the draft starts again.
        s.put_writeup_draft("A1", &json!({"title": "Peak"}), false, Some("edited"))
            .unwrap();
        let w = s.writeup("A1").unwrap().unwrap();
        assert_eq!(w.state, "drafted");
        assert!(w.trial_id.is_none() && w.new_alpha_id.is_none() && w.code.is_none());
    }
}
