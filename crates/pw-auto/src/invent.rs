//! Fresh ideas on request (the Workbench's Invent bench): the generator's grammar, and templates if
//! you want them, drafting expressions for one scope without AI and without a simulation. Each
//! idea is checked like a Workbench simulation and has never been simulated before; you choose
//! which to send.

use std::collections::HashMap;

use pw_brain::Settings;
use pw_fx::Catalog;
use pw_store::Store;
use serde::{Deserialize, Serialize};

use crate::generator::{self, History};
use crate::race::{ManualRequest, Preflight};
use crate::spec::{CampaignSpec, DataStrategy, ScopeSpec, SettingsSpec, SourceMix};

/// At most this many ideas per request.
pub const MAX_IDEAS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InventRequest {
    pub settings: Settings,
    pub count: usize,
    #[serde(default)]
    pub strategy: DataStrategy,
    /// Data categories to draw from (empty: any).
    #[serde(default)]
    pub categories: Vec<String>,
    /// Datasets to draw from (empty: any of the categories').
    #[serde(default)]
    pub datasets: Vec<String>,
    /// Fields to draw from (empty: any of the datasets').
    #[serde(default)]
    pub fields: Vec<String>,
    /// Also the datasets' own group fields (not only industry, subindustry, sector…).
    #[serde(default)]
    pub dataset_groups: bool,
    /// Fields picked by what they are (prefix, words, type, meaning, crowding, coverage).
    #[serde(default)]
    pub rules: crate::fieldrules::FieldRules,
    /// Structures to make (`singleField`, `singleDataset`, `crossDataset`); empty: all three.
    #[serde(default)]
    pub structures: Vec<String>,
    /// Kinds of idea (`nesting`, `arithmetic`, `transform`, `logic`) or shape ids; empty: all.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Also fill the template library.
    #[serde(default)]
    pub templates: bool,
    /// Ask the AI Engineer for the ideas, split across the structures (when a provider is
    /// connected); the rules draft what it does not.
    #[serde(default)]
    pub ai: bool,
    /// How many of the ideas the Engineer drafts (default: all of `count`, up to its limit).
    #[serde(default)]
    pub ai_count: Option<usize>,
    /// A theme preset (`power-pool`, `single-dataset`, `lean`) every idea keeps within.
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub seed: i64,
}

/// Ideas, and who drafted the AI ones (or why there are none).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invented {
    pub ideas: Vec<Idea>,
    /// `rules (…why)` when no provider drafted; otherwise the crew that did.
    pub crew: String,
    /// Ideas the Engineer drafted that passed every check.
    pub ai_ideas: usize,
    /// Drafts it wrote that were dropped (did not compile here, wrong structure or data, seen before).
    pub ai_dropped: usize,
    /// Why nothing (or less than asked) could be drafted, when that is known.
    pub notes: Vec<String>,
    /// The AI Engineer was asked and could not answer (the rules drafted instead), and why.
    pub ai_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Idea {
    pub expression: String,
    /// Why it might work.
    pub rationale: String,
    /// `nesting`, `arithmetic`, `transform`, `logic` or `template`.
    pub kind: String,
    /// The grammar shape or template it came from.
    pub source: String,
    pub fields: Vec<String>,
    pub operators: Vec<String>,
    pub preflight: Preflight,
}

/// The campaign spec an Invent request amounts to.
pub(crate) fn spec_of(req: &InventRequest) -> CampaignSpec {
    let s = &req.settings;
    let mut spec = CampaignSpec {
        scope: ScopeSpec {
            instrument_type: s.instrument_type.clone(),
            region: s.region.clone(),
            delay: s.delay,
            universe: s.universe.clone(),
        },
        settings: SettingsSpec {
            neutralization: s.neutralization.clone(),
            decay: s.decay,
            truncation: s.truncation,
            pasteurization: s.pasteurization.clone(),
            nan_handling: s.nan_handling.clone(),
            unit_handling: s.unit_handling.clone(),
            test_period: s.test_period.clone(),
        },
        categories: req.categories.clone(),
        datasets: req.datasets.clone(),
        fields: req.fields.clone(),
        wave_size: req.count.clamp(1, MAX_IDEAS),
        use_ai: false,
        ..CampaignSpec::default()
    };
    if !req.structures.is_empty() {
        spec.structures = crate::spec::default_structures()
            .into_iter()
            .filter(|s| {
                req.structures
                    .iter()
                    .any(|x| x == generator::structure_name(s.structure))
            })
            .collect();
    }
    spec.set_theme(req.theme.as_deref().and_then(crate::spec::ThemeSpec::preset));
    spec.generator.dataset_groups = req.dataset_groups;
    spec.field_rules = req.rules.clone();
    spec.generator.data = req.strategy;
    spec.generator.shapes = req.kinds.clone();
    spec.generator.sources = SourceMix {
        templates: if req.templates { 0.3 } else { 0.0 },
        grammar: 1.0,
        mutation: 0.0,
    };
    spec
}

