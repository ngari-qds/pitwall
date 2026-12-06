//! Waivers on the pre-submission checklist: an item that is not green, accepted with a written
//! reason. Append-only; the database refuses edits and deletes.

use rusqlite::params;
use serde::Serialize;

use crate::{Result, SqlResultExt, Store, StoreError, new_id, now_ms};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiver {
    pub id: String,
    pub alpha_id: String,
    /// The checklist item's key, for example `deflated` or `plateau`.
    pub item: String,
    pub reason: String,
    pub at: i64,
}

impl Store {
    /// Records that a checklist item is accepted as it is, and why.
    pub fn add_waiver(&self, alpha_id: &str, item: &str, reason: &str) -> Result<Waiver> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(StoreError::Invalid("a waiver needs a written reason".into()));
        }
        let w = Waiver {
            id: new_id(),
            alpha_id: alpha_id.into(),
            item: item.into(),
            reason: reason.into(),
            at: now_ms(),
        };
        self.conn()
            .execute(
                "INSERT INTO submission_waiver (id, alpha_id, item, reason, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![w.id, w.alpha_id, w.item, w.reason, w.at],
            )
            .refusable()?;
        Ok(w)
    }

    /// Every waiver on an alpha, oldest first.
    pub fn waivers(&self, alpha_id: &str) -> Result<Vec<Waiver>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, alpha_id, item, reason, at FROM submission_waiver WHERE alpha_id = ?1 ORDER BY at, id",
        )?;
        let rows = stmt
            .query_map([alpha_id], |r| {
                Ok(Waiver {
                    id: r.get(0)?,
                    alpha_id: r.get(1)?,
                    item: r.get(2)?,
                    reason: r.get(3)?,
                    at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn waivers_need_a_reason_and_stay_as_written() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.add_waiver("A1", "deflated", "  ").is_err());
        let w = s
            .add_waiver("A1", "deflated", " one idea, three windows ")
            .unwrap();
        assert_eq!(w.reason, "one idea, three windows");
        s.add_waiver("A1", "deflated", "looked again").unwrap();
        assert_eq!(s.waivers("A1").unwrap().len(), 2);
        assert!(s.waivers("A2").unwrap().is_empty());
        let conn = s.conn();
        assert!(
            conn.execute("UPDATE submission_waiver SET reason = 'x'", [])
                .is_err()
        );
        assert!(conn.execute("DELETE FROM submission_waiver", []).is_err());
    }
}
