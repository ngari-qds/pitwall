//! Your edits to the rulebook, and the check limits BRAIN has reported (which the rulebook is
//! compared against to find stale entries).

use rusqlite::params;
use serde::Serialize;
use serde_json::Value;

use crate::{Result, SqlResultExt, Store, from_json, new_id, now_ms, to_json};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleEdit {
    pub id: String,
    pub rule_id: String,
    /// `null` returns the entry to the shipped value.
    pub value: Value,
    pub reason: String,
    pub at: i64,
}

/// A limit BRAIN reported for one check, in one region and delay.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedLimit {
    pub region: String,
    pub delay: u8,
    pub check: String,
    pub limit: f64,
    /// Alphas whose checks reported it.
    pub alphas: u32,
    pub latest: i64,
}

impl Store {
    pub fn add_rule_edit(&self, rule_id: &str, value: &Value, reason: &str) -> Result<RuleEdit> {
        let e = RuleEdit {
            id: new_id(),
            rule_id: rule_id.into(),
            value: value.clone(),
            reason: reason.trim().into(),
            at: now_ms(),
        };
        self.conn()
            .execute(
                "INSERT INTO rule_override (id, rule_id, value_json, reason, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![e.id, e.rule_id, to_json(&e.value)?, e.reason, e.at],
            )
            .refusable()?;
        Ok(e)
    }

    /// Every edit, oldest first.
    pub fn rule_edits(&self) -> Result<Vec<RuleEdit>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT id, rule_id, value_json, reason, at FROM rule_override ORDER BY at, id")?;
        let rows: Vec<(String, String, String, String, i64)> = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(id, rule_id, v, reason, at)| {
                Ok(RuleEdit {
                    id,
                    rule_id,
                    value: from_json(&v)?,
                    reason,
                    at,
                })
            })
            .collect()
    }

    /// The edit in force for each entry (the latest one, unless it reset the entry).
    pub fn rule_overrides(&self) -> Result<Vec<RuleEdit>> {
        let mut latest: Vec<RuleEdit> = Vec::new();
        for e in self.rule_edits()? {
            latest.retain(|x| x.rule_id != e.rule_id);
            latest.push(e);
        }
        Ok(latest.into_iter().filter(|e| !e.value.is_null()).collect())
    }

    /// Limits BRAIN's checks reported for your alphas, per region, delay and check.
    pub fn observed_limits(&self) -> Result<Vec<ObservedLimit>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.region, a.delay, c.name, c.limit_value, COUNT(*), MAX(c.fetched_at)
             FROM alpha_check c JOIN alpha a ON a.alpha_id = c.alpha_id
             WHERE c.limit_value IS NOT NULL AND a.region IS NOT NULL AND a.delay IS NOT NULL
             GROUP BY a.region, a.delay, c.name, c.limit_value
             ORDER BY a.region, a.delay, c.name, MAX(c.fetched_at) DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ObservedLimit {
                    region: r.get(0)?,
                    delay: r.get(1)?,
                    check: r.get(2)?,
                    limit: r.get(3)?,
                    alphas: r.get(4)?,
                    latest: r.get(5)?,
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
    use serde_json::json;

    #[test]
    fn the_latest_edit_stands_and_null_resets() {
        let s = Store::open_in_memory().unwrap();
        s.add_rule_edit("sharpe.d1", &json!(1.3), "BRAIN says 1.3 now")
            .unwrap();
        s.add_rule_edit("sharpe.d1", &json!(1.35), "again").unwrap();
        s.add_rule_edit("fitness.d1", &json!(1.1), "").unwrap();
        let o = s.rule_overrides().unwrap();
        assert_eq!(o.len(), 2);
        assert_eq!(
            o.iter().find(|e| e.rule_id == "sharpe.d1").unwrap().value,
            json!(1.35)
        );
        s.add_rule_edit("sharpe.d1", &Value::Null, "back to the shipped value")
            .unwrap();
        assert_eq!(s.rule_overrides().unwrap().len(), 1);
        assert_eq!(s.rule_edits().unwrap().len(), 4, "history is kept");
    }
}
