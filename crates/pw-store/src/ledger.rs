//! The research ledger: hypotheses, expressions, trials and decisions.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::alphas::Metrics;
use crate::{Result, SqlResultExt, Store, StoreError, from_json, new_id, now_ms, to_json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Horizon {
    Fast,
    Medium,
    Slow,
}

impl Horizon {
    fn as_str(self) -> &'static str {
        match self {
            Horizon::Fast => "fast",
            Horizon::Medium => "medium",
            Horizon::Slow => "slow",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "fast" => Some(Horizon::Fast),
            "medium" => Some(Horizon::Medium),
            "slow" => Some(Horizon::Slow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HypothesisStatus {
    Draft,
    Active,
    Parked,
    Killed,
    Graduated,
}

impl HypothesisStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            HypothesisStatus::Draft => "draft",
            HypothesisStatus::Active => "active",
            HypothesisStatus::Parked => "parked",
            HypothesisStatus::Killed => "killed",
            HypothesisStatus::Graduated => "graduated",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "draft" => HypothesisStatus::Draft,
            "active" => HypothesisStatus::Active,
            "parked" => HypothesisStatus::Parked,
            "killed" => HypothesisStatus::Killed,
            "graduated" => HypothesisStatus::Graduated,
            other => return Err(StoreError::Invalid(format!("unknown hypothesis status {other}"))),
        })
    }
}

/// The pre-registration: what you believe and how you will judge it, written before simulating.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisDraft {
    pub title: String,
    pub idea: String,
    /// Why the effect should exist.
    pub mechanism: String,
    /// Who is on the other side of the trade, and why they keep losing.
    pub counterparty: String,
    pub data_rationale: String,
    /// +1 or -1.
    pub expected_sign: Option<i8>,
    pub horizon_class: Option<Horizon>,
    pub expected_turnover_band: Option<String>,
    /// Region·delay scopes, for example `["USA·1", "EUR·1"]`.
    pub scope: Vec<String>,
    pub kill_criteria: String,
    /// The number of simulations this idea may spend.
    pub budget_sims: Option<u32>,
    /// Held-out period, for example `"2021-01-01..2023-01-01"`.
    pub test_period: Option<String>,
}