/// Drafts up to `count` ideas for the request's scope.
pub fn invent(store: &Store, catalog: &dyn Catalog, req: &InventRequest) -> crate::race::Result<Vec<Idea>> {
    invent_excluding(store, catalog, req, &std::collections::HashSet::new())
}

fn invent_excluding(
    store: &Store,
    catalog: &dyn Catalog,
    req: &InventRequest,
    excluded: &std::collections::HashSet<String>,
) -> crate::race::Result<Vec<Idea>> {
    let spec = spec_of(req);
    let pool = generator::load_pool_for(
        store,
        &spec.scope,
        req.strategy == crate::spec::DataStrategy::Untapped,
    )?;
    // Operators your latest simulations used are drawn less, so ideas keep finding new ones.
    let recent = store.recent_expressions(400)?;
    let history = History {
        operators: generator::operator_use(recent.iter().map(String::as_str)),
        ..History::default()
    };
    let proposals = generator::wave(&spec, &pool, &history, req.seed, 1, &HashMap::new(), &mut |h| {
        excluded.contains(h) || store.request_seen(h).unwrap_or(false)
    });
    let mut out = Vec::with_capacity(proposals.len());
    let scoped = crate::catalog::ScopedCatalog::new(store, catalog, &req.settings)?;
    let settings = crate::race::settings_problems_for(store, &req.settings, Default::default())?;
    for p in proposals {
        let request = ManualRequest {
            expression: p.expression.clone(),
            settings: req.settings.clone(),
            label: None,
            hypothesis_id: None,
            kind: Default::default(),
            selection: None,
            combo: None,
        };
        let preflight = crate::race::preflight_scoped(store, &scoped, &request, settings.clone())?;
        let operators = crate::dossier::operators_used(&p.expression)
            .into_iter()
            .collect();
        let (kind, source) = match p.arm.split('|').next().unwrap_or_default().strip_prefix("g:") {
            Some(id) => (
                crate::grammar::Shape::from_id(id)
                    .map_or("nesting", |s| s.kind())
                    .to_string(),
                id.to_string(),
            ),
            None => ("template".to_string(), p.archetype_id.clone()),
        };
        out.push(Idea {
            expression: p.expression,
            rationale: p.rationale,
            kind,
            source,
            fields: p.fields,
            operators,
            preflight,
        });
    }
    Ok(out)
}

