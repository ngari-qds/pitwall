//! Pitwall's research agents. A research run goes from a topic (or a gap in your coverage) to
//! simulated, judged alphas and a written report, one agent after another:
//!
//! - **Scout** (the Librarian's seat): searches papers (arXiv, Semantic Scholar) and, where the
//!   provider can, the web; reads pages, rendering those that need a browser; keeps the sources
//!   that state a mechanism, each with a passage from it. Pitwall reads every kept source itself:
//!   one it cannot open is dropped, and a passage not found on the page is not kept.
//! - **Strategist**: turns the sources into at most three hypotheses this scope's data can test,
//!   each pre-registered (sealed, with its kill criteria and a share of the run's budget) before
//!   any simulation.
//! - **Engineer**: drafts expressions for each hypothesis, checking them with the pre-flight;
//!   Pitwall moves each to a form that suits its data (see [`crate::profiles`]) and queues them
//!   within the run's budget, filed under their hypothesis.
//! - **Analyst**: waits for the simulations, judges them against each hypothesis' kill criteria,
//!   and sends the Engineer back with feedback while rounds and budget remain.
//! - **Scribe**: writes the report; Pitwall adds the sources and every result.
//!
//! Each step is a task (`agent.<stage>`) in the task engine, so a run survives restarts and each
//! agent can run as its own process ([`run_worker`]): the desktop app starts one per agent, and
//! `pitwall agent run` does the same from a terminal. The simulations themselves run in the app's
//! queue, like any other. Agents never submit: the report says what to review, and you decide.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use pw_ai::ToolSpec;
use pw_ai::agent::ToolHost;
use pw_ai::schema::object;
use pw_brain::{Settings, SimulationKind};
use pw_fx::MemoryCatalog;
use pw_store::Store;
use pw_store::agents::{ResearchRun, ResearchSource, ResearchTrial};
use pw_store::ledger::{Horizon, HypothesisDraft, HypothesisStatus, Origin, TrialKind};
use pw_store::tasks::{NewTask, TaskFilter, TaskState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::crew::Crew;
use crate::generator::Pool;
use crate::prompts::CrewRole;
use crate::race::{Duplicate, ManualRequest, TrialLink};
use crate::spec::ScopeSpec;
use crate::web::{Web, clip};

/// How long a step holds its task between heartbeats.
const LEASE_MS: i64 = 120_000;
/// How often the Analyst looks at the run's simulations while they run, by default.
const WAIT_MS: i64 = 60_000;
/// How long the Analyst waits for simulations before judging those that finished.
const MAX_WAIT_MS: i64 = 12 * 3_600_000;
const MAX_HYPOTHESES: usize = 3;
const MAX_SOURCES: usize = 8;

/// The agents of a research run, in the order they work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    Scout,
    Strategist,
    Engineer,
    Analyst,
    Scribe,
}

impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::Scout,
        Stage::Strategist,
        Stage::Engineer,
        Stage::Analyst,
        Stage::Scribe,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Stage::Scout => "scout",
            Stage::Strategist => "strategist",
            Stage::Engineer => "engineer",
            Stage::Analyst => "analyst",
            Stage::Scribe => "scribe",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Stage::Scout => "Scout",
            Stage::Strategist => "Strategist",
            Stage::Engineer => "Engineer",
            Stage::Analyst => "Analyst",
            Stage::Scribe => "Scribe",
        }
    }

    pub fn parse(s: &str) -> Option<Stage> {
        Stage::ALL
            .into_iter()
            .find(|x| x.as_str() == s.trim().to_ascii_lowercase())
    }

    /// The task kind its steps run as.
    pub fn kind(self) -> &'static str {
        match self {
            Stage::Scout => "agent.scout",
            Stage::Strategist => "agent.strategist",
            Stage::Engineer => "agent.engineer",
            Stage::Analyst => "agent.analyst",
            Stage::Scribe => "agent.scribe",
        }
    }

    pub fn from_kind(kind: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.kind() == kind)
    }

    /// The crew seat whose provider and model it uses (Settings → AI & crew).
    pub fn seat(self) -> CrewRole {
        match self {
            Stage::Scout => CrewRole::Librarian,
            Stage::Strategist => CrewRole::Strategist,
            Stage::Engineer => CrewRole::Engineer,
            Stage::Analyst => CrewRole::Analyst,
            Stage::Scribe => CrewRole::Scribe,
        }
    }

    fn tools(self) -> &'static [&'static str] {
        match self {
            Stage::Scout => &["search_papers", "fetch_page", "browse_page"],
            Stage::Strategist => &["search_fields", "field_profiles", "fetch_page"],
            Stage::Engineer => &["search_fields", "field_profiles", "check_expression"],
            Stage::Analyst => &["check_expression", "search_fields", "field_profiles"],
            Stage::Scribe => &[],
        }
    }

    /// Tool rounds and tokens (input and output, every round) for one step.
    fn allowance(self) -> (u32, u64) {
        match self {
            Stage::Scout => (8, 150_000),
            Stage::Strategist => (6, 120_000),
            Stage::Engineer => (12, 200_000),
            Stage::Analyst => (6, 120_000),
            Stage::Scribe => (0, 60_000),
        }
    }

    fn system(self) -> &'static str {
        match self {
            Stage::Scout => SCOUT,
            Stage::Strategist => STRATEGIST,
            Stage::Engineer => ENGINEER,
            Stage::Analyst => ANALYST,
            Stage::Scribe => SCRIBE,
        }
    }
}

pub const TASK_KINDS: [&str; 5] = [
    "agent.scout",
    "agent.strategist",
    "agent.engineer",
    "agent.analyst",
    "agent.scribe",
];

/// A run to start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRequest {
    /// What to research; empty: the Scout picks from your coverage gaps in this scope.
    #[serde(default)]
    pub topic: String,
    /// Where the simulations run.
    pub scope: ScopeSpec,
    /// The most simulations the run may spend.
    pub budget_sims: u32,
    /// Engineer → Analyst rounds.
    #[serde(default = "default_rounds")]
    pub max_rounds: u32,
    /// The data category (the pyramid) to fill, by id (`fundamental`, `analyst`…); empty: with a
    /// topic, every category; without one, your gap in this scope with the most usable fields.
    #[serde(default)]
    pub category: String,
    /// How many of the category's fields the Scout weighs, ranked by coverage, history and
    /// crowding before it reads anything.
    #[serde(default = "default_shortlist")]
    pub shortlist: u32,
}

fn default_rounds() -> u32 {
    2
}

fn default_shortlist() -> u32 {
    100
}

/// The Scout's tool rounds and wall clock: it weighs a shortlist and reads a few papers, then
/// decides; past the limit Pitwall's own ranking of the shortlist stands in.
const SCOUT_TIME: Duration = Duration::from_secs(6 * 60);
/// Fields the Scout keeps for the run, at most (and what Pitwall's ranking keeps without it).
const MAX_PICKED: usize = 12;
const FALLBACK_PICKED: usize = 8;

/// Starts a run: checks the scope against this account, then queues the Scout.
pub fn start(store: &Store, req: &StartRequest) -> Result<String, String> {
    let scope = &req.scope;
    if scope.region.trim().is_empty() || scope.universe.trim().is_empty() {
        return Err("choose the region and universe the simulations run in".into());
    }
    if !(1..=200).contains(&req.budget_sims) {
        return Err("a run may spend 1 to 200 simulations".into());
    }
    settings(store, scope)?;
    if !(10..=300).contains(&req.shortlist) {
        return Err("the Scout weighs 10 to 300 fields".into());
    }
    let rounds = req.max_rounds.clamp(1, 4);
    let id = store
        .create_research_run(
            req.topic.trim(),
            &serde_json::to_value(scope).map_err(|e| e.to_string())?,
            i64::from(req.budget_sims),
            i64::from(rounds),
        )
        .map_err(|e| e.to_string())?;
    store
        .remember_research(
            &id,
            "brief",
            &json!({"category": req.category.trim(), "shortlist": req.shortlist}),
        )
        .map_err(|e| e.to_string())?;
    let category = req.category.trim();
    let what = match (req.topic.trim(), category) {
        ("", "") => "a gap in your coverage".to_string(),
        ("", c) => format!("the {c} category"),
        (t, "") => format!("“{t}”"),
        (t, c) => format!("“{t}” in the {c} category"),
    };
    log(
        store,
        &id,
        "pitwall",
        &format!(
            "Started on {what} in {}, with up to {} simulations over {rounds} round{}",
            scope.label(),
            req.budget_sims,
            if rounds == 1 { "" } else { "s" }
        ),
        None,
    );
    enqueue(store, Stage::Scout, &id, &json!({}), 0)?;
    Ok(id)
}

