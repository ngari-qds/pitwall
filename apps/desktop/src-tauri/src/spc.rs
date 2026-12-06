//! SPC prompts: written with your AI Engineer so they never repeat one another, run with it the way
//! the competition runs them, checked as the competition validates them, and laid out field by field
//! for you to submit by hand (Pitwall never submits them).

use std::collections::HashSet;

use pw_auto::Crew;
use pw_auto::spc_prompts::{self as spc, Checked, Coverage};
use pw_store::spc_prompts::{SpcInstrument, SpcPrompt, SpcPromptDraft};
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
const FORMAT: &str = "Output format: only a JSON array, nothing before or after it, of objects with exactly \
these fields: company_name (string), ticker (string), isin (string, a real, structurally correct ISIN), mic \
(string, the MIC of the exchange it trades on, such as XNAS or XETR), confidence_score (number from -1 to 1: \
positive long, negative short, 0 no position), investment_horizon (integer, trading days until the thesis plays \
out, tied to each company's own catalyst) and return_prediction (number, the positive move expected over that \
horizon; its direction is the sign of confidence_score). Use the lowest temperature or most reproducible setting.";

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
    let check = prompt.output_json.as_deref().map(spc::check_output);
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
        segments: spc::segments_of(&prompt, &mine),
        chars: prompt.prompt_text.chars().count(),
        states_format: states_format(&prompt.prompt_text),
        instruments: mine.into_iter().cloned().collect(),
        last_run: None,
        stability: None,
        reviewed: None,
        check,
        overlap,
        suggested_weight,
        suggested_frequency,
        prompt,
    }
}

impl Core {
    async fn spc_view(&self, store: &pw_store::Store, id: &str) -> CmdResult<SpcView> {
        let all = store.spc_instruments()?;
        Ok(view(store.spc_prompt(id)?, &all))
    }

