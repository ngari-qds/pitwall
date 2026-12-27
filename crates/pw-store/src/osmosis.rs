//! What Osmosis allocation needs from the alpha mirror: submitted alphas per scope with their OS
//! start, turnover, investability ratio and current points.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::catalog::ScopeKey;
use crate::{Result, Store};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AllocationReview {
    pub snapshot: BTreeMap<String, i64>,
    pub expected: BTreeMap<String, i64>,
    pub in_flight: Option<(String, u32)>,
    pub completed_writes: Vec<(String, u32)>,
    pub verified: bool,
}

pub struct OsmosisLease<'a> {
    store: &'a Store,
    scope: String,
    owner: String,
}

impl OsmosisLease<'_> {
    pub fn renew(&self) -> Result<()> {
        let n = self.store.conn().execute("UPDATE osmosis_scope_lease SET expires_at = ?3 WHERE scope = ?1 AND owner = ?2", params![self.scope, self.owner, crate::now_ms() + 900_000])?;
        if n == 0 { return Err(crate::StoreError::Refused("Osmosis write lease was lost; review the live holdings again".into())); }
        Ok(())
    }
}

impl Drop for OsmosisLease<'_> {
    fn drop(&mut self) {
        let _ = self.store.conn().execute("DELETE FROM osmosis_scope_lease WHERE scope = ?1 AND owner = ?2", params![self.scope, self.owner]);
    }
}

/// A submitted alpha as the allocator sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsmosisAlpha {
    pub alpha_id: String,
    /// `YYYY-MM-DD`, from BRAIN's OS start date.
    pub os_start: Option<String>,
    pub sharpe: Option<f64>,
    pub turnover: Option<f64>,
    /// Investability-constrained Sharpe over IS Sharpe, when BRAIN reported both.
    pub investability_ratio: Option<f64>,
    /// Points BRAIN reports for this alpha now.
    pub current_points: Option<i64>,
    pub has_pnl: bool,
    /// `REGULAR` or `SUPER`: regular alphas are what Osmosis allocates; SuperAlphas only when you
    /// include them.
    pub kind: String,
}

/// A scope with submitted alphas. Osmosis allocates per region and delay: alphas in different
/// universes of one region and delay share a scope, so its key's universe is empty.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsmosisScope {
    pub scope: ScopeKey,
    pub label: String,
    /// The universes its alphas are in.
    pub universes: Vec<String>,
    pub alphas: i64,
    pub with_pnl: i64,
    pub current_points: i64,
    /// Live regular alphas, and how many of them have daily PnL.
    pub regular: i64,
    pub regular_with_pnl: i64,
    /// Live SuperAlphas, and how many of them have daily PnL.
    pub supers: i64,
    pub super_with_pnl: i64,
}

/// `EQUITY·USA·1` for a region-and-delay scope (a scope with a universe keeps its full label).
pub fn osmosis_label(scope: &ScopeKey) -> String {
    if scope.universe.is_empty() {
        format!("{}·{}·{}", scope.instrument_type, scope.region, scope.delay)
    } else {
        scope.label()
    }
}

