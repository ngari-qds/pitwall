//! Turns archetypes, the account's operators and the campaign's results into candidates, one
//! deterministic wave at a time.
//!
//! Three sources feed a wave, mixed by the campaign's `generator.sources`:
//!
//! - **templates**: an archetype (an idea with a rationale and typed slots) with fields, windows and
//!   a peer group filled in;
//! - **grammar**: a new composition of the operators the account offers ([`crate::grammar`]);
//! - **mutation**: one change to one of the campaign's best results so far ([`crate::mutate`]).
//!
//! An **arm** is what the bandit learns about: an archetype or a grammar shape together with a data
//! category (or a pair of categories for cross-dataset ideas), or a kind of mutation. For each slot
//! the generator picks a source, then a structure class by the campaign's mix, then an arm by
//! Thompson sampling over the arms' Beta posteriors (weighted by how the campaign's data strategy
//! rates the arm's categories), then fields by the data strategy. A wave holds at most a few
//! candidates of one expression family, and a family that has had its share of tries in the
//! campaign gets no more, so a wave is not twenty variations of one operator. Everything is drawn
//! from a generator seeded by the campaign seed and the wave number, so a wave regenerated after a
//! crash is the same wave.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use pw_brain::{SimulationKind, fingerprint};
use pw_fx::{CheckOptions, MemoryCatalog, Structure};
use pw_store::catalog::{PoolDataset, PoolField};
use pw_store::knowledge::Archetype;

use crate::archetypes::{render, windows_of};
use crate::grammar::{self, Role, Shape, Vocabulary};
use crate::mutate::{self, MUTATIONS, Mutation, Parent};
use crate::rng::Rng;
use crate::spec::{CampaignSpec, DataStrategy};

/// A generated candidate before it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub arm: String,
    pub archetype_id: String,
    pub archetype_version: i64,
    pub expression: String,
    pub fields: Vec<String>,
    pub structure: Structure,
    pub canonical_hash: String,
    pub family_hash: String,
    pub request_hash: String,
    pub rationale: String,
    /// `generator` (templates, grammar and mutations; the arm says which) or `ai`.
    pub origin: String,
    /// The candidate a mutation changed.
    pub parent_id: Option<String>,
}

/// Whether results of this origin teach the bandit about their arm.
pub fn learns(origin: &str) -> bool {
    origin == "generator"
}

/// Which source made a generated candidate, from its arm: `template`, `grammar`, `mutation`,
/// `repair` (a near miss changed by what failed) or `ladder` (an Operator Ladder rung).
pub fn source_of(arm: &str) -> &'static str {
    if arm.starts_with("g:") {
        "grammar"
    } else if arm.starts_with("m:") {
        "mutation"
    } else if arm.starts_with("r:") {
        "repair"
    } else if arm.starts_with("l:") {
        "ladder"
    } else {
        "template"
    }
}

/// The inputs a wave needs, loaded once per run.
#[derive(Clone)]
pub struct Pool {
    pub fields: Vec<PoolField>,
    /// The scope's datasets by id (value score, pyramid multiplier, crowding).
    pub datasets: HashMap<String, PoolDataset>,
    /// Peer groups usable in this scope.
    pub groups: Vec<String>,
    pub archetypes: Vec<Archetype>,
    pub catalog: Arc<MemoryCatalog>,
    /// What each field measures and how often it changes (rules, with your and the AI's
    /// corrections), so operators and windows are chosen to suit it.
    pub profiles: HashMap<String, crate::profiles::FieldProfile>,
    /// Which operators have worked on which kinds of data in this account's simulations.
    pub learned: crate::profiles::Learned,
    /// Your record in this scope: each dataset's and category's score relative to the best (0 to
    /// 1), for the untapped data strategy.
    pub record: HashMap<String, f64>,
    /// Research methods you turned off ([`crate::methods`]): their arms are never drawn.
    pub disabled_methods: HashSet<String>,
}

impl Pool {
    /// A pool whose groups are the scope's own group fields plus the ones every equity scope has.
    pub fn new(fields: Vec<PoolField>, archetypes: Vec<Archetype>, catalog: Arc<MemoryCatalog>) -> Self {
        let groups = default_groups(&fields, &[]);
        let profiles = crate::profiles::profiles(fields.iter(), &HashMap::new());
        Self {
            fields,
            datasets: HashMap::new(),
            groups,
            archetypes,
            catalog,
            profiles,
            learned: crate::profiles::Learned::default(),
            record: HashMap::new(),
            disabled_methods: HashSet::new(),
        }
    }

    /// Whether a research method may be used here (you have not turned it off).
    pub fn allows(&self, method: &str) -> bool {
        !self.disabled_methods.contains(method)
    }
}

impl Pool {
    /// `expression` moved to the nearest form that makes sense for its data (see
    /// [`crate::profiles::repair`]); `None` when something in it is wrong with no near fix.
    pub fn sensible(&self, expression: &str) -> Option<crate::profiles::Repaired> {
        let ops = crate::profiles::op_profiles(&self.catalog);
        let r = crate::profiles::repair(expression, &ops, &self.profiles);
        r.wrong.is_empty().then_some(r)
    }
}

/// Your record's datasets and categories in a scope, each scored relative to the best (0 to 1).
pub fn record_scores(store: &pw_store::Store, scope: &crate::spec::ScopeSpec) -> HashMap<String, f64> {
    let Ok(r) = crate::record::record(
        store,
        &crate::record::RecordRequest {
            region: Some(scope.region.clone()),
            delay: Some(scope.delay),
            universe: Some(scope.universe.clone()),
            ..crate::record::RecordRequest::default()
        },
    ) else {
        return HashMap::new();
    };
    let Some(m) = r
        .markets
        .into_iter()
        .find(|m| m.instrument_type.eq_ignore_ascii_case(&scope.instrument_type))
    else {
        return HashMap::new();
    };
    let all: Vec<&crate::record::Stat> = m.datasets.iter().chain(m.categories.iter()).collect();
    let (lo, hi) = all
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| {
            (lo.min(s.score), hi.max(s.score))
        });
    // One value, or none: every dataset and category counts the same.
    if all.is_empty() || hi - lo <= f64::EPSILON {
        return all.iter().map(|s| (s.value.clone(), 1.0)).collect();
    }
    all.iter()
        .map(|s| (s.value.clone(), (s.score - lo) / (hi - lo)))
        .collect()
}

/// The fields, datasets, groups, templates and operators a scope offers, from the warehouse.
pub fn load_pool(store: &pw_store::Store, scope: &crate::spec::ScopeSpec) -> pw_store::Result<Pool> {
    load_pool_for(store, scope, true)
}

pub(crate) fn load_pool_for(
    store: &pw_store::Store,
    scope: &crate::spec::ScopeSpec,
    with_record: bool,
) -> pw_store::Result<Pool> {
    let key = scope.key();
    let fields = store.field_pool(&key)?;
    let archetypes = store.archetypes()?;
    let catalog = store.cached_compiler_catalog(crate::catalog::compiler_catalog)?.unwrap_or_default();
    let neutralizations = store.neutralizations_for(&scope.instrument_type, &scope.region, scope.delay)?;
    let groups = default_groups(&fields, &neutralizations);
    let datasets = store
        .dataset_pool(&key)?
        .into_iter()
        .map(|d| (d.id.clone(), d))
        .collect();
    let profiles = crate::profiles::profiles(fields.iter(), &crate::profiles::load_overrides(store));
    let learned = crate::profiles::learned(store, &profiles);
    let record = if with_record { record_scores(store, scope) } else { HashMap::new() };
    Ok(Pool {
        fields,
        datasets,
        groups,
        archetypes,
        catalog,
        profiles,
        learned,
        record,
        disabled_methods: crate::methods::disabled(store),
    })
}