/// Drafts ideas: when asked and a provider is connected, the AI Engineer drafts them first, split
/// across the chosen structures, from the chosen data, each checked like every other idea (it must
/// compile in this scope, be the structure it claims, use only allowed data, and never have been
/// simulated); the rules draft what it does not. Without a provider the rules' ideas stand alone
/// and `crew` says why; when the Engineer fails, `ai_error` says why.
pub async fn invent_with_crew(
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    crew: &dyn crate::crew::Crew,
    crew_label: &str,
    req: &InventRequest,
) -> crate::race::Result<Invented> {
    let wanted = req.count.clamp(1, MAX_IDEAS);
    let ai_wanted = if req.ai && !crew_label.starts_with("rules") {
        req.ai_count
            .unwrap_or(req.count)
            .min(wanted)
            .min(crate::spec::AI_DRAFTS_MAX * 2)
    } else {
        0
    };
    let mut out = Invented {
        ideas: Vec::new(),
        crew: crew_label.to_string(),
        ai_ideas: 0,
        ai_dropped: 0,
        notes: Vec::new(),
        ai_error: None,
    };
    // The AI Engineer first, when it is on; the rules draft the rest.
    if ai_wanted > 0 {
        let mut spec = spec_of(req);
        spec.use_ai = true;
        let pool = generator::load_pool_for(store, &spec.scope, false)?;
        let fields: Vec<String> = generator::data_fields(&spec, &pool)
            .into_iter()
            .take(200)
            .map(generator::field_brief)
            .collect();
        // Templates switched off are not used at all, not even as the Engineer's context.
        let templates: &[pw_store::knowledge::Archetype] = if req.templates { &pool.archetypes } else { &[] };
        for attempt in 0..12 {
            if out.ideas.len() >= ai_wanted {
                break;
            }
            let batch = (ai_wanted - out.ideas.len()).min(20);
            let thread = if attempt == 0 {
                "invent".into()
            } else {
                format!("invent batch {}", attempt + 1)
            };
            let drafts = crew.propose(&thread, &spec, templates, &fields, batch).await;
            let by = crew.answered_by();
            if let Some(reason) = by.strip_prefix("rules (") {
                out.ai_error = Some(reason.trim_end_matches(')').to_string());
            } else if drafts.is_empty() {
                out.ai_error = Some(format!(
                    "The AI Engineer ({by}) returned no drafts. Rules will fill the remaining places where the selected scope allows."
                ));
            }
            let seen = out
                .ideas
                .iter()
                .map(|idea: &Idea| idea.expression.clone())
                .collect::<Vec<_>>();
            let (kept, dropped) = ideas_from_drafts(store, catalog, req, &drafts, &seen)?;
            out.ai_dropped += dropped;
            let mut fresh = claim_ideas(store, kept, ai_wanted - out.ideas.len())?;
            let made_progress = !fresh.is_empty();
            out.ideas.append(&mut fresh);
            if !made_progress {
                break;
            }
        }
        out.ai_ideas = out.ideas.len();
    }
    let mut excluded = store
        .draft_identities("regular-generation")?
        .into_iter()
        .collect::<std::collections::HashSet<_>>();
    for attempt in 0..6 {
        let rest = wanted - out.ideas.len();
        if rest == 0 {
            break;
        }
        let mut rules_req = req.clone();
        rules_req.count = (rest * 2).clamp(24, MAX_IDEAS);
        rules_req.seed = req.seed.wrapping_add(attempt * 104729);
        let candidates = invent_excluding(store, catalog, &rules_req, &excluded)?;
        if candidates.is_empty() && attempt >= 2 {
            break;
        }
        excluded.extend(
            candidates
                .iter()
                .filter_map(|idea| idea.preflight.request_hash.clone()),
        );
        out.ideas.append(&mut claim_ideas(store, candidates, rest)?);
    }
    if out.ideas.len() < wanted {
        out.notes.push(format!("Found {} of {wanted} fresh valid candidates. Broaden the fields, structures or methods to increase the search space.", out.ideas.len()));
    } else if req.ai && out.ai_ideas < wanted {
        out.notes.push(format!(
            "{} AI drafts and {} deterministic drafts passed validation.",
            out.ai_ideas,
            wanted - out.ai_ideas
        ));
    }
    if out.ideas.is_empty() {
        let spec = spec_of(req);
        let pool = generator::load_pool_for(store, &spec.scope, false)?;
        out.notes.extend(generator::why_nothing(&spec, &pool));
        if out.notes.is_empty() {
            out.notes.push(
                "Every idea these choices allow was simulated before or failed the checks: add structures, kinds of idea or data."
                    .into(),
            );
        }
    }
    Ok(out)
}

fn claim_ideas(store: &Store, ideas: Vec<Idea>, limit: usize) -> crate::race::Result<Vec<Idea>> {
    let mut claimed = Vec::new();
    let mut remaining = ideas
        .into_iter()
        .filter(|idea| idea.preflight.simulatable && idea.preflight.duplicate.is_none());
    while claimed.len() < limit {
        let batch: Vec<_> = remaining.by_ref().take(limit - claimed.len()).collect();
        if batch.is_empty() {
            break;
        }
        let keys: Vec<_> = batch
            .iter()
            .map(|idea| {
                idea.preflight
                    .request_hash
                    .clone()
                    .unwrap_or_else(|| idea.expression.clone())
            })
            .collect();
        let fresh = store.claim_draft_batch("regular-generation", &keys)?;
        claimed.extend(
            batch
                .into_iter()
                .zip(fresh)
                .filter_map(|(idea, fresh)| fresh.then_some(idea)),
        );
    }
    Ok(claimed)
}