/// Stops a run: its agents' queued steps are cancelled. Simulations already queued still run
/// (cancel them in the Race queue if you want).
pub fn stop(store: &Store, run_id: &str) -> Result<(), String> {
    let run = store.research_run(run_id).map_err(|e| e.to_string())?;
    if matches!(run.status.as_str(), "done" | "stopped" | "failed") {
        return Ok(());
    }
    cancel_steps(store, run_id)?;
    store
        .set_research_stage(run_id, &run.stage, "stopped", "Stopped by you")
        .map_err(|e| e.to_string())?;
    log(store, run_id, "pitwall", "Stopped by you", None);
    Ok(())
}

/// Deletes a run and its record (its hypotheses and simulations stay in the ledger).
pub fn delete(store: &Store, run_id: &str) -> Result<(), String> {
    cancel_steps(store, run_id)?;
    store.delete_research_run(run_id).map_err(|e| e.to_string())
}

fn cancel_steps(store: &Store, run_id: &str) -> Result<(), String> {
    let tasks = store
        .tasks(&TaskFilter {
            subject_id: Some(run_id.to_string()),
            ..TaskFilter::default()
        })
        .map_err(|e| e.to_string())?;
    for t in tasks.iter().filter(|t| {
        Stage::from_kind(&t.kind).is_some()
            && matches!(
                t.state,
                TaskState::Queued | TaskState::Waiting | TaskState::Paused | TaskState::Running
            )
    }) {
        store.cancel_task(&t.id).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn enqueue(
    store: &Store,
    stage: Stage,
    run_id: &str,
    extra: &Value,
    not_before: i64,
) -> Result<String, String> {
    let mut params = json!({ "run": run_id });
    if let (Some(p), Some(e)) = (params.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    let topic = store.research_run(run_id).map(|r| r.topic).unwrap_or_default();
    store
        .create_task(&NewTask {
            kind: stage.kind().into(),
            title: format!(
                "Research {}: {}",
                stage.title(),
                if topic.is_empty() {
                    "choosing a topic"
                } else {
                    &topic
                }
            ),
            params,
            priority: 0,
            parent_id: None,
            subject_id: Some(run_id.to_string()),
            not_before,
        })
        .map_err(|e| e.to_string())
}

fn log(store: &Store, run_id: &str, role: &str, message: &str, data: Option<&Value>) {
    if let Err(e) = store.log_research(run_id, role, &clip(message, 600), data) {
        tracing::warn!("could not log research step: {e}");
    }
}

fn settings(store: &Store, scope: &ScopeSpec) -> Result<Settings, String> {
    crate::race::settings_for(
        store,
        Some(&scope.instrument_type),
        Some(&scope.region),
        Some(scope.delay),
        Some(&scope.universe),
        &serde_json::Map::new(),
    )
    .map_err(|e| e.to_string())
}

/// What the agents need: the account's database, the crew (its providers and models) and the web.
pub struct Agents {
    pub store: Arc<Store>,
    pub crew: Arc<dyn Crew>,
    pub web: Web,
    catalog: Mutex<Option<Arc<MemoryCatalog>>>,
    /// How often the Analyst looks at the run's simulations while they run.
    poll_ms: i64,
}

/// How a step ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Its work is done (and the next agent's step queued).
    Done(String),
    /// Look again at this time (the Analyst, while simulations run).
    Wait(String, i64),
}

impl Agents {
    pub fn new(store: Arc<Store>, crew: Arc<dyn Crew>, web: Web) -> Self {
        Self {
            store,
            crew,
            web,
            catalog: Mutex::new(None),
            poll_ms: WAIT_MS,
        }
    }

    /// Looks at running simulations every `ms` instead of every minute.
    pub fn polling_every(mut self, ms: i64) -> Self {
        self.poll_ms = ms.max(0);
        self
    }

    fn catalog(&self) -> Result<Arc<MemoryCatalog>, String> {
        if let Ok(c) = self.catalog.lock()
            && let Some(c) = c.as_ref()
        {
            return Ok(c.clone());
        }
        let c = Arc::new(
            crate::catalog::compiler_catalog(&self.store)
                .map_err(|e| e.to_string())?
                .ok_or("Pitwall has no operators for this account yet: sync the catalog first")?,
        );
        if let Ok(mut slot) = self.catalog.lock() {
            *slot = Some(c.clone());
        }
        Ok(c)
    }

    /// Claims and runs one step of `stages`, if one is due. Returns whether one ran.
    pub async fn work_one(&self, owner: &str, stages: &[Stage]) -> Result<bool, String> {
        let kinds: Vec<&str> = stages.iter().map(|s| s.kind()).collect();
        let store = &self.store;
        // Only this agent's own waits end here (an Analyst looking at simulations again); tasks
        // held for sign-in, and other kinds', are the app's to wake.
        store.wake_due(&kinds).map_err(|e| e.to_string())?;
        let Some(task) = store
            .claim_task(owner, &kinds, LEASE_MS)
            .map_err(|e| e.to_string())?
        else {
            return Ok(false);
        };
        let stage = Stage::from_kind(&task.kind).ok_or("not an agent's task")?;
        let run_id = task
            .params
            .get("run")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let work = self.step(stage, &run_id, &task.params, task.created_at);
        tokio::pin!(work);
        let mut beat = tokio::time::interval(Duration::from_millis((LEASE_MS / 4) as u64));
        beat.tick().await;
        let outcome = loop {
            tokio::select! {
                r = &mut work => break Some(r),
                _ = beat.tick() => {
                    if store.heartbeat_task(&task.id, owner, LEASE_MS, None, None).is_err() {
                        // Cancelled (the run stopped) or held for sign-in: let it go.
                        break None;
                    }
                }
            }
        };
        match outcome {
            None => {}
            Some(Ok(Outcome::Done(msg))) => {
                let _ = store.finish_task(&task.id, owner, &msg);
            }
            Some(Ok(Outcome::Wait(why, until))) => {
                let _ = store.wait_task(&task.id, owner, &why, until);
            }
            Some(Err(e)) => {
                let _ = store.fail_task(&task.id, owner, &e, None);
                if !run_id.is_empty() {
                    let _ = store.set_research_stage(&run_id, stage.as_str(), "failed", &e);
                    log(store, &run_id, stage.as_str(), &format!("Stopped: {e}"), None);
                }
            }
        }
        Ok(true)
    }

    /// One agent's turn in a run.
    pub async fn step(
        &self,
        stage: Stage,
        run_id: &str,
        params: &Value,
        since: i64,
    ) -> Result<Outcome, String> {
        let store = &self.store;
        let run = store.research_run(run_id).map_err(|e| e.to_string())?;
        if matches!(run.status.as_str(), "stopped" | "done" | "failed") {
            return Ok(Outcome::Done(format!("the run is {}", run.status)));
        }
        let scope: ScopeSpec = serde_json::from_value(run.scope.clone()).map_err(|e| e.to_string())?;
        if stage != Stage::Analyst {
            store
                .set_research_stage(
                    run_id,
                    stage.as_str(),
                    "running",
                    &format!("The {} is working", stage.title()),
                )
                .map_err(|e| e.to_string())?;
        }
        match stage {
            Stage::Scout => self.scout(&run, &scope).await,
            Stage::Strategist => self.strategist(&run, &scope).await,
            Stage::Engineer => self.engineer(&run, &scope, params).await,
            Stage::Analyst => self.analyst(&run, &scope, since).await,
            Stage::Scribe => self.scribe(&run).await,
        }
    }

    async fn ask(
        &self,
        stage: Stage,
        tools: &Tools<'_>,
        schema: Value,
        input: &Value,
    ) -> Result<Value, String> {
        let specs: Vec<ToolSpec> = stage.tools().iter().filter_map(|t| tool(t)).collect();
        let (rounds, budget) = stage.allowance();
        let asked = self.crew.research(
            stage.seat(),
            stage.system(),
            &specs,
            schema,
            input,
            tools,
            stage == Stage::Scout,
            rounds,
            budget,
        );
        let answered = if stage == Stage::Scout {
            tokio::time::timeout(SCOUT_TIME, asked)
                .await
                .map_err(|_| format!("the Scout took over {} minutes", SCOUT_TIME.as_secs() / 60))?
        } else {
            asked.await
        };
        answered.map_err(|e| format!("the {} could not answer: {e}", stage.title()))
    }

    fn tools<'a>(
        &'a self,
        run: &'a ResearchRun,
        stage: Stage,
        scope: &'a ScopeSpec,
        pool: Option<&'a Pool>,
    ) -> Tools<'a> {
        Tools {
            agents: self,
            run_id: &run.id,
            stage,
            scope,
            pool,
            opened: Mutex::new(HashMap::new()),
        }
    }

    // ── Scout ────────────────────────────────────────────────────────────────────────────────

    async fn scout(&self, run: &ResearchRun, scope: &ScopeSpec) -> Result<Outcome, String> {
        let store = &self.store;
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let n = memory["brief"]["shortlist"]
            .as_u64()
            .unwrap_or(u64::from(default_shortlist()))
            .clamp(10, 300) as usize;
        let map = crate::coverage::coverage_map(store, 90).ok();
        let label = |c: &str| {
            map.as_ref()
                .and_then(|m| m.labels.get(c).cloned())
                .unwrap_or_else(|| c.to_string())
        };
        // The category: the one you chose; without one or a topic, your gap here with the most
        // fields worth weighing; with a topic alone, every category.
        let asked = memory["brief"]["category"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        let category = if !asked.is_empty() {
            Some(asked)
        } else if run.topic.is_empty() {
            let gaps: Vec<String> = map
                .as_ref()
                .map(|m| {
                    m.cells
                        .iter()
                        .filter(|c| c.region == scope.region && c.delay == scope.delay && c.state == "gap")
                        .map(|c| c.category.clone())
                        .collect()
                })
                .unwrap_or_default();
            let all = shortlist(store, scope, None, 500)?;
            gaps.into_iter()
                .map(|g| {
                    let k = all
                        .iter()
                        .filter(|f| f.category.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&g)))
                        .count();
                    (g, k)
                })
                .filter(|(_, k)| *k > 0)
                .max_by_key(|(_, k)| *k)
                .map(|(g, _)| g)
        } else {
            None
        };
        let found = shortlist(store, scope, category.as_deref(), n)?;
        if self.crew.name().starts_with("rules") {
            return Err(
                "the Scout could not answer: research agents need an AI provider (Settings → AI & crew)"
                    .into(),
            );
        }
        if found.is_empty() {
            return Err(format!(
                "no field {} in {} can be weighed: sync this scope's fields on the Data screen",
                category
                    .as_deref()
                    .map_or("of any category".to_string(), |c| format!(
                        "of the {} category",
                        label(c)
                    )),
                scope.label()
            ));
        }
        let read: Vec<String> = store
            .research_sources(&run.id)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| s.url)
            .collect();
        let round = |x: Option<f64>| x.map(|v| (v * 100.0).round() / 100.0);
        let rows: Vec<Value> = found
            .iter()
            .map(|f| {
                json!({
                    "id": f.id, "type": f.kind, "dataset": f.dataset_id, "category": f.category,
                    "description": f.description.as_deref().map(|d| clip(d, 120)),
                    "coverage": round(f.coverage), "history": round(f.history),
                    "researchers": f.users, "alphas": f.alphas, "valueScore": f.value_score,
                })
            })
            .collect();
        let input = json!({
            "direction": (!run.topic.is_empty()).then_some(&run.topic),
            "category": category.as_deref().map(|c| json!({"id": c, "label": label(c)})),
            "scope": scope.label(),
            "fields": rows,
            "pick": format!("3 to {MAX_PICKED}"),
            "alreadyRead": read,
        });
        let tools = self.tools(run, Stage::Scout, scope, None);
        let out = match self.ask(Stage::Scout, &tools, scout_schema(), &input).await {
            Ok(v) => v,
            Err(e) if e.starts_with("the Scout took over") => {
                log(
                    store,
                    &run.id,
                    "scout",
                    &format!("{e}: Pitwall's own ranking of the shortlist stands in"),
                    None,
                );
                json!({})
            }
            Err(e) => return Err(e),
        };
        // The fields the run works with: the Scout's picks from its shortlist, each with why.
        let row = |f: &crate::untapped::FoundField, why: Value, source: Value| {
            json!({
                "id": f.id, "dataset": f.dataset_id, "category": f.category,
                "coverage": round(f.coverage), "history": round(f.history),
                "researchers": f.users, "alphas": f.alphas, "valueScore": f.value_score,
                "why": why, "source": source,
            })
        };
        let mut picked: Vec<Value> = Vec::new();
        let mut outside: Vec<String> = Vec::new();
        for f in out["fields"].as_array().into_iter().flatten() {
            let id = f["id"].as_str().unwrap_or("").trim();
            if id.is_empty() || picked.iter().any(|p| p["id"] == id) {
                continue;
            }
            match found.iter().find(|x| x.id == id) {
                Some(x) => picked.push(row(x, f["why"].clone(), f["source"].clone())),
                None => outside.push(id.to_string()),
            }
            if picked.len() >= MAX_PICKED {
                break;
            }
        }
        if !outside.is_empty() {
            log(
                store,
                &run.id,
                "scout",
                &format!(
                    "Left out {}: not on the shortlist it was given",
                    outside.join(", ")
                ),
                None,
            );
        }
        if picked.is_empty() {
            picked = found
                .iter()
                .take(FALLBACK_PICKED)
                .map(|x| {
                    row(
                        x,
                        json!(format!("Pitwall's ranking: {}", x.why.join("; "))),
                        Value::Null,
                    )
                })
                .collect();
            log(
                store,
                &run.id,
                "scout",
                "The Scout kept no field from its shortlist: Pitwall's top ones by coverage, history and crowding stand in",
                None,
            );
        }
        let rejected: Vec<Value> = out["rejected"]
            .as_array()
            .into_iter()
            .flatten()
            .take(20)
            .cloned()
            .collect();
        for (k, v) in [
            ("fields", json!(picked)),
            ("rejected", json!(rejected)),
            (
                "category",
                json!(category.as_deref().map(|c| json!({"id": c, "label": label(c)}))),
            ),
        ] {
            store
                .remember_research(&run.id, k, &v)
                .map_err(|e| e.to_string())?;
        }
        let topic = out["topic"].as_str().unwrap_or("").trim().to_string();
        if run.topic.is_empty() {
            let topic = if topic.is_empty() {
                category
                    .as_deref()
                    .map_or("Untapped fields".to_string(), |c| format!("Filling {}", label(c)))
            } else {
                topic
            };
            store
                .set_research_topic(&run.id, &topic)
                .map_err(|e| e.to_string())?;
        }
        let opened = tools.opened.into_inner().unwrap_or_default();
        let mut kept = 0;
        let mut dropped = Vec::new();
        for s in out["sources"].as_array().into_iter().flatten().take(MAX_SOURCES) {
            let url = s["url"].as_str().unwrap_or("").trim().to_string();
            if url.is_empty() {
                continue;
            }
            // Read by Pitwall itself: the page the agent opened, else fetched now.
            let page = match opened.get(&norm(&url)) {
                Some(p) => Some(p.clone()),
                None => match self.web.fetch(&url).await {
                    Ok(p) => Some((p.title, p.text)),
                    Err(e) => {
                        dropped.push(format!("{url} ({e})"));
                        None
                    }
                },
            };
            let Some((title, text)) = page else { continue };
            let quote = s["quote"].as_str().map(str::trim).filter(|q| !q.is_empty());
            let found = quote.filter(|q| quoted(&text, q));
            if quote.is_some() && found.is_none() {
                log(
                    store,
                    &run.id,
                    "scout",
                    &format!("The passage quoted from {url} is not on the page; kept without it"),
                    None,
                );
            }
            let title = s["title"]
                .as_str()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .or((!title.is_empty()).then_some(title));
            if store
                .add_research_source(
                    &run.id,
                    &ResearchSource {
                        url: url.clone(),
                        title,
                        quote: found.map(|q| clip(q, 600)),
                        mechanism: s["mechanism"].as_str().map(|m| clip(m, 800)),
                        fetched_at: pw_store::now_ms(),
                    },
                )
                .map_err(|e| e.to_string())?
            {
                kept += 1;
            }
        }
        if !dropped.is_empty() {
            log(
                store,
                &run.id,
                "scout",
                &format!("Dropped sources Pitwall could not open: {}", dropped.join("; ")),
                None,
            );
        }
        let all = store.research_sources(&run.id).map_err(|e| e.to_string())?;
        let summary = out["summary"].as_str().unwrap_or("").to_string();
        store
            .remember_research(&run.id, "summary", &json!(summary))
            .map_err(|e| e.to_string())?;
        let names: Vec<&str> = picked.iter().filter_map(|p| p["id"].as_str()).collect();
        log(
            store,
            &run.id,
            "scout",
            &format!(
                "Weighed {} field{} of {} by coverage, history and crowding; kept {}: {}{}",
                found.len(),
                if found.len() == 1 { "" } else { "s" },
                category.as_deref().map_or("every category".to_string(), label),
                names.len(),
                names.join(", "),
                if rejected.is_empty() {
                    String::new()
                } else {
                    format!("; rejected {}", rejected.len())
                }
            ),
            Some(&json!({"fields": picked, "rejected": rejected})),
        );
        log(
            store,
            &run.id,
            "scout",
            &if all.is_empty() {
                "No paper backs these fields: the Strategist works from what the data measure, and the Analyst judges harder".to_string()
            } else {
                format!(
                    "Kept {kept} source{}: {}",
                    if kept == 1 { "" } else { "s" },
                    clip(&summary, 300)
                )
            },
            None,
        );
        enqueue(store, Stage::Strategist, &run.id, &json!({}), 0)?;
        Ok(Outcome::Done(format!(
            "{} fields, {kept} sources kept",
            names.len()
        )))
    }

    // ── Strategist ───────────────────────────────────────────────────────────────────────────

    async fn strategist(&self, run: &ResearchRun, scope: &ScopeSpec) -> Result<Outcome, String> {
        let store = &self.store;
        let pool = crate::generator::load_pool(store, scope).map_err(|e| e.to_string())?;
        let sources = store.research_sources(&run.id).map_err(|e| e.to_string())?;
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let existing: Vec<String> = store
            .hypotheses()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|h| h.draft.title)
            .take(60)
            .collect();
        let topic = store.research_run(&run.id).map(|r| r.topic).unwrap_or_default();
        let picked = picked_fields(&memory);
        let input = json!({
            "topic": topic,
            "category": memory["category"],
            "fields": memory["fields"],
            "rejected": memory["rejected"],
            "summary": memory["summary"],
            "sources": sources,
            "scope": scope.label(),
            "budgetSims": run.budget_sims - run.sims_used,
            "maxHypotheses": MAX_HYPOTHESES,
            "existing": existing,
        });
        let tools = self.tools(run, Stage::Strategist, scope, Some(&pool));
        let out = self
            .ask(Stage::Strategist, &tools, strategist_schema(), &input)
            .await?;
        // Each hypothesis rests on the Scout's fields: one that names none of them is dropped.
        let on_picked = |h: &Value| -> Vec<String> {
            h["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|f| picked.is_empty() || picked.contains(*f))
                .map(str::to_string)
                .collect()
        };
        let drafts: Vec<&Value> = out["hypotheses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|h| {
                let t = h["title"].as_str().unwrap_or("").trim();
                !t.is_empty() && !existing.iter().any(|e| e.eq_ignore_ascii_case(t))
            })
            .filter(|h| {
                let ok = !on_picked(h).is_empty();
                if !ok {
                    log(
                        store,
                        &run.id,
                        "strategist",
                        &format!(
                            "Dropped “{}”: it rests on no field the Scout picked",
                            h["title"].as_str().unwrap_or("")
                        ),
                        None,
                    );
                }
                ok
            })
            .take(MAX_HYPOTHESES)
            .collect();
        if drafts.is_empty() {
            return Err("the Strategist wrote no new hypothesis the Scout's fields can test".into());
        }
        let left = (run.budget_sims - run.sims_used).max(1);
        let share = (left / drafts.len() as i64).max(1) as u32;
        let mut made = Vec::new();
        for h in drafts {
            let text = |k: &str| h[k].as_str().unwrap_or("").trim().to_string();
            let kill = text("killCriteria");
            let weakest = text("weakestPoint");
            let draft = HypothesisDraft {
                title: text("title"),
                idea: text("idea"),
                mechanism: text("mechanism"),
                counterparty: text("counterparty"),
                data_rationale: if weakest.is_empty() {
                    text("dataRationale")
                } else {
                    format!("{} Weakest point: {weakest}", text("dataRationale"))
                },
                expected_sign: Some(if h["expectedSign"].as_i64() == Some(-1) {
                    -1
                } else {
                    1
                }),
                horizon_class: Some(match h["horizon"].as_str() {
                    Some("fast") => Horizon::Fast,
                    Some("slow") => Horizon::Slow,
                    _ => Horizon::Medium,
                }),
                expected_turnover_band: None,
                scope: vec![format!("{}·{}", scope.region, scope.delay)],
                kill_criteria: if kill.is_empty() {
                    "Dropped if no draft reaches in-sample Sharpe 1.0 with fitness 0.7, or the sign is the opposite of the one expected".into()
                } else {
                    kill
                },
                budget_sims: Some(share),
                test_period: None,
            };
            let id = store.create_hypothesis(&draft).map_err(|e| e.to_string())?;
            store
                .seal_hypothesis(
                    &id,
                    &format!(
                        "Pre-registered by the research Strategist before any simulation (research run {})",
                        run.id
                    ),
                )
                .map_err(|e| e.to_string())?;
            store
                .link_research(&run.id, "hypothesis", &id)
                .map_err(|e| e.to_string())?;
            let fields = on_picked(h);
            made.push(json!({"id": id, "title": draft.title, "fields": fields, "sources": h["sources"], "weakestPoint": weakest}));
        }
        store
            .remember_research(&run.id, "hypotheses", &json!(made))
            .map_err(|e| e.to_string())?;
        log(
            store,
            &run.id,
            "strategist",
            &format!(
                "Pre-registered {} hypothes{}, {share} simulations each: {}",
                made.len(),
                if made.len() == 1 { "is" } else { "es" },
                made.iter()
                    .filter_map(|h| h["title"].as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            None,
        );
        enqueue(store, Stage::Engineer, &run.id, &json!({}), 0)?;
        Ok(Outcome::Done(format!("{} hypotheses", made.len())))
    }

    // ── Engineer ─────────────────────────────────────────────────────────────────────────────

    async fn engineer(
        &self,
        run: &ResearchRun,
        scope: &ScopeSpec,
        params: &Value,
    ) -> Result<Outcome, String> {
        let store = &self.store;
        let left = run.budget_sims - run.sims_used;
        if left <= 0 {
            log(
                store,
                &run.id,
                "engineer",
                "The run's simulation budget is spent",
                None,
            );
            enqueue(store, Stage::Scribe, &run.id, &json!({}), 0)?;
            return Ok(Outcome::Done("budget spent".into()));
        }
        let pool = crate::generator::load_pool(store, scope).map_err(|e| e.to_string())?;
        let hypotheses = self.hypotheses(run)?;
        let open: Vec<&Value> = hypotheses.iter().filter(|h| h["status"] != "killed").collect();
        if open.is_empty() {
            enqueue(store, Stage::Scribe, &run.id, &json!({}), 0)?;
            return Ok(Outcome::Done("no hypothesis left open".into()));
        }
        let tried = store.research_trials(&run.id).map_err(|e| e.to_string())?;
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let want = left.min(4 * open.len() as i64).max(1);
        let input = json!({
            "scope": scope.label(),
            "category": memory["category"],
            "fields": memory["fields"],
            "round": run.round + 1,
            "hypotheses": open,
            "maxDrafts": want,
            "tried": tried.iter().map(result_row).collect::<Vec<_>>(),
            "feedback": params.get("feedback").or(memory.get("feedback")),
        });
        let tools = self.tools(run, Stage::Engineer, scope, Some(&pool));
        let out = self
            .ask(Stage::Engineer, &tools, engineer_schema(), &input)
            .await?;
        let drafts: Vec<(String, String, String)> = out["drafts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| {
                Some((
                    d["hypothesisId"].as_str()?.to_string(),
                    d["expression"].as_str()?.trim().to_string(),
                    d["rationale"].as_str().unwrap_or("").to_string(),
                ))
            })
            .collect();
        let queued = self.queue(run, scope, &pool, &open, &drafts, want as usize)?;
        let trials = store.research_trials(&run.id).map_err(|e| e.to_string())?;
        if trials.is_empty() {
            return Err("none of the Engineer's drafts could be simulated; see the run's log".into());
        }
        store
            .set_research_stage(
                &run.id,
                "analyst",
                "waiting",
                &format!(
                    "Waiting for {queued} simulation{}",
                    if queued == 1 { "" } else { "s" }
                ),
            )
            .map_err(|e| e.to_string())?;
        enqueue(
            store,
            Stage::Analyst,
            &run.id,
            &json!({}),
            pw_store::now_ms() + self.poll_ms / 3,
        )?;
        Ok(Outcome::Done(format!("{queued} simulations queued")))
    }

    /// The run's hypotheses as the agents see them, with the Analyst's latest word.
    fn hypotheses(&self, run: &ResearchRun) -> Result<Vec<Value>, String> {
        let store = &self.store;
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let noted: HashMap<String, Value> = memory["hypotheses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| Some((h["id"].as_str()?.to_string(), h.clone())))
            .collect();
        let judged: HashMap<String, Value> = memory["judged"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| Some((h["hypothesisId"].as_str()?.to_string(), h.clone())))
            .collect();
        let mut out = Vec::new();
        for id in store
            .research_links(&run.id, "hypothesis")
            .map_err(|e| e.to_string())?
        {
            let Ok(h) = store.hypothesis(&id) else { continue };
            let budget = crate::race::hypothesis_budget(store, &id).ok();
            out.push(json!({
                "id": id,
                "title": h.draft.title,
                "idea": h.draft.idea,
                "mechanism": h.draft.mechanism,
                "expectedSign": h.draft.expected_sign,
                "horizon": h.draft.horizon_class.map(|x| match x { Horizon::Fast => "fast", Horizon::Medium => "medium", Horizon::Slow => "slow" }),
                "killCriteria": h.draft.kill_criteria,
                "fields": noted.get(&id).map(|n| n["fields"].clone()),
                "status": judged.get(&id).and_then(|j| j["status"].as_str()).unwrap_or(if h.status == HypothesisStatus::Killed { "killed" } else { "open" }),
                "budgetLeft": budget.and_then(|b| b.budget.map(|n| n.saturating_sub(b.used))),
            }));
        }
        Ok(out)
    }

    /// Queues drafts within the budget: each moved to a form that suits its data, checked with the
    /// pre-flight, filed under its hypothesis. Returns how many simulations were queued.
    fn queue(
        &self,
        run: &ResearchRun,
        scope: &ScopeSpec,
        pool: &Pool,
        open: &[&Value],
        drafts: &[(String, String, String)],
        most: usize,
    ) -> Result<usize, String> {
        let store = &self.store;
        let catalog = self.catalog()?;
        let settings = settings(store, scope)?;
        let mut requests: Vec<ManualRequest> = Vec::new();
        let mut seen = HashSet::new();
        let mut reused = 0;
        let ops = crate::profiles::op_profiles(&catalog);
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let picked = picked_fields(&memory);
        for (hyp, expr, why) in drafts {
            if requests.len() >= most {
                break;
            }
            let Some(h) = open.iter().find(|h| h["id"].as_str() == Some(hyp)) else {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("Dropped {expr}: not for one of the run's open hypotheses"),
                    None,
                );
                continue;
            };
            // Only the Scout's fields (and groups to neutralise within).
            if !picked.is_empty()
                && let Some(a) =
                    pw_fx::check(expr, catalog.as_ref(), &pw_fx::CheckOptions::default()).analysis
            {
                let outside: Vec<String> = a
                    .fields
                    .iter()
                    .filter(|f| f.kind != pw_fx::FieldKind::Group && !picked.contains(&f.name))
                    .map(|f| f.name.clone())
                    .collect();
                if !outside.is_empty() {
                    log(
                        store,
                        &run.id,
                        "engineer",
                        &format!(
                            "Dropped {expr}: reads {}, which the Scout did not pick for this run",
                            outside.join(", ")
                        ),
                        None,
                    );
                    continue;
                }
            }
            let repaired = crate::profiles::repair(expr, &ops, &pool.profiles);
            if let Some(w) = repaired.wrong.first() {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("Dropped {expr}: {} on {} — {}", w.operator, w.field, w.problem),
                    None,
                );
                continue;
            }
            if !repaired.changes.is_empty() {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!(
                        "{expr} → {} ({})",
                        repaired.expression,
                        repaired.changes.join("; ")
                    ),
                    None,
                );
            }
            if !seen.insert(repaired.expression.clone()) {
                continue;
            }
            let req = ManualRequest {
                expression: repaired.expression.clone(),
                settings: settings.clone(),
                label: Some(format!("Research: {}", h["title"].as_str().unwrap_or(""))),
                hypothesis_id: Some(hyp.clone()),
                kind: SimulationKind::Regular,
                selection: None,
                combo: None,
            };
            let pf = crate::race::preflight(store, catalog.as_ref(), &req).map_err(|e| e.to_string())?;
            if !pf.simulatable {
                let first = pf
                    .parts
                    .iter()
                    .find_map(|p| p.first_error.clone())
                    .unwrap_or_default();
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("Dropped {}: does not compile ({first})", req.expression),
                    None,
                );
                continue;
            }
            if !pf.settings_problems.is_empty() {
                return Err(pf.settings_problems.join("; "));
            }
            if let Some(Duplicate::Trial { trial_id, .. }) = &pf.duplicate {
                // Already simulated: its result counts, at no cost.
                store
                    .link_research(&run.id, "trial", trial_id)
                    .map_err(|e| e.to_string())?;
                reused += 1;
                continue;
            }
            if pf.duplicate.is_some() {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("Skipped {}: you already have this alpha", req.expression),
                    None,
                );
                continue;
            }
            if !why.is_empty() {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("{}: {}", req.expression, clip(why, 300)),
                    None,
                );
            }
            requests.push(req);
        }
        let link = TrialLink {
            kind: TrialKind::Selection,
            origin: Origin::Ai,
            parent_trial_id: None,
            capsule: json!({ "research": run.id }),
        };
        let pairs: Vec<(&ManualRequest, TrialLink)> = requests.iter().map(|r| (r, link.clone())).collect();
        let queued =
            crate::race::queue_linked(store, catalog.as_ref(), &pairs, false).map_err(|e| e.to_string())?;
        let mut n = 0;
        for q in &queued {
            if let Some(t) = &q.trial_id {
                store
                    .link_research(&run.id, "trial", t)
                    .map_err(|e| e.to_string())?;
                n += 1;
            } else if let Some(Duplicate::Trial { trial_id, .. }) = &q.reused {
                store
                    .link_research(&run.id, "trial", trial_id)
                    .map_err(|e| e.to_string())?;
                reused += 1;
            } else if let Some(e) = &q.error {
                log(
                    store,
                    &run.id,
                    "engineer",
                    &format!("Not queued {}: {e}", q.expression),
                    None,
                );
            }
        }
        store
            .add_research_sims(&run.id, n as i64)
            .map_err(|e| e.to_string())?;
        log(
            store,
            &run.id,
            "engineer",
            &format!(
                "Queued {n} simulation{}{}",
                if n == 1 { "" } else { "s" },
                if reused > 0 {
                    format!("; {reused} already simulated, their results reused")
                } else {
                    String::new()
                }
            ),
            None,
        );
        Ok(n)
    }

    // ── Analyst ──────────────────────────────────────────────────────────────────────────────

    async fn analyst(&self, run: &ResearchRun, scope: &ScopeSpec, since: i64) -> Result<Outcome, String> {
        let store = &self.store;
        let trials = store.research_trials(&run.id).map_err(|e| e.to_string())?;
        let pending = trials
            .iter()
            .filter(|t| matches!(t.state.as_str(), "planned" | "queued" | "running"))
            .count();
        let waited = pw_store::now_ms() - since;
        if pending > 0 && waited < MAX_WAIT_MS {
            let note = format!(
                "Waiting for {pending} of {} simulations (they run in the Race queue while you are signed in)",
                trials.len()
            );
            store
                .set_research_stage(&run.id, "analyst", "waiting", &note)
                .map_err(|e| e.to_string())?;
            return Ok(Outcome::Wait(note, pw_store::now_ms() + self.poll_ms));
        }
        if pending > 0 {
            log(
                store,
                &run.id,
                "analyst",
                &format!("{pending} simulations took more than 12 hours; judging the rest"),
                None,
            );
        }
        store
            .set_research_stage(&run.id, "analyst", "running", "The Analyst is working")
            .map_err(|e| e.to_string())?;
        let pool = crate::generator::load_pool(store, scope).map_err(|e| e.to_string())?;
        let hypotheses = self.hypotheses(run)?;
        let left = run.budget_sims - run.sims_used;
        let more = run.round + 1 < run.max_rounds && left > 0;
        let input = json!({
            "hypotheses": hypotheses,
            "results": trials.iter().map(result_row).collect::<Vec<_>>(),
            "round": run.round + 1,
            "roundsLeft": (run.max_rounds - run.round - 1).max(0),
            "budgetLeft": left.max(0),
        });
        let tools = self.tools(run, Stage::Analyst, scope, Some(&pool));
        let out = self.ask(Stage::Analyst, &tools, analyst_schema(), &input).await?;
        // Kill criteria met: the hypothesis is killed, with the trials as evidence.
        let ours: HashSet<String> = hypotheses
            .iter()
            .filter_map(|h| h["id"].as_str().map(str::to_string))
            .collect();
        for h in out["hypotheses"].as_array().into_iter().flatten() {
            let (Some(id), Some("killed")) = (h["hypothesisId"].as_str(), h["status"].as_str()) else {
                continue;
            };
            if !ours.contains(id) {
                continue;
            }
            let evidence: Vec<String> = trials
                .iter()
                .filter(|t| t.hypothesis_id.as_deref() == Some(id) && t.state == "done")
                .map(|t| t.trial_id.clone())
                .collect();
            let why = format!(
                "Killed by the research Analyst: {}",
                h["why"].as_str().unwrap_or("its kill criteria were met")
            );
            if let Err(e) = store.set_hypothesis_status(id, HypothesisStatus::Killed, &why, &evidence) {
                tracing::info!("could not kill hypothesis {id}: {e}");
            }
        }
        let verdicts = out["verdicts"].clone();
        store
            .remember_research(&run.id, "verdicts", &verdicts)
            .map_err(|e| e.to_string())?;
        store
            .remember_research(&run.id, "judged", &out["hypotheses"])
            .map_err(|e| e.to_string())?;
        let feedback = out["feedback"].as_str().unwrap_or("").to_string();
        store
            .remember_research(&run.id, "feedback", &json!(feedback))
            .map_err(|e| e.to_string())?;
        let promising = verdicts
            .as_array()
            .map_or(0, |v| v.iter().filter(|x| x["verdict"] == "promising").count());
        log(
            store,
            &run.id,
            "analyst",
            &format!(
                "Round {}: {promising} promising of {} results. {}",
                run.round + 1,
                trials.len(),
                clip(&feedback, 300)
            ),
            Some(&out),
        );
        let still_open = out["hypotheses"]
            .as_array()
            .is_none_or(|v| v.iter().any(|h| h["status"] != "killed"));
        if more && still_open && out["continue"].as_bool().unwrap_or(false) {
            store
                .set_research_round(&run.id, run.round + 1)
                .map_err(|e| e.to_string())?;
            enqueue(
                store,
                Stage::Engineer,
                &run.id,
                &json!({ "feedback": feedback }),
                0,
            )?;
            Ok(Outcome::Done("another round".into()))
        } else {
            enqueue(store, Stage::Scribe, &run.id, &json!({}), 0)?;
            Ok(Outcome::Done("to the Scribe".into()))
        }
    }

    // ── Scribe ───────────────────────────────────────────────────────────────────────────────

    async fn scribe(&self, run: &ResearchRun) -> Result<Outcome, String> {
        let store = &self.store;
        let run = store.research_run(&run.id).map_err(|e| e.to_string())?;
        let sources = store.research_sources(&run.id).map_err(|e| e.to_string())?;
        let trials = store.research_trials(&run.id).map_err(|e| e.to_string())?;
        let memory = store.research_memory(&run.id).map_err(|e| e.to_string())?;
        let hypotheses = self.hypotheses(&run)?;
        let input = json!({
            "topic": run.topic,
            "summary": memory["summary"],
            "sources": sources,
            "hypotheses": hypotheses,
            "results": trials.iter().map(result_row).collect::<Vec<_>>(),
            "verdicts": memory["verdicts"],
            "simulations": {"used": run.sims_used, "budget": run.budget_sims},
        });
        let scope = ScopeSpec::default();
        let tools = self.tools(&run, Stage::Scribe, &scope, None);
        // The facts are written by Pitwall; the Scribe's text is the narrative. Without it the
        // facts still make a report.
        let narrative = match self.ask(Stage::Scribe, &tools, scribe_schema(), &input).await {
            Ok(out) => out["report"].as_str().unwrap_or("").trim().to_string(),
            Err(e) => {
                log(
                    store,
                    &run.id,
                    "scribe",
                    &format!("{e}; the report holds the facts only"),
                    None,
                );
                String::new()
            }
        };
        let report = report(
            &run,
            &narrative,
            &sources,
            &hypotheses,
            &trials,
            &memory["verdicts"],
        );
        store
            .set_research_report(&run.id, &report)
            .map_err(|e| e.to_string())?;
        let promising = trials
            .iter()
            .filter(|t| verdict_of(&memory["verdicts"], &t.trial_id) == Some("promising"))
            .count();
        let note = format!(
            "Done: {} simulations, {promising} worth a closer look. Nothing was submitted.",
            run.sims_used
        );
        store
            .set_research_stage(&run.id, "done", "done", &note)
            .map_err(|e| e.to_string())?;
        log(store, &run.id, "scribe", &note, None);
        Ok(Outcome::Done(note))
    }
}

