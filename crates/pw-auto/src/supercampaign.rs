//! What a SuperAlpha campaign tries (roadmap L8): selections × combos as candidates the engine
//! queues one at a time. When the spec names none, each wave writes new ones, never one an
//! earlier SuperAlpha used: selections from the properties BRAIN lets them test (and the data
//! categories of your live alphas), combos from the alphas' own statistics. A self campaign keeps
//! every selection to your own alphas (`own && …`); a non-self one has no `own` condition.
//! Each selection is counted by BRAIN before it is simulated (no simulation spent); one picking
//! fewer alphas than the minimum is rejected without a simulation.

use std::collections::HashSet;

use pw_store::Store;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::rng::Rng;
use crate::spec::CampaignSpec;
use crate::superalpha::{MAX_EXPANSION, expand};

/// One selection × combo to try, with the bandit arm it teaches.
#[derive(Debug, Clone, PartialEq)]
pub struct SuperOption {
    pub arm: String,
    pub selection: String,
    pub combo: String,
}

/// How a SuperAlpha candidate is written (as the Workbench shows a SuperAlpha request).
pub fn candidate_text(selection: &str, combo: &str) -> String {
    format!("selection: {}\ncombo: {}", selection.trim(), combo.trim())
}

/// The selection and combo of a SuperAlpha candidate; `None` for a regular expression.
pub fn parse(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix("selection: ")?;
    let (selection, combo) = rest.split_once("\ncombo: ")?;
    Some((selection.trim().to_string(), combo.trim().to_string()))
}

/// [`parse`], forgiving how a model writes the pair: `selection:` and `combo:` in any case, with or
/// without a space, on separate lines or one, in backticks or a code fence.
pub fn parse_loose(text: &str) -> Option<(String, String)> {
    let t = text.trim().trim_matches('`').trim();
    let low = t.to_ascii_lowercase();
    let s = low.find("selection:")?;
    let c = low[s..].find("combo:")? + s;
    let selection = t[s + "selection:".len()..c]
        .trim()
        .trim_matches([';', ',', '`'])
        .trim();
    let combo = t[c + "combo:".len()..].trim().trim_matches('`').trim();
    (!selection.is_empty() && !combo.is_empty()).then(|| (selection.to_string(), combo.to_string()))
}

/// The data categories your live alphas use in the scope's region and delay, most used first.
pub fn your_categories(store: &Store, spec: &CampaignSpec) -> pw_store::Result<Vec<String>> {
    let today = (pw_store::now_ms() / 86_400_000) as i32;
    let grid = store.pyramid_grid(today)?;
    let mut cells: Vec<_> = grid
        .cells
        .into_iter()
        .filter(|c| c.region == spec.scope.region && c.delay == spec.scope.delay && c.live > 0)
        .collect();
    cells.sort_by(|a, b| b.live.cmp(&a.live).then_with(|| a.category.cmp(&b.category)));
    Ok(cells.into_iter().map(|c| c.category).take(6).collect())
}

/// How many new selections and combos one wave writes (their product is what the bandit picks from).
const FRESH_SELECTIONS: usize = 10;
const FRESH_COMBOS: usize = 4;

/// Properties a new selection may test (BRAIN's selection fields), in the order conditions are
/// written. The `author_*` ones describe other people's alphas: non-self selections only.
const ATTRIBUTES: &[&str] = &[
    "turnover",
    "self_correlation",
    "prod_correlation",
    "operator_count",
    "datafield_count",
    "dataset_count",
    "datacategory_count",
    "long_count",
    "short_count",
    "decay",
    "truncation",
    "neutralization",
    "universe",
    "classifications",
    "datacategories",
    "os_start_date",
    "color",
    "author_sharpe",
    "author_fitness",
    "author_prod_correlation",
    "author_turnover",
];

/// Where your alphas in the region really are, so a band on a number is placed where it selects
/// something: each list sorted low to high, the text lists most used first.
#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub turnover: Vec<f64>,
    pub long_count: Vec<f64>,
    pub short_count: Vec<f64>,
    pub operator_count: Vec<f64>,
    pub neutralizations: Vec<String>,
    pub universes: Vec<String>,
    pub colors: Vec<String>,
    /// Submission days (`YYYY-MM-DD`), sorted.
    pub dates: Vec<String>,
}

