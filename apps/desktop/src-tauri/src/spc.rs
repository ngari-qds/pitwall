//! SPC prompts: written with your AI Engineer so they never repeat one another, run with it the way
//! the competition runs them, checked against the competition format, and submitted through BRAIN
//! after the user confirms the exact sample and weight.

use std::collections::HashSet;

#[path = "spc_studio.rs"]
mod studio;

use pw_auto::Crew;
use pw_auto::crew::SpcRun;
use pw_auto::spc_prompts::{self as spc, Checked, Coverage};
use pw_store::spc_prompts::{SpcInstrument, SpcPrompt, SpcPromptDraft, SpcRunOrigin, SpcRunRecord};
use serde::Serialize;
use serde_json::{Value, json};

use crate::core::{CmdResult, CommandError, Core};

/// One prompt with what its last output's check found and what it would add.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcView {
    pub prompt: SpcPrompt,
    /// The last output, checked again (`None` before a run).
    pub check: Option<Checked>,
    /// The share of its instruments other prompts already hold.
    pub overlap: f64,
    pub suggested_weight: Option<f64>,
    pub suggested_frequency: Option<String>,
    /// The segments it counts for.
    pub segments: Vec<String>,
    pub chars: usize,
    /// Whether the text spells out the output format the competition validates.
    pub states_format: bool,
    /// The last passing output's instruments, with each one's sector and listing check.
    pub instruments: Vec<SpcInstrument>,
    /// How the run that just happened went (only right after one).
    pub last_run: Option<RunInfo>,
    /// Right after a run or a check: the share of the names the previous output held on the same
    /// side (BRAIN marks prompts whose output changes a lot as unstable).
    pub stability: Option<f64>,
    /// Right after the Engineer wrote it: what the reviewer pass changed.
    pub reviewed: Option<Vec<String>>,
    /// The design assumptions for an unchanged rules-generated draft.
    pub design: Option<Value>,
}

/// How an SPC run went.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    /// Whether it searched the web (its provider can, and you asked).
    pub searched: bool,
    pub searches: u64,
}

