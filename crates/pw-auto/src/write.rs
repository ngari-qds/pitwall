//! "Write with AI": the Engineer writes from your idea, for the Workbench's Regular alpha, a new
//! template and the SuperAlpha lab. Everything it writes is checked like any other simulation
//! (compiles in the scope, the structure and data asked for, never simulated before) before you
//! see it; what fails is dropped and counted.

use pw_brain::{Settings, SimulationKind};
use pw_fx::Catalog;
use pw_store::Store;
use serde::{Deserialize, Serialize};

use crate::generator;
use crate::invent::{InventRequest, ideas_from_drafts, spec_of};
use crate::race::{ManualRequest, Preflight};

/// The most drafts one request asks for.
pub const MAX_WRITTEN: usize = 12;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteRequest {
    /// `alpha` or `superalpha`.
    pub kind: String,
    pub settings: Settings,
    /// Your idea, in your words.
    pub idea: String,
    #[serde(default)]
    pub count: usize,
    /// Structures to write (`singleField`, `singleDataset`, `crossDataset`); empty: any.
    #[serde(default)]
    pub structures: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub datasets: Vec<String>,
    #[serde(default)]
    pub fields: Vec<String>,
    /// SuperAlphas: self (every selection keeps `own`) or non-self; `None` leaves them as written.
    #[serde(default)]
    pub own: Option<bool>,
    #[serde(default)]
    pub super_goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WrittenDraft {
    /// The regular alpha's expression (empty for a SuperAlpha).
    pub expression: String,
    pub selection: Option<String>,
    pub combo: Option<String>,
    pub rationale: String,
    pub preflight: Preflight,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub drafts: Vec<WrittenDraft>,
    /// Drafts dropped by the checks.
    pub dropped: usize,
    /// Who wrote them.
    pub crew: String,
    /// Why nothing could be written (no provider, a failure), when that is so.
    pub error: Option<String>,
}

/// Quartiles of a list (lowest, median, highest quarter), for the brief.
fn spread(mut v: Vec<f64>) -> Option<String> {
    v.retain(|x| x.is_finite());
    if v.len() < 4 {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    Some(format!("{:.2} / {:.2} / {:.2}", q(0.25), q(0.5), q(0.75)))
}

/// What the Engineer is told when you write no idea: decide yourself, from your live alphas in
/// this region and delay (how many, their categories, turnover, Sharpe and operator counts, the
/// neutralizations they use) and, for SuperAlphas, the selections and combos tried before.
pub fn auto_brief(store: &Store, req: &WriteRequest) -> crate::race::Result<String> {
    if req.kind == "superalpha" {
        let vocabulary = crate::superalpha::vocabulary();
        let properties = vocabulary
            .attributes
            .iter()
            .map(|field| field.name)
            .collect::<Vec<_>>()
            .join(", ");
        return Ok(format!(
            "Design independent SuperAlpha experiments using BRAIN selection properties: {properties}. Use an ownership gate only as requested. Rank using different combinations of coverage, complexity, turnover and correlation, and vary the weighting mechanism. Valid generate_stats members include {}. Use named operators only in their allowed scope.",
            vocabulary.stats.join(", ")
        ));
    }

    let s = &req.settings;
    let live = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("REGULAR".into()),
        status: Some("ACTIVE".into()),
        region: Some(s.region.clone()),
        delay: Some(i64::from(s.delay)),
        limit: Some(100_000),
        ..Default::default()
    })?;
    let mut facts = vec![format!(
        "{} live regular alpha(s) of yours in {} delay {}.",
        live.len(),
        s.region,
        s.delay
    )];
    let metric = |f: fn(&pw_store::alphas::Metrics) -> Option<f64>| {
        live.iter()
            .filter_map(|a| a.is.as_ref().and_then(f))
            .collect::<Vec<_>>()
    };
    if let Some(t) = spread(metric(|m| m.turnover)) {
        facts.push(format!("Turnover (quartiles): {t}."));
    }
    if let Some(t) = spread(metric(|m| m.sharpe)) {
        facts.push(format!("Sharpe (quartiles): {t}."));
    }
    if let Some(t) = spread(
        live.iter()
            .filter_map(|a| a.operator_count.map(|n| n as f64))
            .collect(),
    ) {
        facts.push(format!("Operators per alpha (quartiles): {t}."));
    }
    let mut neut: std::collections::BTreeMap<String, usize> = Default::default();
    for a in &live {
        if let Some(n) = &a.neutralization {
            *neut.entry(n.clone()).or_default() += 1;
        }
    }
    if !neut.is_empty() {
        facts.push(format!(
            "Neutralizations: {}.",
            neut.iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let spec = spec_of(&InventRequest {
        settings: s.clone(),
        count: 1,
        strategy: Default::default(),
        categories: req.categories.clone(),
        datasets: req.datasets.clone(),
        fields: req.fields.clone(),
        dataset_groups: false,
        rules: Default::default(),
        structures: req.structures.clone(),
        kinds: Vec::new(),
        templates: false,
        ai: true,
        ai_count: None,
        theme: None,
        seed: 0,
    });
    let cats = crate::supercampaign::your_categories(store, &spec)?;
    if !cats.is_empty() {
        facts.push(format!("Data categories they use most: {}.", cats.join(", ")));
    }
    let text = format!(
        "No idea was written: decide yourself. Write alphas that would diversify these live alphas: other data categories              and other mechanisms than theirs, each draft a different economic idea, with turnover and operator counts in a              sensible range. What is there: {}",
        facts.join(" ")
    );
    Ok(text)
}

/// A SuperAlpha pair as a draft, made self or non-self as asked and checked like a simulation
/// (`None`: it does not compile, cannot be made as asked, or was simulated before).
fn super_draft(
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    req: &WriteRequest,
    selection: &str,
    combo: &str,
    rationale: &str,
) -> crate::race::Result<Option<WrittenDraft>> {
    if !crate::combos::correlation_reducers(combo) {
        return Ok(None);
    }
    match req.super_goal.as_deref() {
        Some("combo") if !crate::combos::diversifying_program(combo) => return Ok(None),
        Some("atom" | "powerPool" | "both") if !selection.contains("&&") => return Ok(None),
        Some("atom") if !selection.contains("\"ATOM\"") || selection.contains("\"POWER_POOL\"") => {
            return Ok(None);
        }
        Some("powerPool") if !selection.contains("\"POWER_POOL\"") || selection.contains("\"ATOM\"") => {
            return Ok(None);
        }
        Some("both") if !(selection.contains("\"ATOM\"") && selection.contains("\"POWER_POOL\"")) => {
            return Ok(None);
        }
        _ => {}
    }
    let selection = match req.own {
        Some(own) => match crate::supercampaign::with_own(selection, own) {
            Some(s) => s,
            None => return Ok(None),
        },
        None => selection.to_string(),
    };
    let mut settings = req.settings.clone();
    crate::driver::fit_settings(&mut settings, SimulationKind::Super, &[&selection, combo]);
    let request = ManualRequest {
        expression: String::new(),
        settings,
        label: None,
        hypothesis_id: None,
        kind: SimulationKind::Super,
        selection: Some(selection),
        combo: Some(combo.to_string()),
    };
    // Shown and sent with every keyword parameter written out.
    let request = crate::race::with_keywords(request, catalog);
    let preflight = crate::race::preflight(store, catalog, &request)?;
    if !preflight.simulatable || preflight.duplicate.is_some() {
        return Ok(None);
    }
    Ok(Some(WrittenDraft {
        expression: String::new(),
        selection: request.selection,
        combo: request.combo,
        rationale: rationale.to_string(),
        preflight,
    }))
}

/// Asks the Engineer to write from your idea (or, with none, from [`auto_brief`]), and keeps
/// what passes the checks.
pub async fn write(
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    crew: &dyn crate::crew::Crew,
    crew_label: &str,
    req: &WriteRequest,
) -> crate::race::Result<Written> {
    // No idea written: the Engineer decides, from a brief of what is there.
    let brief;
    let idea = if req.idea.trim().is_empty() {
        brief = auto_brief(store, req)?;
        brief.as_str()
    } else {
        req.idea.trim()
    };
    let mut out = Written {
        drafts: Vec::new(),
        dropped: 0,
        crew: crew_label.to_string(),
        error: None,
    };
    if req.kind != "superalpha"
        && let Some(why) = crew_label.strip_prefix("rules")
    {
        let why = why.trim().trim_matches(['(', ')']);
        out.error = Some(if why.is_empty() {
            "no AI provider is connected (Settings → AI & crew)".into()
        } else {
            format!("no AI is available: {why}")
        });
        return Ok(out);
    }
    let n = req.count.clamp(1, MAX_WRITTEN);
    let inv = InventRequest {
        settings: req.settings.clone(),
        count: n,
        strategy: Default::default(),
        categories: req.categories.clone(),
        datasets: req.datasets.clone(),
        fields: req.fields.clone(),
        dataset_groups: false,
        rules: Default::default(),
        structures: req.structures.clone(),
        kinds: Vec::new(),
        templates: false,
        ai: true,
        ai_count: Some(n),
        theme: None,
        seed: 0,
    };
    let mut spec = spec_of(&inv);
    spec.use_ai = true;
    spec.superalpha.own = req.own;
    let superalpha = req.kind == "superalpha";
    let fields: Vec<String> = if superalpha {
        Vec::new()
    } else {
        let pool = generator::load_pool(store, &spec.scope)?;
        generator::data_fields(&spec, &pool)
            .into_iter()
            .take(200)
            .map(generator::field_brief)
            .collect()
    };
    let super_idea = superalpha.then(|| {
        let operators = ["generate_stats", "self_corr", "if_else", "reduce_sum", "reduce_max", "reduce_avg", "ts_std_dev", "ts_mean", "ts_median", "ts_ir", "ts_zscore", "ts_max", "abs", "sqrt", "exp", "rank", "sigmoid", "log", "tanh"];
        let available: Vec<_> = operators.into_iter().filter(|name| catalog.operator(name).is_some_and(|op| op.scopes.contains(&pw_fx::Scope::Combo))).collect();
        let properties = crate::superalpha::vocabulary().attributes.into_iter().map(|property| property.name).collect::<Vec<_>>();
        format!("{idea}\nSelection properties: {}. Use documented predicates, including in(classifications, \"ATOM\") and in(classifications, \"POWER_POOL\"). Return the score when the filters pass and nan otherwise using the ternary operator. COMBO operators: {}. self_corr requires a positive integer window. Reduce only its correlation matrix or a transformation of it.", properties.join(", "), available.join(", "))
    });
    let written = crew
        .write(
            if superalpha { "superalpha" } else { "alpha" },
            &spec,
            super_idea.as_deref().unwrap_or(idea),
            &fields,
            n,
        )
        .await;
    if superalpha {
        let (used_selections, used_combos) = crate::supercampaign::used_parts(store)?;
        let used_combos: std::collections::HashSet<_> = used_combos
            .iter()
            .map(|combo| crate::combos::skeleton(combo))
            .collect();
        let claim = |draft: &WrittenDraft| -> pw_store::Result<bool> {
            if req.own.is_some() {
                let selection = crate::supercampaign::squash(draft.selection.as_deref().unwrap_or_default());
                Ok(!used_selections.contains(&selection)
                    && store.claim_drafts(&[("super-selection", &selection)])?)
            } else {
                let combo = crate::combos::skeleton(draft.combo.as_deref().unwrap_or_default());
                Ok(!used_combos.contains(&combo) && store.claim_drafts(&[("super-combo", &combo)])?)
            }
        };
        let (drafts, why) = match written {
            Ok(d) => (d, None),
            Err(e) => (Vec::new(), Some(e)),
        };
        for d in &drafts {
            let Some((selection, combo)) = crate::supercampaign::parse_loose(&d.expression) else {
                out.dropped += 1;
                continue;
            };
            if let Some(draft) = super_draft(store, catalog, req, &selection, &combo, &d.rationale)?
                && claim(&draft)?
            {
                out.drafts.push(draft);
            } else {
                out.dropped += 1;
            }
        }
        // Nothing usable from the AI: selections from BRAIN's selection fields, placed where your
        // alphas are, then combos from the ingredient grammar, each pair checked the same way.
        if out.drafts.len() < n {
            let reason = why.unwrap_or_else(|| {
                format!(
                    "The AI Engineer supplied {} checked pairs for {n} requested",
                    out.drafts.len()
                )
            });
            let seed = pw_store::now_ms();
            if req.super_goal.as_deref() == Some("combo") {
                let has = |name: &str| {
                    catalog
                        .operator(name)
                        .is_some_and(|op| op.scopes.contains(&pw_fx::Scope::Combo))
                };
                let used: Vec<_> = used_combos
                    .iter()
                    .cloned()
                    .chain(store.draft_identities("super-combo")?)
                    .collect();
                let check = |formula: &str| {
                    crate::combos::diversifying_program(formula)
                        && pw_fx::check(
                            formula,
                            catalog,
                            &pw_fx::CheckOptions {
                                scope: pw_fx::Scope::Combo,
                                ..Default::default()
                            },
                        )
                        .is_simulatable()
                };
                let mut rng = crate::rng::Rng::for_wave(seed, 0, "ai-combo-fallback");
                for combo in
                    crate::combos::fresh_diversifying(&mut rng, n - out.drafts.len(), &used, &has, &check)
                {
                    if let Some(draft) = super_draft(
                        store,
                        catalog,
                        req,
                        "1",
                        &combo,
                        "Rules-generated risk and correlation weight",
                    )? && claim(&draft)?
                    {
                        out.drafts.push(draft);
                    }
                }
                out.error = Some(format!(
                    "{reason}. Rules supplied {} checked alternatives.",
                    out.drafts.len()
                ));
                return Ok(out);
            }
            if let Some(target) = match req.super_goal.as_deref() {
                Some("atom") => Some(crate::supercampaign::ComponentPool::Atom),
                Some("powerPool") => Some(crate::supercampaign::ComponentPool::PowerPool),
                Some("both") => Some(crate::supercampaign::ComponentPool::Both),
                _ => None,
            } {
                let used = used_selections
                    .iter()
                    .cloned()
                    .chain(store.draft_identities("super-selection")?)
                    .collect();
                let check = |selection: &str| {
                    pw_fx::check(
                        selection,
                        catalog,
                        &pw_fx::CheckOptions {
                            scope: pw_fx::Scope::Selection,
                            ..Default::default()
                        },
                    )
                    .is_simulatable()
                };
                for selection in crate::supercampaign::targeted_selections(
                    req.own.unwrap_or(true),
                    target,
                    seed,
                    n - out.drafts.len(),
                    &used,
                    &check,
                ) {
                    if let Some(draft) = super_draft(
                        store,
                        catalog,
                        req,
                        &selection,
                        "1",
                        "Rules-generated selection for the chosen component pool",
                    )? && claim(&draft)?
                    {
                        out.drafts.push(draft);
                    }
                }
                out.error = Some(format!(
                    "{reason}. Rules supplied {} checked alternatives.",
                    out.drafts.len()
                ));
                return Ok(out);
            }
            let options = crate::supercampaign::fresh_options_with(store, &spec, seed, 0, false)?;
            let mut used_selections: Vec<&str> = Vec::new();
            let mut k = 0usize;
            for o in &options {
                if out.drafts.len() >= n {
                    break;
                }
                // A different selection each, the combos taken in turn.
                if used_selections.contains(&o.selection.as_str()) {
                    continue;
                }
                let combos: Vec<&crate::supercampaign::SuperOption> =
                    options.iter().filter(|x| x.selection == o.selection).collect();
                let pick = combos[k % combos.len()];
                k += 1;
                used_selections.push(&o.selection);
                let why = crate::supercampaign::describe(&pick.selection, &pick.combo, None);
                if let Some(draft) = super_draft(store, catalog, req, &pick.selection, &pick.combo, &why)?
                    && claim(&draft)?
                {
                    out.drafts.push(draft);
                }
            }
            out.error = Some(if out.drafts.is_empty() {
                format!("{reason}; Pitwall's selection grammar found nothing new either")
            } else {
                format!(
                    "{reason}; these {} come from Pitwall's selection grammar instead",
                    out.drafts.len()
                )
            });
        }
    } else {
        let drafts = match written {
            Ok(d) => d,
            Err(e) => {
                out.error = Some(e);
                return Ok(out);
            }
        };
        let (ideas, dropped) = ideas_from_drafts(store, catalog, &inv, &drafts, &[])?;
        out.dropped = dropped;
        out.drafts = ideas
            .into_iter()
            .map(|i| WrittenDraft {
                expression: i.expression,
                selection: None,
                combo: None,
                rationale: i.rationale,
                preflight: i.preflight,
            })
            .collect();
        if out.drafts.is_empty() {
            out.error = Some(format!(
                "the Engineer wrote {} draft(s), and none passed the checks (did not compile here, another structure or data, or simulated before)",
                drafts.len()
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        serde_json::from_value(serde_json::json!({
            "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1,
            "decay": 0, "neutralization": "SUBINDUSTRY", "truncation": 0.08,
            "pasteurization": "ON", "unitHandling": "VERIFY", "nanHandling": "OFF",
            "language": "FASTEXPR", "visualization": false
        }))
        .unwrap()
    }

    /// The AI wrote nothing usable (a model too small answers with no drafts): the SuperAlpha
    /// drafts come from Pitwall's selection grammar instead, each a different selection with a
    /// combo, checked like a simulation, and the note says why.
    #[tokio::test]
    async fn superalphas_come_from_the_grammar_when_the_ai_writes_none() {
        let store = Store::open_in_memory().unwrap();
        let req = WriteRequest {
            kind: "superalpha".into(),
            settings: settings(),
            idea: String::new(),
            count: 4,
            structures: Vec::new(),
            categories: Vec::new(),
            datasets: Vec::new(),
            fields: Vec::new(),
            own: Some(true),
            super_goal: None,
        };
        // The rules crew writes nothing; under an AI's label the run goes on to the grammar.
        let crew = crate::crew::RuleCrew;
        let out = write(&store, &pw_fx::NoCatalog, &crew, "nvidia: tiny-e4b", &req)
            .await
            .unwrap();
        assert!(!out.drafts.is_empty(), "{:?}", out.error);
        let selections: std::collections::HashSet<_> =
            out.drafts.iter().map(|d| d.selection.clone()).collect();
        assert_eq!(selections.len(), out.drafts.len(), "a different selection each");
        for d in &out.drafts {
            let sel = d.selection.as_deref().unwrap();
            assert!(sel.contains("own"), "self, as asked: {sel}");
            assert!(d.combo.as_deref().is_some_and(|c| !c.is_empty()));
            assert!(d.preflight.simulatable);
        }
        assert!(
            out.error
                .as_deref()
                .is_some_and(|e| e.contains("selection grammar")),
            "{:?}",
            out.error
        );
    }

    #[tokio::test]
    async fn without_ai_it_says_so_and_writes_nothing() {
        let store = Store::open_in_memory().unwrap();
        let req = WriteRequest {
            kind: "alpha".into(),
            settings: settings(),
            idea: "analyst revisions lead prices".into(),
            count: 4,
            structures: Vec::new(),
            categories: Vec::new(),
            datasets: Vec::new(),
            fields: Vec::new(),
            own: None,
            super_goal: None,
        };
        let crew = crate::crew::RuleCrew;
        let out = write(&store, &pw_fx::NoCatalog, &crew, "rules (no API key)", &req)
            .await
            .unwrap();
        assert!(out.drafts.is_empty());
        assert_eq!(out.error.as_deref(), Some("no AI is available: no API key"));
        let empty = WriteRequest {
            idea: "  ".into(),
            ..req
        };
        // An empty idea is not refused: the Engineer would be briefed from your live alphas.
        let out = write(&store, &pw_fx::NoCatalog, &crew, "rules", &empty)
            .await
            .unwrap();
        assert!(out.drafts.is_empty() && out.error.is_some());
    }
}

#[cfg(test)]
mod brief_tests {
    use super::*;

    fn req(kind: &str, idea: &str) -> WriteRequest {
        WriteRequest {
            kind: kind.into(),
            settings: Settings::usa_default(),
            idea: idea.into(),
            count: 4,
            structures: Vec::new(),
            categories: Vec::new(),
            datasets: Vec::new(),
            fields: Vec::new(),
            own: None,
            super_goal: None,
        }
    }

    #[tokio::test]
    async fn with_no_idea_the_engineer_is_briefed_from_your_live_alphas() {
        let store = Store::open_in_memory().unwrap();
        for (i, (turnover, sharpe)) in [(0.05, 1.2), (0.12, 1.6), (0.3, 1.9), (0.45, 2.4)]
            .into_iter()
            .enumerate()
        {
            let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
                "id": format!("LIVE{i}"), "type": "REGULAR", "status": "ACTIVE",
                "settings": serde_json::to_value(Settings::usa_default()).unwrap(),
                "regular": {"code": "rank(close)", "operatorCount": 2 + i},
                "is": {"sharpe": sharpe, "turnover": turnover, "fitness": 1.0}
            }))
            .unwrap();
            store.upsert_alpha(&a, None).unwrap();
        }
        let brief = auto_brief(&store, &req("superalpha", "")).unwrap();
        assert!(brief.contains("selection properties") && brief.contains("generate_stats"));
        assert!(!brief.contains("4 live regular alpha(s)"));
        let regular = auto_brief(&store, &req("alpha", "")).unwrap();
        assert!(regular.contains("diversify these live alphas"), "{regular}");
        // An empty idea is no longer refused: without a provider it says so instead.
        let out = write(
            &store,
            &pw_fx::NoCatalog,
            &crate::crew::RuleCrew,
            "rules",
            &req("superalpha", "  "),
        )
        .await
        .unwrap();
        assert!(
            out.error
                .as_deref()
                .unwrap_or_default()
                .contains("no AI provider"),
            "{out:?}"
        );
    }
}
