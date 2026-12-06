//! The settings advisor (roadmap Phase 7, docs/SETTINGS-ADVISOR.md): a Setup Sheet for a dataset in
//! a region and delay, with the basis of every recommendation and a "don't tune" list.
//!
//! Evidence comes in layers: hard rules (`RULE`) and documented priors (`PRIOR`) from the rulebook,
//! the field's measured properties (`DATA`: coverage per universe, update frequency from probes),
//! your own out-of-sample history (`YOURS`, shrunk toward the overall mean so thin cells don't
//! swing it), and an optional pre-registered experiment (`TESTED`): two mechanical base signals
//! under up to four neutralizations, decided by a rule fixed before the results arrive. The advisor
//! moves away from the prior only when evidence beats noise. Its trials are `advisor` trials.

use std::collections::BTreeMap;

use pw_brain::{Settings, SimulationKind};
use pw_fx::Catalog;
use pw_rulebook::{Context, Override, Rulebook, StaleRule};
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use pw_store::intel::DatasetPage;
use pw_store::ledger::{Origin, TrialKind};
use pw_store::rules::RuleEdit;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::probes;
use crate::race::{
    Duplicate, ManualRequest, Queued, RaceError, Result, TrialLink, find_duplicate, queue_linked,
    request_identity, settings_for,
};
use crate::robust::universe_size;

// ── The rulebook in force ────────────────────────────────────────────────────────────────────────

/// The shipped rulebook with your edits applied. An edit that no longer applies (its entry was
/// removed in a newer version) is left out and reported.
pub fn rulebook(store: &Store) -> Result<(Rulebook, Vec<RuleEdit>, Vec<String>)> {
    let mut book = Rulebook::default_book();
    let edits = store.rule_overrides()?;
    let mut skipped = Vec::new();
    for e in &edits {
        let o = Override {
            id: e.rule_id.clone(),
            value: e.value.clone(),
        };
        if let Err(err) = book.apply(std::slice::from_ref(&o)) {
            skipped.push(format!("{}: {err}", e.rule_id));
        }
    }
    Ok((book, edits, skipped))
}

/// A rulebook entry BRAIN contradicts, where and how often.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleView {
    #[serde(flatten)]
    pub rule: StaleRule,
    pub region: String,
    pub delay: u8,
    pub alphas: u32,
    pub latest: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulebookView {
    pub book: Rulebook,
    /// Your edits in force.
    pub edits: Vec<RuleEdit>,
    /// Edits that no longer apply.
    pub skipped: Vec<String>,
    /// Entries BRAIN's own checks contradict for your account.
    pub stale: Vec<StaleView>,
}

pub fn rulebook_view(store: &Store, consultant: bool) -> Result<RulebookView> {
    let (book, edits, skipped) = rulebook(store)?;
    let mut stale = Vec::new();
    for o in store.observed_limits()? {
        let ctx = Context {
            region: o.region.clone(),
            delay: o.delay,
            consultant,
        };
        if let Some(rule) = book.stale(&ctx, &o.check, o.limit)
            && !stale
                .iter()
                .any(|s: &StaleView| s.rule.id == rule.id && s.region == o.region && s.delay == o.delay)
        {
            stale.push(StaleView {
                rule,
                region: o.region,
                delay: o.delay,
                alphas: o.alphas,
                latest: o.latest,
            });
        }
    }
    Ok(RulebookView {
        book,
        edits,
        skipped,
        stale,
    })
}

/// Edits one entry (a threshold id, `setting:NAME` or `prior:CATEGORY`); `null` resets it.
pub fn edit_rule(store: &Store, id: &str, value: &Value, reason: &str) -> Result<RuleEdit> {
    if !value.is_null() {
        let (mut book, _, _) = rulebook(store)?;
        book.apply(&[Override {
            id: id.into(),
            value: value.clone(),
        }])
        .map_err(|e| RaceError::Invalid(e.to_string()))?;
    }
    Ok(store.add_rule_edit(id, value, reason)?)
}

