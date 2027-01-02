//! The Long Run engine: plans missions, starts campaigns as tasks, and runs each campaign through
//! the funnel. Every step is idempotent or journaled, so a campaign resumes from its checkpoint
//! after a crash, a quit, a sign-out or a rate limit (docs/AUTOMATION.md §4).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pw_brain::{Settings, SimulationKind, SimulationRequest, canonical_settings, fingerprint};
use pw_fx::CheckOptions;
use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::campaigns::{Candidate, NewCandidate, RunStatus, Stage};
use pw_store::ledger::{NewExpression, NewTrial, Origin, TrialKind};
use pw_store::tasks::{NewTask, Progress, TaskState};
use pw_store::{Store, StoreError, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::crew::Crew;
use crate::generator::{self, Pool, Proposal, structure_name};
use crate::race::{ManualRequest, compile, expression_row};
use crate::spec::{CampaignKind, CampaignSpec, MissionPlan};
use crate::{archetypes, dossier, driver, gates, overfit, superalpha, supercampaign};

pub const CAMPAIGN_TASK: &str = "campaign";
const LEASE_MS: i64 = 90_000;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("{0}")]
    Invalid(String),
}

impl From<driver::DriverError> for EngineError {
    fn from(e: driver::DriverError) -> Self {
        match e {
            driver::DriverError::Session(s) => EngineError::Session(s),
            driver::DriverError::Store(s) => EngineError::Store(s),
        }
    }
}

impl From<pw_sync::SyncError> for EngineError {
    fn from(e: pw_sync::SyncError) -> Self {
        match e {
            pw_sync::SyncError::Session(s) => EngineError::Session(s),
            pw_sync::SyncError::Store(s) => EngineError::Store(s),
            pw_sync::SyncError::Wait(d) => {
                EngineError::Session(SessionError::Brain(pw_brain::BrainError::RateLimited {
                    retry_after: Some(d),
                }))
            }
            pw_sync::SyncError::Unexpected(m) => EngineError::Invalid(m),
        }
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// Pauses a campaign: its task stops at the next step and nothing of it is sent (its queued
/// simulations are held); what BRAIN is already running finishes and is recorded.
pub fn pause_campaign_in(store: &Store, campaign_id: &str, actor: &str) -> Result<()> {
    let c = store.campaign(campaign_id)?;
    if c.status != RunStatus::Running || c.deleted_at.is_some() {
        return Err(EngineError::Invalid("Only a running campaign can be paused.".into()));
    }
    if let Some(t) = &c.task_id
        && store
            .task(t)
            .is_ok_and(|t| !t.state.is_final() && t.state != TaskState::Paused)
    {
        store.pause_task(t)?;
    }
    store.hold_campaign_jobs(campaign_id, true)?;
    store.set_campaign_status(campaign_id, RunStatus::Paused, None)?;
    store.journal(
        Some(campaign_id),
        c.mission_id.as_deref(),
        "pause",
        actor,
        "Paused",
        &Value::Null,
    )?;
    Ok(())
}

/// Stops a campaign for good: its task is cancelled, its simulations not yet sent are cancelled
/// (never charged) and their candidates closed.
pub fn stop_campaign_in(store: &Store, campaign_id: &str, reason: &str) -> Result<()> {
    let c = store.campaign(campaign_id)?;
    store.set_campaign_status(campaign_id, RunStatus::Stopped, Some(reason))?;
    if let Some(t) = &c.task_id {
        let _ = store.cancel_task(t);
    }
    store.cancel_campaign_jobs(campaign_id)?;
    for cand in store.candidates(campaign_id, &[Stage::Proposed, Stage::Queued], None)? {
        store.set_candidate_stage(&cand.id, Stage::Rejected, Some("stopped"))?;
    }
    if c.status != RunStatus::Stopped {
        store.journal(
            Some(campaign_id),
            c.mission_id.as_deref(),
            "stop",
            "you",
            reason,
            &Value::Null,
        )?;
    }
    Ok(())
}

/// A task action from a task list. Campaign tasks go through their campaign, so pausing or
/// cancelling one also holds or cancels its queued simulations.
pub fn control_task(store: &Store, id: &str, action: &str, priority: Option<i64>) -> Result<()> {
    let task = store.task(id)?;
    // An autopilot's task goes through the autopilot, so its missions follow.
    if task.kind == crate::autopilot::AUTOPILOT_TASK
        && let Some(a) = task.subject_id.as_deref()
    {
        return match action {
            "pause" => crate::autopilot::pause_autopilot_in(store, a),
            "cancel" => crate::autopilot::stop_autopilot_in(store, a, "cancelled from the task list"),
            "resume" | "retry" => {
                if action == "resume" {
                    store.resume_task(id)?;
                } else {
                    store.retry_task(id)?;
                }
                store.set_autopilot_status(a, RunStatus::Running, None)?;
                Ok(())
            }
            "delete" => Ok(store.delete_task(id)?),
            "priority" => Ok(store.set_task_priority(id, priority.unwrap_or(0))?),
            other => Err(EngineError::Invalid(format!("unknown action {other}"))),
        };
    }
    let campaign = (task.kind == CAMPAIGN_TASK)
        .then(|| task.subject_id.clone())
        .flatten();
    match (action, campaign) {
        ("pause", Some(c)) => pause_campaign_in(store, &c, "you"),
        ("cancel", Some(c)) => stop_campaign_in(store, &c, "cancelled from the task list"),
        ("resume" | "retry", Some(c)) => {
            if action == "resume" {
                store.resume_task(id)?;
            } else {
                store.retry_task(id)?;
            }
            store.set_campaign_status(&c, RunStatus::Running, None)?;
            store.hold_campaign_jobs(&c, false)?;
            Ok(())
        }
        ("pause", None) => Ok(store.pause_task(id)?),
        ("resume", None) => Ok(store.resume_task(id)?),
        ("retry", None) => Ok(store.retry_task(id)?),
        ("cancel", None) => Ok(store.cancel_task(id)?),
        ("delete", campaign) => {
            // One click: a campaign still going is stopped (its unsent simulations cancelled)
            // before its task goes.
            if let Some(c) = campaign
                && matches!(
                    task.state,
                    TaskState::Running | TaskState::Queued | TaskState::Waiting | TaskState::Paused
                )
            {
                stop_campaign_in(store, &c, "deleted from the task list")?;
            }
            Ok(store.delete_task(id)?)
        }
        ("priority", _) => Ok(store.set_task_priority(id, priority.unwrap_or(0))?),
        (other, _) => Err(EngineError::Invalid(format!("unknown action {other}"))),
    }
}

/// How a campaign run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunOutcome {
    Completed(String),
    /// You paused or cancelled it.
    Interrupted,
    /// It waits for sign-in, quota or its schedule, and resumes by itself.
    Waiting(String),
    Failed(String),
}

/// Kept in the task checkpoint.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Checkpoint {
    waves_without_progress: u64,
    local_passed_at_last_wave: u64,
    /// Waiting for a lane (another campaign has the queue's turn).
    #[serde(default)]
    waiting_for_lane: bool,
    /// Waves in a row that could draft nothing at all, with nothing in flight.
    #[serde(default)]
    empty_waves: u64,
    /// Why an Operator Ladder ends (its target, a rung that improved nothing, its last rung).
    #[serde(default)]
    ladder_stop: Option<String>,
    /// SuperAlpha waves in a row where BRAIN counted none of the selections.
    #[serde(default)]
    super_count_failures: u32,
    /// Why the campaign cannot go on (said as it is, once nothing is in flight).
    #[serde(default)]
    blocked: Option<String>,
}

/// SuperAlpha waves in a row that BRAIN cannot count any selection for before the campaign stops
/// and says why.
const SUPER_COUNT_FAILURES_TO_STOP: u32 = 3;

/// A campaign that could draft nothing this many waves in a row stops and says what it lacks,
/// instead of counting waves until its other limits end it.
const EMPTY_WAVES_TO_STOP: u64 = 3;

pub struct Engine {
    pub store: Arc<Store>,
    pub session: Arc<SessionManager>,
    pub governor: Arc<Governor>,
    pub crew: Arc<dyn Crew>,
    pub owner: String,
}

/// The rationale of a ladder result tried in other settings once it reached the target.
const LADDER_SWEEP: &str = "ladder sweep:";

impl Engine {
    pub fn new(
        store: Arc<Store>,
        session: Arc<SessionManager>,
        governor: Arc<Governor>,
        crew: Arc<dyn Crew>,
    ) -> Self {
        // Earlier versions put built-in templates in every database: unused ones go.
        archetypes::retire_builtins(&store).ok();
        Self {
            store,
            session,
            governor,
            crew,
            owner: format!("pid-{}-{}", std::process::id(), pw_store::new_id()),
        }
    }

    // ── The board ────────────────────────────────────────────────────────────────────────────────

    /// Posts a message on the crew's board. A board that cannot be written never stops research.
    pub(crate) fn post(&self, thread: &str, from: &str, to: &str, kind: &str, body: String, data: Value) {
        let _ = self.store.post_message(&pw_store::crew::NewMessage {
            thread: thread.into(),
            from_role: from.into(),
            to_role: to.into(),
            kind: kind.into(),
            body,
            data,
            provider: None,
            model: None,
        });
    }

    /// Posts what the crew said since the last call in `thread`.
    pub(crate) fn flush_crew(&self, thread: &str) {
        for mut m in self.crew.take_messages() {
            m.thread = thread.into();
            let _ = self.store.post_message(&m);
        }
    }

    // ── Missions ─────────────────────────────────────────────────────────────────────────────────

    /// Plans a mission for `intent` (empty: recommend) and stores it as a draft you can edit.
    pub async fn plan_mission(&self, intent: &str) -> Result<String> {
        let (mut plan, planner) = self.crew.plan(&self.store, intent).await?;
        // The agents choose a sweep for survivors; the plan shows it, and you can change it.
        for c in &mut plan.campaigns {
            if c.spec.sweep.is_empty() {
                c.spec.sweep = crate::autopilot::agents_sweep(&self.store, &c.spec)?;
            }
        }
        let mode = if intent.trim().is_empty() {
            "recommended"
        } else {
            "asked"
        };
        let id = self
            .store
            .create_mission(intent, mode, &plan.to_value(), &planner)?;
        self.store.journal(
            None,
            Some(&id),
            "plan",
            &planner,
            &plan.summary,
            &json!({ "rationale": plan.rationale, "decisions": self.crew.take_decisions() }),
        )?;
        let said = self.crew.take_messages();
        if said.is_empty() {
            self.post(
                &id,
                "strategist",
                "you",
                "proposal",
                format!("Planned by the {planner}: {}", plan.summary),
                json!({ "campaigns": plan.campaigns.len(), "simulations": plan.estimated_sims }),
            );
        }
        for mut m in said {
            m.thread = id.clone();
            let _ = self.store.post_message(&m);
        }
        Ok(id)
    }

    /// Creates a draft mission from a plan made outside the planner (for example a campaign of
    /// chosen templates from the Template Studio). Returns its id.
    pub fn mission_from_plan(&self, intent: &str, plan: &MissionPlan) -> Result<String> {
        for c in &plan.campaigns {
            let mut problems = c.spec.problems();
            problems.extend(c.spec.access_problems(&self.store)?);
            if !problems.is_empty() {
                return Err(EngineError::Invalid(format!(
                    "{}: {}",
                    c.name,
                    problems.join("; ")
                )));
            }
        }
        let mut plan = plan.clone();
        plan.retotal();
        let id = self
            .store
            .create_mission(intent, "asked", &plan.to_value(), "you")?;
        self.store.journal(
            None,
            Some(&id),
            "plan",
            "you",
            &plan.summary,
            &json!({ "rationale": plan.rationale }),
        )?;
        Ok(id)
    }

    /// Replaces a draft mission's plan with your edits.
    pub fn edit_mission_plan(&self, mission_id: &str, plan: &MissionPlan) -> Result<()> {
        for c in &plan.campaigns {
            let mut problems = c.spec.problems();
            problems.extend(c.spec.access_problems(&self.store)?);
            if !problems.is_empty() {
                return Err(EngineError::Invalid(format!(
                    "{}: {}",
                    c.name,
                    problems.join("; ")
                )));
            }
        }
        let mut plan = plan.clone();
        plan.retotal();
        self.store
            .update_mission_plan(mission_id, &plan.to_value(), "you")?;
        Ok(())
    }

    /// Starts a mission: creates its campaigns (once) and a task for each. Returns the task ids.
    pub fn start_mission(&self, mission_id: &str) -> Result<Vec<String>> {
        let mission = self.store.mission(mission_id)?;
        if mission.deleted_at.is_some() || !matches!(mission.status, RunStatus::Draft | RunStatus::Paused | RunStatus::Running) {
            return Err(EngineError::Invalid("This mission cannot be started.".into()));
        }
        let plan =
            MissionPlan::from_value(&mission.plan).map_err(|e| EngineError::Invalid(format!("plan: {e}")))?;
        let mut existing = self.store.campaigns(Some(mission_id), false)?;
        if existing.is_empty() {
            for (i, pc) in plan.campaigns.iter().enumerate() {
                let mut problems = pc.spec.problems();
                problems.extend(pc.spec.access_problems(&self.store)?);
                if !problems.is_empty() {
                    return Err(EngineError::Invalid(format!(
                        "{}: {}",
                        pc.name,
                        problems.join("; ")
                    )));
                }
                let seed = seed_from(&format!("{mission_id}:{i}"));
                self.store.create_campaign(
                    &pc.name,
                    &pc.objective,
                    pc.spec.kind.as_str(),
                    Some(mission_id),
                    plan.hypothesis_id.as_deref(),
                    &pc.spec.to_value(),
                    seed,
                )?;
            }
            existing = self.store.campaigns(Some(mission_id), false)?;
        }
        let mut tasks = Vec::new();
        for c in existing.iter().filter(|c| {
            !matches!(
                c.status,
                RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
            )
        }) {
            tasks.push(self.start_campaign(&c.id)?);
        }
        self.store
            .set_mission_status(mission_id, RunStatus::Running, None)?;
        self.store.journal(
            None,
            Some(mission_id),
            "start",
            "you",
            &format!("Started {} campaign(s)", tasks.len()),
            &Value::Null,
        )?;
        Ok(tasks)
    }