/// Your regular alphas' spread in the campaign's region.
pub fn profile(store: &Store, spec: &CampaignSpec) -> pw_store::Result<Profile> {
    let rows = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("REGULAR".into()),
        region: Some(spec.scope.region.clone()),
        limit: Some(5_000),
        ..pw_store::alphas::AlphaFilter::default()
    })?;
    let mut p = Profile::default();
    let count = |list: &mut Vec<String>, v: &Option<String>| {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
            list.push(v.clone());
        }
    };
    let (mut neut, mut univ, mut colors) = (Vec::new(), Vec::new(), Vec::new());
    for r in &rows {
        if let Some(is) = &r.is {
            p.turnover.extend(is.turnover);
            p.long_count.extend(is.long_count);
            p.short_count.extend(is.short_count);
        }
        if let Some(n) = r.operator_count {
            p.operator_count.push(n as f64);
        }
        count(&mut neut, &r.neutralization);
        count(&mut univ, &r.universe);
        count(&mut colors, &r.color);
        if let Some(d) = r.date_submitted.as_deref().and_then(|d| d.get(..10)) {
            p.dates.push(d.to_string());
        }
    }
    for v in [
        &mut p.turnover,
        &mut p.long_count,
        &mut p.short_count,
        &mut p.operator_count,
    ] {
        v.retain(|x| x.is_finite());
        v.sort_by(f64::total_cmp);
    }
    p.dates.sort();
    let most_used = |v: Vec<String>| {
        let mut m: std::collections::BTreeMap<String, usize> = Default::default();
        for x in v {
            *m.entry(x.to_ascii_uppercase()).or_default() += 1;
        }
        let mut out: Vec<(String, usize)> = m.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.into_iter().map(|(k, _)| k).collect::<Vec<_>>()
    };
    p.neutralizations = most_used(neut);
    p.universes = most_used(univ);
    p.colors = most_used(colors);
    Ok(p)
}

/// The value at quantile `q` of a sorted list.
fn quantile(xs: &[f64], q: f64) -> f64 {
    xs[((q.clamp(0.0, 1.0) * (xs.len() - 1) as f64).round() as usize).min(xs.len() - 1)]
}

/// A band on one number, placed where your alphas are (a plausible spread when there are too few).
fn band(rng: &mut Rng, attribute: &str, xs: &[f64], fallback: &[f64], whole: bool) -> String {
    let xs = if xs.len() >= 5 { xs } else { fallback };
    let f = |v: f64| {
        if whole {
            format!("{}", v.round() as i64)
        } else {
            format!("{v:.3}")
        }
    };
    let q1 = rng.uniform() * 0.65;
    let q2 = (q1 + 0.15 + rng.uniform() * 0.3).min(1.0);
    let (lo, hi) = (quantile(xs, q1), quantile(xs, q2));
    match rng.below(5) {
        0 => format!("{attribute} < {}", f(hi)),
        1 => format!("{attribute} > {}", f(lo)),
        _ if hi > lo => format!("{attribute} >= {} && {attribute} <= {}", f(lo), f(hi)),
        _ => format!("{attribute} <= {}", f(hi)),
    }
}

pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether a selection has the `own` condition.
pub fn mentions_own(selection: &str) -> bool {
    selection
        .split("&&")
        .any(|part| part.trim().trim_matches(|c| c == '(' || c == ')') == "own")
}

/// A selection made self (`own && …`) or non-self (no `own`); `None` when nothing is left.
pub fn with_own(selection: &str, own: bool) -> Option<String> {
    let parts: Vec<&str> = selection
        .split("&&")
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "own")
        .collect();
    match (own, parts.is_empty()) {
        (true, true) => Some("own".into()),
        (true, false) => Some(format!("own && {}", parts.join(" && "))),
        (false, true) => None,
        (false, false) => Some(parts.join(" && ")),
    }
}

/// Selections and combos earlier SuperAlphas used (any campaign, the Workbench, the lab): a new
/// wave never writes them again.
pub fn used_parts(store: &Store) -> pw_store::Result<(HashSet<String>, HashSet<String>)> {
    let mut selections = HashSet::new();
    let mut combos = HashSet::new();
    for text in store.super_texts(5_000)? {
        if let Some((s, c)) = parse(&text) {
            selections.insert(squash(&s));
            combos.insert(squash(&c));
        }
    }
    Ok((selections, combos))
}

#[derive(Debug, Clone, Copy)]
pub enum ComponentPool {
    Atom,
    PowerPool,
    Both,
}

