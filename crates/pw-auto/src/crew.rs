//! The Pit Crew (ADR-0016): role agents with deterministic fallbacks.
//!
//! [`Crew`] is what the engine calls at each stage. [`RuleCrew`] is the deterministic crew that
//! always works; `crate::ai::AiCrew` puts an AI provider in front of it and falls back to it on any
//! failure or invalid answer.

use async_trait::async_trait;
use pw_brain::Alpha;
use pw_store::Store;
use pw_store::campaigns::Candidate;
use pw_store::knowledge::Archetype;
use serde::{Deserialize, Serialize};

use crate::archetypes::CANONICAL_WINDOWS;
use crate::generator::Proposal;
use crate::spec::{CampaignSpec, MissionPlan};

/// An expression the Engineer wrote, before the engine validates and fingerprints it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub expression: String,
    pub rationale: String,
    /// The structure class the Engineer meant (`singleField`, `singleDataset`, `crossDataset`).
    #[serde(default)]
    pub structure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub approve: bool,
    pub reason: String,
}

/// A refinement the Analyst asks for: a new expression, new settings, or both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Refinement {
    pub expression: String,
    /// Overrides on the campaign's simulation settings (for example `{"neutralization": "SUBINDUSTRY"}`).
    pub settings: serde_json::Value,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonDraft {
    pub statement: String,
    pub evidence: serde_json::Value,
    pub scope: serde_json::Value,
}