/// Peer groups for a scope: industry, subindustry and sector everywhere; the scope's own group
/// fields; and market, country, exchange or currency where BRAIN offers neutralizing by them (in a
/// one-country region they would be one group).
pub fn default_groups(fields: &[PoolField], neutralizations: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ["industry", "subindustry", "sector"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for g in pw_fx::catalog::COMMON_GROUP_FIELDS {
        if neutralizations.iter().any(|n| n.eq_ignore_ascii_case(g)) && !out.iter().any(|o| o == g) {
            out.push(g.to_string());
        }
    }
    for f in fields {
        if f.kind.eq_ignore_ascii_case("GROUP") && !out.contains(&f.id) {
            out.push(f.id.clone());
        }
    }
    out
}

/// The peer groups a campaign may use: the common ones (industry, subindustry, sector, and market
/// or country where BRAIN neutralizes by them), and the datasets' own group fields only when the
/// campaign asks for them.
pub fn groups_for(spec: &CampaignSpec, pool: &Pool) -> Vec<String> {
    pool.groups
        .iter()
        .filter(|g| {
            spec.generator.dataset_groups || pw_fx::catalog::COMMON_GROUP_FIELDS.contains(&g.as_str())
        })
        .cloned()
        .collect()
}

/// What the campaign has learned so far, refreshed for each wave.
#[derive(Debug, Clone, Default)]
pub struct History {
    /// Results worth changing, best first.
    pub parents: Vec<Parent>,
    /// Candidates so far per expression family.
    pub families: HashMap<String, usize>,
    /// Families that keep failing (the spec's family burn): no more candidates from them.
    pub burned: HashSet<String>,
    /// How much each operator was used lately (scaled 0 to 10): the grammar draws the least used
    /// first, so ideas do not keep coming back to the same few operators.
    pub operators: HashMap<String, usize>,
}

/// Operator use in recent expressions, scaled so the most used counts 10.
pub fn operator_use<'a>(expressions: impl IntoIterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for e in expressions {
        for op in crate::dossier::operators_used(e) {
            *counts.entry(op).or_default() += 1;
        }
    }
    let max = counts.values().copied().max().unwrap_or(0).max(1);
    counts
        .into_iter()
        .map(|(op, n)| (op, (n * 10).div_ceil(max)))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Templates,
    Grammar,
    Mutation,
}

/// A drafted candidate: arm, expression, the fields chosen (empty when the compiler should say),
/// the structure it was drafted for (none for mutations), rationale and parent.
type Draft = (
    String,
    String,
    Vec<String>,
    Option<Structure>,
    String,
    Option<String>,
);

/// What an arm generates.
enum ArmKind {
    Template(usize),
    Grammar(Shape),
    Mutation(Mutation),
}

fn arm_kind(arm: &str, pool: &Pool) -> Option<ArmKind> {
    if let Some(m) = arm.strip_prefix("m:") {
        return MUTATIONS
            .iter()
            .copied()
            .find(|k| k.id() == m)
            .map(ArmKind::Mutation);
    }
    let (head, _) = arm.split_once('|')?;
    if let Some(shape) = head.strip_prefix("g:") {
        return Shape::from_id(shape).map(ArmKind::Grammar);
    }
    pool.archetypes
        .iter()
        .position(|a| a.id == head)
        .map(ArmKind::Template)
}

/// The structure class a template or grammar arm produces.
fn arm_structure(arm: &str, pool: &Pool) -> Option<Structure> {
    match arm_kind(arm, pool)? {
        ArmKind::Template(i) => structure_of(&pool.archetypes[i].structure),
        ArmKind::Grammar(shape) => Some(if shape.fields() == 1 {
            Structure::SingleField
        } else if arm.contains('+') {
            Structure::CrossDataset
        } else {
            Structure::SingleDataset
        }),
        ArmKind::Mutation(_) => None,
    }
}

fn vocabulary(spec: &CampaignSpec, pool: &Pool) -> Vocabulary {
    Vocabulary::from_catalog(&pool.catalog, &spec.generator.exclude_operators)
}

/// Arms the spec allows. Template arms are `archetype|category`, grammar arms `g:shape|category`,
/// cross-dataset ones name two categories (`a+b`, possibly the same one twice for two datasets of
/// one category), and mutation arms are `m:kind`.
pub fn arms(spec: &CampaignSpec, pool: &Pool) -> Vec<String> {
    let vocab = vocabulary(spec, pool);
    let fields = usable_fields(spec, &pool.fields, &vocab);
    let categories: BTreeSet<String> = fields.iter().filter_map(|f| f.category.clone()).collect();
    let allowed: HashSet<Structure> = spec
        .structures
        .iter()
        .filter(|s| s.share > 0.0)
        .map(|s| s.structure)
        .filter(|s| *s == Structure::SingleField || spec.max_fields >= 2)
        .collect();
    let cats: Vec<&String> = categories.iter().collect();
    let mut out = Vec::new();
    let push = |head: &str, structure: Structure, fits: &dyn Fn(&String) -> bool, out: &mut Vec<String>| {
        if !allowed.contains(&structure) {
            return;
        }
        match structure {
            Structure::SingleField | Structure::SingleDataset => {
                for c in cats.iter().filter(|c| fits(c)) {
                    out.push(format!("{head}|{c}"));
                }
            }
            Structure::CrossDataset => {
                for (x, c1) in cats.iter().enumerate() {
                    for c2 in cats.iter().skip(x) {
                        if fits(c1) || fits(c2) {
                            out.push(format!("{head}|{c1}+{c2}"));
                        }
                    }
                }
            }
            Structure::Wide => {}
        }
    };
    let mix = &spec.generator.sources;
    if mix.templates > 0.0 && pool.allows("gen.templates") {
        for a in &pool.archetypes {
            if !a.enabled || (!spec.archetypes.is_empty() && !spec.archetypes.contains(&a.id)) {
                continue;
            }
            let Some(structure) = structure_of(&a.structure) else {
                continue;
            };
            let fits = |c: &String| a.categories.is_empty() || a.categories.contains(c);
            push(&a.id, structure, &fits, &mut out);
        }
    }
    if mix.grammar > 0.0 {
        let allowed = |s: &Shape| {
            let only = &spec.generator.shapes;
            pool.allows(s.method()) && (only.is_empty() || only.iter().any(|o| o == s.id() || o == s.kind()))
        };
        for shape in vocab.shapes().into_iter().filter(allowed) {
            for structure in [
                Structure::SingleField,
                Structure::SingleDataset,
                Structure::CrossDataset,
            ] {
                if shape.fits(structure) {
                    push(&format!("g:{}", shape.id()), structure, &|_| true, &mut out);
                }
            }
        }
    }
    if mix.mutation > 0.0 && pool.allows("gen.mutation") {
        out.extend(MUTATIONS.iter().map(|m| m.arm()));
    }
    out
}

