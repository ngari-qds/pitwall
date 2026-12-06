//! The Strategist's deterministic fallback: turns what you typed into a mission plan, or, with
//! nothing typed, recommends one from your coverage gaps, catalog crowding and verified lessons.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pw_fx::{CheckOptions, Structure};
use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::catalog::{PoolDataset, ScopeKey};

use crate::spec::{CampaignSpec, MissionPlan, PlannedCampaign, ScopeSpec, StructureShare};

/// Distinct alphas per pyramid that count toward it on BRAIN.
pub const PYRAMID_TARGET: usize = 3;

/// What the words of an intent ask for. Unset fields mean "your choice".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Intent {
    pub regions: Vec<String>,
    pub delay: Option<u8>,
    pub universe: Option<String>,
    /// Category hints as typed (matched against the catalog's categories later).
    pub category_hints: Vec<String>,
    pub structures: Vec<Structure>,
    pub low_turnover: bool,
    pub high_turnover: bool,
    pub sims: Option<u64>,
    pub power_pool: bool,
    pub neutralization: Option<String>,
    /// How to choose data, when the words say ("by value score", "least crowded", …).
    pub data: Option<crate::spec::DataStrategy>,
    /// Only these generator sources, when the words say ("templates only", "no mutation", …).
    pub sources: Option<crate::spec::SourceMix>,
}

const REGIONS: &[(&str, &[&str])] = &[
    ("USA", &["usa", "us", "america", "american"]),
    ("EUR", &["eur", "europe", "european"]),
    ("ASI", &["asi", "asia", "asian"]),
    ("CHN", &["chn", "china", "chinese"]),
    ("JPN", &["jpn", "japan", "japanese"]),
    ("KOR", &["kor", "korea", "korean"]),
    ("TWN", &["twn", "taiwan"]),
    ("HKG", &["hkg", "hong kong"]),
    ("AMR", &["amr", "americas"]),
    ("GLB", &["glb", "global", "world"]),
    ("GBR", &["gbr", "uk", "britain"]),
];

const CATEGORY_WORDS: &[(&str, &[&str])] = &[
    (
        "fundamental",
        &[
            "fundamental",
            "fundamentals",
            "accounting",
            "balance sheet",
            "earnings quality",
            "value",
        ],
    ),
    (
        "analyst",
        &[
            "analyst",
            "analysts",
            "estimate",
            "estimates",
            "revision",
            "revisions",
            "consensus",
        ],
    ),
    (
        "pv",
        &[
            "price",
            "volume",
            "pv",
            "technical",
            "reversal",
            "momentum",
            "price-volume",
        ],
    ),
    ("model", &["model", "models", "risk model", "factor"]),
    ("news", &["news"]),
    ("sentiment", &["sentiment", "social", "socialmedia"]),
    ("option", &["option", "options", "implied volatility"]),
    ("shortinterest", &["short interest", "shorting", "borrow"]),
    ("insiders", &["insider", "insiders"]),
    (
        "institutions",
        &["institutional", "institutions", "ownership", "13f"],
    ),
    ("earnings", &["earnings", "announcement"]),
    ("macro", &["macro"]),
];

/// Also reads the account's own region codes, universes and the catalog's categories when typed
/// as words (for example "IND" or "TOP2000U"), so a region the alias table does not know still
/// counts.
pub fn parse_intent_for(
    text: &str,
    regions: &[String],
    universes: &[String],
    categories: &[String],
) -> Intent {
    let mut i = parse_intent(text);
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_uppercase)
        .collect();
    for r in regions {
        if words.iter().any(|w| w == &r.to_ascii_uppercase()) && !i.regions.contains(r) {
            i.regions.push(r.clone());
        }
    }
    if i.universe.is_none() {
        i.universe = universes
            .iter()
            .find(|u| words.iter().any(|w| w == &u.to_ascii_uppercase()))
            .cloned();
    }
    for c in categories {
        if words.iter().any(|w| w.eq_ignore_ascii_case(c)) && !i.category_hints.contains(c) {
            i.category_hints.push(c.clone());
        }
    }
    i
}