// ── The Setup Sheet ──────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Basis {
    Rule,
    Prior,
    Data,
    Yours,
    Tested,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetRow {
    /// The setting's name in BRAIN's settings (`neutralization`, `universe`, …) or a code habit
    /// (`backfill`, `windows`).
    pub setting: String,
    pub label: &'static str,
    /// What it says, for reading.
    pub value: String,
    /// What to put in the settings form, when it is a setting.
    pub apply: Option<Value>,
    pub basis: Vec<Basis>,
    pub reason: String,
    /// `high` (rules, data and a test agree), `medium` (two agree) or `low` (a prior alone).
    pub confidence: &'static str,
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupSheet {
    pub dataset: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub scope: String,
    pub rows: Vec<SheetRow>,
    /// Settings where the evidence says the choice does not matter: searching them only adds trials.
    pub dont_tune: Vec<String>,
    /// Hard rules that apply here.
    pub rules: Vec<String>,
    pub notes: Vec<String>,
    /// What your own out-of-sample history says.
    pub yours: Vec<String>,
    pub experiment: Option<Experiment>,
    /// The representative field's update frequency, when measured.
    pub frequency: Option<String>,
}

/// Categories whose signals trade fast (turnover control matters, liquid universes help).
const FAST: [&str; 5] = ["pv", "news", "socialmedia", "sentiment", "option"];

fn norm(c: &str) -> String {
    c.to_ascii_lowercase().replace(['-', '_', ' '], "")
}

fn confidence(basis: &[Basis]) -> &'static str {
    let strong = basis
        .iter()
        .filter(|b| matches!(b, Basis::Rule | Basis::Data | Basis::Yours | Basis::Tested))
        .count();
    if strong >= 2 || basis.contains(&Basis::Rule) {
        "high"
    } else if strong == 1 {
        "medium"
    } else {
        "low"
    }
}

/// Backfill days and change window for a frequency class (docs/SETTINGS-ADVISOR.md).
fn backfill_window(frequency: Option<&str>) -> (u32, u32) {
    match frequency {
        Some("daily") => (5, 21),
        Some("weekly" | "daily or weekly") => (15, 42),
        Some("monthly") => (44, 126),
        Some("quarterly") => (90, 252),
        Some("rare") => (126, 252),
        _ => (22, 63),
    }
}

/// A category's usual frequency when nothing is measured.
fn assumed_frequency(category: Option<&str>) -> Option<&'static str> {
    match category.map(norm).as_deref() {
        Some("fundamental") => Some("quarterly"),
        Some("analyst" | "earnings" | "shortinterest" | "institutions") => Some("monthly"),
        Some("pv" | "option") => Some("daily"),
        Some("news" | "socialmedia" | "sentiment" | "insiders") => Some("daily or weekly"),
        _ => None,
    }
}

/// The field the experiment and the frequency read stand on: the best-covered measurable field.
fn representative(page: &DatasetPage, scope: &ScopeKey) -> Option<(String, String)> {
    let label = scope.label();
    page.fields
        .iter()
        .filter(|f| !f.kind.eq_ignore_ascii_case("GROUP"))
        .filter(|f| f.coverage.contains_key(&label))
        .max_by(|a, b| {
            a.coverage[&label]
                .total_cmp(&b.coverage[&label])
                .then(a.alpha_count.unwrap_or(0).cmp(&b.alpha_count.unwrap_or(0)))
        })
        .map(|f| (f.id.clone(), f.kind.clone()))
}

/// Shrunk retention and alpha count per neutralization, your overall retention, and how many
/// alphas the cells were built from.
type Retention = (BTreeMap<String, (f64, usize)>, Option<f64>, usize);

/// Shrunk out-of-sample retention per neutralization for a category (empirical Bayes toward your
/// overall retention, with the weight of five alphas).
fn your_retention(store: &Store, category: &str, region: &str) -> Result<Retention> {
    let all = store.os_history()?;
    let r = |is: f64, os: f64| (os / is).clamp(-2.0, 2.0);
    let usable: Vec<_> = all.iter().filter(|a| a.is_sharpe.abs() > 1e-6).collect();
    if usable.is_empty() {
        return Ok((BTreeMap::new(), None, 0));
    }
    let overall = usable.iter().map(|a| r(a.is_sharpe, a.os_sharpe)).sum::<f64>() / usable.len() as f64;
    let in_cat: Vec<_> = usable
        .iter()
        .filter(|a| a.categories.iter().any(|c| norm(c) == norm(category)))
        .collect();
    let same_region: Vec<_> = in_cat.iter().filter(|a| a.region == region).collect();
    let pool: Vec<_> = if same_region.len() >= 3 {
        same_region.into_iter().copied().collect()
    } else {
        in_cat
    };
    let mut cells: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for a in &pool {
        if let Some(n) = &a.neutralization {
            cells
                .entry(n.clone())
                .or_default()
                .push(r(a.is_sharpe, a.os_sharpe));
        }
    }
    const K: f64 = 5.0;
    let shrunk = cells
        .into_iter()
        .map(|(n, v)| {
            let m = v.iter().sum::<f64>() / v.len() as f64;
            (
                n,
                ((v.len() as f64 * m + K * overall) / (v.len() as f64 + K), v.len()),
            )
        })
        .collect();
    Ok((shrunk, Some(overall), pool.len()))
}