/// Generates up to `spec.wave_size` new proposals. `posteriors` maps arm → (α, β); arms not in it
/// start at Beta(1, 1). `seen(request_hash)` says whether a request was already proposed or
/// simulated anywhere, so nothing is ever proposed twice.
pub fn wave(
    spec: &CampaignSpec,
    pool: &Pool,
    history: &History,
    seed: i64,
    wave_no: i64,
    posteriors: &HashMap<String, (f64, f64)>,
    seen: &mut dyn FnMut(&str) -> bool,
) -> Vec<Proposal> {
    let mut rng = Rng::for_wave(seed, wave_no, "wave");
    let vocab = vocabulary(spec, pool);
    // A category code is a label: it serves as a group, never as data to transform.
    let fields: Vec<&PoolField> = usable_fields(spec, &pool.fields, &vocab)
        .into_iter()
        .filter(|f| {
            pool.profiles
                .get(&f.id)
                .is_none_or(|p| p.kind != crate::profiles::Kind::Category)
        })
        .collect();
    let all_arms = arms(spec, pool);
    if all_arms.is_empty() || fields.is_empty() {
        return Vec::new();
    }
    // What usually works in each data category starts ahead; simulations decide from then on.
    let mut posteriors = posteriors.clone();
    crate::profiles::arm_priors(&all_arms, &mut posteriors);
    let posteriors = &posteriors;
    let settings = spec.simulation_settings();
    let groups = groups_for(spec, pool);
    let shares: Vec<(Structure, f64)> = spec
        .structures
        .iter()
        .filter(|s| s.share > 0.0)
        .map(|s| (s.structure, s.share))
        .collect();
    let by_category = group_by(&fields, |f| f.category.clone());
    let strategy = Strategy::new(spec, &fields, &pool.datasets, &pool.record);
    let has = |prefix: &dyn Fn(&str) -> bool| all_arms.iter().any(|a| prefix(a));
    let mix = &spec.generator.sources;
    let mut sources: Vec<(Source, f64)> = Vec::new();
    if mix.templates > 0.0 && has(&|a| !a.starts_with("g:") && !a.starts_with("m:")) {
        sources.push((Source::Templates, mix.templates));
    }
    if mix.grammar > 0.0 && has(&|a| a.starts_with("g:")) {
        sources.push((Source::Grammar, mix.grammar));
    }
    let parents: Vec<&Parent> = history.parents.iter().collect();
    if mix.mutation > 0.0 && !parents.is_empty() && has(&|a| a.starts_with("m:")) {
        sources.push((Source::Mutation, mix.mutation));
    }
    if sources.is_empty() {
        return Vec::new();
    }
    let field_set: HashSet<&str> = pool
        .fields
        .iter()
        .filter(|f| !f.kind.eq_ignore_ascii_case("GROUP"))
        .map(|f| f.id.as_str())
        .collect();
    let by_id: HashMap<&str, &PoolField> = fields.iter().map(|f| (f.id.as_str(), *f)).collect();

    let mut out: Vec<Proposal> = Vec::new();
    let mut in_wave: HashSet<String> = HashSet::new();
    let mut families: HashMap<String, usize> = HashMap::new();
    let mut used_ops: HashMap<String, usize> = history.operators.clone();
    let mut attempts = 0;
    while out.len() < spec.wave_size && attempts < spec.wave_size * 30 {
        attempts += 1;
        let source = sources[rng.weighted(&sources.iter().map(|(_, w)| *w).collect::<Vec<_>>())].0;
        // (arm, expression, fields used, intended structure, rationale, parent)
        let drafted: Option<Draft> = match source {
            Source::Templates | Source::Grammar => {
                let structure = shares[rng.weighted(&shares.iter().map(|(_, w)| *w).collect::<Vec<_>>())].0;
                let grammar_arm = source == Source::Grammar;
                let candidates: Vec<&String> = all_arms
                    .iter()
                    .filter(|a| a.starts_with("g:") == grammar_arm && !a.starts_with("m:"))
                    .filter(|a| arm_structure(a, pool) == Some(structure))
                    .collect();
                let Some(arm) = thompson(&candidates, posteriors, &strategy, &mut rng) else {
                    continue;
                };
                let Some(chosen) = pick_fields(structure, &arm, &by_category, &strategy, &mut rng) else {
                    continue;
                };
                let leaves: Vec<String> = chosen.iter().map(|f| leaf(f, &vocab, &mut rng)).collect();
                let ids: Vec<String> = chosen.iter().map(|f| f.id.clone()).collect();
                // Each operand as an operator sees it (a count of events, days since a date…).
                let profiled: Vec<crate::profiles::FieldProfile> = leaves
                    .iter()
                    .map_while(|l| crate::profiles::leaf_profile(l, &pool.profiles))
                    .collect();
                let profiled: &[crate::profiles::FieldProfile] = if profiled.len() == leaves.len() {
                    &profiled
                } else {
                    &[]
                };
                match arm_kind(&arm, pool) {
                    Some(ArmKind::Template(i)) => {
                        let archetype = &pool.archetypes[i];
                        let mut bindings = BTreeMap::new();
                        for (slot, l) in ["f1", "f2"].iter().zip(&leaves) {
                            bindings.insert(slot.to_string(), l.clone());
                        }
                        let windows = windows_of(archetype);
                        bindings.insert("w".into(), windows[rng.below(windows.len())].to_string());
                        bindings.insert("w2".into(), windows[rng.below(windows.len())].to_string());
                        if !groups.is_empty() {
                            bindings.insert("g".into(), groups[rng.below(groups.len())].clone());
                        }
                        Some((
                            arm.clone(),
                            render(&archetype.template, &bindings),
                            ids,
                            Some(structure),
                            archetype.rationale.clone(),
                            None,
                        ))
                    }
                    Some(ArmKind::Grammar(shape)) => grammar::compose(
                        shape,
                        &vocab,
                        &leaves,
                        &groups,
                        &used_ops,
                        &mut rng,
                        profiled,
                        &pool.learned,
                    )
                    .map(|(e, ops)| {
                        // What this idea used is drawn less for the next ones.
                        for op in ops {
                            *used_ops.entry(op).or_default() += 1;
                        }
                        (
                            arm.clone(),
                            e,
                            ids,
                            Some(structure),
                            shape.rationale().to_string(),
                            None,
                        )
                    }),
                    _ => None,
                }
            }
            Source::Mutation => {
                let w: Vec<f64> = parents.iter().map(|p| p.quality().max(0.05)).collect();
                let parent = parents[rng.weighted(&w)];
                let kinds: Vec<String> = MUTATIONS
                    .iter()
                    .filter(|m| m.applies(parent, &vocab))
                    .map(|m| m.arm())
                    .filter(|a| all_arms.contains(a))
                    .collect();
                let refs: Vec<&String> = kinds.iter().collect();
                let Some(arm) = thompson(&refs, posteriors, &strategy, &mut rng) else {
                    continue;
                };
                let Some(ArmKind::Mutation(kind)) = arm_kind(&arm, pool) else {
                    continue;
                };
                let is_field = |n: &str| field_set.contains(n);
                let mut swap = |name: &str, present: &[String], rng: &mut Rng| -> Option<String> {
                    let original = by_id
                        .get(name)
                        .copied()
                        .or_else(|| pool.fields.iter().find(|f| f.id == name))?;
                    let same_dataset: Vec<&PoolField> = fields
                        .iter()
                        .copied()
                        .filter(|f| f.dataset_id == original.dataset_id && f.kind == original.kind)
                        .filter(|f| !present.contains(&f.id))
                        .collect();
                    let pool_for = if same_dataset.is_empty() {
                        by_category
                            .get(original.category.as_deref().unwrap_or_default())
                            .map(|v| v.iter().copied().filter(|f| !present.contains(&f.id)).collect())
                            .unwrap_or_default()
                    } else {
                        same_dataset
                    };
                    strategy.pick(&pool_for, rng).map(|f| f.id.clone())
                };
                // A partner for combining: another result that works, the better the likelier.
                let others: Vec<&&Parent> = parents
                    .iter()
                    .filter(|p| p.id != parent.id && p.sharpe > 0.0)
                    .collect();
                let partner = (!others.is_empty()).then(|| {
                    let w: Vec<f64> = others.iter().map(|p| p.quality().max(0.05)).collect();
                    others[rng.weighted(&w)].expression.as_str()
                });
                let mut ctx = mutate::Context {
                    vocab: &vocab,
                    groups: &groups,
                    is_field: &is_field,
                    swap_field: &mut swap,
                    partner,
                };
                mutate::mutate(parent, kind, &mut ctx, &mut rng).map(|e| {
                    (
                        arm.clone(),
                        e,
                        Vec::new(),
                        None,
                        kind.rationale().to_string(),
                        Some(parent.id.clone()),
                    )
                })
            }
        };
        let Some((arm, expression, ids, intended, mut rationale, parent_id)) = drafted else {
            continue;
        };
        // What makes no sense for its data is moved to the nearest thing that does (a lookback too
        // short for a quarterly figure, the spread of a flag…); what cannot be is dropped.
        let repaired = crate::profiles::repair(&expression, &vocab.profiles, &pool.profiles);
        if !repaired.wrong.is_empty() {
            continue;
        }
        if !repaired.changes.is_empty() {
            rationale = format!(
                "{rationale} Adjusted to suit the data: {}.",
                repaired.changes.join("; ")
            );
        }
        let expression = repaired.expression;
        // Every keyword parameter written out with its default, as ACE Studio and BRAIN's own
        // examples write them (`ts_decay_linear(x, 20, dense=false)`).
        let expression = pw_fx::complete_keywords(&expression, pool.catalog.as_ref()).unwrap_or(expression);
        let report = pw_fx::check(&expression, pool.catalog.as_ref(), &CheckOptions::default());
        if !report.fit_to_draft() {
            continue;
        }
        let (Some(canon), Some(analysis)) = (report.canonical.clone(), report.analysis.as_ref()) else {
            continue;
        };
        // The compiler must agree with the intended structure (it sees datasets and categories);
        // a mutation may change the structure, but only to one the campaign allows.
        let actual = analysis.classification.structure;
        let structure = match (intended, actual) {
            (Some(want), Some(got)) if want != got => continue,
            (Some(want), _) => want,
            (None, Some(got)) => got,
            (None, None) => continue,
        };
        if !shares.iter().any(|(s, _)| *s == structure)
            || analysis.unique_fields_excluding_groups > spec.max_fields.max(1)
            || !spec.theme_allows(analysis)
            || (!spec.categories.is_empty()
                && analysis
                    .categories
                    .iter()
                    .any(|c| !spec.categories.iter().any(|x| x.eq_ignore_ascii_case(c))))
            || (!spec.datasets.is_empty()
                && analysis
                    .datasets
                    .iter()
                    .any(|d| !spec.datasets.iter().any(|x| x.eq_ignore_ascii_case(d))))
        {
            continue;
        }
        // A mutation may bring in a field the campaign's field rules leave out.
        if !spec.field_rules.is_empty()
            && analysis.fields.iter().any(|f| {
                pool.fields
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(&f.name))
                    .is_some_and(|p| !p.kind.eq_ignore_ascii_case("GROUP") && if spec.fields.is_empty() {
                        !spec.field_rules.allows(p)
                    } else {
                        !spec.field_rules.underutilization_allows(p)
                    })
            })
        {
            continue;
        }
        // A family that keeps failing is left alone.
        if history.burned.contains(&canon.family_hash) {
            continue;
        }
        // Diversity: a few per family per wave, and a ceiling over the campaign.
        let fam = families.get(&canon.family_hash).copied().unwrap_or(0);
        let before = history.families.get(&canon.family_hash).copied().unwrap_or(0);
        if fam >= spec.generator.max_per_family_per_wave || before + fam >= spec.generator.max_per_family {
            continue;
        }
        let request_hash = fingerprint(SimulationKind::Regular, &[&canon.hash], &settings);
        if in_wave.contains(&request_hash) || seen(&request_hash) {
            continue;
        }
        in_wave.insert(request_hash.clone());
        *families.entry(canon.family_hash.clone()).or_default() += 1;
        for op in analysis.calls.keys() {
            *used_ops.entry(op.clone()).or_default() += 1;
        }
        let fields_used = if ids.is_empty() {
            analysis
                .fields
                .iter()
                .map(|f| f.name.clone())
                .filter(|f| field_set.contains(f.as_str()))
                .collect()
        } else {
            ids
        };
        let (archetype_id, archetype_version) = match arm_kind(&arm, pool) {
            Some(ArmKind::Template(i)) => (pool.archetypes[i].id.clone(), pool.archetypes[i].version),
            Some(ArmKind::Grammar(shape)) => (format!("g:{}", shape.id()), 0),
            _ => (arm.clone(), 0),
        };
        out.push(Proposal {
            arm,
            archetype_id,
            archetype_version,
            expression,
            fields: fields_used,
            structure,
            canonical_hash: canon.hash,
            family_hash: canon.family_hash,
            request_hash,
            rationale,
            origin: "generator".into(),
            parent_id,
        });
    }
    out
}

