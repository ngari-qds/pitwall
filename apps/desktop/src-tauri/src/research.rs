//! Mission Control: missions, campaigns, the review queue, tasks, lessons and the AI crew, plus the
//! background runner that works through queued campaigns while the app is open and signed in.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pw_auto::prompts::CrewRole;
use pw_auto::{AiSettings, Crew, CrewSlot, Engine, MissionPlan, RuleCrew, connect_crew};
use pw_session::SessionState;
use pw_store::campaigns::{Arm, Campaign, Candidate, Funnel, JournalEntry, Mission, RunStatus, Stage};
use pw_store::knowledge::{AiRole, Archetype, Lesson};
use pw_store::oplog::{AiCallRow, AiUsage};

/// AI usage over the last 24 hours and the last 7 days, per provider and model.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsageView {
    pub day: Vec<AiUsage>,
    pub week: Vec<AiUsage>,
}
use pw_store::tasks::{Task, TaskFilter, TaskLogEntry, TaskState};
use pw_store::{Store, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core::{CmdResult, CommandError, Core};

/// The same role's AI failures are reported at most this often.
const AI_NOTICE_EVERY_MS: i64 = 30 * 60_000;

/// Until when AI failures were already shown on a screen (ms), so the runner does not repeat them.
pub(crate) const AI_FAILURES_SHOWN: &str = "ai.failures.shown";

/// What the runner is doing, for the status line.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunnerStatus {
    pub running: bool,
    pub message: String,
    pub updated_at: i64,
}

/// The crew and the runner's state, owned by the core.
pub struct Research {
    pub(crate) crew: Arc<CrewSlot>,
    crew_label: std::sync::Mutex<String>,
    /// The account the crew was connected for; `None` forces a reconnect. Held only for a moment:
    /// connecting (which lists every provider's models) happens outside it.
    crew_for: tokio::sync::Mutex<Option<String>>,
    /// One connection at a time; meanwhile everything keeps using the crew it had.
    connecting: tokio::sync::Mutex<()>,
    stop: Arc<AtomicBool>,
    status: std::sync::Mutex<RunnerStatus>,
    /// Provider keys read from the OS credential store, by provider id, for a few minutes: one
    /// screen asks for several, and each read can be a round trip to the keyring service.
    keys: KeyCache,
}

/// Keys by provider id, with when each was read.
type KeyCache = Arc<std::sync::Mutex<HashMap<String, (std::time::Instant, Option<String>)>>>;

/// How long a key read from the credential store is reused.
const KEY_TTL: Duration = Duration::from_secs(300);

impl Default for Research {
    fn default() -> Self {
        Self {
            crew: Arc::new(CrewSlot::new(Arc::new(RuleCrew))),
            crew_label: std::sync::Mutex::new("rules".into()),
            crew_for: tokio::sync::Mutex::new(None),
            connecting: tokio::sync::Mutex::new(()),
            stop: Arc::new(AtomicBool::new(false)),
            status: std::sync::Mutex::new(RunnerStatus::default()),
            keys: KeyCache::default(),
        }
    }
}

impl Research {
    pub(crate) fn set_status(&self, running: bool, message: impl Into<String>) {
        if let Ok(mut s) = self.status.lock() {
            *s = RunnerStatus {
                running,
                message: message.into(),
                updated_at: now_ms(),
            };
        }
    }

    fn status(&self) -> RunnerStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub(crate) fn label(&self) -> String {
        self.crew_label.lock().map(|l| l.clone()).unwrap_or_default()
    }