/// The Engineer's drafts that pass every check, as ideas, and how many were dropped. `seen` are
/// expressions already offered (they are dropped too).
pub fn ideas_from_drafts(
    store: &Store,
    catalog: &dyn Catalog,
    req: &InventRequest,
    drafts: &[crate::crew::Draft],
    seen: &[String],
) -> crate::race::Result<(Vec<Idea>, usize)> {
    let spec = spec_of(req);
    let pool = generator::load_pool_for(store, &spec.scope, false)?;
    // Ideas are the same when their canonical forms are (a keyword written with its default, or
    // left out, is the same idea).
    let same = |e: &str| pw_fx::canonical(e).map_or_else(|| e.to_string(), |c| c.hash);
    let mut seen: std::collections::HashSet<String> = seen.iter().map(|e| same(e)).collect();
    let mut kept = Vec::new();
    let mut dropped = 0;
    for d in drafts {
        match ai_idea(store, catalog, &spec, &pool, req, d)? {
            Some(idea) if seen.insert(same(&idea.expression)) => kept.push(idea),
            _ => dropped += 1,
        }
    }
    Ok((kept, dropped))
}

/// One of the Engineer's drafts as an idea, if it passes every check.
fn ai_idea(
    store: &Store,
    catalog: &dyn Catalog,
    spec: &CampaignSpec,
    pool: &generator::Pool,
    req: &InventRequest,
    d: &crate::crew::Draft,
) -> crate::race::Result<Option<Idea>> {
    // Moved to the nearest form that makes sense for its data, or dropped; then every keyword
    // parameter written out, as the rules' ideas are.
    let Some(sensible) = pool.sensible(&d.expression) else {
        return Ok(None);
    };
    let expression = pw_fx::complete_keywords(&sensible.expression, catalog)
        .unwrap_or_else(|| sensible.expression.clone());
    let report = pw_fx::check(&expression, catalog, &pw_fx::CheckOptions::default());
    let Some(analysis) = report.analysis.clone().filter(|_| report.fit_to_draft()) else {
        return Ok(None);
    };
    let Some(structure) = analysis.classification.structure else {
        return Ok(None);
    };
    let name = generator::structure_name(structure);
    let data: Vec<&pw_fx::analysis::FieldUse> = analysis
        .fields
        .iter()
        .filter(|f| {
            f.kind != pw_fx::FieldKind::Group && !pw_fx::catalog::GROUPING_FIELDS.contains(&f.name.as_str())
        })
        .collect();
    let fits = spec
        .structures
        .iter()
        .any(|s| s.structure == structure && s.share > 0.0)
        && d.structure.as_deref().is_none_or(|x| x == name)
        && analysis.unique_fields_excluding_groups <= spec.max_fields
        && spec.theme_allows(&analysis)
        && (spec.categories.is_empty() || analysis.categories.iter().all(|c| spec.categories.contains(c)))
        && (spec.datasets.is_empty() || analysis.datasets.iter().all(|x| spec.datasets.contains(x)))
        && (spec.fields.is_empty() || data.iter().all(|f| spec.fields.contains(&f.name)))
        && data.iter().all(|f| pool.fields.iter().any(|p| p.id == f.name));
    if !fits {
        return Ok(None);
    }
    let request = ManualRequest {
        expression: expression.clone(),
        settings: req.settings.clone(),
        label: None,
        hypothesis_id: None,
        kind: Default::default(),
        selection: None,
        combo: None,
    };
    let preflight = crate::race::preflight(store, catalog, &request)?;
    if !preflight.simulatable || preflight.duplicate.is_some() {
        return Ok(None);
    }
    Ok(Some(Idea {
        expression,
        rationale: d.rationale.clone(),
        kind: "ai".into(),
        source: name.into(),
        fields: data.iter().map(|f| f.name.clone()).collect(),
        operators: analysis.calls.keys().cloned().collect(),
        preflight,
    }))
}