/// Thompson sampling: the arm with the highest posterior draw, scaled by how the data strategy
/// rates the arm's categories.
fn thompson(
    arms: &[&String],
    posteriors: &HashMap<String, (f64, f64)>,
    strategy: &Strategy,
    rng: &mut Rng,
) -> Option<String> {
    arms.iter()
        .map(|arm| {
            let (a, b) = posteriors.get(*arm).copied().unwrap_or((1.0, 1.0));
            let cats = arm.split_once('|').map(|(_, c)| c).unwrap_or("");
            (rng.beta(a, b) * strategy.arm_factor(cats), *arm)
        })
        .max_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, arm)| arm.clone())
}

/// The reducer a VECTOR field gets when the account lists it and nothing suits the field better.
/// Accounts that do not list it get one of their own Vector operators instead.
pub const DEFAULT_VECTOR_REDUCER: &str = "vec_avg";

/// The reducer for VECTOR fields from the account's own Vector operators: the default one when it
/// is among them, else the first. Before the operators are synced, the default (the pre-flight
/// decides). `None` when the account lists no reducer.
pub fn account_reducer(vocab: &Vocabulary) -> Option<&str> {
    if !vocab.listed {
        return Some(DEFAULT_VECTOR_REDUCER);
    }
    let ops = vocab.ops(Role::Vector);
    ops.iter()
        .find(|o| o.as_str() == DEFAULT_VECTOR_REDUCER)
        .or_else(|| ops.first())
        .map(String::as_str)
}