    /// Stops the runner after its current step (on quit).
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ── Views ────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionCard {
    pub id: String,
    pub title: String,
    pub intent: String,
    pub mode: String,
    pub status: RunStatus,
    pub planner: String,
    pub created_at: i64,
    pub campaigns: usize,
    pub sims_used: i64,
    pub sims_budget: u64,
    pub shortlisted: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCounts {
    pub queued: usize,
    pub running: usize,
    pub waiting: usize,
    pub paused: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchOverview {
    /// Which crew answers: an AI provider and model, or `rules (why)`.
    pub crew: String,
    pub runner: RunnerStatus,
    pub missions: Vec<MissionCard>,
    pub trash: Vec<MissionCard>,
    pub tasks: TaskCounts,
    /// Shortlisted candidates waiting for your review, across campaigns.
    pub review: usize,
    pub ai_tokens_24h: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignCard {
    pub campaign: Campaign,
    pub funnel: Funnel,
    pub rejections: Vec<(String, i64)>,
    pub budget: u64,
    pub task: Option<Task>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionDetail {
    pub mission: Mission,
    pub plan: MissionPlan,
    pub campaigns: Vec<CampaignCard>,
    pub journal: Vec<JournalEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignDetail {
    pub card: CampaignCard,
    pub spec: Value,
    pub candidates: Vec<Candidate>,
    pub journal: Vec<JournalEntry>,
    pub arms: Vec<Arm>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    pub candidate: Candidate,
    pub campaign_name: String,
    pub mission_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskView {
    pub task: Task,
    pub log: Vec<TaskLogEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleView {
    pub role: &'static str,
    pub label: &'static str,
    pub enabled: bool,
    /// The provider set for the role (`None`: the default, or the cross-review choice).
    pub provider: Option<String>,
    pub model: Option<String>,
    pub budget: Option<i64>,
    pub default_budget: u64,
    /// Whether the role's requests contain expressions (needs "Cloud: full" or a local model).
    pub sends_expressions: bool,
    pub tier: &'static str,
    /// Where the role's requests go as things stand: the provider set for it, else (a reviewer
    /// with cross-review on) another usable provider than the work it checks, else the default.
    pub route_provider: String,
    /// The model it uses there: the one set for the role, else the deep or fast model chosen for
    /// that provider; `None` lets Pitwall pick the newest most capable the provider lists.
    pub route_model: Option<String>,
    /// Why it goes there, in words ("set for this role", "gemini's deep model", "cross-review").
    pub route_note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiOverview {
    pub settings: AiSettings,
    /// Whether the default provider's key is stored.
    pub key_stored: bool,
    pub crew: String,
    pub tokens_24h: i64,
    pub roles: Vec<RoleView>,
    pub providers: Vec<ProviderView>,
    pub presets: &'static [pw_ai::Preset],
    pub charters: std::collections::BTreeMap<String, pw_auto::charter::Charter>,
}

/// A provider you set up, as Settings → AI & crew shows it. Keys never come back.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub config: pw_ai::ProviderConfig,
    pub label: String,
    pub base: String,
    pub local: bool,
    pub needs_key: bool,
    pub key_stored: bool,
    pub default: bool,
    pub builtin: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleInput {
    pub role: String,
    pub enabled: bool,
    #[serde(default)]
    pub provider: Option<String>,
    pub model: Option<String>,
    pub budget: Option<i64>,
}

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

fn engine_error(e: pw_auto::EngineError) -> CommandError {
    match e {
        pw_auto::EngineError::Store(s) => s.into(),
        pw_auto::EngineError::Session(s) => s.into(),
        pw_auto::EngineError::Invalid(m) => invalid(m),
    }
}

fn card(store: &Store, m: Mission) -> CmdResult<MissionCard> {
    let campaigns = store.campaigns(Some(&m.id), false)?;
    let plan = MissionPlan::from_value(&m.plan).ok();
    let mut shortlisted = 0;
    for c in &campaigns {
        let f = store.funnel(&c.id)?;
        shortlisted += ["shortlisted", "described", "submitted"]
            .iter()
            .map(|k| f.get(*k).copied().unwrap_or(0))
            .sum::<i64>();
    }
    Ok(MissionCard {
        title: plan.as_ref().map(|p| p.title.clone()).unwrap_or_default(),
        sims_budget: plan.as_ref().map(|p| p.estimated_sims).unwrap_or(0),
        campaigns: campaigns.len().max(plan.map(|p| p.campaigns.len()).unwrap_or(0)),
        sims_used: campaigns.iter().map(|c| c.sims_used).sum(),
        shortlisted,
        id: m.id,
        intent: m.intent,
        mode: m.mode,
        status: m.status,
        planner: m.planner,
        created_at: m.created_at,
    })
}

fn campaign_card(store: &Store, c: Campaign) -> CmdResult<CampaignCard> {
    let spec = store.campaign_spec(&c.id)?;
    let budget = spec
        .spec
        .pointer("/budget/sims")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let task = c.task_id.as_deref().and_then(|t| store.task(t).ok());
    Ok(CampaignCard {
        funnel: store.funnel(&c.id)?,
        rejections: store.rejections_by_gate(&c.id)?,
        budget,
        task,
        campaign: c,
    })
}

impl Core {
    // ── Crew and runner ──────────────────────────────────────────────────────────────────────────

    fn key_for(&self, provider: &str) -> Option<String> {
        self.keys()(provider)
    }

    /// Each provider's key from the OS credential store, by provider id (read once every few
    /// minutes; storing or removing a key forgets what was read).
    pub(crate) fn keys(&self) -> impl Fn(&str) -> Option<String> + Send + Sync + use<> {
        let secrets = self.secrets().clone();
        let cache = self.research().keys.clone();
        move |id: &str| {
            if let Ok(c) = cache.lock()
                && let Some((at, key)) = c.get(id)
                && at.elapsed() < KEY_TTL
            {
                return key.clone();
            }
            let key = secrets.get(pw_ai::KEYCHAIN_SERVICE, id).ok().flatten();
            if let Ok(mut c) = cache.lock() {
                c.insert(id.to_string(), (std::time::Instant::now(), key.clone()));
            }
            key
        }
    }

    /// Forgets the keys read so far (after one is stored or removed).
    pub(crate) fn forget_keys(&self) {
        if let Ok(mut c) = self.research().keys.lock() {
            c.clear();
        }
    }

    /// Connects the crew for this account (once, or again after a settings change).
    pub(crate) async fn ensure_crew(&self, user: &str, store: &Arc<Store>, force: bool) {
        let research = self.research();
        let connected = || async { research.crew_for.lock().await.as_deref() == Some(user) };
        if !force && connected().await {
            return;
        }
        let _one = research.connecting.lock().await;
        // Connected by another caller while this one waited.
        if !force && connected().await {
            return;
        }
        let (crew, label) = connect_crew(store.clone(), &self.keys()).await;
        research.crew.set(crew);
        if let Ok(mut l) = research.crew_label.lock() {
            *l = label;
        }
        *research.crew_for.lock().await = Some(user.to_string());
    }

    pub(crate) async fn research_crew(&self, user: &str, store: &Arc<Store>) -> (Arc<dyn Crew>, String) {
        self.ensure_crew(user, store, false).await;
        let label = self
            .research()
            .crew_label
            .lock()
            .map(|label| label.clone())
            .unwrap_or_else(|_| "rules".into());
        (self.research().crew.clone(), label)
    }

    pub async fn research_mode(&self, mode: Option<&str>) -> CmdResult<String> {
        let (cap, store) = self.gate().await?;
        let key = pw_auto::ai::RESEARCH_MODE_KEY;
        if let Some(mode) = mode {
            if !matches!(mode, "rules" | "ai") { return Err(invalid("Unknown research mode")); }
            store.set_meta(key, mode)?;
            self.ensure_crew(cap.user_id(), &store, true).await;
        }
        Ok(store.meta(key)?.filter(|mode| mode == "ai").unwrap_or_else(|| "rules".into()))
    }

    pub(crate) async fn engine(&self) -> CmdResult<(Engine, Arc<Store>)> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let crew: Arc<dyn Crew> = self.research().crew.clone();
        Ok((
            Engine::new(
                store.clone(),
                self.session().clone(),
                self.governor().clone(),
                crew,
            ),
            store,
        ))
    }

    /// The background runner: while signed in, runs queued campaigns one after another and wakes
    /// the ones that waited for sign-in. Runs until [`Research::shutdown`].
    pub async fn run_research(self: Arc<Self>) {
        let mut current: Option<(String, Engine)> = None;
        let research = self.research();
        // AI failures since the app started are reported once each (the same one at most every
        // ten minutes), like any other failure.
        let mut ai_seen = pw_store::now_ms();
        let mut ai_said: HashMap<(String, String), i64> = HashMap::new();
        while !research.stop.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if !matches!(self.session().state(), SessionState::Active(_)) {
                research.set_status(false, "waiting for sign-in");
                continue;
            }
            let Ok((cap, store)) = self.gate().await else {
                continue;
            };
            self.ensure_crew(cap.user_id(), &store, false).await;
            // Failures a screen already showed (Invent) are not reported again.
            if let Ok(Some(shown)) = store.meta(AI_FAILURES_SHOWN)
                && let Ok(t) = shown.parse::<i64>()
            {
                ai_seen = ai_seen.max(t);
            }
            // Every new failure since the last look, as one notice: the roles that could not answer
            // and why, at most once every half hour per role (a rate-limited provider fails every
            // call, and a notice per call would bury the screen).
            let mut roles: Vec<String> = Vec::new();
            let mut reasons: Vec<String> = Vec::new();
            for f in store.ai_failures(ai_seen).unwrap_or_default() {
                ai_seen = ai_seen.max(f.at);
                let key = (f.role.clone(), String::new());
                if ai_said.get(&key).is_some_and(|t| f.at - t < AI_NOTICE_EVERY_MS) {
                    continue;
                }
                ai_said.insert(key, f.at);
                if !roles.contains(&f.role) {
                    roles.push(f.role.clone());
                }
                let reason = f.reason.trim().trim_end_matches('.').to_string();
                if !reason.is_empty() && !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
            if !roles.is_empty() {
                let who = match roles.as_slice() {
                    [one] => format!("The AI {one} could not answer"),
                    many => format!("The AI crew could not answer ({})", many.join(", ")),
                };
                let why = if reasons.is_empty() {
                    String::new()
                } else {
                    format!("{}. ", reasons.join("; "))
                };
                self.notify(
                    "ai-failed",
                    who,
                    format!("{why}Check provider access in Settings → AI & crew."),
                );
            }
            if current.as_ref().is_none_or(|(u, _)| u != cap.user_id()) {
                let crew: Arc<dyn Crew> = research.crew.clone();
                let engine = Engine::new(
                    store.clone(),
                    self.session().clone(),
                    self.governor().clone(),
                    crew,
                );
                if let Ok(n) = engine.recover()
                    && n > 0
                {
                    tracing::info!("recovered {n} interrupted task(s) or simulation(s)");
                }
                current = Some((cap.user_id().to_string(), engine));
            }
            let Some((_, engine)) = current.as_ref() else {
                continue;
            };
            let _ = store.wake_tasks(Some("signIn"));
            // A task left running with an expired lease (the computer slept, the app was killed, a
            // step outlived its lease) is queued again from its checkpoint; nothing of this runner
            // is running between passes, so only stranded tasks are affected.
            if let Ok(back) = store.recover_tasks()
                && !back.is_empty()
            {
                tracing::info!("resumed {} stranded task(s)", back.len());
            }
            let runnable = [pw_auto::engine::CAMPAIGN_TASK, pw_auto::autopilot::AUTOPILOT_TASK]
                .iter()
                .any(|kind| {
                    store
                        .tasks(&TaskFilter {
                            kind: Some((*kind).into()),
                            states: vec![TaskState::Queued, TaskState::Waiting],
                            ..TaskFilter::default()
                        })
                        .map(|t| !t.is_empty())
                        .unwrap_or(false)
                });
            if !runnable {
                research.set_status(false, "idle");
                continue;
            }
            research.set_status(true, "running campaigns");
            let message = match engine.run_queued(&research.stop).await {
                Ok(0) => waiting_reason(&store),
                Ok(n) => format!("ran {n} research step(s)"),
                Err(e) => format!("stopped: {e}"),
            };
            research.set_status(false, message);
            self.flush_calls().await;
        }
    }

    // ── Overview and missions ────────────────────────────────────────────────────────────────────

    pub async fn research_overview(&self) -> CmdResult<ResearchOverview> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let missions = store
            .missions(false)?
            .into_iter()
            .map(|m| card(&store, m))
            .collect::<CmdResult<Vec<_>>>()?;
        let trash = store
            .missions(true)?
            .into_iter()
            .map(|m| card(&store, m))
            .collect::<CmdResult<Vec<_>>>()?;
        let mut tasks = TaskCounts::default();
        let now = now_ms();
        for t in store.tasks(&TaskFilter::default())? {
            match t.state {
                TaskState::Queued => tasks.queued += 1,
                // A task whose runner stopped (its lease ran out) is not running; it resumes later.
                TaskState::Running if t.lease_until.is_some_and(|l| l > now) => tasks.running += 1,
                TaskState::Running => tasks.queued += 1,
                TaskState::Waiting => tasks.waiting += 1,
                TaskState::Paused => tasks.paused += 1,
                TaskState::Failed => tasks.failed += 1,
                _ => {}
            }
        }
        let mut review = 0;
        for c in store.campaigns(None, false)? {
            review += store
                .candidates(&c.id, &[Stage::Shortlisted, Stage::Described], None)?
                .len();
        }
        Ok(ResearchOverview {
            crew: self.research().label(),
            runner: self.research().status(),
            missions,
            trash,
            tasks,
            review,
            ai_tokens_24h: store.ai_tokens_since(now_ms() - 86_400_000)?,
        })
    }

    pub async fn mission_detail(&self, id: &str) -> CmdResult<MissionDetail> {
        let (_, store) = self.gate().await?;
        store.reconcile_mission_pause(id)?;
        let mission = store.mission(id)?;
        let plan = MissionPlan::from_value(&mission.plan).map_err(|e| invalid(format!("plan: {e}")))?;
        let campaigns = store
            .campaigns(Some(id), false)?
            .into_iter()
            .map(|c| campaign_card(&store, c))
            .collect::<CmdResult<Vec<_>>>()?;
        let mut journal = store.journal_entries(None, Some(id), 200)?;
        for c in &campaigns {
            journal.extend(store.journal_entries(Some(&c.campaign.id), None, 200)?);
        }
        journal.sort_by(|a, b| b.at.cmp(&a.at).then(b.id.cmp(&a.id)));
        journal.dedup_by_key(|j| j.id);
        journal.truncate(200);
        Ok(MissionDetail {
            mission,
            plan,
            campaigns,
            journal,
        })
    }

    /// Plans a mission from what you asked for (empty: Pitwall recommends one).
    pub async fn mission_plan(&self, intent: &str) -> CmdResult<MissionDetail> {
        let (engine, _) = self.engine().await?;
        let id = engine.plan_mission(intent.trim()).await.map_err(engine_error)?;
        self.mission_detail(&id).await
    }

    pub async fn quota_experiment(
        &self,
        goal: String,
        scope: pw_store::catalog::ScopeKey,
        budget: u32,
    ) -> CmdResult<MissionDetail> {
        let goal = goal.trim().to_string();
        if goal.is_empty() || !(1..=1_000).contains(&budget) {
            return Err(invalid("Enter a research goal and a budget of 1 to 1,000 simulations"));
        }
        let (_, store) = self.gate().await?;
        let engine = Engine::new(store.clone(), self.session().clone(), self.governor().clone(), Arc::new(RuleCrew));
        let quota = self.governor().quota();
        let available = quota.remaining.map(|remaining| remaining.saturating_sub(quota.reserved).saturating_sub(quota.reserve_floor.unwrap_or(0)));
        let cap = budget.min(available.unwrap_or(5));
        if cap == 0 {
            return Err(invalid("No research quota is available after reserved simulations"));
        }
        let id = tokio::task::spawn_blocking(move || {
            if !store.scope_has_fields(&scope)? {
                return Err(invalid("Sync the selected scope's fields in Data before planning"));
            }
            let intent = format!("{} D{} {} {goal}", scope.region, scope.delay, scope.universe);
            let mut plan = pw_auto::recommend::plan(&store, &intent)?;
            plan.campaigns.retain(|campaign| {
                let s = &campaign.spec.scope;
                s.instrument_type == scope.instrument_type && s.region == scope.region && s.delay == scope.delay && s.universe == scope.universe
            });
            plan.campaigns.truncate(cap.min(3) as usize);
            if plan.campaigns.is_empty() {
                return Err(invalid("No deterministic campaign matched this goal and scope"));
            }
            let size = plan.campaigns.len() as u32;
            let initial: u32 = plan.campaigns.iter_mut().enumerate().map(|(index, campaign)| {
                let assigned = cap / size + u32::from((index as u32) < cap % size);
                let spec = &mut campaign.spec;
                spec.use_ai = false;
                spec.budget.ai_tokens = 0;
                spec.budget.sims = u64::from(assigned);
                spec.budget.sims_per_day = u64::from(assigned);
                spec.wave_size = assigned.min(5) as usize;
                spec.stop.shortlist_target = 1;
                spec.stop.max_waves_without_progress = 2;
                // A quota experiment approves one exact market scope. Advised settings and
                // robustness sweeps can silently substitute another universe.
                spec.settings_plan = pw_auto::allocate::SettingsPlan::Same;
                spec.sweep = Default::default();
                spec.refine.enabled = false;
                spec.wave_size as u32
            }).sum();
            plan.title = format!("Experiment · {} D{} · {}", scope.region, scope.delay, scope.universe);
            plan.summary = format!("{goal} · up to {cap} simulations, with at most {initial} in the opening waves");
            plan.rationale.push("Start with small waves of compiled candidates. Stop each campaign at one shortlist entry, two waves without progress, or its budget. Review the result before expanding the experiment.".into());
            if available.is_none() {
                plan.warnings.push("BRAIN has not reported today's quota. The draft is limited to five simulations and the governor still controls dispatch.".into());
            } else if cap < budget {
                plan.warnings.push(format!("The requested budget was reduced from {budget} to {cap} after the existing quota reservations."));
            }
            plan.retotal();
            engine.mission_from_plan(&goal, &plan).map_err(engine_error)
        }).await.map_err(|e| invalid(e.to_string()))??;
        self.mission_detail(&id).await
    }

    pub async fn mission_save_plan(&self, id: &str, plan: &Value) -> CmdResult<MissionDetail> {
        let plan = MissionPlan::from_value(plan).map_err(|e| invalid(format!("plan: {e}")))?;
        let (engine, _) = self.engine().await?;
        engine.edit_mission_plan(id, &plan).map_err(engine_error)?;
        self.mission_detail(id).await
    }

    /// Starts the mission: its campaigns become tasks the runner picks up within seconds.
    pub async fn mission_start(&self, id: &str) -> CmdResult<MissionDetail> {
        let (engine, _) = self.engine().await?;
        engine.start_mission(id).map_err(engine_error)?;
        self.research().set_status(false, "starting");
        self.mission_detail(id).await
    }

    pub async fn mission_action(&self, id: &str, action: &str) -> CmdResult<()> {
        let (engine, store) = self.engine().await?;
        match action {
            "pause" => engine.pause_mission(id).map_err(engine_error),
            "resume" => engine.resume_mission(id).map_err(engine_error),
            "stop" => engine.stop_mission(id).map_err(engine_error),
            // One click: a mission still going is stopped first, then moved to the trash.
            "delete" => {
                if matches!(store.mission(id)?.status, RunStatus::Running | RunStatus::Paused) {
                    engine.stop_mission(id).map_err(engine_error)?;
                }
                Ok(store.delete_mission(id)?)
            }
            "restore" => Ok(store.restore_mission(id)?),
            "purge" => Ok(store.purge_mission(id)?),
            other => Err(invalid(format!("unknown action {other}"))),
        }
    }

    // ── Campaigns, review and journal ────────────────────────────────────────────────────────────

    pub async fn campaign_detail(&self, id: &str) -> CmdResult<CampaignDetail> {
        let (_, store) = self.gate().await?;
        let c = store.campaign(id)?;
        let spec = store.campaign_spec(id)?.spec;
        Ok(CampaignDetail {
            candidates: store.candidates(id, &[], Some(500))?,
            journal: store.journal_entries(Some(id), None, 300)?,
            arms: store.arms(id)?,
            card: campaign_card(&store, c)?,
            spec,
        })
    }

    /// Amends a campaign that is not running: name, objective, and its spec as a new version.
    pub async fn campaign_amend(
        &self,
        id: &str,
        name: &str,
        objective: &str,
        spec: &Value,
        reason: &str,
    ) -> CmdResult<CampaignDetail> {
        let spec = pw_auto::CampaignSpec::from_value(spec).map_err(|e| invalid(format!("spec: {e}")))?;
        let (engine, _) = self.engine().await?;
        engine
            .amend_campaign(id, name, objective, &spec, reason)
            .map_err(engine_error)?;
        self.campaign_detail(id).await
    }

    /// Writes the campaign's report (Markdown) to the exports folder.
    pub async fn campaign_report(&self, id: &str) -> CmdResult<crate::care::Exported> {
        let (_, store) = self.gate().await?;
        let c = store.campaign(id)?;
        let md = pw_auto::report::campaign_report(&store, id)?;
        let dir = self.exports_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| CommandError::new("internal", format!("{}: {e}", dir.display())))?;
        let slug: String = c
            .name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() {
                    ch.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .split('-')
            .filter(|p| !p.is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("-");
        let stamp = pw_store::backup::stamp(pw_store::now_ms());
        let path = dir.join(format!("pitwall-campaign-{slug}-{stamp}.md"));
        std::fs::write(&path, &md)
            .map_err(|e| CommandError::new("internal", format!("{}: {e}", path.display())))?;
        Ok(crate::care::Exported {
            what: "campaign report",
            path: path.display().to_string(),
            rows: md.lines().count(),
        })
    }

    pub async fn campaign_action(&self, id: &str, action: &str) -> CmdResult<()> {
        let (engine, store) = self.engine().await?;
        match action {
            "pause" => engine.pause_campaign(id).map_err(engine_error),
            "resume" => engine.resume_campaign(id).map(|_| ()).map_err(engine_error),
            "stop" => engine.stop_campaign(id, "stopped by you").map_err(engine_error),
            "delete" => {
                if matches!(store.campaign(id)?.status, RunStatus::Running | RunStatus::Paused) {
                    engine.stop_campaign(id, "deleted by you").map_err(engine_error)?;
                }
                Ok(store.delete_campaign(id)?)
            }
            "restore" => Ok(store.restore_campaign(id)?),
            "purge" => Ok(store.purge_campaign(id)?),
            other => Err(invalid(format!("unknown action {other}"))),
        }
    }

    /// Shortlisted candidates across campaigns, best first.
    pub async fn review_queue(&self) -> CmdResult<Vec<ReviewItem>> {
        let (_, store) = self.gate().await?;
        let mut out = Vec::new();
        for c in store.campaigns(None, false)? {
            for cand in store.candidates(&c.id, &[Stage::Shortlisted, Stage::Described], None)? {
                out.push(ReviewItem {
                    candidate: cand,
                    campaign_name: c.name.clone(),
                    mission_id: c.mission_id.clone(),
                });
            }
        }
        out.sort_by(|a, b| {
            b.candidate
                .score
                .unwrap_or(0.0)
                .total_cmp(&a.candidate.score.unwrap_or(0.0))
        });
        Ok(out)
    }

    /// Sets a reviewed candidate aside (parked) or back on the shortlist.
    pub async fn candidate_review(&self, id: &str, decision: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        let stage = match decision {
            "park" => Stage::Parked,
            "shortlist" => Stage::Shortlisted,
            other => return Err(invalid(format!("unknown decision {other}"))),
        };
        store.set_candidate_stage(id, stage, None)?;
        let c = store.candidate(id)?;
        store.journal(
            Some(&c.campaign_id),
            None,
            "review",
            "you",
            &format!(
                "{} {}",
                if stage == Stage::Parked {
                    "Parked"
                } else {
                    "Shortlisted again:"
                },
                c.alpha_id.as_deref().unwrap_or(id)
            ),
            &Value::Null,
        )?;
        Ok(())
    }

    pub async fn candidate_dossier(&self, id: &str) -> CmdResult<String> {
        let (engine, _) = self.engine().await?;
        engine.dossier(id).map_err(engine_error)
    }

    /// Approves (it becomes a candidate the campaign simulates) or rejects an outside agent's proposal.
    pub async fn proposal_decide(&self, journal_id: i64, approve: bool, reason: &str) -> CmdResult<()> {
        let (engine, _) = self.engine().await?;
        if approve {
            engine
                .approve_proposal(journal_id)
                .map(|_| ())
                .map_err(engine_error)
        } else {
            engine.reject_proposal(journal_id, reason).map_err(engine_error)
        }
    }

    pub async fn journal_note(
        &self,
        mission_id: Option<&str>,
        campaign_id: Option<&str>,
        text: &str,
    ) -> CmdResult<i64> {
        let (_, store) = self.gate().await?;
        if text.trim().is_empty() {
            return Err(invalid("a note needs text"));
        }
        Ok(store.add_note_entry(campaign_id, mission_id, text.trim())?)
    }

    pub async fn journal_edit(&self, id: i64, text: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.edit_note_entry(id, text)?)
    }

    pub async fn journal_delete(&self, id: i64) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_note_entry(id)?)
    }

    // ── Tasks ────────────────────────────────────────────────────────────────────────────────────

    pub async fn tasks(&self, states: &[String]) -> CmdResult<Vec<Task>> {
        let (_, store) = self.gate().await?;
        let states = states
            .iter()
            .map(|s| TaskState::parse(s))
            .collect::<Result<Vec<_>, _>>()?;
        let compact = states.is_empty();
        let mut tasks = store.tasks(&TaskFilter {
            states,
            limit: if compact { None } else { Some(500) },
            ..TaskFilter::default()
        })?;
        // Keep historical checkpoints on disk when upgrading from the removed workspace.
        tasks.retain(|task| task.kind != "global-research-crew");
        if compact {
            for task in &mut tasks {
                task.params = serde_json::Value::Null;
                let count = task.checkpoint.get("pnlPending").and_then(serde_json::Value::as_array).map(Vec::len);
                task.checkpoint = serde_json::json!({
                    "pnlPendingCount": count,
                    "result": task.checkpoint.get("result"),
                });
            }
        }
        Ok(tasks)
    }

    pub async fn task_view(&self, id: &str) -> CmdResult<TaskView> {
        let (_, store) = self.gate().await?;
        let task = store.task(id)?;
        if task.kind == "global-research-crew" {
            return Err(CommandError::new("invalid", "This task type has been retired."));
        }
        Ok(TaskView {
            task,
            log: store.task_log(id, 200)?,
        })
    }

    pub async fn task_action(&self, id: &str, action: &str, priority: Option<i64>) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        if store.task(id)?.kind == "global-research-crew" {
            return Err(CommandError::new("invalid", "This task type has been retired."));
        }
        // Campaign tasks go through their campaign, so their queued simulations follow.
        pw_auto::engine::control_task(&store, id, action, priority).map_err(engine_error)
    }

    // ── Knowledge ────────────────────────────────────────────────────────────────────────────────

    pub async fn lessons(&self, status: Option<&str>) -> CmdResult<Vec<Lesson>> {
        let (_, store) = self.gate().await?;
        Ok(store.lessons(status)?)
    }

    pub async fn lesson_add(&self, text: &str) -> CmdResult<String> {
        let (_, store) = self.gate().await?;
        Ok(store.add_lesson(
            text,
            &serde_json::json!({"source": "you"}),
            &serde_json::json!({}),
            "you",
        )?)
    }

    pub async fn lesson_update(
        &self,
        id: &str,
        statement: Option<&str>,
        status: Option<&str>,
    ) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.update_lesson(id, statement, status)?)
    }

    pub async fn lesson_delete(&self, id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_lesson(id)?)
    }

    pub async fn archetypes(&self) -> CmdResult<Vec<Archetype>> {
        let (_, store) = self.gate().await?;
        pw_auto::archetypes::retire_builtins(&store)?;
        Ok(store.archetypes()?)
    }

    pub async fn archetype_enable(&self, id: &str, enabled: bool) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.set_archetype_enabled(id, enabled)?)
    }

    // ── AI ───────────────────────────────────────────────────────────────────────────────────────

    pub async fn ai_overview(&self) -> CmdResult<AiOverview> {
        let (_, store) = self.gate().await?;
        let settings = AiSettings::load(&store)?;
        let saved = store.ai_roles()?;
        let keys = self.keys();
        let configs = settings.provider_configs();
        // The providers the crew connects (the built-in local runtime only when it is the default or
        // set up), in the crew's order; the first stands in for a default that has no key.
        let usable: Vec<&pw_ai::ProviderConfig> = configs
            .iter()
            .filter(|c| c.enabled && (!c.needs_key() || keys(&c.id).is_some()))
            .filter(|c| {
                c.id != "local"
                    || settings.provider == "local"
                    || settings.local_url.is_some()
                    || settings.providers.iter().any(|p| p.id == "local")
            })
            .collect();
        let default_provider = if usable.iter().any(|c| c.id == settings.provider) {
            settings.provider.clone()
        } else {
            usable
                .first()
                .map_or_else(|| settings.provider.clone(), |c| c.id.clone())
        };
        let set_provider = |role: CrewRole| {
            saved
                .iter()
                .find(|x| x.role == role.as_str())
                .and_then(|x| x.provider.clone())
                .filter(|p| usable.iter().any(|c| &c.id == p))
        };
        // The provider a role's requests go to, and why (the same order the crew routes in).
        let route_provider = |role: CrewRole| -> (String, &'static str) {
            if let Some(p) = set_provider(role) {
                return (p, "set for this role");
            }
            let reviewed = match role {
                CrewRole::Scrutineer => Some(CrewRole::Engineer),
                CrewRole::Principal => Some(CrewRole::Strategist),
                _ => None,
            };
            if let Some(reviewed) = reviewed.filter(|_| settings.cross_review && usable.len() > 1) {
                let theirs = set_provider(reviewed).unwrap_or_else(|| default_provider.clone());
                if let Some(other) = usable
                    .iter()
                    .find(|c| c.id != theirs && settings.privacy.allows(c.is_local(), role.exposure()))
                {
                    return (
                        other.id.clone(),
                        "cross-review: another provider than the work it checks",
                    );
                }
            }
            (default_provider.clone(), "the default provider")
        };
        let roles = CrewRole::ALL
            .iter()
            .map(|r| {
                let s = saved.iter().find(|x| x.role == r.as_str());
                let (provider, why) = route_provider(*r);
                let config = configs.iter().find(|c| c.id == provider);
                let chosen = |deep: bool| -> Option<String> {
                    let own = config.and_then(|c| {
                        if deep {
                            c.deep_model.clone()
                        } else {
                            c.fast_model.clone().or_else(|| c.deep_model.clone())
                        }
                    });
                    if provider == settings.provider {
                        let global = if deep {
                            settings.deep_model.clone()
                        } else {
                            settings
                                .fast_model
                                .clone()
                                .or_else(|| settings.deep_model.clone())
                        };
                        global.or(own)
                    } else {
                        own
                    }
                };
                let set_model = s.and_then(|x| x.model.clone());
                let aggregator = config.and_then(|c| c.preset()).is_some_and(|p| p.aggregator);
                let (route_model, route_note) = match set_model {
                    Some(m) => (Some(m), format!("set for this role, on {provider}")),
                    None if aggregator
                        && settings.cross_review
                        && matches!(r, CrewRole::Scrutineer | CrewRole::Principal)
                        && why != "cross-review: another provider than the work it checks" =>
                    {
                        (
                            None,
                            format!("cross-review: another vendor's model on {provider}"),
                        )
                    }
                    None => {
                        let tier = if r.deep() { "deep" } else { "fast" };
                        let m = chosen(r.deep());
                        let note = match &m {
                            Some(_) => format!("{provider}'s {tier} model ({why})"),
                            None => format!("{provider}: Pitwall picks its newest most capable ({why})"),
                        };
                        (m, note)
                    }
                };
                RoleView {
                    role: r.as_str(),
                    label: r.label(),
                    enabled: s.is_none_or(|x| x.enabled),
                    provider: s.and_then(|x| x.provider.clone()),
                    model: s.and_then(|x| x.model.clone()),
                    budget: s.and_then(|x| x.budget),
                    default_budget: r.default_budget(),
                    sends_expressions: r.exposure() == pw_ai::Exposure::Expressions,
                    tier: if r.deep() { "deep" } else { "fast" },
                    route_provider: provider,
                    route_model,
                    route_note,
                }
            })
            .collect();
        let providers = settings
            .provider_configs()
            .into_iter()
            .map(|c| ProviderView {
                label: c
                    .preset()
                    .map(|p| p.label.to_string())
                    .unwrap_or_else(|| c.preset.clone()),
                base: c.base(),
                local: c.is_local(),
                needs_key: c.needs_key(),
                key_stored: keys(&c.id).is_some(),
                default: c.id == settings.provider,
                builtin: !settings.providers.iter().any(|p| p.id == c.id),
                config: c,
            })
            .collect();
        Ok(AiOverview {
            key_stored: keys(&settings.provider).is_some(),
            crew: self.research().label(),
            tokens_24h: store.ai_tokens_since(now_ms() - 86_400_000)?,
            roles,
            providers,
            presets: pw_ai::PRESETS,
            charters: pw_auto::charter::charters(&store)?,
            settings,
        })
    }

    pub(crate) async fn reconnect(&self) -> CmdResult<AiOverview> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, true).await;
        self.ai_overview().await
    }

    pub async fn ai_save(&self, settings: &AiSettings) -> CmdResult<AiOverview> {
        let (_, store) = self.gate().await?;
        let problems = settings.problems();
        if !problems.is_empty() {
            return Err(invalid(problems.join("; ")));
        }
        settings.save(&store)?;
        self.reconnect().await
    }

    /// Stores a provider's key in the OS credential store (`None` removes it). The key never comes
    /// back.
    pub async fn ai_set_key(&self, provider: Option<&str>, key: Option<&str>) -> CmdResult<AiOverview> {
        let (_, store) = self.gate().await?;
        let settings = AiSettings::load(&store)?;
        let provider = provider.unwrap_or(&settings.provider);
        if !settings.provider_configs().iter().any(|c| c.id == provider) {
            return Err(invalid(format!("no provider called {provider}")));
        }
        let store_err = |e: pw_session::secrets::StoreError| CommandError::new("store", e.to_string());
        let stored = key.map(str::trim).filter(|k| !k.is_empty());
        let result = match stored {
            Some(k) => self.secrets().set(pw_ai::KEYCHAIN_SERVICE, provider, k),
            None => self.secrets().delete(pw_ai::KEYCHAIN_SERVICE, provider),
        };
        self.forget_keys();
        result.map_err(store_err)?;
        // Another key may see other models: list them afresh.
        pw_auto::ai::forget_listed_models(&store, Some(provider));
        // The first provider with a key becomes the default while the default has none (a new
        // system defaults to Claude): the crew then uses the provider you just set up, and the
        // screens say so.
        if stored.is_some() && provider != settings.provider {
            let keys = self.keys();
            let configs = settings.provider_configs();
            let default_works = configs
                .iter()
                .find(|c| c.id == settings.provider)
                .is_some_and(|c| c.enabled && (!c.needs_key() || keys(&c.id).is_some()));
            if !default_works {
                let mut next = settings.clone();
                next.provider = provider.to_string();
                // The settings-wide models belonged to the old default.
                next.deep_model = None;
                next.fast_model = None;
                next.save(&store)?;
            }
        }
        self.reconnect().await
    }

    /// The models a provider lists (the default provider unless one is named).
    pub async fn ai_models(&self, provider: Option<&str>) -> CmdResult<Vec<pw_ai::ModelInfo>> {
        let (_, store) = self.gate().await?;
        let settings = AiSettings::load(&store)?;
        let id = provider.unwrap_or(&settings.provider).to_string();
        let ai = |e: pw_ai::AiError| CommandError::new("ai", e.to_string());
        let config = settings
            .provider_configs()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| invalid(format!("no provider called {id}")))?;
        let p = config.connect(self.key_for(&id)).map_err(ai)?;
        p.models().await.map_err(ai)
    }

    /// Tests a provider and one of its models: listed, answers a tiny question in JSON, how fast.
    pub async fn ai_test(&self, provider: Option<&str>, model: Option<&str>) -> CmdResult<pw_ai::Probe> {
        let (_, store) = self.gate().await?;
        let settings = AiSettings::load(&store)?;
        let id = provider.unwrap_or(&settings.provider).to_string();
        let config = settings
            .provider_configs()
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| invalid(format!("no provider called {id}")))?;
        let model = model.map(str::to_string).or_else(|| {
            (id == settings.provider)
                .then(|| settings.deep_model.clone())
                .flatten()
        });
        match config.connect(self.key_for(&id)) {
            Ok(p) => Ok(pw_ai::probe(&id, p.as_ref(), model.as_deref()).await),
            Err(e) => Ok(pw_ai::Probe {
                provider: id,
                local: false,
                model,
                models_listed: 0,
                list_ms: 0,
                answer_ms: None,
                ok: false,
                structured: false,
                reply: String::new(),
                error: Some(e.to_string()),
                hint: Some("Add or fix its API key above, then test again.".into()),
                skipped: Vec::new(),
            }),
        }
    }

    /// Saves your version of a role's charter (`None` restores the default).
    pub async fn ai_charter_save(
        &self,
        role: &str,
        charter: Option<&pw_auto::charter::Charter>,
    ) -> CmdResult<AiOverview> {
        let (_, store) = self.gate().await?;
        pw_auto::charter::save_charter(&store, role, charter).map_err(invalid)?;
        self.reconnect().await
    }

    pub async fn ai_save_role(&self, role: &RoleInput) -> CmdResult<AiOverview> {
        let (_, store) = self.gate().await?;
        if !CrewRole::ALL.iter().any(|r| r.as_str() == role.role) {
            return Err(invalid(format!("unknown role {}", role.role)));
        }
        let provider = role.provider.clone().filter(|p| !p.is_empty() && p != "auto");
        if let Some(p) = &provider
            && !AiSettings::load(&store)?
                .provider_configs()
                .iter()
                .any(|c| &c.id == p)
        {
            return Err(invalid(format!("no provider called {p}")));
        }
        store.set_ai_role(&AiRole {
            role: role.role.clone(),
            enabled: role.enabled,
            provider,
            model: role.model.clone().filter(|m| !m.is_empty()),
            budget: role.budget.filter(|b| *b > 0),
        })?;
        self.reconnect().await
    }

    pub async fn ai_log(&self, limit: u32) -> CmdResult<Vec<AiCallRow>> {
        let (_, store) = self.gate().await?;
        Ok(store.ai_calls(limit.clamp(1, 1_000))?)
    }

    /// AI usage per provider and model over the last day and the last week, for the usage meter.
    pub async fn ai_usage(&self) -> CmdResult<AiUsageView> {
        let (_, store) = self.gate().await?;
        let now = pw_store::now_ms();
        let day = store.ai_usage_since(now - 86_400_000)?;
        let week = store.ai_usage_since(now - 7 * 86_400_000)?;
        Ok(AiUsageView { day, week })
    }

    /// The API log: BRAIN's calls and every AI provider's, newest first, from one source or all
    /// (`brain`, `ai`, or a provider's id), optionally only the failures.
    pub async fn api_log(
        &self,
        source: Option<String>,
        failures_only: bool,
        limit: u32,
    ) -> CmdResult<pw_store::oplog::ApiLogPage> {
        self.flush_calls().await;
        let (_, store) = self.gate().await?;
        let source = source.filter(|s| !s.is_empty() && s != "all");
        Ok(pw_store::oplog::ApiLogPage {
            rows: store.api_log(source.as_deref(), failures_only, limit)?,
            sources: store.api_log_sources()?,
        })
    }
}