/// Runs the agents of `stages` until `stop`: one step at a time, each held by a lease and a
/// heartbeat, so another process (or this one after a restart) takes over a step whose runner died.
pub async fn run_worker(agents: &Agents, owner: &str, stages: &[Stage], stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        match agents.work_one(owner, stages).await {
            Ok(true) => {}
            Ok(false) => tokio::time::sleep(Duration::from_secs(2)).await,
            Err(e) => {
                tracing::warn!("research agent: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

/// Your coverage gaps in a scope's region and delay, as category names.
/// The ids of the fields the Scout picked for a run (empty for a run from before it picked).
fn picked_fields(memory: &Value) -> HashSet<String> {
    memory["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f["id"].as_str().map(str::to_string))
        .collect()
}

/// The fields of a category (every category: `None`) worth weighing in a scope, best first by
/// coverage, history and crowding (the Untapped Fields finder's ranking), spread over datasets;
/// bookkeeping fields are left out. When fewer than ten pass the usual floors, they are lowered.
fn shortlist(
    store: &Store,
    scope: &ScopeSpec,
    category: Option<&str>,
    n: usize,
) -> Result<Vec<crate::untapped::FoundField>, String> {
    let mut req = crate::untapped::FinderRequest {
        instrument_type: if scope.instrument_type.is_empty() {
            "EQUITY".into()
        } else {
            scope.instrument_type.clone()
        },
        region: scope.region.clone(),
        delay: scope.delay,
        universe: scope.universe.clone(),
        max_users: None,
        virgin_only: false,
        min_coverage: 0.6,
        min_history: 0.6,
        kinds: vec!["MATRIX".into(), "VECTOR".into()],
        datasets: Vec::new(),
        categories: category.map(|c| vec![c.to_string()]).unwrap_or_default(),
        min_value_score: None,
        count: n,
        stratify: true,
    };
    let mut found = crate::untapped::find(store, &req).map_err(|e| e.to_string())?;
    if found.fields.len() < 10 {
        req.min_coverage = 0.3;
        req.min_history = 0.0;
        found = crate::untapped::find(store, &req).map_err(|e| e.to_string())?;
    }
    Ok(found.fields)
}

fn result_row(t: &ResearchTrial) -> Value {
    let r = |x: Option<f64>| x.map(|v| (v * 1000.0).round() / 1000.0);
    json!({
        "trialId": t.trial_id,
        "hypothesisId": t.hypothesis_id,
        "expression": t.expression,
        "state": t.state,
        "alphaId": t.alpha_id,
        "sharpe": r(t.sharpe),
        "fitness": r(t.fitness),
        "turnover": r(t.turnover),
        "returns": r(t.returns),
        "drawdown": r(t.drawdown),
        "error": t.error.as_deref().map(|e| clip(e, 300)),
    })
}

fn verdict_of<'a>(verdicts: &'a Value, trial_id: &str) -> Option<&'a str> {
    verdicts
        .as_array()?
        .iter()
        .find(|v| v["trialId"].as_str() == Some(trial_id))?["verdict"]
        .as_str()
}

/// The report: the Scribe's narrative, then the sources and every result, written by Pitwall.
fn report(
    run: &ResearchRun,
    narrative: &str,
    sources: &[ResearchSource],
    hypotheses: &[Value],
    trials: &[ResearchTrial],
    verdicts: &Value,
) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let num = |x: Option<f64>, d: usize| x.map_or("–".to_string(), |v| format!("{v:.d$}"));
    let mut md = format!(
        "# {}\n\n",
        if run.topic.is_empty() {
            "Research run"
        } else {
            &run.topic
        }
    );
    if !narrative.is_empty() {
        md.push_str(narrative);
        md.push_str("\n\n");
    }
    md.push_str("## Hypotheses\n\n");
    for h in hypotheses {
        md.push_str(&format!(
            "- **{}** ({}): {}\n  - Kill criteria: {}\n",
            h["title"].as_str().unwrap_or(""),
            h["status"].as_str().unwrap_or("open"),
            h["mechanism"].as_str().unwrap_or(""),
            h["killCriteria"].as_str().unwrap_or("")
        ));
    }
    md.push_str("\n## Sources\n\n");
    for s in sources {
        md.push_str(&format!(
            "- [{}]({}){}\n",
            cell(s.title.as_deref().unwrap_or(&s.url)),
            s.url,
            s.mechanism
                .as_deref()
                .map(|m| format!(": {m}"))
                .unwrap_or_default()
        ));
        if let Some(q) = &s.quote {
            md.push_str(&format!("  > {}\n", q.replace('\n', " ")));
        }
    }
    md.push_str(&format!(
        "\n## Simulations ({} of {} budgeted)\n\n| Hypothesis | Expression | Sharpe | Fitness | Turnover | Verdict |\n|---|---|---|---|---|---|\n",
        run.sims_used, run.budget_sims
    ));
    for t in trials {
        let title = hypotheses
            .iter()
            .find(|h| h["id"].as_str() == t.hypothesis_id.as_deref())
            .and_then(|h| h["title"].as_str())
            .unwrap_or("–");
        let verdict =
            verdict_of(verdicts, &t.trial_id).unwrap_or(if t.state == "done" { "–" } else { &t.state });
        md.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} |\n",
            cell(title),
            cell(&t.expression),
            num(t.sharpe, 2),
            num(t.fitness, 2),
            t.turnover.map_or("–".into(), |v| format!("{:.1}%", v * 100.0)),
            verdict
        ));
    }
    md.push_str("\nNothing was submitted. Review the promising alphas in Alphas or the Race queue, and submit what you choose.\n");
    md
}