/// A data operand as it appears in an expression: the field, or, for a VECTOR field (several
/// values per instrument and day), a `vec_` reducer around it so it can be used like any other.
///
/// The reducer suits what the field measures (see [`crate::semantics`]): events and dates are
/// counted, amounts summed, the rest averaged, when the account offers that reducer. A date in a
/// MATRIX field becomes the days since it changed (`days_from_last_change`), never a number to rank.
pub(crate) fn leaf(f: &PoolField, vocab: &Vocabulary, rng: &mut Rng) -> String {
    let meaning = crate::semantics::meaning(&f.id, f.description.as_deref());
    if f.kind.eq_ignore_ascii_case("VECTOR") {
        // Only reducers the account lists, with every parameter they require (a reducer that
        // needs more than its input, such as `vec_choose(x, nth=k)`, is never one of them).
        let ops = vocab.ops(Role::Vector);
        let suited = meaning.reducer();
        let op = if ops.iter().any(|o| o == suited) || (!vocab.listed && suited == DEFAULT_VECTOR_REDUCER) {
            suited
        } else if !vocab.listed {
            DEFAULT_VECTOR_REDUCER
        } else if ops.is_empty() {
            // The account lists no reducer: the field is left as it is, and the compiler refuses
            // it (FX0009) rather than Pitwall inventing an operator for it.
            return f.id.clone();
        } else if rng.below(4) == 0 {
            // Now and then another reducer, so the bandit can learn what else works.
            ops[rng.below(ops.len())].as_str()
        } else {
            account_reducer(vocab).unwrap_or(ops[0].as_str())
        };
        return format!("{op}({})", f.id);
    }
    if meaning == crate::semantics::Meaning::Timestamp && vocab.lists("days_from_last_change") {
        return format!("days_from_last_change({})", f.id);
    }
    f.id.clone()
}

/// The field inside an operand (`vec_avg(x)` → `x`).
pub fn field_of(operand: &str) -> &str {
    let t = operand.trim();
    match (
        t.strip_prefix("vec_").and_then(|r| r.split_once('(')),
        t.ends_with(')'),
    ) {
        (Some((_, inner)), true) => inner[..inner.len() - 1].trim(),
        _ => t,
    }
}

pub fn structure_of(s: &str) -> Option<Structure> {
    match s {
        "singleField" => Some(Structure::SingleField),
        "singleDataset" => Some(Structure::SingleDataset),
        "crossDataset" => Some(Structure::CrossDataset),
        "wide" => Some(Structure::Wide),
        _ => None,
    }
}

/// A field as the AI Engineer is shown it: `id · dataset (category) · type · what it measures`.
pub fn field_brief(f: &PoolField) -> String {
    let meaning = crate::semantics::meaning(&f.id, f.description.as_deref());
    format!(
        "{} · {} ({}) · {} · {}",
        f.id,
        f.dataset_id.as_deref().unwrap_or("?"),
        f.category.as_deref().unwrap_or("?"),
        f.kind,
        meaning.label()
    )
}

pub fn structure_name(s: Structure) -> &'static str {
    match s {
        Structure::SingleField => "singleField",
        Structure::SingleDataset => "singleDataset",
        Structure::CrossDataset => "crossDataset",
        Structure::Wide => "wide",
    }
}

/// The data fields a campaign may draw from (its data choice, coverage, and what the account's
/// operators can use), as the generator sees them.
pub fn data_fields<'a>(spec: &CampaignSpec, pool: &'a Pool) -> Vec<&'a PoolField> {
    usable_fields(spec, &pool.fields, &vocabulary(spec, pool))
}

/// Fields a chosen dataset keeps when too few of its fields reach the coverage floor: its best
/// covered ones, so choosing a dataset never leaves nothing to draft from.
const FLOOR_FALLBACK: usize = 20;
/// A chosen dataset with fewer fields than this above the floor gets [`FLOOR_FALLBACK`] instead.
const FLOOR_MIN: usize = 5;