/// Short, account-checked selection expressions for the explicit SuperAlpha lab workflow.
pub fn targeted_selections(
    own: bool,
    pool: ComponentPool,
    seed: i64,
    count: usize,
    used: &HashSet<String>,
    check: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let atom = r#"in(classifications, "ATOM")"#;
    let power = r#"in(classifications, "POWER_POOL")"#;
    let class = match pool {
        ComponentPool::Atom => atom.to_owned(),
        ComponentPool::PowerPool => power.to_owned(),
        ComponentPool::Both => format!("({atom} || {power})"),
    };
    let owner = if own { "own" } else { "!own" };
    let filters = ["", " && turnover < 0.45", " && self_correlation < 0.65", " && turnover < 0.3",
        " && prod_correlation < 0.65", " && operator_count <= 10", " && dataset_count >= 2",
        " && long_count >= 100 && short_count >= 100", " && datafield_count <= 4",
        " && self_correlation < 0.7 && prod_correlation < 0.7", " && turnover < 0.5 && dataset_count >= 2",
        " && long_count >= 40 && short_count >= 40 && turnover < 0.35"];
    let scores = ["1 - self_correlation", "(1 - self_correlation) / (1 + turnover)",
        "1 - prod_correlation", "(1 - self_correlation) * (1 - prod_correlation)",
        "(2 - self_correlation - prod_correlation) / (1 + turnover)",
        "(1 - prod_correlation) / (1 + operator_count)",
        "(1 - self_correlation) * dataset_count / (1 + datafield_count)",
        "(2 - self_correlation - prod_correlation) * (1 + dataset_count) / (1 + operator_count)"];
    let variants = filters.len() * scores.len();
    let start = seed.rem_euclid(variants as i64) as usize;
    (0..variants).filter_map(|index| {
        let i = (start + index) % variants;
        let filter = filters[i % filters.len()];
        let score = scores[(i % filters.len() + i / filters.len()) % scores.len()];
        let text = format!("({owner} && {class}{filter}) * ({score})");
        (!used.contains(&squash(&text)) && check(&text)).then_some(text)
    }).take(count).collect()
}

/// A condition on one property, with a value drawn from where your alphas are (or a sensible
/// range).
fn condition(rng: &mut Rng, attribute: &str, categories: &[String], p: &Profile) -> Option<String> {
    let pick = |rng: &mut Rng, v: &[&str]| v[rng.below(v.len())].to_string();
    let pick_of = |rng: &mut Rng, v: &[String], fallback: &[&str]| {
        if v.is_empty() {
            fallback[rng.below(fallback.len())].to_string()
        } else {
            v[rng.below(v.len().min(4))].clone()
        }
    };
    Some(match attribute {
        "turnover" => band(
            rng,
            "turnover",
            &p.turnover,
            &[0.02, 0.04, 0.06, 0.08, 0.1, 0.13, 0.17, 0.22, 0.28, 0.35],
            false,
        ),
        "long_count" => band(
            rng,
            "long_count",
            &p.long_count,
            &[40.0, 120.0, 250.0, 400.0, 600.0, 900.0, 1300.0, 1800.0, 2500.0],
            true,
        ),
        "short_count" => band(
            rng,
            "short_count",
            &p.short_count,
            &[40.0, 120.0, 250.0, 400.0, 600.0, 900.0, 1300.0, 1800.0, 2500.0],
            true,
        ),
        "datacategory_count" => format!(
            "datacategory_count {}",
            pick(rng, &["== 1", "> 1", "< 2", ">= 3"])
        ),
        "universe" => format!(
            "universe == \"{}\"",
            pick_of(rng, &p.universes, &["TOP3000", "TOP1000", "TOP500"])
        ),
        "os_start_date" => {
            if p.dates.len() >= 5 {
                let q1 = rng.uniform() * 0.6;
                let q2 = (q1 + 0.2 + rng.uniform() * 0.2).min(1.0);
                let at = |q: f64| {
                    &p.dates[((q * (p.dates.len() - 1) as f64).round() as usize).min(p.dates.len() - 1)]
                };
                format!(
                    "os_start_date >= \"{}\" && os_start_date <= \"{}\"",
                    at(q1),
                    at(q2)
                )
            } else {
                format!(
                    "os_start_date >= \"{}\"",
                    pick(rng, &["2024-01-01", "2025-01-01", "2025-07-01", "2026-01-01"])
                )
            }
        }
        "color" if !p.colors.is_empty() => format!("color == \"{}\"", pick_of(rng, &p.colors, &[])),
        "color" => "color != \"RED\"".to_string(),
        "author_sharpe" => {
            let lo = 1.2 + rng.uniform() * 1.4;
            format!("author_sharpe >= {lo:.2}")
        }
        "author_fitness" => format!("author_fitness >= {:.2}", 0.8 + rng.uniform() * 1.2),
        "author_prod_correlation" => format!("author_prod_correlation <= {:.2}", 0.3 + rng.uniform() * 0.3),
        "author_turnover" => {
            let lo = 0.05 + rng.uniform() * 0.2;
            format!(
                "author_turnover >= {lo:.3} && author_turnover <= {:.3}",
                lo + 0.08 + rng.uniform() * 0.12
            )
        }
        "self_correlation" => format!(
            "self_correlation <= {}",
            pick(rng, &["0.4", "0.5", "0.55", "0.6", "0.7"])
        ),
        "prod_correlation" => format!("prod_correlation <= {}", pick(rng, &["0.5", "0.6", "0.7"])),
        "operator_count" => band(
            rng,
            "operator_count",
            &p.operator_count,
            &[2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 13.0, 17.0],
            true,
        ),
        "datafield_count" => format!("datafield_count <= {}", pick(rng, &["1", "2", "3"])),
        "dataset_count" => format!("dataset_count <= {}", pick(rng, &["1", "2"])),
        "decay" => format!("decay <= {}", pick(rng, &["0", "2", "4", "8"])),
        "truncation" => format!("truncation <= {}", pick(rng, &["0.05", "0.08", "0.1"])),
        "neutralization" => format!(
            "neutralization == \"{}\"",
            pick_of(
                rng,
                &p.neutralizations,
                &["MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY"]
            )
        ),
        "classifications" => format!("in(classifications, \"{}\")", pick(rng, &["POWER_POOL", "ATOM"])),
        "datacategories" if !categories.is_empty() => format!(
            "in(datacategories, \"{}\")",
            categories[rng.below(categories.len())]
        ),
        _ => return None,
    })
}