/// A URL as compared between what an agent opened and what it cites.
fn norm(url: &str) -> String {
    let u = url.trim().split('#').next().unwrap_or("").trim_end_matches('/');
    let u = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .unwrap_or(u);
    let u = u.strip_prefix("www.").unwrap_or(u).to_ascii_lowercase();
    // arXiv: the abstract, the PDF and every version are one paper.
    if let Some(rest) = u
        .strip_prefix("arxiv.org/abs/")
        .or_else(|| u.strip_prefix("arxiv.org/pdf/"))
        .or_else(|| u.strip_prefix("export.arxiv.org/abs/"))
    {
        let id = rest.trim_end_matches(".pdf");
        let id = match id.rfind('v') {
            Some(i) if i > 0 && id[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < id.len() => {
                &id[..i]
            }
            _ => id,
        };
        return format!("arxiv:{id}");
    }
    u
}

/// Whether a passage is on a page (ignoring case, spacing and punctuation).
fn quoted(text: &str, quote: &str) -> bool {
    let flat = |s: &str| {
        s.chars()
            .map(|c| {
                if c.is_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let q = flat(quote);
    if q.len() < 12 {
        return false;
    }
    let t = flat(text);
    // A long passage may be cut by the page's layout: its first part is enough.
    t.contains(&q)
        || (q.len() > 120 && t.contains(&q[..q.char_indices().nth(100).map_or(q.len(), |(i, _)| i)]))
}

/// The tools an agent's step may call, run against this account's data and the web.
struct Tools<'a> {
    agents: &'a Agents,
    run_id: &'a str,
    stage: Stage,
    scope: &'a ScopeSpec,
    pool: Option<&'a Pool>,
    /// Pages read in this step (normalized URL → title and text), so cited sources are checked.
    opened: Mutex<HashMap<String, (String, String)>>,
}

impl Tools<'_> {
    fn opened(&self, url: &str, title: &str, text: &str) {
        if let Ok(mut o) = self.opened.lock() {
            o.insert(norm(url), (title.to_string(), text.to_string()));
        }
    }

    fn note(&self, message: &str) {
        log(
            &self.agents.store,
            self.run_id,
            self.stage.as_str(),
            message,
            None,
        );
    }
}

#[async_trait]
impl ToolHost for Tools<'_> {
    fn independent(&self, name: &str) -> bool {
        matches!(name, "search_papers" | "fetch_page" | "search_fields" | "field_profiles")
    }

    async fn call(&self, name: &str, input: &Value) -> Result<Value, String> {
        if !self.stage.tools().contains(&name) {
            return Err(format!("{name} is not one of your tools"));
        }
        let s = |k: &str| {
            input
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string()
        };
        let store = &self.agents.store;
        match name {
            "search_papers" => {
                let q = s("query");
                let papers = self.agents.web.search_papers(&q, 6).await?;
                self.note(&format!("Searched papers for “{q}”: {} found", papers.len()));
                for p in &papers {
                    self.opened(&p.url, &p.title, &p.summary);
                }
                Ok(json!({ "papers": papers }))
            }
            "fetch_page" | "browse_page" => {
                let url = s("url");
                let page = if name == "browse_page" {
                    self.agents.web.browse(&url).await?
                } else {
                    self.agents.web.fetch(&url).await?
                };
                self.note(&format!(
                    "Read {} ({}{})",
                    page.url,
                    if page.title.is_empty() {
                        "untitled"
                    } else {
                        &page.title
                    },
                    if page.via == "browser" {
                        ", in the browser"
                    } else {
                        ""
                    }
                ));
                self.opened(&url, &page.title, &page.text);
                self.opened(&page.url, &page.title, &page.text);
                Ok(json!({
                    "url": page.url,
                    "title": page.title,
                    "text": clip(&page.text, 6_000),
                    "links": page.links.iter().take(15).collect::<Vec<_>>(),
                }))
            }
            "search_fields" => {
                let q = s("query");
                let limit = input
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(15)
                    .clamp(1, 30) as u32;
                let hits = store
                    .search_fields(&q, Some(&self.scope.key()), limit)
                    .map_err(|e| e.to_string())?;
                let profiles = self.pool.map(|p| &p.profiles);
                Ok(json!({ "fields": hits.iter().map(|h| json!({
                    "id": h.id,
                    "dataset": h.dataset_id,
                    "type": h.kind,
                    "description": h.description.as_deref().map(|d| clip(d, 200)),
                    "coverage": h.coverage,
                    "readsAs": profiles.and_then(|p| p.get(&h.id)).map(|p| p.summary()),
                })).collect::<Vec<_>>() }))
            }
            "field_profiles" => {
                let profiles = self.pool.map(|p| &p.profiles).ok_or("no field profiles here")?;
                let ids: Vec<&str> = input
                    .get("fields")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .take(40)
                    .collect();
                Ok(json!({ "fields": ids.iter().map(|id| match profiles.get(*id) {
                    Some(p) => json!({"id": id, "kind": p.kind, "cadence": p.cadence, "unit": p.unit, "sparse": p.sparse, "readsAs": p.summary()}),
                    None => json!({"id": id, "error": "not a field of this scope"}),
                }).collect::<Vec<_>>() }))
            }
            "check_expression" => {
                let expression = s("expression");
                let catalog = self.agents.catalog()?;
                let req = ManualRequest {
                    expression: expression.clone(),
                    settings: settings(store, self.scope)?,
                    label: None,
                    hypothesis_id: None,
                    kind: SimulationKind::Regular,
                    selection: None,
                    combo: None,
                };
                let pf = crate::race::preflight(store, catalog.as_ref(), &req).map_err(|e| e.to_string())?;
                Ok(json!({
                    "compiles": pf.simulatable,
                    "error": pf.parts.iter().find_map(|p| p.first_error.clone()),
                    "structure": pf.structure,
                    "meaning": pf.meaning,
                    "suggested": pf.sensible,
                    "sentAs": pf.sent_as,
                    "alreadySimulated": pf.duplicate.is_some(),
                    "settingsProblems": pf.settings_problems,
                }))
            }
            _ => Err(format!("unknown tool {name}")),
        }
    }
}

fn tool(name: &str) -> Option<ToolSpec> {
    let (description, props) = match name {
        "search_papers" => (
            "Searches papers on arXiv and Semantic Scholar. Returns titles, authors, years, URLs and abstracts.",
            json!({"query": {"type": "string"}}),
        ),
        "fetch_page" => (
            "Reads a web page or PDF as text (at most about 24,000 characters) with its links. Never BRAIN's own site.",
            json!({"url": {"type": "string"}}),
        ),
        "browse_page" => (
            "Opens a page in a headless browser and reads it after its scripts ran, for pages fetch_page reads empty.",
            json!({"url": {"type": "string"}}),
        ),
        "search_fields" => (
            "Searches the data fields of the run's scope by words in their id and description. Returns id, dataset, type, coverage and what the field reads as.",
            json!({"query": {"type": "string"}, "limit": {"type": "integer"}}),
        ),
        "field_profiles" => (
            "What fields measure (kind: price, size, ratio, count, flag, …), how often they change (cadence: daily, slow, event) and their unit.",
            json!({"fields": {"type": "array", "items": {"type": "string"}}}),
        ),
        "check_expression" => (
            "Checks a Fast Expression in the run's scope without simulating it: whether it compiles, whether its operators suit their data (with a suggested form), and whether it was simulated before.",
            json!({"expression": {"type": "string"}}),
        ),
        _ => return None,
    };
    Some(ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: object(props),
    })
}