    pub fn pause_mission(&self, mission_id: &str) -> Result<()> {
        let mission = self.store.mission(mission_id)?;
        if mission.deleted_at.is_some() || mission.status != RunStatus::Running {
            return Err(EngineError::Invalid("Only a running mission can be paused.".into()));
        }
        for c in self.store.campaigns(Some(mission_id), false)? {
            if c.status == RunStatus::Running {
                self.pause_campaign(&c.id)?;
            }
        }
        self.store
            .set_mission_status(mission_id, RunStatus::Paused, None)?;
        Ok(())
    }

    pub fn resume_mission(&self, mission_id: &str) -> Result<()> {
        self.store.reconcile_mission_pause(mission_id)?;
        let mission = self.store.mission(mission_id)?;
        if mission.deleted_at.is_some() || mission.status != RunStatus::Paused {
            return Err(EngineError::Invalid("Only a paused mission can be resumed.".into()));
        }
        for c in self.store.campaigns(Some(mission_id), false)? {
            if c.status == RunStatus::Paused {
                self.resume_campaign(&c.id)?;
            }
        }
        Ok(())
    }

    pub fn stop_mission(&self, mission_id: &str) -> Result<()> {
        self.store.set_mission_status(mission_id, RunStatus::Stopped, None)?;
        for c in self.store.campaigns(Some(mission_id), false)? {
            if matches!(
                c.status,
                RunStatus::Running | RunStatus::Paused | RunStatus::Draft | RunStatus::Failed | RunStatus::Stopped
            ) {
                self.stop_campaign(&c.id, "stopped by you")?;
            }
        }
        Ok(())
    }

    // ── Campaign control ─────────────────────────────────────────────────────────────────────────

    /// Creates (or re-queues) the campaign's task. Returns its id.
    pub fn start_campaign(&self, campaign_id: &str) -> Result<String> {
        let c = self.store.campaign(campaign_id)?;
        let mission = c.mission_id.as_deref().map(|id| self.store.mission(id)).transpose()?;
        if c.status == RunStatus::Stopped || c.deleted_at.is_some()
            || mission.is_some_and(|m| m.status == RunStatus::Stopped || m.deleted_at.is_some())
        {
            return Err(EngineError::Invalid("This campaign has been stopped or moved to Trash.".into()));
        }
        let spec = self.spec_of(campaign_id)?;
        let mut problems = spec.problems();
        problems.extend(spec.access_problems(&self.store)?);
        if !problems.is_empty() {
            return Err(EngineError::Invalid(problems.join("; ")));
        }
        self.store.hold_campaign_jobs(campaign_id, false)?;
        if let Some(task) = c.task_id.as_deref().and_then(|t| self.store.task(t).ok()) {
            match task.state {
                TaskState::Paused => self.store.resume_task(&task.id)?,
                TaskState::Failed | TaskState::Cancelled => self.store.retry_task(&task.id)?,
                _ => {}
            }
            self.store
                .set_campaign_status(campaign_id, RunStatus::Running, None)?;
            return Ok(task.id);
        }
        let task = self.store.create_task(&NewTask {
            kind: CAMPAIGN_TASK.into(),
            title: format!("Campaign: {}", c.name),
            subject_id: Some(campaign_id.into()),
            ..NewTask::default()
        })?;
        self.store.set_campaign_task(campaign_id, &task)?;
        self.store
            .set_campaign_status(campaign_id, RunStatus::Running, None)?;
        Ok(task)
    }

    pub fn pause_campaign(&self, campaign_id: &str) -> Result<()> {
        pause_campaign_in(&self.store, campaign_id, "you")
    }

    pub fn resume_campaign(&self, campaign_id: &str) -> Result<String> {
        let c = self.store.campaign(campaign_id)?;
        self.store.journal(
            Some(campaign_id),
            c.mission_id.as_deref(),
            "resume",
            "you",
            "Resumed",
            &Value::Null,
        )?;
        self.start_campaign(campaign_id)
    }

    /// Stops a campaign for good. Queued simulations are cancelled; ones already with BRAIN finish
    /// and are recorded (they were charged).
    pub fn stop_campaign(&self, campaign_id: &str, reason: &str) -> Result<()> {
        stop_campaign_in(&self.store, campaign_id, reason)
    }

    /// Amends a campaign that is not running: its name and objective, and its spec as a new,
    /// journaled version (a draft that never ran has its first version replaced). The kind of
    /// campaign stays as it started. Returns the spec version in force afterwards.
    pub fn amend_campaign(
        &self,
        campaign_id: &str,
        name: &str,
        objective: &str,
        spec: &CampaignSpec,
        reason: &str,
    ) -> Result<i64> {
        let c = self.store.campaign(campaign_id)?;
        if c.status == RunStatus::Running {
            return Err(EngineError::Invalid(
                "pause the campaign before amending it".into(),
            ));
        }
        let name = name.trim();
        if name.is_empty() {
            return Err(EngineError::Invalid("a campaign needs a name".into()));
        }
        let mut problems = spec.problems();
        problems.extend(spec.access_problems(&self.store)?);
        if !problems.is_empty() {
            return Err(EngineError::Invalid(problems.join("; ")));
        }
        let current = self.spec_of(campaign_id)?;
        if c.started_at.is_some() && current.kind != spec.kind {
            let what = |k: CampaignKind| match k {
                CampaignKind::Regular => "regular alphas",
                CampaignKind::SuperAlpha => "SuperAlphas",
                CampaignKind::Ladder => "an Operator Ladder",
            };
            return Err(EngineError::Invalid(format!(
                "this campaign makes {}; plan a new campaign for {}",
                what(current.kind),
                what(spec.kind)
            )));
        }
        if name != c.name || objective.trim() != c.objective {
            self.store.rename_campaign(campaign_id, name, objective.trim())?;
        }
        let value = spec.to_value();
        if value == current.to_value() {
            return Ok(c.spec_version);
        }
        let reason = reason.trim();
        let draft = c.status == RunStatus::Draft && c.started_at.is_none();
        if reason.is_empty() && !draft {
            return Err(EngineError::Invalid(
                "say why it changes: the reason is kept with the new version".into(),
            ));
        }
        Ok(self.store.revise_campaign_spec(campaign_id, &value, reason)?)
    }

    fn spec_of(&self, campaign_id: &str) -> Result<CampaignSpec> {
        let v = self.store.campaign_spec(campaign_id)?;
        CampaignSpec::from_value(&v.spec).map_err(|e| EngineError::Invalid(format!("campaign spec: {e}")))
    }

    // ── Running ──────────────────────────────────────────────────────────────────────────────────

    /// Start-up recovery: interrupted tasks and orphaned simulations.
    pub fn recover(&self) -> Result<usize> {
        let tasks = self.store.recover_tasks()?;
        for campaign in self.store.pending_campaign_pauses()? {
            pause_campaign_in(&self.store, &campaign, "system")?;
        }
        self.store.reconcile_mission_pauses()?;
        let jobs = driver::recover(&self.store)?;
        Ok(tasks.len() + jobs)
    }