// ── Osmosis ──────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsmosisView {
    pub comparison: pw_auto::osmosis::Comparison,
    pub explanation: Option<String>,
    /// Who explained, or why there is no explanation.
    pub explained_by: Option<String>,
}

pub(crate) fn osmosis_error(e: pw_auto::osmosis::OsmosisError) -> CommandError {
    match e {
        pw_auto::osmosis::OsmosisError::Store(s) => s.into(),
        pw_auto::osmosis::OsmosisError::Session(s) => s.into(),
        pw_auto::osmosis::OsmosisError::Invalid(m) => invalid(m),
    }
}

impl Core {
    pub async fn osmosis_scopes(&self) -> CmdResult<Vec<pw_store::osmosis::OsmosisScope>> {
        let (_, store) = self.gate().await?;
        Ok(store.osmosis_scopes(pw_sync::pnl::PNL)?)
    }

    /// Every live alpha of a scope, regular ones first: its type, whether its daily PnL is
    /// fetched, and the points it holds.
    pub async fn osmosis_alphas(
        &self,
        scope: &pw_store::catalog::ScopeKey,
    ) -> CmdResult<Vec<pw_store::osmosis::OsmosisAlpha>> {
        let (_, store) = self.gate().await?;
        Ok(store.osmosis_alphas(scope, pw_sync::pnl::PNL)?)
    }

