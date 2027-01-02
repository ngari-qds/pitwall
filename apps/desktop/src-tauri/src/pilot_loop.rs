use crate::core::{CmdResult, CommandError, Core};
use pw_store::Store;
use pw_store::campaigns::{RunStatus, Stage};
use pw_store::catalog::ScopeKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tauri::State;

const KEY: &str = "research.pilot.loop.v1";
const MAX_ROUNDS: usize = 3;
const MAX_SIMS: u32 = 25;
static CONTROL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Method {
    SingleField,
    CrossDataset,
    LowTurnover,
}

impl Method {
    fn terms(self) -> &'static str {
        match self {
            Self::SingleField => "single-field",
            Self::CrossDataset => "cross-dataset",
            Self::LowTurnover => "low turnover single-field",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Source,
    SourcePending,
    Design,
    StrategistPending,
    Dispatch,
    Running,
    Review,
    AnalystPending,
    Complete,
    Stopped,
    Failed,
}

impl Phase {
    fn terminal(self) -> bool {
        matches!(self, Self::Complete | Self::Stopped | Self::Failed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Round {
    mission_id: String,
    method: Method,
    reserved: u32,
    used: u32,
    tested: u32,
    trusted: u32,
    shortlist: u32,
    best_sharpe: Option<f64>,
    median_turnover: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoopRun {
    id: String,
    goal: String,
    scope: ScopeKey,
    limit: u32,
    rounds: usize,
    use_model: bool,
    #[serde(default)]
    comparison: bool,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    sources: Vec<Source>,
    phase: Phase,
    paused: bool,
    method: Method,
    mission_id: Option<String>,
    events: Vec<String>,
    completed: Vec<Round>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Source {
    title: String,
    url: String,
    excerpt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Charter {
    goal: String,
    scope: ScopeKey,
    limit: u32,
    rounds: usize,
    use_model: bool,
    #[serde(default)]
    comparison: bool,
    source_url: Option<String>,
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

fn read(store: &Store) -> CmdResult<Option<LoopRun>> {
    store
        .meta(KEY)?
        .map(|body| serde_json::from_str(&body).map_err(|e| invalid(e.to_string())))
        .transpose()
}

fn persist(store: &Store, run: &LoopRun) -> CmdResult<()> {
    let body = serde_json::to_string(run).map_err(|e| invalid(e.to_string()))?;
    Ok(store.set_meta(KEY, &body)?)
}

fn remaining(run: &LoopRun) -> u32 {
    // The entire approved budget for each prior mission stays reserved. Reuse and
    // interruptions cannot make a later mission spend the same allocation twice.
    run.limit
        .saturating_sub(run.completed.iter().map(|round| round.reserved).sum())
}

fn next_round_limit(run: &LoopRun) -> u32 {
    remaining(run).div_ceil((run.rounds.saturating_sub(run.completed.len())).max(1) as u32)
}

fn next_method(run: &LoopRun) -> Option<Method> {
    let preferred = if run
        .completed
        .last()
        .and_then(|r| r.median_turnover)
        .is_some_and(|n| n > 0.30)
    {
        [Method::LowTurnover, Method::CrossDataset, Method::SingleField]
    } else {
        [Method::CrossDataset, Method::SingleField, Method::LowTurnover]
    };
    preferred
        .into_iter()
        .find(|m| !run.completed.iter().any(|r| r.method == *m))
}

fn finish(run: &mut LoopRun, phase: Phase, message: impl Into<String>) {
    run.phase = phase;
    run.events.push(message.into());
}

fn choose_follow_up(run: &mut LoopRun, suggested: Option<Method>) {
    if run.comparison && run.completed.last().is_some_and(|round| round.tested == 0) {
        finish(
            run,
            Phase::Complete,
            "No scored simulations were returned. A measured comparison requires a baseline.",
        );
    } else if !run.comparison && run.completed.last().is_some_and(|round| round.shortlist > 0) {
        finish(
            run,
            Phase::Complete,
            "A trusted shortlist entry is ready for review.",
        );
    } else if remaining(run) == 0 || run.completed.len() >= run.rounds {
        finish(
            run,
            Phase::Complete,
            "Reached the approved research limit. Review the saved results.",
        );
    } else if let Some(method) = suggested
        .filter(|m| !run.completed.iter().any(|r| r.method == *m))
        .or_else(|| next_method(run))
    {
        run.method = method;
        run.mission_id = None;
        run.phase = Phase::Dispatch;
        let basis = run
            .completed
            .last()
            .map(|r| {
                let turnover = r.median_turnover.map_or_else(
                    || "turnover unavailable".to_owned(),
                    |n| format!("median trusted turnover {:.1}%", n * 100.0),
                );
                format!(
                    "round {}: {} scored, {} trusted, {turnover}",
                    run.completed.len(),
                    r.tested,
                    r.trusted
                )
            })
            .unwrap_or_default();
        run.events.push(format!(
            "Next round tests {}. Decision used {basis}.",
            method.terms()
        ));
    } else {
        finish(
            run,
            Phase::Complete,
            "No distinct follow-up is available in this charter.",
        );
    }
}

fn source_of(page: &pw_auto::web::Page) -> Source {
    Source {
        title: pw_auto::web::clip(&page.title, 160),
        url: page.url.clone(),
        excerpt: pw_auto::web::clip(&page.text, 1_600),
    }
}

fn next_source(page: &pw_auto::web::Page, goal: &str) -> Option<String> {
    let base = reqwest::Url::parse(&page.url).ok()?;
    let goal = goal.to_ascii_lowercase();
    let terms: Vec<_> = goal
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.len() >= 5)
        .take(12)
        .collect();
    page.links
        .iter()
        .filter_map(|link| {
            let url = reqwest::Url::parse(link).ok()?;
            if url.origin() != base.origin()
                || url.path() == base.path()
                || url.query().is_some()
                || url.fragment().is_some()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            let path = url.path().to_ascii_lowercase();
            let score = terms.iter().filter(|term| path.contains(**term)).count();
            (score > 0).then(|| (score, url.to_string()))
        })
        .max_by(|(a, left), (b, right)| a.cmp(b).then_with(|| right.cmp(left)))
        .map(|(_, url)| url)
}

async fn browser_sources(core: &Core, root: String, goal: &str) -> CmdResult<Vec<Source>> {
    let first = core.read_public_page(root).await?;
    let mut sources = vec![source_of(&first)];
    if let Some(url) = next_source(&first, goal) {
        if let Ok(second) = core.read_public_page(url).await {
            sources.push(source_of(&second));
        }
    }
    Ok(sources)
}

fn evidence(store: &Store, run: &LoopRun, mission_id: &str) -> CmdResult<Round> {
    let mission = store.mission(mission_id)?;
    let plan = pw_auto::spec::MissionPlan::from_value(&mission.plan).map_err(|e| invalid(e.to_string()))?;
    let reserved = plan
        .campaigns
        .iter()
        .map(|campaign| campaign.spec.budget.sims)
        .sum::<u64>();
    let mut result = Round {
        mission_id: mission_id.into(),
        method: run.method,
        reserved: u32::try_from(reserved).unwrap_or(u32::MAX),
        used: 0,
        tested: 0,
        trusted: 0,
        shortlist: 0,
        best_sharpe: None,
        median_turnover: None,
    };
    let mut seen = std::collections::HashSet::new();
    let mut turnover = Vec::new();
    for campaign in store.campaigns(Some(mission_id), false)? {
        result.used = result
            .used
            .saturating_add(u32::try_from(campaign.sims_used).unwrap_or_default());
        for candidate in store.candidates(&campaign.id, &[], Some(500))? {
            let Some(id) = candidate.alpha_id else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(alpha) = store.alpha(&id) else { continue; };
            let Some(settings) = alpha.settings else { continue; };
            if settings.instrument_type != run.scope.instrument_type || settings.region != run.scope.region
                || settings.delay != run.scope.delay || settings.universe != run.scope.universe {
                continue;
            }
            let Some(stats) = alpha.in_sample else { continue; };
            result.tested += 1;
            if pw_auto::judge::unreliable(&stats).is_some()
                || stats.checks.iter().any(|check| {
                    let name = check.name.to_ascii_uppercase();
                    name.contains("NOT")
                        && name.contains("TRUSTED")
                        && !matches!(check.result.as_deref(), Some("PASS" | "IGNORE" | "WAIVED"))
                })
            {
                continue;
            }
            result.trusted += 1;
            if matches!(
                candidate.stage,
                Stage::Shortlisted | Stage::Described | Stage::Submitted
            ) {
                result.shortlist += 1;
            }
            if let Some(sharpe) = stats.sharpe.filter(|n| n.is_finite()) {
                if result.best_sharpe.is_none_or(|old| sharpe > old) {
                    result.best_sharpe = Some(sharpe);
                }
            }
            if let Some(n) = stats.turnover.filter(|n| n.is_finite()) {
                turnover.push(n);
            }
        }
    }
    turnover.sort_by(f64::total_cmp);
    result.median_turnover = turnover.get(turnover.len() / 2).copied();
    Ok(result)
}

#[tauri::command]
pub(crate) async fn pilot_loop(
    core: State<'_, Arc<Core>>,
    charter: Option<Charter>,
    command: Option<String>,
) -> CmdResult<Option<LoopRun>> {
    crate::require_feature("research-pilot")?;
    let _serial = CONTROL.lock().await;
    let (_, store) = core.gate().await?;
    let mut state = read(&store)?;
    if let Some(charter) = charter {
        if state.as_ref().is_some_and(|run| !run.phase.terminal()) {
            return Err(invalid("Stop the active charter before making another."));
        }
        let goal = charter.goal.trim();
        if goal.chars().count() > 180
            || !(1..=MAX_SIMS).contains(&charter.limit)
            || !(1..=MAX_ROUNDS).contains(&charter.rounds)
            || charter.limit < charter.rounds as u32
            || !store.scope_has_fields(&charter.scope)?
        {
            return Err(invalid(
                "Choose a mounted scope, 1–3 rounds, and 1–25 simulations with at least one per round.",
            ));
        }
        let source_url = charter
            .source_url
            .map(|url| url.trim().to_owned())
            .filter(|url| !url.is_empty());
        if let Some(url) = &source_url {
            let parsed =
                reqwest::Url::parse(url).map_err(|_| invalid("Enter a public HTTP or HTTPS URL."))?;
            if url.chars().count() > 2_000
                || !matches!(parsed.scheme(), "http" | "https")
                || !parsed.username().is_empty()
                || parsed.password().is_some()
            {
                return Err(invalid("Enter a public URL without credentials."));
            }
        }
        let run = LoopRun {
            id: pw_store::new_id(),
            goal: if goal.is_empty() {
                "Find a parsimonious, economically plausible signal in this scope.".into()
            } else {
                goal.into()
            },
            scope: charter.scope,
            limit: charter.limit,
            rounds: charter.rounds,
            use_model: charter.use_model,
            comparison: charter.comparison,
            phase: if source_url.is_some() {
                Phase::Source
            } else {
                Phase::Design
            },
            source_url,
            sources: Vec::new(),
            paused: false,
            method: Method::SingleField,
            mission_id: None,
            events: vec!["Research charter approved. The normal simulation governor applies.".into()],
            completed: Vec::new(),
        };
        persist(&store, &run)?;
        return Ok(Some(run));
    }
    if let Some(command) = command {
        let run = state
            .as_mut()
            .ok_or_else(|| invalid("There is no Pilot charter."))?;
        if run.phase.terminal() {
            return Err(invalid("This charter has already ended."));
        }
        if let Some(id) = &run.mission_id {
            let status = store.mission(id)?.status;
            let applies = matches!(
                (command.as_str(), status),
                ("pause", RunStatus::Running)
                    | ("resume", RunStatus::Paused)
                    | ("stop", RunStatus::Running | RunStatus::Paused)
            );
            if applies {
                core.mission_action(id, &command).await?;
            }
        }
        match command.as_str() {
            "pause" => {
                run.paused = true;
                run.events.push("Paused by the researcher.".into());
            }
            "resume" => {
                run.paused = false;
                run.events.push("Resumed from the last checkpoint.".into());
            }
            "stop" => finish(
                run,
                Phase::Stopped,
                "Stopped by the researcher. Saved results are retained.",
            ),
            _ => return Err(invalid("Unknown Pilot control.")),
        }
        persist(&store, run)?;
    }
    Ok(state)
}

impl Core {
    pub(crate) async fn run_pilot(self: Arc<Self>) {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if let Err(error) = self.pilot_step().await {
                tracing::warn!("Pilot checkpoint: {}", error.message);
            }
        }
    }

    async fn pilot_step(&self) -> CmdResult<()> {
        let serial = CONTROL.lock().await;
        let Ok((cap, store)) = self.gate().await else {
            return Ok(());
        };
        let Some(mut run) = read(&store)? else {
            return Ok(());
        };
        if run.paused || run.phase.terminal() {
            return Ok(());
        }
        match run.phase {
            Phase::Source => {
                let source = run
                    .source_url
                    .clone()
                    .ok_or_else(|| invalid("Missing approved source."))?;
                run.phase = Phase::SourcePending;
                persist(&store, &run)?;
                let account = cap.user_id().to_owned();
                drop(serial);
                let result = browser_sources(self, source, &run.goal).await;
                let _serial = CONTROL.lock().await;
                let Ok((current, _)) = self.gate().await else {
                    return Ok(());
                };
                if current.user_id() != account {
                    return Ok(());
                }
                let Some(mut saved) = read(&store)? else {
                    return Ok(());
                };
                if saved.id != run.id || saved.paused || saved.phase != Phase::SourcePending {
                    return Ok(());
                }
                match result {
                    Ok(sources) => {
                        saved.events.push(format!(
                            "The browser recorded {} public source pages.",
                            sources.len()
                        ));
                        saved.sources = sources;
                    }
                    Err(_) => saved.events.push(
                        "The approved site could not be read. Continued without source evidence.".into(),
                    ),
                }
                saved.phase = Phase::Design;
                persist(&store, &saved)?;
                return Ok(());
            }
            Phase::SourcePending => {
                run.phase = Phase::Design;
                run.events.push(
                    "The interrupted source read was left incomplete. Continued without source evidence."
                        .into(),
                );
            }
            Phase::Design | Phase::Review if run.use_model => {
                let design = run.phase == Phase::Design;
                let expected = if design {
                    Phase::StrategistPending
                } else {
                    Phase::AnalystPending
                };
                run.phase = expected;
                persist(&store, &run)?;
                let account = cap.user_id().to_owned();
                self.ensure_crew(&account, &store, false).await;
                let crew = self.research().crew.get();
                drop(serial);
                let facts = json!({"goal":run.goal, "scope":run.scope, "simulationsRemaining":remaining(&run), "results":run.completed, "sourceEvidence":run.sources});
                let recommendation = crew
                    .pilot_specialist(if design { "strategist" } else { "analyst" }, &facts)
                    .await;
                let _serial = CONTROL.lock().await;
                let Ok((current, _)) = self.gate().await else {
                    return Ok(());
                };
                if current.user_id() != account {
                    return Ok(());
                }
                let Some(mut saved) = read(&store)? else {
                    return Ok(());
                };
                if saved.id != run.id || saved.paused || saved.phase != expected {
                    return Ok(());
                }
                let method = recommendation
                    .as_ref()
                    .and_then(|answer| serde_json::from_value(answer["method"].clone()).ok());
                let name = if design { "Strategist" } else { "Analyst" };
                saved.events.push(if method.is_some() {
                    format!("{name} returned a valid method recommendation.")
                } else {
                    format!("{name} was unavailable or returned an invalid method. Continued with rules.")
                });
                if design {
                    saved.method = method.unwrap_or(Method::SingleField);
                    saved.phase = Phase::Dispatch;
                } else {
                    choose_follow_up(&mut saved, method);
                }
                persist(&store, &saved)?;
                return Ok(());
            }
            Phase::Design | Phase::StrategistPending => {
                run.phase = Phase::Dispatch;
                run.events.push("Rules selected a single-field control.".into());
            }
            Phase::Dispatch => {
                let marker = format!("Pilot {} round {}", run.id, run.completed.len() + 1);
                // The intent marker recovers a draft created just before an interruption.
                let category = ["fundamental", "analyst", "news", "model", "price volume"]
                    .into_iter()
                    .find(|term| run.goal.to_ascii_lowercase().contains(term))
                    .unwrap_or_default();
                let goal = format!("{marker} · {} {category}", run.method.terms());
                let found = store.missions(false)?.into_iter().find(|m| m.intent == goal);
                let mission = match found {
                    Some(mission) => mission,
                    None => match self
                        .quota_experiment(goal, run.scope.clone(), next_round_limit(&run))
                        .await
                    {
                        Ok(detail) => detail.mission,
                        Err(error) => {
                            finish(
                                &mut run,
                                Phase::Failed,
                                format!("Could not plan this round. {}", error.message),
                            );
                            persist(&store, &run)?;
                            return Ok(());
                        }
                    },
                };
                run.mission_id = Some(mission.id.clone());
                // Persist the draft before dispatch so restart cannot start it twice.
                persist(&store, &run)?;
                if mission.status == RunStatus::Draft {
                    let plan = pw_auto::spec::MissionPlan::from_value(&mission.plan)
                        .map_err(|e| invalid(e.to_string()))?;
                    let planned: u64 = plan.campaigns.iter().map(|c| c.spec.budget.sims).sum();
                    if planned == 0
                        || planned > u64::from(next_round_limit(&run))
                        || plan.campaigns.iter().any(|c| {
                            let scope = &c.spec.scope;
                            !c.spec.settings_plan.is_same() || !c.spec.sweep.is_empty()
                                || c.spec.refine.enabled || scope.region != run.scope.region
                                || scope.delay != run.scope.delay
                                || scope.universe != run.scope.universe
                                || scope.instrument_type != run.scope.instrument_type
                        })
                    {
                        finish(
                            &mut run,
                            Phase::Failed,
                            "The draft no longer matches the approved charter.",
                        );
                        persist(&store, &run)?;
                        return Ok(());
                    }
                    if let Err(error) = self.mission_start(&mission.id).await {
                        finish(
                            &mut run,
                            Phase::Failed,
                            format!("Could not start this round. {}", error.message),
                        );
                        persist(&store, &run)?;
                        return Ok(());
                    }
                }
                run.phase = Phase::Running;
                run.events.push(format!(
                    "Started round {} with {}.",
                    run.completed.len() + 1,
                    run.method.terms()
                ));
            }
            Phase::Running => {
                let id = run
                    .mission_id
                    .as_deref()
                    .ok_or_else(|| invalid("Pilot round has no saved mission."))?;
                let mission = store.mission(id)?;
                if matches!(
                    mission.status,
                    RunStatus::Draft | RunStatus::Running | RunStatus::Paused
                ) && mission.deleted_at.is_none()
                {
                    return Ok(());
                }
                if mission.status != RunStatus::Completed || mission.deleted_at.is_some() {
                    finish(
                        &mut run,
                        Phase::Stopped,
                        "The active experiment was interrupted. Review its results before starting another charter.",
                    );
                } else {
                    let round = evidence(&store, &run, id)?;
                    run.events.push(format!(
                        "Round {} recorded {} scored, {} trusted, and {} shortlisted results.",
                        run.completed.len() + 1,
                        round.tested,
                        round.trusted,
                        round.shortlist
                    ));
                    run.completed.push(round);
                    run.phase = Phase::Review;
                }
            }
            Phase::Review | Phase::AnalystPending => choose_follow_up(&mut run, None),
            Phase::Complete | Phase::Failed | Phase::Stopped => return Ok(()),
        }
        persist(&store, &run)
    }
}

#[tauri::command]
pub(crate) async fn pilot_model_check(core: State<'_, Arc<Core>>) -> CmdResult<Vec<Value>> {
    crate::require_feature("research-pilot")?;
    let (cap, store) = core.gate().await?;
    core.ensure_crew(cap.user_id(), &store, false).await;
    let crew = core.research().crew.get();
    let mut report = Vec::new();
    let fixture = json!({
        "goal": "Compare a single factor with a slower version in a synthetic test.",
        "scope": {"region":"USA","delay":1,"universe":"TOP3000"},
        "simulationsRemaining": 3,
        "results": [{"tested": 3, "trusted": 2, "shortlist": 0, "medianTurnover": 0.41}]
    });
    for role in ["strategist", "analyst"] {
        let result = crew.pilot_specialist(role, &fixture).await;
        let answer = result
            .as_ref()
            .filter(|value| serde_json::from_value::<Method>(value["method"].clone()).is_ok());
        report.push(json!({
            "role": role,
            "method": answer.and_then(|value| value["method"].as_str()),
            "provider": answer.and_then(|value| value["provider"].as_str()),
            "model": answer.and_then(|value| value["model"].as_str()),
        }));
    }
    Ok(report)
}

#[tauri::command]
pub(crate) async fn pilot_read_page(
    core: State<'_, Arc<Core>>,
    url: String,
) -> CmdResult<pw_auto::web::Page> {
    crate::require_feature("research-pilot")?;
    if url.chars().count() > 2_000 {
        return Err(invalid("Enter a public URL of up to 2,000 characters."));
    }
    core.read_public_page(url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_follow_up_stays_on_the_approved_origin() {
        let page = pw_auto::web::Page {
            url: "https://research.example.org/start".into(),
            title: "Research".into(),
            text: "Public evidence".into(),
            links: vec![
                "https://elsewhere.example.org/turnover-study".into(),
                "https://research.example.org/turnover-study?session=example".into(),
                "https://research.example.org/calendar".into(),
                "https://research.example.org/turnover-study".into(),
            ],
            via: "fetch",
        };
        assert_eq!(
            next_source(&page, "Explain turnover").as_deref(),
            Some("https://research.example.org/turnover-study")
        );
        assert!(next_source(&page, "Explain coverage").is_none());
    }

    #[test]
    fn follow_up_uses_evidence_and_never_reuses_reserved_budget() {
        let mut run = LoopRun {
            id: "test".into(),
            goal: "".into(),
            scope: ScopeKey::new("EQUITY", "USA", 1, "TOP3000"),
            limit: 8,
            rounds: 3,
            use_model: false,
            comparison: false,
            source_url: None,
            sources: Vec::new(),
            phase: Phase::Review,
            paused: false,
            method: Method::SingleField,
            mission_id: None,
            events: vec![],
            completed: vec![Round {
                mission_id: "one".into(),
                method: Method::SingleField,
                reserved: 3,
                used: 1,
                tested: 1,
                trusted: 1,
                shortlist: 0,
                best_sharpe: Some(1.2),
                median_turnover: Some(0.5),
            }],
        };
        choose_follow_up(&mut run, Some(Method::SingleField));
        assert_eq!(run.method, Method::LowTurnover);
        assert_eq!(remaining(&run), 5);
        assert_eq!(next_round_limit(&run), 3);
        run.completed[0].shortlist = 1;
        choose_follow_up(&mut run, None);
        assert_eq!(run.phase, Phase::Complete);
        run.comparison = true;
        choose_follow_up(&mut run, None);
        assert_eq!(run.phase, Phase::Dispatch);
        assert!(
            run.events
                .last()
                .unwrap()
                .contains("median trusted turnover 50.0%")
        );

        run.completed[0].tested = 0;
        choose_follow_up(&mut run, None);
        assert_eq!(run.phase, Phase::Complete);
        assert!(run.events.last().unwrap().contains("No scored simulations"));
    }
}