/// Reads an intent. Simple and transparent on purpose: the plan shows what was understood.
pub fn parse_intent(text: &str) -> Intent {
    let t = format!(
        " {} ",
        text.to_lowercase().replace([',', '.', ';', ':', '(', ')'], " ")
    );
    let has = |w: &str| t.contains(&format!(" {w} "));
    let mut i = Intent::default();
    for (code, words) in REGIONS {
        if words.iter().any(|w| has(w)) {
            i.regions.push(code.to_string());
        }
    }
    if has("delay 0") || has("d0") || has("delay-0") || has("delay0") {
        i.delay = Some(0);
    } else if has("delay 1") || has("d1") || has("delay-1") {
        i.delay = Some(1);
    }
    i.universe = t
        .split_whitespace()
        .find(|w| w.starts_with("top") && w[3..].chars().all(|c| c.is_ascii_digit()) && w.len() > 3)
        .map(|w| w.to_uppercase());
    for (cat, words) in CATEGORY_WORDS {
        if words.iter().any(|w| has(w)) {
            i.category_hints.push(cat.to_string());
        }
    }
    let any = |ws: &[&str]| ws.iter().any(|w| has(w));
    if any(&[
        "single field",
        "single fields",
        "single-field",
        "singlefield",
        "one field",
        "one data field",
        "single data field",
    ]) {
        i.structures.push(Structure::SingleField);
    }
    if any(&[
        "single dataset",
        "single datasets",
        "single-dataset",
        "singledataset",
        "single data set",
        "one dataset",
        "same dataset",
        "within a dataset",
        "within one dataset",
        "within dataset",
    ]) {
        i.structures.push(Structure::SingleDataset);
    }
    if any(&[
        "cross dataset",
        "cross datasets",
        "cross-dataset",
        "crossdataset",
        "across datasets",
        "two datasets",
        "different datasets",
        "multi dataset",
        "multi-dataset",
        "multiple datasets",
        "combine",
        "combined",
    ]) {
        i.structures.push(Structure::CrossDataset);
    }
    if any(&[
        "multi field",
        "multi fields",
        "multi-field",
        "two fields",
        "multiple fields",
    ]) && i.structures.is_empty()
    {
        i.structures
            .extend([Structure::SingleDataset, Structure::CrossDataset]);
    }
    i.low_turnover = has("low turnover") || has("low-turnover") || has("slow");
    i.high_turnover = has("high turnover") || has("fast") || has("short-term");
    i.power_pool = has("power pool") || has("powerpool");
    for n in ["subindustry", "industry", "sector", "market", "none"] {
        if has(n) && t.contains("neutral") {
            i.neutralization = Some(n.to_uppercase());
            break;
        }
    }
    use crate::spec::{DataStrategy, SourceMix};
    i.data = if has("value score") || has("value-score") || has("valuescore") || has("high value") {
        Some(DataStrategy::ValueScore)
    } else if has("pyramid multiplier") || has("multiplier") || has("pyramids") {
        Some(DataStrategy::PyramidMultiplier)
    } else if has("least crowded") || has("uncrowded") || has("less crowded") || has("unexplored") {
        Some(DataStrategy::LeastCrowded)
    } else if has("coverage") || has("well covered") || has("high coverage") {
        Some(DataStrategy::Coverage)
    } else {
        None
    };
    let only = |w: &str| has(&format!("{w} only")) || has(&format!("only {w}"));
    let without = |w: &str| has(&format!("no {w}")) || has(&format!("without {w}"));
    if only("templates") || only("template") || only("archetypes") {
        i.sources = Some(SourceMix {
            templates: 1.0,
            grammar: 0.0,
            mutation: 0.0,
        });
    } else if only("grammar") || only("operators") {
        i.sources = Some(SourceMix {
            templates: 0.0,
            grammar: 1.0,
            mutation: 0.0,
        });
    } else if without("templates") || without("mutation") || without("grammar") {
        let mut m = SourceMix::default();
        if without("templates") {
            m.templates = 0.0;
        }
        if without("mutation") {
            m.mutation = 0.0;
        }
        if without("grammar") {
            m.grammar = 0.0;
        }
        i.sources = Some(m);
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    for w in words.windows(2) {
        if let Ok(n) = w[0].replace('_', "").parse::<u64>()
            && ["sims", "simulations", "simulation"].contains(&w[1])
        {
            i.sims = Some(n.clamp(10, 10_000));
        }
    }
    i
}

/// Distinct submitted alphas per (region, delay, category).
pub fn coverage(store: &Store) -> pw_store::Result<BTreeMap<(String, i64, String), usize>> {
    let catalog = crate::catalog::compiler_catalog(store)?.unwrap_or_default();
    let rows = store.alphas(&AlphaFilter {
        status: Some("ACTIVE".into()),
        limit: Some(100_000),
        ..AlphaFilter::default()
    })?;
    let mut out: BTreeMap<(String, i64, String), BTreeSet<String>> = BTreeMap::new();
    for a in rows {
        let (Some(region), Some(delay), Some(code)) = (a.region.clone(), a.delay, a.code.clone()) else {
            continue;
        };
        let report = pw_fx::check(&code, &catalog, &CheckOptions::default());
        let cats = report.analysis.map(|x| x.categories).unwrap_or_default();
        for c in cats {
            out.entry((region.clone(), delay, c))
                .or_default()
                .insert(a.alpha_id.clone());
        }
    }
    Ok(out.into_iter().map(|(k, v)| (k, v.len())).collect())
}

/// Builds a plan for `intent` (empty: recommend).
/// Whether a request asks for SuperAlphas ("superalphas", "super alpha", "combine my alphas").
pub fn wants_superalphas(intent: &str) -> bool {
    let t = intent.to_lowercase().replace(['-', '_'], " ");
    t.contains("superalpha")
        || t.contains("super alpha")
        || t.contains("combine my alphas")
        || t.contains("combine alphas")
}

/// Self or non-self SuperAlphas, when the words say: "non-self", "not own" or "others' alphas" →
/// non-self; "self", "own" → self. `None` when they do not say (the plan then asks).
pub fn own_from_intent(intent: &str) -> Option<bool> {
    let t = format!(" {} ", intent.to_lowercase().replace(['-', '_', ',', '.'], " "));
    if t.contains(" non self ")
        || t.contains(" nonself ")
        || t.contains(" not own ")
        || t.contains(" others ")
    {
        Some(false)
    } else if t.contains(" self ") || t.contains(" own ") {
        Some(true)
    } else {
        None
    }
}

/// A SuperAlpha mission: one campaign in each of the (at most two) region·delay·universe slices
/// where you have the most live regular alphas to combine, as asked (regions, simulations).
fn superalpha_plan(store: &Store, intent: &str) -> pw_store::Result<MissionPlan> {
    let access = store.accessible_scopes()?;
    let mut regions: Vec<String> = access.iter().map(|s| s.region.clone()).collect();
    regions.dedup();
    let asked = parse_intent_for(intent, &regions, &[], &[]);
    let live = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("REGULAR".into()),
        status: Some("ACTIVE".into()),
        limit: Some(100_000),
        ..pw_store::alphas::AlphaFilter::default()
    })?;
    let mut slices: Vec<((String, u8, String), u32)> = Vec::new();
    for a in &live {
        let (Some(r), Some(d), Some(u)) = (&a.region, a.delay, &a.universe) else {
            continue;
        };
        if !asked.regions.is_empty() && !asked.regions.iter().any(|x| x.eq_ignore_ascii_case(r)) {
            continue;
        }
        if asked.delay.is_some_and(|x| i64::from(x) != d) {
            continue;
        }
        let key = (r.clone(), d as u8, u.clone());
        match slices.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 += 1,
            None => slices.push((key, 1)),
        }
    }
    slices.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut warnings = Vec::new();
    let min = crate::superalpha::MIN_COMPONENTS;
    if live.is_empty() {
        warnings.push("No live alphas are mirrored: fetch your submitted alphas on the Data screen first; a SuperAlpha combines them.".into());
    } else if slices.first().is_none_or(|(_, n)| *n < min) {
        warnings.push(format!(
            "No region and delay has {min} live alphas yet; a SuperAlpha needs that many components to be worth simulating."
        ));
    }
    let per_campaign = asked.sims.map(|s| (s / 2).max(5)).unwrap_or(30);
    let own = own_from_intent(intent);
    if own.is_none() {
        warnings.push(
            "Choose self SuperAlphas (only your alphas: every selection has `own`) or non-self before starting (Selections & combos)."
                .into(),
        );
    }
    let mut campaigns = Vec::new();
    for ((region, delay, universe), n) in slices.into_iter().take(2) {
        let mut spec = CampaignSpec {
            kind: crate::spec::CampaignKind::SuperAlpha,
            scope: ScopeSpec {
                instrument_type: "EQUITY".into(),
                region: region.clone(),
                delay,
                universe: universe.clone(),
            },
            wave_size: 6,
            ..CampaignSpec::default()
        };
        spec.budget.sims = per_campaign;
        spec.refine.enabled = false;
        spec.superalpha.own = own;
        spec.fit_to_access(store)?;
        campaigns.push(PlannedCampaign {
            name: format!(
                "{}SuperAlphas · {region}·{delay}·{universe}",
                match own {
                    Some(true) => "Self ",
                    Some(false) => "Non-self ",
                    None => "",
                }
            ),
            objective: format!("Combine your {n} live {region}·D{delay} alphas into SuperAlphas"),
            why: format!(
                "{n} live alphas to choose from; each wave writes new selections (turnover, correlation, operator and field counts, data categories…) and new combos, never ones used before; a selection picking fewer than {min} is rejected before it is simulated"
            ),
            spec,
        });
    }
    let mut plan = MissionPlan {
        title: title_from(intent),
        summary: format!("{} SuperAlpha campaign(s)", campaigns.len()),
        rationale: vec![
            "SuperAlphas combine alphas you already have: the selection picks them by their properties and the combo weights them.".into(),
            "BRAIN runs at most three SuperAlphas at once and never in batches, so these campaigns are small and slow by design.".into(),
            "A new SuperAlpha is compared with your submitted SuperAlphas, not with the regular alphas it combines.".into(),
        ],
        campaigns,
        warnings,
        ..MissionPlan::default()
    };
    plan.retotal();
    Ok(plan)
}