impl Store {
    pub fn osmosis_lease(&self, scope: &ScopeKey) -> Result<OsmosisLease<'_>> {
        let scope = format!("{}|{}|{}", scope.instrument_type, scope.region, scope.delay);
        let owner = crate::new_id();
        let now = crate::now_ms();
        let n = self.conn().execute("INSERT INTO osmosis_scope_lease (scope,owner,expires_at) VALUES (?1,?2,?3)
            ON CONFLICT(scope) DO UPDATE SET owner=excluded.owner, expires_at=excluded.expires_at WHERE expires_at <= ?4",
            params![scope, owner, now + 900_000, now])?;
        if n == 0 { return Err(crate::StoreError::Refused("This scope already has an Osmosis operation in progress".into())); }
        Ok(OsmosisLease { store: self, scope, owner })
    }

    pub fn osmosis_review(&self, plan_id: &str) -> Result<Option<AllocationReview>> {
        let json: Option<String> = self.read().query_row("SELECT progress_json FROM osmosis_review WHERE plan_id = ?1", [plan_id], |r| r.get(0)).optional()?;
        json.map(|value| crate::from_json(&value)).transpose()
    }

    pub fn save_osmosis_review(&self, plan_id: &str, review: &AllocationReview) -> Result<()> {
        let updated = self.conn().execute("INSERT INTO osmosis_review (plan_id,progress_json)
            SELECT id, ?2 FROM osmosis_plan WHERE id = ?1 AND deleted_at IS NULL AND status = 'draft'
            ON CONFLICT(plan_id) DO UPDATE SET progress_json=excluded.progress_json", params![plan_id, crate::to_json(review)?])?;
        if updated == 0 {
            return Err(crate::StoreError::Refused("Only an open draft can be reviewed or applied".into()));
        }
        Ok(())
    }

    /// Scopes (region and delay, every universe in them) that hold submitted alphas.
    pub fn osmosis_scopes(&self, pnl_series: &str) -> Result<Vec<OsmosisScope>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT COALESCE(a.instrument_type, 'EQUITY'), a.region, a.delay, COUNT(*),
                    SUM(CASE WHEN s.alpha_id IS NULL THEN 0 ELSE 1 END),
                    COALESCE(SUM(CAST(json_extract(a.raw_json, '$.osmosisPoints') AS INTEGER)), 0),
                    group_concat(DISTINCT upper(COALESCE(a.universe, ''))),
                    SUM(upper(COALESCE(a.type, 'REGULAR')) <> 'SUPER'),
                    SUM(upper(COALESCE(a.type, 'REGULAR')) <> 'SUPER' AND s.alpha_id IS NOT NULL),
                    SUM(upper(COALESCE(a.type, 'REGULAR')) = 'SUPER'),
                    SUM(upper(COALESCE(a.type, 'REGULAR')) = 'SUPER' AND s.alpha_id IS NOT NULL)
             FROM alpha a LEFT JOIN alpha_series s ON s.alpha_id = a.alpha_id AND s.name = ?1
             WHERE a.status = 'ACTIVE' AND a.region IS NOT NULL AND a.delay IS NOT NULL
               AND replace(upper(trim(COALESCE(json_extract(a.raw_json, '$.settings.simulationMode'), ''))), '-', '_') NOT IN ('FAST', 'FAST_D1')
               AND NOT EXISTS (SELECT 1 FROM json_each(a.tags_json) WHERE replace(upper(trim(value)), '-', '_') = 'FAST_D1')
             GROUP BY 1, 2, 3 ORDER BY COUNT(*) DESC",
        )?;
        let rows = stmt
            .query_map([pnl_series], |r| {
                let scope = ScopeKey::new(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u8,
                    "",
                );
                let mut universes: Vec<String> = r
                    .get::<_, Option<String>>(6)?
                    .unwrap_or_default()
                    .split(',')
                    .filter(|u| !u.is_empty())
                    .map(str::to_string)
                    .collect();
                universes.sort();
                Ok(OsmosisScope {
                    label: osmosis_label(&scope),
                    scope,
                    universes,
                    alphas: r.get(3)?,
                    with_pnl: r.get(4)?,
                    current_points: r.get(5)?,
                    regular: r.get(7)?,
                    regular_with_pnl: r.get(8)?,
                    supers: r.get(9)?,
                    super_with_pnl: r.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Submitted alphas in one scope (every universe when the scope's universe is empty).
    pub fn osmosis_alphas(&self, scope: &ScopeKey, pnl_series: &str) -> Result<Vec<OsmosisAlpha>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, a.os_start_date,
                    m.sharpe, m.turnover, ic.sharpe,
                    CAST(json_extract(a.raw_json, '$.osmosisPoints') AS INTEGER),
                    s.alpha_id IS NOT NULL,
                    CASE WHEN upper(COALESCE(a.type, 'REGULAR')) = 'SUPER' THEN 'SUPER' ELSE 'REGULAR' END
             FROM alpha a
             LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             LEFT JOIN alpha_metric ic ON ic.alpha_id = a.alpha_id AND ic.period = 'ic'
             LEFT JOIN alpha_series s ON s.alpha_id = a.alpha_id AND s.name = ?5
             WHERE a.status = 'ACTIVE' AND upper(a.region) = ?1 AND a.delay = ?2
               AND (?3 = '' OR upper(a.universe) = ?3)
               AND upper(COALESCE(a.instrument_type, 'EQUITY')) = ?4
               -- Fast-D1 (fast-simulation) alphas cannot hold osmosis points; BRAIN rejects them.
               AND replace(upper(trim(COALESCE(json_extract(a.raw_json, '$.settings.simulationMode'), ''))), '-', '_') NOT IN ('FAST', 'FAST_D1')
               AND NOT EXISTS (SELECT 1 FROM json_each(a.tags_json) WHERE replace(upper(trim(value)), '-', '_') = 'FAST_D1')
             ORDER BY upper(COALESCE(a.type, 'REGULAR')) = 'SUPER', a.alpha_id",
        )?;
        let rows = stmt
            .query_map(
                params![
                    scope.region,
                    scope.delay,
                    scope.universe,
                    scope.instrument_type,
                    pnl_series
                ],
                |r| {
                    let sharpe: Option<f64> = r.get(2)?;
                    let ic: Option<f64> = r.get(4)?;
                    Ok(OsmosisAlpha {
                        alpha_id: r.get(0)?,
                        os_start: r.get(1)?,
                        sharpe,
                        turnover: r.get(3)?,
                        investability_ratio: match (ic, sharpe) {
                            (Some(i), Some(s)) if s.abs() > 1e-9 => Some(i / s),
                            _ => None,
                        },
                        current_points: r.get(5)?,
                        has_pnl: r.get(6)?,
                        kind: r.get(7)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every alpha holding osmosis points in a region-and-delay scope right now, whatever its
    /// status. `osmosis_alphas` lists only ACTIVE alphas because the allocation picks from them,
    /// but a scope's 100,000-point budget can be held by an alpha decommissioned since it was
    /// allocated. Clearing must zero every holder or the next allocation overshoots the cap and
    /// the count reads low (70 shown while 75 hold points). Universe is matched only when the
    /// scope pins one, since points are a region-and-delay budget shared across universes.
    pub fn point_holders(&self, scope: &ScopeKey) -> Result<Vec<(String, i64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, CAST(json_extract(a.raw_json, '$.osmosisPoints') AS INTEGER) AS pts
             FROM alpha a
             WHERE upper(a.region) = ?1 AND a.delay = ?2
               AND (?3 = '' OR upper(a.universe) = ?3)
               AND upper(COALESCE(a.instrument_type, 'EQUITY')) = ?4
               AND CAST(json_extract(a.raw_json, '$.osmosisPoints') AS INTEGER) > 0
             ORDER BY a.alpha_id",
        )?;
        let rows = stmt
            .query_map(
                params![scope.region, scope.delay, scope.universe, scope.instrument_type],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records points set through the API in the local mirror, so the next comparison starts from
    /// them (the next alpha sync confirms).
    pub fn set_osmosis_points(&self, alpha_id: &str, points: Option<i64>) -> Result<()> {
        self.conn().execute(
            "UPDATE alpha SET raw_json = json_set(raw_json, '$.osmosisPoints', ?2) WHERE alpha_id = ?1",
            params![alpha_id, points],
        )?;
        Ok(())
    }
}
