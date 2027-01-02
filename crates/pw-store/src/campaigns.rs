//! Missions, campaigns, candidates, the funnel trail, the journal and bandit posteriors
//! (docs/AUTOMATION.md). The spec and plan contents are owned by `pw-auto`; here they are JSON.
//!
//! Deleting: a mission goes to the trash (`deleted_at`) and can be
//! restored until it is purged. A purge removes the campaign, its candidates, gate records,
//! journal and bandit state. Trials are never deleted: they keep a `trial_campaign` label naming
//! the campaign.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{Result, SqlResultExt, Store, StoreError, from_json, new_id, now_ms, to_json};

/// Shared by missions and campaigns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Draft,
    Running,
    Paused,
    Completed,
    Stopped,
    Failed,
    Archived,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Draft => "draft",
            RunStatus::Running => "running",
            RunStatus::Paused => "paused",
            RunStatus::Completed => "completed",
            RunStatus::Stopped => "stopped",
            RunStatus::Failed => "failed",
            RunStatus::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "draft" => RunStatus::Draft,
            "running" => RunStatus::Running,
            "paused" => RunStatus::Paused,
            "completed" => RunStatus::Completed,
            "stopped" => RunStatus::Stopped,
            "failed" => RunStatus::Failed,
            "archived" => RunStatus::Archived,
            other => return Err(StoreError::Invalid(format!("unknown status {other}"))),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mission {
    pub id: String,
    pub intent: String,
    /// `asked` (you said what you want) or `recommended` (Pitwall chose).
    pub mode: String,
    pub plan: Value,
    pub planner: String,
    pub status: RunStatus,
    pub task_id: Option<String>,
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// The autopilot that started it, if one did.
    pub autopilot_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Campaign {
    pub id: String,
    pub mission_id: Option<String>,
    pub hypothesis_id: Option<String>,
    pub name: String,
    pub objective: String,
    pub kind: String,
    pub status: RunStatus,
    pub spec_version: i64,
    pub seed: i64,
    pub task_id: Option<String>,
    pub sims_used: i64,
    pub waves: i64,
    pub stop_reason: Option<String>,
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecVersion {
    pub version: i64,
    pub spec: Value,
    pub spec_hash: String,
    pub reason: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Proposed,
    Queued,
    Simulating,
    Simulated,
    Screened,
    Local,
    Robust,
    Shortlisted,
    Described,
    Submitted,
    Rejected,
    Parked,
}

impl Stage {
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Proposed => "proposed",
            Stage::Queued => "queued",
            Stage::Simulating => "simulating",
            Stage::Simulated => "simulated",
            Stage::Screened => "screened",
            Stage::Local => "local",
            Stage::Robust => "robust",
            Stage::Shortlisted => "shortlisted",
            Stage::Described => "described",
            Stage::Submitted => "submitted",
            Stage::Rejected => "rejected",
            Stage::Parked => "parked",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "proposed" => Stage::Proposed,
            "queued" => Stage::Queued,
            "simulating" => Stage::Simulating,
            "simulated" => Stage::Simulated,
            "screened" => Stage::Screened,
            "local" => Stage::Local,
            "robust" => Stage::Robust,
            "shortlisted" => Stage::Shortlisted,
            "described" => Stage::Described,
            "submitted" => Stage::Submitted,
            "rejected" => Stage::Rejected,
            "parked" => Stage::Parked,
            other => return Err(StoreError::Invalid(format!("unknown stage {other}"))),
        })
    }

    pub const ALL: [Stage; 12] = [
        Stage::Proposed,
        Stage::Queued,
        Stage::Simulating,
        Stage::Simulated,
        Stage::Screened,
        Stage::Local,
        Stage::Robust,
        Stage::Shortlisted,
        Stage::Described,
        Stage::Submitted,
        Stage::Rejected,
        Stage::Parked,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub campaign_id: String,
    pub spec_version: i64,
    pub wave: i64,
    pub arm: String,
    pub archetype_id: Option<String>,
    pub archetype_version: Option<i64>,
    pub expression: String,
    pub canonical_hash: Option<String>,
    pub family_hash: Option<String>,
    pub structure: Option<String>,
    pub fields: Vec<String>,
    pub settings: Value,
    pub request_hash: String,
    pub rationale: String,
    pub origin: String,
    pub parent_id: Option<String>,
    pub stage: Stage,
    pub reject_gate: Option<String>,
    pub trial_id: Option<String>,
    pub alpha_id: Option<String>,
    pub metrics: Value,
    pub score: Option<f64>,
    pub description: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct NewCandidate {
    pub campaign_id: String,
    pub spec_version: i64,
    pub wave: i64,
    pub arm: String,
    pub archetype_id: Option<String>,
    pub archetype_version: Option<i64>,
    pub expression: String,
    pub canonical_hash: Option<String>,
    pub family_hash: Option<String>,
    pub structure: Option<String>,
    pub fields: Vec<String>,
    pub settings: Value,
    pub request_hash: String,
    pub rationale: String,
    /// `generator`, `ai`, `refinement` or `human`.
    pub origin: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateRecord {
    pub gate: String,
    /// `free`, `local`, `budgeted`, `rationed` or `human`.
    pub class: String,
    pub value: Option<f64>,
    pub threshold: Option<f64>,
    pub passed: bool,
    pub detail: String,
    #[serde(default)]
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: i64,
    pub campaign_id: Option<String>,
    pub mission_id: Option<String>,
    pub at: i64,
    pub kind: String,
    pub actor: String,
    pub message: String,
    pub data: Value,
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Arm {
    pub arm: String,
    pub alpha: f64,
    pub beta: f64,
    pub pulls: i64,
    pub rewards: i64,
}

/// Candidate counts by stage, for a live funnel.
pub type Funnel = std::collections::BTreeMap<String, i64>;

/// SHA-256 of a spec's canonical JSON.
pub fn spec_hash(spec: &Value) -> String {
    hex::encode(Sha256::digest(
        serde_json::to_string(spec).unwrap_or_default().as_bytes(),
    ))
}

const MISSION_COLUMNS: &str = "id, intent, mode, plan_json, planner, status, task_id, deleted_at, created_at, updated_at, started_at, finished_at, autopilot_id";
const CAMPAIGN_COLUMNS: &str =
    "id, mission_id, hypothesis_id, name, objective, kind, status, spec_version, seed,
    task_id, sims_used, waves, stop_reason, deleted_at, created_at, updated_at, started_at, finished_at";
const CANDIDATE_COLUMNS: &str = "id, campaign_id, spec_version, wave, arm, archetype_id, archetype_version, expression,
    canonical_hash, family_hash, structure, fields_json, settings_json, request_hash, rationale, origin, parent_id,
    stage, reject_gate, trial_id, alpha_id, metrics_json, score, description, created_at, updated_at";

fn mission_row(r: &Row<'_>) -> rusqlite::Result<(Mission, String, String)> {
    Ok((
        Mission {
            id: r.get(0)?,
            intent: r.get(1)?,
            mode: r.get(2)?,
            plan: Value::Null,
            planner: r.get(4)?,
            status: RunStatus::Draft,
            task_id: r.get(6)?,
            deleted_at: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
            started_at: r.get(10)?,
            finished_at: r.get(11)?,
            autopilot_id: r.get(12)?,
        },
        r.get(3)?,
        r.get(5)?,
    ))
}

fn mission_finish((mut m, plan, status): (Mission, String, String)) -> Result<Mission> {
    m.plan = from_json(&plan)?;
    m.status = RunStatus::parse(&status)?;
    Ok(m)
}

fn campaign_row(r: &Row<'_>) -> rusqlite::Result<(Campaign, String)> {
    Ok((
        Campaign {
            id: r.get(0)?,
            mission_id: r.get(1)?,
            hypothesis_id: r.get(2)?,
            name: r.get(3)?,
            objective: r.get(4)?,
            kind: r.get(5)?,
            status: RunStatus::Draft,
            spec_version: r.get(7)?,
            seed: r.get(8)?,
            task_id: r.get(9)?,
            sims_used: r.get(10)?,
            waves: r.get(11)?,
            stop_reason: r.get(12)?,
            deleted_at: r.get(13)?,
            created_at: r.get(14)?,
            updated_at: r.get(15)?,
            started_at: r.get(16)?,
            finished_at: r.get(17)?,
        },
        r.get(6)?,
    ))
}

fn campaign_finish((mut c, status): (Campaign, String)) -> Result<Campaign> {
    c.status = RunStatus::parse(&status)?;
    Ok(c)
}

type RawCandidate = (Candidate, String, String, String, String);

fn candidate_row(r: &Row<'_>) -> rusqlite::Result<RawCandidate> {
    Ok((
        Candidate {
            id: r.get(0)?,
            campaign_id: r.get(1)?,
            spec_version: r.get(2)?,
            wave: r.get(3)?,
            arm: r.get(4)?,
            archetype_id: r.get(5)?,
            archetype_version: r.get(6)?,
            expression: r.get(7)?,
            canonical_hash: r.get(8)?,
            family_hash: r.get(9)?,
            structure: r.get(10)?,
            fields: Vec::new(),
            settings: Value::Null,
            request_hash: r.get(13)?,
            rationale: r.get(14)?,
            origin: r.get(15)?,
            parent_id: r.get(16)?,
            stage: Stage::Proposed,
            reject_gate: r.get(18)?,
            trial_id: r.get(19)?,
            alpha_id: r.get(20)?,
            metrics: Value::Null,
            score: r.get(22)?,
            description: r.get(23)?,
            created_at: r.get(24)?,
            updated_at: r.get(25)?,
        },
        r.get(11)?,
        r.get(12)?,
        r.get(17)?,
        r.get(21)?,
    ))
}

fn candidate_finish((mut c, fields, settings, stage, metrics): RawCandidate) -> Result<Candidate> {
    c.fields = from_json(&fields)?;
    c.settings = from_json(&settings)?;
    c.stage = Stage::parse(&stage)?;
    c.metrics = from_json(&metrics)?;
    Ok(c)
}

/// A mission follows its campaigns when the last runnable campaign pauses or the first resumes.
/// Leave draft and terminal missions under their explicit lifecycle transitions.
fn sync_mission_pause(conn: &rusqlite::Connection, id: Option<&str>, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE mission SET status = 'stopped', updated_at = ?2, finished_at = COALESCE(finished_at, ?2)
         WHERE (?1 IS NULL OR id = ?1) AND deleted_at IS NULL AND status IN ('running', 'paused')
           AND EXISTS (SELECT 1 FROM campaign c WHERE c.mission_id = mission.id
                     AND c.deleted_at IS NULL AND c.status = 'stopped')
           AND NOT EXISTS (SELECT 1 FROM campaign c WHERE c.mission_id = mission.id
                     AND c.deleted_at IS NULL AND c.status IN ('draft', 'running', 'paused'))",
        params![id, now],
    )?;
    conn.execute(
        "UPDATE mission SET status = CASE status WHEN 'running' THEN 'paused' ELSE 'running' END,
                updated_at = ?2
         WHERE (?1 IS NULL OR id = ?1) AND deleted_at IS NULL AND (
             (status = 'paused' AND EXISTS (
                 SELECT 1 FROM campaign c WHERE c.mission_id = mission.id
                    AND c.deleted_at IS NULL AND c.status = 'running'))
             OR (status = 'running' AND EXISTS (
                 SELECT 1 FROM campaign c WHERE c.mission_id = mission.id
                    AND c.deleted_at IS NULL AND c.status = 'paused')
                 AND NOT EXISTS (
                 SELECT 1 FROM campaign c WHERE c.mission_id = mission.id
                    AND c.deleted_at IS NULL AND c.status IN ('running', 'draft'))))",
        params![id, now],
    )?;
    Ok(())
}

impl Store {
    // ── Missions ─────────────────────────────────────────────────────────────────────────────────

    pub fn create_mission(&self, intent: &str, mode: &str, plan: &Value, planner: &str) -> Result<String> {
        if !matches!(mode, "asked" | "recommended") {
            return Err(StoreError::Invalid(format!("unknown mission mode {mode}")));
        }
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO mission (id, intent, mode, plan_json, planner, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'draft', ?6, ?6)",
            params![id, intent, mode, to_json(plan)?, planner, now],
        )?;
        self.journal(
            None,
            Some(&id),
            "created",
            "you",
            &format!(
                "Mission created: {}",
                if intent.is_empty() { "recommend" } else { intent }
            ),
            &Value::Null,
        )?;
        Ok(id)
    }

    pub fn mission(&self, id: &str) -> Result<Mission> {
        let raw = self
            .read()
            .query_row(
                &format!("SELECT {MISSION_COLUMNS} FROM mission WHERE id = ?1"),
                [id],
                mission_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("mission {id}")))?;
        mission_finish(raw)
    }

    /// Missions, newest first; `trash` lists deleted ones instead.
    pub fn missions(&self, trash: bool) -> Result<Vec<Mission>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {MISSION_COLUMNS} FROM mission WHERE (deleted_at IS NOT NULL) = ?1 ORDER BY created_at DESC, id DESC"
        ))?;
        let raws = stmt
            .query_map([trash], mission_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        drop(conn);
        raws.into_iter().map(mission_finish).collect()
    }

    /// Replaces a draft mission's plan (your edits, or a re-plan).
    pub fn update_mission_plan(&self, id: &str, plan: &Value, planner: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE mission SET plan_json = ?2, planner = ?3, updated_at = ?4 WHERE id = ?1 AND status = 'draft'",
            params![id, to_json(plan)?, planner, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "mission {id} has started; its plan is fixed"
            )));
        }
        Ok(())
    }

    pub fn set_mission_status(&self, id: &str, status: RunStatus, task_id: Option<&str>) -> Result<()> {
        let now = now_ms();
        let started = matches!(status, RunStatus::Running);
        let finished = matches!(
            status,
            RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
        );
        let n = self.conn().execute(
            "UPDATE mission SET status = ?2, task_id = COALESCE(?3, task_id), updated_at = ?4,
                started_at = CASE WHEN ?5 THEN COALESCE(started_at, ?4) ELSE started_at END,
                finished_at = CASE WHEN ?6 THEN ?4 ELSE finished_at END
             WHERE id = ?1 AND deleted_at IS NULL AND (status <> 'stopped' OR ?2 = 'stopped')",
            params![id, status.as_str(), task_id, now, started, finished],
        )?;
        if n == 0 {
            self.mission(id)?;
        }
        Ok(())
    }

    /// Moves a mission to the trash, including a plan that has never been started.
    pub fn delete_mission(&self, id: &str) -> Result<()> {
        let changed = self.conn().execute(
            "UPDATE mission SET deleted_at = COALESCE(deleted_at, ?2), updated_at = ?2
             WHERE id = ?1 AND status NOT IN ('running', 'paused')",
            params![id, now_ms()],
        )?;
        if changed == 0 {
            self.mission(id)?;
            return Err(StoreError::Refused(
                "stop the mission before moving it to Trash".into(),
            ));
        }
        Ok(())
    }

    pub fn restore_mission(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE mission SET deleted_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    /// Removes a mission and purges its campaigns. Trials stay.
    pub fn purge_mission(&self, id: &str) -> Result<()> {
        self.tx(|tx| {
            let trashed: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mission WHERE id = ?1 AND deleted_at IS NOT NULL)",
                [id], |row| row.get(0),
            )?;
            if !trashed {
                return Err(StoreError::Refused("move the mission to Trash before permanently deleting it".into()));
            }
            tx.execute(
                "DELETE FROM task WHERE id IN (SELECT task_id FROM campaign WHERE mission_id = ?1)
                    OR (kind = 'campaign' AND subject_id IN (SELECT id FROM campaign WHERE mission_id = ?1))",
                [id],
            )?;
            tx.execute("DELETE FROM campaign WHERE mission_id = ?1", [id]).refusable()?;
            tx.execute("DELETE FROM mission WHERE id = ?1", [id]).refusable()?;
            Ok(())
        })
    }

    // ── Campaigns ────────────────────────────────────────────────────────────────────────────────

    /// Creates a draft campaign with spec version 1.
    #[allow(clippy::too_many_arguments)]
    pub fn create_campaign(
        &self,
        name: &str,
        objective: &str,
        kind: &str,
        mission_id: Option<&str>,
        hypothesis_id: Option<&str>,
        spec: &Value,
        seed: i64,
    ) -> Result<String> {
        if name.trim().is_empty() {
            return Err(StoreError::Invalid("a campaign needs a name".into()));
        }
        let id = new_id();
        let now = now_ms();
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO campaign (id, mission_id, hypothesis_id, name, objective, kind, status, seed,
                    created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'draft', ?7, ?8, ?8)",
                params![id, mission_id, hypothesis_id, name, objective, kind, seed, now],
            )?;
            tx.execute(
                "INSERT INTO campaign_spec (campaign_id, version, spec_json, spec_hash, reason, created_at)
                 VALUES (?1, 1, ?2, ?3, 'initial', ?4)",
                params![id, to_json(spec)?, spec_hash(spec), now],
            )?;
            Ok(())
        })?;
        self.journal(
            Some(&id),
            mission_id,
            "created",
            "you",
            &format!("Campaign created: {name}"),
            &Value::Null,
        )?;
        Ok(id)
    }

    pub fn campaign(&self, id: &str) -> Result<Campaign> {
        let raw = self
            .read()
            .query_row(
                &format!("SELECT {CAMPAIGN_COLUMNS} FROM campaign WHERE id = ?1"),
                [id],
                campaign_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("campaign {id}")))?;
        campaign_finish(raw)
    }

    /// Campaigns, newest first: of one mission, or all; `trash` lists deleted ones instead.
    pub fn campaigns(&self, mission_id: Option<&str>, trash: bool) -> Result<Vec<Campaign>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {CAMPAIGN_COLUMNS} FROM campaign
             WHERE (deleted_at IS NOT NULL) = ?1 AND (?2 IS NULL OR mission_id = ?2)
             ORDER BY created_at DESC, id DESC"
        ))?;
        let raws = stmt
            .query_map(params![trash, mission_id], campaign_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        drop(conn);
        raws.into_iter().map(campaign_finish).collect()
    }

    /// The spec version in force (the latest).
    pub fn campaign_spec(&self, id: &str) -> Result<SpecVersion> {
        let c = self.campaign(id)?;
        self.campaign_spec_version(id, c.spec_version)
    }

    pub fn campaign_spec_version(&self, id: &str, version: i64) -> Result<SpecVersion> {
        let (spec, spec_hash, reason, created_at): (String, String, String, i64) = self
            .read()
            .query_row(
                "SELECT spec_json, spec_hash, reason, created_at FROM campaign_spec WHERE campaign_id = ?1 AND version = ?2",
                params![id, version],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("campaign {id} spec v{version}")))?;
        Ok(SpecVersion {
            version,
            spec: from_json(&spec)?,
            spec_hash,
            reason,
            created_at,
        })
    }

    pub fn campaign_spec_versions(&self, id: &str) -> Result<Vec<SpecVersion>> {
        let versions: Vec<i64> = {
            let conn = self.read();
            let mut stmt =
                conn.prepare("SELECT version FROM campaign_spec WHERE campaign_id = ?1 ORDER BY version")?;
            stmt.query_map([id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        versions
            .into_iter()
            .map(|v| self.campaign_spec_version(id, v))
            .collect()
    }

    /// Changes the spec. A draft's version 1 is replaced; once the campaign has started, the change
    /// becomes a new, journaled version and the campaign must not be running.
    pub fn revise_campaign_spec(&self, id: &str, spec: &Value, reason: &str) -> Result<i64> {
        let c = self.campaign(id)?;
        if c.status == RunStatus::Running {
            return Err(StoreError::Refused(
                "pause the campaign before changing its search space or gates".into(),
            ));
        }
        let now = now_ms();
        if c.status == RunStatus::Draft && c.started_at.is_none() {
            self.tx(|tx| {
                tx.execute("DELETE FROM campaign_spec WHERE campaign_id = ?1", [id])?;
                tx.execute(
                    "INSERT INTO campaign_spec (campaign_id, version, spec_json, spec_hash, reason, created_at)
                     VALUES (?1, 1, ?2, ?3, 'initial', ?4)",
                    params![id, to_json(spec)?, spec_hash(spec), now],
                )?;
                Ok(())
            })?;
            return Ok(1);
        }
        let version = c.spec_version + 1;
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO campaign_spec (campaign_id, version, spec_json, spec_hash, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, version, to_json(spec)?, spec_hash(spec), reason, now],
            )?;
            tx.execute(
                "UPDATE campaign SET spec_version = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, version, now],
            )?;
            Ok(())
        })?;
        self.journal(
            Some(id),
            c.mission_id.as_deref(),
            "spec",
            "you",
            &format!("Spec version {version}: {reason}"),
            &serde_json::json!({ "version": version }),
        )?;
        Ok(version)
    }

    pub fn rename_campaign(&self, id: &str, name: &str, objective: &str) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE campaign SET name = ?2, objective = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, name, objective, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("campaign {id}")));
        }
        Ok(())
    }

    pub fn set_campaign_status(&self, id: &str, status: RunStatus, stop_reason: Option<&str>) -> Result<()> {
        let now = now_ms();
        let started = matches!(status, RunStatus::Running);
        let finished = matches!(
            status,
            RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
        );
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE campaign SET status = ?2, stop_reason = COALESCE(?3, stop_reason), updated_at = ?4,
                started_at = CASE WHEN ?5 THEN COALESCE(started_at, ?4) ELSE started_at END,
                finished_at = CASE WHEN ?6 THEN ?4 ELSE finished_at END
             WHERE id = ?1 AND deleted_at IS NULL AND (status <> 'stopped' OR ?2 = 'stopped')
               AND (?2 = 'stopped' OR NOT EXISTS (
                   SELECT 1 FROM mission m WHERE m.id = campaign.mission_id
                   AND (m.status = 'stopped' OR m.deleted_at IS NOT NULL)))",
                params![id, status.as_str(), stop_reason, now, started, finished],
            )?;
            let mission: Option<String> = tx.query_row(
                "SELECT mission_id FROM campaign WHERE id = ?1", [id], |row| row.get(0)
            ).optional()?.ok_or_else(|| StoreError::NotFound(format!("campaign {id}")))?;
            if n > 0 && let Some(mission) = mission {
                sync_mission_pause(tx, Some(&mission), now)?;
            }
            Ok(())
        })
    }

    /// Recover a campaign whose task was paused before the runner saved the campaign state.
    pub fn pending_campaign_pauses(&self) -> Result<Vec<String>> {
        let conn = self.read();
        let mut query = conn.prepare(
            "SELECT c.id FROM campaign c JOIN task t ON t.id = c.task_id
             LEFT JOIN mission m ON m.id = c.mission_id
             WHERE c.status = 'running' AND c.deleted_at IS NULL AND t.state = 'paused'
               AND (m.id IS NULL OR (m.status IN ('running', 'paused') AND m.deleted_at IS NULL))",
        )?;
        Ok(query.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn reconcile_mission_pauses(&self) -> Result<()> {
        sync_mission_pause(&self.conn(), None, now_ms())
    }

    pub fn reconcile_mission_pause(&self, id: &str) -> Result<()> {
        sync_mission_pause(&self.conn(), Some(id), now_ms())
    }

    pub fn set_campaign_task(&self, id: &str, task_id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE campaign SET task_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, task_id, now_ms()],
        )?;
        Ok(())
    }

    /// Adds to the simulation count and the wave count.
    pub fn add_campaign_usage(&self, id: &str, sims: i64, waves: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE campaign SET sims_used = sims_used + ?2, waves = waves + ?3, updated_at = ?4 WHERE id = ?1",
            params![id, sims, waves, now_ms()],
        )?;
        Ok(())
    }

    /// A draft is deleted outright; otherwise the campaign goes to the trash.
    pub fn delete_campaign(&self, id: &str) -> Result<()> {
        let c = self.campaign(id)?;
        if c.status == RunStatus::Running {
            return Err(StoreError::Refused(
                "pause or stop the campaign before deleting it".into(),
            ));
        }
        if c.status == RunStatus::Draft && c.started_at.is_none() {
            return self.purge_campaign(id);
        }
        self.conn().execute(
            "UPDATE campaign SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    pub fn restore_campaign(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE campaign SET deleted_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    /// Removes the campaign with its candidates, gate records, journal, bandit state and task.
    /// Trials remain, labelled with the campaign's name.
    pub fn purge_campaign(&self, id: &str) -> Result<()> {
        let c = self.campaign(id)?;
        if c.status == RunStatus::Running {
            return Err(StoreError::Refused(
                "pause or stop the campaign before purging it".into(),
            ));
        }
        self.tx(|tx| {
            if let Some(task) = &c.task_id {
                tx.execute("DELETE FROM task WHERE id = ?1", [task])?;
            }
            tx.execute("DELETE FROM campaign WHERE id = ?1", [id])
                .refusable()?;
            Ok(())
        })
    }

    /// Purges campaigns and missions in the trash for longer than `older_than_ms`.
    pub fn empty_trash(&self, older_than_ms: i64) -> Result<usize> {
        let cutoff = now_ms() - older_than_ms;
        let (campaigns, missions): (Vec<String>, Vec<String>) = {
            let conn = self.read();
            let c = conn
                .prepare("SELECT id FROM campaign WHERE deleted_at IS NOT NULL AND deleted_at <= ?1")?
                .query_map([cutoff], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let m = conn
                .prepare("SELECT id FROM mission WHERE deleted_at IS NOT NULL AND deleted_at <= ?1")?
                .query_map([cutoff], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            (c, m)
        };
        let n = campaigns.len() + missions.len();
        for c in campaigns {
            self.purge_campaign(&c)?;
        }
        for m in missions {
            self.purge_mission(&m)?;
        }
        Ok(n)
    }

    // ── Candidates ───────────────────────────────────────────────────────────────────────────────

    /// Inserts a candidate unless the campaign already has one with the same request fingerprint
    /// (regenerating a wave after a crash inserts nothing twice). Returns the id and whether it is new.
    pub fn add_candidate(&self, c: &NewCandidate) -> Result<(String, bool)> {
        let existing: Option<String> = self
            .conn()
            .query_row(
                "SELECT id FROM candidate WHERE campaign_id = ?1 AND request_hash = ?2",
                params![c.campaign_id, c.request_hash],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok((id, false));
        }
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO candidate (id, campaign_id, spec_version, wave, arm, archetype_id, archetype_version, expression,
                canonical_hash, family_hash, structure, fields_json, settings_json, request_hash, rationale, origin,
                parent_id, stage, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 'proposed', ?18, ?18)",
            params![
                id,
                c.campaign_id,
                c.spec_version,
                c.wave,
                c.arm,
                c.archetype_id,
                c.archetype_version,
                c.expression,
                c.canonical_hash,
                c.family_hash,
                c.structure,
                to_json(&c.fields)?,
                to_json(&c.settings)?,
                c.request_hash,
                c.rationale,
                c.origin,
                c.parent_id,
                now
            ],
        )?;
        Ok((id, true))
    }

    pub fn candidate(&self, id: &str) -> Result<Candidate> {
        let raw = self
            .read()
            .query_row(
                &format!("SELECT {CANDIDATE_COLUMNS} FROM candidate WHERE id = ?1"),
                [id],
                candidate_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("candidate {id}")))?;
        candidate_finish(raw)
    }

    /// A campaign's candidates in the given stages (all stages when empty), oldest first.
    pub fn candidates(
        &self,
        campaign_id: &str,
        stages: &[Stage],
        limit: Option<u32>,
    ) -> Result<Vec<Candidate>> {
        let stage_clause = if stages.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = stages.iter().map(|s| format!("'{}'", s.as_str())).collect();
            format!(" AND stage IN ({})", list.join(", "))
        };
        let limit = limit.map(|l| format!(" LIMIT {l}")).unwrap_or_default();
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {CANDIDATE_COLUMNS} FROM candidate WHERE campaign_id = ?1{stage_clause} ORDER BY created_at, id{limit}"
        ))?;
        let raws = stmt
            .query_map([campaign_id], candidate_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        drop(conn);
        raws.into_iter().map(candidate_finish).collect()
    }

    /// Whether any campaign has already proposed this request (dedup across campaigns).
    pub fn request_seen(&self, request_hash: &str) -> Result<bool> {
        let n: i64 = self.read().query_row(
            "SELECT (SELECT COUNT(*) FROM candidate WHERE request_hash = ?1)
                  + (SELECT COUNT(*) FROM trial WHERE request_hash = ?1)",
            [request_hash],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn set_candidate_stage(&self, id: &str, stage: Stage, reject_gate: Option<&str>) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE candidate SET stage = ?2, reject_gate = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, stage.as_str(), reject_gate, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("candidate {id}")));
        }
        Ok(())
    }

    /// Records what simulating the candidate produced.
    pub fn set_candidate_result(
        &self,
        id: &str,
        trial_id: Option<&str>,
        alpha_id: Option<&str>,
        metrics: &Value,
        score: Option<f64>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE candidate SET trial_id = COALESCE(?2, trial_id), alpha_id = COALESCE(?3, alpha_id),
                metrics_json = ?4, score = COALESCE(?5, score), updated_at = ?6
             WHERE id = ?1",
            params![id, trial_id, alpha_id, to_json(metrics)?, score, now_ms()],
        )?;
        Ok(())
    }

    pub fn set_candidate_description(&self, id: &str, description: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE candidate SET description = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, description, now_ms()],
        )?;
        Ok(())
    }

    /// Removes a candidate from its campaign. Its trial, if any, stays in the ledger.
    pub fn delete_candidate(&self, id: &str) -> Result<()> {
        let n = self.conn().execute("DELETE FROM candidate WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("candidate {id}")));
        }
        Ok(())
    }

    /// Candidate counts by stage.
    /// Other running campaigns with simulations waiting or with BRAIN: each holds one of the
    /// queue's lanes (Settings, campaigns at once), and a campaign without a lane waits its turn.
    pub fn campaigns_holding_lanes(&self, except: &str) -> Result<u32> {
        Ok(self.read().query_row(
            "SELECT COUNT(DISTINCT c.campaign_id) FROM candidate c JOIN campaign k ON k.id = c.campaign_id
             WHERE k.status = 'running' AND c.campaign_id <> ?1 AND c.stage IN ('proposed', 'queued', 'simulating')",
            [except],
            |r| r.get(0),
        )?)
    }

    pub fn funnel(&self, campaign_id: &str) -> Result<Funnel> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT stage, COUNT(*) FROM candidate WHERE campaign_id = ?1 GROUP BY stage")?;
        let mut out: Funnel = Stage::ALL.iter().map(|s| (s.as_str().to_string(), 0)).collect();
        for row in stmt.query_map([campaign_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (stage, n) = row?;
            out.insert(stage, n);
        }
        Ok(out)
    }

    /// Rejections by gate, for reports.
    pub fn rejections_by_gate(&self, campaign_id: &str) -> Result<Vec<(String, i64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT COALESCE(reject_gate, '?'), COUNT(*) FROM candidate WHERE campaign_id = ?1 AND stage = 'rejected'
             GROUP BY reject_gate ORDER BY COUNT(*) DESC",
        )?;
        let rows = stmt
            .query_map([campaign_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Funnel trail ─────────────────────────────────────────────────────────────────────────────

    pub fn record_gate(&self, candidate_id: &str, g: &GateRecord) -> Result<()> {
        self.conn().execute(
            "INSERT INTO gate_record (candidate_id, gate, class, value, threshold, passed, detail, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                candidate_id,
                g.gate,
                g.class,
                g.value,
                g.threshold,
                g.passed,
                g.detail,
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn gate_trail(&self, candidate_id: &str) -> Result<Vec<GateRecord>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT gate, class, value, threshold, passed, detail, at FROM gate_record WHERE candidate_id = ?1 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([candidate_id], |r| {
                Ok(GateRecord {
                    gate: r.get(0)?,
                    class: r.get(1)?,
                    value: r.get(2)?,
                    threshold: r.get(3)?,
                    passed: r.get(4)?,
                    detail: r.get(5)?,
                    at: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Journal ──────────────────────────────────────────────────────────────────────────────────

    /// A system entry (immutable).
    pub fn journal(
        &self,
        campaign_id: Option<&str>,
        mission_id: Option<&str>,
        kind: &str,
        actor: &str,
        message: &str,
        data: &Value,
    ) -> Result<i64> {
        self.journal_entry(campaign_id, mission_id, kind, actor, message, data, false)
    }

    /// Your note, which you can edit and delete.
    pub fn add_note_entry(
        &self,
        campaign_id: Option<&str>,
        mission_id: Option<&str>,
        message: &str,
    ) -> Result<i64> {
        self.journal_entry(
            campaign_id,
            mission_id,
            "note",
            "you",
            message,
            &Value::Null,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn journal_entry(
        &self,
        campaign_id: Option<&str>,
        mission_id: Option<&str>,
        kind: &str,
        actor: &str,
        message: &str,
        data: &Value,
        editable: bool,
    ) -> Result<i64> {
        let data = if data.is_null() {
            Value::Object(Default::default())
        } else {
            data.clone()
        };
        let conn = self.conn();
        conn.execute(
            "INSERT INTO journal (campaign_id, mission_id, at, kind, actor, message, data_json, editable)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                campaign_id,
                mission_id,
                now_ms(),
                kind,
                actor,
                message,
                to_json(&data)?,
                editable
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn edit_note_entry(&self, id: i64, message: &str) -> Result<()> {
        self.conn()
            .execute(
                "UPDATE journal SET message = ?2 WHERE id = ?1",
                params![id, message],
            )
            .refusable()?;
        Ok(())
    }

    pub fn delete_note_entry(&self, id: i64) -> Result<()> {
        let n = self
            .conn()
            .execute("DELETE FROM journal WHERE id = ?1 AND editable = 1", [id])?;
        if n == 0 {
            return Err(StoreError::Refused(
                "only your own notes can be deleted from a journal".into(),
            ));
        }
        Ok(())
    }

    /// Journal entries of a campaign or a mission (with its campaigns), newest last.
    pub fn journal_entries(
        &self,
        campaign_id: Option<&str>,
        mission_id: Option<&str>,
        limit: u32,
    ) -> Result<Vec<JournalEntry>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, campaign_id, mission_id, at, kind, actor, message, data_json, editable FROM journal
             WHERE (?1 IS NULL OR campaign_id = ?1)
               AND (?2 IS NULL OR mission_id = ?2 OR campaign_id IN (SELECT id FROM campaign WHERE mission_id = ?2))
             ORDER BY id DESC LIMIT ?3",
        )?;
        let mut rows = stmt
            .query_map(params![campaign_id, mission_id, limit], |r| {
                Ok((
                    JournalEntry {
                        id: r.get(0)?,
                        campaign_id: r.get(1)?,
                        mission_id: r.get(2)?,
                        at: r.get(3)?,
                        kind: r.get(4)?,
                        actor: r.get(5)?,
                        message: r.get(6)?,
                        data: Value::Null,
                        editable: r.get(8)?,
                    },
                    r.get::<_, String>(7)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.reverse();
        rows.into_iter()
            .map(|(mut e, data)| {
                e.data = from_json(&data)?;
                Ok(e)
            })
            .collect()
    }

    /// One journal entry.
    pub fn journal_entry_by_id(&self, id: i64) -> Result<JournalEntry> {
        use rusqlite::OptionalExtension;
        let row = self
            .read()
            .query_row(
                "SELECT id, campaign_id, mission_id, at, kind, actor, message, data_json, editable FROM journal WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        JournalEntry {
                            id: r.get(0)?,
                            campaign_id: r.get(1)?,
                            mission_id: r.get(2)?,
                            at: r.get(3)?,
                            kind: r.get(4)?,
                            actor: r.get(5)?,
                            message: r.get(6)?,
                            data: Value::Null,
                            editable: r.get(8)?,
                        },
                        r.get::<_, String>(7)?,
                    ))
                },
            )
            .optional()?;
        let (mut e, data) = row.ok_or_else(|| StoreError::NotFound(format!("journal entry {id}")))?;
        e.data = from_json(&data)?;
        Ok(e)
    }

    // ── Bandit and labels ────────────────────────────────────────────────────────────────────────

    pub fn arms(&self, campaign_id: &str) -> Result<Vec<Arm>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT arm, alpha, beta, pulls, rewards FROM bandit_arm WHERE campaign_id = ?1 ORDER BY arm",
        )?;
        let rows = stmt
            .query_map([campaign_id], |r| {
                Ok(Arm {
                    arm: r.get(0)?,
                    alpha: r.get(1)?,
                    beta: r.get(2)?,
                    pulls: r.get(3)?,
                    rewards: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Ensures an arm exists with the given prior.
    pub fn ensure_arm(&self, campaign_id: &str, arm: &str, alpha: f64, beta: f64) -> Result<()> {
        self.conn().execute(
            "INSERT INTO bandit_arm (campaign_id, arm, alpha, beta) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (campaign_id, arm) DO NOTHING",
            params![campaign_id, arm, alpha, beta],
        )?;
        Ok(())
    }

    pub fn pull_arm(&self, campaign_id: &str, arm: &str, n: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE bandit_arm SET pulls = pulls + ?3 WHERE campaign_id = ?1 AND arm = ?2",
            params![campaign_id, arm, n],
        )?;
        Ok(())
    }

    /// Updates an arm's Beta posterior with one outcome.
    pub fn reward_arm(&self, campaign_id: &str, arm: &str, success: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE bandit_arm SET alpha = alpha + ?3, beta = beta + ?4, rewards = rewards + ?3
             WHERE campaign_id = ?1 AND arm = ?2",
            params![campaign_id, arm, i64::from(success), i64::from(!success)],
        )?;
        Ok(())
    }

    /// A graded outcome (0 to 1) for an arm: a fractional success for its Beta posterior.
    pub fn reward_arm_graded(&self, campaign_id: &str, arm: &str, reward: f64) -> Result<()> {
        let r = if reward.is_finite() {
            reward.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The posterior only: `rewards` keeps counting what passed the local gates.
        self.conn().execute(
            "UPDATE bandit_arm SET alpha = alpha + ?3, beta = beta + ?4 WHERE campaign_id = ?1 AND arm = ?2",
            params![campaign_id, arm, r, 1.0 - r],
        )?;
        Ok(())
    }

    /// A later outcome for an arm: `delta` above 0 adds to its successes, below 0 to its failures.
    pub fn nudge_arm(&self, campaign_id: &str, arm: &str, delta: f64) -> Result<()> {
        if !delta.is_finite() || delta == 0.0 {
            return Ok(());
        }
        self.ensure_arm(campaign_id, arm, 1.0, 1.0)?;
        self.conn().execute(
            "UPDATE bandit_arm SET alpha = alpha + ?3, beta = beta + ?4 WHERE campaign_id = ?1 AND arm = ?2",
            params![campaign_id, arm, delta.max(0.0), (-delta).max(0.0)],
        )?;
        Ok(())
    }

    /// What was credited for a candidate's later outcomes so far: the outcomes and the reward.
    pub fn arm_credit(&self, candidate_id: &str) -> Result<Option<(Value, f64)>> {
        let row: Option<(String, f64)> = self
            .read()
            .query_row(
                "SELECT later_json, reward FROM arm_credit WHERE candidate_id = ?1",
                [candidate_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(j, r)| (serde_json::from_str(&j).unwrap_or(Value::Null), r)))
    }

    /// Records what has been credited for a candidate's later outcomes.
    pub fn put_arm_credit(
        &self,
        candidate_id: &str,
        campaign_id: &str,
        arm: &str,
        later: &Value,
        reward: f64,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO arm_credit (candidate_id, campaign_id, arm, later_json, reward, credited_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (candidate_id) DO UPDATE SET later_json = excluded.later_json,
                reward = excluded.reward, credited_at = excluded.credited_at",
            params![
                candidate_id,
                campaign_id,
                arm,
                later.to_string(),
                reward,
                crate::now_ms()
            ],
        )?;
        Ok(())
    }

    /// Labels an automated trial with its campaign; the label outlives the campaign.
    pub fn label_trial(
        &self,
        trial_id: &str,
        campaign_id: &str,
        campaign_name: &str,
        candidate_id: Option<&str>,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO trial_campaign (trial_id, campaign_id, campaign_name, candidate_id) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (trial_id) DO NOTHING",
            params![trial_id, campaign_id, campaign_name, candidate_id],
        )?;
        Ok(())
    }

    /// How many automated trials a campaign (deleted or not) produced.
    pub fn campaign_trial_count(&self, campaign_id: &str) -> Result<i64> {
        Ok(self.read().query_row(
            "SELECT COUNT(*) FROM trial_campaign WHERE campaign_id = ?1",
            [campaign_id],
            |r| r.get(0),
        )?)
    }
}

/// What happened since a moment, for the daily digest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayCounts {
    /// Simulations sent to BRAIN.
    pub sent: u32,
    /// Of those finished, how many came back with a result and how many failed.
    pub done: u32,
    pub failed: u32,
    /// Unsubmitted alphas that fail none of BRAIN's checks (all time, not only since).
    pub ready: u32,
    pub running_campaigns: u32,
}

impl Store {
    /// Counts for the digest: trials since `since` (ms) and what waits to be submitted.
    pub fn day_counts(&self, since: i64) -> Result<DayCounts> {
        let conn = self.read();
        let (sent, done, failed): (i64, i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(CASE WHEN state != 'planned' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN state = 'done' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN state = 'failed' THEN 1 ELSE 0 END), 0)
             FROM trial WHERE created_at >= ?1",
            params![since],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let ready: i64 = conn.query_row(
            "SELECT COUNT(*) FROM alpha a
             WHERE UPPER(COALESCE(a.status, '')) = 'UNSUBMITTED'
               AND EXISTS (SELECT 1 FROM alpha_check c WHERE c.alpha_id = a.alpha_id AND c.result = 'PASS')
               AND NOT EXISTS (SELECT 1 FROM alpha_check c WHERE c.alpha_id = a.alpha_id AND c.result IN ('FAIL', 'ERROR'))",
            [],
            |r| r.get(0),
        )?;
        let running: i64 = conn.query_row(
            "SELECT COUNT(*) FROM campaign WHERE status = 'running'",
            [],
            |r| r.get(0),
        )?;
        Ok(DayCounts {
            sent: sent as u32,
            done: done as u32,
            failed: failed as u32,
            ready: ready as u32,
            running_campaigns: running as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    #[test]
    fn campaigns_version_their_specs_and_keep_trials_on_purge() {
        let s = store();
        let m = s
            .create_mission(
                "low-turnover fundamentals in EUR",
                "asked",
                &json!({"campaigns": 1}),
                "recommender",
            )
            .unwrap();
        let c = s
            .create_campaign(
                "EUR fundamentals",
                "find",
                "regular",
                Some(&m),
                None,
                &json!({"wave": 10}),
                7,
            )
            .unwrap();
        // A draft's spec can be replaced freely.
        assert_eq!(
            s.revise_campaign_spec(&c, &json!({"wave": 20}), "edit").unwrap(),
            1
        );
        assert_eq!(s.campaign_spec(&c).unwrap().spec["wave"], 20);

        s.set_campaign_status(&c, RunStatus::Running, None).unwrap();
        assert!(matches!(
            s.revise_campaign_spec(&c, &json!({}), "x"),
            Err(StoreError::Refused(_))
        ));
        assert!(matches!(s.delete_campaign(&c), Err(StoreError::Refused(_))));
        s.set_campaign_status(&c, RunStatus::Paused, None).unwrap();
        assert_eq!(
            s.revise_campaign_spec(&c, &json!({"wave": 30}), "wider search")
                .unwrap(),
            2
        );
        assert_eq!(s.campaign_spec_versions(&c).unwrap().len(), 2);
        assert_eq!(
            s.campaign_spec_version(&c, 1).unwrap().spec["wave"],
            20,
            "version 1 is frozen"
        );
        assert!(
            s.conn()
                .execute("UPDATE campaign_spec SET spec_json = '{}'", [])
                .is_err()
        );

        // Candidates are unique per request.
        let new = NewCandidate {
            campaign_id: c.clone(),
            spec_version: 2,
            wave: 1,
            arm: "reversal|pv".into(),
            expression: "rank(-ts_delta(close, 5))".into(),
            settings: json!({}),
            request_hash: "r1".into(),
            origin: "generator".into(),
            ..NewCandidate::default()
        };
        let (cand, fresh) = s.add_candidate(&new).unwrap();
        assert!(fresh);
        assert_eq!(s.add_candidate(&new).unwrap(), (cand.clone(), false));
        assert!(s.request_seen("r1").unwrap());
        s.record_gate(
            &cand,
            &GateRecord {
                gate: "lint".into(),
                class: "free".into(),
                value: None,
                threshold: None,
                passed: true,
                detail: "no errors".into(),
                at: 0,
            },
        )
        .unwrap();
        assert!(
            s.conn().execute("UPDATE gate_record SET passed = 0", []).is_err(),
            "append-only"
        );
        s.set_candidate_stage(&cand, Stage::Rejected, Some("checks"))
            .unwrap();
        assert_eq!(s.funnel(&c).unwrap()["rejected"], 1);
        assert_eq!(s.rejections_by_gate(&c).unwrap(), vec![("checks".to_string(), 1)]);

        // The journal: system entries are frozen, notes are yours.
        let sys = s
            .journal(Some(&c), None, "wave", "system", "wave 1", &Value::Null)
            .unwrap();
        assert!(s.edit_note_entry(sys, "rewritten").is_err());
        assert!(s.delete_note_entry(sys).is_err());
        let note = s.add_note_entry(Some(&c), None, "check EUR holidays").unwrap();
        s.edit_note_entry(note, "checked").unwrap();
        assert!(
            s.journal_entries(None, Some(&m), 50)
                .unwrap()
                .iter()
                .any(|e| e.message == "checked")
        );

        // Trash, restore, purge: the trial label survives.
        s.conn()
            .execute_batch(
                "INSERT INTO expression (id, canonical_hash, family_hash, canonical_text, source_text, created_at)
                     VALUES ('e1', 'c', 'f', 'x', 'x', 1);
                 INSERT INTO trial (id, expression_id, settings_json, request_hash, kind, origin, created_at, updated_at)
                     VALUES ('t1', 'e1', '{}', 'r1', 'selection', 'auto', 1, 1);",
            )
            .unwrap();
        s.label_trial("t1", &c, "EUR fundamentals", Some(&cand)).unwrap();
        s.delete_campaign(&c).unwrap();
        assert!(s.campaigns(None, false).unwrap().is_empty());
        assert_eq!(s.campaigns(None, true).unwrap().len(), 1);
        s.restore_campaign(&c).unwrap();
        s.delete_campaign(&c).unwrap();
        assert_eq!(s.empty_trash(-1).unwrap(), 1);
        assert!(matches!(s.campaign(&c), Err(StoreError::NotFound(_))));
        assert_eq!(
            s.campaign_trial_count(&c).unwrap(),
            1,
            "trials and their labels stay"
        );
        let trials: i64 = s
            .conn()
            .query_row("SELECT COUNT(*) FROM trial", [], |r| r.get(0))
            .unwrap();
        assert_eq!(trials, 1);
    }

    #[test]
    fn drafts_can_be_restored_or_purged_from_trash_and_arms_learn() {
        let s = store();
        let m = s
            .create_mission("", "recommended", &json!({}), "recommender")
            .unwrap();
        s.update_mission_plan(&m, &json!({"edited": true}), "you")
            .unwrap();
        let c = s
            .create_campaign("draft", "", "regular", Some(&m), None, &json!({}), 1)
            .unwrap();
        s.ensure_arm(&c, "a", 1.0, 1.0).unwrap();
        s.ensure_arm(&c, "a", 5.0, 5.0).unwrap();
        s.pull_arm(&c, "a", 3).unwrap();
        s.reward_arm(&c, "a", true).unwrap();
        s.reward_arm(&c, "a", false).unwrap();
        let arm = &s.arms(&c).unwrap()[0];
        assert_eq!((arm.alpha, arm.beta, arm.pulls, arm.rewards), (2.0, 2.0, 3, 1));
        assert!(s.purge_mission(&m).is_err());
        s.delete_mission(&m).unwrap();
        assert!(s.missions(false).unwrap().is_empty());
        assert_eq!(s.missions(true).unwrap()[0].id, m);
        s.restore_mission(&m).unwrap();
        assert_eq!(s.missions(false).unwrap()[0].status, RunStatus::Draft);
        s.delete_mission(&m).unwrap();
        s.purge_mission(&m).unwrap();
        assert!(s.missions(true).unwrap().is_empty());
        assert!(matches!(s.mission(&m), Err(StoreError::NotFound(_))));
        assert!(matches!(s.campaign(&c), Err(StoreError::NotFound(_))));
    }

    #[test]
    fn stopping_the_last_campaign_settles_the_parent_mission() {
        let s = store();
        let mission = s.create_mission("mixed stop", "asked", &json!({}), "rules").unwrap();
        let a = s.create_campaign("a", "", "regular", Some(&mission), None, &json!({}), 1).unwrap();
        let b = s.create_campaign("b", "", "regular", Some(&mission), None, &json!({}), 1).unwrap();
        s.set_mission_status(&mission, RunStatus::Running, None).unwrap();
        s.set_campaign_status(&a, RunStatus::Running, None).unwrap();
        s.set_campaign_status(&b, RunStatus::Running, None).unwrap();
        s.set_campaign_status(&a, RunStatus::Stopped, None).unwrap();
        assert_eq!(s.mission(&mission).unwrap().status, RunStatus::Running);
        s.set_campaign_status(&b, RunStatus::Completed, None).unwrap();
        assert_eq!(s.mission(&mission).unwrap().status, RunStatus::Stopped);
        s.set_mission_status(&mission, RunStatus::Completed, None).unwrap();
        assert_eq!(s.mission(&mission).unwrap().status, RunStatus::Stopped);
    }

    #[test]
    fn stopped_mission_blocks_late_worker_writes_and_dispatch() {
        use crate::tasks::{NewTask, TaskState};

        let s = store();
        let mission = s.create_mission("stop test", "asked", &json!({}), "rules").unwrap();
        let campaign = s.create_campaign("test", "", "regular", Some(&mission), None, &json!({}), 1).unwrap();
        s.set_mission_status(&mission, RunStatus::Running, None).unwrap();
        s.set_campaign_status(&campaign, RunStatus::Running, None).unwrap();
        let task = s.create_task(&NewTask {
            kind: "campaign".into(), title: "test".into(), subject_id: Some(campaign.clone()),
            ..NewTask::default()
        }).unwrap();
        s.set_campaign_task(&campaign, &task).unwrap();
        s.claim_task_id(&task, "interrupted", -1).unwrap().unwrap();
        s.conn().execute_batch(
            "INSERT INTO expression (id, canonical_hash, family_hash, canonical_text, source_text, created_at)
             VALUES ('e1', 'c', 'f', 'x', 'x', 1);
             INSERT INTO trial (id, expression_id, settings_json, request_hash, kind, origin, created_at, updated_at)
             VALUES ('t1', 'e1', '{}', 'r1', 'selection', 'auto', 1, 1);",
        ).unwrap();
        s.label_trial("t1", &campaign, "test", None).unwrap();
        let job = s.enqueue("Regular", &["t1".into()], &json!([{}]), 0).unwrap();
        s.set_mission_status(&mission, RunStatus::Stopped, None).unwrap();
        assert!(s.recover_tasks().unwrap().is_empty());
        assert!(s.heartbeat_task(&task, "interrupted", 100, None, None).is_err());
        assert!(s.claim_next(now_ms()).unwrap().is_none());
        s.set_mission_status(&mission, RunStatus::Completed, None).unwrap();
        assert_eq!(s.mission(&mission).unwrap().status, RunStatus::Stopped);
        s.set_campaign_status(&campaign, RunStatus::Stopped, None).unwrap();
        s.set_campaign_status(&campaign, RunStatus::Running, None).unwrap();
        assert_eq!(s.campaign(&campaign).unwrap().status, RunStatus::Stopped);
        s.cancel_task(&task).unwrap();
        assert!(s.retry_task(&task).is_err());
        assert_eq!(s.task(&task).unwrap().state, TaskState::Cancelled);
        assert_eq!(s.cancel_campaign_jobs(&campaign).unwrap(), 1);
        assert_eq!(s.job(&job).unwrap().state, "cancelled");
        s.delete_mission(&mission).unwrap();
        s.restore_mission(&mission).unwrap();
        assert_eq!(s.mission(&mission).unwrap().status, RunStatus::Stopped);
        s.delete_mission(&mission).unwrap();
        s.purge_mission(&mission).unwrap();
        assert_eq!(s.campaign_trial_count(&campaign).unwrap(), 1);
        assert!(s.task(&task).is_err());
    }
}

/// One running campaign's simulations: sent since a time, and over a recent window how many
/// reached the screen and how many of those passed it — for sharing a daily budget.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignPace {
    pub campaign_id: String,
    pub name: String,
    pub sent_today: u32,
    pub judged: u32,
    pub passed: u32,
}

impl Store {
    /// Every running campaign's pace: simulations sent since `day_start` (ms), and, of its
    /// candidates simulated since `window_start`, how many were judged and how many passed the
    /// screen.
    pub fn campaign_pace(&self, day_start: i64, window_start: i64) -> Result<Vec<CampaignPace>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.name,
                    COALESCE(SUM(CASE WHEN t.created_at >= ?1 THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN t.created_at >= ?2 AND k.stage NOT IN ('proposed', 'queued', 'simulating') THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN t.created_at >= ?2 AND k.stage IN ('screened', 'local', 'robust', 'shortlisted', 'described', 'submitted') THEN 1 ELSE 0 END), 0)
             FROM campaign c
             LEFT JOIN candidate k ON k.campaign_id = c.id AND k.trial_id IS NOT NULL
             LEFT JOIN trial t ON t.id = k.trial_id
             WHERE c.status = 'running'
             GROUP BY c.id, c.name
             ORDER BY c.id",
        )?;
        let rows = stmt
            .query_map(params![day_start, window_start], |r| {
                Ok(CampaignPace {
                    campaign_id: r.get(0)?,
                    name: r.get(1)?,
                    sent_today: r.get::<_, i64>(2)? as u32,
                    judged: r.get::<_, i64>(3)? as u32,
                    passed: r.get::<_, i64>(4)? as u32,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