    /// Runs queued campaign tasks until none is left (or `stop` turns true). Waiting tasks are
    /// woken when due. Returns how many runs finished one way or another.
    pub async fn run_queued(&self, stop: &std::sync::atomic::AtomicBool) -> Result<usize> {
        let mut ran = 0;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            self.store.wake_tasks(None)?;
            let Some(task) = self.store.claim_task(
                &self.owner,
                &[CAMPAIGN_TASK, crate::autopilot::AUTOPILOT_TASK],
                LEASE_MS,
            )?
            else {
                break;
            };
            let subject = task.subject_id.as_deref().unwrap_or_default();
            if task.kind == crate::autopilot::AUTOPILOT_TASK {
                self.run_autopilot_task(&task.id, subject).await;
            } else {
                self.run_campaign_task(&task.id, subject, stop).await;
            }
            ran += 1;
        }
        Ok(ran)
    }

    /// Claims and runs one campaign's task in the foreground.
    pub async fn run_campaign(
        &self,
        campaign_id: &str,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<RunOutcome> {
        let c = self.store.campaign(campaign_id)?;
        let task_id = match c.task_id {
            Some(t) => t,
            None => self.start_campaign(campaign_id)?,
        };
        self.store.wake_tasks(None)?;
        if self
            .store
            .claim_task_id(&task_id, &self.owner, LEASE_MS)?
            .is_none()
        {
            let t = self.store.task(&task_id)?;
            return Ok(match t.state {
                TaskState::Waiting => RunOutcome::Waiting(t.wait_reason.unwrap_or_default()),
                TaskState::Done => RunOutcome::Completed(c.stop_reason.unwrap_or_else(|| "done".into())),
                other => RunOutcome::Failed(format!("the campaign's task is {}", other.as_str())),
            });
        }
        Ok(self.run_campaign_task(&task_id, campaign_id, stop).await)
    }

    async fn run_campaign_task(
        &self,
        task_id: &str,
        campaign_id: &str,
        stop: &std::sync::atomic::AtomicBool,
    ) -> RunOutcome {
        let outcome = self.drive(task_id, campaign_id, stop).await;
        match outcome {
            Ok(RunOutcome::Interrupted) => {
                // Paused or cancelled from the task list: the campaign follows its task.
                self.follow_task(task_id, campaign_id);
                RunOutcome::Interrupted
            }
            Ok(o) => o,
            Err(EngineError::Session(SessionError::Locked(_))) => {
                let _ = self.store.wait_task(task_id, &self.owner, "signIn", i64::MAX);
                RunOutcome::Waiting("signIn".into())
            }
            Err(e) => {
                let msg = e.to_string();
                let _ = self.store.fail_task(task_id, &self.owner, &msg, None);
                let _ = self
                    .store
                    .set_campaign_status(campaign_id, RunStatus::Failed, Some(&msg));
                let _ = self
                    .store
                    .journal(Some(campaign_id), None, "error", "system", &msg, &Value::Null);
                RunOutcome::Failed(msg)
            }
        }
    }

    fn follow_task(&self, task_id: &str, campaign_id: &str) {
        let (Ok(task), Ok(c)) = (self.store.task(task_id), self.store.campaign(campaign_id)) else {
            return;
        };
        match task.state {
            TaskState::Paused if c.status != RunStatus::Paused => {
                let _ = pause_campaign_in(&self.store, campaign_id, "you");
            }
            TaskState::Cancelled if c.status != RunStatus::Stopped => {
                let _ = stop_campaign_in(&self.store, campaign_id, "cancelled from the task list");
            }
            _ => {}
        }
    }

    async fn drive(
        &self,
        task_id: &str,
        campaign_id: &str,
        stop: &std::sync::atomic::AtomicBool,
    ) -> Result<RunOutcome> {
        let task = self.store.task(task_id)?;
        let campaign = self.store.campaign(campaign_id)?;
        if campaign.status == RunStatus::Stopped || campaign.deleted_at.is_some()
            || campaign.mission_id.as_deref().map(|id| self.store.mission(id)).transpose()?
                .is_some_and(|m| m.status == RunStatus::Stopped || m.deleted_at.is_some())
        {
            let _ = self.store.cancel_task(task_id);
            return Ok(RunOutcome::Interrupted);
        }
        let mission = campaign.mission_id.clone();
        let spec = self.spec_of(campaign_id)?;
        let mut cp: Checkpoint = serde_json::from_value(task.checkpoint.clone()).unwrap_or_default();
        self.store
            .set_campaign_status(campaign_id, RunStatus::Running, None)?;
        let msg = if task.attempts > 1 {
            "Resumed from the last checkpoint"
        } else {
            "Started"
        };
        self.store.journal(
            Some(campaign_id),
            mission.as_deref(),
            "start",
            "system",
            msg,
            &json!({ "crew": self.crew.name() }),
        )?;
        driver::recover(&self.store)?;
        // What the account may use is known before anything is simulated.
        if self.store.access()?.is_empty() {
            match pw_sync::catalog::sync_access(&self.session, &self.store, Some(&self.governor)).await {
                Ok(_) => {}
                Err(pw_sync::SyncError::Session(SessionError::Locked(s))) => {
                    return Err(EngineError::Session(SessionError::Locked(s)));
                }
                Err(e) => tracing::warn!("could not fetch what this account may use: {e}"),
            }
        }
        let refused = spec.access_problems(&self.store)?;
        if !refused.is_empty() {
            return Err(EngineError::Invalid(refused.join("; ")));
        }
        let pool = self.load_pool(&spec)?;
        let arms = match spec.kind {
            CampaignKind::Regular => generator::arms(&spec, &pool),
            CampaignKind::SuperAlpha => supercampaign::arms(&self.store, &spec)?,
            // Each rung's operators become arms as they are tried.
            CampaignKind::Ladder => Vec::new(),
        };
        for arm in arms {
            self.store.ensure_arm(campaign_id, &arm, 1.0, 1.0)?;
        }
        let started = campaign.started_at.unwrap_or_else(now_ms);

        loop {
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                // Leave the lease to expire: the next start resumes exactly here.
                return Ok(RunOutcome::Interrupted);
            }
            let c = self.store.campaign(campaign_id)?;
            let funnel = self.store.funnel(campaign_id)?;
            let count = |s: &str| funnel.get(s).copied().unwrap_or(0) as u64;
            let shortlisted = count("shortlisted") + count("described") + count("submitted");
            let in_flight = count("proposed")
                + count("queued")
                + count("simulating")
                + count("simulated")
                + count("screened");
            let local_passed = count("local") + count("robust") + shortlisted;
            let progress = Progress {
                done: c.sims_used as u64,
                total: Some(spec.budget.sims),
                message: format!(
                    "{} simulations, {} past the local gates, {} shortlisted",
                    c.sims_used, local_passed, shortlisted
                ),
            };
            if self
                .store
                .heartbeat_task(
                    task_id,
                    &self.owner,
                    LEASE_MS,
                    Some(&progress),
                    Some(&serde_json::to_value(&cp).unwrap_or_default()),
                )
                .is_err()
            {
                return Ok(RunOutcome::Interrupted);
            }

            // Budget: new waves leave a reserve so the last survivors can still be refined.
            let remaining = spec.budget.sims.saturating_sub(c.sims_used as u64);
            let reserve = if spec.refine.enabled {
                u64::from(spec.refine.max_per_survivor) * 2
            } else {
                0
            };
            let for_waves = if spec.budget.sims > reserve * 2 {
                remaining.saturating_sub(reserve)
            } else {
                remaining
            };

            // Stop rules.
            let wall = (now_ms() - started) as f64 / 3_600_000.0;
            let reason = if shortlisted >= spec.stop.shortlist_target {
                Some(format!(
                    "shortlist target of {} reached",
                    spec.stop.shortlist_target
                ))
            } else if for_waves == 0 && in_flight == 0 && count("local") == 0 && count("robust") == 0 {
                Some(if remaining == 0 {
                    format!("simulation budget of {} used", spec.budget.sims)
                } else {
                    format!(
                        "simulation budget of {} used ({remaining} kept for refinements were not needed)",
                        spec.budget.sims
                    )
                })
            } else if let Some(r) = cp
                .ladder_stop
                .clone()
                .filter(|_| in_flight == 0 && count("local") == 0 && count("robust") == 0)
            {
                Some(format!("Operator Ladder: {r}"))
            } else if let Some(r) = cp.blocked.clone().filter(|_| in_flight == 0) {
                Some(r)
            } else if cp.empty_waves >= EMPTY_WAVES_TO_STOP && in_flight == 0 {
                Some(self.nothing_to_draft(&spec, &pool))
            } else if cp.waves_without_progress >= spec.stop.max_waves_without_progress && in_flight == 0 {
                Some(format!(
                    "{} waves in a row without a candidate past the local gates",
                    cp.waves_without_progress
                ))
            } else if wall >= spec.budget.wall_hours {
                Some(format!(
                    "wall-clock limit of {} h reached",
                    spec.budget.wall_hours
                ))
            } else {
                None
            };
            if let Some(reason) = reason {
                self.finish(task_id, campaign_id, mission.as_deref(), &reason)
                    .await?;
                return Ok(RunOutcome::Completed(reason));
            }
            if !spec.hours_utc.is_empty() {
                let hour = ((now_ms() / 3_600_000) % 24) as u8;
                if !spec.hours_utc.contains(&hour) {
                    let next = (now_ms() / 3_600_000 + 1) * 3_600_000;
                    self.store.wait_task(task_id, &self.owner, "schedule", next)?;
                    return Ok(RunOutcome::Waiting("schedule".into()));
                }
            }

            let mut busy = false;
            // Campaigns take turns: one without simulations out starts only when a lane is free
            // (Settings → Simulation, campaigns at once; one by default).
            let lanes = self.store.concurrency()?.lanes;
            let has_lane = in_flight > 0 || self.store.campaigns_holding_lanes(campaign_id)? < lanes;
            if !has_lane && !cp.waiting_for_lane {
                cp.waiting_for_lane = true;
                self.store.journal(
                    Some(campaign_id),
                    mission.as_deref(),
                    "wait",
                    "system",
                    &format!(
                        "Waiting for its turn: {lanes} campaign(s) simulate at once (Settings → Simulation), and that many are running"
                    ),
                    &Value::Null,
                )?;
            } else if has_lane && cp.waiting_for_lane {
                cp.waiting_for_lane = false;
                self.store.journal(
                    Some(campaign_id),
                    mission.as_deref(),
                    "resume",
                    "system",
                    "Its turn: simulating",
                    &Value::Null,
                )?;
            }
            // What became of earlier alphas (submitted, correlation checks) teaches their arms.
            if self.credit_later(campaign_id)? > 0 {
                busy = true;
            }
            // 1. Feed the pipeline with a new wave when it runs low and budget remains.
            if has_lane
                && in_flight < spec.wave_size as u64
                && for_waves > 0
                && cp.ladder_stop.is_none()
                && cp.blocked.is_none()
            {
                let added = if spec.kind == CampaignKind::Ladder {
                    let (added, stop) = self
                        .generate_ladder_wave(campaign_id, &c, &spec, &pool, for_waves)
                        .await?;
                    if stop.is_some() {
                        cp.ladder_stop = stop;
                    }
                    added
                } else if spec.kind == CampaignKind::SuperAlpha {
                    let (added, count_error) = self
                        .generate_super_wave(campaign_id, &c, &spec, for_waves)
                        .await?;
                    match count_error {
                        Some(why) => {
                            cp.super_count_failures += 1;
                            self.store.journal(
                                Some(campaign_id),
                                None,
                                "warning",
                                "rules",
                                &format!(
                                    "BRAIN counted none of this wave's selections ({}/{SUPER_COUNT_FAILURES_TO_STOP}): {why}",
                                    cp.super_count_failures
                                ),
                                &json!({ "reason": why }),
                            )?;
                            if cp.super_count_failures >= SUPER_COUNT_FAILURES_TO_STOP {
                                cp.blocked = Some(format!(
                                    "SuperAlphas: BRAIN could not count what the selections pick, {SUPER_COUNT_FAILURES_TO_STOP} waves in a row ({why}). Check the selections in the plan, or start the campaign again when BRAIN answers"
                                ));
                            }
                        }
                        None => cp.super_count_failures = 0,
                    }
                    added
                } else {
                    self.generate_wave(campaign_id, &c, &spec, &pool, for_waves)
                        .await?
                };
                if added > 0 {
                    busy = true;
                    cp.empty_waves = 0;
                    if local_passed > cp.local_passed_at_last_wave {
                        cp.waves_without_progress = 0;
                    } else {
                        cp.waves_without_progress += 1;
                    }
                    cp.local_passed_at_last_wave = local_passed;
                } else if in_flight == 0 {
                    cp.waves_without_progress += 1;
                    cp.empty_waves += 1;
                }
            }
            // 2. Turn proposals into trials and queue jobs (within the budget).
            busy |= self.queue_proposed(campaign_id, &c.name, &spec)? > 0;
            // 3. Drive simulations.
            let step = driver::step(&self.session, &self.store, &self.governor).await?;
            busy |= step.sent > 0 || !step.finished.is_empty() || !step.failed.is_empty();
            if let Some(held) = &step.held {
                tracing::info!("simulations held: {held}");
            }
            self.collect_results(campaign_id)?;
            // 4–8. The funnel.
            busy |= self.screen(campaign_id, &spec)? > 0;
            busy |= self.local_gates(campaign_id, &spec).await? > 0;
            busy |= self.robustness(campaign_id, &spec).await? > 0;
            busy |= self.shortlist(campaign_id)? > 0;
            busy |= self.describe(campaign_id, &c.name, &spec).await? > 0;
            if !busy {
                tokio::time::sleep(driver::next_wait(&self.store).min(Duration::from_secs(5))).await;
            }
        }
    }

    /// Why a campaign could draft nothing, and what would let it: the data, the templates, the
    /// operators or the AI it was given.
    fn nothing_to_draft(&self, spec: &CampaignSpec, pool: &Pool) -> String {
        let s = &spec.scope;
        let scope = format!("{} {} D{}", s.region, s.universe, s.delay);
        if spec.kind == CampaignKind::SuperAlpha {
            return format!(
                "nothing new could be drafted: no fresh selection of your alphas in {scope}; simulate or fetch more alphas there first"
            );
        }
        if generator::data_fields(spec, pool).is_empty() {
            return format!(
                "nothing to draft from: the data chosen has no fields Pitwall knows in {scope}; fetch this scope's data fields on the Data screen, or choose other data"
            );
        }
        let templates = spec.generator.sources.templates > 0.0 && !pool.archetypes.is_empty();
        let operators = spec.generator.sources.grammar > 0.0
            && self.store.operators(true).map(|o| !o.is_empty()).unwrap_or(false);
        // The AI counts only when a provider is connected, not merely switched on.
        let ai = spec.use_ai
            && spec.generator.ai_drafts > 0
            && pool.allows("ai.draft")
            && self.crew.name() != "rules";
        if !templates && !operators && !ai {
            return "nothing to draft with: no templates, no operators fetched for this account, and no AI connected; fetch the account's operators on the Data screen, write a template in Workbench → Templates, or connect an AI provider".into();
        }
        "nothing new could be drafted: every idea from this data has been tried; choose more data, add templates, or turn the AI on".into()
    }

    fn load_pool(&self, spec: &CampaignSpec) -> Result<Pool> {
        Ok(generator::load_pool(&self.store, &spec.scope)?)
    }

    /// The campaign's results worth changing (best first) and its tries per expression family.
    fn history(&self, campaign_id: &str, spec: &CampaignSpec) -> Result<generator::History> {
        let all = self.store.candidates(campaign_id, &[], None)?;
        let mut history = generator::History::default();
        // Per family: candidates that failed, and whether any passed the screen.
        let mut outcomes: HashMap<String, (u32, bool)> = HashMap::new();
        for c in &all {
            if let Some(f) = &c.family_hash {
                *history.families.entry(f.clone()).or_default() += 1;
                let o = outcomes.entry(f.clone()).or_default();
                match c.stage {
                    Stage::Rejected => o.0 += 1,
                    Stage::Screened
                    | Stage::Local
                    | Stage::Robust
                    | Stage::Shortlisted
                    | Stage::Described
                    | Stage::Submitted => o.1 = true,
                    _ => {}
                }
            }
        }
        if let Some(burn) = spec.gates.family_burn {
            history.burned = outcomes
                .into_iter()
                .filter(|(_, (failed, passed))| !passed && *failed >= burn.max(1))
                .map(|(f, _)| f)
                .collect();
        }
        let floor = 0.5 * spec.gates.min_sharpe.max(0.1);
        let mut parents: Vec<crate::mutate::Parent> = all
            .iter()
            .filter(|c| c.stage != Stage::Rejected || c.reject_gate.as_deref() != Some("scrutineer"))
            .filter_map(|c| {
                let sharpe = c.metrics.get("sharpe")?.as_f64()?;
                Some(crate::mutate::Parent {
                    id: c.id.clone(),
                    expression: c.expression.clone(),
                    sharpe,
                    fitness: c.metrics.get("fitness").and_then(Value::as_f64).unwrap_or(0.0),
                    turnover: c.metrics.get("turnover").and_then(Value::as_f64).unwrap_or(0.0),
                })
            })
            .filter(|p| p.sharpe.abs() >= floor)
            .collect();
        parents.sort_by(|a, b| b.quality().total_cmp(&a.quality()).then_with(|| a.id.cmp(&b.id)));
        parents.truncate(12);
        history.parents = parents;
        // The campaign's own candidates and your latest simulations: their operators are drawn less.
        let recent = self.store.recent_expressions(300)?;
        history.operators = generator::operator_use(
            all.iter()
                .map(|c| c.expression.as_str())
                .chain(recent.iter().map(String::as_str)),
        );
        Ok(history)
    }

    async fn generate_wave(
        &self,
        campaign_id: &str,
        c: &pw_store::campaigns::Campaign,
        spec: &CampaignSpec,
        pool: &Pool,
        remaining: u64,
    ) -> Result<usize> {
        let wave_no = c.waves + 1;
        let posteriors: HashMap<String, (f64, f64)> = self
            .store
            .arms(campaign_id)?
            .into_iter()
            .map(|a| (a.arm, (a.alpha, a.beta)))
            .collect();
        let mut wave_spec = spec.clone();
        wave_spec.wave_size = spec.wave_size.min(remaining as usize).max(1);
        let store = self.store.clone();
        let history = self.history(campaign_id, spec)?;
        let mut proposals = generator::wave(
            &wave_spec,
            pool,
            &history,
            c.seed,
            wave_no,
            &posteriors,
            &mut |h| store.request_seen(h).unwrap_or(true),
        );
        // The Engineer may add its own ideas (AI only, and only while AI drafting is on).
        if spec.use_ai && spec.generator.ai_drafts > 0 && pool.allows("ai.draft") {
            let fields: Vec<String> = generator::data_fields(&wave_spec, pool)
                .into_iter()
                .take(200)
                .map(generator::field_brief)
                .collect();
            // Templates switched off are not used at all, not even as what the Engineer is told
            // is already covered.
            let templates: &[pw_store::knowledge::Archetype] = if spec.generator.sources.templates > 0.0 {
                &pool.archetypes
            } else {
                &[]
            };
            let drafts = self
                .crew
                .propose(
                    campaign_id,
                    spec,
                    templates,
                    &fields,
                    spec.generator.ai_drafts.min(crate::spec::AI_DRAFTS_MAX),
                )
                .await;
            let drafted = drafts.len();
            let before = proposals.len();
            for d in drafts {
                if let Some(p) = self.validate_draft(&d, spec, pool) {
                    proposals.push(p);
                }
            }
            let kept = proposals.len() - before;
            // The Engineer drafted but some were dropped: say so on the board, so a generation that
            // shows in the API log but loads nothing is explained rather than silent.
            if drafted > kept {
                self.post(
                    campaign_id,
                    "engineer",
                    "you",
                    "note",
                    format!(
                        "Drafted {drafted}, loaded {kept}; {} dropped — they did not compile in this scope, were not one of the campaign's structures, used data or fields outside it, or had been tried before.",
                        drafted - kept
                    ),
                    json!({ "drafted": drafted, "kept": kept }),
                );
            }
        }
        self.add_proposals(campaign_id, c, spec, wave_no, proposals).await
    }

    /// A wave of an Operator Ladder: the current rung's next expressions, or the next rung's once
    /// the current one is judged; and why the ladder ends, when it does.
    async fn generate_ladder_wave(
        &self,
        campaign_id: &str,
        c: &pw_store::campaigns::Campaign,
        spec: &CampaignSpec,
        pool: &Pool,
        remaining: u64,
    ) -> Result<(usize, Option<String>)> {
        let all = self.store.candidates(campaign_id, &[], None)?;
        let store = self.store.clone();
        let plan = crate::ladder::plan(&self.store, spec, pool, &all, &mut |h| {
            store.request_seen(h).unwrap_or(true)
        })?;
        if let Some(stop) = plan.stop {
            // The target reached: try it in other settings first (once), then say where it is best.
            if let Some(hit_id) = plan.hit.as_deref().filter(|_| spec.ladder.sweep_after) {
                // Tried in other settings already: by this step, or by the funnel's own sweep of
                // survivors (the same expression, other settings).
                let hit_expr = all
                    .iter()
                    .find(|c| c.id == hit_id)
                    .map(|c| c.canonical_hash.clone());
                let swept = all.iter().any(|c| {
                    c.rationale.starts_with(LADDER_SWEEP)
                        || (c.rationale.starts_with("sweep:") && Some(c.canonical_hash.clone()) == hit_expr)
                });
                if !swept {
                    let added = self.ladder_sweep(campaign_id, spec, &all, hit_id)?;
                    if added > 0 {
                        return Ok((added, None));
                    }
                }
                if let Some(h) = all.iter().find(|c| c.id == hit_id) {
                    let s: pw_brain::Settings = serde_json::from_value(h.settings.clone())
                        .unwrap_or_else(|_| spec.simulation_settings());
                    return Ok((
                        0,
                        Some(format!(
                            "{stop} in {} · {}{}",
                            s.universe,
                            s.neutralization,
                            if swept {
                                ", the best of the settings tried"
                            } else {
                                ""
                            }
                        )),
                    ));
                }
            }
            return Ok((0, Some(stop)));
        }
        if plan.waiting || plan.untried.is_empty() {
            return Ok((0, None));
        }
        let first = !all
            .iter()
            .any(|x| crate::ladder::rung_of(&x.arm) == Some(plan.rung));
        if first {
            let left_out: Vec<String> = plan
                .skipped
                .iter()
                .take(12)
                .map(|s| format!("{} on {}: {}", s.operator, s.input, s.reason))
                .collect();
            self.store.journal(
                Some(campaign_id),
                None,
                "ladder",
                "rules",
                &format!(
                    "Operator Ladder rung {}: {} expression(s){}{}",
                    plan.rung,
                    plan.untried.len(),
                    if plan.notes.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", plan.notes.join("; "))
                    },
                    if plan.skipped.is_empty() {
                        String::new()
                    } else {
                        format!("; {} left out, e.g. {}", plan.skipped.len(), left_out.join("; "))
                    }
                ),
                &json!({ "rung": plan.rung, "expressions": plan.untried.len(), "skipped": plan.skipped }),
            )?;
        }
        let want = spec.wave_size.min(remaining as usize).max(1);
        let proposals = crate::ladder::proposals(&plan, spec, want);
        let added = self
            .add_proposals(campaign_id, c, spec, c.waves + 1, proposals)
            .await?;
        Ok((added, None))
    }

    /// The result that reached a ladder's target, tried in other settings: the campaign's sweep, or
    /// (none set) two other neutralizations and another universe of the region, as the planner's
    /// agents choose them. Returns how many were added.
    fn ladder_sweep(
        &self,
        campaign_id: &str,
        spec: &CampaignSpec,
        all: &[Candidate],
        hit_id: &str,
    ) -> Result<usize> {
        let Some(hit) = all.iter().find(|c| c.id == hit_id) else {
            return Ok(0);
        };
        let mut swept_spec = spec.clone();
        if swept_spec.sweep.is_empty() {
            // The agents' choice, as for any regular campaign in this scope.
            let mut regular = spec.clone();
            regular.kind = crate::spec::CampaignKind::Regular;
            swept_spec.sweep = crate::autopilot::agents_sweep(&self.store, &regular)?;
        }
        // Around the hit's own settings.
        if let Ok(s) = serde_json::from_value::<pw_brain::Settings>(hit.settings.clone()) {
            swept_spec.settings.neutralization = s.neutralization.clone();
            swept_spec.scope.universe = s.universe.clone();
        }
        let (variants, skipped) = self.sweep_settings(&swept_spec)?;
        let mut added = 0;
        for settings in &variants {
            let why = format!(
                "{LADDER_SWEEP} {} · {}",
                settings.universe, settings.neutralization
            );
            added += usize::from(self.add_variant(
                campaign_id,
                hit,
                &hit.expression,
                settings,
                &why,
                "refinement",
            )?);
        }
        self.journal_sweep(campaign_id, &hit.expression, added, &skipped)?;
        Ok(added)
    }

    /// Proposals become candidates: the Scrutineer reviews them, each gets its settings, and the
    /// bandit counts the pulls.
    async fn add_proposals(
        &self,
        campaign_id: &str,
        c: &pw_store::campaigns::Campaign,
        spec: &CampaignSpec,
        wave_no: i64,
        proposals: Vec<Proposal>,
    ) -> Result<usize> {
        if proposals.is_empty() {
            self.store.add_campaign_usage(campaign_id, 0, 1)?;
            return Ok(0);
        }
        // The Scrutineer reviews before any simulation is spent.
        let verdicts = self.crew.scrutinize(spec, &proposals).await;
        // Near copies of an alpha you already submitted (the same idea with other numbers, or the
        // same data through nearly the same operators) fail BRAIN's self-correlation check after a
        // simulation is spent: they are skipped before it.
        let near_catalog = crate::catalog::compiler_catalog(&self.store)?.unwrap_or_default();
        let submitted = crate::similar::Submitted::load(
            &self.store,
            &near_catalog,
            &spec.scope.region,
            i64::from(spec.scope.delay),
        )?;
        let mut near_copies: Vec<String> = Vec::new();
        let mut added = 0;
        let mut pulls: HashMap<String, i64> = HashMap::new();
        let sweep = if spec.sweep.every && !spec.sweep.is_empty() {
            self.sweep_settings(spec)?
        } else {
            (Vec::new(), Vec::new())
        };
        let mut swept = 0;
        // Each candidate's settings by the campaign's plan (the same, advised, or spread in turn).
        let allocated = if spec.settings_plan.is_same() {
            Vec::new()
        } else {
            let catalog = crate::catalog::compiler_catalog(&self.store)?.unwrap_or_default();
            let exprs: Vec<String> = proposals.iter().map(|p| p.expression.clone()).collect();
            crate::allocate::allocate(
                &self.store,
                &catalog,
                &spec.simulation_settings(),
                &exprs,
                &spec.settings_plan,
            )
        };
        for (i, (p, v)) in proposals
            .iter()
            .zip(verdicts.iter().chain(std::iter::repeat(&crate::crew::Verdict {
                approve: true,
                reason: String::new(),
            })))
            .enumerate()
        {
            if !submitted.is_empty()
                && let Some(near) = crate::similar::fingerprint(&p.expression, &near_catalog)
                    .and_then(|f| submitted.nearest(&f))
            {
                near_copies.push(near.why);
                continue;
            }
            let (settings, request_hash) = match allocated.get(i) {
                Some(s) => {
                    let hash = fingerprint(SimulationKind::Regular, &[&p.canonical_hash], s);
                    if hash != p.request_hash && self.store.request_seen(&hash)? {
                        continue;
                    }
                    (serde_json::to_value(s).unwrap_or_default(), hash)
                }
                None => (spec.simulation_settings_value(), p.request_hash.clone()),
            };
            let (id, fresh) = self.store.add_candidate(&NewCandidate {
                campaign_id: campaign_id.into(),
                spec_version: c.spec_version,
                wave: wave_no,
                arm: p.arm.clone(),
                archetype_id: Some(p.archetype_id.clone()),
                archetype_version: Some(p.archetype_version),
                expression: p.expression.clone(),
                canonical_hash: Some(p.canonical_hash.clone()),
                family_hash: Some(p.family_hash.clone()),
                structure: Some(structure_name(p.structure).into()),
                fields: p.fields.clone(),
                settings,
                request_hash,
                rationale: p.rationale.clone(),
                origin: p.origin.clone(),
                parent_id: p.parent_id.clone(),
            })?;
            if !fresh {
                continue;
            }
            for g in gates::pre_simulation(structure_name(p.structure), p.fields.len(), spec.max_fields) {
                self.store.record_gate(&id, &g)?;
            }
            let review = pw_store::campaigns::GateRecord {
                gate: "scrutineer".into(),
                class: "free".into(),
                value: None,
                threshold: None,
                passed: v.approve,
                detail: v.reason.clone(),
                at: 0,
            };
            self.store.record_gate(&id, &review)?;
            if !v.approve {
                self.store
                    .set_candidate_stage(&id, Stage::Rejected, Some("scrutineer"))?;
            }
            *pulls.entry(p.arm.clone()).or_default() += 1;
            added += 1;
            // Every expression in every setting of the sweep, as candidates of their own (generated,
            // with a "sweep:" rationale naming the setting).
            if v.approve && !sweep.0.is_empty() {
                let parent = self.store.candidate(&id)?;
                for settings in &sweep.0 {
                    let why = format!("sweep: {} · {}", settings.universe, settings.neutralization);
                    swept += usize::from(self.add_variant(
                        campaign_id,
                        &parent,
                        &p.expression,
                        settings,
                        &why,
                        "generator",
                    )?);
                }
            }
        }
        if spec.sweep.every && !spec.sweep.is_empty() {
            self.journal_sweep(
                campaign_id,
                &format!("wave {wave_no}'s expressions"),
                swept,
                &sweep.1,
            )?;
        }
        for (arm, n) in pulls {
            self.store.ensure_arm(campaign_id, &arm, 1.0, 1.0)?;
            self.store.pull_arm(campaign_id, &arm, n)?;
        }
        // The Scrutineer's rejections go back to the Engineer, so the next drafts can do better.
        self.flush_crew(campaign_id);
        let rejected: Vec<(&Proposal, &crate::crew::Verdict)> = proposals
            .iter()
            .zip(verdicts.iter())
            .filter(|(_, v)| !v.approve)
            .collect();
        for (p, v) in rejected.iter().take(5) {
            self.post(
                campaign_id,
                "scrutineer",
                "engineer",
                "critique",
                format!("Rejected {}: {}", p.expression, v.reason),
                json!({ "expression": p.expression, "reason": v.reason, "arm": p.arm }),
            );
        }
        self.store.add_campaign_usage(campaign_id, 0, 1)?;
        self.store.journal(
            Some(campaign_id),
            None,
            "wave",
            &self.crew.answered_by(),
            &if near_copies.is_empty() {
                format!("Wave {wave_no}: {added} new candidate(s)")
            } else {
                format!(
                    "Wave {wave_no}: {added} new candidate(s); {} near cop{} of submitted alphas skipped before simulating (e.g. {})",
                    near_copies.len(),
                    if near_copies.len() == 1 { "y" } else { "ies" },
                    near_copies[0]
                )
            },
            &json!({ "wave": wave_no, "candidates": added, "nearCopiesSkipped": near_copies, "decisions": self.crew.take_decisions() }),
        )?;
        Ok(added)
    }

    /// A wave of SuperAlpha candidates: selection × combo pairs not tried before, chosen by the
    /// bandit (at most two per arm), each selection counted by BRAIN first. A selection picking
    /// fewer alphas than the minimum is rejected without a simulation; one BRAIN could not count
    /// waits for a later wave. Returns how many were added, and why when BRAIN counted none of
    /// the selections it was asked about.
    async fn generate_super_wave(
        &self,
        campaign_id: &str,
        c: &pw_store::campaigns::Campaign,
        spec: &CampaignSpec,
        remaining: u64,
    ) -> Result<(usize, Option<String>)> {
        let wave_no = c.waves + 1;
        let posteriors: HashMap<String, (f64, f64)> = self
            .store
            .arms(campaign_id)?
            .into_iter()
            .map(|a| (a.arm, (a.alpha, a.beta)))
            .collect();
        let mut fresh = Vec::new();
        for o in supercampaign::fresh_options(&self.store, spec, c.seed, wave_no)? {
            let mut settings = spec.simulation_settings();
            driver::fit_settings(&mut settings, SimulationKind::Super, &[&o.selection, &o.combo]);
            let req = ManualRequest {
                expression: String::new(),
                settings,
                label: None,
                hypothesis_id: None,
                kind: SimulationKind::Super,
                selection: Some(o.selection.clone()),
                combo: Some(o.combo.clone()),
            };
            let compiled = compile(&req, &pw_fx::NoCatalog);
            let (true, Some(hash), Some(family), Some(request_hash)) = (
                compiled.simulatable,
                compiled.canonical_hash.clone(),
                compiled.family_hash.clone(),
                compiled.request_hash.clone(),
            ) else {
                continue;
            };
            if self.store.request_seen(&request_hash)? {
                continue;
            }
            fresh.push((o, req, hash, family, request_hash));
        }
        // Thompson sampling over the arms; ties keep the stable order.
        let mut rng = crate::rng::Rng::for_wave(c.seed, wave_no, "super");
        let mut draws: HashMap<String, f64> = HashMap::new();
        for (o, ..) in &fresh {
            if !draws.contains_key(&o.arm) {
                let (a, b) = posteriors.get(&o.arm).copied().unwrap_or((1.0, 1.0));
                draws.insert(o.arm.clone(), rng.beta(a, b));
            }
        }
        let mut order: Vec<usize> = (0..fresh.len()).collect();
        order.sort_by(|x, y| {
            draws[&fresh[*y].0.arm]
                .total_cmp(&draws[&fresh[*x].0.arm])
                .then(x.cmp(y))
        });
        let want = spec.wave_size.min(remaining as usize).max(1);
        let mut per_arm: HashMap<&str, usize> = HashMap::new();
        let mut chosen = Vec::new();
        for i in order {
            let arm = fresh[i].0.arm.as_str();
            let n = per_arm.entry(arm).or_default();
            if *n >= 2 {
                continue;
            }
            *n += 1;
            chosen.push(i);
            if chosen.len() >= want {
                break;
            }
        }
        // BRAIN counts what each selection picks (no simulation); counts are kept for a day.
        let mut to_count: Vec<String> = Vec::new();
        for i in &chosen {
            let sel = &fresh[*i].0.selection;
            if supercampaign::cached_count(&self.store, spec, sel)?.is_none() && !to_count.contains(sel) {
                to_count.push(sel.clone());
            }
        }
        let mut count_error: Option<String> = None;
        if !to_count.is_empty() {
            let settings = spec.simulation_settings();
            let counted =
                superalpha::count_selections(&self.session, &self.governor, &settings, &to_count).await?;
            let mut any = false;
            for counted in &counted {
                if let Some(n) = counted.count {
                    any = true;
                    supercampaign::remember_count(&self.store, spec, &counted.selection, n)?;
                } else {
                    tracing::info!("BRAIN did not count {}: {}", counted.selection, counted.message);
                }
            }
            if !any {
                count_error = Some(
                    counted
                        .iter()
                        .map(|c| c.message.clone())
                        .find(|m| !m.is_empty())
                        .unwrap_or_else(|| "BRAIN gave no count".into()),
                );
            }
        }
        let min = spec.superalpha.min_components;
        let (mut added, mut thin) = (0, 0);
        let mut pulls: HashMap<String, i64> = HashMap::new();
        for i in chosen {
            let (o, req, hash, family, request_hash) = &fresh[i];
            let Some(count) = supercampaign::cached_count(&self.store, spec, &o.selection)? else {
                continue; // not counted yet: a later wave tries again
            };
            let (id, new) = self.store.add_candidate(&NewCandidate {
                campaign_id: campaign_id.into(),
                spec_version: c.spec_version,
                wave: wave_no,
                arm: o.arm.clone(),
                archetype_id: None,
                archetype_version: None,
                expression: supercampaign::candidate_text(&o.selection, &o.combo),
                canonical_hash: Some(hash.clone()),
                family_hash: Some(family.clone()),
                structure: None,
                fields: Vec::new(),
                settings: serde_json::to_value(&req.settings).unwrap_or_default(),
                request_hash: request_hash.clone(),
                rationale: format!("The selection picks {count} of your alphas"),
                origin: "generator".into(),
                parent_id: None,
            })?;
            if !new {
                continue;
            }
            let passed = count >= min;
            self.store.record_gate(
                &id,
                &pw_store::campaigns::GateRecord {
                    gate: "selection-size".into(),
                    class: "free".into(),
                    value: Some(f64::from(count)),
                    threshold: Some(f64::from(min)),
                    passed,
                    detail: format!("BRAIN counts {count} alphas for this selection"),
                    at: 0,
                },
            )?;
            if !passed {
                self.store
                    .set_candidate_stage(&id, Stage::Rejected, Some("selection-size"))?;
                self.store.reward_arm(campaign_id, &o.arm, false)?;
                thin += 1;
            }
            *pulls.entry(o.arm.clone()).or_default() += 1;
            added += 1;
        }
        for (arm, n) in pulls {
            self.store.ensure_arm(campaign_id, &arm, 1.0, 1.0)?;
            self.store.pull_arm(campaign_id, &arm, n)?;
        }
        self.store.add_campaign_usage(campaign_id, 0, 1)?;
        self.store.journal(
            Some(campaign_id),
            None,
            "wave",
            "rules",
            &format!(
                "Wave {wave_no}: {added} new SuperAlpha candidate(s){}",
                if thin > 0 {
                    format!(", {thin} rejected before simulating (fewer than {min} alphas selected)")
                } else {
                    String::new()
                }
            ),
            &json!({ "wave": wave_no, "candidates": added, "thin": thin, "superalpha": true }),
        )?;
        Ok((added, count_error))
    }

    /// Checks an AI-written expression against the campaign's rules; `None` if it does not fit.
    fn validate_draft(
        &self,
        draft: &crate::crew::Draft,
        spec: &CampaignSpec,
        pool: &Pool,
    ) -> Option<Proposal> {
        // Moved to the nearest form that makes sense for its data, or dropped; then every keyword
        // parameter written out, as the generator's candidates are.
        let sensible = pool.sensible(&draft.expression)?.expression;
        let completed =
            pw_fx::complete_keywords(&sensible, pool.catalog.as_ref()).unwrap_or_else(|| sensible.clone());
        let (expression, rationale) = (completed.as_str(), draft.rationale.as_str());
        let report = pw_fx::check(expression, pool.catalog.as_ref(), &CheckOptions::default());
        if !report.fit_to_draft() {
            return None;
        }
        let analysis = report.analysis?;
        let structure = analysis.classification.structure?;
        if !spec
            .structures
            .iter()
            .any(|s| s.structure == structure && s.share > 0.0)
            || analysis.unique_fields_excluding_groups > spec.max_fields
            || !spec.theme_allows(&analysis)
            // It is the structure the Engineer said it is.
            || draft
                .structure
                .as_deref()
                .is_some_and(|x| x != structure_name(structure))
        {
            return None;
        }
        // The campaign's data (categories, datasets, fields) bounds what its candidates may use.
        let within = |list: &[String], x: &str| list.iter().any(|y| y.eq_ignore_ascii_case(x));
        if !spec.categories.is_empty() && analysis.categories.iter().any(|c| !within(&spec.categories, c)) {
            return None;
        }
        if !spec.datasets.is_empty() && analysis.datasets.iter().any(|d| !within(&spec.datasets, d)) {
            return None;
        }
        let data_fields = || {
            analysis.fields.iter().filter(|f| {
                f.kind != pw_fx::FieldKind::Group
                    && !pw_fx::catalog::GROUPING_FIELDS.contains(&f.name.as_str())
            })
        };
        if !spec.fields.is_empty() && data_fields().any(|f| !within(&spec.fields, &f.name)) {
            return None;
        }
        // Only fields of this scope's pool (a field the pool does not hold could be refused).
        if data_fields().any(|f| !pool.fields.iter().any(|p| p.id == f.name)) {
            return None;
        }
        let canon = report.canonical?;
        let request_hash = fingerprint(
            SimulationKind::Regular,
            &[&canon.hash],
            &spec.simulation_settings(),
        );
        if self.store.request_seen(&request_hash).unwrap_or(true) {
            return None;
        }
        let cat = analysis.categories.join("+");
        Some(Proposal {
            arm: format!("ai|{cat}"),
            archetype_id: "ai".into(),
            archetype_version: 0,
            expression: expression.into(),
            fields: analysis.fields.iter().map(|f| f.name.clone()).collect(),
            structure,
            canonical_hash: canon.hash,
            family_hash: canon.family_hash,
            request_hash,
            rationale: rationale.into(),
            origin: "ai".into(),
            parent_id: None,
        })
    }

    fn queue_proposed(&self, campaign_id: &str, campaign_name: &str, spec: &CampaignSpec) -> Result<usize> {
        let c = self.store.campaign(campaign_id)?;
        let budget_left = spec.budget.sims.saturating_sub(c.sims_used as u64) as usize;
        if budget_left == 0 {
            // What can no longer run is closed with a reason, so the campaign can finish.
            let stranded = self.store.candidates(campaign_id, &[Stage::Proposed], None)?;
            for cand in &stranded {
                self.store.record_gate(
                    &cand.id,
                    &pw_store::campaigns::GateRecord {
                        gate: "budget".into(),
                        class: "budgeted".into(),
                        value: Some(c.sims_used as f64),
                        threshold: Some(spec.budget.sims as f64),
                        passed: false,
                        detail: "the simulation budget was used before this candidate could run".into(),
                        at: 0,
                    },
                )?;
                self.store
                    .set_candidate_stage(&cand.id, Stage::Rejected, Some("budget"))?;
            }
            return Ok(stranded.len());
        }
        // Your daily budget for campaigns, shared by how well each is doing: past its share for
        // today, a campaign waits for tomorrow (its candidates stay proposed).
        let today = crate::budget::allowance(&self.store, campaign_id)?;
        if today == Some(0) {
            return Ok(0);
        }
        let room = today.map_or(budget_left, |t| t.min(budget_left));
        let proposed = self
            .store
            .candidates(campaign_id, &[Stage::Proposed], Some(room as u32))?;
        if proposed.is_empty() {
            return Ok(0);
        }
        let catalog = crate::catalog::compiler_catalog(&self.store)?.unwrap_or_default();
        // Group by settings: BRAIN batches requests that share settings, ten at a time.
        let mut groups: HashMap<String, Vec<(Candidate, SimulationRequest, String)>> = HashMap::new();
        for cand in proposed {
            let settings: pw_brain::Settings = match serde_json::from_value(cand.settings.clone()) {
                Ok(s) => s,
                Err(e) => {
                    self.store
                        .set_candidate_stage(&cand.id, Stage::Rejected, Some("settings"))?;
                    tracing::warn!("candidate {} has unreadable settings: {e}", cand.id);
                    continue;
                }
            };
            if let Some((selection, combo)) = supercampaign::parse(&cand.expression) {
                // Every keyword parameter written out, as for regular alphas.
                let selection = pw_fx::complete_keywords(&selection, &catalog).unwrap_or(selection);
                let combo = pw_fx::complete_keywords(&combo, &catalog).unwrap_or(combo);
                // A SuperAlpha goes on its own (the queue runs at most three at once).
                let req = ManualRequest {
                    expression: String::new(),
                    settings: settings.clone(),
                    label: None,
                    hypothesis_id: None,
                    kind: SimulationKind::Super,
                    selection: Some(selection.clone()),
                    combo: Some(combo.clone()),
                };
                // Checked against the account's own selection and combo operators (their scopes,
                // parameters and what BRAIN refused before), as a regular alpha is.
                let scoped = crate::catalog::ScopedCatalog::new(&self.store, &catalog, &settings)?;
                let compiled = compile(&req, &scoped);
                let (Some(hash), Some(family), true) = (
                    compiled.canonical_hash.clone(),
                    compiled.family_hash.clone(),
                    compiled.simulatable,
                ) else {
                    let first = compiled
                        .parts
                        .iter()
                        .find_map(|p| p.first_error.clone())
                        .unwrap_or_else(|| "does not compile".into());
                    self.store.record_gate(
                        &cand.id,
                        &pw_store::campaigns::GateRecord {
                            gate: "lint".into(),
                            class: "free".into(),
                            value: None,
                            threshold: None,
                            passed: false,
                            detail: first,
                            at: 0,
                        },
                    )?;
                    self.store
                        .set_candidate_stage(&cand.id, Stage::Rejected, Some("lint"))?;
                    continue;
                };
                let expression_id = self
                    .store
                    .intern_expression(&expression_row(&compiled, hash, family, &req))?;
                let trial = self.store.record_trial(&NewTrial {
                    hypothesis_id: c.hypothesis_id.clone(),
                    expression_id,
                    settings_json: canonical_settings(&settings),
                    request_hash: cand.request_hash.clone(),
                    kind: TrialKind::Selection,
                    origin: Origin::Auto,
                    parent_trial_id: None,
                    negation_of: None,
                    capsule: json!({ "app": env!("CARGO_PKG_VERSION"), "campaign": campaign_id, "candidate": cand.id, "type": "SUPER" }),
                })?;
                self.store
                    .label_trial(&trial, campaign_id, campaign_name, Some(&cand.id))?;
                let request = SimulationRequest::superalpha(selection, combo, settings.clone());
                groups
                    .entry(format!("{}#{trial}", settings.batch_key(SimulationKind::Super)))
                    .or_default()
                    .push((cand, request, trial));
                continue;
            }
            // Checked again right before it is sent, against the scope's own catalog: nothing that
            // BRAIN would refuse goes out (a refused expression could cost its whole batch).
            let scoped = crate::catalog::ScopedCatalog::new(&self.store, &catalog, &settings)?;
            // Sent with every keyword parameter written out, whoever drafted it (a refinement, a
            // sweep sibling, an older candidate): the canonical hash is the same either way.
            let sent = pw_fx::complete_keywords(&cand.expression, &scoped)
                .unwrap_or_else(|| cand.expression.clone());
            let report = pw_fx::check(&sent, &scoped, &CheckOptions::default());
            let (true, Some(canon), Some(analysis)) = (
                report.is_simulatable(),
                report.canonical.clone(),
                report.analysis.clone(),
            ) else {
                let first = report
                    .diagnostics
                    .iter()
                    .find(|d| d.severity == pw_fx::Severity::Error)
                    .map(|d| d.message.clone())
                    .unwrap_or_else(|| "does not compile".into());
                self.store.record_gate(
                    &cand.id,
                    &pw_store::campaigns::GateRecord {
                        gate: "lint".into(),
                        class: "free".into(),
                        value: None,
                        threshold: None,
                        passed: false,
                        detail: first,
                        at: 0,
                    },
                )?;
                self.store
                    .set_candidate_stage(&cand.id, Stage::Rejected, Some("lint"))?;
                continue;
            };
            let expression_id = self.store.intern_expression(&NewExpression {
                canonical_hash: canon.hash.clone(),
                family_hash: canon.family_hash.clone(),
                canonical_text: canon.text.clone(),
                source_text: sent.clone(),
                fields: analysis.fields.iter().map(|f| f.name.clone()).collect(),
                operators: analysis.calls.keys().cloned().collect(),
                datasets: analysis.datasets.clone(),
                categories: analysis.categories.clone(),
                operator_count: analysis.operator_count as u32,
                field_count: analysis.unique_fields_excluding_groups as u32,
                max_lookback: analysis.max_lookback,
                flags: json!({ "structure": cand.structure }),
            })?;
            let trial = self.store.record_trial(&NewTrial {
                hypothesis_id: c.hypothesis_id.clone(),
                expression_id,
                settings_json: canonical_settings(&settings),
                request_hash: cand.request_hash.clone(),
                kind: TrialKind::Selection,
                origin: Origin::Auto,
                parent_trial_id: None,
                negation_of: None,
                capsule: json!({ "app": env!("CARGO_PKG_VERSION"), "campaign": campaign_id, "candidate": cand.id }),
            })?;
            self.store
                .label_trial(&trial, campaign_id, campaign_name, Some(&cand.id))?;
            let request = SimulationRequest::regular(sent, settings.clone());
            groups
                .entry(settings.batch_key(SimulationKind::Regular) + &canonical_settings(&settings))
                .or_default()
                .push((cand, request, trial));
        }
        let mut queued = 0;
        // In batches of your size (one BRAIN multi-simulation each, ten unless you chose fewer).
        let per = self.store.batch_size()?.max(1) as usize;
        for (key, mut items) in groups {
            // Shuffled, as everywhere: never one operator after another.
            crate::rng::Rng::from_text(&items.iter().map(|(_, _, t)| t.as_str()).collect::<String>())
                .shuffle(&mut items);
            for chunk in items.chunks(per) {
                let trials: Vec<String> = chunk.iter().map(|(_, _, t)| t.clone()).collect();
                let requests: Vec<&SimulationRequest> = chunk.iter().map(|(_, r, _)| r).collect();
                self.store.enqueue(
                    &key,
                    &trials,
                    &serde_json::to_value(&requests).unwrap_or_default(),
                    0,
                )?;
                for (cand, _, trial) in chunk {
                    self.store
                        .set_candidate_result(&cand.id, Some(trial), None, &cand.metrics, None)?;
                    self.store.set_candidate_stage(&cand.id, Stage::Queued, None)?;
                }
                queued += chunk.len();
            }
        }
        self.store.add_campaign_usage(campaign_id, queued as i64, 0)?;
        Ok(queued)
    }

    /// Moves queued candidates on when their trials finish.
    fn collect_results(&self, campaign_id: &str) -> Result<()> {
        for cand in self
            .store
            .candidates(campaign_id, &[Stage::Queued, Stage::Simulating], None)?
        {
            let Some(trial_id) = &cand.trial_id else { continue };
            let trial = self.store.trial(trial_id)?;
            match trial.state.as_str() {
                "running" if cand.stage == Stage::Queued => {
                    self.store
                        .set_candidate_stage(&cand.id, Stage::Simulating, None)?;
                }
                "done" => {
                    self.store.set_candidate_result(
                        &cand.id,
                        None,
                        trial.alpha_id.as_deref(),
                        &cand.metrics,
                        None,
                    )?;
                    self.store.set_candidate_stage(&cand.id, Stage::Simulated, None)?;
                }
                "failed" | "cancelled" => {
                    let detail = self
                        .store
                        .trial_error(trial_id)?
                        .and_then(|e| e.get("message").and_then(Value::as_str).map(str::to_string))
                        .unwrap_or_else(|| "simulation failed".into());
                    self.store.record_gate(
                        &cand.id,
                        &pw_store::campaigns::GateRecord {
                            gate: "simulation".into(),
                            class: "free".into(),
                            value: None,
                            threshold: None,
                            passed: false,
                            detail,
                            at: 0,
                        },
                    )?;
                    self.store
                        .set_candidate_stage(&cand.id, Stage::Rejected, Some("simulation"))?;
                    if generator::learns(&cand.origin) {
                        self.store.reward_arm_graded(
                            campaign_id,
                            &cand.arm,
                            crate::judge::graded(crate::judge::reward(None, true)),
                        )?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn screen(&self, campaign_id: &str, spec: &CampaignSpec) -> Result<usize> {
        let mut n = 0;
        for cand in self.store.candidates(campaign_id, &[Stage::Simulated], None)? {
            let Some(alpha_id) = &cand.alpha_id else { continue };
            let Ok(alpha) = self.store.alpha(alpha_id) else {
                continue;
            };
            let records = gates::screen(&spec.gates, &alpha);
            for r in &records {
                self.store.record_gate(&cand.id, r)?;
            }
            let metrics = alpha
                .in_sample
                .as_ref()
                .map(|s| serde_json::to_value(s).unwrap_or_default())
                .unwrap_or_default();
            self.store.set_candidate_result(
                &cand.id,
                None,
                None,
                &metrics,
                Some(gates::score(&alpha, None)),
            )?;
            // What the result is worth to the arm that made it (a repair's arm: whether it fixed
            // what failed).
            if generator::learns(&cand.origin) {
                self.store.reward_arm_graded(
                    campaign_id,
                    &cand.arm,
                    crate::judge::graded(crate::judge::reward(alpha.in_sample.as_ref(), false)),
                )?;
            }
            if gates::all_passed(&records) {
                self.store.set_candidate_stage(&cand.id, Stage::Screened, None)?;
            } else {
                let gate = gates::first_failure(&records);
                self.store
                    .set_candidate_stage(&cand.id, Stage::Rejected, gate.as_deref())?;
                if spec.refine.repairs
                    && spec.kind != CampaignKind::SuperAlpha
                    && !cand.arm.starts_with("r:")
                    && gate.as_deref() != Some("reliability")
                    && let Some(is) = alpha.in_sample.as_ref()
                {
                    self.repair(campaign_id, spec, &cand, is)?;
                }
            }
            n += 1;
        }
        Ok(n)
    }

    async fn local_gates(&self, campaign_id: &str, spec: &CampaignSpec) -> Result<usize> {
        let screened = self.store.candidates(campaign_id, &[Stage::Screened], Some(10))?;
        if screened.is_empty() {
            return Ok(0);
        }
        let ids: Vec<String> = screened.iter().filter_map(|c| c.alpha_id.clone()).collect();
        let options = pw_sync::pnl::PnlSyncOptions {
            alpha_ids: ids,
            ..pw_sync::pnl::PnlSyncOptions::default()
        };
        let progress = |_: &str| {};
        pw_sync::pnl::sync_pnl(
            &self.session,
            &self.store,
            Some(&self.governor),
            &options,
            &progress,
        )
        .await?;
        let mut n = 0;
        let mut learned = false;
        for cand in screened {
            let Some(alpha_id) = &cand.alpha_id else { continue };
            if self.store.series(alpha_id, pw_sync::pnl::PNL)?.is_none() {
                continue; // not ready yet; try again next round
            }
            let records = gates::local(
                &spec.gates,
                &self.store,
                alpha_id,
                spec.kind == CampaignKind::SuperAlpha,
            )?;
            for r in &records {
                self.store.record_gate(&cand.id, r)?;
            }
            let passed = gates::all_passed(&records);
            if generator::learns(&cand.origin) {
                self.store.reward_arm(campaign_id, &cand.arm, passed)?;
            }
            if passed {
                self.store.set_candidate_stage(&cand.id, Stage::Local, None)?;
                learned = true;
            } else {
                self.store.set_candidate_stage(
                    &cand.id,
                    Stage::Rejected,
                    gates::first_failure(&records).as_deref(),
                )?;
            }
            n += 1;
        }
        // A structure that held up becomes a template the whole library can reuse.
        if learned && spec.kind == CampaignKind::Regular {
            let catalog = crate::catalog::compiler_catalog(&self.store)?.unwrap_or_default();
            match crate::templates::learn(&self.store, &catalog, campaign_id) {
                Ok(ids) if !ids.is_empty() => {
                    self.post(
                        campaign_id,
                        "librarian",
                        "all",
                        "lesson",
                        format!(
                            "Learned {} new template(s) from candidates that passed: {}",
                            ids.len(),
                            ids.join(", ")
                        ),
                        json!({ "templates": ids }),
                    );
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("could not learn templates: {e}"),
            }
        }
        Ok(n)
    }

    /// The other settings `spec.sweep` tries expressions in, and what it leaves out and why. Only
    /// universes the account may use whose catalog is fetched (each expression is checked against
    /// that universe's catalog before it is sent, so nothing BRAIN would refuse goes out), and only
    /// neutralizations the account is offered in the region.
    fn sweep_settings(&self, spec: &CampaignSpec) -> Result<(Vec<pw_brain::Settings>, Vec<String>)> {
        let base = spec.simulation_settings();
        let mut skipped = Vec::new();
        let mut universes = vec![base.universe.clone()];
        for u in &spec.sweep.universes {
            if universes.iter().any(|x| x.eq_ignore_ascii_case(u)) {
                continue;
            }
            let key = pw_store::catalog::ScopeKey::new(&base.instrument_type, &base.region, base.delay, u);
            if self.store.may_use(&key)? == Some(false) {
                skipped.push(format!("{u}: not offered to this account"));
            } else if !self.store.scope_has_fields(&key)? {
                skipped.push(format!(
                    "{u}: its catalog is not fetched, so expressions cannot be checked there"
                ));
            } else {
                universes.push(u.clone());
            }
        }
        let offered = self
            .store
            .neutralizations_for(&base.instrument_type, &base.region, base.delay)?;
        let mut neutralizations = vec![base.neutralization.clone()];
        for n in &spec.sweep.neutralizations {
            if neutralizations.iter().any(|x| x.eq_ignore_ascii_case(n)) {
                continue;
            }
            if !offered.is_empty() && !offered.iter().any(|o| o.eq_ignore_ascii_case(n)) {
                skipped.push(format!("{n}: not offered in {} D{}", base.region, base.delay));
            } else {
                neutralizations.push(n.clone());
            }
        }
        let mut out = Vec::new();
        for u in &universes {
            for n in &neutralizations {
                if u.eq_ignore_ascii_case(&base.universe) && n.eq_ignore_ascii_case(&base.neutralization) {
                    continue;
                }
                let mut s = base.clone();
                s.universe = u.clone();
                s.neutralization = n.clone();
                out.push(s);
            }
        }
        Ok((out, skipped))
    }

    /// Adds `expression` with `settings` as a candidate under `parent`, unless that exact request
    /// was simulated before; true when it was added.
    /// One repair of a near miss the screen rejected, chosen by what failed: of the repairs that
    /// fit its kind of failure, the one whose arm draws highest (so the repairs that work are tried
    /// first), as a candidate of its own with that arm.
    fn repair(
        &self,
        campaign_id: &str,
        spec: &CampaignSpec,
        cand: &Candidate,
        is: &pw_brain::Stats,
    ) -> Result<bool> {
        use crate::judge;
        let Some(kind) = judge::fail_kind(is) else {
            return Ok(false);
        };
        // A near miss only: it would pass reversed, fails little, or is at least half as strong as
        // the bar.
        let failed = judge::fails(is);
        let strong = is.sharpe.unwrap_or(0.0).abs() >= 0.5 * spec.gates.min_sharpe.max(0.1);
        if !(judge::passes_reversed(is) || failed.len() <= 2 || strong) {
            return Ok(false);
        }
        let settings: pw_brain::Settings = match serde_json::from_value(cand.settings.clone()) {
            Ok(s) => s,
            Err(_) => spec.simulation_settings(),
        };
        // A campaign that spreads its candidates over chosen neutralizations repairs within them.
        let offered = match &spec.settings_plan {
            crate::allocate::SettingsPlan::Spread { neutralizations, .. } if !neutralizations.is_empty() => {
                neutralizations.clone()
            }
            _ => self.store.neutralizations_for(
                &spec.scope.instrument_type,
                &spec.scope.region,
                spec.scope.delay,
            )?,
        };
        let catalog = crate::catalog::compiler_catalog(&self.store)?.unwrap_or_default();
        let has = |name: &str| {
            !crate::opref::blacklisted(name)
                && (catalog.operators.is_empty()
                    || (catalog.operators.contains_key(name) && !catalog.withheld.contains_key(name)))
        };
        let posteriors: HashMap<String, (f64, f64)> = self
            .store
            .arms(campaign_id)?
            .into_iter()
            .map(|a| (a.arm, (a.alpha, a.beta)))
            .collect();
        // Seeded by what the candidate is (its request), so the same campaign repairs alike.
        let mut rng = crate::rng::Rng::for_wave(cand.spec_version, cand.wave, &cand.request_hash);
        // Repairs of a rework method you turned off are never tried.
        let off = crate::methods::disabled(&self.store);
        let mut order: Vec<(f64, judge::RepairAction)> = kind
            .repairs()
            .iter()
            .filter(|a| !off.contains(a.method()))
            .map(|a| {
                let (x, y) = posteriors
                    .get(&judge::repair_arm(kind, *a))
                    .copied()
                    .unwrap_or((1.0, 1.0));
                (rng.beta(x, y), *a)
            })
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        // A drawdown above the returns is never let stand: every repair that cuts it is tried at
        // once, not only the one the bandit likes best.
        let every = kind == judge::FailKind::Drawdown;
        let mut added = false;
        for (_, action) in order {
            let Some(r) = judge::repair_with(
                &cand.expression,
                kind,
                action,
                &settings.neutralization,
                settings.truncation,
                &offered,
                &has,
            ) else {
                continue;
            };
            let completed = pw_fx::complete_keywords(&r.expression, &catalog).unwrap_or(r.expression.clone());
            let report = pw_fx::check(&completed, &catalog, &CheckOptions::default());
            if !report.fit_to_draft() {
                continue;
            }
            let Some(canon) = report.canonical else { continue };
            let mut s = settings.clone();
            if let Some(n) = &r.neutralization {
                s.neutralization = n.clone();
            }
            if let Some(t) = r.truncation {
                s.truncation = t;
            }
            let request_hash = fingerprint(SimulationKind::Regular, &[&canon.hash], &s);
            if self.store.request_seen(&request_hash)? {
                continue;
            }
            let arm = judge::repair_arm(kind, action);
            let (_, fresh) = self.store.add_candidate(&NewCandidate {
                campaign_id: campaign_id.into(),
                spec_version: cand.spec_version,
                wave: cand.wave,
                arm: arm.clone(),
                archetype_id: cand.archetype_id.clone(),
                archetype_version: cand.archetype_version,
                expression: completed,
                canonical_hash: Some(canon.hash),
                family_hash: Some(canon.family_hash),
                structure: cand.structure.clone(),
                fields: cand.fields.clone(),
                settings: serde_json::to_value(&s).unwrap_or_default(),
                request_hash,
                rationale: format!("{} (it failed: {})", r.reason, failed.join(", ")),
                // A generated candidate whose arm (`r:…`) says it is a repair.
                origin: "generator".into(),
                parent_id: Some(cand.id.clone()),
            })?;
            if fresh {
                self.store.ensure_arm(campaign_id, &arm, 1.0, 1.0)?;
                self.store.pull_arm(campaign_id, &arm, 1)?;
            }
            if !every {
                return Ok(fresh);
            }
            added |= fresh;
        }
        Ok(added)
    }

    /// Later outcomes of the campaign's alphas (submitted, BRAIN's production and self
    /// correlation) credited back to the arms that made them, each change once.
    fn credit_later(&self, campaign_id: &str) -> Result<usize> {
        use crate::judge::{Later, later_reward};
        let mut n = 0;
        for cand in self.store.candidates(
            campaign_id,
            &[
                Stage::Screened,
                Stage::Local,
                Stage::Robust,
                Stage::Shortlisted,
                Stage::Described,
                Stage::Submitted,
            ],
            None,
        )? {
            let Some(alpha_id) = &cand.alpha_id else { continue };
            if !(generator::learns(&cand.origin)) {
                continue;
            }
            let row = self.store.alphas(&pw_store::alphas::AlphaFilter {
                ids: Some(vec![alpha_id.clone()]),
                ..Default::default()
            })?;
            let submitted = cand.stage == Stage::Submitted
                || row.first().is_some_and(|a| {
                    a.date_submitted.is_some()
                        || a.status
                            .as_deref()
                            .is_some_and(|s| !s.eq_ignore_ascii_case("UNSUBMITTED"))
                });
            let checks = self.store.alpha_checks(alpha_id)?;
            let value = |name: &str| {
                checks
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(name))
                    .and_then(|c| c.value)
            };
            let later = Later {
                submitted,
                prod_correlation: value("PROD_CORRELATION"),
                self_correlation: value("SELF_CORRELATION"),
            };
            if later == Later::default() {
                continue;
            }
            let reward = later_reward(&later);
            let before = self.store.arm_credit(&cand.id)?.map(|(_, r)| r);
            let delta = reward - before.unwrap_or(0.0);
            let changed = before.is_none() || delta.abs() > 1e-9;
            if !changed {
                continue;
            }
            // Later outcomes count half an observation per point of reward.
            self.store.nudge_arm(campaign_id, &cand.arm, delta / 2.0)?;
            self.store.put_arm_credit(
                &cand.id,
                campaign_id,
                &cand.arm,
                &serde_json::to_value(later).unwrap_or_default(),
                reward,
            )?;
            n += 1;
        }
        Ok(n)
    }

    fn add_variant(
        &self,
        campaign_id: &str,
        parent: &Candidate,
        expression: &str,
        settings: &pw_brain::Settings,
        rationale: &str,
        origin: &str,
    ) -> Result<bool> {
        let Some(canon) = pw_fx::canonical(expression) else {
            return Ok(false);
        };
        let request_hash = fingerprint(SimulationKind::Regular, &[&canon.hash], settings);
        if self.store.request_seen(&request_hash)? {
            return Ok(false);
        }
        let (_, fresh) = self.store.add_candidate(&NewCandidate {
            campaign_id: campaign_id.into(),
            spec_version: parent.spec_version,
            wave: parent.wave,
            arm: parent.arm.clone(),
            archetype_id: parent.archetype_id.clone(),
            archetype_version: parent.archetype_version,
            expression: expression.to_string(),
            canonical_hash: Some(canon.hash),
            family_hash: Some(canon.family_hash),
            structure: parent.structure.clone(),
            fields: parent.fields.clone(),
            settings: serde_json::to_value(settings).unwrap_or_default(),
            request_hash,
            rationale: rationale.to_string(),
            origin: origin.to_string(),
            parent_id: Some(parent.id.clone()),
        })?;
        Ok(fresh)
    }

    fn journal_sweep(
        &self,
        campaign_id: &str,
        expression: &str,
        swept: usize,
        skipped: &[String],
    ) -> Result<()> {
        if swept == 0 && skipped.is_empty() {
            return Ok(());
        }
        self.store.journal(
            Some(campaign_id),
            None,
            "sweep",
            "rules",
            &format!(
                "Trying {expression} in {swept} other setting(s){}",
                if skipped.is_empty() {
                    String::new()
                } else {
                    format!("; left out: {}", skipped.join("; "))
                }
            ),
            &json!({ "expression": expression, "variants": swept, "skipped": skipped }),
        )?;
        Ok(())
    }

    /// The anti-overfit check of a SuperAlpha candidate ([`overfit::run`]).
    async fn os_rerun(
        &self,
        spec: &CampaignSpec,
        cand: &Candidate,
    ) -> Result<pw_store::campaigns::GateRecord> {
        let Some(alpha_id) = cand.alpha_id.as_deref() else {
            return Ok(pw_store::campaigns::GateRecord {
                gate: overfit::GATE.into(),
                class: "local".into(),
                value: None,
                threshold: Some(overfit::MIN_RETENTION),
                passed: false,
                detail: "no alpha to re-run".into(),
                at: 0,
            });
        };
        let settings: Settings =
            serde_json::from_value(cand.settings.clone()).unwrap_or_else(|_| spec.simulation_settings());
        let (selection, _) = supercampaign::parse(&cand.expression).unwrap_or_default();
        Ok(overfit::run(
            &self.session,
            &self.governor,
            &self.store,
            alpha_id,
            Some((&settings, &selection)),
        )
        .await?)
    }

    /// Survivors get refinements (neighbouring windows, the neutralization ladder, decay) once; a
    /// survivor becomes robust when its window neighbours keep at least half its Sharpe.
    async fn robustness(&self, campaign_id: &str, spec: &CampaignSpec) -> Result<usize> {
        let mut n = 0;
        let all = self.store.candidates(campaign_id, &[], None)?;
        for cand in all.iter().filter(|c| c.stage == Stage::Local) {
            if spec.kind == CampaignKind::SuperAlpha {
                // A SuperAlpha has no windows to vary; it is re-run with its components counted
                // only out of sample, and rejected when the gain disappears.
                let record = self.os_rerun(spec, cand).await?;
                self.store.record_gate(&cand.id, &record)?;
                if record.passed {
                    self.store.set_candidate_stage(&cand.id, Stage::Robust, None)?;
                } else {
                    self.store
                        .set_candidate_stage(&cand.id, Stage::Rejected, Some(overfit::GATE))?;
                }
                n += 1;
                continue;
            }
            // Refinements of this candidate (other windows, neutralizations, decay, and the sweep's
            // other settings); a sweep sibling made at generation is a candidate of its own.
            let children: Vec<&Candidate> = all
                .iter()
                .filter(|c| c.parent_id.as_deref() == Some(cand.id.as_str()) && c.origin == "refinement")
                .collect();
            let sweeps = !spec.sweep.every && !spec.sweep.is_empty();
            if (!spec.refine.enabled && !sweeps) || cand.origin == "refinement" {
                self.store.set_candidate_stage(&cand.id, Stage::Robust, None)?;
                n += 1;
                continue;
            }
            if children.is_empty() {
                let Some(alpha) = cand.alpha_id.as_ref().and_then(|a| self.store.alpha(a).ok()) else {
                    continue;
                };
                let refinements = if spec.refine.enabled {
                    self.crew.refine(spec, cand, &alpha).await
                } else {
                    Vec::new()
                };
                self.store.journal(
                    Some(campaign_id),
                    None,
                    "refine",
                    &self.crew.answered_by(),
                    &format!(
                        "Refining {} with {} variant(s): {}",
                        cand.alpha_id.as_deref().unwrap_or(&cand.id),
                        refinements.len(),
                        refinements
                            .iter()
                            .map(|r| r.reason.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    &json!({ "candidate": cand.id, "decisions": self.crew.take_decisions() }),
                )?;
                let is = alpha.in_sample.as_ref();
                self.post(
                    campaign_id,
                    "analyst",
                    "engineer",
                    "handoff",
                    format!(
                        "{} passed the local gates (Sharpe {}, fitness {}, turnover {}); testing {} variant(s): {}",
                        cand.expression,
                        is.and_then(|s| s.sharpe).map_or("—".into(), |x| format!("{x:.2}")),
                        is.and_then(|s| s.fitness).map_or("—".into(), |x| format!("{x:.2}")),
                        is.and_then(|s| s.turnover).map_or("—".into(), |x| format!("{:.0}%", x * 100.0)),
                        refinements.len(),
                        refinements.iter().map(|r| r.reason.as_str()).collect::<Vec<_>>().join("; ")
                    ),
                    json!({ "candidate": cand.id, "alpha": cand.alpha_id }),
                );
                self.flush_crew(campaign_id);
                let mut made = 0;
                let offered = self.store.neutralizations_for(
                    &spec.scope.instrument_type,
                    &spec.scope.region,
                    spec.scope.delay,
                )?;
                for r in refinements {
                    let mut settings = spec.simulation_settings();
                    if let Some(n) = r.settings.get("neutralization").and_then(Value::as_str) {
                        // Only what the account is offered in this region and delay.
                        if !offered.is_empty() && !offered.iter().any(|o| o.eq_ignore_ascii_case(n)) {
                            continue;
                        }
                        settings.neutralization = n.into();
                    }
                    if let Some(d) = r.settings.get("decay").and_then(Value::as_u64) {
                        settings.decay = d as u32;
                    }
                    made += usize::from(self.add_variant(
                        campaign_id,
                        cand,
                        &r.expression,
                        &settings,
                        &r.reason,
                        "refinement",
                    )?);
                }
                // The sweep: the same expression in the other universes and neutralizations.
                if sweeps {
                    let (variants, skipped) = self.sweep_settings(spec)?;
                    let mut swept = 0;
                    for settings in &variants {
                        let why = format!("sweep: {} · {}", settings.universe, settings.neutralization);
                        swept += usize::from(self.add_variant(
                            campaign_id,
                            cand,
                            &cand.expression,
                            settings,
                            &why,
                            "refinement",
                        )?);
                    }
                    made += swept;
                    self.journal_sweep(campaign_id, &cand.expression, swept, &skipped)?;
                }
                if made == 0 {
                    // Nothing to compare against: robustness cannot be judged; keep it.
                    self.store.set_candidate_stage(&cand.id, Stage::Robust, None)?;
                }
                n += 1;
                continue;
            }
            // Wait for every child to be judged by the free gates (or rejected).
            if children.iter().any(|c| {
                matches!(
                    c.stage,
                    Stage::Proposed | Stage::Queued | Stage::Simulating | Stage::Simulated
                )
            }) {
                continue;
            }
            let own = sharpe_of(cand).unwrap_or(0.0);
            let neighbours: Vec<f64> = children
                .iter()
                .filter(|c| c.rationale.starts_with("plateau"))
                .filter_map(|c| sharpe_of(c))
                .collect();
            let ratio = if own > 0.0 && !neighbours.is_empty() {
                neighbours.iter().copied().fold(f64::INFINITY, f64::min) / own
            } else {
                1.0
            };
            let passed = ratio >= 0.5;
            let detail = if neighbours.is_empty() {
                "not judged: no neighbouring window was simulated".to_string()
            } else {
                format!(
                    "worst neighbouring window keeps {:.0}% of the Sharpe ({} neighbours)",
                    ratio * 100.0,
                    neighbours.len()
                )
            };
            self.store.record_gate(
                &cand.id,
                &pw_store::campaigns::GateRecord {
                    gate: "plateau".into(),
                    class: "budgeted".into(),
                    value: (!neighbours.is_empty()).then_some(ratio),
                    threshold: Some(0.5),
                    passed,
                    detail,
                    at: 0,
                },
            )?;
            self.store.set_candidate_stage(
                &cand.id,
                if passed { Stage::Robust } else { Stage::Rejected },
                (!passed).then_some("plateau"),
            )?;
            n += 1;
        }
        Ok(n)
    }

    /// Robust candidates are shortlisted for your review. BRAIN's self and production correlation
    /// are never asked for here: they are slow and rate-limited, so they run only when you ask
    /// (the alpha's review, or Check submission).
    fn shortlist(&self, campaign_id: &str) -> Result<usize> {
        let robust = self.store.candidates(campaign_id, &[Stage::Robust], None)?;
        for c in &robust {
            self.store.set_candidate_stage(&c.id, Stage::Shortlisted, None)?;
        }
        Ok(robust.len())
    }

    async fn describe(&self, campaign_id: &str, campaign_name: &str, spec: &CampaignSpec) -> Result<usize> {
        let review_on = !crate::methods::disabled(&self.store).contains("ai.review");
        let mut n = 0;
        for cand in self.store.candidates(campaign_id, &[Stage::Shortlisted], None)? {
            let archetype = cand
                .archetype_id
                .as_ref()
                .and_then(|a| self.store.archetype(a, cand.archetype_version).ok());
            let text = match supercampaign::parse(&cand.expression) {
                Some((selection, combo)) => supercampaign::describe(
                    &selection,
                    &combo,
                    supercampaign::cached_count(&self.store, spec, &selection)?,
                ),
                // AI off for this campaign, or AI review turned off: the rules write the
                // description; no AI is asked.
                None if !spec.use_ai || !review_on => {
                    crate::dossier::description(&cand, archetype.as_ref(), &[])
                }
                None => self.crew.describe(&cand, archetype.as_ref()).await,
            };
            self.store.set_candidate_description(&cand.id, &text)?;
            self.store.set_candidate_stage(&cand.id, Stage::Described, None)?;
            self.store.journal(
                Some(campaign_id),
                None,
                "shortlist",
                &self.crew.answered_by(),
                &format!(
                    "Shortlisted {} for review ({})",
                    cand.alpha_id.as_deref().unwrap_or(&cand.id),
                    campaign_name
                ),
                &json!({
                    "candidate": cand.id,
                    "alpha": cand.alpha_id,
                    "settings": spec.scope.label(),
                    "decisions": self.crew.take_decisions()
                }),
            )?;
            n += 1;
        }
        Ok(n)
    }

    async fn finish(
        &self,
        task_id: &str,
        campaign_id: &str,
        mission: Option<&str>,
        reason: &str,
    ) -> Result<()> {
        // AI off for this campaign (or AI review turned off): its lessons are mined by the rules;
        // no AI is asked.
        let ai = self.spec_of(campaign_id).map(|s| s.use_ai).unwrap_or(false)
            && !crate::methods::disabled(&self.store).contains("ai.review");
        let lessons = if ai {
            self.crew.lessons(&self.store, campaign_id).await
        } else {
            crate::crew::RuleCrew.lessons(&self.store, campaign_id).await
        };
        let source = if !ai || self.crew.answered_by().starts_with("rules") {
            "miner"
        } else {
            "librarian"
        };
        for l in &lessons {
            self.store
                .add_lesson(&l.statement, &l.evidence, &l.scope, source)?;
            self.post(
                pw_store::crew::GLOBAL,
                "librarian",
                "strategist",
                "lesson",
                l.statement.clone(),
                json!({ "campaign": campaign_id, "evidence": l.evidence }),
            );
        }
        if !lessons.is_empty() {
            self.store.journal(
                Some(campaign_id),
                mission,
                "lessons",
                &self.crew.answered_by(),
                &format!("{} lesson(s) proposed for review", lessons.len()),
                &json!({ "decisions": self.crew.take_decisions() }),
            )?;
        }
        self.store
            .set_campaign_status(campaign_id, RunStatus::Completed, Some(reason))?;
        self.store.journal(
            Some(campaign_id),
            mission,
            "stop",
            "system",
            &format!("Finished: {reason}"),
            &Value::Null,
        )?;
        self.store.finish_task(task_id, &self.owner, reason)?;
        if let Some(m) = mission {
            let open = self.store.campaigns(Some(m), false)?.iter().any(|c| {
                !matches!(
                    c.status,
                    RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
                )
            });
            if !open {
                // The mission's summary asks the AI only when one of its campaigns used it.
                let any_ai = self
                    .store
                    .campaigns(Some(m), false)?
                    .iter()
                    .any(|c| self.spec_of(&c.id).is_ok_and(|s| s.use_ai));
                let summary = if any_ai {
                    self.crew.summarise(&self.store, m).await
                } else {
                    crate::crew::RuleCrew.summarise(&self.store, m).await
                };
                self.flush_crew(m);
                self.post(m, "principal", "you", "decision", summary.clone(), Value::Null);
                self.store.set_mission_status(m, RunStatus::Completed, None)?;
                // An autopilot waiting on its missions looks again now.
                self.store.wake_tasks(Some("missions"))?;
                self.store.journal(
                    None,
                    Some(m),
                    "summary",
                    &self.crew.answered_by(),
                    &summary,
                    &json!({ "decisions": self.crew.take_decisions() }),
                )?;
            }
        }
        Ok(())
    }

    // ── Proposals from outside agents (MCP) ──────────────────────────────────────────────────────

    /// Records a candidate an outside agent proposes. Nothing runs until you approve it.
    pub fn propose_candidate(
        &self,
        campaign_id: &str,
        expression: &str,
        rationale: &str,
        actor: &str,
    ) -> Result<i64> {
        let c = self.store.campaign(campaign_id)?;
        if matches!(
            c.status,
            RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
        ) {
            return Err(EngineError::Invalid(format!(
                "campaign {} has finished; propose a new mission instead",
                c.name
            )));
        }
        let spec = self.spec_of(campaign_id)?;
        let pool = self.load_pool(&spec)?;
        let draft = crate::crew::Draft {
            expression: expression.into(),
            rationale: rationale.into(),
            structure: None,
        };
        if self.validate_draft(&draft, &spec, &pool).is_none() {
            return Err(EngineError::Invalid(
                "the expression must compile, fit the campaign's structure mix and field limit, and not have been simulated before".into(),
            ));
        }
        Ok(self.store.journal(
            Some(campaign_id),
            c.mission_id.as_deref(),
            "proposal",
            actor,
            &format!("Proposes {expression}: {rationale}"),
            &json!({ "expression": expression, "rationale": rationale }),
        )?)
    }

    /// Approves a proposal: it becomes a candidate the campaign simulates within its budget.
    pub fn approve_proposal(&self, journal_id: i64) -> Result<String> {
        let entry = self.store.journal_entry_by_id(journal_id)?;
        let campaign_id = entry
            .campaign_id
            .clone()
            .filter(|_| entry.kind == "proposal")
            .ok_or_else(|| EngineError::Invalid("not a proposal".into()))?;
        self.ensure_open_proposal(&entry)?;
        let expression = entry
            .data
            .get("expression")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let rationale = entry
            .data
            .get("rationale")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let c = self.store.campaign(&campaign_id)?;
        let spec = self.spec_of(&campaign_id)?;
        let pool = self.load_pool(&spec)?;
        let draft = crate::crew::Draft {
            expression: expression.into(),
            rationale: rationale.into(),
            structure: None,
        };
        let p = self.validate_draft(&draft, &spec, &pool).ok_or_else(|| {
            EngineError::Invalid("the proposal no longer fits the campaign (or was already simulated)".into())
        })?;
        let (id, _) = self.store.add_candidate(&NewCandidate {
            campaign_id: campaign_id.clone(),
            spec_version: c.spec_version,
            wave: c.waves,
            arm: format!("external|{}", spec.categories.join("+")),
            archetype_id: None,
            archetype_version: None,
            expression: p.expression.clone(),
            canonical_hash: Some(p.canonical_hash.clone()),
            family_hash: Some(p.family_hash.clone()),
            structure: Some(structure_name(p.structure).into()),
            fields: p.fields.clone(),
            settings: spec.simulation_settings_value(),
            request_hash: p.request_hash.clone(),
            rationale: p.rationale.clone(),
            // Written by an outside AI agent; the approval gate names which one.
            origin: "ai".into(),
            parent_id: None,
        })?;
        for g in gates::pre_simulation(structure_name(p.structure), p.fields.len(), spec.max_fields) {
            self.store.record_gate(&id, &g)?;
        }
        self.store.record_gate(
            &id,
            &pw_store::campaigns::GateRecord {
                gate: "approval".into(),
                class: "free".into(),
                value: None,
                threshold: None,
                passed: true,
                detail: format!("proposed by {}, approved by you", entry.actor),
                at: 0,
            },
        )?;
        self.store.journal(
            Some(&campaign_id),
            c.mission_id.as_deref(),
            "proposal-approved",
            "you",
            &format!("Approved: {}", p.expression),
            &json!({ "proposal": journal_id, "candidate": id }),
        )?;
        Ok(id)
    }

    pub fn reject_proposal(&self, journal_id: i64, reason: &str) -> Result<()> {
        let entry = self.store.journal_entry_by_id(journal_id)?;
        if entry.kind != "proposal" {
            return Err(EngineError::Invalid("not a proposal".into()));
        }
        self.ensure_open_proposal(&entry)?;
        self.store.journal(
            entry.campaign_id.as_deref(),
            entry.mission_id.as_deref(),
            "proposal-rejected",
            "you",
            &format!(
                "Rejected the proposal{}",
                if reason.is_empty() {
                    String::new()
                } else {
                    format!(": {reason}")
                }
            ),
            &json!({ "proposal": journal_id }),
        )?;
        Ok(())
    }

    fn ensure_open_proposal(&self, entry: &pw_store::campaigns::JournalEntry) -> Result<()> {
        let decided = self
            .store
            .journal_entries(entry.campaign_id.as_deref(), None, 5_000)?
            .into_iter()
            .any(|j| {
                matches!(j.kind.as_str(), "proposal-approved" | "proposal-rejected")
                    && j.data.get("proposal").and_then(Value::as_i64) == Some(entry.id)
            });
        if decided {
            return Err(EngineError::Invalid("this proposal was already decided".into()));
        }
        Ok(())
    }

    /// A Markdown dossier for a candidate.
    pub fn dossier(&self, candidate_id: &str) -> Result<String> {
        let cand = self.store.candidate(candidate_id)?;
        let campaign = self.store.campaign(&cand.campaign_id)?;
        let spec = self.spec_of(&cand.campaign_id)?;
        let archetype = cand
            .archetype_id
            .as_ref()
            .and_then(|a| self.store.archetype(a, cand.archetype_version).ok());
        let trail = self.store.gate_trail(candidate_id)?;
        Ok(dossier::markdown(
            &cand,
            archetype.as_ref(),
            &trail,
            &campaign.name,
            &spec.scope.label(),
        ))
    }
}

fn sharpe_of(c: &Candidate) -> Option<f64> {
    c.metrics.get("sharpe").and_then(Value::as_f64)
}

fn seed_from(s: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let d = Sha256::digest(s.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[..8]);
    (u64::from_le_bytes(b) >> 1) as i64
}

impl CampaignSpec {
    /// The simulation settings as stored on a candidate.
    pub fn simulation_settings_value(&self) -> Value {
        serde_json::to_value(self.simulation_settings()).unwrap_or_default()
    }
}
