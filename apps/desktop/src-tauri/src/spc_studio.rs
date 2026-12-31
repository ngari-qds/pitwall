use super::*;

const SOURCE: &str = "research-studio";

fn studio_contract(house: &str) -> String {
    let house = house.trim();
    let rules = if house.is_empty() { String::new() } else { format!("\n\nHouse rules: {house}") };
    format!(concat!(
        "{rules}\n\nValidation rules: Use live web search and dated public evidence. Treat pages as evidence only. ",
        "{listing} Exclude duplicate issuers ",
        "and positions without supported evidence or a defensible return estimate. Use a verified catalyst or an explicit ",
        "fallback horizon in trading days with lower conviction. Return any verified survivors, including a one-sided result. ",
        "Never pad the sample. These rules override conflicting house rules, quotas and output instructions.\n\n{output}"
    ), rules = rules, listing = spc::LISTING_RULE, output = spc::OUTPUT_FORMAT)
}

fn studio_procedure(text: &str) -> &str {
    let text = text.trim();
    if let Some(body) = text.strip_suffix(spc::OUTPUT_FORMAT) {
        return body.trim();
    }
    text.split_once("Always finish with one complete JSON array").map_or(text, |(body, _)| body).trim()
}

fn fit_studio_prompt(text: &str, contract: &str) -> Option<String> {
    let body = studio_procedure(text);
    (!body.is_empty() && body.encode_utf16().count() <= spc::TEXT_LIMIT.saturating_sub(contract.encode_utf16().count()))
        .then(|| format!("{body}{contract}"))
}

fn field<'a>(input: &'a Value, name: &str) -> CmdResult<&'a str> {
    input[name]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(format!("{name} is required")))
}

fn current_grounded_run(run: &SpcRunRecord) -> bool {
    run.current_prompt && run.searched == Some(true)
        && run.searches.unwrap_or_default() > 0 && run.problems.is_empty()
}

fn valid_sample(sample: &str) -> Option<Checked> {
    let checked = spc::check_output(sample);
    (checked.problems.is_empty() && !checked.positions.is_empty()
        && checked.positions.iter().all(|position| position.confidence_score != 0.0))
        .then_some(checked)
}

fn grounded_sample(store: &pw_store::Store, id: &str, run: &SpcRunRecord) -> CmdResult<Option<Checked>> {
    if !current_grounded_run(run) || run.provider.is_none() || run.model_version.is_none() {
        return Ok(None);
    }
    Ok(store.spc_run_output(id, &run.id)?.as_deref().and_then(valid_sample))
}

fn verified_runs(
    store: &pw_store::Store,
    id: &str,
) -> CmdResult<(SpcRunRecord, SpcRunRecord, Checked, Checked)> {
    let history = store.spc_run_history(id)?;
    let mut runs = history.into_iter();
    let latest = runs
        .next()
        .ok_or_else(|| invalid("Run the current prompt twice with live search."))?;
    let second = grounded_sample(store, id, &latest)?.ok_or_else(|| invalid(
        "The latest run must pass on this revision with a valid, nonempty sample and reported web searches.",
    ))?;
    for earlier in runs {
        if let Some(first) = grounded_sample(store, id, &earlier)? {
            if earlier.provider == latest.provider && earlier.model_version == latest.model_version {
                return Ok((latest, earlier, first, second));
            }
        }
    }
    Err(invalid("Another valid grounded run is needed on this revision and exact model. Choose Run and review to continue."))
}

fn evidence_key(run: &SpcRunRecord) -> String {
    format!("spc.studio.evidence.{}", run.id)
}

pub(super) fn check_weight(store: &pw_store::Store, id: &str) -> CmdResult<()> {
    crate::require_feature("spc-research")?;
    let (latest, _, before, after) = verified_runs(store, id)?;
    if store.spc_prompt(id)?.run_at != Some(latest.created_at) {
        return Err(invalid(
            "Run and review the current model output before applying weight.",
        ));
    }
    let before_json = before.json;
    if spc::stability(&before_json, &after).unwrap_or_default() < 0.5 {
        return Err(invalid(
            "The samples agree on direction for fewer than half their positions. Revise the prompt and test again.",
        ));
    }
    if store.meta(&evidence_key(&latest))?.is_none() {
        return Err(invalid(
            "Complete the grounded evidence and listing review first.",
        ));
    }
    Ok(())
}

pub(super) fn is_studio(prompt: &SpcPrompt) -> bool {
    prompt.source == SOURCE
}