/// Keychain entry for an optional OpenFIGI API key (more lookups a minute).
const OPENFIGI_SERVICE: &str = "pitwall.openfigi";
const OPENFIGI_ACCOUNT: &str = "key";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcOverview {
    pub prompts: Vec<SpcView>,
    pub coverage: Coverage,
    /// Who writes and runs prompts (`rules` when no AI provider is connected).
    pub crew: String,
    pub regions: Vec<&'static str>,
    pub sectors: Vec<&'static str>,
    pub frequencies: Vec<&'static str>,
    pub models: Vec<&'static str>,
    /// Whether the AI Engineer's provider can search the web for a run.
    pub can_search: bool,
    pub execution_models: Vec<pw_auto::crew::SpcModel>,
    /// Whether an OpenFIGI API key is kept (listing checks go faster with one).
    pub openfigi_key: bool,
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

fn ai_error(message: String) -> CommandError {
    CommandError::new("ai", message)
}

/// The output format, as the competition states it, added to a prompt that does not spell it out.
fn states_format(text: &str) -> bool {
    [
        "confidence_score",
        "investment_horizon",
        "return_prediction",
        "isin",
        "mic",
    ]
    .iter()
    .all(|k| text.contains(k))
}

/// A known name from `list` in any letter case, or `None`.
fn known(list: &[&'static str], value: Option<&str>) -> Option<String> {
    let v = value?.trim();
    list.iter()
        .find(|x| x.eq_ignore_ascii_case(v))
        .map(|x| (*x).to_string())
}

fn view(prompt: SpcPrompt, all: &[(String, SpcInstrument)]) -> SpcView {
    let check = prompt.output_json.as_deref().map(|output| {
        let mut check = spc::check_output(output);
        for issue in &prompt.problems {
            if !check.problems.contains(issue) {
                check.problems.push(issue.clone());
            }
        }
        check
    });
    let mine: Vec<&SpcInstrument> = all
        .iter()
        .filter(|(p, _)| *p == prompt.id)
        .map(|(_, i)| i)
        .collect();
    let others: HashSet<&str> = all
        .iter()
        .filter(|(p, _)| *p != prompt.id)
        .map(|(_, i)| i.isin.as_str())
        .collect();
    let overlap = if mine.is_empty() {
        0.0
    } else {
        mine.iter().filter(|i| others.contains(i.isin.as_str())).count() as f64 / mine.len() as f64
    };
    let suggested_weight = check.as_ref().map(|c| spc::suggested_weight(c, overlap));
    let suggested_frequency = check
        .as_ref()
        .filter(|c| !c.positions.is_empty())
        .map(|c| spc::frequency_for(&c.positions).to_string());
    SpcView {
        segments: spc::segments_of(&mine),
        chars: prompt.prompt_text.chars().count(),
        states_format: states_format(&prompt.prompt_text),
        instruments: mine.into_iter().cloned().collect(),
        last_run: None,
        stability: None,
        reviewed: None,
        design: if prompt.source == "rules" {
            let (original, design) = spc::design_prompt(&prompt.thesis, prompt.region.clone(), prompt.sector.clone());
            (original.prompt_text == prompt.prompt_text).then_some(design)
        } else { None },
        check,
        overlap,
        suggested_weight,
        suggested_frequency,
        prompt,
    }
}

fn valid_weight(value: f64) -> bool {
    (0.0..=1.0).contains(&value) && (value * 100.0 - (value * 100.0).round()).abs() <= 1e-8
}

/// BRAIN uses provider-prefixed Bedrock IDs while Claude's Messages API reports the same
/// upstream model without the Bedrock revision suffix. Keep the full model's own version.
fn claude_model_key(model: &str) -> &str {
    let upstream = model.strip_prefix("us.anthropic.").unwrap_or(model);
    if !upstream.starts_with("claude-") { return model; }
    upstream.strip_suffix("-v1:0").or_else(|| upstream.strip_suffix("-v1")).unwrap_or(upstream)
}

#[cfg(test)]
#[test]
fn spc_bedrock_aliases_preserve_the_claude_model_version() {
    assert_eq!(claude_model_key("us.anthropic.claude-sonnet-5"), "claude-sonnet-5");
    assert_eq!(
        claude_model_key("us.anthropic.claude-sonnet-4-5-20250929-v1:0"),
        "claude-sonnet-4-5-20250929"
    );
    assert_ne!(claude_model_key("claude-sonnet-5-6"), claude_model_key("us.anthropic.claude-sonnet-5"));
    assert_eq!(claude_model_key("us.deepseek.r1-v1:0"), "us.deepseek.r1-v1:0");
}

fn brain_model<'a>(form: &'a Value, model: &str) -> Option<&'a str> {
    let choices: Vec<_> = form["modelFamily"]["choices"].as_array().into_iter().flatten()
        .flat_map(|family| family["items"].as_array().into_iter().flatten())
        .filter_map(|item| item["value"].as_str()).collect();
    fn key(id: &str) -> &str {
        id.strip_prefix("models/").filter(|name| name.starts_with("gemini-"))
            .unwrap_or_else(|| claude_model_key(id))
    }
    let alias = |model: &str| {
        let mut matching = choices.iter().copied().filter(|choice| key(choice) == key(model));
        let answer = matching.next()?;
        matching.next().is_none().then_some(answer)
    };
    choices.iter().copied().find(|candidate| *candidate == model).or_else(|| alias(model))
}

#[cfg(test)]
#[test]
fn spc_model_matching_accepts_resource_names_but_preserves_version() {
    let form = json!({"modelFamily":{"choices":[{"items":[
        {"value":"gemini-3.6-flash"},{"value":"us.anthropic.claude-sonnet-5"}
    ]}]}});
    assert_eq!(brain_model(&form,"models/gemini-3.6-flash"), Some("gemini-3.6-flash"));
    assert_eq!(brain_model(&form,"claude-sonnet-5"), Some("us.anthropic.claude-sonnet-5"));
    assert_eq!(brain_model(&form,"gemini-3.5-flash"), None);
    assert_eq!(brain_model(&form,"claude-sonnet-5-6"), None);
}