pub fn plan(store: &Store, intent: &str) -> pw_store::Result<MissionPlan> {
    if wants_superalphas(intent) {
        return superalpha_plan(store, intent);
    }
    let scopes = store.catalog_scopes()?;
    let access = store.accessible_scopes()?;
    // What the account may use, as BRAIN reported it; before that is known, the synced catalog.
    let known: Vec<ScopeKey> = if access.is_empty() {
        scopes.clone()
    } else {
        access.clone()
    };
    let mut regions: Vec<String> = known.iter().map(|s| s.region.clone()).collect();
    regions.dedup();
    let mut universes: Vec<String> = known.iter().map(|s| s.universe.clone()).collect();
    universes.sort();
    universes.dedup();
    let mut categories: Vec<String> = store.dataset_categories()?.into_values().collect();
    categories.sort();
    categories.dedup();
    let asked = parse_intent_for(intent, &regions, &universes, &categories);
    let mut warnings = Vec::new();
    if known.is_empty() {
        warnings.push(
            "Pitwall does not know yet what this account may use: run Sync everything on the Data screen (or `pitwall sync all --fields`) first."
                .into(),
        );
    } else if scopes.is_empty() {
        warnings.push(
            "The catalog is empty: sync the catalog with fields first, or the campaigns cannot pick data."
                .into(),
        );
    }
    // This quarter's pyramids: an active one (enough alphas submitted this quarter) is never
    // targeted unless you name its category; one a submission away comes first, then untouched
    // ones (diversification), then those started.
    let today = (pw_store::now_ms() / 86_400_000) as i32;
    let quarter: HashMap<(String, u8, String), u32> = store
        .pyramid_grid(today)?
        .cells
        .into_iter()
        .map(|c| ((c.region, c.delay, c.category), c.this_quarter))
        .collect();
    let lessons = store.lessons(Some("verified"))?;

    // Candidate scopes: those the account may use, narrowed to what was asked.
    let matches = |s: &ScopeKey| {
        (asked.regions.is_empty() || asked.regions.iter().any(|r| r.eq_ignore_ascii_case(&s.region)))
            && asked.delay.is_none_or(|d| d == s.delay)
            && asked
                .universe
                .as_ref()
                .is_none_or(|u| u.eq_ignore_ascii_case(&s.universe))
    };
    let mut candidates: Vec<ScopeKey> = known.iter().filter(|s| matches(s)).cloned().collect();
    if candidates.is_empty() && !known.is_empty() {
        warnings.push(format!(
            "This account has no scope matching what you asked; it may use {}.",
            regions.join(", ")
        ));
    }
    // Prefer scopes whose catalog is synced: elsewhere the generator would have no fields.
    let synced: Vec<ScopeKey> = candidates
        .iter()
        .filter(|s| scopes.contains(s))
        .cloned()
        .collect();
    if synced.is_empty() && !candidates.is_empty() && !scopes.is_empty() {
        warnings.push(format!(
            "No catalog is synced for {}; sync it before starting.",
            candidates
                .iter()
                .take(4)
                .map(ScopeKey::label)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !synced.is_empty() {
        candidates = synced;
    }
    // One universe per region and delay unless one was asked: the one with the richest catalog.
    if asked.universe.is_none() {
        let mut best: Vec<(ScopeKey, usize)> = Vec::new();
        for s in candidates {
            let n = store.field_pool(&s)?.len();
            match best.iter_mut().find(|(b, _)| {
                b.instrument_type == s.instrument_type && b.region == s.region && b.delay == s.delay
            }) {
                Some(slot) if n > slot.1 => *slot = (s, n),
                Some(_) => {}
                None => best.push((s, n)),
            }
        }
        candidates = best.into_iter().map(|(s, _)| s).collect();
    }

    // Score every (scope, category) bucket.
    let mut buckets: Vec<(f64, ScopeKey, String, Vec<String>)> = Vec::new();
    for scope in &candidates {
        let datasets = store.dataset_pool(scope)?;
        let mut by_cat: HashMap<String, Vec<&PoolDataset>> = HashMap::new();
        for d in &datasets {
            if let Some(c) = &d.category {
                by_cat.entry(c.clone()).or_default().push(d);
            }
        }
        if by_cat.is_empty() {
            for hint in asked
                .category_hints
                .iter()
                .cloned()
                .chain(std::iter::once("pv".to_string()))
            {
                by_cat.entry(hint).or_default();
            }
        }
        for (cat, ds) in by_cat {
            let low = cat.to_lowercase();
            if !asked.category_hints.is_empty()
                && !asked.category_hints.iter().any(|h| {
                    let h = h.to_lowercase();
                    low.contains(&h) || h.contains(&low)
                })
            {
                continue;
            }
            let have = quarter
                .get(&(scope.region.clone(), scope.delay, cat.clone()))
                .copied()
                .unwrap_or(0) as usize;
            let named = !asked.category_hints.is_empty();
            if have >= PYRAMID_TARGET && !named {
                continue;
            }
            let standing = match have {
                0 => 4.0,
                n if n + 1 == PYRAMID_TARGET => 6.0,
                _ => 2.0,
            };
            let users = ds
                .iter()
                .filter_map(|d| d.user_count)
                .map(|u| u as f64)
                .fold(0.0, f64::max);
            let multiplier = ds.iter().filter_map(|d| d.pyramid_multiplier).fold(1.0, f64::max);
            let value = ds.iter().filter_map(|d| d.value_score).fold(0.0, f64::max);
            let lesson_boost = lessons
                .iter()
                .filter(|l| l.scope.get("category").and_then(|c| c.as_str()) == Some(cat.as_str()))
                .count() as f64;
            let score =
                standing + multiplier + 0.2 * value + 0.5 * lesson_boost + 1.0 / (1.0 + (users + 1.0).ln());
            let mut why = vec![match have {
                0 => format!("untouched this quarter: a new pyramid (it counts at {PYRAMID_TARGET})"),
                n if n + 1 == PYRAMID_TARGET => {
                    format!("{n} submitted this quarter: one more makes this pyramid active")
                }
                n if n >= PYRAMID_TARGET => {
                    format!("{n} submitted this quarter: already active (you asked for it)")
                }
                n => format!("{n} of {PYRAMID_TARGET} submitted this quarter"),
            }];
            if multiplier > 1.0 {
                why.push(format!("pyramid multiplier {multiplier:.1}"));
            }
            if users > 0.0 {
                why.push(format!("busiest dataset has {users:.0} researchers"));
            }
            if lesson_boost > 0.0 {
                why.push(format!("{lesson_boost:.0} verified lesson(s) point here"));
            }
            buckets.push((score, scope.clone(), cat, why));
        }
    }
    buckets.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    let take = if intent.trim().is_empty() { 3 } else { 2 };
    let chosen: Vec<_> = buckets.into_iter().take(take).collect();

    let structures = if asked.structures.is_empty() {
        crate::spec::default_structures()
    } else {
        let share = 1.0 / asked.structures.len() as f64;
        asked
            .structures
            .iter()
            .map(|s| StructureShare { structure: *s, share })
            .collect()
    };
    let per_campaign = asked
        .sims
        .map(|s| (s / chosen.len().max(1) as u64).max(10))
        .unwrap_or(200);
    let mut campaigns = Vec::new();
    for (_, scope, cat, why) in &chosen {
        let mut spec = CampaignSpec {
            scope: ScopeSpec {
                instrument_type: scope.instrument_type.clone(),
                region: scope.region.clone(),
                delay: scope.delay,
                universe: scope.universe.clone(),
            },
            structures: structures.clone(),
            ..CampaignSpec::default()
        };
        // Cross-dataset alphas may reach into a second category; the first stays this pyramid's.
        // The partner is price-volume where the scope has it (the broadest data), else the
        // scope's category with the most datasets.
        spec.categories = if structures.iter().any(|s| s.structure == Structure::CrossDataset) {
            let mut c = vec![cat.clone()];
            let mut counts: Vec<(String, usize)> = Vec::new();
            for d in store.dataset_pool(scope)? {
                if let Some(k) = d.category.filter(|k| k != cat) {
                    match counts.iter_mut().find(|(x, _)| *x == k) {
                        Some(slot) => slot.1 += 1,
                        None => counts.push((k, 1)),
                    }
                }
            }
            counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            if let Some(partner) = counts
                .iter()
                .find(|(k, _)| k == "pv")
                .or_else(|| counts.first())
                .map(|(k, _)| k.clone())
            {
                c.push(partner);
            } else if cat != "pv" && counts.is_empty() && store.dataset_pool(scope)?.is_empty() {
                // Nothing synced yet: keep the usual partner; the catalog sync settles it.
                c.push("pv".into());
            }
            c
        } else {
            vec![cat.clone()]
        };
        spec.budget.sims = per_campaign;
        if asked.low_turnover {
            spec.gates.max_turnover = 0.25;
            spec.settings.decay = 4;
        }
        if asked.high_turnover {
            spec.gates.max_turnover = 0.7;
        }
        if let Some(n) = &asked.neutralization {
            spec.settings.neutralization = n.clone();
            if !spec.access_problems(store)?.is_empty() {
                warnings.push(format!(
                    "{n} neutralization is not offered in {}; using one that is.",
                    scope.label()
                ));
            }
        }
        if let Some(d) = asked.data {
            spec.generator.data = d;
        }
        if let Some(m) = &asked.sources {
            spec.generator.sources = m.clone();
        }
        spec.fit_to_access(store)?;
        if asked.power_pool {
            spec.structures.retain(|s| s.structure != Structure::CrossDataset);
            if spec.structures.is_empty() {
                spec.structures = vec![StructureShare {
                    structure: Structure::SingleField,
                    share: 1.0,
                }];
            }
            spec.categories = vec![cat.clone()];
            spec.set_theme(crate::spec::ThemeSpec::preset("power-pool"));
        }
        // Each candidate gets the Setup Sheet's settings for the data it uses, unless the words
        // named a neutralization for all.
        if asked.neutralization.is_none() {
            spec.settings_plan = crate::allocate::SettingsPlan::Advised;
        }
        campaigns.push(PlannedCampaign {
            name: format!("{} · {}", scope.label().replace("EQUITY·", ""), cat),
            objective: format!(
                "Distinct, uncorrelated {} alphas in {}·{}",
                cat, scope.region, scope.delay
            ),
            why: why.join("; "),
            spec,
        });
    }

    let mut rationale = Vec::new();
    if intent.trim().is_empty() {
        rationale.push("Recommended from your coverage gaps: the platform rewards a few distinct alphas in many pyramids over many near-copies in one.".into());
    } else {
        rationale.push(format!("Read from your request: {}", describe(&asked)));
    }
    rationale.push("Structure mix: single-field, single-dataset and cross-dataset alphas (at most two categories); multi-field alphas use at most two fields.".into());
    rationale.push("Every simulation is counted against its family; candidates must reach a deflated Sharpe of 0.95 and stay under 0.7 self-correlation.".into());
    let mut plan = MissionPlan {
        title: if intent.trim().is_empty() {
            "Recommended mission".into()
        } else {
            title_from(intent)
        },
        summary: format!(
            "{} campaign(s): {}",
            campaigns.len(),
            campaigns
                .iter()
                .map(|c| c.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        rationale,
        campaigns,
        warnings,
        ..MissionPlan::default()
    };
    plan.retotal();
    Ok(plan)
}

fn title_from(intent: &str) -> String {
    let t: String = intent.trim().chars().take(60).collect();
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "Mission".into(),
    }
}

fn describe(i: &Intent) -> String {
    let mut parts = Vec::new();
    if !i.regions.is_empty() {
        parts.push(format!("regions {}", i.regions.join("/")));
    }
    if let Some(d) = i.delay {
        parts.push(format!("delay {d}"));
    }
    if let Some(u) = &i.universe {
        parts.push(u.clone());
    }
    if !i.category_hints.is_empty() {
        parts.push(format!("data: {}", i.category_hints.join(", ")));
    }
    if !i.structures.is_empty() {
        parts.push(format!(
            "structures: {}",
            i.structures
                .iter()
                .map(|s| s.label())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if i.low_turnover {
        parts.push("low turnover".into());
    }
    if i.power_pool {
        parts.push("Power Pool rules".into());
    }
    if let Some(d) = i.data {
        parts.push(format!("data chosen by {}", d.label()));
    }
    if let Some(m) = &i.sources {
        let names: Vec<&str> = [
            ("templates", m.templates),
            ("grammar", m.grammar),
            ("mutation", m.mutation),
        ]
        .iter()
        .filter(|(_, w)| *w > 0.0)
        .map(|(n, _)| *n)
        .collect();
        parts.push(format!("generated by {}", names.join(" + ")));
    }
    if let Some(n) = i.sims {
        parts.push(format!("{n} simulations"));
    }
    if parts.is_empty() {
        "no constraints, so Pitwall chose".into()
    } else {
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_and_source_wishes_are_read() {
        let i = parse_intent("EUR fundamental alphas by value score, templates only");
        assert_eq!(i.data, Some(crate::spec::DataStrategy::ValueScore));
        let m = i.sources.unwrap();
        assert_eq!((m.templates, m.grammar, m.mutation), (1.0, 0.0, 0.0));
        let i = parse_intent("least crowded analyst data, no mutation");
        assert_eq!(i.data, Some(crate::spec::DataStrategy::LeastCrowded));
        assert_eq!(i.sources.unwrap().mutation, 0.0);
        assert!(parse_intent("usa alphas").data.is_none());
    }

    #[test]
    fn intents_are_read_plainly() {
        let i = parse_intent(
            "Find low-turnover fundamental alphas in Europe, single field or cross dataset, 300 sims",
        );
        assert_eq!(i.regions, vec!["EUR"]);
        assert!(i.low_turnover);
        assert!(i.category_hints.contains(&"fundamental".to_string()));
        assert_eq!(
            i.structures,
            vec![Structure::SingleField, Structure::CrossDataset]
        );
        assert_eq!(i.sims, Some(300));
        let j = parse_intent("USA delay 0 TOP1000 analyst revisions, power pool, subindustry neutral");
        assert_eq!(
            (j.regions.clone(), j.delay, j.universe.clone()),
            (vec!["USA".to_string()], Some(0), Some("TOP1000".to_string()))
        );
        assert!(j.power_pool);
        assert_eq!(j.neutralization.as_deref(), Some("SUBINDUSTRY"));
        assert!(parse_intent("").regions.is_empty());
    }

    #[test]
    fn plans_come_from_what_the_account_may_use() {
        let store = Store::open_in_memory().unwrap();
        // Nothing known yet: no scope is guessed; the plan says what to do.
        let p = plan(&store, "").unwrap();
        assert!(p.campaigns.is_empty());
        assert!(
            p.warnings.iter().any(|w| w.contains("Sync everything")),
            "{:?}",
            p.warnings
        );

        // Access known, catalog not yet synced: campaigns in the account's own scopes.
        let schema = pw_brain::SettingsSchema::from_options(&serde_json::json!({"actions": {"POST": {"settings": {"children": {
            "instrumentType": {"choices": [{"value": "EQUITY"}]},
            "region": {"choices": {"instrumentType": {"EQUITY": [{"value": "EUR"}, {"value": "IND"}]}}},
            "delay": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": 1}], "IND": [{"value": 1}]}}}}},
            "universe": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": "TOP2500"}], "IND": [{"value": "TOP500"}]}}}}},
            "neutralization": {"choices": {"instrumentType": {"EQUITY": {"region": {"EUR": [{"value": "NONE"}, {"value": "MARKET"}, {"value": "COUNTRY"}], "IND": [{"value": "MARKET"}]}}}}}
        }}}}}))
        .unwrap();
        store.save_settings_schema(&schema).unwrap();
        let q = plan(&store, "EUR fundamental, 100 simulations").unwrap();
        assert_eq!(q.campaigns[0].spec.scope.region, "EUR");
        assert_eq!(q.campaigns[0].spec.scope.universe, "TOP2500");
        assert!(q.campaigns.iter().all(|c| c.spec.problems().is_empty()));
        assert!(
            q.campaigns
                .iter()
                .all(|c| c.spec.access_problems(&store).unwrap().is_empty()),
            "neutralizations fit the account"
        );
        // A region code the alias table does not know still counts, because the account has it.
        let r = plan(&store, "IND price volume").unwrap();
        assert!(
            r.campaigns.iter().all(|c| c.spec.scope.region == "IND"),
            "{:?}",
            r.campaigns
        );
        assert_eq!(r.campaigns[0].spec.settings.neutralization, "MARKET");
        // A region the account lacks is not invented.
        let none = plan(&store, "USA momentum").unwrap();
        assert!(none.campaigns.is_empty());
        assert!(
            none.warnings.iter().any(|w| w.contains("EUR, IND")),
            "{:?}",
            none.warnings
        );
    }
}
