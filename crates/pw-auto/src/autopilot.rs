//! Autopilot: research that runs itself, within boundaries you set.
//!
//! An autopilot is a resumable task with a **charter**: a goal, a target (shortlisted candidates),
//! boundaries (regions, data categories, the data strategies and generator sources it may use,
//! structure classes) and budgets (simulations in total, per mission and per day, AI tokens,
//! missions, hours). Each step it reviews the missions it started, then the **Team Principal**
//! decides the next one or that it stops; without AI, the rules decide (rotating regions and data
//! strategies over the least-covered pyramids). Every decision is checked against the charter
//! before it is used, posted on the board, and journaled. Missions it starts are ordinary missions:
//! counted, gated, pausable, and nothing is ever submitted.
//!
//! It stops at a clear point: the target reached, the budget spent or unable to fund a useful
//! mission, the mission or hour limit, several missions in a row without a new shortlisted
//! candidate, or the Team Principal deciding so with a reason.

use pw_store::campaigns::{RunStatus, Stage};
use pw_store::tasks::{NewTask, Progress, TaskState};
use pw_store::{Store, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::engine::{Engine, EngineError, Result, RunOutcome};
use crate::spec::{CampaignSpec, DataStrategy, MissionPlan, SourceMix, StructureShare, SweepSpec};

pub const AUTOPILOT_TASK: &str = "autopilot";
const LEASE_MS: i64 = 90_000;
/// How often a waiting autopilot looks at its missions.
const LOOK_AGAIN_MS: i64 = 20_000;

const ALL_STRATEGIES: [DataStrategy; 5] = [
    DataStrategy::Balanced,
    DataStrategy::ValueScore,
    DataStrategy::LeastCrowded,
    DataStrategy::PyramidMultiplier,
    DataStrategy::Coverage,
];

/// What an autopilot is for and where its boundaries are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutopilotCharter {
    /// The assignment, in your words.
    pub goal: String,
    /// Stop once this many candidates are shortlisted across its missions.
    pub target_shortlisted: u64,
    /// Simulations for everything it starts.
    pub max_sims: u64,
    pub sims_per_mission: u64,
    /// Per campaign and UTC day (on top of the reserve kept for your own work).
    pub sims_per_day: u64,
    pub max_missions: u32,
    pub max_hours: f64,
    /// AI tokens its crew may use (0 = no AI).
    pub max_ai_tokens: u64,
    /// Stop after this many missions in a row without a new shortlisted candidate.
    pub stop_after_dry_missions: u32,
    /// Regions it may use (empty: any the account may use).
    pub regions: Vec<String>,
    /// Data categories it may use (empty: any).
    pub categories: Vec<String>,
    /// Datasets it may use (empty: any of the categories').
    pub datasets: Vec<String>,
    /// Fields it may use (empty: any of the datasets').
    pub fields: Vec<String>,
    /// Also the datasets' own group fields (not only industry, subindustry, sector, market…).
    pub dataset_groups: bool,
    /// Fields picked by what they are (prefix, words, type, meaning, crowding, coverage), in
    /// every scope it chooses.
    pub field_rules: crate::fieldrules::FieldRules,
    /// How data may be chosen, tried in turn (empty: every strategy).
    pub data_strategies: Vec<DataStrategy>,
    /// The generator's sources for every mission (`None`: the default mix, or the coordinator's).
    pub sources: Option<SourceMix>,
    /// Structure classes (empty: the planner's choice).
    pub structures: Vec<StructureShare>,
    /// Let the AI crew plan, coordinate and generate (the rules otherwise).
    pub use_ai: bool,
    /// Other universes and neutralizations to try survivors in (`None`: the agents choose; an
    /// empty sweep tries none).
    pub sweep: Option<SweepSpec>,
    /// SuperAlpha missions, only when you ask for them (off by default): every third mission
    /// combines your live alphas in the allowed region with the most of them (at least ten).
    pub superalphas: bool,
    /// With SuperAlphas on: self (`Some(true)`: every selection keeps `own`) or non-self. Until
    /// you choose, no SuperAlpha mission starts.
    pub super_own: Option<bool>,
    /// Each mission it starts is filed under a research hypothesis it writes (a draft in
    /// Research), so its trials are counted and judged there.
    pub hypotheses: bool,
}

impl Default for AutopilotCharter {
    fn default() -> Self {
        Self {
            goal: "Distinct, submittable alphas in the pyramids this account covers least".into(),
            target_shortlisted: 5,
            max_sims: 1_000,
            sims_per_mission: 200,
            sims_per_day: 1_000,
            max_missions: 8,
            max_hours: 168.0,
            max_ai_tokens: 400_000,
            stop_after_dry_missions: 3,
            regions: Vec::new(),
            categories: Vec::new(),
            datasets: Vec::new(),
            fields: Vec::new(),
            dataset_groups: false,
            field_rules: crate::fieldrules::FieldRules::default(),
            data_strategies: Vec::new(),
            sources: None,
            structures: Vec::new(),
            use_ai: true,
            sweep: None,
            superalphas: false,
            super_own: None,
            hypotheses: true,
        }
    }
}

/// Neutralizations the agents try a survivor in, most specific first.
const SWEEP_LADDER: &[&str] = &["SUBINDUSTRY", "INDUSTRY", "SECTOR", "MARKET"];