/// A score that ranks the alphas a selection's filters let through, so BRAIN takes the best of
/// them rather than an arbitrary N (a filter alone gives every survivor the same weight).
fn selection_score(rng: &mut Rng) -> &'static str {
    [
        "(1 - self_correlation)",
        "(1 - prod_correlation)",
        "(1 / (1 + operator_count))",
        "(1 - self_correlation) / (1 + turnover)",
        "(1 - prod_correlation) / (1 + operator_count)",
        "(1 - self_correlation) * (1 - prod_correlation) / (1 + turnover)",
        "(1 + dataset_count) * (1 - self_correlation) / (1 + operator_count)",
        "(1 - self_correlation) * (1 - prod_correlation)",
    ][rng.below(8)]
}

/// The arm a selection teaches: the properties it tests and the kind of combo
/// (`super|turnover+decay|sharpe`), so the bandit learns which kinds pay.
fn arm_of(selection: &str, combo_kind: &str) -> String {
    let names: Vec<&str> = ATTRIBUTES
        .iter()
        .copied()
        .filter(|n| selection.contains(n))
        .collect();
    let what = if names.is_empty() {
        "own".to_string()
    } else {
        names.join("+")
    };
    format!("super|{what}|{combo_kind}")
}

/// Your best unsubmitted SuperAlphas in the region (by in-sample Sharpe), self or non-self as
/// chosen: their selections and combos are learned from by moving their numbers.
fn best_unsubmitted(
    store: &Store,
    spec: &CampaignSpec,
    own: bool,
) -> pw_store::Result<Vec<(String, String)>> {
    let rows = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("SUPER".into()),
        region: Some(spec.scope.region.clone()),
        order: pw_store::alphas::AlphaOrder::SharpeDesc,
        limit: Some(200),
        ..pw_store::alphas::AlphaFilter::default()
    })?;
    Ok(rows
        .into_iter()
        .filter(|r| r.date_submitted.is_none())
        .filter(|r| r.is.as_ref().and_then(|m| m.sharpe).is_some_and(|x| x > 0.0))
        .filter_map(|r| Some((r.selection?, r.combo?)))
        .filter(|(sel, _)| !sel.trim().is_empty() && mentions_own(sel) == own)
        .take(3)
        .collect())
}

