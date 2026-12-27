//! Archetypes (idea templates with an economic rationale), lessons (verified findings with
//! evidence), Osmosis plans and the AI crew's role settings.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

/// An idea template. `template` uses `{slot}` placeholders described by `slots`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Archetype {
    pub id: String,
    pub version: i64,
    pub name: String,
    pub template: String,
    pub slots: Value,
    pub rationale: String,
    pub expected_sign: Option<i64>,
    pub horizon: Option<String>,
    /// `singleField`, `singleDataset` or `crossDataset`.
    pub structure: String,
    pub categories: Vec<String>,
    pub builtin: bool,
    pub enabled: bool,
    #[serde(default)]
    pub deleted_at: Option<i64>,
    #[serde(default)]
    pub created_at: i64,
    /// `builtin`, `yours` or `learned` (from a candidate that passed the local gates).
    #[serde(default = "yours")]
    pub origin: String,
    /// The candidate a learned template came from.
    #[serde(default)]
    pub learned_from: Option<String>,
}

fn yours() -> String {
    "yours".into()
}

/// How a template has done: its candidates in campaigns and its uses in the Workbench together.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateStats {
    pub archetype_id: String,
    /// Candidates and Workbench simulations made from it.
    pub tries: i64,
    /// Those with an in-sample Sharpe.
    pub simulated: i64,
    /// Candidates that passed the local gates, and Workbench simulations with Sharpe ≥ 1.25 and
    /// fitness ≥ 1.
    pub hits: i64,
    pub best_sharpe: Option<f64>,
    pub mean_sharpe: Option<f64>,
    pub last_used: Option<i64>,
    /// The same per data category, best first.
    pub by_category: Vec<CategoryStats>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryStats {
    pub category: String,
    pub tries: i64,
    pub hits: i64,
    pub best_sharpe: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lesson {
    pub id: String,
    pub statement: String,
    pub evidence: Value,
    pub scope: Value,
    /// `proposed`, `verified` or `retired`.
    pub status: String,
    /// `librarian`, `miner` or `you`.
    pub source: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsmosisPlan {
    pub id: String,
    pub lock_date: String,
    pub method: String,
    pub params: Value,
    pub allocations: Value,
    pub metrics: Value,
    pub status: String,
    pub applied_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub review: Option<OsmosisReviewStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsmosisReviewStatus {
    pub completed_writes: u32,
    pub interrupted_write: bool,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiRole {
    pub role: String,
    pub enabled: bool,
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Token budget per call.
    pub budget: Option<i64>,
}

impl Store {
    // ── Archetypes ───────────────────────────────────────────────────────────────────────────────

    /// The latest version of every archetype not deleted (enabled or not).
    pub fn archetypes(&self) -> Result<Vec<Archetype>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT a.id, a.version, a.name, a.template, a.slots_json, a.rationale, a.expected_sign, a.horizon,
                    a.structure, a.categories_json, a.builtin, a.enabled, a.deleted_at, a.created_at,
                    a.origin, a.learned_from
             FROM archetype a
             WHERE a.version = (SELECT MAX(version) FROM archetype b WHERE b.id = a.id) AND a.deleted_at IS NULL
             ORDER BY a.builtin DESC, a.name",
        )?;
        let rows = stmt
            .query_map([], archetype_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(archetype_finish).collect()
    }

    pub fn archetype(&self, id: &str, version: Option<i64>) -> Result<Archetype> {
        let raw = self
            .read()
            .query_row(
                "SELECT id, version, name, template, slots_json, rationale, expected_sign, horizon, structure,
                        categories_json, builtin, enabled, deleted_at, created_at, origin, learned_from
                 FROM archetype WHERE id = ?1 AND (?2 IS NULL OR version = ?2) ORDER BY version DESC LIMIT 1",
                params![id, version],
                archetype_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("archetype {id}")))?;
        archetype_finish(raw)
    }

    /// Saves an archetype. A new id starts at version 1; an existing id gets a new version, so
    /// campaigns keep the version they ran with. Returns the version written.
    pub fn save_archetype(&self, a: &Archetype) -> Result<i64> {
        if !matches!(
            a.structure.as_str(),
            "singleField" | "singleDataset" | "crossDataset"
        ) {
            return Err(StoreError::Invalid(format!("unknown structure {}", a.structure)));
        }
        if a.name.trim().is_empty() || a.template.trim().is_empty() || a.rationale.trim().is_empty() {
            return Err(StoreError::Invalid(
                "an archetype needs a name, a template and a rationale".into(),
            ));
        }
        let next: i64 = self.conn().query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM archetype WHERE id = ?1",
            [&a.id],
            |r| r.get(0),
        )?;
        self.conn().execute(
            "INSERT INTO archetype (id, version, name, template, slots_json, rationale, expected_sign, horizon, structure,
                categories_json, builtin, enabled, created_at, origin, learned_from)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                a.id,
                next,
                a.name,
                a.template,
                to_json(&a.slots)?,
                a.rationale,
                a.expected_sign,
                a.horizon,
                a.structure,
                to_json(&a.categories)?,
                a.builtin,
                a.enabled,
                now_ms(),
                if a.builtin {
                    "builtin"
                } else if a.origin == "learned" {
                    "learned"
                } else {
                    "yours"
                },
                a.learned_from
            ],
        )?;
        Ok(next)
    }

    /// Records that a Workbench simulation filled a template, so its result counts for the template.
    pub fn record_template_use(
        &self,
        trial_id: &str,
        archetype_id: &str,
        version: i64,
        bindings: &Value,
        category: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO template_use (trial_id, archetype_id, archetype_version, bindings_json, category, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![trial_id, archetype_id, version, to_json(bindings)?, category, now_ms()],
        )?;
        Ok(())
    }

    /// Whether a learned template already came from this candidate.
    pub fn learned_from(&self, candidate_id: &str) -> Result<bool> {
        let n: i64 = self.read().query_row(
            "SELECT COUNT(*) FROM archetype WHERE learned_from = ?1",
            [candidate_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    /// Every template's record: campaign candidates (by their template arm) and Workbench uses.
    pub fn template_stats(&self) -> Result<Vec<TemplateStats>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT c.archetype_id,
                    CASE WHEN instr(c.arm, '|') > 0 THEN substr(c.arm, instr(c.arm, '|') + 1) END,
                    CAST(json_extract(c.metrics_json, '$.sharpe') AS REAL),
                    c.stage IN ('local', 'robust', 'shortlisted', 'described', 'submitted'),
                    c.updated_at
             FROM candidate c
             WHERE c.archetype_id IS NOT NULL AND c.arm NOT LIKE 'g:%' AND c.arm NOT LIKE 'm:%'
             UNION ALL
             SELECT u.archetype_id, u.category, m.sharpe,
                    COALESCE(m.sharpe >= 1.25 AND COALESCE(m.fitness, 0) >= 1.0, 0),
                    u.created_at
             FROM template_use u JOIN trial t ON t.id = u.trial_id
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut by_id: std::collections::BTreeMap<String, (TemplateStats, f64)> =
            std::collections::BTreeMap::new();
        let mut cats: std::collections::BTreeMap<(String, String), CategoryStats> =
            std::collections::BTreeMap::new();
        for (id, cat, sharpe, hit, at) in rows {
            let (s, sum) = by_id.entry(id.clone()).or_insert_with(|| {
                (
                    TemplateStats {
                        archetype_id: id.clone(),
                        ..TemplateStats::default()
                    },
                    0.0,
                )
            });
            s.tries += 1;
            s.hits += i64::from(hit);
            s.last_used = Some(s.last_used.map_or(at, |l| l.max(at)));
            if let Some(x) = sharpe.filter(|x| x.is_finite()) {
                s.simulated += 1;
                *sum += x;
                s.best_sharpe = Some(s.best_sharpe.map_or(x, |b| b.max(x)));
            }
            if let Some(cat) = cat.filter(|c| !c.is_empty()) {
                let c = cats.entry((id, cat.clone())).or_insert_with(|| CategoryStats {
                    category: cat,
                    ..CategoryStats::default()
                });
                c.tries += 1;
                c.hits += i64::from(hit);
                if let Some(x) = sharpe.filter(|x| x.is_finite()) {
                    c.best_sharpe = Some(c.best_sharpe.map_or(x, |b| b.max(x)));
                }
            }
        }
        let mut out: Vec<TemplateStats> = by_id
            .into_values()
            .map(|(mut s, sum)| {
                if s.simulated > 0 {
                    s.mean_sharpe = Some(sum / s.simulated as f64);
                }
                s
            })
            .collect();
        for s in &mut out {
            let mut mine: Vec<CategoryStats> = cats
                .iter()
                .filter(|((id, _), _)| *id == s.archetype_id)
                .map(|(_, c)| c.clone())
                .collect();
            mine.sort_by(|a, b| {
                b.hits.cmp(&a.hits).then(
                    b.best_sharpe
                        .unwrap_or(f64::MIN)
                        .total_cmp(&a.best_sharpe.unwrap_or(f64::MIN)),
                )
            });
            s.by_category = mine;
        }
        Ok(out)
    }

    /// Installs an archetype only if its id is unknown (used to seed the built-in library).
    pub fn seed_archetype(&self, a: &Archetype) -> Result<bool> {
        let known: i64 =
            self.read()
                .query_row("SELECT COUNT(*) FROM archetype WHERE id = ?1", [&a.id], |r| {
                    r.get(0)
                })?;
        if known > 0 {
            return Ok(false);
        }
        self.save_archetype(a)?;
        Ok(true)
    }

    /// Removes the built-in templates earlier versions put in every database, when you never used
    /// them (no candidate and no template run names them); the ones you used stay, with their
    /// history. Returns how many were removed.
    pub fn retire_unused_builtin_archetypes(&self) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE archetype SET deleted_at = ?1
             WHERE builtin = 1 AND deleted_at IS NULL
               AND id NOT IN (SELECT archetype_id FROM candidate WHERE archetype_id IS NOT NULL)
               AND id NOT IN (SELECT archetype_id FROM template_use)",
            [crate::now_ms()],
        )?)
    }

    pub fn set_archetype_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE archetype SET enabled = ?2 WHERE id = ?1",
            params![id, enabled],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("archetype {id}")));
        }
        Ok(())
    }

    /// Moves an archetype to the trash in one go, used or not: it leaves the library and every
    /// generator, while the candidates and runs that used it keep pointing at it (their record
    /// stays). Returns `true` when it was in the library.
    pub fn delete_archetype(&self, id: &str) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE archetype SET deleted_at = ?2, enabled = 0 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )?;
        Ok(n > 0)
    }

    // ── Lessons ──────────────────────────────────────────────────────────────────────────────────

    pub fn add_lesson(
        &self,
        statement: &str,
        evidence: &Value,
        scope: &Value,
        source: &str,
    ) -> Result<String> {
        if statement.trim().is_empty() {
            return Err(StoreError::Invalid("a lesson needs a statement".into()));
        }
        let id = new_id();
        let now = now_ms();
        let status = if source == "you" { "verified" } else { "proposed" };
        self.conn().execute(
            "INSERT INTO lesson (id, statement, evidence_json, scope_json, status, source, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![id, statement, to_json(evidence)?, to_json(scope)?, status, source, now],
        )?;
        Ok(id)
    }

    pub fn lessons(&self, status: Option<&str>) -> Result<Vec<Lesson>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, statement, evidence_json, scope_json, status, source, created_at, updated_at FROM lesson
             WHERE ?1 IS NULL OR status = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map([status], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(
                |(id, statement, evidence, scope, status, source, created_at, updated_at)| {
                    Ok(Lesson {
                        id,
                        statement,
                        evidence: from_json(&evidence)?,
                        scope: from_json(&scope)?,
                        status,
                        source,
                        created_at,
                        updated_at,
                    })
                },
            )
            .collect()
    }

    pub fn update_lesson(&self, id: &str, statement: Option<&str>, status: Option<&str>) -> Result<()> {
        if let Some(s) = status
            && !matches!(s, "proposed" | "verified" | "retired")
        {
            return Err(StoreError::Invalid(format!("unknown lesson status {s}")));
        }
        let n = self.conn().execute(
            "UPDATE lesson SET statement = COALESCE(?2, statement), status = COALESCE(?3, status), updated_at = ?4
             WHERE id = ?1",
            params![id, statement, status, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("lesson {id}")));
        }
        Ok(())
    }

    pub fn delete_lesson(&self, id: &str) -> Result<()> {
        let n = self.conn().execute("DELETE FROM lesson WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("lesson {id}")));
        }
        Ok(())
    }

    // ── Osmosis plans ────────────────────────────────────────────────────────────────────────────

    pub fn save_osmosis_plan(
        &self,
        lock_date: &str,
        method: &str,
        params_v: &Value,
        allocations: &Value,
        metrics: &Value,
    ) -> Result<String> {
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO osmosis_plan (id, lock_date, method, params_json, allocations_json, metrics_json, status,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'draft', ?7, ?7)",
            params![id, lock_date, method, to_json(params_v)?, to_json(allocations)?, to_json(metrics)?, now],
        )?;
        Ok(id)
    }

    pub fn osmosis_plans(&self) -> Result<Vec<OsmosisPlan>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.lock_date, p.method, p.params_json, p.allocations_json, p.metrics_json,
                    p.status, p.applied_at, p.created_at, p.updated_at,
                    json_array_length(r.progress_json, '$.completedWrites'),
                    COALESCE(json_type(r.progress_json, '$.inFlight') = 'array', 0),
                    COALESCE(json_extract(r.progress_json, '$.verified'), 0)
             FROM osmosis_plan p LEFT JOIN osmosis_review r ON r.plan_id = p.id
             WHERE p.deleted_at IS NULL ORDER BY p.created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<i64>>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, Option<u32>>(10)?.map(|completed_writes| Ok::<_, rusqlite::Error>(OsmosisReviewStatus {
                        completed_writes, interrupted_write: r.get(11)?, verified: r.get(12)?,
                    })).transpose()?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(
                |(id, lock_date, method, p, a, m, status, applied_at, created_at, updated_at, review)| {
                    Ok(OsmosisPlan {
                        id,
                        lock_date,
                        method,
                        params: from_json(&p)?,
                        allocations: from_json(&a)?,
                        metrics: from_json(&m)?,
                        status,
                        applied_at,
                        created_at,
                        updated_at,
                        review,
                    })
                },
            )
            .collect()
    }

    /// Marks a plan applied and supersedes earlier plans in the same scope.
    pub fn mark_osmosis_applied(&self, id: &str) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            tx.execute(
                "UPDATE osmosis_plan SET status = 'superseded', updated_at = ?2 WHERE status = 'applied' AND id <> ?1
                 AND json_extract(params_json, '$.scope') IS (SELECT json_extract(params_json, '$.scope') FROM osmosis_plan WHERE id = ?1)",
                params![id, now],
            )?;
            let n = tx.execute(
                "UPDATE osmosis_plan SET status = 'applied', applied_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            if n == 0 {
                return Err(StoreError::NotFound(format!("osmosis plan {id}")));
            }
            Ok(())
        })
    }

    pub fn delete_osmosis_plan(&self, id: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE osmosis_plan SET deleted_at = ?2 WHERE id = ?1 AND status <> 'applied'
             AND NOT EXISTS (SELECT 1 FROM osmosis_review WHERE plan_id = ?1 AND json_extract(progress_json, '$.verified') = 0
               AND (json_array_length(progress_json, '$.completedWrites') > 0 OR json_type(progress_json, '$.inFlight') = 'array'))",
            params![id, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(
                "an applied or partially written plan stays on record".into(),
            ));
        }
        Ok(())
    }

    // ── AI crew settings ─────────────────────────────────────────────────────────────────────────

    pub fn ai_roles(&self) -> Result<Vec<AiRole>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT role, enabled, provider, model, budget FROM ai_role ORDER BY role")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(AiRole {
                    role: r.get(0)?,
                    enabled: r.get(1)?,
                    provider: r.get(2)?,
                    model: r.get(3)?,
                    budget: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn set_ai_role(&self, role: &AiRole) -> Result<()> {
        self.conn().execute(
            "INSERT INTO ai_role (role, enabled, provider, model, budget, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (role) DO UPDATE SET enabled = excluded.enabled, provider = excluded.provider,
                model = excluded.model, budget = excluded.budget, updated_at = excluded.updated_at",
            params![role.role, role.enabled, role.provider, role.model, role.budget, now_ms()],
        )?;
        Ok(())
    }

    /// AI tokens used since `since_ms` (input + output).
    pub fn ai_tokens_since(&self, since_ms: i64) -> Result<i64> {
        Ok(self.read().query_row(
            "SELECT COALESCE(SUM(input_tokens + output_tokens), 0) FROM ai_call_log WHERE ts >= ?1",
            [since_ms],
            |r| r.get(0),
        )?)
    }
}