fn spc_payload(prompt: &SpcPrompt, sample: &str, form: &Value) -> CmdResult<Value> {
    for (field, value) in [
        ("name", prompt.name.as_str()),
        ("prompt", prompt.prompt_text.as_str()),
        ("sampleOutput", sample),
    ] {
        let limit = form[field]["maxLength"]
            .as_u64()
            .ok_or_else(|| invalid("BRAIN has not published the SPC field limits"))?;
        if value.trim().is_empty() || value.encode_utf16().count() as u64 > limit {
            return Err(invalid(format!(
                "{field} must be present and at most {limit} characters"
            )));
        }
    }
    if !valid_weight(prompt.weight) {
        return Err(invalid(
            "Weight must be between 0 and 1 with at most two decimal places",
        ));
    }
    let model = prompt
        .model_version
        .as_deref()
        .ok_or_else(|| invalid("Record the exact model version that produced the sample"))?;
    let model = brain_model(form, model)
        .ok_or_else(|| invalid("The sample's exact model version is absent from BRAIN's current SPC model list."))?;
    let frequency = form["updateFrequency"]["choices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|choice| choice["value"].as_str())
        .find(|value| value.eq_ignore_ascii_case(&prompt.frequency))
        .ok_or_else(|| invalid("The update frequency is absent from BRAIN's current form"))?;
    Ok(
        json!({"name": prompt.name, "prompt": prompt.prompt_text, "sampleOutput": sample,
        "modelFamily": model, "updateFrequency": frequency, "weight": prompt.weight}),
    )
}

impl Core {
    pub async fn public_research(&self, question: String, selected: (String, String), urls: Vec<String>, search: bool) -> CmdResult<pw_auto::crew::PublicResearch> {
        let question = question.trim();
        if question.is_empty() || question.chars().count() > 6_000 {
            return Err(invalid("Enter a public research question of 1–6,000 characters."));
        }
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        if urls.len() > 4 || (!search && urls.is_empty()) {
            return Err(invalid("Use web search or supply up to four public source URLs."));
        }
        let mut sources = Vec::new();
        for url in urls {
            let mut page = self.read_public_page(url).await?;
            page.text = pw_auto::web::clip(&page.text, 5_000);
            page.links.clear();
            sources.push(page);
        }
        self.research().crew.public_research(question, (&selected.0, &selected.1), &sources, search).await.map_err(ai_error)
    }

    pub async fn read_public_page(&self, url: String) -> CmdResult<pw_auto::web::Page> {
        self.gate().await?;
        pw_auto::web::Web::new().fetch(&url).await.map_err(|error| CommandError::new("web", error))
    }

    pub async fn research_models(&self) -> CmdResult<Vec<pw_auto::crew::SpcModel>> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        Ok(self.research().crew.spc_models())
    }

    async fn spc_view(&self, store: &pw_store::Store, id: &str) -> CmdResult<SpcView> {
        let all = store.spc_instruments()?;
        Ok(view(store.spc_prompt(id)?, &all))
    }

    /// Every prompt with its check, and what they cover together against the competition's rules.
    pub async fn spc_overview(&self) -> CmdResult<SpcOverview> {
        let (_, store) = self.gate().await?;
        let crew = self.research().crew.name();
        let can_search = self.research().crew.spc_can_search();
        let execution_models = self.research().crew.spc_models();
        let openfigi_key = self.openfigi_key().is_some();
        tokio::task::spawn_blocking(move || {
            let all = store.spc_instruments()?;
            let prompts = store
                .spc_prompts()?
                .into_iter()
                .map(|prompt| view(prompt, &all))
                .collect();
            Ok(SpcOverview {
                prompts,
                coverage: spc::coverage(&store)?,
                crew,
                regions: spc::REGIONS.to_vec(),
                sectors: spc::SECTORS.to_vec(),
                frequencies: spc::FREQUENCIES.to_vec(),
                models: spc::MODELS.to_vec(),
                can_search,
                execution_models,
                openfigi_key,
            })
        })
        .await
        .map_err(|err| CommandError::new("internal", err.to_string()))?
    }

    fn openfigi_key(&self) -> Option<String> {
        self.secrets()
            .get(OPENFIGI_SERVICE, OPENFIGI_ACCOUNT)
            .ok()
            .flatten()
            .filter(|k| !k.trim().is_empty())
    }

    /// Keeps (or with `None` forgets) an OpenFIGI API key in the OS keychain. It never comes back.
    pub async fn spc_set_openfigi_key(&self, key: Option<String>) -> CmdResult<()> {
        let _ = self.gate().await?;
        let store_err = |e: pw_session::secrets::StoreError| CommandError::new("store", e.to_string());
        match key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
            Some(k) => self
                .secrets()
                .set(OPENFIGI_SERVICE, OPENFIGI_ACCOUNT, &k)
                .map_err(store_err),
            None => self
                .secrets()
                .delete(OPENFIGI_SERVICE, OPENFIGI_ACCOUNT)
                .map_err(store_err),
        }
    }

    /// Looks every instrument of a prompt's output up on OpenFIGI: listed on the exchange named,
    /// listed elsewhere, or no such ISIN. Only the ISINs and MICs are sent.
    pub async fn spc_verify(&self, id: String) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        let mine: Vec<SpcInstrument> = store
            .spc_instruments()?
            .into_iter()
            .filter(|(p, _)| *p == id)
            .map(|(_, i)| i)
            .collect();
        if mine.is_empty() {
            return Err(invalid("run or paste an output that passes its checks first"));
        }
        let lookups: Vec<pw_auto::spc_listings::Lookup> = mine
            .iter()
            .map(|i| pw_auto::spc_listings::Lookup {
                isin: i.isin.clone(),
                mic: i.mic.clone(),
                ticker: i.ticker.clone(),
            })
            .collect();
        let base =
            std::env::var("PITWALL_OPENFIGI_URL").unwrap_or_else(|_| pw_auto::spc_listings::OPENFIGI.into());
        let found = pw_auto::spc_listings::verify(&base, self.openfigi_key().as_deref(), &lookups)
            .await
            .map_err(|e| CommandError::new("network", e))?;
        for l in &found {
            store.set_spc_listing(&id, &l.isin, l.status.as_str(), &l.detail)?;
        }
        self.spc_view(&store, &id).await
    }

    /// Removes the positions a listing check found no such ISIN for, keeping the rest as they are.
    pub async fn spc_drop_unlisted(&self, id: String) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        let prompt = store.spc_prompt(&id)?;
        let mine: Vec<SpcInstrument> = store
            .spc_instruments()?
            .into_iter()
            .filter(|(p, _)| *p == id)
            .map(|(_, i)| i)
            .collect();
        let gone: HashSet<String> = mine
            .iter()
            .filter(|i| i.listing.as_deref() == Some("notFound"))
            .map(|i| i.isin.clone())
            .collect();
        if gone.is_empty() {
            return self.spc_view(&store, &id).await;
        }
        let checked = spc::check_output(prompt.output_json.as_deref().unwrap_or("[]"));
        let positions: Vec<&spc::Position> = checked
            .positions
            .iter()
            .filter(|p| !gone.contains(&p.isin))
            .collect();
        let json = serde_json::to_string_pretty(&positions).unwrap_or_default();
        let kept: Vec<SpcInstrument> = mine.into_iter().filter(|i| !gone.contains(&i.isin)).collect();
        let problems = spc::check_output(&json).problems;
        store.record_spc_output(&id, &json, &problems, None, None, &kept)?;
        self.spc_view(&store, &id).await
    }

    /// The Engineer writes a new prompt, unlike every one kept (a different mechanism, other
    /// companies, segments not yet covered), toward `region` and `sector` when given.
    pub async fn spc_generate(
        &self,
        guidance: String,
        region: Option<String>,
        sector: Option<String>,
    ) -> CmdResult<SpcView> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let crew = self.research().crew.clone();
        if crew.name().starts_with("rules") {
            return Err(invalid("Enable a text provider in Settings or build a validation-first prompt."));
        }
        let mut facts = spc::written_so_far(&store)?;
        let history = store.spc_prompts()?.len();
        facts["count"] = json!(1);
        facts["guidance"] = json!(guidance.trim());
        facts["region"] = json!(known(&spc::REGIONS, region.as_deref()));
        facts["sector"] = json!(known(&spc::SECTORS, sector.as_deref()));
        let mut avoid = Vec::new();
        for attempt in 0..3 {
            let (mechanism, lens) = spc::research_angle(cap.user_id(), history + attempt);
            facts["startingMechanism"] = json!(mechanism);
            facts["evidenceLens"] = json!(lens);
            facts["alsoUnlike"] = json!(avoid);
            facts["contract"] = json!("Propose one distinct economic mechanism, dated public signal, and directional hypothesis in 25 to 400 characters. Use the starting mechanism as inspiration, without naming required tickers or imposing quotas and hard financial calculations. Pitwall supplies the validation-first format. Put a short research brief in promptText.");
            let d = crew.spc_write(&facts).await.map_err(ai_error)?;
            let text = |key: &str| d.get(key).and_then(Value::as_str).unwrap_or_default().trim();
            let thesis = text("thesis").split_whitespace().collect::<Vec<_>>().join(" ");
            if !(25..=400).contains(&thesis.chars().count()) {
                avoid.push("Return a specific thesis of 25 to 400 characters.".to_owned());
                continue;
            }
            if let Some(similar) = spc::repeated_thesis(&store, &thesis)? {
                avoid.push(similar);
                continue;
            }
            let region = facts["region"].as_str().map(str::to_owned)
                .or_else(|| known(&spc::REGIONS, d.get("region").and_then(Value::as_str)));
            let sector = facts["sector"].as_str().map(str::to_owned)
                .or_else(|| known(&spc::SECTORS, d.get("sector").and_then(Value::as_str)));
            let (mut draft, _) = spc::design_prompt(&thesis, region, sector);
            if let Some((similar, _)) = spc::repeats(&store, &draft.prompt_text, None)? {
                avoid.push(similar);
                continue;
            }
            if !text("name").is_empty() { draft.name = text("name").chars().take(80).collect(); }
            draft.source = "ai".into();
            draft.frequency = known(&spc::FREQUENCIES, d.get("frequency").and_then(Value::as_str))
                .unwrap_or_else(|| "Weekly".into());
            let saved = store.save_spc_prompt(&draft)?;
            let mut view = self.spc_view(&store, &saved.id).await?;
            view.reviewed = Some(vec!["Applied the validation-first format to the model's hypothesis.".into()]);
            self.notify("ai", "SPC prompt ready", "Review the draft in Workbench.");
            return Ok(view);
        }
        Err(invalid("No sufficiently distinct SPC hypothesis passed the novelty checks. Add a different direction and try again."))
    }

    pub async fn spc_save(&self, draft: SpcPromptDraft) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        if let Some(id) = draft.id.as_deref() {
            let previous = store.spc_prompt(id)?;
            if studio::is_studio(&previous) && draft.weight > 0.0
                && (draft.weight != previous.weight || draft.prompt_text.trim() != previous.prompt_text) {
                return Err(invalid("Set a positive weight from the Research Studio readiness review."));
            }
        } else if draft.source == "research-studio" && draft.weight > 0.0 {
            return Err(invalid("Research Studio drafts start at zero weight."));
        }
        if let Some((like, s)) = spc::repeats(&store, &draft.prompt_text, draft.id.as_deref())? {
            return Err(invalid(format!(
                "it reads {:.0}% like \"{like}\", which you have: change the idea, not the wording",
                s * 100.0
            )));
        }
        let draft = SpcPromptDraft {
            region: known(&spc::REGIONS, draft.region.as_deref()),
            sector: known(&spc::SECTORS, draft.sector.as_deref()),
            frequency: known(&spc::FREQUENCIES, Some(&draft.frequency)).unwrap_or_else(|| "Weekly".into()),
            ..draft
        };
        let saved = store.save_spc_prompt(&draft)?;
        self.spc_view(&store, &saved.id).await
    }

    pub async fn spc_design(&self, thesis: String, region: Option<String>, sector: Option<String>) -> CmdResult<SpcView> {
        if thesis.chars().count() > 400 {
            return Err(invalid("Describe the research hypothesis in at most 400 characters."));
        }
        let (cap, store) = self.gate().await?;
        let prompts = store.spc_prompts()?;
        let coverage = spc::coverage(&store)?;
        let next_target = |choices: &[&'static str], pick: fn(&SpcPrompt) -> Option<&str>| {
            choices.iter().copied().min_by_key(|choice| {
                let measured = coverage.segments.iter().find(|(segment, _)| segment == choice)
                    .map_or(0, |(_, count)| *count);
                let drafted = prompts.iter().filter(|prompt| pick(prompt) == Some(*choice)).count();
                (measured, drafted)
            }).map(str::to_owned)
        };
        let region = known(&spc::REGIONS, region.as_deref()).or_else(|| next_target(&spc::REGIONS, |p| p.region.as_deref()));
        let sector = known(&spc::SECTORS, sector.as_deref()).or_else(|| next_target(&spc::SECTORS, |p| p.sector.as_deref()));
        let thesis = if thesis.trim().is_empty() {
            let mut chosen = None;
            for attempt in 0..72 {
                let (mechanism, lens) = spc::research_angle(cap.user_id(), prompts.len() + attempt);
                let candidate = format!("{mechanism} {lens}");
                if spc::repeated_thesis(&store, &candidate)?.is_none() {
                    chosen = Some(candidate);
                    break;
                }
            }
            chosen.ok_or_else(|| invalid("Supply a different research hypothesis. The built-in themes are already represented."))?
        } else {
            thesis.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let (draft, _) = spc::design_prompt(&thesis, region, sector);
        if let Some((similar, _)) = spc::repeats(&store, &draft.prompt_text, None)? {
            return Err(invalid(format!("A similar research prompt already exists: {similar}.")));
        }
        let saved = store.save_spc_prompt(&draft)?;
        self.spc_view(&store, &saved.id).await
    }

    pub async fn spc_set_sector(&self, id: String, isin: String, sector: String) -> CmdResult<SpcView> {
        let sector = known(&spc::SECTORS, Some(&sector)).ok_or_else(|| invalid("Choose a supported GICS sector."))?;
        let (_, store) = self.gate().await?;
        store.set_spc_sectors(&id, &std::collections::HashMap::from([(isin, sector)]))?;
        self.spc_view(&store, &id).await
    }

    /// Runs a prompt with the AI Engineer standing in for the competition's model, checks the
    /// output locally and keeps it with the model that gave it.
    pub async fn spc_run(&self, id: String, search: bool, selected: Option<(String, String)>) -> CmdResult<SpcView> {
        let listings = std::env::var("PITWALL_OPENFIGI_URL").unwrap_or_else(|_| pw_auto::spc_listings::OPENFIGI.into());
        self.spc_run_using(id, search, selected, &listings).await
    }

    pub(crate) async fn spc_run_using(&self, id: String, search: bool, selected: Option<(String, String)>, listings: &str) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        let prompt = store.spc_prompt(&id)?;
        let selected = selected.as_ref().map(|(provider, model)| (provider.as_str(), model.as_str()));
        let run = self.spc_sample(&prompt, search, selected, false).await?;
        self.keep_spc_sample_using(&store, &prompt, run, listings).await
    }

    async fn spc_sample(&self, prompt: &SpcPrompt, search: bool, selected: Option<(&str, &str)>, replay: bool) -> CmdResult<SpcRun> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let crew = self.research().crew.clone();
        if search && selected.is_none() && !crew.spc_can_search() {
            return Err(invalid("Choose a connected model with web search, or paste an externally generated sample."));
        }
        crew.spc_run_on(&prompt.prompt_text, search, selected, replay)
            .await
            .map_err(ai_error)
    }

    async fn keep_spc_sample(&self, store: &pw_store::Store, prompt: &SpcPrompt, run: SpcRun) -> CmdResult<SpcView> {
        let listings = std::env::var("PITWALL_OPENFIGI_URL").unwrap_or_else(|_| pw_auto::spc_listings::OPENFIGI.into());
        self.keep_spc_sample_using(store, prompt, run, &listings).await
    }

    async fn keep_spc_sample_using(&self, store: &pw_store::Store, prompt: &SpcPrompt, run: SpcRun, base: &str) -> CmdResult<SpcView> {
        use pw_auto::spc_listings::{ListingStatus, Lookup, verify};
        let checked = spc::check_output(&run.text);
        let candidates: Vec<_> = checked.positions.iter().filter(|p| p.confidence_score != 0.0).collect();
        if candidates.is_empty() {
            let detail = checked.problems.first().map(String::as_str).unwrap_or("the output needs positions with nonzero confidence");
            return Err(invalid(format!("This run produced no usable positions ({detail}). Previous samples are still saved.")));
        }
        let lookups: Vec<_> = candidates.iter().map(|p| Lookup {
            isin: p.isin.clone(), ticker: p.ticker.clone(), mic: p.mic.clone(),
        }).collect();
        let results = verify(base, self.openfigi_key().as_deref(), &lookups).await
            .map_err(|error| CommandError::new("network", format!("Listing verification could not complete. {error}")))?;
        let mut listings = std::collections::HashMap::new();
        let mut excluded = Vec::new();
        let mut survivors = Vec::new();
        for (position, listing) in candidates.into_iter().zip(results) {
            if listing.status == ListingStatus::Listed {
                listings.insert(position.isin.clone(), listing.detail);
                survivors.push(position);
            } else {
                excluded.push(format!("{} {} ({})", position.ticker, position.mic, listing.status.as_str()));
            }
        }
        if survivors.is_empty() {
            return Err(invalid(format!("OpenFIGI could not verify the ISIN, ticker and venue together for any position. Previous samples are still saved. {}", excluded.join(", "))));
        }
        let output = serde_json::to_string_pretty(&survivors).map_err(|error| invalid(error.to_string()))?;
        let family = spc::model_family(&run.provider, &run.model);
        let version: String = run.model.chars().take(100).collect();
        let mut v = self
            .spc_record(store, prompt, &output, Some(&family), Some(&version), SpcRunOrigin {
                prompt_text: &prompt.prompt_text, provider: Some(&run.provider),
                searched: Some(run.searched), searches: Some(run.searches),
            }, &listings)
            .await?;
        v.last_run = Some(RunInfo {
            searched: run.searched,
            searches: run.searches,
        });
        if run.searched && run.searches == 0 && let Some(check) = v.check.as_mut() {
            check.warnings.push("The provider reported no web searches. Verify current evidence before using this sample.".into());
        }
        if let Some(check) = v.check.as_mut() {
            if !excluded.is_empty() {
                check.warnings.push(format!("Excluded unverified listings: {}.", excluded.join(", ")));
            }
            if !checked.problems.is_empty() {
                check.warnings.push(format!("Invalid rows were excluded. {}", checked.problems[0]));
            }
        }
        self.notify("ai", "SPC research run finished", "Review the output and validation in Workbench → SPC prompts.");
        Ok(v)
    }

    /// Checks an output you got elsewhere (the competition's own tester, another app) and keeps it.
    pub async fn spc_check(
        &self,
        id: String,
        output: String,
        model: Option<String>,
        model_version: Option<String>,
    ) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        let prompt = store.spc_prompt(&id)?;
        let model = known(&spc::MODELS, model.as_deref());
        let version = model_version
            .map(|v| v.trim().chars().take(100).collect::<String>())
            .filter(|v| !v.is_empty());
        self.spc_record(&store, &prompt, &output, model.as_deref(), version.as_deref(), SpcRunOrigin {
            prompt_text: &prompt.prompt_text, provider: None, searched: None, searches: None,
        }, &Default::default())
            .await
    }

    pub async fn spc_run_history(&self, id: String) -> CmdResult<Vec<SpcRunRecord>> {
        let (_, store) = self.gate().await?;
        Ok(store.spc_run_history(&id)?)
    }

    async fn spc_record(
        &self,
        store: &pw_store::Store,
        prompt: &SpcPrompt,
        text: &str,
        model: Option<&str>,
        version: Option<&str>,
        origin: SpcRunOrigin<'_>,
        verified_listings: &std::collections::HashMap<String, String>,
    ) -> CmdResult<SpcView> {
        let checked = spc::check_output(text);
        // How much of the previous output this one repeats.
        let prior = store.spc_run_history(&prompt.id)?.into_iter().next();
        let comparable = prior.is_some_and(|prior| prior.current_prompt
            && prior.created_at == prompt.run_at.unwrap_or(0)
            && prior.provider.as_deref() == origin.provider
            && prior.searched == origin.searched);
        let stability = if comparable && version.is_some() && prompt.model_version.as_deref() == version && prompt.problems.is_empty() {
            prompt.output_json.as_deref().and_then(|prev| spc::stability(prev, &checked))
        } else {
            None
        };
        let mut instruments = checked.instruments();
        // Carry forward confirmed local sector labels, including labels from an earlier run of this
        // draft. A disagreement is left for the user to resolve.
        let mut sectors = std::collections::HashMap::<String, HashSet<String>>::new();
        for (_, saved) in store.spc_instruments()? {
            if let Some(sector) = saved.sector.and_then(|label| known(&spc::SECTORS, Some(&label))) {
                sectors.entry(saved.isin).or_default().insert(sector);
            }
        }
        for instrument in &mut instruments {
            if let Some(detail) = verified_listings.get(&instrument.isin) {
                instrument.listing = Some("listed".into());
                instrument.listing_detail = Some(detail.clone());
            }
            if instrument.sector.is_none() && let Some(known) = sectors.get(&instrument.isin)
                && known.len() == 1
            {
                instrument.sector = known.iter().next().cloned();
            }
        }
        let kept = text.trim().to_string();
        store.record_spc_output_for(&prompt.id, &kept, &checked.problems, model, version, &instruments, Some(origin))?;
        let mut v = self.spc_view(store, &prompt.id).await?;
        v.stability = stability;
        if let (Some(s), Some(c)) = (stability, v.check.as_mut())
            && let Some(w) = spc::stability_warning(s)
        {
            c.warnings.push(w);
        }
        Ok(v)
    }

    /// Read the account's submission status alongside BRAIN's current model/weight options.
    pub async fn spc_remote(&self, offset: u32) -> CmdResult<serde_json::Value> {
        self.gate().await?;
        self.governor().pace().await;
        let rows = self
            .session()
            .run(|client| async move { client.spc_submissions(offset).await })
            .await;
        self.flush_calls().await;
        let mut rows = rows.map_err(CommandError::from)?;
        for row in &mut rows.results {
            let legacy = spc::is_legacy_sample(&row["sampleOutput"]);
            if let Some(fields) = row.as_object_mut() {
                fields.insert("legacySample".into(), Value::Bool(legacy));
                if let Some(sample) = fields.get_mut("sampleOutput") && !sample.is_string() && !sample.is_null() {
                    *sample = Value::String(sample.to_string());
                }
            }
        }
        Ok(json!({"count": rows.count, "results": rows.results, "form": self.spc_live_form().await?}))
    }

    async fn spc_live_form(&self) -> CmdResult<Value> {
        self.governor().pace().await;
        let schema = self.session().run(|client| async move { client.spc_submission_options().await }).await;
        self.flush_calls().await;
        Ok(schema.map_err(CommandError::from)?["actions"]["POST"].clone())
    }

    async fn spc_portfolio_rows(&self) -> CmdResult<Vec<Value>> {
        let mut rows = Vec::new();
        let mut ids = HashSet::new();
        let mut expected = None;
        loop {
            self.governor().pace().await;
            let offset = rows.len() as u32;
            let page = self.session().run(|client| async move { client.spc_submissions(offset).await }).await;
            self.flush_calls().await;
            let page = page.map_err(CommandError::from)?;
            let total = *expected.get_or_insert(page.count);
            if total != page.count || (page.results.is_empty() && (rows.len() as u64) < total) {
                return Err(invalid("BRAIN's submissions list changed during the coverage check. Refresh and try again."));
            }
            for row in page.results {
                if !row["id"].as_str().is_some_and(|id| ids.insert(id.to_owned())) {
                    return Err(invalid("BRAIN returned a duplicate or unidentified submission during coverage checking."));
                }
                rows.push(row);
            }
            if rows.len() as u64 == total { break; }
            if rows.len() as u64 > total { return Err(invalid("BRAIN returned more submissions than its reported count.")); }
        }
        Ok(rows)
    }

    pub async fn spc_remote_coverage(&self) -> CmdResult<spc::RemoteCoverage> {
        let (_, store) = self.gate().await?;
        Ok(spc::remote_coverage(&self.spc_portfolio_rows().await?, &store.spc_instruments()?))
    }

    pub async fn spc_submit_live(&self, id: String, confirm: bool) -> CmdResult<Value> {
        if !confirm {
            return Err(invalid("Confirm this SPC submission"));
        }
        let _guard = self.spc_write_lock()?;
        let (_, store) = self.gate().await?;
        let prompt = store.spc_prompt(&id)?;
        if studio::is_studio(&prompt) && prompt.weight > 0.0 { studio::check_weight(&store, &id)?; }
        if prompt.status != "tested" || !prompt.problems.is_empty() {
            return Err(invalid(
                "Run or paste a passing sample before submitting this prompt",
            ));
        }
        let sample = prompt
            .output_json
            .as_deref()
            .ok_or_else(|| invalid("A sample output is required"))?;
        let positions = serde_json::from_str::<Vec<spc::Position>>(sample)
            .map_err(|_| invalid("Paste the exact seven-field JSON array from the model."))?;
        if positions.is_empty() || positions.iter().any(|position| position.confidence_score == 0.0)
            || !spc::check_output(sample).problems.is_empty()
        {
            return Err(invalid("Validate a nonempty sample with real signed positions before submitting."));
        }
        if matches!(prompt.source.as_str(), "rules" | "ai") && positions.len() < spc::MIN_GENERATED_POSITIONS {
            return Err(invalid("This generated prompt needs at least three verified positions before live submission. Expand its research or revise the screen."));
        }
        let rejected = store.spc_instruments()?.into_iter().any(|(prompt_id, instrument)| {
            prompt_id == id && matches!(instrument.listing.as_deref(), Some("notFound" | "otherExchange" | "tickerMismatch"))
        });
        if rejected {
            return Err(invalid("A checked instrument has a missing listing, different exchange, or ticker mismatch. Correct the sample and verify it again."));
        }
        self.governor().pace().await;
        let schema = self
            .session()
            .run(|client| async move { client.spc_submission_options().await })
            .await;
        self.flush_calls().await;
        let schema = schema.map_err(CommandError::from)?;
        let body = spc_payload(&prompt, sample, &schema["actions"]["POST"])?;
        self.governor().pace().await;
        let response = self
            .session()
            .run(|client| {
                let body = body.clone();
                async move { client.spc_submit(&body).await }
            })
            .await;
        self.flush_calls().await;
        let response = response.map_err(CommandError::from)?;
        if studio::is_studio(&prompt) && let Some(remote) = response["id"].as_str() {
            store.set_meta(&format!("spc.studio.submission.{remote}"), &id)?;
        }
        store.set_spc_submitted(&id, true)?;
        Ok(response)
    }

    pub async fn spc_weight_live(&self, id: String, weight: f64, confirm: bool) -> CmdResult<()> {
        if !confirm || !valid_weight(weight) {
            return Err(invalid(
                "Confirm a weight between 0 and 1 with at most two decimal places",
            ));
        }
        let _guard = self.spc_write_lock()?;
        let (_, store) = self.gate().await?;
        if weight > 0.0 && let Some(local) = store.meta(&format!("spc.studio.submission.{id}"))? {
            studio::check_weight(&store, &local)?;
            if store.spc_prompt(&local)?.weight != weight {
                return Err(invalid("Use the exact reviewed weight from Research Studio."));
            }
        }
        self.governor().pace().await;
        let result = self
            .session()
            .run(|client| {
                let id = id.clone();
                async move { client.spc_set_weight(&id, weight).await }
            })
            .await;
        self.flush_calls().await;
        result.map_err(CommandError::from)
    }

    fn spc_write_lock(&self) -> CmdResult<tokio::sync::MutexGuard<'_, ()>> {
        self.race_hub()
            .spc_write
            .try_lock()
            .map_err(|_| CommandError::new("pending", "Another SPC write is processing"))
    }

    /// Marks a prompt as submitted by you (or not).
    pub async fn spc_mark(&self, id: String, submitted: bool) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
        store.set_spc_submitted(&id, submitted)?;
        self.spc_view(&store, &id).await
    }

    /// Moves a prompt to the trash in one click.
    pub async fn spc_delete(&self, id: String) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_spc_prompt(&id)?)
    }
}