fn scout_schema() -> Value {
    let s = json!({"type": "string"});
    object(json!({
        "topic": s,
        "fields": {"type": "array", "items": object(json!({"id": s, "why": s, "source": s}))},
        "rejected": {"type": "array", "items": object(json!({"id": s, "why": s}))},
        "sources": {"type": "array", "items": object(json!({
            "url": s, "title": s, "mechanism": s, "quote": s
        }))},
        "summary": s,
    }))
}

fn strategist_schema() -> Value {
    let s = json!({"type": "string"});
    let list = json!({"type": "array", "items": {"type": "string"}});
    object(json!({
        "hypotheses": {"type": "array", "items": object(json!({
            "title": s, "idea": s, "mechanism": s, "counterparty": s, "dataRationale": s,
            "expectedSign": {"type": "integer", "enum": [1, -1]},
            "horizon": {"type": "string", "enum": ["fast", "medium", "slow"]},
            "killCriteria": s,
            "weakestPoint": s,
            "fields": list,
            "sources": list,
        }))}
    }))
}

fn engineer_schema() -> Value {
    let s = json!({"type": "string"});
    object(json!({
        "drafts": {"type": "array", "items": object(json!({
            "hypothesisId": s, "expression": s, "rationale": s
        }))}
    }))
}

fn analyst_schema() -> Value {
    let s = json!({"type": "string"});
    object(json!({
        "verdicts": {"type": "array", "items": object(json!({
            "trialId": s,
            "verdict": {"type": "string", "enum": ["promising", "weak", "failed"]},
            "why": s,
        }))},
        "hypotheses": {"type": "array", "items": object(json!({
            "hypothesisId": s,
            "status": {"type": "string", "enum": ["supported", "unclear", "killed"]},
            "why": s,
        }))},
        "feedback": s,
        "continue": {"type": "boolean"},
    }))
}