type RawArchetype = (Archetype, String, String);

fn archetype_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawArchetype> {
    Ok((
        Archetype {
            id: r.get(0)?,
            version: r.get(1)?,
            name: r.get(2)?,
            template: r.get(3)?,
            slots: Value::Null,
            rationale: r.get(5)?,
            expected_sign: r.get(6)?,
            horizon: r.get(7)?,
            structure: r.get(8)?,
            categories: Vec::new(),
            builtin: r.get(10)?,
            enabled: r.get(11)?,
            deleted_at: r.get(12)?,
            created_at: r.get(13)?,
            origin: r.get(14)?,
            learned_from: r.get(15)?,
        },
        r.get(4)?,
        r.get(9)?,
    ))
}

fn archetype_finish((mut a, slots, categories): RawArchetype) -> Result<Archetype> {
    a.slots = from_json(&slots)?;
    a.categories = from_json(&categories)?;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn archetype(id: &str) -> Archetype {
        Archetype {
            id: id.into(),
            version: 0,
            name: "Short-term reversal".into(),
            template: "-rank(ts_delta({field}, {window}))".into(),
            slots: json!({"field": {"kind": "matrix"}, "window": {"grid": [5, 10, 21]}}),
            rationale:
                "Liquidity providers are paid to absorb short-term flow, so recent moves partly revert."
                    .into(),
            expected_sign: Some(1),
            horizon: Some("fast".into()),
            structure: "singleField".into(),
            categories: vec!["pv".into()],
            builtin: true,
            enabled: true,
            deleted_at: None,
            created_at: 0,
            origin: "builtin".into(),
            learned_from: None,
        }
    }

    #[test]
    fn archetypes_version_and_lessons_crud() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.seed_archetype(&archetype("reversal")).unwrap());
        assert!(
            !s.seed_archetype(&archetype("reversal")).unwrap(),
            "seeding twice changes nothing"
        );
        let mut edited = archetype("reversal");
        edited.template = "-rank(ts_delta({field}, {window})) * rank(volume)".into();
        assert_eq!(s.save_archetype(&edited).unwrap(), 2);
        assert_eq!(s.archetypes().unwrap().len(), 1);
        assert_eq!(
            s.archetype("reversal", Some(1)).unwrap().template,
            "-rank(ts_delta({field}, {window}))"
        );
        assert!(s.delete_archetype("reversal").unwrap());
        assert!(s.archetypes().unwrap().is_empty());
        assert!(!s.delete_archetype("reversal").unwrap(), "already in the trash");
        let mut bad = archetype("x");
        bad.structure = "wide".into();
        assert!(s.save_archetype(&bad).is_err());

        let l = s
            .add_lesson(
                "EUR revisions revert in 20 days",
                &json!(["c1"]),
                &json!({"region": "EUR"}),
                "miner",
            )
            .unwrap();
        assert_eq!(s.lessons(Some("proposed")).unwrap().len(), 1);
        s.update_lesson(&l, None, Some("verified")).unwrap();
        assert_eq!(s.lessons(Some("verified")).unwrap()[0].id, l);
        s.delete_lesson(&l).unwrap();
        assert!(s.lessons(None).unwrap().is_empty());
    }

    #[test]
    fn osmosis_plans_apply_and_supersede() {
        let s = Store::open_in_memory().unwrap();
        let a = s
            .save_osmosis_plan("2026-10-18", "equalRisk", &json!({}), &json!({}), &json!({}))
            .unwrap();
        let b = s
            .save_osmosis_plan("2026-10-18", "optimised2y", &json!({}), &json!({}), &json!({}))
            .unwrap();
        s.mark_osmosis_applied(&a).unwrap();
        s.mark_osmosis_applied(&b).unwrap();
        let plans = s.osmosis_plans().unwrap();
        let status = |id: &str| plans.iter().find(|p| p.id == id).unwrap().status.clone();
        assert_eq!(
            (status(&a).as_str(), status(&b).as_str()),
            ("superseded", "applied")
        );
        assert!(s.delete_osmosis_plan(&b).is_err());
        s.delete_osmosis_plan(&a).unwrap();
        assert_eq!(s.osmosis_plans().unwrap().len(), 1);

        s.set_ai_role(&AiRole {
            role: "strategist".into(),
            enabled: true,
            provider: Some("claude".into()),
            model: None,
            budget: Some(8000),
        })
        .unwrap();
        assert_eq!(s.ai_roles().unwrap()[0].budget, Some(8000));
        s.log_ai_call(&crate::oplog::AiCall {
            provider: "claude".into(),
            model: "m".into(),
            feature: "strategist".into(),
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 0,
            cost_estimate: None,
            privacy_mode: "standard".into(),
            payload_preview: Some("plan".into()),
            response_preview: Some("{\"plan\": …}".into()),
            ok: true,
        })
        .unwrap();
        assert_eq!(s.ai_tokens_since(0).unwrap(), 150);
    }
}