/// The sweep the agents choose for a regular campaign: two other neutralizations from the ladder
/// and one other universe of the same region and delay, survivors only, and only what the account
/// is known to be offered (with a fetched catalog for a universe). Before access is known, none.
pub fn agents_sweep(store: &Store, spec: &CampaignSpec) -> pw_store::Result<SweepSpec> {
    if spec.kind != crate::spec::CampaignKind::Regular {
        return Ok(SweepSpec::default());
    }
    let s = &spec.scope;
    let Some(access) = store.access()?.into_iter().find(|a| {
        a.instrument_type.eq_ignore_ascii_case(&s.instrument_type)
            && a.region.eq_ignore_ascii_case(&s.region)
            && a.delay == s.delay
    }) else {
        return Ok(SweepSpec::default());
    };
    let neutralizations = SWEEP_LADDER
        .iter()
        .filter(|n| !n.eq_ignore_ascii_case(&spec.settings.neutralization))
        .filter(|n| access.neutralizations.iter().any(|o| o.eq_ignore_ascii_case(n)))
        .take(2)
        .map(|n| (*n).to_string())
        .collect();
    let mut universes = Vec::new();
    for u in &access.universes {
        if u.eq_ignore_ascii_case(&s.universe) {
            continue;
        }
        let key = pw_store::catalog::ScopeKey::new(&s.instrument_type, &s.region, s.delay, u);
        if store.scope_has_fields(&key)? {
            universes.push(u.clone());
            break;
        }
    }
    Ok(SweepSpec {
        universes,
        neutralizations,
        every: false,
    })
}

impl AutopilotCharter {
    pub fn from_value(v: &Value) -> std::result::Result<Self, serde_json::Error> {
        serde_json::from_value(v.clone())
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    /// Problems that make it unusable; empty when fine.
    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.goal.trim().is_empty() {
            p.push("the goal is empty".into());
        }
        if self.target_shortlisted == 0 {
            p.push("the target must be at least one shortlisted candidate".into());
        }
        if self.max_sims < 20 || self.sims_per_mission < 20 {
            p.push("budgets below 20 simulations cannot fund a mission".into());
        }
        if self.sims_per_mission > self.max_sims {
            p.push("a mission cannot have more simulations than the whole autopilot".into());
        }
        if self.max_missions == 0 || self.max_hours <= 0.0 || self.sims_per_day == 0 {
            p.push("missions, hours and simulations per day must be above zero".into());
        }
        if self.stop_after_dry_missions == 0 {
            p.push("stop after at least one mission without progress".into());
        }
        if let Some(m) = &self.sources
            && m.templates + m.grammar + m.mutation <= 0.0
        {
            p.push("the generator's source mix is empty".into());
        }
        if self.categories.len() > 6 {
            p.push("at most six data categories".into());
        }
        if self.use_ai && self.max_ai_tokens == 0 {
            p.push("AI is on but its token budget is 0: give it tokens, or turn AI off".into());
        }
        p
    }

    /// The strategies it may use.
    pub fn strategies(&self) -> Vec<DataStrategy> {
        if self.data_strategies.is_empty() {
            ALL_STRATEGIES.to_vec()
        } else {
            self.data_strategies.clone()
        }
    }
}

/// Kept in the task checkpoint, so a restart continues where it left off.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Checkpoint {
    reviewed: Vec<String>,
    dry: u32,
    round: u32,
}

/// One mission an autopilot started.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionBrief {
    pub id: String,
    pub title: String,
    pub intent: String,
    pub status: RunStatus,
    pub sims: i64,
    pub shortlisted: u64,
}

/// Where an autopilot stands.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutopilotStatus {
    pub autopilot: pw_store::crew::Autopilot,
    pub charter: AutopilotCharter,
    pub sims_used: i64,
    pub shortlisted: u64,
    pub missions: Vec<MissionBrief>,
    pub running_missions: usize,
    pub task: Option<pw_store::tasks::Task>,
}

fn shortlisted_in(store: &Store, mission_id: &str) -> pw_store::Result<(i64, u64)> {
    let mut sims = 0;
    let mut short = 0;
    for c in store.campaigns(Some(mission_id), false)? {
        sims += c.sims_used;
        let f = store.funnel(&c.id)?;
        short += [Stage::Shortlisted, Stage::Described, Stage::Submitted]
            .iter()
            .map(|s| f.get(s.as_str()).copied().unwrap_or(0) as u64)
            .sum::<u64>();
    }
    Ok((sims, short))
}

/// An autopilot, its charter and its missions' tallies.
pub fn status(store: &Store, id: &str) -> pw_store::Result<AutopilotStatus> {
    let autopilot = store.autopilot(id)?;
    let charter = AutopilotCharter::from_value(&autopilot.charter).unwrap_or_default();
    let mut missions = Vec::new();
    for m in store.autopilot_missions(id)? {
        let mission = store.mission(&m)?;
        let (sims, shortlisted) = shortlisted_in(store, &m)?;
        missions.push(MissionBrief {
            title: mission
                .plan
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("Mission")
                .to_string(),
            intent: mission.intent,
            status: mission.status,
            id: m,
            sims,
            shortlisted,
        });
    }
    let task = autopilot.task_id.as_deref().and_then(|t| store.task(t).ok());
    Ok(AutopilotStatus {
        sims_used: missions.iter().map(|m| m.sims).sum(),
        shortlisted: missions.iter().map(|m| m.shortlisted).sum(),
        running_missions: missions
            .iter()
            .filter(|m| {
                matches!(
                    m.status,
                    RunStatus::Running | RunStatus::Paused | RunStatus::Draft
                )
            })
            .count(),
        missions,
        charter,
        autopilot,
        task,
    })
}

/// Pauses an autopilot and the missions it is running.
pub fn pause_autopilot_in(store: &Store, id: &str) -> Result<()> {
    let a = store.autopilot(id)?;
    if let Some(t) = &a.task_id
        && store
            .task(t)
            .is_ok_and(|t| !t.state.is_final() && t.state != TaskState::Paused)
    {
        store.pause_task(t)?;
    }
    for m in store.autopilot_missions(id)? {
        for c in store.campaigns(Some(&m), false)? {
            if c.status == RunStatus::Running {
                crate::engine::pause_campaign_in(store, &c.id, "you")?;
            }
        }
        if store.mission(&m)?.status == RunStatus::Running {
            store.set_mission_status(&m, RunStatus::Paused, None)?;
        }
    }
    store.set_autopilot_status(id, RunStatus::Paused, None)?;
    Ok(())
}