/// `text` with every number outside quotes moved by one of the factors (whole numbers stay
/// whole, windows stay at least 1); `None` when nothing moved.
pub fn moved(text: &str, rng: &mut Rng) -> Option<String> {
    let factors = [0.8, 0.9, 1.1, 1.25];
    let mut out = String::new();
    let mut quote = false;
    let mut moved_any = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            quote = !quote;
        }
        let starts = !quote
            && c.is_ascii_digit()
            && !(i > 0
                && (chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.'));
        if !starts {
            out.push(c);
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
            j += 1;
        }
        let lit: String = chars[i..j].iter().collect();
        let f = factors[rng.below(factors.len())];
        match lit.parse::<f64>() {
            // 0 and 1 are usually structure (`1 -`, `== 1.0`), not a tuned number.
            Ok(v) if v != 0.0 && v != 1.0 && v != 0.0001 => {
                let whole = !lit.contains('.');
                let to = v * f;
                let written = if whole {
                    format!("{}", (to.round() as i64).max(1))
                } else {
                    let places = lit.split('.').nth(1).map_or(2, str::len).max(2);
                    format!("{to:.places$}")
                };
                moved_any |= written != lit;
                out.push_str(&written);
            }
            _ => out.push_str(&lit),
        }
        i = j;
    }
    moved_any.then_some(out)
}

/// Selections × combos for one wave. Selections and combos you wrote into the spec are used as
/// given (made self or non-self as chosen); otherwise new ones are written, never one an earlier
/// SuperAlpha used (by skeleton: the same fields and operators with other numbers is the same
/// idea): selections from BRAIN's selection fields, least used first, with bands placed where your
/// alphas are, each a filter times a score so BRAIN ranks what passes; a few learned from your best
/// unsubmitted SuperAlphas by moving their numbers; combos from the ingredient grammar
/// ([`crate::combos`]), each checked against the account's operators in the combo scope.
pub fn fresh_options(
    store: &Store,
    spec: &CampaignSpec,
    seed: i64,
    wave: i64,
) -> pw_store::Result<Vec<SuperOption>> {
    fresh_options_with(store, spec, seed, wave, true)
}