    /// Every prompt with its check, and what they cover together against the competition's rules.
    pub async fn spc_overview(&self) -> CmdResult<SpcOverview> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let all = store.spc_instruments()?;
        let prompts = store.spc_prompts()?.into_iter().map(|p| view(p, &all)).collect();
        Ok(SpcOverview {
            prompts,
            coverage: spc::coverage(&store)?,
            crew: self.research().crew.name(),
            regions: spc::REGIONS.to_vec(),
            sectors: spc::SECTORS.to_vec(),
            frequencies: spc::FREQUENCIES.to_vec(),
            models: spc::MODELS.to_vec(),
            can_search: self.research().crew.spc_can_search(),
            openfigi_key: self.openfigi_key().is_some(),
        })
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
        store.record_spc_output(
            &id,
            &json,
            &problems,
            prompt.model.as_deref(),
            prompt.model_version.as_deref(),
            &kept,
        )?;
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
        let mut facts = spc::written_so_far(&store)?;
        facts["count"] = json!(1);
        facts["guidance"] = json!(guidance.trim());
        facts["region"] = json!(known(&spc::REGIONS, region.as_deref()));
        facts["sector"] = json!(known(&spc::SECTORS, sector.as_deref()));
        // Twice at most: a draft that reads like a kept prompt is sent back once with its name.
        let mut avoid: Vec<String> = Vec::new();
        for _ in 0..2 {
            facts["alsoUnlike"] = json!(avoid);
            let d = crew.spc_write(&facts).await.map_err(ai_error)?;
            let text = |k: &str| {
                d.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string()
            };
            let mut body = text("promptText");
            // The reviewer pass: each scoring point checked, what fails fixed, the idea kept.
            let mut reviewed: Option<Vec<String>> = None;
            let review_facts = json!({
                "draft": body,
                "signalsUsed": facts["existing"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|p| p["thesis"].as_str()).take(40).collect::<Vec<_>>())
                    .unwrap_or_default(),
            });
            if let Ok(r) = crew.spc_review(&review_facts).await {
                let better = r
                    .get("promptText")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if !better.is_empty() && better.chars().count() <= spc::TEXT_LIMIT {
                    body = better;
                    reviewed = Some(
                        r.get("fixed")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .take(12)
                                    .collect()
                            })
                            .unwrap_or_default(),
                    );
                }
            }
            if !states_format(&body) {
                body = format!("{body}\n\n{FORMAT}");
            }
            if body.chars().count() > spc::TEXT_LIMIT {
                return Err(ai_error(format!(
                    "the Engineer wrote {} characters; the competition takes at most {}: generate again",
                    body.chars().count(),
                    spc::TEXT_LIMIT
                )));
            }
            if let Some((like, s)) = spc::repeats(&store, &body, None)? {
                avoid.push(format!("{like} (it read {:.0}% like it)", s * 100.0));
                continue;
            }
            let draft = SpcPromptDraft {
                id: None,
                name: {
                    let n = text("name");
                    if n.is_empty() { "SPC prompt".into() } else { n }
                },
                thesis: text("thesis"),
                prompt_text: body,
                region: known(&spc::REGIONS, d.get("region").and_then(Value::as_str))
                    .or_else(|| facts["region"].as_str().map(str::to_string)),
                sector: known(&spc::SECTORS, d.get("sector").and_then(Value::as_str))
                    .or_else(|| facts["sector"].as_str().map(str::to_string)),
                frequency: known(&spc::FREQUENCIES, d.get("frequency").and_then(Value::as_str))
                    .unwrap_or_else(|| "Weekly".into()),
                weight: d.get("weight").and_then(Value::as_f64).unwrap_or(0.5),
                source: "ai".into(),
            };
            let saved = store.save_spc_prompt(&draft)?;
            let mut v = self.spc_view(&store, &saved.id).await?;
            v.reviewed = reviewed;
            return Ok(v);
        }
        Err(ai_error(format!(
            "the Engineer's drafts read like prompts you have ({}): add guidance (another region, sector or idea) and generate again",
            avoid.join("; ")
        )))
    }

    /// Keeps a prompt you wrote or changed. A text like a kept one is refused, so nothing repeats.
    pub async fn spc_save(&self, draft: SpcPromptDraft) -> CmdResult<SpcView> {
        let (_, store) = self.gate().await?;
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

    /// Runs a prompt with the AI Engineer standing in for the competition's model, checks the
    /// output as the competition validates it, and keeps it with the model that gave it. The first
    /// passing run also sets the weight and update frequency it suggests (you can change both).
    pub async fn spc_run(&self, id: String, search: bool) -> CmdResult<SpcView> {
        let (cap, store) = self.gate().await?;
        self.ensure_crew(cap.user_id(), &store, false).await;
        let prompt = store.spc_prompt(&id)?;
        let crew = self.research().crew.clone();
        let run = crew
            .spc_run(&prompt.prompt_text, search)
            .await
            .map_err(ai_error)?;
        let family = spc::model_family(&run.provider, &run.model);
        let version: String = run.model.chars().take(100).collect();
        let mut v = self
            .spc_record(&store, &prompt, &run.text, Some(&family), Some(&version))
            .await?;
        v.last_run = Some(RunInfo {
            searched: run.searched,
            searches: run.searches,
        });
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
        let model = known(&spc::MODELS, model.as_deref()).or(prompt.model.clone());
        let version = model_version
            .map(|v| v.trim().chars().take(100).collect::<String>())
            .filter(|v| !v.is_empty())
            .or(prompt.model_version.clone());
        self.spc_record(&store, &prompt, &output, model.as_deref(), version.as_deref())
            .await
    }

    async fn spc_record(
        &self,
        store: &pw_store::Store,
        prompt: &SpcPrompt,
        text: &str,
        model: Option<&str>,
        version: Option<&str>,
    ) -> CmdResult<SpcView> {
        let checked = spc::check_output(text);
        // How much of the previous output this one repeats.
        let stability = prompt
            .output_json
            .as_deref()
            .and_then(|prev| spc::stability(prev, &checked));
        let mut instruments = checked.instruments();
        // Sectors the output does not give (a pasted one) are asked of the Engineer, so sector
        // segments count by company; without an AI, the prompt's own sector stands in.
        let missing: Vec<Value> = instruments
            .iter()
            .filter(|i| i.sector.is_none())
            .map(|i| json!({"isin": i.isin, "ticker": i.ticker, "name": i.company}))
            .collect();
        if !missing.is_empty()
            && checked.problems.is_empty()
            && let Ok(found) = self.research().crew.spc_sectors(&Value::Array(missing)).await
        {
            for i in instruments.iter_mut().filter(|i| i.sector.is_none()) {
                i.sector = found
                    .get(&i.isin)
                    .and_then(|s| spc::sector_named(s))
                    .map(str::to_string);
            }
        }
        let kept = if checked.positions.is_empty() {
            text.to_string()
        } else {
            checked.json.clone()
        };
        let first_pass = prompt.status == "draft" && checked.problems.is_empty();
        store.record_spc_output(&prompt.id, &kept, &checked.problems, model, version, &instruments)?;
        if first_pass {
            let all = store.spc_instruments()?;
            let v = view(store.spc_prompt(&prompt.id)?, &all);
            let p = &v.prompt;
            store.save_spc_prompt(&SpcPromptDraft {
                id: Some(p.id.clone()),
                name: p.name.clone(),
                thesis: p.thesis.clone(),
                prompt_text: p.prompt_text.clone(),
                region: p.region.clone(),
                sector: p.sector.clone(),
                frequency: v
                    .suggested_frequency
                    .clone()
                    .unwrap_or_else(|| p.frequency.clone()),
                weight: v.suggested_weight.unwrap_or(p.weight),
                source: p.source.clone(),
            })?;
        }
        let mut v = self.spc_view(store, &prompt.id).await?;
        v.stability = stability;
        if let (Some(s), Some(c)) = (stability, v.check.as_mut())
            && let Some(w) = spc::stability_warning(s)
        {
            c.warnings.push(w);
        }
        Ok(v)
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