/// What an SPC prompt's run gave.
#[derive(Debug, Clone, PartialEq)]
pub struct SpcRun {
    /// The answer, as a JSON array of positions.
    pub text: String,
    pub provider: String,
    pub model: String,
    /// Web searches it ran (0 when it did not search).
    pub searches: u64,
    /// Whether it could search at all.
    pub searched: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcModel {
    pub provider: String,
    pub model: String,
    pub can_search: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicResearch {
    pub provider: String,
    pub model: String,
    pub searches: u64,
    pub report: serde_json::Value,
}

/// What the engine asks of the crew. Every method has a sensible answer without AI.
#[async_trait]
pub trait Crew: Send + Sync {
    /// Who is on the crew, for the journal (`"rules"` or `"<provider>:<model>"`).
    fn name(&self) -> String;
    /// Who answered the last call: an agent, or `"rules"` when the deterministic fallback did.
    fn answered_by(&self) -> String {
        self.name()
    }
    /// Decision records since the last call (role, model, prompt version, tokens, or the reason a
    /// fallback was used), for the journal.
    fn take_decisions(&self) -> Vec<serde_json::Value> {
        Vec::new()
    }
    /// Strategist: a mission plan for an intent (empty: recommend).
    async fn plan(&self, store: &Store, intent: &str) -> pw_store::Result<(MissionPlan, String)>;
    /// Messages for the board since the last call (the engine posts them in the right thread).
    fn take_messages(&self) -> Vec<pw_store::crew::NewMessage> {
        Vec::new()
    }
    /// Engineer: extra candidates for a wave, beyond the generator's. `thread` is the campaign's
    /// conversation, where the Scrutineer's critiques and your notes are.
    async fn propose(
        &self,
        thread: &str,
        spec: &CampaignSpec,
        archetypes: &[Archetype],
        fields: &[String],
        n: usize,
    ) -> Vec<Draft>;
    /// Engineer, on your request ("Write with AI"): drafts written from your idea for one scope.
    /// `kind` is `alpha` (Fast Expressions), or `superalpha` (each draft's expression is
    /// `selection: …\ncombo: …`). `Err` says why it could not.
    async fn write(
        &self,
        _kind: &str,
        _spec: &CampaignSpec,
        _idea: &str,
        _fields: &[String],
        _n: usize,
    ) -> Result<Vec<Draft>, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Analyst, on your request: explains a simulated alpha from the facts given (its numbers,
    /// BRAIN's checks and the rules' findings) and proposes rewrites. `Err` says why it could not.
    async fn explain(&self, _facts: &serde_json::Value) -> Result<crate::explain::AiExplanation, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Strategist, on your request: reads a potential alpha's expression (with its operators' and
    /// fields' descriptions in `facts`) and writes the hypothesis it implies — `title`, `idea`,
    /// `mechanism`, `counterparty`, `dataRationale` and `expectedSign` — so a promising trial that
    /// ran without one can be filed and re-simulated under it. `Err` says why it could not.
    async fn hypothesis(&self, _facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Strategist, on your request: the write-up of a passing alpha (`facts` holds its steps, the
    /// operators' and fields' descriptions and its settings): `stepNames`, `title`, `hypothesis`,
    /// `implementation`, `idea`, `dataRationale` and `operatorRationale`. Checked before it is used.
    async fn writeup(&self, _facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Engineer, on your request: a Fast Expression written as a BRAIN Python alpha, from BRAIN's
    /// five-part prompt (the expression, its operators' and fields' descriptions, the Python alpha
    /// rules and a worked example). Returns the code and notes; it is checked before it is shown.
    async fn translate_python(&self, _facts: &serde_json::Value) -> Result<(String, String), String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Engineer: new Python alphas (name, idea, code) from the matrix fields in `facts`.
    async fn draft_python(
        &self,
        _facts: &serde_json::Value,
    ) -> Result<Vec<(String, String, String)>, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Engineer: a new SPC prompt unlike those in `facts` (`name`, `thesis`, `region`, `sector`,
    /// `frequency`, `weight`, `promptText`).
    async fn community_write(&self, _facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("Enable an available text provider in Settings → AI & crew.".into())
    }
    async fn spc_write(&self, _facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Engineer, standing in for the competition's model: runs an SPC prompt (searching the web
    /// when `search` and its provider can) and returns its answer as a JSON array of positions.
    /// Engineer: the reviewer pass over a drafted SPC prompt (`facts` holds `draft` and the
    /// signals the consultant's other prompts use): the corrected text and what changed.
    async fn spc_review(&self, _facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("the reviewer pass needs an AI provider (Settings → AI & crew)".into())
    }
    async fn spc_run(&self, prompt: &str, search: bool) -> Result<SpcRun, String> {
        self.spc_run_on(prompt, search, None, false).await
    }
    async fn spc_run_on(&self, _prompt: &str, _search: bool, _selected: Option<(&str, &str)>, _replay: bool) -> Result<SpcRun, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    fn spc_models(&self) -> Vec<SpcModel> {
        Vec::new()
    }
    async fn public_research(&self, _question: &str, _selected: (&str, &str), _sources: &[crate::web::Page], _search: bool) -> Result<PublicResearch, String> {
        Err("no web-enabled AI provider is connected".into())
    }
    /// Whether the Engineer's provider can search the web for an SPC run.
    fn spc_can_search(&self) -> bool {
        false
    }
    /// Engineer: the GICS sector of each company in `companies` (`[{isin, ticker, name}]`), as
    /// `{"isin": "sector"}`.
    async fn spc_sectors(
        &self,
        _companies: &serde_json::Value,
    ) -> Result<std::collections::HashMap<String, String>, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// A research agent: `role` with its own instructions, tools (run by `host`) and answer
    /// schema, searching the web through its provider when `web` and the provider can; up to
    /// `rounds` tool rounds and `budget` tokens (input and output, all rounds). Returns the answer.
    #[allow(clippy::too_many_arguments)]
    async fn research(
        &self,
        _role: crate::prompts::CrewRole,
        _system: &str,
        _tools: &[pw_ai::ToolSpec],
        _schema: serde_json::Value,
        _input: &serde_json::Value,
        _host: &dyn pw_ai::agent::ToolHost,
        _web: bool,
        _rounds: u32,
        _budget: u64,
    ) -> Result<serde_json::Value, String> {
        Err("research agents need an AI provider (Settings → AI & crew)".into())
    }
    /// Engineer: what each field measures (`kind`) and how often it changes (`cadence`), from its
    /// id, description, type and dataset category (`[{id, description, type, dataset, category}]`;
    /// catalog metadata only). Returns `(id, kind, cadence)` for the fields it judged.
    async fn profile_fields(
        &self,
        _fields: &serde_json::Value,
    ) -> Result<Vec<(String, String, String)>, String> {
        Err("no AI provider is connected (Settings → AI & crew)".into())
    }
    /// Scrutineer: one verdict per proposal, before any simulation is spent.
    async fn scrutinize(&self, spec: &CampaignSpec, proposals: &[Proposal]) -> Vec<Verdict>;
    /// Analyst: refinements for a candidate that passed the local gates.
    async fn refine(&self, spec: &CampaignSpec, candidate: &Candidate, alpha: &Alpha) -> Vec<Refinement>;
    /// Scribe: the description of a shortlisted candidate.
    async fn describe(&self, candidate: &Candidate, archetype: Option<&Archetype>) -> String;
    /// Librarian: lessons from a finished campaign's evidence.
    async fn lessons(&self, store: &Store, campaign_id: &str) -> Vec<LessonDraft>;
    /// Team Principal: a short summary of a mission's outcome.
    async fn summarise(&self, store: &Store, mission_id: &str) -> String;
    /// Team Principal: explains an Osmosis comparison. `None` leaves the deterministic reasons.
    async fn explain_osmosis(&self, _facts: &serde_json::Value) -> Option<String> {
        None
    }
    /// Team Principal: an answer to a question about your records from the numbered sources given,
    /// citing them as `[n]`. `None` leaves the sources to speak for themselves.
    async fn answer(&self, _facts: &serde_json::Value) -> Option<String> {
        None
    }
    /// Advisory answer and a suggested action ID. The desktop validates the recommendation.
    async fn pilot(&self, _facts: &serde_json::Value) -> Option<serde_json::Value> {
        None
    }
    /// Pilot specialist. A role can recommend only a method that the Pilot knows how to run.
    async fn pilot_specialist(&self, _role: &str, _facts: &serde_json::Value) -> Option<serde_json::Value> {
        None
    }
    /// Team Principal as an autopilot's coordinator: the next step from the facts given (`None`:
    /// the rules decide). The answer is checked against the autopilot's charter before it is used.
    async fn next_step(&self, _facts: &serde_json::Value) -> Option<serde_json::Value> {
        None
    }
}

/// The deterministic crew.
#[derive(Debug, Default, Clone, Copy)]
pub struct RuleCrew;

/// True when a time-series operator is given a negative window (`ts_delay(x, -1)` reads tomorrow).
/// A negated result such as `ts_delay(x, 5) * -1` is not.
fn looks_ahead(expression: &str) -> bool {
    let parsed = pw_fx::parse(expression);
    let mut ahead = false;
    for stmt in &parsed.program.stmts {
        let (pw_fx::ast::StmtKind::Assign { value, .. } | pw_fx::ast::StmtKind::Expr(value)) = &stmt.kind
        else {
            continue;
        };
        value.walk(&mut |e| {
            if let pw_fx::ast::ExprKind::Call { callee, args } = &e.kind
                && callee.name.starts_with("ts_")
                && !matches!(
                    callee.name.as_str(),
                    "ts_corr" | "ts_covariance" | "ts_regression"
                )
                && pw_fx::ast::positional(args)
                    .nth(1)
                    .and_then(|w| w.as_number())
                    .is_some_and(|w| w < 0.0)
            {
                ahead = true;
            }
        });
    }
    ahead
}

#[async_trait]
impl Crew for RuleCrew {
    fn name(&self) -> String {
        "rules".into()
    }

    async fn plan(&self, store: &Store, intent: &str) -> pw_store::Result<(MissionPlan, String)> {
        Ok((crate::recommend::plan(store, intent)?, "recommender".into()))
    }

    async fn propose(
        &self,
        _: &str,
        _: &CampaignSpec,
        _: &[Archetype],
        _: &[String],
        _: usize,
    ) -> Vec<Draft> {
        // The generator already covers the archetypes; only an AI Engineer adds new ideas.
        Vec::new()
    }

    async fn scrutinize(&self, spec: &CampaignSpec, proposals: &[Proposal]) -> Vec<Verdict> {
        proposals
            .iter()
            .map(|p| {
                if p.fields.len() > spec.max_fields {
                    Verdict {
                        approve: false,
                        reason: format!(
                            "uses {} fields; the target is at most {}",
                            p.fields.len(),
                            spec.max_fields
                        ),
                    }
                } else if p.fields.len() == 2 && p.fields[0] == p.fields[1] {
                    Verdict {
                        approve: false,
                        reason: "the same field twice".into(),
                    }
                } else if looks_ahead(&p.expression) {
                    Verdict {
                        approve: false,
                        reason: "a negative delay looks into the future".into(),
                    }
                } else {
                    Verdict {
                        approve: true,
                        reason: "structure, fields and windows are sound".into(),
                    }
                }
            })
            .collect()
    }

    async fn refine(&self, spec: &CampaignSpec, candidate: &Candidate, alpha: &Alpha) -> Vec<Refinement> {
        let mut out = Vec::new();
        // 1. Neighbouring windows on the canonical grid (plateau, not peak).
        for (from, to) in neighbour_windows(&candidate.expression) {
            out.push(Refinement {
                expression: replace_window(&candidate.expression, from, to),
                settings: serde_json::json!({}),
                reason: format!("plateau check: window {from} → {to}"),
            });
        }
        // 2. One rung up the neutralization ladder.
        let next = match spec.settings.neutralization.as_str() {
            "MARKET" => Some("SECTOR"),
            "SECTOR" => Some("INDUSTRY"),
            "INDUSTRY" => Some("SUBINDUSTRY"),
            _ => None,
        };
        if let Some(n) = next {
            out.push(Refinement {
                expression: candidate.expression.clone(),
                settings: serde_json::json!({ "neutralization": n }),
                reason: format!("neutralization ladder: {} → {n}", spec.settings.neutralization),
            });
        }
        // 3. More decay when turnover is high.
        if alpha
            .in_sample
            .as_ref()
            .and_then(|s| s.turnover)
            .is_some_and(|t| t > 0.4)
        {
            out.push(Refinement {
                expression: candidate.expression.clone(),
                settings: serde_json::json!({ "decay": (spec.settings.decay + 4).min(20) }),
                reason: "turnover above 40%: add decay".into(),
            });
        }
        out.truncate(spec.refine.max_per_survivor as usize);
        out
    }

    async fn describe(&self, candidate: &Candidate, archetype: Option<&Archetype>) -> String {
        crate::dossier::description(candidate, archetype, &[])
    }

    async fn lessons(&self, store: &Store, campaign_id: &str) -> Vec<LessonDraft> {
        let mut out = Vec::new();
        let Ok(arms) = store.arms(campaign_id) else {
            return out;
        };
        let Ok(campaign) = store.campaign(campaign_id) else {
            return out;
        };
        for arm in arms.iter().filter(|a| a.pulls >= 8) {
            let rate = arm.rewards as f64 / arm.pulls.max(1) as f64;
            if rate >= 0.25 || (rate == 0.0 && arm.pulls >= 15) {
                let (archetype, cats) = arm.arm.split_once('|').unwrap_or((&arm.arm, ""));
                out.push(LessonDraft {
                    statement: if rate > 0.0 {
                        format!("{archetype} on {cats} data reached the local gates in {:.0}% of {} tries.", rate * 100.0, arm.pulls)
                    } else {
                        format!("{archetype} on {cats} data never reached the local gates in {} tries.", arm.pulls)
                    },
                    evidence: serde_json::json!({ "campaign": campaign_id, "campaignName": campaign.name, "arm": arm.arm, "pulls": arm.pulls, "rewards": arm.rewards }),
                    scope: serde_json::json!({ "archetype": archetype, "category": cats.split('+').next().unwrap_or("") }),
                });
            }
        }
        out
    }

    async fn summarise(&self, store: &Store, mission_id: &str) -> String {
        let Ok(campaigns) = store.campaigns(Some(mission_id), false) else {
            return String::new();
        };
        let mut lines = Vec::new();
        for c in campaigns {
            let funnel = store.funnel(&c.id).unwrap_or_default();
            let shortlisted = funnel.get("shortlisted").copied().unwrap_or(0)
                + funnel.get("described").copied().unwrap_or(0);
            lines.push(format!(
                "{}: {} simulations, {} shortlisted{}",
                c.name,
                c.sims_used,
                shortlisted,
                c.stop_reason
                    .map(|r| format!(" (stopped: {r})"))
                    .unwrap_or_default()
            ));
        }
        lines.join("\n")
    }
}

/// A crew that can be replaced while campaigns run (for example when you change the AI settings);
/// each call goes to whichever crew is current.
pub struct CrewSlot {
    current: std::sync::RwLock<std::sync::Arc<dyn Crew>>,
}

impl CrewSlot {
    pub fn new(crew: std::sync::Arc<dyn Crew>) -> Self {
        Self {
            current: std::sync::RwLock::new(crew),
        }
    }

    pub fn set(&self, crew: std::sync::Arc<dyn Crew>) {
        if let Ok(mut c) = self.current.write() {
            *c = crew;
        }
    }

    pub fn get(&self) -> std::sync::Arc<dyn Crew> {
        match self.current.read() {
            Ok(c) => c.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

#[async_trait]
impl Crew for CrewSlot {
    fn name(&self) -> String {
        self.get().name()
    }
    fn answered_by(&self) -> String {
        self.get().answered_by()
    }
    fn take_decisions(&self) -> Vec<serde_json::Value> {
        self.get().take_decisions()
    }
    fn take_messages(&self) -> Vec<pw_store::crew::NewMessage> {
        self.get().take_messages()
    }
    async fn plan(&self, store: &Store, intent: &str) -> pw_store::Result<(MissionPlan, String)> {
        self.get().plan(store, intent).await
    }
    async fn propose(
        &self,
        thread: &str,
        spec: &CampaignSpec,
        archetypes: &[Archetype],
        fields: &[String],
        n: usize,
    ) -> Vec<Draft> {
        self.get().propose(thread, spec, archetypes, fields, n).await
    }
    async fn write(
        &self,
        kind: &str,
        spec: &CampaignSpec,
        idea: &str,
        fields: &[String],
        n: usize,
    ) -> Result<Vec<Draft>, String> {
        self.get().write(kind, spec, idea, fields, n).await
    }
    async fn explain(&self, facts: &serde_json::Value) -> Result<crate::explain::AiExplanation, String> {
        self.get().explain(facts).await
    }
    async fn translate_python(&self, facts: &serde_json::Value) -> Result<(String, String), String> {
        self.get().translate_python(facts).await
    }
    async fn draft_python(&self, facts: &serde_json::Value) -> Result<Vec<(String, String, String)>, String> {
        self.get().draft_python(facts).await
    }
    async fn community_write(&self, facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        self.get().community_write(facts).await
    }
    async fn spc_write(&self, facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        self.get().spc_write(facts).await
    }
    async fn spc_review(&self, facts: &serde_json::Value) -> Result<serde_json::Value, String> {
        self.get().spc_review(facts).await
    }
    async fn spc_run_on(&self, prompt: &str, search: bool, selected: Option<(&str, &str)>, replay: bool) -> Result<SpcRun, String> {
        self.get().spc_run_on(prompt, search, selected, replay).await
    }
    fn spc_models(&self) -> Vec<SpcModel> {
        self.get().spc_models()
    }
    async fn public_research(&self, question: &str, selected: (&str, &str), sources: &[crate::web::Page], search: bool) -> Result<PublicResearch, String> {
        self.get().public_research(question, selected, sources, search).await
    }
    fn spc_can_search(&self) -> bool {
        self.get().spc_can_search()
    }
    async fn spc_sectors(
        &self,
        companies: &serde_json::Value,
    ) -> Result<std::collections::HashMap<String, String>, String> {
        self.get().spc_sectors(companies).await
    }
    async fn profile_fields(
        &self,
        fields: &serde_json::Value,
    ) -> Result<Vec<(String, String, String)>, String> {
        self.get().profile_fields(fields).await
    }
    async fn research(
        &self,
        role: crate::prompts::CrewRole,
        system: &str,
        tools: &[pw_ai::ToolSpec],
        schema: serde_json::Value,
        input: &serde_json::Value,
        host: &dyn pw_ai::agent::ToolHost,
        web: bool,
        rounds: u32,
        budget: u64,
    ) -> Result<serde_json::Value, String> {
        self.get()
            .research(role, system, tools, schema, input, host, web, rounds, budget)
            .await
    }
    async fn scrutinize(&self, spec: &CampaignSpec, proposals: &[Proposal]) -> Vec<Verdict> {
        self.get().scrutinize(spec, proposals).await
    }
    async fn refine(&self, spec: &CampaignSpec, candidate: &Candidate, alpha: &Alpha) -> Vec<Refinement> {
        self.get().refine(spec, candidate, alpha).await
    }
    async fn describe(&self, candidate: &Candidate, archetype: Option<&Archetype>) -> String {
        self.get().describe(candidate, archetype).await
    }
    async fn lessons(&self, store: &Store, campaign_id: &str) -> Vec<LessonDraft> {
        self.get().lessons(store, campaign_id).await
    }
    async fn summarise(&self, store: &Store, mission_id: &str) -> String {
        self.get().summarise(store, mission_id).await
    }
    async fn explain_osmosis(&self, facts: &serde_json::Value) -> Option<String> {
        self.get().explain_osmosis(facts).await
    }
    async fn pilot_specialist(&self, role: &str, facts: &serde_json::Value) -> Option<serde_json::Value> {
        self.get().pilot_specialist(role, facts).await
    }

    async fn pilot(&self, facts: &serde_json::Value) -> Option<serde_json::Value> {
        self.get().pilot(facts).await
    }

    async fn answer(&self, facts: &serde_json::Value) -> Option<String> {
        self.get().answer(facts).await
    }
    async fn next_step(&self, facts: &serde_json::Value) -> Option<serde_json::Value> {
        self.get().next_step(facts).await
    }
}

/// `(from, to)` pairs replacing one window literal by its neighbours on the canonical grid.
pub fn neighbour_windows(expression: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for w in window_literals(expression) {
        if let Some(i) = CANONICAL_WINDOWS.iter().position(|x| *x == w) {
            if i > 0 {
                out.push((w, CANONICAL_WINDOWS[i - 1]));
            }
            if i + 1 < CANONICAL_WINDOWS.len() {
                out.push((w, CANONICAL_WINDOWS[i + 1]));
            }
        }
    }
    out.dedup();
    out
}

pub fn window_literals(expression: &str) -> Vec<u32> {
    // Integers that follow a comma, as window arguments do (`ts_mean(x, 21)`).
    let mut out = Vec::new();
    for part in expression.split(',').skip(1) {
        let digits: String = part
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<u32>()
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// Replaces window arguments equal to `from` with `to`.
pub fn replace_window(expression: &str, from: u32, to: u32) -> String {
    let mut out = String::new();
    let mut rest = expression;
    while let Some(i) = rest.find(',') {
        out.push_str(&rest[..=i]);
        rest = &rest[i + 1..];
        let trimmed = rest.trim_start();
        let spaces = &rest[..rest.len() - trimmed.len()];
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits == from.to_string() && !trimmed[digits.len()..].starts_with('.') {
            out.push_str(spaces);
            out.push_str(&to.to_string());
            rest = &trimmed[digits.len()..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_negative_window_looks_ahead() {
        assert!(looks_ahead("ts_delay(close, -1)"));
        assert!(!looks_ahead("ts_delay(close, 5) * -1"));
        assert!(!looks_ahead("-1 * ts_delay(close, 1)"));
        assert!(!looks_ahead("trade_when(volume > adv20, ts_delay(close, 1), -1)"));
        assert!(!looks_ahead("ts_corr(close, -1, 20)"));
    }

    #[test]
    fn neighbours_stay_on_the_grid() {
        assert_eq!(
            neighbour_windows("rank(ts_delta(close, 21))"),
            vec![(21, 10), (21, 42)]
        );
        assert_eq!(
            replace_window("rank(ts_delta(close, 21)) * ts_mean(x, 21)", 21, 42),
            "rank(ts_delta(close, 42)) * ts_mean(x, 42)"
        );
        assert_eq!(replace_window("ts_corr(a, b, 5)", 5, 10), "ts_corr(a, b, 10)");
        assert!(neighbour_windows("rank(close)").is_empty());
    }
}