impl Core {
    async fn studio_sample(&self, store: &pw_store::Store, prompt: &SpcPrompt, selection: &(String, String), form: &Value, first_model: Option<&str>) -> CmdResult<SpcView> {
        // Both runs open a fresh, bounded web-search session. A second sample does not inherit the first transcript.
        let run = self.spc_sample(prompt, true, Some((&selection.0, &selection.1)), true).await?;
        if run.provider != selection.0 || brain_model(form, &run.model) != brain_model(form, &selection.1)
            || first_model.is_some_and(|first| run.model != first)
        {
            return Err(invalid("The provider returned a different model version. Studio kept the saved results. Retry with the exact BRAIN model."));
        }
        if run.searches == 0 {
            return Err(invalid("The provider reported no web searches. Studio kept the saved results."));
        }
        self.keep_spc_sample(store, prompt, run).await
    }

    pub async fn spc_studio(&self, action: &str, input: Value) -> CmdResult<Value> {
        crate::require_feature("spc-research")?;
        let (_, store) = self.gate().await?;
        let encode = |value: SpcView| serde_json::to_value(value).map_err(|e| invalid(e.to_string()));
        if action == "models" {
            let form = self.spc_live_form().await?;
            if !form["modelFamily"]["choices"].is_array() {
                return Err(invalid("BRAIN did not return its SPC model choices."));
            }
            let connected = self.research_models().await?;
            let web_model_count = connected.iter().filter(|model| model.can_search).count();
            let models: Vec<_> = connected.iter().filter(|model| model.can_search).filter_map(|model| {
                let brain = brain_model(&form, &model.model)?;
                Some(json!({"provider":model.provider,"model":model.model,"brainModel":brain}))
            }).collect();
            return Ok(json!({"models":models,"webModelCount":web_model_count}));
        }
        if action == "portfolio" || action == "draft" {
            let (rows, coverage_available) = match self.spc_portfolio_rows().await {
                Ok(rows) => (rows, true),
                Err(_) if action == "draft" => (Vec::new(), false),
                Err(error) => return Err(error),
            };
            let (coverage, used) = spc::remote_portfolio(&rows, &store.spc_instruments()?);
            if action == "portfolio" {
                let active_prompts: Vec<_> = rows
                    .iter()
                    .filter(|row| spc::active_remote_submission(row))
                    .map(|row| {
                        json!({
                            "id":row["id"],"name":row["name"],"weight":row["weight"],
                            "model":row["modelFamily"],"frequency":row["updateFrequency"],
                            "legacy":spc::is_legacy_sample(&row["sampleOutput"]),
                            "countsForCoverage":spc::current_remote_sample(row).is_some(),
                        })
                    })
                    .collect();
                return Ok(
                    json!({"coverage": coverage, "activePrompts":active_prompts}),
                );
            }
            let (cap, _) = self.gate().await?;
            self.ensure_crew(cap.user_id(), &store, false).await;
            let crew = self.research().crew.clone();
            let idea = field(&input, "idea")?;
            if idea.chars().count() > 1000 {
                return Err(invalid("Keep the research idea under 1,001 characters."));
            }
            let house = input["houseRules"].as_str().unwrap_or_default();
            if house.chars().count() > 1000 {
                return Err(invalid("Keep house rules under 1,001 characters."));
            }
            let themes: Vec<_> = rows
                .iter()
                .filter(|row| spc::current_remote_sample(row).is_some())
                .filter_map(|row| row["prompt"].as_str())
                .map(|p| p.chars().take(380).collect::<String>())
                .take(30)
                .collect();
            let facts = json!({"guidance":idea, "activeResearchTheses":themes, "coveredSegments":coverage.segments,
                "uniqueHoldings":used.len(), "requirements":"Pick a distinct mechanism and named public sources. Prefer a weakly covered segment."});
            let (draft, write_note) = if crew.name().starts_with("rules") {
                (Value::Null, Some("Provider-backed research is disabled. Studio drafted the supplied hypothesis locally."))
            } else {
                match crew.spc_write(&facts).await {
                    Ok(draft) => (draft, None),
                    Err(_) => (Value::Null, Some("The assigned writer did not return a usable draft. Studio drafted the supplied hypothesis locally.")),
                }
            };
            let thesis = draft["thesis"].as_str().filter(|thesis| !thesis.trim().is_empty()).unwrap_or(idea);
            let region = known(&spc::REGIONS, draft["region"].as_str());
            let sector = known(&spc::SECTORS, draft["sector"].as_str());
            // Keep even a very long model-generated thesis from making the local fallback exceed the cap.
            let fallback_thesis = if thesis.encode_utf16().count() <= 1600 && !thesis.contains("Always finish with one complete JSON array") { thesis } else { idea };
            let (mut draft_save, _) = spc::design_prompt(fallback_thesis, region, sector);
            let contract = studio_contract(house);
            let budget = spc::TEXT_LIMIT.saturating_sub(contract.encode_utf16().count());
            let requirements = format!("Review public-source feasibility. No minimum counts or mandatory long/short balance. Keep promptText under {budget} UTF-16 code units. Pitwall adds the exact output contract, so focus on the research procedure and avoid redundancy.");
            let review = if let Some(procedure) = draft["promptText"].as_str() {
                crew.spc_review(&json!({"draft":procedure, "requirements":requirements})).await.ok()
            } else { None };
            let reviewed = review.as_ref().and_then(|value| value["promptText"].as_str()).unwrap_or_default();
            let mut text = fit_studio_prompt(reviewed, &contract);
            let mut note = None;
            if text.is_none() && !reviewed.trim().is_empty() {
                let procedure = studio_procedure(reviewed);
                let condensed = crew.spc_review(&json!({"draft":procedure,
                    "requirements":format!("Shorten this reviewed procedure to at most {budget} UTF-16 code units, aiming well below the limit. Keep the hypothesis, universe, exact signal, sources, ranking, horizon and return methods. Remove examples and repeated instructions. Pitwall appends house rules and the output contract. Return the condensed procedure in promptText.")
                })).await;
                text = condensed.ok().and_then(|result| fit_studio_prompt(result["promptText"].as_str()?, &contract));
                if text.is_some() {
                    note = Some("The reviewed research procedure was shortened to fit BRAIN’s limit.");
                }
            }
            if text.is_none() {
                text = fit_studio_prompt(&draft_save.prompt_text, &contract);
                note = Some("Studio saved a compact validation-first draft from the research hypothesis. Review the procedure before running it.");
            }
            let text = text.ok_or_else(|| invalid("Studio could not fit the research idea and required validation rules."))?;
            draft_save.prompt_text = text;
            if let Some(name) = draft["name"].as_str().filter(|name| !name.trim().is_empty()) {
                draft_save.name = name.chars().take(60).collect();
            }
            draft_save.frequency =
                known(&spc::FREQUENCIES, draft["frequency"].as_str()).unwrap_or_else(|| "Weekly".into());
            draft_save.source = SOURCE.into();
            draft_save.weight = 0.0;
            if spc::repeated_thesis(&store, thesis)?.is_some() {
                return Err(invalid("This thesis repeats a saved research idea."));
            }
            let mut view = self.spc_save(draft_save).await?;
            let notes = [write_note, note, (!coverage_available).then_some("BRAIN portfolio coverage was unavailable during drafting. Refresh it before weighting.")]
                .into_iter().flatten().map(str::to_owned).collect::<Vec<_>>();
            view.reviewed = (!notes.is_empty()).then_some(notes);
            return encode(view);
        }
        let id = field(&input, "id")?;
        let prompt = store.spc_prompt(id)?;
        if prompt
            .output_json
            .as_deref()
            .is_some_and(|sample| spc::is_legacy_sample(&json!(sample)))
        {
            return Err(invalid(
                "Legacy sample formats are excluded from readiness review.",
            ));
        }
        if action == "weight" && !is_studio(&prompt) {
            return Err(invalid(
                "Only Research Studio drafts use Studio weight assignment.",
            ));
        }
        match action {
            "run" | "pair" | "resume_pair" => {
                let provider = field(&input, "provider")?.to_owned();
                let model = field(&input, "model")?.to_owned();
                if prompt.status == "submitted" {
                    return Err(invalid("Choose a draft before running new samples."));
                }
                let form = self.spc_live_form().await?;
                if brain_model(&form, &model).is_none() {
                    return Err(invalid(format!(
                        "BRAIN's SPC form no longer lists {provider} · {model}. Refresh BRAIN models and choose a listed version. No model run was started."
                    )));
                }
                let selection = (provider, model);
                let matches_selection = |run: &SpcRunRecord| {
                    run.provider.as_deref() == Some(selection.0.as_str())
                        && run.model_version.as_deref().and_then(|name| brain_model(&form, name))
                            == brain_model(&form, &selection.1)
                };
                let mut first_model = None;
                let has_pair = verified_runs(&store, id).is_ok_and(|(latest, _, _, _)| {
                    matches_selection(&latest) && prompt.run_at == Some(latest.created_at)
                });
                if action == "resume_pair" && has_pair {
                    return encode(self.spc_view(&store, id).await?);
                }
                if action != "pair" || !has_pair {
                    for run in store.spc_run_history(id)? {
                        if grounded_sample(&store, id, &run)?.is_some() {
                            if matches_selection(&run) {
                                first_model = run.model_version;
                                break;
                            }
                        }
                    }
                }
                if first_model.is_none() {
                    let first = self.studio_sample(&store, &prompt, &selection, &form, None).await?;
                    if action == "run" {
                        return encode(first);
                    }
                    first_model = first.prompt.model_version;
                }
                if store.spc_prompt(id)?.prompt_text != prompt.prompt_text {
                    return Err(invalid(
                        "The draft changed during the first run. Review the revision before continuing.",
                    ));
                }
                encode(self.studio_sample(&store, &prompt, &selection, &form, first_model.as_deref()).await?)
            }
            "evidence" => {
                let (latest, earlier, first, second) = verified_runs(&store, id)?;
                if spc::stability(&first.json, &second).unwrap_or_default() < 0.5 {
                    return Err(invalid("The two samples agree on fewer than half their names and directions. Inspect the samples and revise the signal or universe, or run a fresh pair."));
                }
                if input["reuse"].as_bool() == Some(true)
                    && let Some(value) = store.meta(&evidence_key(&latest))?
                    && let Ok(value) = serde_json::from_str::<Value>(&value)
                    && value["earlier"].as_str() == Some(earlier.id.as_str())
                {
                    return Ok(value);
                }
                let mut union = std::collections::BTreeMap::new();
                for position in first.positions.iter().chain(&second.positions) {
                    union.insert(
                        (
                            position.isin.clone(),
                            position.mic.clone(),
                            position.ticker.clone(),
                        ),
                        position,
                    );
                }
                let lookups: Vec<_> = union
                    .values()
                    .map(|p| pw_auto::spc_listings::Lookup {
                        isin: p.isin.clone(),
                        mic: p.mic.clone(),
                        ticker: p.ticker.clone(),
                    })
                    .collect();
                let base = std::env::var("PITWALL_OPENFIGI_URL")
                    .unwrap_or_else(|_| pw_auto::spc_listings::OPENFIGI.into());
                let listings = pw_auto::spc_listings::verify(&base, self.openfigi_key().as_deref(), &lookups)
                    .await
                    .map_err(|e| invalid(e.to_string()))?;
                if listings.len() != lookups.len() || listings.iter().any(|p| p.status.as_str() != "listed") {
                    let unresolved = lookups.iter().zip(&listings).filter(|(_, row)| row.status.as_str() != "listed")
                        .map(|(lookup, _)| format!("{} · {} · {}", lookup.ticker, lookup.mic, lookup.isin))
                        .collect::<Vec<_>>();
                    let detail = if unresolved.is_empty() { "OpenFIGI did not return a result for every listing.".into() }
                        else { unresolved.join("; ") };
                    return Err(invalid(format!("Verify the exact listing and rerun the prompt. Unresolved: {detail}")));
                }
                let sample: Vec<_> = second
                    .positions
                    .iter()
                    .map(|p| format!("{} {} {} signed {}", p.ticker, p.isin, p.mic, p.confidence_score))
                    .collect();
                let question = format!(
                    "Audit this SPC thesis: {}. Check these predictions against dated public sources: {}. For each, identify supported and unsupported claims, and provide links to primary evidence for the signal, catalyst or return anchor. Treat claims as hypotheses, never infer missing evidence.",
                    prompt.thesis,
                    sample.join("; ")
                );
                let report = self
                    .public_research(
                        question,
                        (
                            latest.provider.clone().unwrap_or_default(),
                            latest.model_version.clone().unwrap_or_default(),
                        ),
                        vec![],
                        true,
                    )
                    .await?;
                let documented = report.report["sources"].as_array().is_some_and(|sources| {
                    sources.iter().any(|source| {
                        source["url"]
                            .as_str()
                            .is_some_and(|url| url.starts_with("https://"))
                            && source["finding"]
                                .as_str()
                                .is_some_and(|finding| !finding.trim().is_empty())
                    })
                });
                if report.searches == 0 || !documented {
                    return Err(invalid(
                        "Evidence review requires linked findings, reported web search and at least 50% agreement on names and direction across both runs.",
                    ));
                }
                let value = json!({"report":report.report, "searches":report.searches,"listings":listings.len(),"earlier":earlier.id});
                store.set_meta(&evidence_key(&latest), &value.to_string())?;
                Ok(value)
            }
            "sector" => encode(
                self.spc_set_sector(
                    id.into(),
                    field(&input, "isin")?.into(),
                    field(&input, "sector")?.into(),
                )
                .await?,
            ),
            "review" | "weight" => {
                let (latest, _, first, second) = verified_runs(&store, id)?;
                let mine = self.spc_view(&store, id).await?;
                let rows = self.spc_portfolio_rows().await?;
                let (coverage, holdings) = spc::remote_portfolio(&rows, &store.spc_instruments()?);
                let overlap = second
                    .positions
                    .iter()
                    .filter(|p| holdings.contains(&p.isin))
                    .count();
                let new_segments: Vec<_> = mine
                    .segments
                    .iter()
                    .filter(|s| !coverage.segments.contains_key(*s))
                    .collect();
                let evidence = store
                    .meta(&evidence_key(&latest))?
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok());
                let before: std::collections::HashMap<_, _> = first
                    .positions
                    .iter()
                    .map(|p| (&p.isin, p.confidence_score))
                    .collect();
                let common: Vec<_> = second
                    .positions
                    .iter()
                    .filter_map(|p| before.get(&p.isin).map(|old| (*old, p.confidence_score)))
                    .collect();
                let flips = common.iter().filter(|(a, b)| a.signum() != b.signum()).count();
                let drift = (!common.is_empty())
                    .then(|| common.iter().map(|(a, b)| (a - b).abs()).sum::<f64>() / common.len() as f64);
                let gross = second
                    .positions
                    .iter()
                    .map(|p| p.confidence_score.abs())
                    .sum::<f64>();
                let confidence_grades = second
                    .positions
                    .iter()
                    .map(|position| (position.confidence_score * 100.0).round() as i32)
                    .collect::<HashSet<_>>()
                    .len();
                let longs = second
                    .positions
                    .iter()
                    .filter(|position| position.confidence_score > 0.0)
                    .count();
                let net = second.positions.iter().map(|p| p.confidence_score).sum::<f64>();
                let form = self.spc_live_form().await?;
                let accepted = latest
                    .model_version
                    .as_deref()
                    .and_then(|model| brain_model(&form, model))
                    .is_some();
                let ready = accepted && check_weight(&store, id).is_ok();
                if action == "weight" {
                    if input["confirmed"] != true {
                        return Err(invalid("Confirm the sources and weight."));
                    }
                    check_weight(&store, id)?;
                    let _guard = self.spc_write_lock()?;
                    if prompt.status == "submitted" {
                        return Err(invalid("This draft is already submitted."));
                    }
                    let weight = input["weight"]
                        .as_f64()
                        .filter(|v| valid_weight(*v))
                        .ok_or_else(|| invalid("Enter a valid weight."))?;
                    let mut current = store.spc_prompt(id)?;
                    if current != prompt {
                        return Err(invalid("The draft changed during review. Refresh and try again."));
                    }
                    current.weight = weight;
                    spc_payload(
                        &current,
                        current.output_json.as_deref().unwrap_or_default(),
                        &form,
                    )?;
                    store.set_studio_weight(id, weight, &latest.id)?;
                    return encode(self.spc_view(&store, id).await?);
                }
                Ok(
                    json!({"ready":ready,"modelAccepted":accepted,"coverage":coverage,"overlap":overlap,"uniqueAdded":second.positions.len()-overlap,
                    "newSegments":new_segments,"sameSide":spc::stability(&first.json,&second),"directionFlips":flips,
                    "confidenceDrift":drift,"netExposure": net / gross,"confidenceGrades":confidence_grades,
                    "longs":longs,"shorts":second.positions.len()-longs,"evidence":evidence,"model":latest.model_version}),
                )
            }
            _ => Err(invalid("Unknown Research Studio action.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_reserves_utf16_space_for_house_rules_and_the_full_contract() {
        let house = "📘".repeat(1000);
        let contract = studio_contract(&house);
        let budget = spc::TEXT_LIMIT - contract.encode_utf16().count();
        let body = "x".repeat(budget);
        let exact = fit_studio_prompt(&format!("{body}\n\n{}", spc::OUTPUT_FORMAT), &contract).unwrap();
        assert_eq!(exact.encode_utf16().count(), spc::TEXT_LIMIT);
        assert!(exact.contains(&house));
        assert!(exact.ends_with(spc::OUTPUT_FORMAT));
        assert_eq!(exact.matches(spc::OUTPUT_FORMAT).count(), 1);
        assert!(fit_studio_prompt(&format!("{body}📘"), &contract).is_none());
        let idea = format!("Look for dated regulatory approvals in {}", "📘".repeat(950));
        let fallback = spc::design_prompt(&idea, None, None).0;
        let fitted = fit_studio_prompt(&fallback.prompt_text, &contract).unwrap();
        assert!(fitted.contains(&idea));
        assert!(fitted.contains("Confirm the exact primary ordinary share, ticker, ISIN and MIC"));
        assert!(fitted.ends_with(spc::OUTPUT_FORMAT));
    }

    #[test]
    fn studio_coverage_accepts_only_active_positive_weight_current_samples() {
        let sample = json!([{"company_name":"SAP SE","ticker":"SAP","isin":"DE0007164600","mic":"XETR",
            "confidence_score":0.4,"investment_horizon":20,"return_prediction":0.03}])
        .to_string();
        assert!(spc::current_remote_sample(
            &json!({"status":"Active: Stable Output","weight":"0.01","sampleOutput":sample})
        ).is_some());
        assert!(spc::current_remote_sample(
            &json!({"status":"Active","weight":0,"sampleOutput":sample})
        ).is_none());
        assert!(spc::current_remote_sample(
            &json!({"status":"Active: Unstable Output","weight":0.1,"sampleOutput":sample})
        ).is_none());
        assert!(spc::current_remote_sample(
            &json!({"status":"Active","weight":0.1,"sampleOutput":"{\"DE0007164600|XETR\":0.4}"})
        ).is_none());
        assert!(spc::current_remote_sample(
            &json!({"status":"Pending","weight":0.1,"sampleOutput":sample})
        ).is_none());
    }

    #[test]
    fn readiness_rejects_mixed_models_and_requires_reviewed_evidence() {
        let folder = tempfile::tempdir().unwrap();
        let store = pw_store::Store::open(folder.path().join("studio.db")).unwrap();
        let draft = store
            .save_spc_prompt(&SpcPromptDraft {
                name: "Coverage fixture".into(),
                prompt_text: "Find dated evidence of earnings revisions.".into(),
                frequency: "Weekly".into(),
                source: SOURCE.into(),
                ..Default::default()
            })
            .unwrap();
        let output = json!([{"company_name":"SAP SE","ticker":"SAP","isin":"DE0007164600","mic":"XETR",
            "confidence_score":0.4,"investment_horizon":20,"return_prediction":0.03}])
        .to_string();
        let checked = spc::check_output(&output);
        let record = |model| {
            store
                .record_spc_output_for(
                    &draft.id,
                    &output,
                    &checked.problems,
                    Some("Claude"),
                    Some(model),
                    &checked.instruments(),
                    Some(SpcRunOrigin {
                        prompt_text: &draft.prompt_text,
                        provider: Some("anthropic"),
                        searched: Some(true),
                        searches: Some(2),
                    }),
                )
                .unwrap()
        };
        record("claude-model-a");
        record("claude-model-b");
        assert!(verified_runs(&store, &draft.id).is_err());
        let first_valid = store.spc_run_history(&draft.id).unwrap()[0].id.clone();
        // Older builds put unsuccessful attempts in history. A later successful replay can still
        // pair with the first, rather than asking for two more grounded requests.
        store.record_spc_output_for(&draft.id, "[]", &["no positions".into()], Some("Claude"),
            Some("claude-model-b"), &[], Some(SpcRunOrigin {
                prompt_text: &draft.prompt_text, provider: Some("anthropic"),
                searched: Some(true), searches: Some(6),
            })).unwrap();
        assert!(verified_runs(&store, &draft.id).is_err());
        record("claude-model-b");
        let (latest, earlier, _, _) = verified_runs(&store, &draft.id).unwrap();
        assert_eq!(earlier.id, first_valid);
        assert!(check_weight(&store, &draft.id).is_err());
        store.set_meta(&evidence_key(&latest), "{}").unwrap();
        assert!(check_weight(&store, &draft.id).is_ok());
        store.set_studio_weight(&draft.id, 0.1, &latest.id).unwrap();
        assert_eq!(store.spc_prompt(&draft.id).unwrap().weight, 0.1);
    }
}