impl HypothesisDraft {
    /// What is missing before the hypothesis can be sealed.
    pub fn missing_for_seal(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.title.trim().is_empty() {
            missing.push("title");
        }
        if self.mechanism.trim().is_empty() {
            missing.push("mechanism");
        }
        if self.kill_criteria.trim().is_empty() {
            missing.push("kill criteria");
        }
        if self.budget_sims.is_none() {
            missing.push("simulation budget");
        }
        if self.expected_sign.is_none() {
            missing.push("expected sign");
        }
        missing
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hypothesis {
    pub id: String,
    #[serde(flatten)]
    pub draft: HypothesisDraft,
    pub status: HypothesisStatus,
    pub sealed_at: Option<i64>,
    pub unsealed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Seal,
    Unseal,
    Activate,
    Park,
    Kill,
    Graduate,
    PickVariant,
}

impl DecisionKind {
    fn as_str(self) -> &'static str {
        match self {
            DecisionKind::Seal => "seal",
            DecisionKind::Unseal => "unseal",
            DecisionKind::Activate => "activate",
            DecisionKind::Park => "park",
            DecisionKind::Kill => "kill",
            DecisionKind::Graduate => "graduate",
            DecisionKind::PickVariant => "pick_variant",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub id: String,
    pub hypothesis_id: String,
    pub kind: String,
    pub rationale: String,
    pub trial_ids: Vec<String>,
    pub at: i64,
}

/// An expression to intern. Built from the Fast Expression compiler's report by the caller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewExpression {
    pub canonical_hash: String,
    pub family_hash: String,
    pub canonical_text: String,
    pub source_text: String,
    pub fields: Vec<String>,
    pub operators: Vec<String>,
    pub datasets: Vec<String>,
    pub categories: Vec<String>,
    pub operator_count: u32,
    pub field_count: u32,
    pub max_lookback: Option<u32>,
    pub flags: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrialKind {
    /// A candidate you might keep. Counts toward the deflated Sharpe.
    Selection,
    /// Understanding an existing alpha (for example, a sub-universe check).
    Diagnostic,
    /// A data-field probe.
    Probe,
    /// Part of a settings-advisor design.
    Advisor,
    /// A pre-registered confirmation run.
    Confirm,
}

impl TrialKind {
    fn as_str(self) -> &'static str {
        match self {
            TrialKind::Selection => "selection",
            TrialKind::Diagnostic => "diagnostic",
            TrialKind::Probe => "probe",
            TrialKind::Advisor => "advisor",
            TrialKind::Confirm => "confirm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Human,
    Ai,
    Advisor,
    Import,
    /// Generated by a Long Run campaign (docs/AUTOMATION.md).
    Auto,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Origin::Human => "human",
            Origin::Ai => "ai",
            Origin::Advisor => "advisor",
            Origin::Import => "import",
            Origin::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrialState {
    Planned,
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl TrialState {
    pub fn as_str(self) -> &'static str {
        match self {
            TrialState::Planned => "planned",
            TrialState::Queued => "queued",
            TrialState::Running => "running",
            TrialState::Done => "done",
            TrialState::Failed => "failed",
            TrialState::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTrial {
    pub hypothesis_id: Option<String>,
    pub expression_id: String,
    /// Canonical settings JSON (`pw_brain::canonical_settings`).
    pub settings_json: String,
    /// `pw_brain::fingerprint` of the request: identical requests share it.
    pub request_hash: String,
    pub kind: TrialKind,
    pub origin: Origin,
    pub parent_trial_id: Option<String>,
    pub negation_of: Option<String>,
    /// Reproducibility capsule: app, rulebook and catalog versions.
    pub capsule: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub id: String,
    pub hypothesis_id: Option<String>,
    pub expression_id: String,
    pub settings_json: String,
    pub request_hash: String,
    pub kind: String,
    pub origin: String,
    pub state: String,
    pub simulation_id: Option<String>,
    pub alpha_id: Option<String>,
    pub post_unseal: bool,
    pub created_at: i64,
    /// The trial this one checks or refines (a robustness diagnostic's alpha, a mutation's parent).
    pub parent_trial_id: Option<String>,
}

/// Multiple-testing accounting for a hypothesis or an expression family.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialCounts {
    /// Every recorded attempt, including failed and cancelled ones that reached BRAIN.
    pub total: u32,
    pub selection: u32,
    pub done: u32,
    pub post_unseal: u32,
}

const HYPOTHESIS_COLUMNS: &str = "id, title, idea, mechanism, counterparty, data_rationale, expected_sign,
    horizon_class, expected_turnover_band, scope_json, kill_criteria, budget_sims, test_period, status,
    sealed_at, unsealed_at, created_at, updated_at";

fn hypothesis_from_row(r: &Row<'_>) -> rusqlite::Result<(Hypothesis, String, String)> {
    let horizon: Option<String> = r.get(7)?;
    let scope_json: String = r.get(9)?;
    let status: String = r.get(13)?;
    Ok((
        Hypothesis {
            id: r.get(0)?,
            draft: HypothesisDraft {
                title: r.get(1)?,
                idea: r.get(2)?,
                mechanism: r.get(3)?,
                counterparty: r.get(4)?,
                data_rationale: r.get(5)?,
                expected_sign: r.get(6)?,
                horizon_class: horizon.as_deref().and_then(Horizon::parse),
                expected_turnover_band: r.get(8)?,
                scope: Vec::new(),
                kill_criteria: r.get(10)?,
                budget_sims: r.get(11)?,
                test_period: r.get(12)?,
            },
            status: HypothesisStatus::Draft,
            sealed_at: r.get(14)?,
            unsealed_at: r.get(15)?,
            created_at: r.get(16)?,
            updated_at: r.get(17)?,
        },
        scope_json,
        status,
    ))
}

fn finish_hypothesis((mut h, scope_json, status): (Hypothesis, String, String)) -> Result<Hypothesis> {
    h.draft.scope = from_json(&scope_json)?;
    h.status = HypothesisStatus::parse(&status)?;
    Ok(h)
}

const TRIAL_COLUMNS: &str =
    "id, hypothesis_id, expression_id, settings_json, request_hash, kind, origin, state,
    simulation_id, alpha_id, post_unseal, created_at, parent_trial_id";

fn trial_from_row(r: &Row<'_>) -> rusqlite::Result<Trial> {
    Ok(Trial {
        id: r.get(0)?,
        hypothesis_id: r.get(1)?,
        expression_id: r.get(2)?,
        settings_json: r.get(3)?,
        request_hash: r.get(4)?,
        kind: r.get(5)?,
        origin: r.get(6)?,
        state: r.get(7)?,
        simulation_id: r.get(8)?,
        alpha_id: r.get(9)?,
        post_unseal: r.get::<_, i64>(10)? != 0,
        created_at: r.get(11)?,
        parent_trial_id: r.get(12)?,
    })
}

impl Store {
    // ── Hypotheses ───────────────────────────────────────────────────────────────────────────────

    pub fn create_hypothesis(&self, draft: &HypothesisDraft) -> Result<String> {
        validate_draft(draft)?;
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO hypothesis (id, title, idea, mechanism, counterparty, data_rationale, expected_sign,
                horizon_class, expected_turnover_band, scope_json, kill_criteria, budget_sims, test_period,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
            params![
                id,
                draft.title.trim(),
                draft.idea,
                draft.mechanism,
                draft.counterparty,
                draft.data_rationale,
                draft.expected_sign,
                draft.horizon_class.map(Horizon::as_str),
                draft.expected_turnover_band,
                to_json(&draft.scope)?,
                draft.kill_criteria,
                draft.budget_sims,
                draft.test_period,
                now
            ],
        )?;
        Ok(id)
    }

    /// Edits a draft. Refused once the hypothesis is sealed.
    pub fn update_hypothesis(&self, id: &str, draft: &HypothesisDraft) -> Result<()> {
        validate_draft(draft)?;
        let n = self
            .conn()
            .execute(
                "UPDATE hypothesis SET title = ?2, idea = ?3, mechanism = ?4, counterparty = ?5,
                    data_rationale = ?6, expected_sign = ?7, horizon_class = ?8, expected_turnover_band = ?9,
                    scope_json = ?10, kill_criteria = ?11, budget_sims = ?12, test_period = ?13, updated_at = ?14
                 WHERE id = ?1",
                params![
                    id,
                    draft.title.trim(),
                    draft.idea,
                    draft.mechanism,
                    draft.counterparty,
                    draft.data_rationale,
                    draft.expected_sign,
                    draft.horizon_class.map(Horizon::as_str),
                    draft.expected_turnover_band,
                    to_json(&draft.scope)?,
                    draft.kill_criteria,
                    draft.budget_sims,
                    draft.test_period,
                    now_ms()
                ],
            )
            .refusable()?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("hypothesis {id}")));
        }
        Ok(())
    }

    pub fn hypothesis(&self, id: &str) -> Result<Hypothesis> {
        let row = self
            .read()
            .query_row(
                &format!("SELECT {HYPOTHESIS_COLUMNS} FROM hypothesis WHERE id = ?1"),
                [id],
                hypothesis_from_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("hypothesis {id}")))?;
        finish_hypothesis(row)
    }

    /// All hypotheses, most recently updated first.
    pub fn hypotheses(&self) -> Result<Vec<Hypothesis>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {HYPOTHESIS_COLUMNS} FROM hypothesis ORDER BY updated_at DESC, id"
        ))?;
        let rows = stmt
            .query_map([], hypothesis_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(finish_hypothesis).collect()
    }

    /// Freezes the pre-registration and makes the hypothesis active.
    pub fn seal_hypothesis(&self, id: &str, rationale: &str) -> Result<()> {
        let h = self.hypothesis(id)?;
        if h.sealed_at.is_some() {
            return Err(StoreError::Refused("hypothesis is already sealed".into()));
        }
        let missing = h.draft.missing_for_seal();
        if !missing.is_empty() {
            return Err(StoreError::Invalid(format!(
                "cannot seal yet; missing: {}",
                missing.join(", ")
            )));
        }
        let now = now_ms();
        self.tx(|tx| {
            tx.execute(
                "UPDATE hypothesis SET sealed_at = ?2, status = 'active', updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )
            .refusable()?;
            insert_decision(tx, id, DecisionKind::Seal, rationale, &[], now)
        })
    }

    /// Records that the held-out period has been looked at. Every later trial is marked.
    pub fn unseal_hypothesis(&self, id: &str, rationale: &str) -> Result<()> {
        let h = self.hypothesis(id)?;
        if h.sealed_at.is_none() {
            return Err(StoreError::Refused(
                "seal the hypothesis before unsealing it".into(),
            ));
        }
        let now = now_ms();
        self.tx(|tx| {
            tx.execute(
                "UPDATE hypothesis SET unsealed_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )
            .refusable()?;
            insert_decision(tx, id, DecisionKind::Unseal, rationale, &[], now)
        })
    }

    /// Parks, kills, re-activates or graduates a hypothesis, with the reason on record.
    pub fn set_hypothesis_status(
        &self,
        id: &str,
        status: HypothesisStatus,
        rationale: &str,
        trial_ids: &[String],
    ) -> Result<()> {
        let kind = match status {
            HypothesisStatus::Active => DecisionKind::Activate,
            HypothesisStatus::Parked => DecisionKind::Park,
            HypothesisStatus::Killed => DecisionKind::Kill,
            HypothesisStatus::Graduated => DecisionKind::Graduate,
            HypothesisStatus::Draft => {
                return Err(StoreError::Invalid("a hypothesis cannot return to draft".into()));
            }
        };
        if rationale.trim().is_empty() {
            return Err(StoreError::Invalid("a decision needs a rationale".into()));
        }
        let now = now_ms();
        self.tx(|tx| {
            let n = tx
                .execute(
                    "UPDATE hypothesis SET status = ?2, updated_at = ?3 WHERE id = ?1 AND sealed_at IS NOT NULL",
                    params![id, status.as_str(), now],
                )
                .refusable()?;
            if n == 0 {
                return Err(StoreError::Refused("only a sealed hypothesis changes status".into()));
            }
            insert_decision(tx, id, kind, rationale, trial_ids, now)
        })
    }

    /// Deletes a draft. Sealed hypotheses are kept forever.
    pub fn delete_hypothesis(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM hypothesis WHERE id = ?1", [id])
            .refusable()?;
        Ok(())
    }

    pub fn decisions(&self, hypothesis_id: &str) -> Result<Vec<Decision>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, hypothesis_id, kind, rationale, trial_ids_json, at FROM decision
             WHERE hypothesis_id = ?1 ORDER BY at, id",
        )?;
        let rows = stmt
            .query_map([hypothesis_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, hypothesis_id, kind, rationale, ids, at)| {
                Ok(Decision {
                    id,
                    hypothesis_id,
                    kind,
                    rationale,
                    trial_ids: from_json(&ids)?,
                    at,
                })
            })
            .collect()
    }

    // ── Expressions ──────────────────────────────────────────────────────────────────────────────

    /// Returns the id of the expression with this canonical hash, inserting it if new.
    pub fn intern_expression(&self, e: &NewExpression) -> Result<String> {
        if e.canonical_hash.is_empty() || e.family_hash.is_empty() {
            return Err(StoreError::Invalid("expression hashes are required".into()));
        }
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO expression (id, canonical_hash, family_hash, canonical_text, source_text,
                    fields_json, operators_json, datasets_json, categories_json, operator_count, field_count,
                    max_lookback, flags_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT (canonical_hash) DO NOTHING",
                params![
                    new_id(),
                    e.canonical_hash,
                    e.family_hash,
                    e.canonical_text,
                    e.source_text,
                    to_json(&e.fields)?,
                    to_json(&e.operators)?,
                    to_json(&e.datasets)?,
                    to_json(&e.categories)?,
                    e.operator_count,
                    e.field_count,
                    e.max_lookback,
                    to_json(&e.flags)?,
                    now_ms()
                ],
            )?;
            Ok(tx.query_row(
                "SELECT id FROM expression WHERE canonical_hash = ?1",
                [&e.canonical_hash],
                |r| r.get(0),
            )?)
        })
    }

    // ── Trials ───────────────────────────────────────────────────────────────────────────────────

    pub fn record_trial(&self, t: &NewTrial) -> Result<String> {
        self.insert_trial(t, now_ms())
    }

    /// A trial run elsewhere before Pitwall (an import), recorded with the time it was run so the
    /// history reads in order. Only imports may be dated in the past.
    pub fn record_imported_trial(&self, t: &NewTrial, ran_at: i64) -> Result<String> {
        if t.origin != Origin::Import {
            return Err(StoreError::Invalid(
                "only imported trials keep their own date".into(),
            ));
        }
        self.insert_trial(t, ran_at.min(now_ms()))
    }

    fn insert_trial(&self, t: &NewTrial, now: i64) -> Result<String> {
        let id = new_id();
        self.conn()
            .execute(
                "INSERT INTO trial (id, hypothesis_id, expression_id, settings_json, request_hash, kind, origin,
                    parent_trial_id, negation_of, capsule_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
                params![
                    id,
                    t.hypothesis_id,
                    t.expression_id,
                    t.settings_json,
                    t.request_hash,
                    t.kind.as_str(),
                    t.origin.as_str(),
                    t.parent_trial_id,
                    t.negation_of,
                    to_json(&t.capsule)?,
                    now
                ],
            )
            .refusable()?;
        Ok(id)
    }

    /// Moves a trial along its lifecycle, recording what BRAIN returned.
    pub fn set_trial_state(
        &self,
        id: &str,
        state: TrialState,
        simulation_id: Option<&str>,
        alpha_id: Option<&str>,
        error: Option<&serde_json::Value>,
    ) -> Result<()> {
        let error = error.map(to_json).transpose()?;
        let n = self
            .conn()
            .execute(
                "UPDATE trial SET state = ?2, simulation_id = COALESCE(?3, simulation_id),
                    alpha_id = COALESCE(?4, alpha_id), error_json = COALESCE(?5, error_json), updated_at = ?6
                 WHERE id = ?1",
                params![id, state.as_str(), simulation_id, alpha_id, error, now_ms()],
            )
            .refusable()?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("trial {id}")));
        }
        // A simulation that worked shows its operators work in this account.
        if state == TrialState::Done {
            let expression: Option<String> = self
                .read()
                .query_row(
                    "SELECT e.source_text FROM trial t JOIN expression e ON e.id = t.expression_id WHERE t.id = ?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(e) = expression {
                self.confirm_operators(&crate::catalog::calls_in(&e), "a simulation with it worked", true)?;
            }
        }
        Ok(())
    }

    /// The error BRAIN reported for a failed trial, if any.
    pub fn trial_error(&self, id: &str) -> Result<Option<serde_json::Value>> {
        let raw: Option<String> = self
            .read()
            .query_row("SELECT error_json FROM trial WHERE id = ?1", [id], |r| r.get(0))
            .optional()?
            .flatten();
        raw.map(|r| from_json(&r)).transpose()
    }

    /// An interned expression's text, as it was written.
    pub fn expression_text(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .read()
            .query_row("SELECT source_text FROM expression WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn trial(&self, id: &str) -> Result<Trial> {
        self.read()
            .query_row(
                &format!("SELECT {TRIAL_COLUMNS} FROM trial WHERE id = ?1"),
                [id],
                trial_from_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("trial {id}")))
    }

    /// Read a batch of rung parents in selection order without decoding entire alpha records.
    pub fn ladder_parents(&self, ids: &[String]) -> Result<Vec<(String, String, bool)>> {
        let db = self.read();
        let mut statement = db.prepare_cached(
            "SELECT t.id, e.source_text, COALESCE(m.sharpe < 0, 0)
             FROM json_each(?1) picked JOIN trial t ON t.id = picked.value
             JOIN expression e ON e.id = t.expression_id
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             ORDER BY picked.key",
        )?;
        let ids = to_json(&ids)?;
        Ok(statement.query_map([ids], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// The trial that produced an alpha, if it was simulated through Pitwall (the newest one).
    pub fn trial_for_alpha(&self, alpha_id: &str) -> Result<Option<Trial>> {
        Ok(self
            .read()
            .query_row(
                &format!(
                    "SELECT {TRIAL_COLUMNS} FROM trial WHERE alpha_id = ?1
                     ORDER BY kind = 'selection' DESC, created_at DESC, id LIMIT 1"
                ),
                [alpha_id],
                trial_from_row,
            )
            .optional()?)
    }

    /// The hypothesis a trial counts toward: the one it ran under, or the one it was filed under.
    pub fn hypothesis_of_trial(&self, trial_id: &str) -> Result<Option<String>> {
        Ok(self
            .read()
            .query_row(
                "SELECT COALESCE(t.hypothesis_id, f.hypothesis_id) FROM trial t
                 LEFT JOIN trial_filing f ON f.trial_id = t.id WHERE t.id = ?1",
                [trial_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Earlier trials of exactly this request: the result may already exist.
    pub fn trials_for_request(&self, request_hash: &str) -> Result<Vec<Trial>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {TRIAL_COLUMNS} FROM trial WHERE request_hash = ?1 ORDER BY created_at, id"
        ))?;
        let rows = stmt
            .query_map([request_hash], trial_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// A hypothesis's trials: those run under it and those filed under it later.
    pub fn trials_for_hypothesis(&self, hypothesis_id: &str) -> Result<Vec<Trial>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {TRIAL_COLUMNS} FROM trial
             WHERE hypothesis_id = ?1 OR id IN (SELECT trial_id FROM trial_filing WHERE hypothesis_id = ?1)
             ORDER BY created_at, id"
        ))?;
        let rows = stmt
            .query_map([hypothesis_id], trial_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Trial counts for a hypothesis, filed trials included. Planned trials that never reached BRAIN
    /// are not counted. A filed trial run after the unseal counts as post-unseal too.
    pub fn hypothesis_trial_counts(&self, hypothesis_id: &str) -> Result<TrialCounts> {
        Ok(self.read().query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(t.kind = 'selection'), 0),
                    COALESCE(SUM(t.state = 'done'), 0),
                    COALESCE(SUM(t.post_unseal = 1 OR (h.unsealed_at IS NOT NULL AND t.created_at >= h.unsealed_at)), 0)
             FROM trial t JOIN hypothesis h ON h.id = ?1
             WHERE (t.hypothesis_id = ?1 OR t.id IN (SELECT trial_id FROM trial_filing WHERE hypothesis_id = ?1))
               AND t.state NOT IN ('planned')",
            [hypothesis_id],
            |r| {
                Ok(TrialCounts {
                    total: r.get(0)?,
                    selection: r.get(1)?,
                    done: r.get(2)?,
                    post_unseal: r.get(3)?,
                })
            },
        )?)
    }

    /// Files trials run without a hypothesis under one. Each trial is filed once and the filing is
    /// permanent; a trial that already belongs to a hypothesis is refused. Returns how many were filed.
    pub fn file_trials(&self, trial_ids: &[String], hypothesis_id: &str, reason: &str) -> Result<usize> {
        self.hypothesis(hypothesis_id)?;
        let now = now_ms();
        self.tx(|tx| {
            let mut n = 0;
            for id in trial_ids {
                let filed: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM trial_filing WHERE trial_id = ?1)",
                    [id],
                    |r| r.get(0),
                )?;
                if filed {
                    return Err(StoreError::Refused(format!("trial {id} is already filed")));
                }
                tx.execute(
                    "INSERT INTO trial_filing (trial_id, hypothesis_id, reason, filed_at) VALUES (?1, ?2, ?3, ?4)",
                    params![id, hypothesis_id, reason.trim(), now],
                )
                .refusable()?;
                n += 1;
            }
            Ok(n)
        })
    }

    /// Notes about a hypothesis, newest first: `(id, markdown, created, updated)`.
    pub fn notes_for_hypothesis(&self, hypothesis_id: &str) -> Result<Vec<(String, String, i64, i64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, body_md, created_at, updated_at FROM note WHERE hypothesis_id = ?1
             ORDER BY created_at DESC, id",
        )?;
        let rows = stmt
            .query_map([hypothesis_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Trial counts across an expression family (same structure, any fields or constants).
    pub fn family_trial_counts(&self, family_hash: &str) -> Result<TrialCounts> {
        self.count_trials("e.family_hash = ?1", family_hash)
    }

    fn count_trials(&self, filter: &str, arg: &str) -> Result<TrialCounts> {
        Ok(self.read().query_row(
            &format!(
                "SELECT COUNT(*),
                        COALESCE(SUM(t.kind = 'selection'), 0),
                        COALESCE(SUM(t.state = 'done'), 0),
                        COALESCE(SUM(t.post_unseal), 0)
                 FROM trial t JOIN expression e ON e.id = t.expression_id
                 WHERE {filter} AND t.state NOT IN ('planned')"
            ),
            [arg],
            |r| {
                Ok(TrialCounts {
                    total: r.get(0)?,
                    selection: r.get(1)?,
                    done: r.get(2)?,
                    post_unseal: r.get(3)?,
                })
            },
        )?)
    }

    pub fn tag_trial(&self, trial_id: &str, tag: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO trial_tag (trial_id, tag) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
            [trial_id, tag.trim()],
        )?;
        Ok(())
    }

    // ── Notes ────────────────────────────────────────────────────────────────────────────────────

    pub fn add_note(
        &self,
        hypothesis_id: Option<&str>,
        alpha_id: Option<&str>,
        body_md: &str,
    ) -> Result<String> {
        let id = new_id();
        self.conn().execute(
            "INSERT INTO note (id, hypothesis_id, alpha_id, body_md, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
            params![id, hypothesis_id, alpha_id, body_md, now_ms()],
        )?;
        Ok(id)
    }

    /// Full-text search over notes. Returns `(note id, snippet)`, best match first.
    pub fn search_notes(&self, query: &str, limit: u32) -> Result<Vec<(String, String)>> {
        let Some(q) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT n.id, snippet(note_fts, 0, '[', ']', '…', 12)
             FROM note_fts JOIN note n ON n.rowid = note_fts.rowid
             WHERE note_fts MATCH ?1 ORDER BY bm25(note_fts) LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![q, limit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Finished offspring paired with their finished parents, newest first, for learning which
    /// operator change improved an alpha. Both sides are `done` and have in-sample metrics; `region`
    /// filters by the settings' region (`None`: every region).
    pub fn offspring_pairs(
        &self,
        region: Option<&str>,
        since_ms: i64,
        limit: u32,
    ) -> Result<Vec<OffspringPair>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT upper(COALESCE(json_extract(c.settings_json, '$.region'), '')),
                    CAST(COALESCE(json_extract(c.settings_json, '$.delay'), 1) AS INTEGER),
                    pe.source_text, ce.source_text,
                    pm.sharpe, pm.fitness, pm.turnover, pm.returns, pm.drawdown,
                    cm.sharpe, cm.fitness, cm.turnover, cm.returns, cm.drawdown
             FROM trial c
               JOIN trial p ON p.id = c.parent_trial_id
               JOIN expression ce ON ce.id = c.expression_id
               JOIN expression pe ON pe.id = p.expression_id
               JOIN alpha_metric cm ON cm.alpha_id = c.alpha_id AND cm.period = 'is'
               JOIN alpha_metric pm ON pm.alpha_id = p.alpha_id AND pm.period = 'is'
             WHERE c.state = 'done' AND p.state = 'done' AND c.created_at >= ?2
               AND (?1 IS NULL OR upper(COALESCE(json_extract(c.settings_json, '$.region'), '')) = ?1)
             ORDER BY c.created_at DESC LIMIT ?3",
        )?;
        let metrics = |r: &Row<'_>, base: usize| Metrics {
            sharpe: r.get(base).ok().flatten(),
            fitness: r.get(base + 1).ok().flatten(),
            turnover: r.get(base + 2).ok().flatten(),
            returns: r.get(base + 3).ok().flatten(),
            drawdown: r.get(base + 4).ok().flatten(),
            ..Metrics::default()
        };
        let rows = stmt
            .query_map(
                params![region.map(str::to_ascii_uppercase), since_ms, limit],
                |r| {
                    Ok(OffspringPair {
                        region: r.get(0)?,
                        delay: r.get::<_, i64>(1)? as u8,
                        parent_expr: r.get(2)?,
                        child_expr: r.get(3)?,
                        parent: metrics(r, 4),
                        child: metrics(r, 9),
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// A simulated offspring and its parent, both finished with in-sample metrics: what a change did.
#[derive(Debug, Clone, PartialEq)]
pub struct OffspringPair {
    pub region: String,
    pub delay: u8,
    pub parent_expr: String,
    pub child_expr: String,
    pub parent: Metrics,
    pub child: Metrics,
}

fn validate_draft(d: &HypothesisDraft) -> Result<()> {
    if d.title.trim().is_empty() {
        return Err(StoreError::Invalid("a hypothesis needs a title".into()));
    }
    if d.expected_sign.is_some_and(|s| s != 1 && s != -1) {
        return Err(StoreError::Invalid("expected sign must be +1 or -1".into()));
    }
    if d.budget_sims == Some(0) {
        return Err(StoreError::Invalid("a simulation budget must be positive".into()));
    }
    Ok(())
}

fn insert_decision(
    tx: &rusqlite::Transaction<'_>,
    hypothesis_id: &str,
    kind: DecisionKind,
    rationale: &str,
    trial_ids: &[String],
    at: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO decision (id, hypothesis_id, kind, rationale, trial_ids_json, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            new_id(),
            hypothesis_id,
            kind.as_str(),
            rationale,
            to_json(trial_ids)?,
            at
        ],
    )?;
    Ok(())
}

/// Turns free text into a safe FTS5 query: each word quoted and prefix-matched, all required.
pub(crate) fn fts_query(input: &str) -> Option<String> {
    let terms: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}