pub(crate) fn usable_fields<'a>(
    spec: &CampaignSpec,
    fields: &'a [PoolField],
    vocab: &Vocabulary,
) -> Vec<&'a PoolField> {
    // VECTOR fields are usable everywhere: `leaf` reduces them to one value per instrument. A date
    // in a MATRIX field is usable only as days since it changed, when the account offers that.
    let base: Vec<&PoolField> = fields
        .iter()
        .filter(|f| f.kind.eq_ignore_ascii_case("MATRIX") || f.kind.eq_ignore_ascii_case("VECTOR"))
        .filter(|f| spec.fields.is_empty() || spec.fields.iter().any(|x| x.eq_ignore_ascii_case(&f.id)))
        .filter(|f| spec.field_rules.underutilization_allows(f))
        .filter(|f| {
            !f.kind.eq_ignore_ascii_case("MATRIX")
                || crate::semantics::meaning(&f.id, f.description.as_deref())
                    != crate::semantics::Meaning::Timestamp
                || vocab.lists("days_from_last_change")
        })
        .filter(|f| f.category.is_some() && f.dataset_id.is_some())
        .filter(|f| {
            spec.categories.is_empty()
                || f.category
                    .as_ref()
                    .is_some_and(|c| spec.categories.iter().any(|x| x.eq_ignore_ascii_case(c)))
        })
        .filter(|f| {
            spec.datasets.is_empty()
                || f.dataset_id
                    .as_ref()
                    .is_some_and(|d| spec.datasets.iter().any(|x| x.eq_ignore_ascii_case(d)))
        })
        .collect();
    // Explicit fields bypass the coverage floor and ranking rules.
    if !spec.fields.is_empty() {
        return base;
    }
    let base: Vec<&PoolField> = base.into_iter().filter(|f| spec.field_rules.allows(f)).collect();
    let passes = |f: &&PoolField| f.coverage.unwrap_or(1.0) >= spec.min_coverage;
    if spec.datasets.is_empty() && spec.categories.is_empty() {
        return base.into_iter().filter(passes).collect();
    }
    // Data you chose: each dataset keeps its fields above the floor, or, when too few reach it,
    // its best covered fields.
    let mut by_dataset: BTreeMap<&str, Vec<&PoolField>> = BTreeMap::new();
    for f in base {
        by_dataset
            .entry(f.dataset_id.as_deref().unwrap_or_default())
            .or_default()
            .push(f);
    }
    let mut out = Vec::new();
    for (_, mut list) in by_dataset {
        let above: Vec<&PoolField> = list.iter().copied().filter(passes).collect();
        if above.len() >= FLOOR_MIN.min(list.len()) {
            out.extend(above);
        } else {
            list.sort_by(|a, b| {
                b.coverage
                    .unwrap_or(0.0)
                    .total_cmp(&a.coverage.unwrap_or(0.0))
                    .then_with(|| a.id.cmp(&b.id))
            });
            out.extend(
                list.into_iter()
                    .filter(|f| f.coverage.unwrap_or(1.0) > 0.0)
                    .take(FLOOR_FALLBACK),
            );
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Why a spec drafts nothing in a scope, in plain words (empty when fields are available).
pub fn why_nothing(spec: &CampaignSpec, pool: &Pool) -> Vec<String> {
    let mut out = Vec::new();
    if pool.fields.is_empty() {
        out.push(format!(
            "No data fields are stored for {}: sync its catalog with fields on the Data screen.",
            spec.scope.key().label()
        ));
        return out;
    }
    if !pool.disabled_methods.is_empty() {
        let off: Vec<&str> = crate::methods::METHODS
            .iter()
            .filter(|m| m.stage == crate::methods::stage::GENERATE && !pool.allows(m.id))
            .map(|m| m.name)
            .collect();
        if !off.is_empty() {
            let none_left = arms(spec, pool).is_empty();
            out.push(format!(
                "{} turned off in Settings → Methods: {}.",
                if none_left {
                    "Every way this campaign could draft is"
                } else {
                    "Some ways of drafting are"
                },
                off.join(", ")
            ));
        }
    }
    let missing: Vec<&String> = spec
        .datasets
        .iter()
        .filter(|d| {
            !pool
                .fields
                .iter()
                .any(|f| f.dataset_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(d)))
        })
        .collect();
    if !missing.is_empty() {
        out.push(format!(
            "Not in {}: {} (chosen for another scope? choose the data again).",
            spec.scope.key().label(),
            missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    let unknown: Vec<&String> = spec
        .fields
        .iter()
        .filter(|x| !pool.fields.iter().any(|f| f.id.eq_ignore_ascii_case(x)))
        .collect();
    if !unknown.is_empty() {
        out.push(format!(
            "{} of the chosen fields are not in this scope ({}…).",
            unknown.len(),
            unknown
                .iter()
                .take(3)
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if usable_fields(spec, &pool.fields, &vocabulary(spec, pool)).is_empty() && out.is_empty() {
        out.push(
            "None of the chosen data's fields can be used here (only group fields, or dates the account cannot difference)."
                .into(),
        );
    }
    out
}

fn group_by<'a, K: Ord>(
    fields: &[&'a PoolField],
    key: impl Fn(&PoolField) -> Option<K>,
) -> BTreeMap<K, Vec<&'a PoolField>> {
    let mut out: BTreeMap<K, Vec<&PoolField>> = BTreeMap::new();
    for f in fields {
        if let Some(k) = key(f) {
            out.entry(k).or_default().push(f);
        }
    }
    out
}

/// How the campaign's data strategy weighs fields and, through them, categories.
struct Strategy<'a> {
    data: DataStrategy,
    prefer_uncrowded: bool,
    datasets: &'a HashMap<String, PoolDataset>,
    /// Your record's datasets and categories (0 to 1), for the untapped strategy.
    record: Option<&'a HashMap<String, f64>>,
    /// Best field weight per category, relative to the best overall.
    categories: HashMap<String, f64>,
}

impl<'a> Strategy<'a> {
    fn new(
        spec: &CampaignSpec,
        fields: &[&PoolField],
        datasets: &'a HashMap<String, PoolDataset>,
        record: &'a HashMap<String, f64>,
    ) -> Self {
        let mut s = Self {
            data: spec.generator.data,
            prefer_uncrowded: spec.prefer_uncrowded,
            datasets,
            record: Some(record),
            categories: HashMap::new(),
        };
        let mut best: HashMap<String, f64> = HashMap::new();
        for f in fields {
            if let Some(c) = &f.category {
                let w = s.weight(f);
                let e = best.entry(c.clone()).or_insert(0.0);
                *e = e.max(w);
            }
        }
        let top = best.values().copied().fold(0.0, f64::max);
        if top > 0.0 {
            s.categories = best.into_iter().map(|(c, w)| (c, w / top)).collect();
        }
        s
    }

    /// Preference for a field under the strategy.
    fn weight(&self, f: &PoolField) -> f64 {
        let coverage = f.coverage.unwrap_or(0.8).clamp(0.05, 1.0);
        let crowd = f.alpha_count.unwrap_or(0).max(0) as f64 + 5.0 * f.user_count.unwrap_or(0).max(0) as f64;
        let dataset = f.dataset_id.as_ref().and_then(|d| self.datasets.get(d));
        match self.data {
            DataStrategy::Balanced if self.prefer_uncrowded => coverage / (1.0 + crowd.ln_1p()),
            DataStrategy::Balanced => coverage,
            DataStrategy::LeastCrowded => coverage / (1.0 + crowd.ln_1p()).powi(3),
            DataStrategy::Coverage => coverage.powi(4),
            DataStrategy::ValueScore => {
                let v = dataset.and_then(|d| d.value_score).unwrap_or(0.5).max(0.0);
                coverage * (0.25 + v).powi(2)
            }
            DataStrategy::PyramidMultiplier => {
                let m = dataset.and_then(|d| d.pyramid_multiplier).unwrap_or(1.0).max(0.1);
                coverage * m.powi(3)
            }
            DataStrategy::Uniform => 1.0,
            DataStrategy::Untapped => {
                if crate::untapped::not_a_signal(&f.id, f.description.as_deref()).is_some() {
                    return 0.001;
                }
                let users = f.user_count.unwrap_or(0).max(0) as f64;
                let crowd = 1.0 / (1.0 + users / 5.0);
                let rec = self
                    .record
                    .and_then(|r| {
                        f.dataset_id
                            .as_ref()
                            .and_then(|d| r.get(d))
                            .or_else(|| f.category.as_ref().and_then(|c| r.get(c)))
                    })
                    .copied()
                    .unwrap_or(0.5);
                coverage.powi(2) * (0.2 + crowd) * (0.3 + rec)
            }
        }
    }

    /// Scales an arm's posterior draw by its categories' standing (`a` or `a+b`), between 0.5 and
    /// 1 so learning still decides.
    fn arm_factor(&self, cats: &str) -> f64 {
        if self.categories.is_empty() || cats.is_empty() {
            return 1.0;
        }
        let parts: Vec<f64> = cats
            .split('+')
            .map(|c| self.categories.get(c).copied().unwrap_or(0.5))
            .collect();
        let mean = parts.iter().sum::<f64>() / parts.len() as f64;
        0.5 + 0.5 * mean
    }

    fn pick<'f>(&self, pool: &[&'f PoolField], rng: &mut Rng) -> Option<&'f PoolField> {
        if pool.is_empty() {
            return None;
        }
        let w: Vec<f64> = pool.iter().map(|f| self.weight(f)).collect();
        Some(pool[rng.weighted(&w)])
    }
}

fn pick_fields<'a>(
    structure: Structure,
    arm: &str,
    by_category: &BTreeMap<String, Vec<&'a PoolField>>,
    strategy: &Strategy,
    rng: &mut Rng,
) -> Option<Vec<&'a PoolField>> {
    let cats = arm.split_once('|').map(|(_, c)| c)?;
    match structure {
        Structure::SingleField => Some(vec![strategy.pick(by_category.get(cats)?, rng)?]),
        Structure::SingleDataset => {
            let pool = by_category.get(cats)?;
            let first = strategy.pick(pool, rng)?;
            let same: Vec<&PoolField> = pool
                .iter()
                .copied()
                .filter(|f| f.dataset_id == first.dataset_id && f.id != first.id)
                .collect();
            Some(vec![first, strategy.pick(&same, rng)?])
        }
        Structure::CrossDataset => {
            let (c1, c2) = cats.split_once('+')?;
            let first = strategy.pick(by_category.get(c1)?, rng)?;
            let other: Vec<&PoolField> = by_category
                .get(c2)?
                .iter()
                .copied()
                .filter(|f| f.dataset_id != first.dataset_id)
                .collect();
            Some(vec![first, strategy.pick(&other, rng)?])
        }
        Structure::Wide => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutate::Parent;
    use pw_fx::{FieldInfo, FieldKind};

    pub(crate) fn pool() -> Pool {
        let mut fields = Vec::new();
        let mut catalog = MemoryCatalog::default();
        let mut add = |id: &str, dataset: &str, category: &str, alphas: i64| {
            fields.push(PoolField {
                underutilized: None,
                dataset_underutilized: None,
                id: id.into(),
                kind: "MATRIX".into(),
                description: None,
                dataset_id: Some(dataset.into()),
                category: Some(category.into()),
                coverage: Some(0.95),
                user_count: Some(alphas / 10),
                alpha_count: Some(alphas),
                value_score: None,
            });
            catalog.add_field(FieldInfo {
                id: id.into(),
                kind: FieldKind::Matrix,
                dataset: Some(dataset.into()),
                category: Some(category.into()),
            });
        };
        add("close", "pv1", "pv", 900_000);
        add("volume", "pv1", "pv", 600_000);
        add("returns", "pv1", "pv", 800_000);
        add("assets", "fnd6", "fundamental", 20_000);
        add("operating_income", "fnd6", "fundamental", 9_000);
        add("sales", "fnd6", "fundamental", 15_000);
        add("est_eps", "analyst4", "analyst", 7_000);
        add("est_revisions", "analyst4", "analyst", 3_000);
        add("news_sentiment", "news12", "sentiment", 800);
        Pool::new(fields, crate::archetypes::builtin(), Arc::new(catalog))
    }

    #[test]
    fn chosen_datasets_with_low_coverage_still_draft_and_say_why_when_absent() {
        let mut pool = pool();
        // Analyst data thinly covered here: below the 60% floor.
        for f in pool
            .fields
            .iter_mut()
            .filter(|f| f.dataset_id.as_deref() == Some("analyst4"))
        {
            f.coverage = Some(0.35);
        }
        let spec = CampaignSpec {
            datasets: vec!["ANALYST4".into()],
            wave_size: 6,
            ..CampaignSpec::default()
        };
        let out = wave(
            &spec,
            &pool,
            &History::default(),
            3,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        assert!(!out.is_empty(), "the dataset's best-covered fields are used");
        assert!(out.iter().all(|p| p.fields.iter().all(|f| f.starts_with("est_"))));
        // Without a choice, the floor holds: thin data is left out.
        let any = CampaignSpec {
            wave_size: 30,
            ..CampaignSpec::default()
        };
        let all = wave(
            &any,
            &pool,
            &History::default(),
            3,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        assert!(
            all.iter()
                .all(|p| p.fields.iter().all(|f| !f.starts_with("est_")))
        );
        // Fields picked one by one are used whatever their coverage.
        let picked = CampaignSpec {
            fields: vec!["est_eps".into()],
            wave_size: 3,
            ..CampaignSpec::default()
        };
        assert!(
            !wave(
                &picked,
                &pool,
                &History::default(),
                3,
                1,
                &HashMap::new(),
                &mut |_| false
            )
            .is_empty()
        );
        // A dataset of another scope is named.
        let elsewhere = CampaignSpec {
            datasets: vec!["model77".into()],
            ..CampaignSpec::default()
        };
        assert!(why_nothing(&elsewhere, &pool)[0].contains("model77"));
        assert!(why_nothing(&spec, &pool).is_empty());
    }

    #[test]
    fn ideas_vary_their_operators_and_avoid_the_recently_used() {
        let mut spec = CampaignSpec {
            wave_size: 40,
            ..CampaignSpec::default()
        };
        spec.generator.sources = crate::spec::SourceMix {
            templates: 0.0,
            grammar: 1.0,
            mutation: 0.0,
        };
        // The fixture's fields with the grammar's operators.
        let base = pool();
        let mut cat = crate::grammar::tests::catalog();
        for f in &base.fields {
            cat.add_field(FieldInfo {
                id: f.id.clone(),
                kind: FieldKind::Matrix,
                dataset: f.dataset_id.clone(),
                category: f.category.clone(),
            });
        }
        let pool = Pool::new(base.fields.clone(), crate::archetypes::builtin(), Arc::new(cat));
        let count = |out: &[Proposal], op: &str| {
            out.iter()
                .filter(|p| {
                    crate::dossier::operators_used(&p.expression)
                        .iter()
                        .any(|o| o == op)
                })
                .count()
        };
        let fresh = wave(
            &spec,
            &pool,
            &History::default(),
            3,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        let distinct: HashSet<String> = fresh
            .iter()
            .flat_map(|p| crate::dossier::operators_used(&p.expression))
            .collect();
        assert!(distinct.len() >= 6, "{distinct:?}");
        // The operator used most in the wave, once it was used a lot lately, is drawn less.
        let top = distinct
            .iter()
            .filter(|o| !matches!(o.as_str(), "rank" | "vec_avg" | "ts_backfill"))
            .max_by_key(|o| count(&fresh, o))
            .unwrap()
            .clone();
        let history = History {
            operators: [(top.clone(), 10)].into_iter().collect(),
            ..History::default()
        };
        let after = wave(&spec, &pool, &history, 3, 1, &HashMap::new(), &mut |_| false);
        assert!(
            count(&after, &top) < count(&fresh, &top),
            "{top}: {} then {}",
            count(&fresh, &top),
            count(&after, &top)
        );
        assert_eq!(
            operator_use(["rank(ts_mean(x, 5))", "rank(y)"]).get("rank"),
            Some(&10)
        );
    }

    #[test]
    fn a_burned_family_gets_no_more_candidates() {
        let spec = CampaignSpec {
            wave_size: 30,
            ..CampaignSpec::default()
        };
        let pool = pool();
        let first = wave(
            &spec,
            &pool,
            &History::default(),
            9,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        let family = first[0].family_hash.clone();
        let history = History {
            burned: [family.clone()].into_iter().collect(),
            ..History::default()
        };
        let again = wave(&spec, &pool, &history, 9, 1, &HashMap::new(), &mut |_| false);
        assert!(!again.is_empty());
        assert!(again.iter().all(|p| p.family_hash != family));
    }

    #[test]
    fn waves_are_deterministic_respect_structure_and_never_repeat() {
        let spec = CampaignSpec {
            wave_size: 20,
            ..CampaignSpec::default()
        };
        let pool = pool();
        let a = wave(
            &spec,
            &pool,
            &History::default(),
            42,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        let b = wave(
            &spec,
            &pool,
            &History::default(),
            42,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        assert_eq!(a, b, "same seed and wave, same candidates");
        assert!(a.len() >= 15, "{}", a.len());
        let unique: HashSet<&str> = a.iter().map(|p| p.request_hash.as_str()).collect();
        assert_eq!(unique.len(), a.len(), "no repeats within a wave");
        let structures: HashSet<Structure> = a.iter().map(|p| p.structure).collect();
        assert!(structures.len() >= 2);
        for p in &a {
            assert!(p.fields.len() <= 2, "{}", p.expression);
            let report = pw_fx::check(&p.expression, pool.catalog.as_ref(), &CheckOptions::default());
            assert_eq!(
                report.analysis.unwrap().classification.structure,
                Some(p.structure),
                "{}",
                p.expression
            );
        }
        // A second wave never proposes what the first one did.
        let first: HashSet<String> = a.iter().map(|p| p.request_hash.clone()).collect();
        let c = wave(
            &spec,
            &pool,
            &History::default(),
            42,
            2,
            &HashMap::new(),
            &mut |h| first.contains(h),
        );
        assert!(c.iter().all(|p| !first.contains(&p.request_hash)));
    }

    #[test]
    fn the_spec_narrows_the_search() {
        let spec = CampaignSpec {
            categories: vec!["fundamental".into(), "analyst".into()],
            structures: vec![crate::spec::StructureShare {
                structure: Structure::SingleField,
                share: 1.0,
            }],
            wave_size: 10,
            ..CampaignSpec::default()
        };
        let pool = pool();
        let out = wave(
            &spec,
            &pool,
            &History::default(),
            1,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        assert!(!out.is_empty());
        for p in &out {
            assert_eq!(p.structure, Structure::SingleField);
            assert!(
                !p.fields
                    .iter()
                    .any(|f| ["close", "volume", "returns", "news_sentiment"].contains(&f.as_str())),
                "{}",
                p.expression
            );
        }
        // An arm the bandit has learned to prefer is picked far more often.
        let mut post = HashMap::new();
        for arm in arms(&spec, &pool) {
            post.insert(
                arm.clone(),
                if arm.starts_with("sf-peer-relative|") {
                    (40.0, 2.0)
                } else {
                    (1.0, 30.0)
                },
            );
        }
        let out = wave(&spec, &pool, &History::default(), 1, 2, &post, &mut |_| false);
        let favoured = out
            .iter()
            .filter(|p| p.archetype_id == "sf-peer-relative")
            .count();
        assert!(favoured * 2 >= out.len(), "{favoured} of {}", out.len());
    }

    /// The pool with the account's operators synced, so the grammar and mutations can run.
    fn pool_with_operators() -> Pool {
        let mut p = pool();
        let mut cat = (*p.catalog).clone();
        let r = [pw_fx::Scope::Regular];
        for (def, c) in [
            ("rank(x, rate=2)", "Cross Sectional"),
            ("zscore(x)", "Cross Sectional"),
            ("ts_mean(x, d)", "Time Series"),
            ("ts_delta(x, d)", "Time Series"),
            ("ts_rank(x, d, constant = 0)", "Time Series"),
            ("ts_zscore(x, d)", "Time Series"),
            ("ts_std_dev(x, d)", "Time Series"),
            ("ts_av_diff(x, d)", "Time Series"),
            ("ts_decay_linear(x, d, dense = false)", "Time Series"),
            ("ts_corr(x, y, d)", "Time Series"),
            ("group_rank(x, group)", "Group"),
            ("group_neutralize(x, group)", "Group"),
            ("group_zscore(x, group)", "Group"),
        ] {
            cat.add_operator_definition(def, &r, Some(c));
        }
        p.catalog = Arc::new(cat);
        p
    }

    #[test]
    fn grammar_reaches_operators_templates_do_not_and_families_stay_diverse() {
        let spec = CampaignSpec {
            wave_size: 30,
            ..CampaignSpec::default()
        };
        let pool = pool_with_operators();
        let out = wave(
            &spec,
            &pool,
            &History::default(),
            9,
            1,
            &HashMap::new(),
            &mut |_| false,
        );
        assert!(out.len() >= 20, "{}", out.len());
        let grammar: Vec<&Proposal> = out.iter().filter(|p| source_of(&p.arm) == "grammar").collect();
        assert!(!grammar.is_empty() && out.iter().any(|p| source_of(&p.arm) == "template"));
        assert!(out.iter().all(|p| p.origin == "generator"));
        let ops: HashSet<String> = (9..13)
            .flat_map(|seed| wave(&spec, &pool, &History::default(), seed, 1, &HashMap::new(), &mut |_| false))
            .flat_map(|p| {
                pw_fx::check(&p.expression, pool.catalog.as_ref(), &CheckOptions::default())
                    .analysis
                    .unwrap()
                    .calls
                    .into_keys()
            })
            .collect();
        for op in ["ts_std_dev", "zscore", "group_zscore"] {
            assert!(ops.contains(op), "{op} never used: {ops:?}");
        }
        let mut per_family: HashMap<&str, usize> = HashMap::new();
        for p in &out {
            *per_family.entry(p.family_hash.as_str()).or_default() += 1;
        }
        assert!(
            per_family
                .values()
                .all(|n| *n <= spec.generator.max_per_family_per_wave)
        );
        // A family that has had its share of tries gets no more.
        let mut history = History::default();
        for f in per_family.keys() {
            history
                .families
                .insert(f.to_string(), spec.generator.max_per_family);
        }
        let next = wave(&spec, &pool, &history, 9, 2, &HashMap::new(), &mut |_| false);
        assert!(
            next.iter()
                .all(|p| !per_family.contains_key(p.family_hash.as_str()))
        );
    }

    #[test]
    fn mutation_changes_the_best_results_and_names_the_parent() {
        let spec = CampaignSpec {
            wave_size: 12,
            generator: crate::spec::GeneratorSpec {
                sources: crate::spec::SourceMix {
                    templates: 0.0,
                    grammar: 0.0,
                    mutation: 1.0,
                },
                ..Default::default()
            },
            ..CampaignSpec::default()
        };
        let pool = pool_with_operators();
        let history = History {
            parents: vec![
                Parent {
                    id: "good".into(),
                    expression: "rank(ts_delta(assets, 21))".into(),
                    sharpe: 1.1,
                    fitness: 0.9,
                    turnover: 0.4,
                },
                Parent {
                    id: "wrong".into(),
                    expression: "rank(ts_mean(est_eps, 63))".into(),
                    sharpe: -1.3,
                    fitness: -1.0,
                    turnover: 0.1,
                },
            ],
            families: HashMap::new(),
            burned: HashSet::new(),
            operators: HashMap::new(),
        };
        let out = wave(&spec, &pool, &history, 5, 1, &HashMap::new(), &mut |_| false);
        assert!(out.len() >= 4, "{}", out.len());
        assert!(
            out.iter()
                .all(|p| source_of(&p.arm) == "mutation" && p.parent_id.is_some())
        );
        let flipped = out
            .iter()
            .find(|p| p.arm == "m:flip")
            .expect("the wrong one flipped");
        assert_eq!(flipped.parent_id.as_deref(), Some("wrong"));
        assert_eq!(flipped.expression, "-rank(ts_mean(est_eps, 63), rate=2)");
        for p in out.iter().filter(|p| p.parent_id.as_deref() == Some("good")) {
            assert_ne!(p.arm, "m:flip");
            assert_ne!(p.expression, "rank(ts_delta(assets, 21))");
        }
        // Without results there is nothing to mutate.
        assert!(
            wave(
                &spec,
                &pool,
                &History::default(),
                5,
                1,
                &HashMap::new(),
                &mut |_| false
            )
            .is_empty()
        );
    }

    #[test]
    fn the_data_strategy_steers_field_choice() {
        let mut pool = pool_with_operators();
        for (id, value, multiplier) in [
            ("pv1", 0.1, 1.0),
            ("fnd6", 0.2, 1.0),
            ("analyst4", 3.0, 1.0),
            ("news12", 0.1, 3.0),
        ] {
            pool.datasets.insert(
                id.into(),
                PoolDataset {
                    underutilized: None,
                    id: id.into(),
                    name: None,
                    category: None,
                    coverage: None,
                    value_score: Some(value),
                    user_count: None,
                    alpha_count: None,
                    field_count: None,
                    pyramid_multiplier: Some(multiplier),
                },
            );
        }
        let share = |data: DataStrategy, fields: &[&str]| {
            let spec = CampaignSpec {
                wave_size: 40,
                structures: vec![crate::spec::StructureShare {
                    structure: Structure::SingleField,
                    share: 1.0,
                }],
                generator: crate::spec::GeneratorSpec {
                    data,
                    max_per_family_per_wave: 40,
                    ..Default::default()
                },
                ..CampaignSpec::default()
            };
            let out = wave(
                &spec,
                &pool,
                &History::default(),
                11,
                1,
                &HashMap::new(),
                &mut |_| false,
            );
            let hits = out
                .iter()
                .filter(|p| p.fields.iter().any(|f| fields.contains(&f.as_str())))
                .count();
            hits as f64 / out.len().max(1) as f64
        };
        let analyst = ["est_eps", "est_revisions"];
        assert!(share(DataStrategy::ValueScore, &analyst) > share(DataStrategy::Uniform, &analyst));
        assert!(
            share(DataStrategy::PyramidMultiplier, &["news_sentiment"])
                > share(DataStrategy::Coverage, &["news_sentiment"])
        );
    }
}