/// [`fresh_options`], optionally ignoring the methods you turned off — a Generate button you click
/// writes what you asked for; a campaign drafts only with the methods you left on (selections off:
/// only the ones you wrote; combos off: equal weights, `1`).
pub fn fresh_options_with(
    store: &Store,
    spec: &CampaignSpec,
    seed: i64,
    wave: i64,
    respect_toggles: bool,
) -> pw_store::Result<Vec<SuperOption>> {
    let off = if respect_toggles {
        crate::methods::disabled(store)
    } else {
        HashSet::new()
    };
    let s = &spec.superalpha;
    let own = s.own.unwrap_or(true);
    let (used_selections, used_combos) = used_parts(store)?;
    let mut rng = Rng::for_wave(seed, wave, "super-fresh");
    let catalog = store.cached_compiler_catalog(crate::catalog::compiler_catalog)?
        .filter(|c| !c.operators.is_empty());
    let compiles = |text: &str, scope: pw_fx::Scope| -> bool {
        let options = pw_fx::CheckOptions {
            scope,
            ..pw_fx::CheckOptions::default()
        };
        match &catalog {
            Some(c) => pw_fx::check(text, c.as_ref(), &options).is_simulatable(),
            None => pw_fx::check(text, &pw_fx::NoCatalog, &options).is_simulatable(),
        }
    };
    let has = |name: &str| {
        catalog
            .as_ref()
            .is_none_or(|c| c.operators.contains_key(name) && !c.withheld.contains_key(name))
    };
    let selection_skeletons: HashSet<String> = used_selections
        .iter()
        .map(|x| crate::combos::skeleton(x))
        .collect();
    let mut learned_arms: HashSet<String> = HashSet::new();
    let selections: Vec<String> = if s.selections.is_empty() && off.contains("gen.selections") {
        Vec::new()
    } else if s.selections.is_empty() {
        let categories = your_categories(store, spec)?;
        let prof = profile(store, spec)?;
        // How often each field was used: earlier selections once, this wave's four times.
        let mut usage: std::collections::HashMap<&str, usize> = Default::default();
        for sel in &used_selections {
            for a in ATTRIBUTES.iter().filter(|a| sel.contains(**a)) {
                *usage.entry(a).or_default() += 1;
            }
        }
        // Other people's records (`author_*`) describe non-self selections only.
        let fits = |a: &str| !own || !a.starts_with("author_");
        let mut out: Vec<String> = Vec::new();
        let mut skeletons = selection_skeletons.clone();
        // A few learned from your best unsubmitted SuperAlphas.
        for (sel, _) in best_unsubmitted(store, spec, own)? {
            if let Some(m) = moved(&sel, &mut rng)
                && !out.contains(&m)
                && !used_selections.contains(&squash(&m))
                && compiles(&m, pw_fx::Scope::Selection)
            {
                learned_arms.insert(m.clone());
                out.push(m);
            }
        }
        let mut tries = 0;
        while out.len() < FRESH_SELECTIONS && tries < 500 {
            tries += 1;
            let k = 1 + rng.below(3);
            let mut picked: Vec<&str> = Vec::new();
            while picked.len() < k {
                let options: Vec<&str> = ATTRIBUTES
                    .iter()
                    .copied()
                    .filter(|a| fits(a) && !picked.contains(a))
                    .collect();
                if options.is_empty() {
                    break;
                }
                let weights: Vec<f64> = options
                    .iter()
                    .map(|a| 1.0 / (1.0 + usage.get(a).copied().unwrap_or(0) as f64).powi(2))
                    .collect();
                picked.push(options[rng.weighted(&weights)]);
            }
            picked.sort_by_key(|a| ATTRIBUTES.iter().position(|x| x == a));
            let conditions: Vec<String> = picked
                .iter()
                .filter_map(|a| condition(&mut rng, a, &categories, &prof))
                .collect();
            if conditions.is_empty() {
                continue;
            }
            let Some(filter) = with_own(&conditions.join(" && "), own) else {
                continue;
            };
            let selection = format!("({filter}) * {}", selection_score(&mut rng));
            if !skeletons.insert(crate::combos::skeleton(&selection))
                || used_selections.contains(&squash(&selection))
                || !compiles(&selection, pw_fx::Scope::Selection)
            {
                continue;
            }
            for a in &picked {
                *usage.entry(a).or_default() += 4;
            }
            out.push(selection);
        }
        out
    } else {
        expand(&s.selections, &s.variables, &[], MAX_EXPANSION)
            .expressions
            .iter()
            .filter_map(|x| with_own(x, own))
            .collect()
    };
    let combos: Vec<(String, String)> = if s.combos.is_empty() && off.contains("gen.combos") {
        vec![("1".to_string(), "equal".to_string())]
    } else if s.combos.is_empty() {
        let used: Vec<String> = used_combos.iter().cloned().collect();
        let mut out = crate::combos::fresh(&mut rng, FRESH_COMBOS, &used, &has, &|c| {
            compiles(c, pw_fx::Scope::Combo)
        });
        // Reuse a successful weighting mechanism with a new risk or quality adjustment.
        // Deduplicate against the full record by structure so a new window alone never wins.
        let mut seen: HashSet<String> = used
            .iter()
            .chain(out.iter().map(|(combo, _)| combo))
            .map(|combo| crate::combos::skeleton(combo))
            .collect();
        for (_, base) in best_unsubmitted(store, spec, own)?.into_iter().take(4) {
            if !crate::combos::correlation_reducers(&base) {
                continue;
            }
            let window = [126, 252, 504][rng.below(3)];
            for (method, adjustment) in [
                (
                    "volatility",
                    format!("/ (ts_std_dev(learned_stats.returns, {window}) + 0.0001)"),
                ),
                (
                    "quality",
                    format!("* sigmoid(ts_ir(learned_stats.returns, {window}))"),
                ),
                (
                    "downside",
                    format!("/ (ts_std_dev(min(learned_stats.returns, 0), {window}) + 0.0001)"),
                ),
            ] {
                let Some(combo) = crate::judge::with_last(&base, |last| {
                    Some(format!(
                        "learned_stats = generate_stats(alpha); ({last}) {adjustment}"
                    ))
                }) else {
                    continue;
                };
                if compiles(&combo, pw_fx::Scope::Combo) && seen.insert(crate::combos::skeleton(&combo)) {
                    out.push((combo, format!("learned:{method}")));
                    break;
                }
            }
        }
        out
    } else {
        s.combos
            .iter()
            .enumerate()
            .map(|(i, c)| (c.clone(), format!("c{i}")))
            .collect()
    };
    let mut out = Vec::new();
    for selection in &selections {
        for (combo, kind) in &combos {
            out.push(SuperOption {
                arm: if learned_arms.contains(selection) {
                    format!("super|learned|{kind}")
                } else {
                    arm_of(selection, kind)
                },
                selection: selection.clone(),
                combo: combo.clone(),
            });
        }
    }
    Ok(out)
}

