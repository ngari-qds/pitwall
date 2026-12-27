//! What this account may use, as BRAIN last reported it (`OPTIONS /simulations`), and how much of
//! the catalog is stored for each scope. Nothing here is assumed: an account sees only its own
//! regions, delays, universes and neutralizations.

use std::collections::HashMap;

use pw_brain::SettingsSchema;
use rusqlite::params;
use serde::Serialize;

use crate::catalog::ScopeKey;
use crate::{Result, Store, from_json, now_ms, to_json};

const SCHEMA_KEY: &str = "brain.settingsSchema";
const SCHEMA_AT_KEY: &str = "brain.settingsSchema.fetchedAt";

/// One (instrument type, region, delay) the account may simulate.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessRow {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universes: Vec<String>,
    pub neutralizations: Vec<String>,
    pub fetched_at: i64,
}

/// How much of the catalog is stored for one scope.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeStatus {
    pub scope: ScopeKey,
    pub label: String,
    pub datasets: i64,
    pub fields: i64,
    pub categories: Vec<String>,
    pub datasets_fetched_at: Option<i64>,
    pub fields_fetched_at: Option<i64>,
    /// Your mirrored alphas in this scope, and how many have daily PnL.
    pub alphas: i64,
    pub alphas_with_pnl: i64,
}