    /// Harvests the promising unsubmitted alphas: fetches only the ones above the Sharpe and
    /// fitness thresholds (never every unsubmitted one), then reads them from the mirror and
    /// recommends an action for each. Correlation is not checked here — it is rate-limited and run
    /// one alpha at a time by `harvest_correlation`.
    pub async fn harvest(
        &self,
        min_sharpe: f64,
        min_fitness: f64,
        limit: u32,
    ) -> CmdResult<Vec<pw_auto::harvest::HarvestItem>> {
        let (_, store) = self.gate().await?;
        let progress = |m: &str| tracing::info!("{m}");
        pw_sync::sync_alphas(
            self.session(),
            &store,
            pw_sync::AlphaSyncOptions {
                full: true,
                set: pw_sync::AlphaSet::Unsubmitted,
                filter: pw_sync::AlphaFetchFilter {
                    kind: Some(pw_brain::SimulationKind::Regular),
                    min_sharpe: Some(min_sharpe),
                    min_fitness: Some(min_fitness),
                    ..Default::default()
                },
                skip_pnl: true,
                ..pw_sync::AlphaSyncOptions::default()
            },
            &progress,
        )
        .await
        .map_err(CommandError::from)?;
        self.flush_calls().await;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let rows = store.harvested_alphas(min_sharpe, min_fitness, limit.clamp(1, 500))?;
        let today = (now_ms() / 86_400_000) as i32;
        Ok(pw_auto::harvest::analyze(&store, cat, &rows, today))
    }