/// Stops an autopilot for good, and the missions it is running (their unsent simulations are
/// cancelled, never charged).
pub fn stop_autopilot_in(store: &Store, id: &str, reason: &str) -> Result<()> {
    let a = store.autopilot(id)?;
    if let Some(t) = &a.task_id {
        let _ = store.cancel_task(t);
    }
    for m in store.autopilot_missions(id)? {
        for c in store.campaigns(Some(&m), false)? {
            if matches!(
                c.status,
                RunStatus::Running | RunStatus::Paused | RunStatus::Draft
            ) {
                crate::engine::stop_campaign_in(store, &c.id, reason)?;
            }
        }
        if matches!(
            store.mission(&m)?.status,
            RunStatus::Running | RunStatus::Paused | RunStatus::Draft
        ) {
            store.set_mission_status(&m, RunStatus::Stopped, None)?;
        }
    }
    store.set_autopilot_status(id, RunStatus::Stopped, Some(reason))?;
    let _ = store.post_message(&pw_store::crew::NewMessage {
        thread: id.into(),
        from_role: "you".into(),
        to_role: "all".into(),
        kind: "stop".into(),
        body: format!("Stopped: {reason}"),
        ..Default::default()
    });
    Ok(())
}

/// The next mission, as decided by the coordinator or the rules.
#[derive(Debug, Clone, PartialEq)]
pub struct NextStep {
    pub intent: String,
    pub data: DataStrategy,
    pub sources: Option<SourceMix>,
    pub sims: u64,
    pub reason: String,
    pub by: String,
}

/// The rules' next step: the next allowed region in turn (the least-covered pyramids when any
/// region will do), the next data strategy in turn, and the charter's categories.
pub fn rules_step(charter: &AutopilotCharter, round: u32, sims: u64) -> NextStep {
    let strategies = charter.strategies();
    let data = strategies[round as usize % strategies.len()];
    let mut words = Vec::new();
    if !charter.regions.is_empty() {
        words.push(charter.regions[round as usize % charter.regions.len()].clone());
    }
    words.extend(charter.categories.iter().cloned());
    let intent = words.join(" ");
    NextStep {
        reason: format!(
            "Round {}: {}, data chosen by {}.",
            round + 1,
            if intent.is_empty() {
                "the least-covered pyramids".to_string()
            } else {
                intent.clone()
            },
            data.label()
        ),
        intent,
        data,
        sources: charter.sources.clone(),
        sims,
        by: "rules".into(),
    }
}

/// Checks the coordinator's answer against the charter: `Ok(None)` means it decided to stop.
pub fn check_step(
    v: &Value,
    charter: &AutopilotCharter,
    sims_left: u64,
) -> std::result::Result<Option<NextStep>, String> {
    let reason = v
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    match v.get("action").and_then(Value::as_str) {
        Some("stop") => return Ok(None),
        Some("mission") => {}
        other => return Err(format!("unknown action {other:?}")),
    }
    let data: DataStrategy = v
        .get("dataStrategy")
        .and_then(|d| serde_json::from_value(d.clone()).ok())
        .ok_or("no data strategy")?;
    if !charter.strategies().contains(&data) {
        return Err(format!(
            "{} is not a data strategy this autopilot may use",
            data.label()
        ));
    }
    let share = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(-1.0);
    let (t, g, m) = (share("templates"), share("grammar"), share("mutation"));
    // The charter's sources, when set, are a boundary; otherwise the coordinator's mix is used.
    let sources = match &charter.sources {
        Some(fixed) => Some(fixed.clone()),
        None if t >= 0.0 && g >= 0.0 && m >= 0.0 && t + g + m > 0.0 => Some(SourceMix {
            templates: t,
            grammar: g,
            mutation: m,
        }),
        None => None,
    };
    let sims = v
        .get("sims")
        .and_then(Value::as_u64)
        .unwrap_or(charter.sims_per_mission)
        .clamp(20, charter.sims_per_mission.min(sims_left).max(20));
    let intent = v
        .get("intent")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .chars()
        .take(400)
        .collect::<String>();
    // SuperAlphas only when you asked for them, as self or non-self as you chose.
    let mut intent = intent;
    if crate::recommend::wants_superalphas(&intent) {
        match charter.super_own.filter(|_| charter.superalphas) {
            None => return Err("SuperAlphas were not asked for in this charter".into()),
            Some(own) if crate::recommend::own_from_intent(&intent) != Some(own) => {
                intent = format!("{} {intent}", if own { "self" } else { "non-self" });
            }
            Some(_) => {}
        }
    }
    // A region the charter does not allow is out of bounds, whatever the reason.
    let asked = crate::recommend::parse_intent(&intent);
    if !charter.regions.is_empty()
        && asked
            .regions
            .iter()
            .any(|r| !charter.regions.iter().any(|c| c.eq_ignore_ascii_case(r)))
    {
        return Err(format!("{intent:?} asks for a region outside the charter"));
    }
    Ok(Some(NextStep {
        intent,
        data,
        sources,
        sims,
        reason,
        by: "principal".into(),
    }))
}

/// Fits a plan to the charter and the step: allowed regions and categories, the step's data
/// strategy and sources, the charter's structures, and the step's simulations split between
/// campaigns. `Err` says why nothing fits.
/// The allowed region where a SuperAlpha mission is worth a turn: the one with the most live
/// regular alphas, if it has at least [`crate::superalpha::MIN_COMPONENTS`].
pub fn superalpha_region(
    store: &Store,
    charter: &AutopilotCharter,
) -> pw_store::Result<Option<(String, u32)>> {
    let live = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("REGULAR".into()),
        status: Some("ACTIVE".into()),
        limit: Some(100_000),
        ..pw_store::alphas::AlphaFilter::default()
    })?;
    let mut by: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    for a in &live {
        if let Some(r) = &a.region
            && (charter.regions.is_empty() || charter.regions.iter().any(|x| x.eq_ignore_ascii_case(r)))
        {
            *by.entry(r.clone()).or_default() += 1;
        }
    }
    Ok(by
        .into_iter()
        .filter(|(_, n)| *n >= crate::superalpha::MIN_COMPONENTS)
        .max_by_key(|(_, n)| *n))
}