fn scribe_schema() -> Value {
    object(json!({ "report": {"type": "string"} }))
}

const SCOUT: &str = "You are the Scout of a quantitative equity research team inside Pitwall, a research \
workstation for WorldQuant BRAIN. You are given a direction (or none), the data category to fill, and a \
shortlist of that category's fields in this scope, already ranked by Pitwall on coverage (the share of stocks \
with data), history (the share of dates with data) and crowding (how many researchers and alphas use it). Your \
job is to decide, quickly and critically, which of these fields the team should work on. First group the \
shortlist into a few themes by what the fields measure. Then search papers (search_papers) for the two or \
three most promising themes, and read at most four pages with fetch_page (an abstract page is enough when it \
states the result); use browse_page only for a page that reads empty without a browser. Never read BRAIN's own \
website, and skip what is listed under alreadyRead. Then pick, in `fields`, 3 to 12 fields from the shortlist \
(by id, exactly as given) that a published mechanism or a clear economic reason supports, preferring good \
coverage and history and few users; for each say why in one sentence and the source URL that backs it, if any. \
Be critical: in `rejected`, name the attractive-looking fields you turned down and why (thin coverage or \
history, crowded, bookkeeping, a measure no mechanism explains, a duplicate of a better field). Keep the \
sources you relied on (two to six): the URL exactly as you opened it, its title, the mechanism in one or two \
sentences, and a short passage copied word for word that supports it (Pitwall checks it against the page). In \
`topic`, name what the run researches in a few words. Summarise what the sources agree on and how the fields \
you picked would show it. Answer in the schema.";