/// The bandit arms a SuperAlpha campaign starts with (later waves add the ones they write).
pub fn arms(store: &Store, spec: &CampaignSpec) -> pw_store::Result<Vec<String>> {
    let mut arms: Vec<String> = fresh_options(store, spec, 0, 0)?
        .into_iter()
        .map(|o| o.arm)
        .collect();
    arms.sort();
    arms.dedup();
    Ok(arms)
}

const COUNT_TTL_MS: i64 = 24 * 3_600_000;

fn count_key(spec: &CampaignSpec, selection: &str) -> String {
    let s = &spec.superalpha;
    let raw = format!(
        "{}|{}|{}|{}|{}|{}",
        spec.scope.instrument_type,
        spec.scope.region,
        spec.scope.delay,
        s.selection_limit,
        s.selection_handling,
        selection
    );
    format!(
        "super.count.{}",
        &hex::encode(Sha256::digest(raw.as_bytes()))[..16]
    )
}

/// A count BRAIN gave for this selection in the last day, if any.
pub fn cached_count(store: &Store, spec: &CampaignSpec, selection: &str) -> pw_store::Result<Option<u32>> {
    let v = store.meta(&count_key(spec, selection))?;
    Ok(v.and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
        .and_then(|v| {
            let at = v.get("at")?.as_i64()?;
            (pw_store::now_ms() - at < COUNT_TTL_MS).then(|| v.get("count")?.as_u64().map(|c| c as u32))?
        }))
}

pub fn remember_count(
    store: &Store,
    spec: &CampaignSpec,
    selection: &str,
    count: u32,
) -> pw_store::Result<()> {
    store.set_meta(
        &count_key(spec, selection),
        &json!({ "count": count, "at": pw_store::now_ms() }).to_string(),
    )
}