    /// Checks one harvested alpha's self-correlation with your book (BRAIN, rate-limited: one at a
    /// time, to avoid "correlation limit exceeded"), and returns the alpha with the recommendation
    /// that the correlation implies folded in.
    pub async fn harvest_correlation(
        &self,
        alpha_id: String,
        min_sharpe: f64,
        min_fitness: f64,
    ) -> CmdResult<pw_auto::harvest::HarvestItem> {
        let (_, store) = self.gate().await?;
        let id = alpha_id.clone();
        let fetched = self
            .session()
            .run(move |c| {
                let id = id.clone();
                async move { c.self_correlation(&id).await }
            })
            .await;
        self.flush_calls().await;
        let value = match fetched {
            Ok(pw_brain::Fetch::Ready(corr)) => corr.max,
            Ok(_) => {
                return Err(CommandError::new(
                    "pending",
                    "BRAIN is still computing this correlation; check it again in a moment",
                ));
            }
            Err(e) => return Err(CommandError::from(e)),
        };
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let rows = store.harvested_alphas(min_sharpe, min_fitness, 500)?;
        let today = (now_ms() / 86_400_000) as i32;
        let mut item = pw_auto::harvest::analyze(&store, cat, &rows, today)
            .into_iter()
            .find(|i| i.alpha_id == alpha_id)
            .ok_or_else(|| CommandError::new("notFound", "that alpha is no longer in the harvest"))?;
        item.self_correlation = value;
        item.action = pw_auto::harvest::decide(&item);
        Ok(item)
    }