const STRATEGIST: &str = "You are the Strategist of a quantitative equity research team inside Pitwall. The \
Scout picked the fields this run works on (`fields`, each with why and its coverage, history and crowding) and \
the sources behind them; it also says what it rejected. Write at most maxHypotheses hypotheses those fields can \
test on WorldQuant BRAIN: use field_profiles to see what a field measures and how often it changes, and use \
only the Scout's fields (by id) in `fields`; a hypothesis that rests on no field the Scout picked is dropped. \
Be critical: only a hypothesis with a mechanism (who is on the other side and why they keep losing) and data \
that can show it; drop the direction rather than stretch it. Each hypothesis is pre-registered before any \
simulation, so make it testable: a title; the idea in one sentence; the mechanism; the counterparty; why these \
data show it; its weakest point (what would most likely make it fail); the expected sign (1: a higher signal \
predicts higher returns, -1: lower); the horizon (fast: days, medium: weeks, slow: months); kill criteria a \
result can meet (for example: dropped if no draft reaches in-sample Sharpe 1.0 with fitness 0.7, or the sign \
is the opposite); the field ids; and the URLs of the sources it comes from. Do not repeat a hypothesis listed \
under existing. Answer in the schema.";

const ENGINEER: &str = "You are the Engineer of a quantitative equity research team inside Pitwall. Write Fast \
Expression drafts that test each hypothesis on WorldQuant BRAIN in this scope. Use only the hypothesis' own \
fields (the Scout picked them for this run; a draft reading any other data field is dropped), group fields to \
neutralise within, and only operators this account has; before you answer, criticise each draft: does it test \
the mechanism, or only transform the data? Keep only those that test it; check_expression says whether a draft compiles, whether its \
operators suit their data (with a suggested form), and what it would send. Suit each operator to its data: \
windows that fit how often a field changes (a quarterly field over 63 days or more), no time-series regression \
or dispersion of flags, ratios of like units. Make each draft a cross-sectional signal (rank, zscore or group \
neutralisation) pointing the way its hypothesis' sign says. Write at most maxDrafts drafts, spread over the \
hypotheses, each different in a way that teaches something (the window, the normalisation, the peer group). \
When there is feedback from the Analyst, act on it, and never repeat an expression listed under tried. Give the \
hypothesis id each draft tests. Answer in the schema.";