/// The description of a SuperAlpha candidate (the Scribe describes data fields, which a SuperAlpha
/// has none of).
pub fn describe(selection: &str, combo: &str, components: Option<u32>) -> String {
    let picks = components.map_or_else(String::new, |n| format!(" ({n} alphas when it was counted)"));
    let weight = if combo.trim() == "1" {
        "weights them equally".to_string()
    } else {
        format!("weights them by `{}`", combo.trim())
    };
    format!(
        "Idea: a SuperAlpha that combines your existing alphas, so its edge is diversification across \
         ideas already tested one by one.\nSelection: `{}` picks the components{picks}.\nCombo: it {weight}.",
        selection.trim()
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// However a model writes the pair, the selection and combo come out.
    #[test]
    fn a_pair_is_read_however_it_is_written() {
        let want = Some(("own && turnover < 0.3".to_string(), "1".to_string()));
        for t in [
            "selection: own && turnover < 0.3\ncombo: 1",
            "Selection:own && turnover < 0.3\nCombo:1",
            "selection: own && turnover < 0.3; combo: 1",
            "`selection: own && turnover < 0.3\ncombo: 1`",
        ] {
            assert_eq!(parse_loose(t), want, "{t}");
        }
        assert_eq!(parse_loose("rank(close)"), None);
        assert_eq!(parse_loose("selection: own\ncombo: "), None);
    }

    #[test]
    fn candidates_round_trip_and_arms_name_what_they_test() {
        let t = candidate_text("own && turnover < 0.3", "1");
        assert_eq!(parse(&t), Some(("own && turnover < 0.3".into(), "1".into())));
        assert_eq!(parse("rank(close)"), None);
        assert_eq!(
            arm_of("own && turnover < 0.3 && decay <= 2", "sharpe"),
            "super|turnover+decay|sharpe"
        );
        assert_eq!(arm_of("own", "c0"), "super|own|c0");
        assert!(describe("own", "1", Some(42)).contains("42 alphas"));
        assert_eq!(
            with_own("turnover < 0.3", true).as_deref(),
            Some("own && turnover < 0.3")
        );
        assert_eq!(
            with_own("own && turnover < 0.3", false).as_deref(),
            Some("turnover < 0.3")
        );
        assert_eq!(with_own("own", false), None);
        assert!(mentions_own("own && x < 1") && !mentions_own("turnover < 0.3"));
    }

    #[test]
    fn learning_moves_the_numbers_not_the_structure() {
        let mut rng = Rng::for_wave(1, 1, "t");
        let m = moved(
            "(own && turnover < 0.200 && decay == 4) * (1 - self_correlation)",
            &mut rng,
        )
        .unwrap();
        assert!(
            m.starts_with("(own && turnover < 0.") && m.contains("(1 - self_correlation)"),
            "{m}"
        );
        assert_ne!(
            m,
            "(own && turnover < 0.200 && decay == 4) * (1 - self_correlation)"
        );
        // Quoted values, names with digits and the structural 0 and 1 stay.
        let q = moved("universe == \"TOP3000\" && ts_mean2(x, 63) > 1", &mut rng).unwrap();
        assert!(
            q.contains("\"TOP3000\"") && q.contains("ts_mean2(") && q.ends_with("> 1"),
            "{q}"
        );
        assert_eq!(moved("own && x > 1", &mut rng), None);
    }

    #[test]
    fn lab_selections_stay_in_the_selected_pool_and_ownership() {
        let check = |text: &str| pw_fx::check(text, &pw_fx::NoCatalog, &pw_fx::CheckOptions {
            scope: pw_fx::Scope::Selection,
            ..Default::default()
        }).is_simulatable();
        let got = targeted_selections(false, ComponentPool::Both, 0, 40, &HashSet::new(), &check);
        assert_eq!(got.len(), 40);
        assert_eq!(got.iter().collect::<HashSet<_>>().len(), got.len());
        assert!(got.iter().all(|s| s.starts_with("(!own &&") && s.contains("ATOM") && s.contains("POWER_POOL")));
        let own = targeted_selections(true, ComponentPool::Atom, 0, 10, &HashSet::new(), &check);
        assert_eq!(own.len(), 10);
        assert!(own.iter().all(|s| s.starts_with("(own &&") && s.contains("ATOM") && !s.contains("POWER_POOL")));
    }

    #[test]
    fn each_wave_writes_new_selections_and_combos_self_or_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        let mut spec = CampaignSpec {
            kind: crate::spec::CampaignKind::SuperAlpha,
            ..CampaignSpec::default()
        };
        spec.scope.region = "USA".into();
        spec.superalpha.own = Some(true);
        let first = fresh_options(&store, &spec, 7, 1).unwrap();
        assert_eq!(first.len(), FRESH_SELECTIONS * FRESH_COMBOS);
        assert!(
            first
                .iter()
                .all(|o| o.selection.starts_with("(own && ") && o.selection.contains(") * ")),
            "filters scored"
        );
        // Every combo's weight is positive and none uses turnover.
        assert!(
            first.iter().all(|o| !o.combo.contains("turnover")
                && !o.combo.contains("= -")
                && !o.combo.contains("; -")),
            "{:?}",
            first.iter().map(|o| &o.combo).collect::<Vec<_>>()
        );
        for o in &first {
            let r = pw_fx::check(
                &o.selection,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope: pw_fx::Scope::Selection,
                    ..pw_fx::CheckOptions::default()
                },
            );
            assert!(r.is_simulatable(), "{}: {:?}", o.selection, r.diagnostics);
        }
        // Every combo compiles as a COMBO expression.
        for o in &first {
            let r = pw_fx::check(
                &o.combo,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope: pw_fx::Scope::Combo,
                    ..pw_fx::CheckOptions::default()
                },
            );
            assert!(r.is_simulatable(), "{}: {:?}", o.combo, r.diagnostics);
        }
        // Other people's records describe non-self selections only.
        assert!(first.iter().all(|o| !o.selection.contains("author_")));
        // Non-self: no `own` anywhere.
        spec.superalpha.own = Some(false);
        let other = fresh_options(&store, &spec, 7, 1).unwrap();
        assert!(!other.is_empty() && other.iter().all(|o| !mentions_own(&o.selection)));
        // Your own selections and combos are used as given (made self or not).
        spec.superalpha.own = Some(true);
        spec.superalpha.selections = vec!["color == \"GREEN\"".into()];
        spec.superalpha.combos = vec!["1".into()];
        let mine = fresh_options(&store, &spec, 7, 1).unwrap();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].selection, "own && color == \"GREEN\"");
        // Counts are kept for a day.
        assert_eq!(cached_count(&store, &spec, "own").unwrap(), None);
        remember_count(&store, &spec, "own", 40).unwrap();
        assert_eq!(cached_count(&store, &spec, "own").unwrap(), Some(40));
    }
}