/// The Setup Sheet for a dataset in a scope: L0–L3 always, L4 when its experiment has run.
pub fn setup_sheet(
    store: &Store,
    catalog: &dyn Catalog,
    dataset: &str,
    scope: &ScopeKey,
) -> Result<SetupSheet> {
    let page = store.dataset_page(dataset)?;
    let (book, _, _) = rulebook(store)?;
    let region = scope.region.as_str();
    let category = page.category.clone();
    let cat = category.as_deref().map(norm).unwrap_or_default();
    let schema = store.settings_schema()?;
    let it = scope.instrument_type.as_str();
    let offered_neutral: Vec<String> = schema
        .as_ref()
        .map(|s| s.neutralizations(it, region, scope.delay))
        .unwrap_or_default();
    let offered_universes: Vec<String> = schema
        .as_ref()
        .map(|s| s.universes(it, region, scope.delay))
        .unwrap_or_default();
    let mut rows = Vec::new();
    let mut dont_tune = Vec::new();
    let mut yours = Vec::new();
    // Your record in this market (submitted alphas): what did best, each with its n.
    if let Ok(r) = crate::record::record(
        store,
        &crate::record::RecordRequest {
            region: Some(scope.region.clone()),
            delay: Some(scope.delay),
            universe: Some(scope.universe.clone()),
            ..crate::record::RecordRequest::default()
        },
    ) && let Some(m) = r.markets.first()
    {
        let top = |list: &[crate::record::Stat]| {
            list.iter()
                .find(|x| x.n >= 3)
                .map(|x| format!("{} (score {:.2}, {} alphas)", x.value, x.score, x.n))
        };
        let parts: Vec<String> = [
            ("neutralization", top(&m.neutralization)),
            ("decay", top(&m.decay)),
            ("truncation", top(&m.truncation)),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k} {v}")))
        .collect();
        if !parts.is_empty() {
            yours.push(format!(
                "Your record in {} ({} submitted alphas): best {}.",
                m.market,
                m.alphas,
                parts.join("; ")
            ));
        }
    }

    // DATA: the representative field's frequency, from probes when measured.
    let rep = representative(&page, scope);
    let mut frequency: Option<String> = None;
    let mut measured = false;
    if let Some((field, _)) = &rep
        && let Ok(d) = probes::dossier(store, catalog, field, scope)
        && d.frequency.is_some()
    {
        frequency = d.frequency.clone();
        measured = true;
    }
    if frequency.is_none() {
        frequency = assumed_frequency(category.as_deref()).map(String::from);
    }

    // Universe: the largest liquid universe with at least 70% coverage.
    {
        let coverage: BTreeMap<String, f64> = page
            .scopes
            .iter()
            .filter(|s| s.region == region && s.delay == scope.delay)
            .filter_map(|s| s.coverage.map(|c| (s.universe.clone(), c)))
            .collect();
        let mut candidates: Vec<(f64, String)> = offered_universes
            .iter()
            .filter_map(|u| universe_size(u).map(|n| (n, u.clone())))
            .collect();
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let fast = FAST.contains(&cat.as_str());
        let pick = candidates
            .iter()
            .find(|(_, u)| coverage.get(u).is_none_or(|c| *c >= 0.7))
            .map(|(_, u)| u.clone())
            .or_else(|| offered_universes.first().cloned())
            .unwrap_or_else(|| scope.universe.clone());
        let verify = candidates
            .iter()
            .map(|(_, u)| u)
            .find(|u| universe_size(u) < universe_size(&pick) && universe_size(u).is_some_and(|n| n >= 500.0))
            .cloned();
        let has_data = coverage.contains_key(&pick);
        let mut basis = vec![Basis::Prior];
        if has_data {
            basis.push(Basis::Data);
        }
        let mut reason = match coverage.get(&pick) {
            Some(c) => format!(
                "Coverage is {:.0}% in {pick}, the largest universe offered with at least 70%.",
                c * 100.0
            ),
            None => format!(
                "{pick} is the largest universe offered here; fetch the dataset's fields there to see its coverage."
            ),
        };
        if fast {
            reason
                .push_str(" Fast signals trade a lot: a liquid universe keeps costs and turnover in check.");
        }
        rows.push(SheetRow {
            setting: "universe".into(),
            label: "Universe",
            value: match &verify {
                Some(v) => format!("{pick} (verify on {v})"),
                None => pick.clone(),
            },
            apply: Some(json!(pick)),
            confidence: confidence(&basis),
            basis,
            reason,
            alternatives: candidates
                .iter()
                .map(|(_, u)| u.clone())
                .filter(|u| *u != pick)
                .collect(),
        });
    }

    // Neutralization: the category prior, your history, and the experiment.
    let prior = category.as_deref().and_then(|c| book.prior_for(c));
    let prior_list: Vec<String> = prior
        .map(|p| {
            p.neutralization
                .iter()
                .filter(|n| offered_neutral.is_empty() || offered_neutral.contains(n))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let multi =
        matches!(region, "EUR" | "ASI" | "GLB" | "AMR") && offered_neutral.iter().any(|n| n == "COUNTRY");
    let mut neutral = if multi {
        "COUNTRY".to_string()
    } else {
        prior_list
            .first()
            .cloned()
            .or_else(|| offered_neutral.iter().find(|n| *n != "NONE").cloned())
            .unwrap_or_else(|| "INDUSTRY".into())
    };
    let mut basis = vec![Basis::Prior];
    let mut reason = match (prior, multi) {
        (_, true) => "Multi-country region: neutralize by country, then group_cartesian_product(country, industry) in code.".to_string(),
        (Some(p), false) => p.reason.clone(),
        (None, false) => "No documented prior for this category; the experiment below can decide.".into(),
    };
    if let Some(c) = category.as_deref() {
        let (cells, overall, n) = your_retention(store, c, region)?;
        if let Some(o) = overall {
            let current = cells.get(&neutral).copied();
            let best = cells
                .iter()
                .filter(|(_, (_, k))| *k >= 3)
                .max_by(|a, b| a.1.0.total_cmp(&b.1.0))
                .map(|(k, v)| (k.clone(), *v));
            for (k, (r, cnt)) in &cells {
                yours.push(format!(
                    "{k}: {cnt} alpha(s), out-of-sample keeps {:.0}% of in-sample Sharpe (shrunk)",
                    r * 100.0
                ));
            }
            if n == 0 {
                yours.push(format!(
                    "No alpha of yours in {c} has out-of-sample data yet (overall you keep {:.0}%).",
                    o * 100.0
                ));
            }
            match (best, current) {
                (Some((b, (rb, kb))), cur)
                    if b != neutral && rb - cur.map_or(o, |c| c.0) >= 0.1 && !multi =>
                {
                    reason = format!(
                        "Your {c} alphas under {b} kept {:.0}% out of sample ({kb} alphas), clearly more than under {neutral}.",
                        rb * 100.0
                    );
                    neutral = b;
                    basis = vec![Basis::Yours];
                }
                (_, Some((rc, kc))) if kc >= 3 => {
                    basis.push(Basis::Yours);
                    reason.push_str(&format!(
                        " Your history agrees: {kc} alphas under {neutral} kept {:.0}%.",
                        rc * 100.0
                    ));
                }
                _ => {}
            }
        }
    }
    let experiment = match &rep {
        Some((field, kind)) => Some(experiment(
            store,
            catalog,
            field,
            kind,
            scope,
            &prior_list,
            &offered_neutral,
            frequency.as_deref(),
        )?),
        None => None,
    };
    if let Some(e) = &experiment
        && let Some(d) = &e.decision
    {
        if d.moved && !multi {
            neutral = d.choice.clone();
            basis = vec![Basis::Tested];
            reason = d.reason.clone();
        } else if d.choice == neutral {
            basis.push(Basis::Tested);
            reason.push_str(&format!(" Tested: {}", d.reason));
            if !d.moved {
                dont_tune.push("neutralization (the tested rungs do not differ beyond noise)".into());
            }
        }
    }
    rows.push(SheetRow {
        setting: "neutralization".into(),
        label: "Neutralization",
        value: neutral.clone(),
        apply: Some(json!(neutral)),
        confidence: confidence(&basis),
        basis,
        reason,
        alternatives: prior_list.iter().filter(|n| **n != neutral).cloned().collect(),
    });

    // Decay and truncation: priors, never tuned per dataset.
    let fast = FAST.contains(&cat.as_str());
    rows.push(SheetRow {
        setting: "decay".into(),
        label: "Decay",
        value: if fast { "2–8".into() } else { "0–2".into() },
        apply: Some(json!(if fast { 4 } else { 0 })),
        basis: vec![Basis::Prior],
        confidence: "low",
        reason: if fast {
            "Fast data trades a lot; a small decay smooths turnover. Raise it only if turnover is too high."
                .into()
        } else {
            "Slow data barely trades; decay adds lag for no gain.".into()
        },
        alternatives: Vec::new(),
    });
    dont_tune.push("decay (set it for turnover, not for Sharpe)".into());
    if let Some(t) = book.setting("truncation") {
        rows.push(SheetRow {
            setting: "truncation".into(),
            label: "Truncation",
            value: t.value.to_string(),
            apply: Some(t.value.clone()),
            basis: vec![Basis::Prior],
            confidence: "low",
            reason: t.reason.clone(),
            alternatives: Vec::new(),
        });
        dont_tune.push(format!(
            "truncation (anything in {}–{} is fine)",
            t.low.map_or("?".into(), |x| x.to_string()),
            t.high.map_or("?".into(), |x| x.to_string())
        ));
    }

    // Backfill and windows: the data's update frequency.
    {
        let (b, w) = backfill_window(frequency.as_deref());
        let basis = if measured {
            vec![Basis::Data]
        } else {
            vec![Basis::Prior]
        };
        let freq = frequency.clone().unwrap_or_else(|| "unknown".into());
        rows.push(SheetRow {
            setting: "backfill".into(),
            label: "Backfill",
            value: format!("ts_backfill(x, {b})"),
            apply: None,
            confidence: if measured { "medium" } else { "low" },
            reason: if measured {
                format!("The field updates {freq}: backfill about as long as a value stays current.")
            } else {
                format!(
                    "Assumed {freq} for {} data; a quick dossier (2 simulations) measures it.",
                    category.as_deref().unwrap_or("this")
                )
            },
            basis: basis.clone(),
            alternatives: Vec::new(),
        });
        rows.push(SheetRow {
            setting: "windows".into(),
            label: "Change windows",
            value: format!("{w} or longer"),
            apply: None,
            confidence: if measured { "medium" } else { "low" },
            reason: format!("Windows shorter than the update interval mostly measure a value that has not changed ({freq})."),
            basis,
            alternatives: Vec::new(),
        });
    }

    for (setting, label) in [
        ("nanHandling", "NaN handling"),
        ("pasteurization", "Pasteurization"),
        ("unitHandling", "Unit handling"),
    ] {
        if let Some(p) = book.setting(setting) {
            let v = p
                .value
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| p.value.to_string());
            rows.push(SheetRow {
                setting: setting.into(),
                label,
                value: v,
                apply: Some(p.value.clone()),
                basis: vec![Basis::Prior],
                confidence: "low",
                reason: p.reason.clone(),
                alternatives: Vec::new(),
            });
        }
    }

    let mut rules = Vec::new();
    for r in book.rules_for(region) {
        if r.setting == "code"
            && r.id == "vector.reducer"
            && !page.fields.iter().any(|f| f.kind.eq_ignore_ascii_case("VECTOR"))
        {
            continue;
        }
        if r.id == "fast_d1.twin" && !page.fields.iter().any(|f| f.id.contains("_fast_d1")) {
            continue;
        }
        if let Some(req) = &r.require {
            rows.push(SheetRow {
                setting: r.setting.clone(),
                label: match r.setting.as_str() {
                    "maxTrade" => "Max Trade",
                    "delay" => "Delay",
                    _ => "Rule",
                },
                value: req.as_str().map(String::from).unwrap_or_else(|| req.to_string()),
                apply: Some(req.clone()),
                basis: vec![Basis::Rule],
                confidence: "high",
                reason: r.text.clone(),
                alternatives: Vec::new(),
            });
        }
        rules.push(format!("{} ({})", r.text, r.source));
    }
    let notes = book
        .notes_for(region)
        .into_iter()
        .map(|n| n.text.clone())
        .collect();
    Ok(SetupSheet {
        dataset: page.id.clone(),
        name: page.name.clone(),
        category,
        scope: scope.label(),
        rows,
        dont_tune,
        rules,
        notes,
        yours,
        experiment,
        frequency,
    })
}

// ── L4: the pre-registered experiment ────────────────────────────────────────────────────────────

/// One cell of the design: a base signal under one neutralization.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cell {
    pub signal: &'static str,
    pub neutralization: String,
    pub expression: String,
    pub request_hash: String,
    pub state: Option<String>,
    pub alpha_id: Option<String>,
    pub sharpe: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub choice: String,
    /// Whether the evidence moved the choice away from the prior.
    pub moved: bool,
    pub reason: String,
    /// The standard error used for "beats noise", and how it was obtained.
    pub standard_error: f64,
    pub error_basis: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Experiment {
    pub field: String,
    pub universe: String,
    /// The rule, written before any result: maximin across the two signals; leave the prior only
    /// when the winner beats it by more than one standard error on both.
    pub rule: String,
    pub neutralizations: Vec<String>,
    pub prior: Option<String>,
    pub cells: Vec<Cell>,
    /// Simulations still needed.
    pub cost: u32,
    pub decision: Option<Decision>,
}

const SIGNALS: [&str; 2] = ["level", "change"];

fn signal_expression(signal: &str, x: &str, b: u32, w: u32) -> String {
    match signal {
        "level" => format!("rank(ts_backfill({x}, {b}))"),
        _ => format!("ts_zscore(ts_backfill({x}, {b}), {w})"),
    }
}

fn experiment_settings(store: &Store, scope: &ScopeKey, neutralization: &str) -> Result<Settings> {
    let mut o = Map::new();
    o.insert("neutralization".into(), json!(neutralization));
    o.insert("decay".into(), json!(0));
    settings_for(
        store,
        Some(&scope.instrument_type),
        Some(&scope.region),
        Some(scope.delay),
        Some(&scope.universe),
        &o,
    )
}

#[allow(clippy::too_many_arguments)]
fn experiment(
    store: &Store,
    catalog: &dyn Catalog,
    field: &str,
    kind: &str,
    scope: &ScopeKey,
    prior: &[String],
    offered: &[String],
    frequency: Option<&str>,
) -> Result<Experiment> {
    let x = if kind.eq_ignore_ascii_case("VECTOR") {
        // The account's own reducer (`vec_avg` where it lists it).
        match pw_fx::catalog::vector_reducer(catalog, crate::generator::DEFAULT_VECTOR_REDUCER) {
            Some(r) => format!("{r}({field})"),
            None => field.to_string(),
        }
    } else {
        field.to_string()
    };
    let (b, w) = backfill_window(frequency);
    // At most four rungs: the prior's, then the rest of the ladder the account offers.
    let mut rungs: Vec<String> = prior.to_vec();
    for n in ["MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY"] {
        if rungs.len() >= 4 {
            break;
        }
        if !rungs.iter().any(|r| r == n) && (offered.is_empty() || offered.iter().any(|o| o == n)) {
            rungs.push(n.to_string());
        }
    }
    let mut cells = Vec::new();
    for n in &rungs {
        let settings = experiment_settings(store, scope, n)?;
        for s in SIGNALS {
            let expression = signal_expression(s, &x, b, w);
            let req = ManualRequest {
                expression: expression.clone(),
                settings: settings.clone(),
                label: None,
                hypothesis_id: None,
                kind: SimulationKind::Regular,
                selection: None,
                combo: None,
            };
            let Some((canonical, request_hash)) = request_identity(&req, catalog) else {
                continue;
            };
            let (state, alpha) = match find_duplicate(store, &canonical, &request_hash, &settings)? {
                Some(Duplicate::Trial { state, alpha_id, .. }) => (Some(state), alpha_id),
                Some(Duplicate::Mirrored { alpha_id }) => (Some("done".to_string()), Some(alpha_id)),
                None => (None, None),
            };
            let sharpe = match &alpha {
                Some(a) => store.alpha_metric(a, "is")?.and_then(|m| m.sharpe),
                None => None,
            };
            cells.push(Cell {
                signal: s,
                neutralization: n.clone(),
                expression,
                request_hash,
                state,
                alpha_id: alpha,
                sharpe,
            });
        }
    }
    let cost = cells.iter().filter(|c| c.state.is_none()).count() as u32;
    let decision = decide(store, &cells, rungs.first())?;
    Ok(Experiment {
        field: field.into(),
        universe: scope.universe.clone(),
        rule: "Score each neutralization by its weaker signal (|Sharpe|; the sign is a degree of freedom too). Leave the prior only if the winner beats it by more than one standard error on both signals.".into(),
        neutralizations: rungs.clone(),
        prior: rungs.first().cloned(),
        cells,
        cost,
        decision,
    })
}

/// The decision rule, fixed before the results: maximin over the two signals, and a move away from
/// the prior only when the winner beats it by more than one standard error on both signals.
fn decide(store: &Store, cells: &[Cell], prior: Option<&String>) -> Result<Option<Decision>> {
    let sharpe = |n: &str, s: &str| {
        cells
            .iter()
            .find(|c| c.neutralization == n && c.signal == s)
            .and_then(|c| c.sharpe)
    };
    let rungs: Vec<String> = {
        let mut v: Vec<String> = cells.iter().map(|c| c.neutralization.clone()).collect();
        v.dedup();
        v
    };
    // Every cell must have a result before deciding.
    if cells.is_empty() || cells.iter().any(|c| c.sharpe.is_none()) {
        return Ok(None);
    }
    let score = |n: &str| {
        SIGNALS
            .iter()
            .filter_map(|s| sharpe(n, s))
            .map(f64::abs)
            .fold(f64::INFINITY, f64::min)
    };
    let Some(best) = rungs.iter().max_by(|a, b| score(a).total_cmp(&score(b))).cloned() else {
        return Ok(None);
    };
    let Some(prior) = prior.cloned() else {
        return Ok(Some(Decision {
            choice: best.clone(),
            moved: true,
            reason: format!(
                "No prior for this category: {best} scored best ({:.2} on its weaker signal).",
                score(&best)
            ),
            standard_error: 0.0,
            error_basis: "no prior to beat".into(),
        }));
    };
    // The standard error of the difference: paired daily PnL when both are synced, otherwise five
    // years of daily data with a correlation of 0.8 between rungs assumed.
    let mut se = (2.0 * (1.0 - 0.8) / 5.0_f64).sqrt();
    let mut basis = "assumed: five years of daily PnL, correlation 0.8 between rungs".to_string();
    let pnl = |n: &str, s: &str| -> Result<Option<Vec<f64>>> {
        match cells
            .iter()
            .find(|c| c.neutralization == n && c.signal == s)
            .and_then(|c| c.alpha_id.as_deref())
        {
            Some(a) => Ok(store.series(a, pw_sync::pnl::PNL)?.map(|x| x.values)),
            None => Ok(None),
        }
    };
    let mut paired = Vec::new();
    for s in SIGNALS {
        if let (Some(a), Some(b)) = (pnl(&best, s)?, pnl(&prior, s)?) {
            let n = a.len().min(b.len());
            if let Some(d) = pw_quant::compare_sharpes(&a[a.len() - n..], &b[b.len() - n..]) {
                paired.push(d.standard_error * 252f64.sqrt());
            }
        }
    }
    if paired.len() == SIGNALS.len() {
        se = paired.iter().copied().fold(0.0, f64::max);
        basis = "paired daily PnL (Jobson–Korkie with Memmel's correction)".into();
    }
    let beats = best != prior
        && SIGNALS.iter().all(|s| {
            sharpe(&best, s).map(f64::abs).unwrap_or(0.0) - sharpe(&prior, s).map(f64::abs).unwrap_or(0.0)
                > se
        });
    Ok(Some(if beats {
        Decision {
            choice: best.clone(),
            moved: true,
            reason: format!(
                "{best} beat the prior {prior} by more than one standard error ({se:.2}) on both base signals ({:.2} against {:.2} on the weaker).",
                score(&best),
                score(&prior)
            ),
            standard_error: se,
            error_basis: basis,
        }
    } else {
        Decision {
            choice: prior.clone(),
            moved: false,
            reason: if best == prior {
                format!(
                    "{prior}, the prior, also scored best ({:.2} on its weaker signal).",
                    score(&prior)
                )
            } else {
                format!(
                    "{best} scored {:.2} against {:.2} for {prior}, within one standard error ({se:.2}) on at least one signal: keep the prior.",
                    score(&best),
                    score(&prior)
                )
            },
            standard_error: se,
            error_basis: basis,
        }
    }))
}

/// Queues the cells of the experiment that have no result yet, as `advisor` trials.
pub fn run_experiment(
    store: &Store,
    catalog: &dyn Catalog,
    dataset: &str,
    scope: &ScopeKey,
) -> Result<Vec<Queued>> {
    let sheet = setup_sheet(store, catalog, dataset, scope)?;
    let Some(e) = sheet.experiment else {
        return Err(RaceError::Invalid(format!(
            "{dataset} has no measurable field in {}; fetch its fields there first",
            scope.label()
        )));
    };
    let mut requests = Vec::new();
    for c in e.cells.iter().filter(|c| c.state.is_none()) {
        let settings = experiment_settings(store, scope, &c.neutralization)?;
        let req = ManualRequest {
            expression: c.expression.clone(),
            settings,
            label: Some(format!(
                "advisor · {dataset} · {} · {}",
                c.signal, c.neutralization
            )),
            hypothesis_id: None,
            kind: SimulationKind::Regular,
            selection: None,
            combo: None,
        };
        requests.push((
            req,
            TrialLink {
                kind: TrialKind::Advisor,
                origin: Origin::Advisor,
                parent_trial_id: None,
                capsule: json!({ "advisorFor": dataset, "scope": scope.label(), "signal": c.signal, "neutralization": c.neutralization }),
            },
        ));
    }
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let linked: Vec<(&ManualRequest, TrialLink)> = requests.iter().map(|(r, l)| (r, l.clone())).collect();
    queue_linked(store, catalog, &linked, false)
}

// ── Evaluation (7.6) ─────────────────────────────────────────────────────────────────────────────

/// Retrospective check: your alphas whose neutralization matches the documented prior for their
/// data, against those that don't, by how much Sharpe they kept out of sample.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdvisorReport {
    pub matching: usize,
    pub other: usize,
    pub matching_retention: Option<f64>,
    pub other_retention: Option<f64>,
    pub note: String,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    Some(if v.len().is_multiple_of(2) {
        (v[m - 1] + v[m]) / 2.0
    } else {
        v[m]
    })
}