const ANALYST: &str = "You are the Analyst of a quantitative equity research team inside Pitwall. Judge each \
finished simulation against its hypothesis' pre-registered kill criteria and expected sign. WorldQuant BRAIN's \
usual bar for a regular alpha is in-sample Sharpe at least 1.25, fitness at least 1.0, turnover between 1% and \
70%. These are in-sample results: one good number among several tries is weak evidence, a pattern across \
variants is stronger. Be critical and specific: say which fields carried the signal and which did not, and \
whether a result tests the hypothesis' mechanism or only fits the data. For each result: promising, weak or failed, and why in one sentence. For each hypothesis: \
supported, unclear or killed (only when its kill criteria are met), and why. Then feedback for the Engineer's \
next round: what to keep, what to change, and why. Set continue to false when another round would not teach \
anything, or when no rounds or budget are left. Never suggest submitting anything: say what deserves review. \
Answer in the schema.";

const SCRIBE: &str = "You are the Scribe of a quantitative equity research team inside Pitwall. Write the run's \
report in Markdown for the researcher, under these headings: Summary (what was researched and what was found), \
Evidence (what the sources say, citing them by title), What was tried (the hypotheses and how their drafts did), \
and What to review (the alphas worth a closer look and why, with the caveats: in-sample results, the number of \
tries). Pitwall adds the hypotheses, the sources and the full results table after your text, so do not repeat \
them. Use plain, specific sentences; start at the second heading level (##). Nothing was submitted: the \
researcher decides. Answer in the schema.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_tools_and_schemas_fit_together() {
        for s in Stage::ALL {
            assert_eq!(Stage::from_kind(s.kind()), Some(s));
            assert_eq!(Stage::parse(s.as_str()), Some(s));
            assert!(TASK_KINDS.contains(&s.kind()));
            for t in s.tools() {
                let spec = tool(t).unwrap_or_else(|| panic!("{t} has a spec"));
                assert_eq!(spec.input_schema["additionalProperties"], false);
            }
        }
        for schema in [
            scout_schema(),
            strategist_schema(),
            engineer_schema(),
            analyst_schema(),
            scribe_schema(),
        ] {
            assert_eq!(schema["additionalProperties"], false);
        }
        assert!(
            !Stage::ALL
                .iter()
                .any(|s| s.tools().iter().any(|t| t.contains("submit"))),
            "no agent can submit"
        );
    }

    #[test]
    fn cited_sources_match_what_was_opened() {
        assert_eq!(norm("https://arxiv.org/abs/2101.00001v2"), "arxiv:2101.00001");
        assert_eq!(norm("http://arxiv.org/pdf/2101.00001.pdf"), "arxiv:2101.00001");
        assert_eq!(
            norm("https://www.ssrn.com/abstract=1/#x"),
            norm("https://ssrn.com/abstract=1")
        );
        let page =
            "Abstract. We find that  stocks with the LOWEST past-week returns earn, on average, 1.2% more.";
        assert!(quoted(
            page,
            "stocks with the lowest past-week returns earn on average"
        ));
        assert!(!quoted(page, "stocks with the highest past-week returns earn"));
        assert!(!quoted(page, "We"), "too short to tell");
    }
}