    /// The places in your records that answer a question; with `ai`, also the crew's cited answer.
    pub async fn ask_records(&self, question: &str, ai: bool) -> CmdResult<pw_auto::ask::Answer> {
        let (cap, store) = self.gate().await?;
        if ai {
            self.ensure_crew(cap.user_id(), &store, false).await;
        }
        Ok(pw_auto::ask::ask(&store, self.research().crew.as_ref(), question, ai, 20).await?)
    }

    pub async fn osmosis_compare(
        &self,
        scope: &pw_store::catalog::ScopeKey,
        options: &pw_auto::osmosis::Options,
        explain: bool,
    ) -> CmdResult<OsmosisView> {
        let (cap, store) = self.gate().await?;
        let (local_store, scope, options) = (store.clone(), scope.clone(), options.clone());
        let comparison = tokio::task::spawn_blocking(move || pw_auto::osmosis::compare(&local_store, &scope, &options))
            .await.map_err(|e| invalid(e.to_string()))?.map_err(osmosis_error)?;
        let (explanation, explained_by) = if explain {
            self.ensure_crew(cap.user_id(), &store, false).await;
            let crew = &self.research().crew;
            let text = crew.explain_osmosis(&pw_auto::osmosis::facts(&comparison)).await;
            (text, Some(crew.answered_by()))
        } else {
            (None, None)
        };
        Ok(OsmosisView {
            comparison,
            explanation,
            explained_by,
        })
    }