pub fn advisor_report(store: &Store) -> Result<AdvisorReport> {
    let (book, _, _) = rulebook(store)?;
    let mut matching = Vec::new();
    let mut other = Vec::new();
    for a in store.os_history()? {
        if a.is_sharpe.abs() < 1e-6 {
            continue;
        }
        let Some(n) = &a.neutralization else { continue };
        let Some(prior) = a.categories.iter().find_map(|c| book.prior_for(c)) else {
            continue;
        };
        let r = (a.os_sharpe / a.is_sharpe).clamp(-2.0, 2.0);
        if prior.neutralization.iter().any(|p| p == n) {
            matching.push(r);
        } else {
            other.push(r);
        }
    }
    let (m, o) = (matching.len(), other.len());
    let note = if m + o < 10 {
        format!(
            "{} alpha(s) with out-of-sample data so far; the comparison means little below 10.",
            m + o
        )
    } else {
        "Median share of in-sample Sharpe kept out of sample.".into()
    };
    Ok(AdvisorReport {
        matching: m,
        other: o,
        matching_retention: median(matching),
        other_retention: median(other),
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_drives_backfill_and_windows() {
        assert_eq!(backfill_window(Some("quarterly")), (90, 252));
        assert_eq!(backfill_window(None), (22, 63));
        assert_eq!(assumed_frequency(Some("Fundamental")), Some("quarterly"));
        assert_eq!(
            signal_expression("change", "x", 5, 21),
            "ts_zscore(ts_backfill(x, 5), 21)"
        );
        assert_eq!(confidence(&[Basis::Prior]), "low");
        assert_eq!(confidence(&[Basis::Prior, Basis::Data]), "medium");
        assert_eq!(confidence(&[Basis::Data, Basis::Tested]), "high");
        assert_eq!(median(vec![3.0, 1.0, 2.0]), Some(2.0));
    }
}