/// The research hypothesis the autopilot writes for a mission it starts: a draft in Research, so
/// the mission's trials are counted and judged against it. Who is on the other side is left for
/// you to write before sealing.
pub fn mission_hypothesis(plan: &MissionPlan, step: &NextStep) -> pw_store::ledger::HypothesisDraft {
    let mut scope: Vec<String> = plan
        .campaigns
        .iter()
        .map(|c| format!("{}·{}", c.spec.scope.region, c.spec.scope.delay))
        .collect();
    scope.dedup();
    let mut categories: Vec<String> = plan
        .campaigns
        .iter()
        .flat_map(|c| c.spec.categories.clone())
        .collect();
    categories.sort();
    categories.dedup();
    let mechanism = if plan.rationale.is_empty() {
        step.reason.clone()
    } else {
        plan.rationale
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    pw_store::ledger::HypothesisDraft {
        title: format!("Autopilot: {}", plan.title).chars().take(120).collect(),
        idea: plan.summary.clone(),
        mechanism,
        counterparty: String::new(),
        data_rationale: if categories.is_empty() {
            "The least-covered pyramids this quarter, data chosen by the campaign's strategy.".into()
        } else {
            format!("Data from {}.", categories.join(", "))
        },
        scope,
        kill_criteria: format!(
            "Drop it if no candidate reaches the shortlist within {} simulations.",
            plan.estimated_sims
        ),
        budget_sims: u32::try_from(plan.estimated_sims).ok(),
        ..pw_store::ledger::HypothesisDraft::default()
    }
}

pub fn constrain(
    plan: &mut MissionPlan,
    charter: &AutopilotCharter,
    step: &NextStep,
) -> std::result::Result<(), String> {
    let before = plan.campaigns.len();
    // SuperAlpha campaigns only when you asked for them, self or non-self as you chose.
    let supers = charter.super_own.filter(|_| charter.superalphas);
    plan.campaigns
        .retain(|c| supers.is_some() || c.spec.kind != crate::spec::CampaignKind::SuperAlpha);
    for c in &mut plan.campaigns {
        if c.spec.kind == crate::spec::CampaignKind::SuperAlpha {
            c.spec.superalpha.own = supers;
        }
    }
    plan.campaigns.retain(|c| {
        charter.regions.is_empty()
            || charter
                .regions
                .iter()
                .any(|r| r.eq_ignore_ascii_case(&c.spec.scope.region))
    });
    if plan.campaigns.is_empty() {
        return Err(if before == 0 {
            "the plan has no campaign".into()
        } else {
            "every campaign was outside the allowed regions".into()
        });
    }
    let n = plan.campaigns.len() as u64;
    for c in &mut plan.campaigns {
        if !charter.categories.is_empty() {
            let kept: Vec<String> = c
                .spec
                .categories
                .iter()
                .filter(|k| charter.categories.iter().any(|c| c.eq_ignore_ascii_case(k)))
                .cloned()
                .collect();
            c.spec.categories = if kept.is_empty() {
                charter.categories.iter().take(2).cloned().collect()
            } else {
                kept
            };
        }
        if !charter.datasets.is_empty() {
            c.spec.datasets = charter.datasets.clone();
        }
        if !charter.fields.is_empty() {
            c.spec.fields = charter.fields.clone();
        }
        c.spec.generator.dataset_groups = charter.dataset_groups;
        if !charter.field_rules.is_empty() {
            c.spec.field_rules = charter.field_rules.clone();
        }
        if !charter.structures.is_empty() {
            c.spec.structures = charter.structures.clone();
        }
        c.spec.generator.data = step.data;
        if let Some(m) = &step.sources {
            c.spec.generator.sources = m.clone();
        }
        // AI on: every campaign's Engineer drafts too, with a share of the charter's tokens.
        c.spec.use_ai = charter.use_ai;
        if charter.use_ai {
            c.spec.generator.ai_drafts = c.spec.generator.ai_drafts.max(crate::spec::AI_DRAFTS_DEFAULT);
        }
        c.spec.budget.sims = (step.sims / n).max(10);
        c.spec.budget.sims_per_day = c.spec.budget.sims_per_day.min(charter.sims_per_day).max(1);
        c.spec.budget.ai_tokens = if charter.use_ai {
            let share = (charter.max_ai_tokens / u64::from(charter.max_missions.max(1))).max(1);
            match c.spec.budget.ai_tokens {
                0 => share,
                t => t.min(charter.max_ai_tokens),
            }
        } else {
            0
        };
        c.spec.budget.wall_hours = c.spec.budget.wall_hours.min(charter.max_hours);
    }
    plan.rationale.insert(0, step.reason.clone());
    plan.retotal();
    Ok(())
}

impl Engine {
    /// Creates an autopilot (as a draft) after checking its charter.
    pub fn create_autopilot(&self, name: &str, charter: &AutopilotCharter) -> Result<String> {
        let problems = charter.problems();
        if !problems.is_empty() {
            return Err(EngineError::Invalid(problems.join("; ")));
        }
        Ok(self.store.create_autopilot(name, &charter.to_value())?)
    }

    /// Changes an autopilot's name or charter (it applies from its next step).
    pub fn edit_autopilot(&self, id: &str, name: &str, charter: &AutopilotCharter) -> Result<()> {
        let problems = charter.problems();
        if !problems.is_empty() {
            return Err(EngineError::Invalid(problems.join("; ")));
        }
        Ok(self.store.update_autopilot(id, name, &charter.to_value())?)
    }

    /// Starts (or restarts) an autopilot's task. Returns the task id.
    pub fn start_autopilot(&self, id: &str) -> Result<String> {
        let a = self.store.autopilot(id)?;
        let charter =
            AutopilotCharter::from_value(&a.charter).map_err(|e| EngineError::Invalid(e.to_string()))?;
        let problems = charter.problems();
        if !problems.is_empty() {
            return Err(EngineError::Invalid(problems.join("; ")));
        }
        // AI on means AI: never a quiet fall back to the rules for want of a provider.
        if charter.use_ai && self.crew.name() == "rules" {
            return Err(EngineError::Invalid(
                "AI is on for this autopilot, but no AI provider is connected: connect one in Settings → AI & crew, or turn AI off (the rules then plan, and every run drafts new, checked expressions)".into(),
            ));
        }
        if let Some(t) = a.task_id.as_deref().and_then(|t| self.store.task(t).ok())
            && !t.state.is_final()
        {
            if t.state == TaskState::Paused {
                self.resume_autopilot(id)?;
            }
            return Ok(t.id);
        }
        let task = self.store.create_task(&NewTask {
            kind: AUTOPILOT_TASK.into(),
            title: format!("Autopilot: {}", a.name),
            params: json!({ "autopilot": id }),
            priority: 0,
            parent_id: None,
            subject_id: Some(id.into()),
            not_before: 0,
        })?;
        self.store.set_autopilot_task(id, &task)?;
        self.store.set_autopilot_status(id, RunStatus::Running, None)?;
        self.post(
            id,
            "you",
            "principal",
            "brief",
            format!(
                "Goal: {}. Stop at {} shortlisted, {} simulations, {} missions or {} h; {} missions in a row without progress end it.{}{}",
                charter.goal,
                charter.target_shortlisted,
                charter.max_sims,
                charter.max_missions,
                charter.max_hours,
                charter.stop_after_dry_missions,
                if charter.regions.is_empty() {
                    String::new()
                } else {
                    format!(" Regions: {}.", charter.regions.join(", "))
                },
                if charter.categories.is_empty() {
                    String::new()
                } else {
                    format!(" Data: {}.", charter.categories.join(", "))
                }
            ),
            charter.to_value(),
        );
        Ok(task)
    }

    pub fn pause_autopilot(&self, id: &str) -> Result<()> {
        pause_autopilot_in(&self.store, id)
    }

    pub fn resume_autopilot(&self, id: &str) -> Result<()> {
        let a = self.store.autopilot(id)?;
        if let Some(t) = &a.task_id
            && self.store.task(t).is_ok_and(|t| t.state == TaskState::Paused)
        {
            self.store.resume_task(t)?;
        }
        for m in self.store.autopilot_missions(id)? {
            if self.store.mission(&m)?.status == RunStatus::Paused {
                self.resume_mission(&m)?;
            }
        }
        self.store.set_autopilot_status(id, RunStatus::Running, None)?;
        Ok(())
    }

    pub fn stop_autopilot(&self, id: &str, reason: &str) -> Result<()> {
        stop_autopilot_in(&self.store, id, reason)
    }

    /// Runs one autopilot step for a claimed task.
    pub(crate) async fn run_autopilot_task(&self, task_id: &str, id: &str) -> RunOutcome {
        match self.autopilot_step(task_id, id).await {
            Ok(o) => o,
            Err(EngineError::Session(pw_session::SessionError::Locked(_))) => {
                let _ = self.store.wait_task(task_id, &self.owner, "signIn", i64::MAX);
                RunOutcome::Waiting("signIn".into())
            }
            Err(e) => {
                let msg = e.to_string();
                let _ = self.store.fail_task(task_id, &self.owner, &msg, None);
                let _ = self.store.set_autopilot_status(id, RunStatus::Failed, Some(&msg));
                self.post(
                    id,
                    "principal",
                    "you",
                    "stop",
                    format!("Failed: {msg}"),
                    Value::Null,
                );
                RunOutcome::Failed(msg)
            }
        }
    }

    fn end_autopilot(&self, task_id: &str, id: &str, reason: &str) -> Result<RunOutcome> {
        self.store
            .set_autopilot_status(id, RunStatus::Completed, Some(reason))?;
        self.store.finish_task(task_id, &self.owner, reason)?;
        self.post(
            id,
            "principal",
            "you",
            "stop",
            format!("Finished: {reason}"),
            Value::Null,
        );
        Ok(RunOutcome::Completed(reason.into()))
    }

    /// When you let the agents tune concurrency (Settings → Simulation): before a mission, lower
    /// the setting to what BRAIN had room for after it refused sends, or raise it one step after an
    /// hour without a refusal (never above BRAIN's 8). Every change is posted to the thread.
    fn tune_concurrency(&self, id: &str) -> Result<()> {
        let c = self.store.concurrency()?;
        if !c.agents_tune {
            return Ok(());
        }
        let quiet = self
            .store
            .last_concurrency_refusal()?
            .is_none_or(|at| now_ms() - at > 3_600_000);
        let next = if c.effective < c.limit {
            c.effective
        } else if quiet && c.limit < pw_store::queue::CONCURRENCY_MAX {
            c.limit + 1
        } else {
            return Ok(());
        };
        self.store
            .set_concurrency(&pw_store::queue::ConcurrencySettings {
                limit: next,
                super_limit: c.super_limit.min(next),
                agnostic_limit: c.agnostic_limit.min(next),
                lanes: c.lanes,
                agents_tune: true,
                batch_size: None,
                notice_sharpe: None,
            })?;
        self.post(
            id,
            "principal",
            "all",
            "decision",
            if next < c.limit {
                format!("BRAIN's slots were full (the website shares them): {next} requests at once from now on, down from {}.", c.limit)
            } else {
                format!("No refusals for an hour: {next} requests at once from now on, up from {}.", c.limit)
            },
            json!({ "concurrency": next }),
        );
        Ok(())
    }

    async fn autopilot_step(&self, task_id: &str, id: &str) -> Result<RunOutcome> {
        let a = self.store.autopilot(id)?;
        if a.status != RunStatus::Running {
            self.store.set_autopilot_status(id, RunStatus::Running, None)?;
        }
        let charter = AutopilotCharter::from_value(&a.charter)
            .map_err(|e| EngineError::Invalid(format!("charter: {e}")))?;
        let task = self.store.task(task_id)?;
        let mut cp: Checkpoint = serde_json::from_value(task.checkpoint.clone()).unwrap_or_default();
        let st = status(&self.store, id)?;
        let progress = Progress {
            done: st.sims_used.max(0) as u64,
            total: Some(charter.max_sims),
            message: format!(
                "{} of {} shortlisted · {} simulations · {} mission(s)",
                st.shortlisted,
                charter.target_shortlisted,
                st.sims_used,
                st.missions.len()
            ),
        };
        if self
            .store
            .heartbeat_task(task_id, &self.owner, LEASE_MS, Some(&progress), None)
            .is_err()
        {
            return Ok(RunOutcome::Interrupted);
        }

        // Review missions that have finished since the last look.
        for m in &st.missions {
            let finished = matches!(
                m.status,
                RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
            );
            if !finished || cp.reviewed.contains(&m.id) {
                continue;
            }
            cp.dry = if m.shortlisted == 0 { cp.dry + 1 } else { 0 };
            cp.reviewed.push(m.id.clone());
            self.post(
                id,
                "principal",
                "strategist",
                "handoff",
                format!(
                    "{}: {} simulations, {} shortlisted ({}).",
                    m.title,
                    m.sims,
                    m.shortlisted,
                    if m.shortlisted == 0 {
                        format!("{} in a row without progress", cp.dry)
                    } else {
                        "progress".into()
                    }
                ),
                json!({ "mission": m.id }),
            );
        }
        let save = |cp: &Checkpoint| {
            self.store.heartbeat_task(
                task_id,
                &self.owner,
                LEASE_MS,
                None,
                Some(&serde_json::to_value(cp).unwrap_or_default()),
            )
        };
        save(&cp)?;

        // Stop rules, checked before anything new is started.
        let hours = a
            .started_at
            .map(|s| (now_ms() - s) as f64 / 3_600_000.0)
            .unwrap_or(0.0);
        let left = charter.max_sims.saturating_sub(st.sims_used.max(0) as u64);
        let reason = if st.shortlisted >= charter.target_shortlisted {
            Some(format!(
                "goal reached: {} shortlisted (target {})",
                st.shortlisted, charter.target_shortlisted
            ))
        } else if cp.dry >= charter.stop_after_dry_missions {
            Some(format!("{} missions in a row found nothing new", cp.dry))
        } else if hours >= charter.max_hours {
            Some(format!("the {} h limit is reached", charter.max_hours))
        } else {
            None
        };
        if let Some(r) = reason {
            if st.running_missions > 0 {
                for m in st.missions.iter().filter(|m| m.status == RunStatus::Running) {
                    self.stop_mission(&m.id)?;
                }
            }
            return self.end_autopilot(task_id, id, &r);
        }
        if st.running_missions > 0 {
            self.store
                .wait_task(task_id, &self.owner, "missions", now_ms() + LOOK_AGAIN_MS)?;
            return Ok(RunOutcome::Waiting("missions".into()));
        }
        if st.missions.len() as u32 >= charter.max_missions {
            return self.end_autopilot(
                task_id,
                id,
                &format!(
                    "all {} missions done ({} shortlisted)",
                    charter.max_missions, st.shortlisted
                ),
            );
        }
        if left < 20 {
            return self.end_autopilot(
                task_id,
                id,
                &format!("the simulation budget of {} is spent", charter.max_sims),
            );
        }

        self.tune_concurrency(id)?;

        // Decide the next mission: the coordinator within the charter, else the rules.
        let sims = charter.sims_per_mission.min(left);
        let fallback = rules_step(&charter, cp.round, sims);
        let tokens_used = self
            .store
            .ai_tokens_since(a.started_at.unwrap_or(0))
            .unwrap_or(0)
            .max(0) as u64;
        // AI on means AI: once its tokens are spent it stops, as it does when its simulations are.
        if charter.use_ai && tokens_used >= charter.max_ai_tokens {
            return self.end_autopilot(
                task_id,
                id,
                &format!("its AI token budget of {} is spent", charter.max_ai_tokens),
            );
        }
        let ai_allowed = charter.use_ai;
        let mut step = fallback.clone();
        if ai_allowed {
            let facts = self.autopilot_facts(&charter, &st, &cp, left)?;
            let answer = self.crew.next_step(&facts).await;
            if answer.is_none() {
                self.post(
                    id,
                    "system",
                    "principal",
                    "critique",
                    "The coordinator did not answer this step (its reason is in the decision record); the rules decided it.".to_string(),
                    json!({}),
                );
            }
            if let Some(answer) = answer {
                match check_step(&answer, &charter, left) {
                    Ok(Some(s)) => step = s,
                    Ok(None) => {
                        let why = answer
                            .get("reason")
                            .and_then(Value::as_str)
                            .unwrap_or("the coordinator stopped it")
                            .to_string();
                        self.flush_crew(id);
                        return self.end_autopilot(task_id, id, &why);
                    }
                    Err(e) => {
                        self.post(
                            id,
                            "system",
                            "principal",
                            "critique",
                            format!(
                                "Your decision was outside the charter ({e}); the rules decided instead."
                            ),
                            answer,
                        );
                    }
                }
            }
            self.flush_crew(id);
        }

        // Every third mission may combine your live alphas into SuperAlphas instead, only when you
        // asked for SuperAlphas and chose self or non-self.
        if step.by == "rules"
            && let Some(own) = charter.super_own.filter(|_| charter.superalphas)
            && cp.round % 3 == 2
            && let Some((region, n)) = superalpha_region(&self.store, &charter)?
        {
            step.intent = format!(
                "{} SuperAlphas from my alphas in {region}",
                if own { "self" } else { "non-self" }
            );
            step.reason = format!(
                "Round {}: SuperAlphas from your {n} live alphas in {region} (every third mission combines what you have).",
                cp.round + 1
            );
        }

        // Plan, fit the plan to the charter, start it.
        let (mut plan, planner) = if ai_allowed {
            self.crew.plan(&self.store, &step.intent).await?
        } else {
            crate::crew::Crew::plan(&crate::crew::RuleCrew, &self.store, &step.intent).await?
        };
        let thread_messages = self.crew.take_messages();
        if let Err(e) = constrain(&mut plan, &charter, &step) {
            // The recommender's plan for the same step, before giving up.
            let (mut again, _) =
                crate::crew::Crew::plan(&crate::crew::RuleCrew, &self.store, &step.intent).await?;
            if let Err(e2) = constrain(&mut again, &charter, &step) {
                return self.end_autopilot(task_id, id, &format!("no mission fits the charter ({e}; {e2})"));
            }
            plan = again;
        }
        // The charter's sweep, or the agents' choice for each campaign.
        for c in &mut plan.campaigns {
            c.spec.sweep = match &charter.sweep {
                Some(s) => s.clone(),
                None => agents_sweep(&self.store, &c.spec)?,
            };
        }
        // Filed under a hypothesis it writes, so the trials count in Research.
        if charter.hypotheses && plan.hypothesis_id.is_none() {
            let h = self.store.create_hypothesis(&mission_hypothesis(&plan, &step))?;
            plan.hypothesis_id = Some(h);
        }
        let mission = self.store.create_mission(
            &step.intent,
            if step.intent.is_empty() {
                "recommended"
            } else {
                "asked"
            },
            &plan.to_value(),
            &planner,
        )?;
        self.store.attach_mission(id, &mission)?;
        self.store.journal(
            None,
            Some(&mission),
            "plan",
            &planner,
            &plan.summary,
            &json!({ "rationale": plan.rationale, "autopilot": id, "decisions": self.crew.take_decisions() }),
        )?;
        for mut m in thread_messages {
            m.thread = mission.clone();
            let _ = self.store.post_message(&m);
        }
        self.post(
            id,
            "principal",
            "strategist",
            "brief",
            format!(
                "Mission {}: {} · data by {} · {} simulations. {}",
                st.missions.len() + 1,
                if step.intent.is_empty() {
                    "recommend the least-covered pyramids".to_string()
                } else {
                    step.intent.clone()
                },
                step.data.label(),
                step.sims,
                step.reason
            ),
            json!({ "mission": mission, "decidedBy": step.by }),
        );
        self.start_mission(&mission)?;
        cp.round += 1;
        save(&cp)?;
        self.store
            .wait_task(task_id, &self.owner, "missions", now_ms() + LOOK_AGAIN_MS)?;
        Ok(RunOutcome::Waiting("missions".into()))
    }

    /// What the coordinator sees: the charter, the budget, every mission so far and what it found,
    /// the least-covered pyramids and verified lessons.
    fn autopilot_facts(
        &self,
        charter: &AutopilotCharter,
        st: &AutopilotStatus,
        cp: &Checkpoint,
        left: u64,
    ) -> Result<Value> {
        let mut cover: Vec<((String, i64, String), usize)> =
            crate::recommend::coverage(&self.store)?.into_iter().collect();
        cover.sort_by_key(|(_, n)| *n);
        let lessons: Vec<String> = self
            .store
            .lessons(Some("verified"))?
            .into_iter()
            .take(10)
            .map(|l| l.statement)
            .collect();
        let missions: Vec<Value> = st
            .missions
            .iter()
            .map(|m| {
                let plan = self.store.mission(&m.id).map(|x| x.plan).unwrap_or_default();
                json!({
                    "request": m.intent, "title": m.title, "simulations": m.sims, "shortlisted": m.shortlisted,
                    "dataStrategies": plan.pointer("/campaigns").and_then(Value::as_array).map(|cs| cs.iter()
                        .filter_map(|c| c.pointer("/spec/generator/data").cloned()).collect::<Vec<_>>()),
                    "regions": plan.pointer("/campaigns").and_then(Value::as_array).map(|cs| cs.iter()
                        .filter_map(|c| c.pointer("/spec/scope/region").cloned()).collect::<Vec<_>>()),
                })
            })
            .collect();
        Ok(json!({
            "goal": charter.goal,
            "targetShortlisted": charter.target_shortlisted,
            "shortlisted": st.shortlisted,
            "simulationsUsed": st.sims_used,
            "simulationsLeft": left,
            "simulationsPerMission": charter.sims_per_mission,
            "missionsLeft": charter.max_missions.saturating_sub(st.missions.len() as u32),
            "missionsWithoutProgress": cp.dry,
            "stopAfterMissionsWithoutProgress": charter.stop_after_dry_missions,
            "missions": missions,
            "allowed": {
                "regions": charter.regions, "categories": charter.categories,
                "dataStrategies": charter.strategies(),
                "sources": charter.sources,
            },
            "superalphas": match charter.super_own.filter(|_| charter.superalphas) {
                Some(own) => superalpha_region(&self.store, charter)?.map(|(r, n)| json!({"region": r, "liveAlphas": n, "ask": format!("{} SuperAlphas from my alphas in {r}", if own { "self" } else { "non-self" })})),
                None => None,
            },
            "leastCovered": cover.iter().take(15).map(|((r, d, c), n)| json!({"region": r, "delay": d, "category": c, "submitted": n})).collect::<Vec<_>>(),
            "lessons": lessons,
        }))
    }

    /// Runs an autopilot and everything it starts until it ends or `stop` turns true (for the
    /// command line; the desktop app's runner does the same in the background).
    pub async fn run_autopilot(&self, id: &str, stop: &std::sync::atomic::AtomicBool) -> Result<RunStatus> {
        loop {
            self.run_queued(stop).await?;
            let a = self.store.autopilot(id)?;
            if !matches!(a.status, RunStatus::Running | RunStatus::Draft)
                || stop.load(std::sync::atomic::Ordering::Relaxed)
            {
                return Ok(a.status);
            }
            let wait = self
                .store
                .next_task_wakeup()?
                .map(|at| (at - now_ms()).clamp(50, 5_000))
                .unwrap_or(1_000);
            tokio::time::sleep(std::time::Duration::from_millis(wait as u64)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mission_hypothesis_says_what_it_tries_and_when_to_drop_it() {
        let mut plan = MissionPlan {
            title: "USA analyst".into(),
            summary: "Single-field analyst signals in USA".into(),
            rationale: vec!["Analyst revisions are under-covered this quarter.".into()],
            estimated_sims: 120,
            ..MissionPlan::default()
        };
        let mut spec = CampaignSpec::default();
        spec.scope.region = "USA".into();
        spec.categories = vec!["analyst".into()];
        plan.campaigns.push(crate::spec::PlannedCampaign {
            name: "a".into(),
            objective: "o".into(),
            why: String::new(),
            spec,
        });
        let step = rules_step(&AutopilotCharter::default(), 0, 120);
        let h = mission_hypothesis(&plan, &step);
        assert_eq!(h.title, "Autopilot: USA analyst");
        assert_eq!(h.scope, vec!["USA·1".to_string()]);
        assert!(h.mechanism.contains("under-covered") && h.data_rationale.contains("analyst"));
        assert_eq!(h.budget_sims, Some(120));
        assert!(h.kill_criteria.contains("120 simulations"));
        // The expected sign is yours to decide before sealing.
        assert_eq!(h.missing_for_seal(), vec!["expected sign"]);
    }

    #[test]
    fn the_agents_sweep_only_what_the_account_is_offered() {
        let store = Store::open_in_memory().unwrap();
        let mut spec = CampaignSpec::default();
        spec.scope = crate::spec::ScopeSpec {
            instrument_type: "EQUITY".into(),
            region: "USA".into(),
            delay: 1,
            universe: "TOP3000".into(),
        };
        spec.settings.neutralization = "INDUSTRY".into();
        // Before access is known, nothing is swept.
        assert!(agents_sweep(&store, &spec).unwrap().is_empty());
        let schema = pw_brain::SettingsSchema::from_options(&serde_json::json!({"actions": {"POST": {"settings": {"children": {
            "instrumentType": {"choices": [{"value": "EQUITY"}]},
            "region": {"choices": {"instrumentType": {"EQUITY": [{"value": "USA"}]}}},
            "delay": {"choices": {"instrumentType": {"EQUITY": {"region": {"USA": [{"value": 1}]}}}}},
            "universe": {"choices": {"instrumentType": {"EQUITY": {"region": {"USA": [{"value": "TOP3000"}, {"value": "TOP500"}, {"value": "TOP1000"}]}}}}},
            "neutralization": {"choices": {"instrumentType": {"EQUITY": {"region": {"USA": [{"value": "NONE"}, {"value": "MARKET"}, {"value": "INDUSTRY"}, {"value": "SUBINDUSTRY"}]}}}}}
        }}}}}))
        .unwrap();
        store.save_settings_schema(&schema).unwrap();
        // No other universe has a catalog yet: neutralizations only, from the ladder, offered ones.
        let s = agents_sweep(&store, &spec).unwrap();
        assert_eq!(
            s.neutralizations,
            vec!["SUBINDUSTRY".to_string(), "MARKET".to_string()]
        );
        assert!(s.universes.is_empty() && !s.every);
        // TOP1000's catalog arrives: it is swept too (TOP500's is still missing).
        let key = pw_store::catalog::ScopeKey::new("EQUITY", "USA", 1, "TOP1000");
        let f = pw_store::catalog::FieldRow::from_brain(
            &serde_json::json!({"id": "close", "dataset": {"id": "pv1"}, "type": "MATRIX"}),
        )
        .unwrap();
        store.upsert_fields(&key, &[f]).unwrap();
        assert_eq!(
            agents_sweep(&store, &spec).unwrap().universes,
            vec!["TOP1000".to_string()]
        );
        // A SuperAlpha campaign is not swept this way.
        spec.kind = crate::spec::CampaignKind::SuperAlpha;
        assert!(agents_sweep(&store, &spec).unwrap().is_empty());
    }

    #[test]
    fn charters_validate_and_steps_stay_in_bounds() {
        assert!(AutopilotCharter::default().problems().is_empty());
        let bad = AutopilotCharter {
            sims_per_mission: 5_000,
            max_sims: 100,
            ..AutopilotCharter::default()
        };
        assert_eq!(bad.problems().len(), 1);

        let charter = AutopilotCharter {
            regions: vec!["EUR".into(), "ASI".into()],
            data_strategies: vec![DataStrategy::ValueScore, DataStrategy::LeastCrowded],
            ..AutopilotCharter::default()
        };
        let a = rules_step(&charter, 0, 200);
        let b = rules_step(&charter, 1, 200);
        assert_eq!((a.intent.as_str(), a.data), ("EUR", DataStrategy::ValueScore));
        assert_eq!((b.intent.as_str(), b.data), ("ASI", DataStrategy::LeastCrowded));

        let ok = json!({"action": "mission", "intent": "EUR analyst revisions", "dataStrategy": "leastCrowded",
                        "templates": 0.5, "grammar": 0.5, "mutation": 0.0, "sims": 9_999, "reason": "EUR has 0 alphas"});
        let step = check_step(&ok, &charter, 150).unwrap().unwrap();
        assert_eq!(step.sims, 150, "never more than is left");
        assert_eq!(step.sources.unwrap().grammar, 0.5);
        let outside = json!({"action": "mission", "intent": "USA momentum", "dataStrategy": "leastCrowded",
                             "templates": 1.0, "grammar": 0.0, "mutation": 0.0, "sims": 100, "reason": "x"});
        assert!(
            check_step(&outside, &charter, 500).is_err(),
            "a region outside the charter"
        );
        let wrong_method = json!({"action": "mission", "intent": "EUR", "dataStrategy": "coverage",
                                  "templates": 1.0, "grammar": 0.0, "mutation": 0.0, "sims": 100, "reason": "x"});
        assert!(check_step(&wrong_method, &charter, 500).is_err());
        let stop = json!({"action": "stop", "reason": "done"});
        assert_eq!(check_step(&stop, &charter, 500), Ok(None));
    }
}