    pub async fn osmosis_save_plan(
        &self,
        scope: &pw_store::catalog::ScopeKey,
        index: usize,
        options: &pw_auto::osmosis::Options,
    ) -> CmdResult<String> {
        let (_, store) = self.gate().await?;
        let (scope, options) = (scope.clone(), options.clone());
        tokio::task::spawn_blocking(move || {
            let comparison = pw_auto::osmosis::compare(&store, &scope, &options).map_err(osmosis_error)?;
            pw_auto::osmosis::save_plan(&store, &comparison, index, &options).map_err(osmosis_error)
        }).await.map_err(|e| invalid(e.to_string()))?
    }

    pub async fn osmosis_plans(&self) -> CmdResult<Vec<pw_store::knowledge::OsmosisPlan>> {
        let (_, store) = self.gate().await?;
        Ok(store.osmosis_plans()?)
    }

    pub async fn osmosis_apply(
        &self,
        plan_id: &str,
        dry_run: bool,
    ) -> CmdResult<pw_auto::osmosis::ApplyReport> {
        let (_, store) = self.gate().await?;
        let report = pw_auto::osmosis::apply(self.session(), &store, plan_id, dry_run)
            .await
            .map_err(osmosis_error);
        self.flush_calls().await;
        report
    }

    /// Explicitly clears the live points in a scope.
    pub async fn osmosis_clear(
        &self,
        scope: &pw_store::catalog::ScopeKey,
        dry_run: bool,
    ) -> CmdResult<pw_auto::osmosis::ApplyReport> {
        let (_, store) = self.gate().await?;
        let report = pw_auto::osmosis::clear_scope(self.session(), &store, scope, dry_run)
            .await
            .map_err(osmosis_error);
        self.flush_calls().await;
        report
    }