impl Store {
    /// Stores the account's settings schema and the access it implies (replacing the previous one).
    pub fn save_settings_schema(&self, schema: &SettingsSchema) -> Result<usize> {
        let now = now_ms();
        let access = schema.access();
        self.tx(|tx| {
            tx.execute("DELETE FROM settings_options", [])?;
            for a in &access {
                tx.execute(
                    "INSERT INTO settings_options (instrument_type, region, delay, universes_json, neutralizations_json, fetched_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![a.instrument_type, a.region, a.delay, to_json(&a.universes)?, to_json(&a.neutralizations)?, now],
                )?;
            }
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![SCHEMA_KEY, to_json(&schema.to_value())?],
            )?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![SCHEMA_AT_KEY, now.to_string()],
            )?;
            Ok(())
        })?;
        Ok(access.len())
    }

    /// The account's settings schema, if fetched.
    pub fn settings_schema(&self) -> Result<Option<SettingsSchema>> {
        Ok(self
            .meta(SCHEMA_KEY)?
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| SettingsSchema::from_options(&v)))
    }

    /// When the access was last fetched.
    pub fn access_fetched_at(&self) -> Result<Option<i64>> {
        Ok(self.meta(SCHEMA_AT_KEY)?.and_then(|s| s.parse().ok()))
    }

    pub fn access(&self) -> Result<Vec<AccessRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT instrument_type, region, delay, universes_json, neutralizations_json, fetched_at
             FROM settings_options ORDER BY instrument_type, region, delay DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(it, region, delay, u, n, at)| {
                Ok(AccessRow {
                    instrument_type: it,
                    region,
                    delay: u8::try_from(delay).unwrap_or(0),
                    universes: from_json(&u)?,
                    neutralizations: from_json(&n)?,
                    fetched_at: at,
                })
            })
            .collect()
    }

    /// Every scope (instrument type, region, delay, universe) the account may use.
    pub fn accessible_scopes(&self) -> Result<Vec<ScopeKey>> {
        Ok(self
            .access()?
            .into_iter()
            .flat_map(|a| {
                a.universes
                    .iter()
                    .map(|u| ScopeKey::new(&a.instrument_type, &a.region, a.delay, u))
                    .collect::<Vec<_>>()
            })
            .collect())
    }

    /// `Some(true/false)` once access is known; `None` before the first fetch.
    pub fn may_use(&self, scope: &ScopeKey) -> Result<Option<bool>> {
        let access = self.access()?;
        if access.is_empty() {
            return Ok(None);
        }
        Ok(Some(access.iter().any(|a| {
            a.instrument_type.eq_ignore_ascii_case(&scope.instrument_type)
                && a.region.eq_ignore_ascii_case(&scope.region)
                && a.delay == scope.delay
                && a.universes
                    .iter()
                    .any(|u| u.eq_ignore_ascii_case(&scope.universe))
        })))
    }

    /// Neutralizations the account may use in a region and delay.
    pub fn neutralizations_for(&self, instrument_type: &str, region: &str, delay: u8) -> Result<Vec<String>> {
        Ok(self
            .access()?
            .into_iter()
            .find(|a| {
                a.instrument_type.eq_ignore_ascii_case(instrument_type)
                    && a.region.eq_ignore_ascii_case(region)
                    && a.delay == delay
            })
            .map(|a| a.neutralizations)
            .unwrap_or_default())
    }

    /// Catalog and alpha coverage for every accessible scope (and any scope with stored data).
    pub fn scope_status(&self) -> Result<Vec<ScopeStatus>> {
        let mut scopes = self.accessible_scopes()?;
        for s in self.catalog_scopes()? {
            if !scopes.contains(&s) {
                scopes.push(s);
            }
        }
        let conn = self.read();
        // The normalized predicates in the per-scope form cannot use alpha_by_scope.
        // Group once so opening Data does not rescan the entire alpha mirror for every scope.
        let mut alpha_stmt = conn.prepare(
            "SELECT upper(COALESCE(a.instrument_type, 'EQUITY')), upper(a.region), a.delay, upper(a.universe),
                    COUNT(*), COUNT(s.alpha_id)
             FROM alpha a LEFT JOIN alpha_series s ON s.alpha_id = a.alpha_id AND s.name = 'pnl'
             WHERE a.region IS NOT NULL AND a.delay IS NOT NULL AND a.universe IS NOT NULL
             GROUP BY 1, 2, 3, 4",
        )?;
        let alpha_counts = alpha_stmt
            .query_map([], |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?),
                    (r.get::<_, i64>(4)?, r.get::<_, i64>(5)?),
                ))
            })?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        let mut out = Vec::new();
        for scope in scopes {
            let p = params![scope.instrument_type, scope.region, scope.delay, scope.universe];
            let (datasets, ds_at): (i64, Option<i64>) = conn.query_row(
                "SELECT COUNT(*), MAX(fetched_at) FROM dataset_availability
                 WHERE instrument_type = ?1 AND region = ?2 AND delay = ?3 AND universe = ?4",
                p,
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let (fields, f_at): (i64, Option<i64>) = conn.query_row(
                "SELECT COUNT(*), MAX(fetched_at) FROM datafield_availability
                 WHERE instrument_type = ?1 AND region = ?2 AND delay = ?3 AND universe = ?4",
                p,
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            let mut stmt = conn.prepare(
                "SELECT DISTINCT d.category FROM dataset_availability a JOIN dataset d ON d.id = a.dataset_id
                 WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4 AND d.category IS NOT NULL
                 ORDER BY 1",
            )?;
            let categories = stmt
                .query_map(p, |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let (alphas, with_pnl) = alpha_counts
                .get(&(scope.instrument_type.clone(), scope.region.clone(), i64::from(scope.delay), scope.universe.clone()))
                .copied()
                .unwrap_or_default();
            out.push(ScopeStatus {
                label: scope.label(),
                scope,
                datasets,
                fields,
                categories,
                datasets_fetched_at: ds_at,
                fields_fetched_at: f_at,
                alphas,
                alphas_with_pnl: with_pnl,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn access_comes_only_from_the_schema() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path().join("t.db")).unwrap();
        assert!(s.access().unwrap().is_empty());
        assert_eq!(
            s.may_use(&ScopeKey::new("EQUITY", "USA", 1, "TOP3000")).unwrap(),
            None
        );
        let schema = SettingsSchema::from_options(&json!({"actions": {"POST": {"settings": {"children": {
            "instrumentType": {"choices": [{"value": "EQUITY"}]},
            "region": {"choices": {"instrumentType": {"EQUITY": [{"value": "EUR"}]}}},
            "delay": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": 1}]}}}}},
            "universe": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": "TOP2500"}, {"value": "TOP1200"}]}}}}},
            "neutralization": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": "COUNTRY"}]}}}}}
        }}}}}))
        .unwrap();
        assert_eq!(s.save_settings_schema(&schema).unwrap(), 1);
        assert_eq!(s.accessible_scopes().unwrap().len(), 2);
        assert_eq!(
            s.may_use(&ScopeKey::new("EQUITY", "EUR", 1, "TOP1200")).unwrap(),
            Some(true)
        );
        assert_eq!(
            s.may_use(&ScopeKey::new("EQUITY", "USA", 1, "TOP3000")).unwrap(),
            Some(false)
        );
        assert_eq!(
            s.neutralizations_for("EQUITY", "EUR", 1).unwrap(),
            vec!["COUNTRY"]
        );
        assert_eq!(s.settings_schema().unwrap().unwrap(), schema);
        s.tx(|tx| {
            tx.execute_batch(
                "INSERT INTO alpha (alpha_id, instrument_type, region, delay, universe, raw_json, synced_at) VALUES
                    ('legacy', NULL, 'eur', 1, 'top1200', '{}', 0),
                    ('current', 'EQUITY', 'EUR', 1, 'TOP1200', '{}', 0),
                    ('other', 'FUTURES', 'EUR', 1, 'TOP1200', '{}', 0);
                 INSERT INTO alpha_series (alpha_id, name, first_day, last_day, points, days, data, source, fetched_at)
                    VALUES ('legacy', 'pnl', 1, 1, 1, zeroblob(4), zeroblob(8), 'test', 1),
                           ('current', 'turnover', 1, 1, 1, zeroblob(4), zeroblob(8), 'test', 1);",
            )?;
            Ok(())
        }).unwrap();
        let scopes = s.scope_status().unwrap();
        assert_eq!(scopes.len(), 2);
        let covered = scopes.iter().find(|s| s.scope.universe == "TOP1200").unwrap();
        assert_eq!((covered.alphas, covered.alphas_with_pnl), (2, 1));
        assert!(s.access_fetched_at().unwrap().is_some());
    }
}