    pub async fn osmosis_delete_plan(&self, plan_id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_osmosis_plan(plan_id)?)
    }
}

/// Why campaign and autopilot work is not running right now, in words: the first waiting task's
/// reason and when it is due.
fn waiting_reason(store: &pw_store::Store) -> String {
    let waiting = store
        .tasks(&TaskFilter {
            states: vec![TaskState::Waiting, TaskState::Queued],
            ..TaskFilter::default()
        })
        .unwrap_or_default();
    let now = now_ms();
    let mine = waiting
        .iter()
        .filter(|t| t.kind == pw_auto::engine::CAMPAIGN_TASK || t.kind == pw_auto::autopilot::AUTOPILOT_TASK)
        .min_by_key(|t| t.not_before);
    match mine {
        None => "idle".into(),
        Some(t) => {
            let why = match t.wait_reason.as_deref() {
                Some("signIn") => "sign-in".to_string(),
                Some("quota") => "today's simulation quota".to_string(),
                Some("rateLimit") => "BRAIN's rate limit".to_string(),
                Some(other) => other.to_string(),
                None if t.not_before > now => "its next turn".to_string(),
                None => "a free simulation slot".to_string(),
            };
            let when = if t.not_before > now {
                format!(
                    " (in about {} min)",
                    (t.not_before - now).div_euclid(60_000).max(1)
                )
            } else {
                String::new()
            };
            format!("“{}” waits for {why}{when}", t.title)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use pw_mock_brain::{MockBrain, MockConfig};
    use pw_session::SessionConfig;
    use pw_session::secrets::MemoryStore;
    use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
    use serde_json::json;

    const EMAIL: &str = "researcher@example.com";
    const PASSWORD: &str = "pw";

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn mission_control_plans_starts_and_the_runner_finishes() {
        let mock = MockBrain::start(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = Arc::new(
            Core::new(
                home.path().to_path_buf(),
                &mock.base_url(),
                Arc::new(MemoryStore::default()),
                SessionConfig::default(),
            )
            .unwrap(),
        );
        // Signed out: nothing is reachable.
        assert_eq!(core.research_overview().await.unwrap_err().kind, "locked");
        core.session().restore().await;
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        let (_, store) = core.gate().await.unwrap();
        let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
        let field = |id: &str, ds: &str| {
            FieldRow::from_brain(&json!({"id": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.9}))
                .unwrap()
        };
        store
            .upsert_fields(
                &usa,
                &[
                    field("close", "pv1"),
                    field("volume", "pv1"),
                    field("assets", "fnd6"),
                    field("sales", "fnd6"),
                ],
            )
            .unwrap();
        let ds = |id: &str, cat: &str| {
            DatasetRow::from_brain(&json!({"id": id, "category": {"id": cat}})).unwrap()
        };
        store
            .upsert_datasets(&usa, &[ds("pv1", "pv"), ds("fnd6", "fundamental")])
            .unwrap();

        let experiment = core.quota_experiment("single-field alphas".into(), usa.clone(), 20).await.unwrap();
        assert_eq!(experiment.mission.status, RunStatus::Draft);
        assert!(experiment.plan.estimated_sims > 0 && experiment.plan.estimated_sims <= 20);
        assert!(experiment.plan.campaigns.iter().all(|campaign| {
            let spec = &campaign.spec;
            !spec.use_ai && spec.budget.ai_tokens == 0 && spec.wave_size <= 5
                && spec.settings_plan.is_same() && spec.sweep.is_empty() && !spec.refine.enabled
                && spec.scope.region == usa.region && spec.scope.universe == usa.universe
                && spec.scope.delay == usa.delay && spec.scope.instrument_type == usa.instrument_type
        }));
        assert!(experiment.campaigns.is_empty(), "a draft sends no simulations");

        // Recommend, edit, start.
        let detail = core.mission_plan("").await.unwrap();
        assert_eq!(detail.mission.status, RunStatus::Draft);
        assert_eq!(detail.mission.mode, "recommended");
        let mut plan = serde_json::to_value(&detail.plan).unwrap();
        plan["campaigns"] = json!([plan["campaigns"][0].clone()]);
        plan["campaigns"][0]["spec"]["budget"]["sims"] = json!(6);
        plan["campaigns"][0]["spec"]["waveSize"] = json!(6);
        let id = detail.mission.id.clone();
        let edited = core.mission_save_plan(&id, &plan).await.unwrap();
        assert_eq!(edited.plan.estimated_sims, 6);
        let started = core.mission_start(&id).await.unwrap();
        assert_eq!(started.campaigns.len(), 1);
        let overview = core.research_overview().await.unwrap();
        assert!(overview.crew.starts_with("rules"), "{}", overview.crew);
        assert_eq!(overview.tasks.queued, 1);

        // The runner picks it up and finishes it.
        let runner = tokio::spawn(core.clone().run_research());
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        loop {
            let d = core.mission_detail(&id).await.unwrap();
            if d.mission.status == RunStatus::Completed {
                assert!(d.campaigns[0].campaign.sims_used <= 6);
                assert!(
                    d.journal.iter().any(|j| j.kind == "summary"),
                    "the mission is summarised"
                );
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the runner did not finish the mission"
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        core.research().shutdown();
        runner.await.unwrap();

        // A key is stored in the credential store and never returned; removing it works. (A local
        // runtime on a closed port keeps the test offline; the crew falls back to the rules.)
        let offline = AiSettings {
            provider: "local".into(),
            local_url: Some("http://127.0.0.1:9/".into()),
            ..AiSettings::default()
        };
        core.ai_save(&offline).await.unwrap();
        let ai = core.ai_set_key(None, Some("sk-test")).await.unwrap();
        assert!(ai.key_stored);
        assert!(
            ai.crew.starts_with("rules"),
            "an unreachable provider falls back: {}",
            ai.crew
        );
        assert!(!serde_json::to_string(&ai).unwrap().contains("sk-test"));
        assert!(!core.ai_set_key(None, None).await.unwrap().key_stored);
        assert_eq!(ai.roles.len(), 7);

        // Notes are yours to edit and delete; the system's entries are not.
        let note = core.journal_note(Some(&id), None, "Try EUR next").await.unwrap();
        core.journal_edit(note, "Try EUR next, at most two fields")
            .await
            .unwrap();
        core.journal_delete(note).await.unwrap();
        core.mission_action(&id, "delete").await.unwrap();
        assert_eq!(core.research_overview().await.unwrap().trash.len(), 1);
    }
}
