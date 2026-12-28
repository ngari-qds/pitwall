//! The Operator Ladder: fields through every operator the account has (rung 0), judged, and the
//! best wrapped in later rungs until a target is reached, the budget is
//! spent, or a rung improves nothing.
//!
//! Each operator is written as its usage rule says ([`crate::oprules`]): every form of it, with the
//! input in place, partner series for operators of two or three inputs, the grouping for group
//! operators, a window that suits the data's cadence, and the settings each form means (so
//! `quantile` runs with each driver, `one_side` on each side). An operator without a rule is built
//! from BRAIN's own signature. Forms that do not suit the data (a log of a change, a 5-day change
//! of a quarterly figure, a vector operator on a plain field) are listed with the reason instead of
//! being simulated. A rung lists every operator's first form before any second one, so a budget
//! that ends mid-rung still covers every operator.
//!
//! Results are judged by fitness first, then Sharpe (both predict out-of-sample Sharpe), and only
//! when they can be trusted ([`crate::judge::unreliable`]). In a campaign every rung's trials belong
//! to one campaign, so the deflated Sharpe counts the whole ladder.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use pw_brain::{SimulationKind, Stats, fingerprint};
use pw_fx::catalog::{OperatorInfo, Scope};
use pw_fx::{CheckOptions, MemoryCatalog};
use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::campaigns::{Candidate, Stage};
use serde::{Deserialize, Serialize};

use crate::generator::{Pool, Proposal};
use crate::profiles::Cadence;

/// Which operators a rung uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OperatorChoice {
    /// Every single-input operator the account may use.
    #[default]
    All,
    /// Your best: ranked by the average fitness of your alphas that use them (at least 20 alphas).
    Best,
    /// Your usual: the outer and next-inner operators your submitted alphas use most, nested.
    Usual,
    /// The ones no alpha you submitted this quarter uses (Genius counts distinct operators).
    Unused,
}

/// What a ladder runs with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LadderSpec {
    pub baseline: bool,
    pub operators: OperatorChoice,
    /// Only these operators (empty: as `operators` says).
    pub only: Vec<String>,
    /// Windows for operators that take days; empty: one that suits each input's cadence.
    pub windows: Vec<u32>,
    /// The grouping for group operators.
    pub group: String,
    /// How many of a rung's best are wrapped in the next rung.
    pub top_k: u32,
    /// Rungs after the first, at most.
    pub max_rungs: u32,
    /// The target: passes BRAIN's checks with at least this Sharpe and fitness.
    pub target_sharpe: f64,
    pub target_fitness: f64,
    /// Once the target is reached, try the result in other settings (the campaign's sweep, or two
    /// other neutralizations and another universe of the region): a finished alpha is moved across
    /// neutralizations and universes to find where it is strongest.
    pub sweep_after: bool,
    /// Keep wrapping the best after one reaches the target, until the last rung, the budget or
    /// a rung that improves nothing (the target is noted, not an end).
    pub keep_climbing: bool,
    /// Which fields rung 0 takes: how crowded (by researchers, by alphas, or both) and how valued.
    pub field_rule: FieldRule,
}

/// What a rung-0 field's crowding is judged on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CrowdingBy {
    /// Its researcher count.
    Users,
    /// Its alpha count.
    Alphas,
    /// Both at once.
    Both,
    /// Either one.
    #[default]
    Either,
}

/// Which fields the Ladder takes, as you set it: at most `max_users` researchers and/or at most
/// `max_alphas` alphas using it (BRAIN's counts; unknown counts do not qualify), and at least
/// `min_value_score` for its dataset when set. The default takes fields no one uses yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FieldRule {
    pub by: CrowdingBy,
    pub max_users: i64,
    pub max_alphas: i64,
    pub min_value_score: Option<f64>,
}

impl Default for FieldRule {
    fn default() -> Self {
        Self {
            by: CrowdingBy::Either,
            max_users: 0,
            max_alphas: 0,
            min_value_score: None,
        }
    }
}

impl FieldRule {
    /// Whether a field qualifies.
    pub fn fits(&self, f: &pw_store::catalog::PoolField) -> bool {
        let users = f.user_count.is_some_and(|u| u <= self.max_users);
        let alphas = f.alpha_count.is_some_and(|a| a <= self.max_alphas);
        let crowd = match self.by {
            CrowdingBy::Users => users,
            CrowdingBy::Alphas => alphas,
            CrowdingBy::Both => users && alphas,
            CrowdingBy::Either => users || alphas,
        };
        crowd
            && self
                .min_value_score
                .is_none_or(|m| f.value_score.is_some_and(|v| v >= m))
    }

    /// The rule in words.
    pub fn describe(&self) -> String {
        let crowd = match self.by {
            CrowdingBy::Users => format!("at most {} researcher(s)", self.max_users),
            CrowdingBy::Alphas => format!("at most {} alpha(s)", self.max_alphas),
            CrowdingBy::Both => format!(
                "at most {} researcher(s) and {} alpha(s)",
                self.max_users, self.max_alphas
            ),
            CrowdingBy::Either => format!(
                "at most {} researcher(s) or {} alpha(s)",
                self.max_users, self.max_alphas
            ),
        };
        match self.min_value_score {
            Some(m) => format!("{crowd}, with a dataset value score of at least {m}"),
            None => crowd,
        }
    }
}

impl Default for LadderSpec {
    fn default() -> Self {
        Self {
            operators: OperatorChoice::All,
            only: Vec::new(),
            windows: Vec::new(),
            baseline: false,
            group: "subindustry".into(),
            top_k: 3,
            max_rungs: 3,
            target_sharpe: 1.25,
            target_fitness: 1.0,
            sweep_after: true,
            keep_climbing: false,
            field_rule: FieldRule::default(),
        }
    }
}

/// Argument names that are a data input.
const DATA: &[&str] = &[
    "x", "y", "z", "f", "input", "input1", "input2", "input3", "x1", "x2", "weight", "alpha", "signal",
];
/// Argument names that are a grouping.
const GROUP_ARGS: &[&str] = &["group", "g"];
/// Operators one input cannot be run through, with why.
const NOT_SWEEPABLE: &[(&str, &str)] = &[
    ("densify", "takes a group field"),
    (
        "bucket",
        "returns a group: it goes inside a group operator, not around an alpha",
    ),
    ("replace", "needs target and destination values only you can give"),
    ("group_cartesian_product", "combines two groups"),
    ("group_coalesce", "combines groups"),
];
/// Values chosen for required arguments BRAIN lists without a default.
const REQUIRED_VALUES: &[(&str, &str)] = &[("k", "1"), ("f", "0.5"), ("nth", "0")];

/// A vector operator (it takes a VECTOR field).
pub fn is_vector_op(op: &OperatorInfo) -> bool {
    op.category
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("vector"))
        || op.name.starts_with("vec_")
}

/// Vector operators that do not reduce a vector to one number (`vec_choose` picks an element,
/// `vec_filter` returns a vector): they cannot scalarise a field for a cross-sectional operator.
const NOT_VECTOR_REDUCERS: &[&str] = &["vec_choose", "vec_filter"];

/// Every vector reducer the account has, so a vector field can be turned into a scalar through each
/// of them — `vec_max`, `vec_stddev`, `vec_count`, `vec_range`… — not only `vec_avg` and `vec_sum`.
/// `vec_avg` and `vec_sum` lead (the familiar reductions), then the rest in order.
pub fn vector_reducers(pool: &Pool) -> Vec<String> {
    let mut v: Vec<String> = pool
        .catalog
        .operators
        .keys()
        .filter(|n| n.starts_with("vec_") && !NOT_VECTOR_REDUCERS.contains(&n.as_str()))
        .filter(|n| !pool.catalog.withheld.contains_key(*n))
        .cloned()
        .collect();
    v.sort_by_key(|n| match n.as_str() {
        "vec_avg" => (0, String::new()),
        "vec_sum" => (1, String::new()),
        other => (2, other.to_string()),
    });
    v
}

/// `op` called on one input, as BRAIN's signature lists it, and whether it took the window.
pub fn call(op: &OperatorInfo, input: &str, window: u32, group: &str) -> Result<(String, bool), String> {
    if let Some((_, why)) = NOT_SWEEPABLE.iter().find(|(n, _)| *n == op.name) {
        return Err((*why).to_string());
    }
    if !op.scopes.is_empty() && !op.scopes.contains(&Scope::Regular) {
        return Err("not for regular alphas".into());
    }
    // BRAIN lists ts_step as ts_step(1), but it takes an input.
    if op.name == "ts_step" {
        return Ok((format!("ts_step({input})"), false));
    }
    let Some(sig) = &op.signature else {
        return Err("not a function call (a comparison or a symbol)".into());
    };
    let mut args = Vec::new();
    let mut data = 0;
    let mut windowed = false;
    for p in &sig.params {
        if p.alternative || p.optional() {
            continue; // written out with its listed default afterwards
        }
        let name = p.name.to_ascii_lowercase();
        if let Some(def) = p.default.as_deref().map(str::trim) {
            // A window placeholder (`ts_backfill`'s `lookback = d`) is a plain integer, by position.
            if def == "d" {
                args.push(window.to_string());
                windowed = true;
                continue;
            }
            // Another placeholder (`nth = k`): a value must be given, by name.
            if let Some((_, v)) = REQUIRED_VALUES.iter().find(|(k, _)| *k == def) {
                args.push(format!("{}={v}", p.name));
                continue;
            }
            return Err(format!("needs a value for `{}` only you can give", p.name));
        }
        if name == "d" {
            args.push(window.to_string());
            windowed = true;
        } else if GROUP_ARGS.contains(&name.as_str()) {
            args.push(group.to_string());
        } else if DATA.contains(&name.as_str()) {
            data += 1;
            args.push(input.to_string());
        } else if let Some((_, v)) = REQUIRED_VALUES.iter().find(|(k, _)| *k == name) {
            // A value Pitwall chooses goes by name (`kth_element(x, 240, k=1)`), as BRAIN expects.
            args.push(format!("{}={v}", p.name));
        } else if name.starts_with("arg") {
            return Err("takes no data input".into());
        } else {
            return Err(format!("does not say what its argument `{}` takes", p.name));
        }
    }
    if sig.variadic && data > 0 {
        return Err("takes several inputs (it combines alphas)".into());
    }
    match data {
        0 => Err("takes no data input".into()),
        1 => Ok((format!("{}({})", op.name, args.join(", ")), windowed)),
        _ => Err("needs two or more data inputs (it combines alphas)".into()),
    }
}

/// Whether `op` can wrap one input.
pub fn single_input(op: &OperatorInfo) -> bool {
    !is_vector_op(op) && call(op, "x", 5, "subindustry").is_ok()
}

/// Whether an operator is for regular alphas.
fn regular(op: &OperatorInfo) -> bool {
    op.scopes.is_empty() || op.scopes.contains(&Scope::Regular)
}

/// The account's operators a ladder can run: every one with a usage rule, and any other that can
/// wrap one input from its signature.
pub fn ladder_operators(catalog: &MemoryCatalog) -> Vec<&OperatorInfo> {
    let mut ops: Vec<&OperatorInfo> = catalog
        .operators
        .values()
        .filter(|o| !catalog.withheld.contains_key(&o.name) && regular(o))
        .filter(|o| !crate::opref::blacklisted(&o.name))
        .filter(|o| crate::oprules::rule(&o.name).is_some() || single_input(o))
        .collect();
    ops.sort_by(|a, b| a.category.cmp(&b.category).then_with(|| a.name.cmp(&b.name)));
    ops
}

/// The window that suits a cadence when none is given.
pub fn default_window(c: Cadence) -> u32 {
    match c {
        Cadence::Daily => 21,
        Cadence::Slow => 252,
        Cadence::Event => 42,
    }
}

/// The slowest cadence among the fields an expression reads (daily when none is known).
pub fn cadence_of(expression: &str, pool: &Pool) -> Cadence {
    let report = pw_fx::check(expression, pool.catalog.as_ref(), &CheckOptions::default());
    let mut out = Cadence::Daily;
    if let Some(a) = report.analysis {
        for f in a.fields {
            match pool.profiles.get(&f.name).map(|p| p.cadence) {
                Some(Cadence::Slow) => return Cadence::Slow,
                Some(Cadence::Event) => out = Cadence::Event,
                _ => {}
            }
        }
    } else if let Some(p) = pool.profiles.get(expression.trim()) {
        return p.cadence;
    }
    out
}

/// How one operator did across your alphas.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorScore {
    pub name: String,
    pub category: Option<String>,
    pub alphas: u32,
    pub submitted: u32,
    pub sharpe: f64,
    pub fitness: f64,
    /// Used by enough alphas to be ranked.
    pub ranked: bool,
}

/// Alphas an operator needs before its average counts.
pub const RANK_MIN_ALPHAS: u32 = 20;

/// Your regular alphas with code and in-sample figures.
fn your_alphas(store: &Store) -> pw_store::Result<Vec<pw_store::alphas::AlphaRow>> {
    store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        limit: Some(20_000),
        ..AlphaFilter::default()
    })
}

/// Single-input operators ranked by the average fitness of your alphas that use them (those used by
/// at least `min_alphas` first).
pub fn best_operators(
    store: &Store,
    catalog: &MemoryCatalog,
    min_alphas: u32,
) -> pw_store::Result<Vec<OperatorScore>> {
    let single: HashSet<String> = ladder_operators(catalog).iter().map(|o| o.name.clone()).collect();
    let mut by: BTreeMap<String, (u32, u32, f64, f64)> = BTreeMap::new();
    for a in your_alphas(store)? {
        let (Some(code), Some(is)) = (a.code.as_deref(), a.is.as_ref()) else {
            continue;
        };
        let (Some(sharpe), Some(fitness)) = (is.sharpe, is.fitness) else {
            continue;
        };
        let ops: BTreeSet<String> = crate::dossier::operators_used(code).into_iter().collect();
        for op in ops.into_iter().filter(|o| single.contains(o)) {
            let e = by.entry(op).or_default();
            e.0 += 1;
            e.1 += u32::from(a.date_submitted.is_some());
            e.2 += sharpe;
            e.3 += fitness;
        }
    }
    let mut out: Vec<OperatorScore> = by
        .into_iter()
        .map(|(name, (n, sub, sh, fi))| OperatorScore {
            category: catalog.operators.get(&name).and_then(|o| o.category.clone()),
            name,
            alphas: n,
            submitted: sub,
            sharpe: sh / f64::from(n),
            fitness: fi / f64::from(n),
            ranked: n >= min_alphas,
        })
        .collect();
    out.sort_by(|a, b| {
        b.ranked
            .cmp(&a.ranked)
            .then_with(|| b.fitness.total_cmp(&a.fitness))
            .then_with(|| b.alphas.cmp(&a.alphas))
    });
    Ok(out)
}

/// How often an operator is the outermost (primary) or next-inner (secondary) one in your
/// submitted alphas.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorUse {
    pub name: String,
    pub count: u32,
}

/// Your usual structure: primaries and secondaries, most used first, from submitted alphas (all
/// your alphas when none is submitted yet).
pub fn usual_operators(
    store: &Store,
    catalog: &MemoryCatalog,
) -> pw_store::Result<(Vec<OperatorUse>, Vec<OperatorUse>)> {
    let single: HashSet<String> = ladder_operators(catalog).iter().map(|o| o.name.clone()).collect();
    let alphas = your_alphas(store)?;
    let any_submitted = alphas.iter().any(|a| a.date_submitted.is_some());
    let mut prim: BTreeMap<String, u32> = BTreeMap::new();
    let mut sec: BTreeMap<String, u32> = BTreeMap::new();
    for a in alphas
        .iter()
        .filter(|a| !any_submitted || a.date_submitted.is_some())
    {
        let Some(code) = a.code.as_deref() else { continue };
        let last = crate::judge::statements(code).pop().unwrap_or_default();
        let used: Vec<String> = crate::dossier::operators_used(&last)
            .into_iter()
            .filter(|o| single.contains(o))
            .collect();
        if let Some(p) = used.first() {
            *prim.entry(p.clone()).or_default() += 1;
        }
        if let (Some(p), Some(s)) = (used.first(), used.get(1))
            && p != s
        {
            *sec.entry(s.clone()).or_default() += 1;
        }
    }
    let list = |m: BTreeMap<String, u32>| {
        let mut v: Vec<OperatorUse> = m
            .into_iter()
            .map(|(name, count)| OperatorUse { name, count })
            .collect();
        v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
        v
    };
    Ok((list(prim), list(sec)))
}

/// What a rung starts from: a field (rung 0) or a result to wrap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub expression: String,
    /// The candidate or trial it came from, for a wrap.
    #[serde(default)]
    pub parent: Option<String>,
}

/// One expression of a rung.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RungItem {
    pub expression: String,
    pub operator: String,
    pub category: Option<String>,
    pub input: String,
    pub window: Option<u32>,
    pub parent: Option<String>,
    pub canonical_hash: String,
    pub family_hash: String,
    pub structure: Option<pw_fx::Structure>,
    /// Data fields it reads.
    pub fields: Vec<String>,
    /// What was adjusted to suit the data.
    pub note: Option<String>,
}

/// An operator left out of a rung, with why.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub operator: String,
    pub input: String,
    pub reason: String,
}

/// A rung's expressions and what was left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rung {
    pub rung: u32,
    pub items: Vec<RungItem>,
    pub skipped: Vec<Skipped>,
    /// Operators it ran (after the choice).
    pub operators: Vec<String>,
    pub notes: Vec<String>,
}

/// What the choice gives: the operators to run, for `Usual` the inner ones to nest, and the
/// account's operators a ladder cannot run, with why.
pub struct Chosen<'a> {
    pub ops: Vec<&'a OperatorInfo>,
    pub inner: Vec<&'a OperatorInfo>,
    pub notes: Vec<String>,
    pub left_out: Vec<Skipped>,
}

/// The account's operators a ladder cannot run (no usage rule, and no single-input call from the
/// signature), with why.
pub fn not_runnable(catalog: &MemoryCatalog) -> Vec<Skipped> {
    let mut out: Vec<Skipped> = catalog
        .operators
        .values()
        .filter(|o| !catalog.withheld.contains_key(&o.name) && regular(o))
        .filter(|o| crate::oprules::rule(&o.name).is_none())
        .filter_map(|o| {
            let reason = if is_vector_op(o) {
                "a vector operator Pitwall has no rule for".to_string()
            } else {
                format!("no usage rule, and {}", call(o, "x", 5, "subindustry").err()?)
            };
            Some(Skipped {
                operator: o.name.clone(),
                input: "(any)".into(),
                reason,
            })
        })
        .collect();
    out.sort_by(|a, b| a.operator.cmp(&b.operator));
    out
}

/// The operators a rung uses.
pub fn choose<'a>(
    store: &Store,
    catalog: &'a MemoryCatalog,
    spec: &LadderSpec,
    rung: u32,
) -> pw_store::Result<Chosen<'a>> {
    let all = ladder_operators(catalog);
    let mut notes = Vec::new();
    let pick = |names: &[String]| -> Vec<&'a OperatorInfo> {
        names
            .iter()
            .filter_map(|n| all.iter().find(|o| o.name.eq_ignore_ascii_case(n)).copied())
            .collect()
    };
    if !spec.only.is_empty() && spec.operators != OperatorChoice::Unused {
        let ops = pick(&spec.only);
        let missing: Vec<&String> = spec
            .only
            .iter()
            .filter(|n| !ops.iter().any(|o| o.name.eq_ignore_ascii_case(n)))
            .collect();
        if !missing.is_empty() {
            notes.push(format!(
                "left out (not operators this account uses for regular alphas): {}",
                missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        return Ok(Chosen {
            ops,
            inner: Vec::new(),
            notes,
            left_out: Vec::new(),
        });
    }
    let (ops, inner) = match spec.operators {
        OperatorChoice::All => (all.clone(), Vec::new()),
        OperatorChoice::Best => {
            let ranked: Vec<String> = best_operators(store, catalog, RANK_MIN_ALPHAS)?
                .into_iter()
                .filter(|s| s.ranked)
                .take(15)
                .map(|s| s.name)
                .collect();
            if ranked.is_empty() {
                notes.push(format!(
                    "no operator is used by {RANK_MIN_ALPHAS} of your alphas yet: every operator runs"
                ));
                (all.clone(), Vec::new())
            } else {
                (pick(&ranked), Vec::new())
            }
        }
        OperatorChoice::Usual => {
            let (prim, sec) = usual_operators(store, catalog)?;
            let p: Vec<String> = prim.into_iter().take(5).map(|u| u.name).collect();
            let s: Vec<String> = sec.into_iter().take(5).map(|u| u.name).collect();
            if p.is_empty() {
                notes.push("none of your alphas shows a usual structure yet: every operator runs".into());
                (all.clone(), Vec::new())
            } else {
                // Rung 0 nests them (primary(secondary(field))); later rungs wrap with the primaries.
                (pick(&p), if rung == 0 { pick(&s) } else { Vec::new() })
            }
        }
        OperatorChoice::Unused => {
            let audit = crate::audit::quarter(store, catalog, crate::audit::today())?;
            let unused = audit.unused_names();
            let ops: Vec<&OperatorInfo> = all.iter().copied().filter(|o| {
                unused.contains(&o.name) && (spec.only.is_empty() || spec.only.iter().any(|name| o.name.eq_ignore_ascii_case(name)))
            }).collect();
            if !audit.complete {
                notes.push(format!(
                    "Unused operators in {} need a fresh, complete submission audit. Refresh quarter operators. {} alpha(s) could not be audited.",
                    audit.quarter, audit.unreadable_alphas
                ));
                (Vec::new(), Vec::new())
            } else if ops.is_empty() {
                notes.push(format!(
                    "No runnable unused operators remain across your {} alpha(s) in {}",
                    audit.alphas, audit.quarter
                ));
                (Vec::new(), Vec::new())
            } else {
                notes.push(format!(
                    "{} operator(s) not used in your {} alpha(s) in {}",
                    ops.len(),
                    audit.alphas,
                    audit.quarter
                ));
                (ops, Vec::new())
            }
        }
    };
    Ok(Chosen {
        ops,
        inner,
        notes,
        left_out: not_runnable(catalog),
    })
}

/// The lookbacks the Ladder rotates through for a cadence: short to long, so one rung tries
/// several horizons instead of the same 21 days everywhere.
pub fn window_set(c: Cadence) -> &'static [u32] {
    match c {
        Cadence::Daily => &[5, 10, 21, 63, 126, 252],
        Cadence::Slow => &[63, 126, 252, 504],
        Cadence::Event => &[21, 42, 63, 126, 252],
    }
}

/// The windows an input gets: the ones the spec names, or the input's cadence set.
fn windows_for(input: &str, spec: &LadderSpec, pool: &Pool) -> Vec<u32> {
    if !spec.windows.is_empty() {
        let mut w = spec.windows.clone();
        w.sort_unstable();
        w.dedup();
        return w;
    }
    window_set(cadence_of(input, pool)).to_vec()
}

/// The window the `nth` operator of a rung uses: the spec's windows all (the user chose them),
/// or one from the cadence set, turning with the operator and the rung so neighbours differ and
/// every horizon is tried.
fn windows_of_op(all: &[u32], spec: &LadderSpec, nth: usize, rung_no: u32) -> Vec<u32> {
    if !spec.windows.is_empty() || all.is_empty() {
        return all.to_vec();
    }
    vec![all[(nth + rung_no as usize * 2) % all.len()]]
}

/// Whether a field is one the Ladder may use by default: no researcher or no alpha uses it yet
/// (BRAIN's user or alpha count is 0). [`FieldRule`] is what a ladder actually applies.
pub fn untouched(f: &pw_store::catalog::PoolField) -> bool {
    FieldRule::default().fits(f)
}

/// Why a field is not one the Ladder may use under `rule`.
fn crowded_reason(f: Option<&pw_store::catalog::PoolField>, rule: &FieldRule) -> String {
    match f {
        None => format!(
            "not among this scope's fetched fields, so how many use it is not known: the Ladder takes fields with {}",
            rule.describe()
        ),
        Some(f) => format!(
            "used by {} researcher(s) in {} alpha(s), dataset value score {}: the Ladder takes fields with {}",
            f.user_count
                .map_or("an unknown number of".into(), |n| n.to_string()),
            f.alpha_count
                .map_or("an unknown number of".into(), |n| n.to_string()),
            f.value_score.map_or("unknown".into(), |v| format!("{v:.1}")),
            rule.describe()
        ),
    }
}

/// The series the Ladder's forms pair the input with. A Ladder alpha reads one field only, so
/// every partner is a transformation of that same field, never another field or dataset: its
/// change (`{y}`), its average (`{z}`), the size of its moves where a volume series is asked for,
/// and its average where a size or weight is.
struct Partners {
    y: &'static str,
    z: &'static str,
    vol: &'static str,
    size: &'static str,
}

const SAME_FIELD: Partners = Partners {
    y: "ts_delta({x}, 1)",
    z: "ts_mean({x}, {d})",
    vol: "abs(ts_delta({x}, 1))",
    size: "ts_mean({x}, {d})",
};

/// One rung: every chosen operator around every input, in every form its rule gives, checked and
/// made to suit the data.
pub fn rung(rung_no: u32, inputs: &[Input], chosen: &Chosen<'_>, spec: &LadderSpec, pool: &Pool) -> Rung {
    use crate::oprules::{Fill, InputKind};
    let mut out = Rung {
        rung: rung_no,
        operators: chosen.ops.iter().map(|o| o.name.clone()).collect(),
        notes: chosen.notes.clone(),
        skipped: chosen.left_out.clone(),
        ..Rung::default()
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut checked_sources = HashSet::new();
    let mut skipped: HashSet<(String, String)> = out.skipped.iter()
        .map(|skip| (skip.operator.clone(), skip.input.clone())).collect();
    let fields: std::collections::HashMap<_, _> = pool.fields.iter().map(|field| (field.id.as_str(), field)).collect();
    // (form order, item): every operator's first form before any second one.
    let mut items: Vec<(usize, RungItem)> = Vec::new();
    let ops_profiles = crate::profiles::op_profiles(pool.catalog.as_ref());
    let usable: Vec<String> = pool
        .catalog
        .operators
        .values()
        .filter(|o| !pool.catalog.withheld.contains_key(&o.name))
        .map(|o| o.name.clone())
        .collect();
    let mut skip = |out: &mut Rung, op: &str, input: &str, reason: String| {
        if skipped.insert((op.into(), input.into())) {
            out.skipped.push(Skipped {
                operator: op.to_string(),
                input: input.to_string(),
                reason,
            });
        }
    };
    for input in inputs {
        let text = input.expression.trim();
        if text.is_empty() {
            continue;
        }
        let field = fields.get(text).copied();
        let profile = field.and_then(|f| pool.profiles.get(&f.id));
        if let Some(f) = field
            && (f.kind.eq_ignore_ascii_case("GROUP")
                || profile.is_some_and(|p| p.kind == crate::profiles::Kind::Category))
        {
            out.skipped.push(Skipped {
                operator: "(every operator)".into(),
                input: text.into(),
                reason: "a group label: it groups, it is not data to transform".into(),
            });
            continue;
        }
        // Rung 0 takes only fields the rule lets in (by default, ones no one uses yet).
        if input.parent.is_none() && !field.is_some_and(|f| spec.field_rule.fits(f)) {
            out.skipped.push(Skipped {
                operator: "(every operator)".into(),
                input: text.into(),
                reason: crowded_reason(field, &spec.field_rule),
            });
            continue;
        }
        // A vector field: vector operators take it as it is; the rest take it through one of the
        // account's reducers — every reducer, so `vec_max`, `vec_stddev`, `vec_range`… are used,
        // not only `vec_avg` and `vec_sum`.
        let vector = field.is_some_and(|f| f.kind.eq_ignore_ascii_case("VECTOR"));
        let reducers: Vec<String> = if vector {
            vector_reducers(pool)
                .into_iter()
                .map(|r| format!("{r}({text})"))
                .collect()
        } else {
            Vec::new()
        };
        let reduced: Option<String> = if vector {
            reducers.first().cloned()
        } else {
            Some(text.to_string())
        };
        let kind = if field.is_some() {
            InputKind::of(profile.map(|p| p.kind), false)
        } else {
            InputKind::Other
        };
        // For Usual on rung 0: secondaries wrap the input first. A vector operator takes only a
        // vector field (as it is); any other takes a vector field through its reducer — and a
        // cross-sectional operator wraps the field through every reducer.
        let bases: Vec<(Option<String>, Option<String>)> = if chosen.inner.is_empty() {
            if vector && !reducers.is_empty() && rung_no > 0 {
                // Rung 2+: the vector wrapped through every reducer, so cross-sectional operators can
                // take it. Rung 0 does not do this (below).
                reducers.iter().map(|r| (Some(r.clone()), None)).collect()
            } else if vector {
                // Rung 0 on a vector field: the field itself. A vector operator reduces it; every
                // other operator wraps one reducer (rotated across operators, in the per-operator loop
                // below), so the reduction and the operator come together in this one pass rather than
                // reducing now and wrapping at a later rung.
                vec![(None, None)]
            } else {
                vec![(reduced.clone(), None)]
            }
        } else {
            let mut v = Vec::new();
            for s in &chosen.inner {
                let x = match (is_vector_op(s), vector) {
                    (true, true) => Some(text.to_string()),
                    (true, false) => {
                        skip(
                            &mut out,
                            &s.name,
                            text,
                            "a vector operator, and this is not a vector field: it does not nest here".into(),
                        );
                        continue;
                    }
                    (false, _) => reduced.clone(),
                };
                let Some(x) = x else { continue };
                // The cadence's usual window first for the inner operator.
                let mut ws = windows_for(&x, spec, pool);
                if spec.windows.is_empty() {
                    let usual = default_window(cadence_of(&x, pool));
                    ws.sort_by_key(|w| *w != usual);
                }
                for w in ws {
                    if let Ok((e, _)) = call(s, &x, w, &spec.group) {
                        v.push((Some(e), Some(s.name.clone())));
                        break;
                    }
                }
            }
            // None of your usual inner operators fits this field: it runs as it is.
            if v.is_empty() {
                v.push((reduced.clone(), None));
            }
            v
        };
        let windows = windows_for(reduced.as_deref().unwrap_or(text), spec, pool);
        for (base, inner) in &bases {
            for (nth, op) in chosen.ops.iter().enumerate() {
                let windows = windows_of_op(&windows, spec, nth, rung_no);
                // Every expression this operator makes for this input: (expression, window, how, order).
                let mut made: Vec<(String, Option<u32>, Option<&'static str>, usize)> = Vec::new();
                if let Some(rule) = crate::oprules::rule(&op.name) {
                    let mut why: Option<String> = None;
                    let mut fills: Vec<(String, InputKind)> = Vec::new();
                    if vector && inner.is_none() {
                        if is_vector_op(op) || base.is_some() || reducers.is_empty() {
                            // A vector operator takes the field as it is; at a later rung the reducer
                            // `base` already feeds the others.
                            fills.push((text.to_string(), InputKind::Vector));
                        } else {
                            // Rung 0, a non-vector operator: wrap one reducer (rotated across
                            // operators) so `rank(vec_avg(f))`, `ts_delta(vec_sum(f), d)` … come out in
                            // this one pass, instead of reducing now and wrapping at a later rung.
                            fills.push((reducers[nth % reducers.len()].clone(), InputKind::Other));
                        }
                    }
                    if let Some(b) = base {
                        fills.push((
                            b.clone(),
                            if vector || inner.is_some() {
                                InputKind::Other
                            } else {
                                kind
                            },
                        ));
                    }
                    for (x, k) in &fills {
                        let p = &SAME_FIELD;
                        let fill = Fill {
                            x,
                            kind: *k,
                            windows: &windows,
                            group: &spec.group,
                            y: p.y,
                            z: p.z,
                            vol: p.vol,
                            size: p.size,
                        };
                        match crate::oprules::expand(rule, &fill) {
                            Ok(v) => made.extend(
                                v.into_iter()
                                    .enumerate()
                                    .map(|(i, m)| (m.expression, m.window, Some(m.how), i)),
                            ),
                            Err(e) => {
                                why.get_or_insert(e);
                            }
                        }
                    }
                    if made.is_empty() {
                        let reason = why.unwrap_or_else(|| {
                            "a vector field, and the account lists no vector reducer".into()
                        });
                        skip(&mut out, &op.name, text, reason);
                        continue;
                    }
                    let before = made.len();
                    made.retain(|(e, ..)| crate::oprules::fits_account(e, &usable));
                    if made.is_empty() && before > 0 {
                        skip(
                            &mut out,
                            &op.name,
                            text,
                            "its forms need an operator this account does not use".into(),
                        );
                        continue;
                    }
                } else {
                    // Built from BRAIN's signature: a vector operator still takes only a vector.
                    if is_vector_op(op) && !(vector && inner.is_none()) {
                        skip(
                            &mut out,
                            &op.name,
                            text,
                            "a vector operator, and this is not a vector field".into(),
                        );
                        continue;
                    }
                    let vector_input = is_vector_op(op).then_some(text.to_string());
                    // Rung 0 on a vector field: a non-vector operator wraps one reducer (rotated across
                    // operators), the same one pass as the rule-based operators above.
                    let rotated = (vector && base.is_none() && !is_vector_op(op) && !reducers.is_empty())
                        .then(|| reducers[nth % reducers.len()].clone());
                    let Some(b) = vector_input.as_ref().or(rotated.as_ref()).or(base.as_ref()) else {
                        skip(
                            &mut out,
                            &op.name,
                            text,
                            "a vector field, and the account lists no vector reducer".into(),
                        );
                        continue;
                    };
                    for &w in &windows {
                        match call(op, b, w, &spec.group) {
                            Ok((e, windowed)) => {
                                made.push((e, windowed.then_some(w), None, 0));
                                if !windowed {
                                    break;
                                }
                            }
                            Err(reason) => {
                                skip(&mut out, &op.name, text, reason);
                                break;
                            }
                        }
                    }
                }
                // Rung 0 is one expression per operator — its simplest single-field form, not every
                // form it can take. The richer forms (and partnered, complex ones) come at rung 2+,
                // wrapping the best so far. This keeps rung 0 at about the number of operators.
                if rung_no == 0 {
                    made.truncate(1);
                }
                for (expr, window, how, order) in made {
                    if !checked_sources.insert(expr.clone()) {
                        skip(&mut out, &op.name, text, "the same expression as another operator's form".into());
                        continue;
                    }
                    // Made to suit the data, or left out with the reason.
                    let repaired = crate::profiles::repair(&expr, &ops_profiles, &pool.profiles);
                    if let Some(wrong) = repaired.wrong.first() {
                        skip(
                            &mut out,
                            &op.name,
                            text,
                            format!("does not suit the data: {}", wrong.problem),
                        );
                        continue;
                    }
                    let expression = pw_fx::complete_keywords(&repaired.expression, pool.catalog.as_ref())
                        .unwrap_or(repaired.expression.clone());
                    let report = pw_fx::check(&expression, pool.catalog.as_ref(), &CheckOptions::default());
                    if !report.fit_to_draft() {
                        let why = report
                            .diagnostics
                            .iter()
                            .find(|d| d.severity == pw_fx::Severity::Error)
                            .or(report.diagnostics.first())
                            .map(|d| d.message.clone())
                            .unwrap_or_else(|| "the compiler refuses it".into());
                        skip(&mut out, &op.name, text, why);
                        continue;
                    }
                    let (Some(canon), Some(analysis)) = (report.canonical, report.analysis) else {
                        continue;
                    };
                    if !seen.insert(canon.hash.clone()) {
                        skip(
                            &mut out,
                            &op.name,
                            text,
                            "the same expression as another operator's form".into(),
                        );
                        continue;
                    }
                    let mut note: Vec<String> = Vec::new();
                    if let Some(h) = how {
                        note.push(h.to_string());
                    }
                    note.extend(repaired.changes.iter().cloned());
                    if let Some(i) = inner {
                        note.push(format!("{} around your usual {i}", op.name));
                    }
                    items.push((
                        order,
                        RungItem {
                            expression,
                            operator: op.name.clone(),
                            category: op.category.clone(),
                            input: text.to_string(),
                            window,
                            parent: input.parent.clone(),
                            canonical_hash: canon.hash,
                            family_hash: canon.family_hash,
                            structure: analysis.classification.structure,
                            fields: analysis
                                .fields
                                .iter()
                                .filter(|f| f.kind != pw_fx::FieldKind::Group)
                                .map(|f| f.name.clone())
                                .collect(),
                            note: (!note.is_empty()).then(|| note.join("; ")),
                        },
                    ));
                }
            }
        }
    }
    // A skip that a later form or input made good is no longer a skip for that operator.
    let ran: HashSet<(String, String)> = items
        .iter()
        .map(|(_, i)| (i.operator.clone(), i.input.clone()))
        .collect();
    out.skipped
        .retain(|s| !ran.contains(&(s.operator.clone(), s.input.clone())));
    items.sort_by_key(|(order, _)| *order);
    // Simulated in a shuffled order, not operator after operator: whatever runs first (or alone,
    // when a budget or a campaign's pace cuts the rung short) is a fair sample of every operator.
    // Each operator's first form still comes before any second one.
    let mut rng = order_rng(rung_no, items.iter().map(|(_, i)| i.canonical_hash.as_str()));
    let mut start = 0;
    while start < items.len() {
        let tier = items[start].0;
        let end = items[start..]
            .iter()
            .position(|(o, _)| *o != tier)
            .map_or(items.len(), |n| start + n);
        rng.shuffle(&mut items[start..end]);
        start = end;
    }
    out.items = items.into_iter().map(|(_, i)| i).collect();
    if out.items.len() > 1 {
        out.notes
            .push("in a shuffled order, so no operator runs after the one before it".into());
    }
    out
}

/// The generator that orders a rung: seeded by the rung and what is in it, so the same rung
/// comes out in the same order (a campaign plans its rung again on every pass).
fn order_rng<'a>(rung_no: u32, hashes: impl Iterator<Item = &'a str>) -> crate::rng::Rng {
    let mut v: Vec<&str> = hashes.collect();
    v.sort_unstable();
    crate::rng::Rng::from_text(&format!("rung {rung_no}: {}", v.join(",")))
}

/// A simulated rung result, judged.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Judged {
    pub id: String,
    pub expression: String,
    /// As simulated.
    pub sharpe: f64,
    pub fitness: f64,
    pub turnover: f64,
    pub passes: bool,
    /// Why it cannot be trusted (left out of the ranking).
    pub unreliable: Option<String>,
    /// A strongly negative result: its negation is what counts (Sharpe and fitness flip sign).
    pub reversed: bool,
    /// Its negation passes every check that counts.
    pub passes_reversed: bool,
}

impl Judged {
    pub fn from_stats(id: &str, expression: &str, s: &Stats) -> Option<Self> {
        let sharpe = s.sharpe?;
        Some(Self {
            id: id.into(),
            expression: expression.into(),
            sharpe,
            fitness: s.fitness?,
            turnover: s.turnover.filter(|t| t.is_finite() && *t >= 0.0).unwrap_or(f64::INFINITY),
            passes: crate::judge::passes(s),
            unreliable: crate::judge::unreliable(s),
            reversed: sharpe < 0.0,
            passes_reversed: crate::judge::passes_reversed(s),
        })
    }

    /// Sharpe with the sign applied (the negation's, for a reversed result).
    pub fn abs_sharpe(&self) -> f64 {
        if self.reversed { -self.sharpe } else { self.sharpe }
    }

    /// Fitness with the sign applied.
    pub fn abs_fitness(&self) -> f64 {
        if self.reversed {
            -self.fitness
        } else {
            self.fitness
        }
    }

    /// It passes, as it is or negated.
    pub fn passes_signed(&self) -> bool {
        if self.reversed {
            self.passes_reversed
        } else {
            self.passes
        }
    }

    /// The expression that counts: the result's own, or its negation.
    pub fn signed_expression(&self) -> String {
        if self.reversed {
            negate(&self.expression)
        } else {
            self.expression.clone()
        }
    }

    /// It reaches the target, as it is or negated.
    pub fn meets(&self, spec: &LadderSpec) -> bool {
        self.unreliable.is_none()
            && self.passes_signed()
            && self.abs_sharpe() >= spec.target_sharpe
            && self.abs_fitness() >= spec.target_fitness
    }
}

/// An expression negated: `-x` for `x`, and `x` for `-x` or `-(x)`.
pub fn negate(expression: &str) -> String {
    let t = expression.trim();
    // `-(…)` around the whole expression (`-(a) * (b)` leaves `a) * (b`, which does not parse).
    if let Some(inner) = t.strip_prefix("-(").and_then(|r| r.strip_suffix(')'))
        && pw_fx::canonical(inner).is_some()
    {
        return inner.to_string();
    }
    if let Some(inner) = t.strip_prefix('-')
        && crate::oprules::operand(inner) == inner
        && !inner.starts_with('(')
    {
        return inner.to_string();
    }
    format!("-{}", crate::oprules::operand(t))
}

/// Trusted candidates ranked by absolute Sharpe, with fitness and then lower turnover within 0.10 of each band leader.
pub fn ranked(results: &[Judged]) -> Vec<&Judged> {
    let mut ranked: Vec<_> = results.iter().filter(|j| j.unreliable.is_none() && j.sharpe.is_finite()).collect();
    let sharpe_order = |a: &&Judged, b: &&Judged| {
        b.abs_sharpe().total_cmp(&a.abs_sharpe()).then_with(|| a.id.cmp(&b.id))
    };
    ranked.sort_by(sharpe_order);
    let mut start = 0;
    while start < ranked.len() {
        let leader = ranked[start].abs_sharpe();
        let end = start + ranked[start..].partition_point(|j| leader - j.abs_sharpe() <= 0.100_000_001);
        ranked[start..end].sort_by(|a, b| b.abs_fitness().total_cmp(&a.abs_fitness()).then_with(|| a.turnover.total_cmp(&b.turnover)).then_with(|| sharpe_order(a, b)));
        start = end;
    }
    ranked
}

/// The rung a campaign candidate belongs to (its arm is `l:{rung}:{operator}`).
pub fn rung_of(arm: &str) -> Option<u32> {
    arm.strip_prefix("l:")?.split(':').next()?.parse().ok()
}

/// The arm of a rung item.
pub fn arm(rung: u32, operator: &str) -> String {
    format!("l:{rung}:{operator}")
}

fn pending(c: &Candidate) -> bool {
    matches!(
        c.stage,
        Stage::Proposed | Stage::Queued | Stage::Simulating | Stage::Simulated
    )
}

fn judged(c: &Candidate) -> Option<Judged> {
    let s: Stats = serde_json::from_value(c.metrics.clone()).ok()?;
    Judged::from_stats(&c.id, &c.expression, &s)
}

/// Where a ladder campaign stands, and what its next wave is.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub rung: u32,
    /// The current rung's expressions not tried yet.
    pub untried: Vec<RungItem>,
    pub skipped: Vec<Skipped>,
    pub notes: Vec<String>,
    /// The rung is still being simulated.
    pub waiting: bool,
    /// Why the ladder ends.
    pub stop: Option<String>,
    /// The candidate that reached the target, when that is why it ends.
    pub hit: Option<String>,
}

/// The negation of a judged result, as a rung item of its own.
fn negation_item(expression: &str, of: &Judged, pool: &Pool) -> Option<RungItem> {
    let report = pw_fx::check(expression, pool.catalog.as_ref(), &CheckOptions::default());
    if !report.fit_to_draft() {
        return None;
    }
    let (canon, analysis) = (report.canonical?, report.analysis?);
    Some(RungItem {
        expression: expression.to_string(),
        operator: "negation".into(),
        category: None,
        input: of.expression.clone(),
        window: None,
        parent: Some(of.id.clone()),
        canonical_hash: canon.hash,
        family_hash: canon.family_hash,
        structure: analysis.classification.structure,
        fields: analysis
            .fields
            .iter()
            .filter(|f| f.kind != pw_fx::FieldKind::Group)
            .map(|f| f.name.clone())
            .collect(),
        note: Some("the negation of a result that passes reversed".into()),
    })
}

/// The ladder campaign's next step from its candidates so far. `seen` says whether a request was
/// simulated (or queued) before.
pub fn plan(
    store: &Store,
    spec: &crate::spec::CampaignSpec,
    pool: &Pool,
    candidates: &[Candidate],
    seen: &mut dyn FnMut(&str) -> bool,
) -> pw_store::Result<Plan> {
    let ls = &spec.ladder;
    let settings = spec.simulation_settings();
    let mine: Vec<&Candidate> = candidates.iter().filter(|c| rung_of(&c.arm).is_some()).collect();
    let current = mine.iter().filter_map(|c| rung_of(&c.arm)).max();
    let untried = |r: &Rung, seen: &mut dyn FnMut(&str) -> bool| -> Vec<RungItem> {
        r.items
            .iter()
            .filter(|i| {
                let h = fingerprint(SimulationKind::Regular, &[&i.canonical_hash], &settings);
                !candidates
                    .iter()
                    .any(|c| c.canonical_hash.as_deref() == Some(i.canonical_hash.as_str()))
                    && !seen(&h)
            })
            .cloned()
            .collect()
    };
    let inputs_of = |r: u32| -> Vec<Input> {
        if r == 0 {
            return spec
                .fields
                .iter()
                .map(|f| Input {
                    expression: f.clone(),
                    parent: None,
                })
                .collect();
        }
        let prev: Vec<Judged> = mine
            .iter()
            .filter(|c| rung_of(&c.arm) == Some(r - 1))
            .filter_map(|c| judged(c))
            .collect();
        // A reversed result is wrapped as its negation.
        ranked(&prev)
            .into_iter()
            .take(ls.top_k.max(1) as usize)
            .map(|j| Input {
                expression: j.signed_expression(),
                parent: Some(j.id.clone()),
            })
            .collect()
    };
    let build = |r: u32| -> pw_store::Result<Rung> {
        if r == 0 && ls.baseline { return Ok(baseline_rung(&spec.fields, ls, pool)); }
        let chosen = choose(store, pool.catalog.as_ref(), ls, r)?;
        let inputs = inputs_of(r);
        Ok(rung(r, &inputs, &chosen, ls, pool))
    };
    let Some(r) = current else {
        let built = build(0)?;
        let left = untried(&built, seen);
        let stop = left.is_empty().then(|| {
            if spec.fields.is_empty() {
                "no field to start the ladder from: choose one or more fields".to_string()
            } else {
                "rung 0 has nothing to simulate: every operator was left out or tried before".to_string()
            }
        });
        return Ok(Plan {
            rung: 0,
            untried: left,
            skipped: built.skipped,
            notes: built.notes,
            waiting: false,
            stop,
            hit: None,
        });
    };
    let built = build(r)?;
    let left = untried(&built, seen);
    if !left.is_empty() {
        return Ok(Plan {
            rung: r,
            untried: left,
            skipped: built.skipped,
            notes: built.notes,
            ..Plan::default()
        });
    }
    if mine.iter().any(|c| rung_of(&c.arm) == Some(r) && pending(c)) {
        return Ok(Plan {
            rung: r,
            waiting: true,
            ..Plan::default()
        });
    }
    // The rung is done: judge it, by absolute metrics. A result that reaches the target only
    // negated has its negation simulated first, so what reaches the target is a real alpha.
    let all: Vec<Judged> = mine.iter().filter_map(|c| judged(c)).collect();
    for j in ranked(&all).into_iter().filter(|j| j.meets(ls)) {
        // Asked to keep climbing: the target is noted and the best are wrapped again.
        if !j.reversed && ls.keep_climbing {
            continue;
        }
        if !j.reversed {
            return Ok(Plan {
                rung: r,
                stop: Some(format!(
                    "target reached: {} (Sharpe {:.2}, fitness {:.2})",
                    j.expression, j.sharpe, j.fitness
                )),
                hit: Some(j.id.clone()),
                ..Plan::default()
            });
        }
        let neg = negate(&j.expression);
        let Some(canon) = pw_fx::canonical(&neg) else {
            continue;
        };
        if mine
            .iter()
            .any(|c| c.canonical_hash.as_deref() == Some(canon.hash.as_str()))
        {
            continue; // simulated already: it is judged on its own
        }
        let Some(item) = negation_item(&neg, j, pool) else {
            continue;
        };
        let h = fingerprint(SimulationKind::Regular, &[&item.canonical_hash], &settings);
        if seen(&h) {
            continue;
        }
        return Ok(Plan {
            rung: r,
            untried: vec![item],
            notes: vec![format!(
                "{} reaches the target negated (Sharpe {:.2}, fitness {:.2}): simulating its negation",
                j.expression,
                j.abs_sharpe(),
                j.abs_fitness()
            )],
            ..Plan::default()
        });
    }
    let best = |pred: &dyn Fn(u32) -> bool| -> Option<f64> {
        let v: Vec<Judged> = mine
            .iter()
            .filter(|c| rung_of(&c.arm).is_some_and(pred))
            .filter_map(|c| judged(c))
            .collect();
        ranked(&v).first().map(|j| j.abs_fitness())
    };
    let now = best(&|x| x == r);
    let before = best(&|x| x < r);
    let stop = match (now, before) {
        (None, _) => Some(format!("rung {r} gave no result that can be trusted to wrap")),
        (Some(n), Some(b)) if r > 0 && n <= b => Some(format!(
            "rung {r} improved nothing (best fitness {n:.2}, {b:.2} before)"
        )),
        _ if r >= ls.max_rungs => Some(format!("the last rung ({r}) is done")),
        _ => None,
    };
    if stop.is_some() {
        return Ok(Plan {
            rung: r,
            stop,
            ..Plan::default()
        });
    }
    let next = build(r + 1)?;
    let left = untried(&next, seen);
    Ok(Plan {
        rung: r + 1,
        stop: left
            .is_empty()
            .then(|| format!("rung {} has nothing new to simulate", r + 1)),
        untried: left,
        skipped: next.skipped,
        notes: next.notes,
        waiting: false,
        hit: None,
    })
}

/// A plan's items as the campaign's proposals (at most `want`).
pub fn proposals(plan: &Plan, spec: &crate::spec::CampaignSpec, want: usize) -> Vec<Proposal> {
    let settings = spec.simulation_settings();
    plan.untried
        .iter()
        .filter_map(|i| {
            let structure = i.structure?;
            Some(Proposal {
                arm: arm(plan.rung, &i.operator),
                archetype_id: "ladder".into(),
                archetype_version: i64::from(plan.rung),
                expression: i.expression.clone(),
                fields: i.fields.clone(),
                structure,
                canonical_hash: i.canonical_hash.clone(),
                family_hash: i.family_hash.clone(),
                request_hash: fingerprint(SimulationKind::Regular, &[&i.canonical_hash], &settings),
                rationale: format!(
                    "Operator Ladder rung {}: {} {}{}",
                    plan.rung,
                    i.operator,
                    if i.parent.is_some() {
                        format!("around {}", i.input)
                    } else {
                        format!("on {}", i.input)
                    },
                    i.note.as_deref().map(|n| format!(" ({n})")).unwrap_or_default()
                ),
                origin: "generator".into(),
                parent_id: i.parent.clone(),
            })
        })
        .take(want)
        .collect()
}

/// A rung asked for in the Workbench: the fields (rung 0) or simulated trials to wrap (later rungs).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RungRequest {
    pub settings: pw_brain::Settings,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub baseline: bool,
    /// Trials whose expressions every operator wraps; empty: start from the fields.
    #[serde(default)]
    pub wrap: Vec<String>,
    #[serde(default)]
    pub spec: LadderSpec,
    /// Its number (one more than the rung its trials came from).
    #[serde(default)]
    pub rung: u32,
}

/// A rung for the Workbench, built for the request's scope.
pub fn manual_rung(store: &Store, req: &RungRequest) -> pw_store::Result<Rung> {
    let s = &req.settings;
    let scope = crate::spec::ScopeSpec {
        instrument_type: s.instrument_type.clone(),
        region: s.region.clone(),
        delay: s.delay,
        universe: s.universe.clone(),
    };
    let pool = crate::generator::load_pool_for(store, &scope, false)?;
    if req.baseline && req.wrap.is_empty() && req.rung == 0 {
        return Ok(baseline_rung(&req.fields, &req.spec, &pool));
    }
    let inputs: Vec<Input> = if req.wrap.is_empty() {
        req.fields
            .iter()
            .map(|f| Input {
                expression: f.trim().to_string(),
                parent: None,
            })
            .collect()
    } else {
        // A strongly negative result is wrapped as its negation.
        store.ladder_parents(&req.wrap)?.into_iter().map(|(id, expression, negative)| Input {
            expression: if negative { negate(&expression) } else { expression },
            parent: Some(id),
        }).collect()
    };
    let chosen = choose(store, pool.catalog.as_ref(), &req.spec, req.rung)?;
    let mut r = rung(req.rung, &inputs, &chosen, &req.spec, &pool);
    if inputs.is_empty() {
        r.notes.push(if req.wrap.is_empty() {
            "choose one or more fields to start from".into()
        } else {
            "none of these trials has an expression to wrap".into()
        });
    }
    Ok(r)
}

fn baseline_rung(fields: &[String], spec: &LadderSpec, pool: &Pool) -> Rung {
    let mut out = Rung::default();
    let mut seen = HashSet::new();
    let known: std::collections::HashMap<_, _> = pool.fields.iter().map(|f| (f.id.as_str(), f)).collect();
    let reducers = vector_reducers(pool);
    for id in fields.iter().map(|id| id.trim()).filter(|id| !id.is_empty()) {
        let Some(field) = known.get(id).filter(|f| spec.field_rule.fits(f)) else {
            out.skipped.push(Skipped { operator: "Baseline".into(), input: id.into(), reason: "Field is unavailable or outside the field rule".into() });
            continue;
        };
        let variants: Vec<_> = match field.kind.to_ascii_uppercase().as_str() {
            "MATRIX" => vec![("Field only".to_owned(), id.to_owned())],
            "VECTOR" => reducers.iter().filter_map(|name| {
                let op = pool.catalog.operators.get(name)?;
                let (expression, _) = call(op, id, 20, &spec.group).ok()?;
                Some((name.clone(), expression))
            }).collect(),
            _ => Vec::new(),
        };
        let count = out.items.len();
        for (operator, expression) in variants {
            let report = pw_fx::check(&expression, pool.catalog.as_ref(), &CheckOptions::default());
            if !report.fit_to_draft() { continue; }
            let (Some(canonical), Some(analysis)) = (report.canonical, report.analysis) else { continue; };
            if !seen.insert(canonical.hash.clone()) { continue; }
            if !out.operators.contains(&operator) { out.operators.push(operator.clone()); }
            out.items.push(RungItem { expression, operator, category: None, input: id.into(), window: None, parent: None,
                canonical_hash: canonical.hash, family_hash: canonical.family_hash, structure: analysis.classification.structure,
                fields: vec![id.into()], note: None });
        }
        if out.items.len() == count && !out.items.iter().any(|item| item.input == id) {
            out.skipped.push(Skipped { operator: "Baseline".into(), input: id.into(), reason: "No baseline compiled for this field".into() });
        }
    }
    out.notes.push("Baseline only. Simulate and judge these fields, then wrap trusted results in rung 1.".into());
    out
}

/// A simulated trial of a ladder, judged.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialJudged {
    pub trial_id: String,
    pub state: String,
    pub expression: Option<String>,
    pub alpha_id: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub passes: bool,
    pub unreliable: Option<String>,
    /// What failed, and the repair to try for it.
    pub fails: Vec<String>,
    pub repair: Option<String>,
    /// Its place among the trusted results (1 = best), when it has one.
    pub rank: Option<u32>,
    pub meets_target: bool,
    /// A strongly negative result: its negation is what counts.
    pub reversed: bool,
    /// The expression that counts (the negation, for a reversed result).
    pub signed_expression: Option<String>,
}

/// Trials judged as a ladder judges them: trusted results ranked by fitness, then Sharpe.
pub fn judge_trials(
    store: &Store,
    trial_ids: &[String],
    spec: &LadderSpec,
) -> pw_store::Result<Vec<TrialJudged>> {
    let mut out = Vec::new();
    let mut judged: Vec<Judged> = Vec::new();
    for id in trial_ids {
        let Ok(t) = store.trial(id) else { continue };
        let expression = store.expression_text(&t.expression_id)?;
        let stats = t
            .alpha_id
            .as_ref()
            .and_then(|a| store.alpha(a).ok())
            .and_then(|a| a.in_sample);
        let j = stats
            .as_ref()
            .and_then(|s| Judged::from_stats(id, expression.as_deref().unwrap_or(""), s));
        if let Some(j) = &j {
            judged.push(j.clone());
        }
        let kind = stats.as_ref().and_then(crate::judge::fail_kind);
        out.push(TrialJudged {
            trial_id: id.clone(),
            state: t.state.clone(),
            expression,
            alpha_id: t.alpha_id.clone(),
            sharpe: stats.as_ref().and_then(|s| s.sharpe),
            fitness: stats.as_ref().and_then(|s| s.fitness),
            turnover: stats.as_ref().and_then(|s| s.turnover),
            returns: stats.as_ref().and_then(|s| s.returns),
            drawdown: stats.as_ref().and_then(|s| s.drawdown),
            passes: stats.as_ref().is_some_and(crate::judge::passes),
            unreliable: stats.as_ref().and_then(crate::judge::unreliable),
            fails: stats.as_ref().map(crate::judge::fails).unwrap_or_default(),
            repair: kind.map(|k| {
                format!(
                    "{}: try {}",
                    k.as_str(),
                    k.repairs()
                        .iter()
                        .map(|a| a.as_str())
                        .collect::<Vec<_>>()
                        .join(" or ")
                )
            }),
            rank: None,
            meets_target: j.as_ref().is_some_and(|j| j.meets(spec)),
            reversed: j.as_ref().is_some_and(|j| j.reversed),
            signed_expression: j.as_ref().map(Judged::signed_expression),
        });
    }
    for (i, j) in ranked(&judged).into_iter().enumerate() {
        if let Some(row) = out.iter_mut().find(|r| r.trial_id == j.id) {
            row.rank = Some(i as u32 + 1);
        }
    }
    out.sort_by(|a, b| {
        a.rank
            .unwrap_or(u32::MAX)
            .cmp(&b.rank.unwrap_or(u32::MAX))
            .then_with(|| a.trial_id.cmp(&b.trial_id))
    });
    Ok(out)
}

/// The operators' standing for the Workbench: your best and your usual, and this quarter's audit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorStanding {
    pub best: Vec<OperatorScore>,
    pub primary: Vec<OperatorUse>,
    pub secondary: Vec<OperatorUse>,
    /// Operators a ladder can run here (every one with a usage rule, and any other that wraps one input).
    pub runnable: usize,
    pub unused_runnable: usize,
    pub audit: crate::audit::OperatorAudit,
}

pub fn standing(store: &Store) -> pw_store::Result<OperatorStanding> {
    let catalog = crate::catalog::compiler_catalog(store)?.unwrap_or_default();
    let (primary, secondary) = usual_operators(store, &catalog)?;
    let audit = crate::audit::quarter(store, &catalog, crate::audit::today())?;
    let runnable = ladder_operators(&catalog);
    let unused = audit.unused_names();
    Ok(OperatorStanding {
        best: best_operators(store, &catalog, RANK_MIN_ALPHAS)?,
        primary,
        secondary,
        runnable: runnable.len(),
        unused_runnable: runnable.iter().filter(|operator| unused.contains(&operator.name)).count(),
        audit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_fx::catalog::Signature;

    fn op(def: &str, category: &str) -> OperatorInfo {
        let name = def.split('(').next().unwrap().trim().to_string();
        OperatorInfo {
            name,
            scopes: vec![Scope::Regular],
            category: Some(category.into()),
            signature: Signature::parse(def),
        }
    }

    /// The Ladder's field rule as you set it: by researchers, by alphas, both or either, and a
    /// minimum dataset value score; unknown counts never qualify.
    #[test]
    fn the_field_rule_is_yours() {
        use pw_store::catalog::PoolField;
        let f = |users: Option<i64>, alphas: Option<i64>, value: Option<f64>| PoolField {
            underutilized: None,
            dataset_underutilized: None,
            id: "x".into(),
            kind: "MATRIX".into(),
            description: None,
            dataset_id: None,
            category: Some("fundamental".into()),
            coverage: Some(0.9),
            user_count: users,
            alpha_count: alphas,
            value_score: value,
        };
        let rule = |by, max_users, max_alphas, min_value_score| FieldRule {
            by,
            max_users,
            max_alphas,
            min_value_score,
        };
        let few_users = f(Some(3), Some(40), Some(2.0));
        assert!(
            !FieldRule::default().fits(&few_users),
            "the default: no one uses it"
        );
        assert!(FieldRule::default().fits(&f(Some(0), Some(7), None)));
        assert!(rule(CrowdingBy::Users, 5, 0, None).fits(&few_users));
        assert!(!rule(CrowdingBy::Alphas, 5, 10, None).fits(&few_users));
        assert!(rule(CrowdingBy::Either, 5, 10, None).fits(&few_users));
        assert!(!rule(CrowdingBy::Both, 5, 10, None).fits(&few_users));
        assert!(rule(CrowdingBy::Both, 5, 50, None).fits(&few_users));
        assert!(
            !rule(CrowdingBy::Users, 5, 0, Some(3.0)).fits(&few_users),
            "value score too low"
        );
        assert!(rule(CrowdingBy::Users, 5, 0, Some(1.5)).fits(&few_users));
        assert!(
            !rule(CrowdingBy::Users, 5, 0, None).fits(&f(None, Some(0), None)),
            "unknown counts"
        );
        assert_eq!(
            rule(CrowdingBy::Both, 5, 50, Some(1.5)).describe(),
            "at most 5 researcher(s) and 50 alpha(s), with a dataset value score of at least 1.5"
        );
    }

    /// "Your usual" nests your inner operators around the field: a vector operator only around a
    /// vector field (as it is), never around a matrix field; with none that fits, the field runs
    /// as it is.
    #[test]
    fn vector_operators_never_nest_around_a_matrix_field() {
        use pw_store::catalog::PoolField;
        let mut catalog = MemoryCatalog::default();
        for (def, cat) in [
            ("ts_rank(x, d, constant = 0)", "Time Series"),
            ("rank(x, rate=2)", "Cross Sectional"),
            ("vec_sum(x)", "Vector"),
            ("vec_avg(x)", "Vector"),
        ] {
            let o = op(def, cat);
            catalog.add_named_operator(&o.name, def, &[Scope::Regular], Some(cat));
        }
        let mut fields = Vec::new();
        for (id, kind) in [("close", "MATRIX"), ("nws_vec", "VECTOR")] {
            fields.push(PoolField {
                underutilized: None,
                dataset_underutilized: None,
                id: id.into(),
                kind: kind.into(),
                description: None,
                dataset_id: Some("d".into()),
                category: Some("c".into()),
                coverage: Some(0.9),
                user_count: Some(0),
                alpha_count: Some(0),
                value_score: None,
            });
            catalog.add_field(pw_fx::FieldInfo {
                id: id.into(),
                kind: if kind == "VECTOR" {
                    pw_fx::FieldKind::Vector
                } else {
                    pw_fx::FieldKind::Matrix
                },
                dataset: Some("d".into()),
                category: Some("c".into()),
            });
        }
        let pool = Pool::new(fields, Vec::new(), std::sync::Arc::new(catalog));
        let spec = LadderSpec::default();
        let baselines = baseline_rung(&["close".into(), "nws_vec".into(), "close".into()], &spec, &pool);
        let generated: HashSet<_> = baselines.items.iter().map(|item| item.expression.as_str()).collect();
        assert_eq!(generated, HashSet::from(["close", "vec_sum(nws_vec)", "vec_avg(nws_vec)"]));
        assert_eq!(baselines.items.len(), 3);
        let rank = op("rank(x, rate=2)", "Cross Sectional");
        let input = |e: &str| Input {
            expression: e.into(),
            parent: None,
        };
        let chosen = |inner: Vec<&'static str>| Chosen {
            ops: vec![&rank],
            inner: inner
                .into_iter()
                .map(|n| match n {
                    "vec_sum" => Box::leak(Box::new(op("vec_sum(x)", "Vector"))) as &OperatorInfo,
                    _ => Box::leak(Box::new(op("ts_rank(x, d, constant = 0)", "Time Series"))),
                })
                .collect(),
            notes: Vec::new(),
            left_out: Vec::new(),
        };
        // A matrix field: the vector inner operator is left out with why; ts_rank nests.
        let r = rung(
            0,
            &[input("close")],
            &chosen(vec!["vec_sum", "ts_rank"]),
            &spec,
            &pool,
        );
        assert!(
            r.items.iter().all(|i| !i.expression.contains("vec_")),
            "{:?}",
            r.items
        );
        assert!(
            r.items
                .iter()
                .any(|i| i.expression.starts_with("rank(ts_rank(close, "))
        );
        assert!(
            r.skipped
                .iter()
                .any(|s| s.operator == "vec_sum" && s.reason.contains("not a vector field"))
        );
        // Only a vector inner operator: the matrix field runs as it is.
        let alone = rung(0, &[input("close")], &chosen(vec!["vec_sum"]), &spec, &pool);
        assert!(
            alone.items.iter().any(|i| i.expression.starts_with("rank(close")),
            "{:?}",
            alone.items
        );
        assert!(alone.items.iter().all(|i| !i.expression.contains("vec_")));
        // A vector field: the vector operator takes it as it is, once.
        let v = rung(0, &[input("nws_vec")], &chosen(vec!["vec_sum"]), &spec, &pool);
        assert!(
            v.items
                .iter()
                .any(|i| i.expression.starts_with("rank(vec_sum(nws_vec)")),
            "{:?}",
            v.items
        );
        assert!(v.items.iter().all(|i| !i.expression.contains("vec_sum(vec_")));
        // "Every operator" (no nested inner) at RUNG 0: a vector field goes to the vec_* operators as
        // it is — vec_avg(nws_vec), vec_sum(nws_vec) — while every other operator wraps one reducer in
        // the same pass (#86), so rank comes out as rank(vec_*(nws_vec)) rather than being deferred to
        // a later rung.
        let va = op("vec_avg(x)", "Vector");
        let vs = op("vec_sum(x)", "Vector");
        let all = Chosen {
            ops: vec![&rank, &va, &vs],
            inner: Vec::new(),
            notes: Vec::new(),
            left_out: Vec::new(),
        };
        let every = rung(0, &[input("nws_vec")], &all, &spec, &pool);
        assert!(
            every
                .items
                .iter()
                .any(|i| i.expression.starts_with("vec_avg(nws_vec)")),
            "vec_avg direct: {:?}",
            every.items
        );
        assert!(
            every
                .items
                .iter()
                .any(|i| i.expression.starts_with("vec_sum(nws_vec)")),
            "vec_sum direct: {:?}",
            every.items
        );
        assert!(
            every.items.iter().any(|i| i.expression.starts_with("rank(vec_")),
            "a cross-sectional operator wraps a reducer at rung 0: {:?}",
            every.items
        );
        // Still never a reducer nested in a reducer: a vector operator takes the raw field only.
        assert!(
            every
                .items
                .iter()
                .all(|i| !i.expression.contains("vec_sum(vec_") && !i.expression.contains("vec_avg(vec_"))
        );
    }

    #[test]
    fn calls_follow_brains_signatures() {
        assert_eq!(
            call(
                &op("ts_rank(x, d, constant = 0)", "Time Series"),
                "close",
                21,
                "subindustry"
            )
            .unwrap(),
            ("ts_rank(close, 21)".to_string(), true)
        );
        assert_eq!(
            call(&op("group_rank(x, group)", "Group"), "close", 21, "sector")
                .unwrap()
                .0,
            "group_rank(close, sector)"
        );
        assert_eq!(
            call(&op("rank(x, rate=2)", "Cross Sectional"), "close", 21, "g").unwrap(),
            ("rank(close)".into(), false)
        );
        assert_eq!(
            call(&op("kth_element(x, d, k)", "Time Series"), "close", 21, "g")
                .unwrap()
                .0,
            "kth_element(close, 21, k=1)"
        );
        assert_eq!(
            call(
                &op("ts_backfill(x, lookback = d, k=1)", "Time Series"),
                "close",
                63,
                "g"
            )
            .unwrap()
            .0,
            "ts_backfill(close, 63)"
        );
        assert!(
            call(&op("add(x, y, filter = false)", "Arithmetic"), "close", 5, "g")
                .unwrap_err()
                .contains("two")
        );
        assert!(call(&op("ts_corr(x, y, d)", "Time Series"), "close", 5, "g").is_err());
        assert!(
            call(&op("bucket(x, range=\"0, 1, 0.1\")", "Group"), "close", 5, "g")
                .unwrap_err()
                .contains("group")
        );
        assert!(call(&op("max(x, y, ..)", "Arithmetic"), "close", 5, "g").is_err());
        assert_eq!(rung_of("l:2:ts_rank"), Some(2));
        assert_eq!(rung_of("g:abc"), None);
    }

    /// With BRAIN's whole regular catalog, every operator runs on a price field or a vector field
    /// in its rule's forms (multi-input ones with partners, group ones with the grouping), or is
    /// listed with why: none is left out silently.
    /// Your expression bred as rung 0: fields swapped systematically (untouched ones first), the
    /// lookbacks of a quarterly field moved to its windows, operators replaced only by the chosen
    /// set's, and never more expressions than that set has operators.
    #[test]
    fn every_operator_of_the_reference_runs_in_its_rules_forms() {
        use pw_store::catalog::PoolField;
        let mut catalog = MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            catalog.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        let mut fields = Vec::new();
        for (id, kind, ds, cat, users) in [
            ("close", "MATRIX", "pv1", "pv", 0),
            ("volume", "MATRIX", "pv1", "pv", 0),
            ("returns", "MATRIX", "pv1", "pv", 0),
            ("cap", "MATRIX", "pv1", "pv", 0),
            ("nws12_sentiment_vec", "VECTOR", "news12", "news", 0),
            ("vwap", "MATRIX", "pv1", "pv", 4_000),
        ] {
            fields.push(PoolField {
                underutilized: None,
                dataset_underutilized: None,
                id: id.into(),
                kind: kind.into(),
                description: None,
                dataset_id: Some(ds.into()),
                category: Some(cat.into()),
                coverage: Some(0.95),
                user_count: Some(users),
                alpha_count: Some(users * 10),
                value_score: None,
            });
            catalog.add_field(pw_fx::FieldInfo {
                id: id.into(),
                kind: if kind == "VECTOR" {
                    pw_fx::FieldKind::Vector
                } else {
                    pw_fx::FieldKind::Matrix
                },
                dataset: Some(ds.into()),
                category: Some(cat.into()),
            });
        }
        let catalog = std::sync::Arc::new(catalog);
        // Only close untouched: every partner is close's own past, never a crowded field.
        let alone: Vec<PoolField> = fields
            .iter()
            .cloned()
            .map(|mut f| {
                if f.id != "close" {
                    f.user_count = Some(500);
                    f.alpha_count = Some(5_000);
                }
                f
            })
            .collect();
        let pool = Pool::new(fields, Vec::new(), catalog.clone());
        let spec = LadderSpec::default();
        {
            let lone = Pool::new(alone, Vec::new(), catalog.clone());
            let all = ladder_operators(&catalog);
            let chosen = Chosen {
                ops: all,
                inner: Vec::new(),
                notes: Vec::new(),
                left_out: Vec::new(),
            };
            let r = rung(
                0,
                &[Input {
                    expression: "close".into(),
                    parent: None,
                }],
                &chosen,
                &spec,
                &lone,
            );
            for crowded in ["volume", "returns", "vwap", "cap"] {
                assert!(
                    r.items.iter().all(|i| !i.fields.iter().any(|f| f == crowded)),
                    "{crowded} used"
                );
            }
            assert!(
                r.items
                    .iter()
                    .any(|i| i.expression.starts_with("ts_corr(close, ts_delta(close, 1), ")),
                "its own change as the partner"
            );
            assert!(
                r.items.iter().any(|i| i.operator == "group_cartesian_product"
                    && i.expression.contains("bucket(rank(ts_mean(close, ")),
                "its own average as the size series"
            );
        }
        let ops = ladder_operators(&catalog);
        let chosen = Chosen {
            ops: ops.clone(),
            inner: Vec::new(),
            notes: Vec::new(),
            left_out: not_runnable(&catalog),
        };
        let inputs = [
            Input {
                expression: "close".into(),
                parent: None,
            },
            Input {
                expression: "nws12_sentiment_vec".into(),
                parent: None,
            },
        ];
        // Rung 1+ runs every operator in all its rule forms (partners, settings, each quantile).
        // Rung 0 is deliberately one simple form per operator, so the full-forms coverage is checked
        // from rung 1.
        let r = rung(1, &inputs, &chosen, &spec, &pool);
        // Shuffled, not operator after operator, and the same order every time it is built.
        let again = rung(1, &inputs, &chosen, &spec, &pool);
        assert_eq!(
            r.items.iter().map(|i| &i.canonical_hash).collect::<Vec<_>>(),
            again.items.iter().map(|i| &i.canonical_hash).collect::<Vec<_>>()
        );
        let runs = |items: &[RungItem]| {
            items
                .windows(2)
                .filter(|w| w[0].operator == w[1].operator)
                .count()
        };
        let mut by_operator = r.items.clone();
        by_operator.sort_by(|a, b| a.operator.cmp(&b.operator));
        assert!(
            runs(&r.items) * 3 < runs(&by_operator).max(1),
            "{} neighbours share an operator, against {} in operator order",
            runs(&r.items),
            runs(&by_operator)
        );
        // Only untouched fields: neither a crowded field as an input nor as anything's partner.
        let crowded = rung(
            0,
            &[Input {
                expression: "vwap".into(),
                parent: None,
            }],
            &chosen,
            &spec,
            &pool,
        );
        assert!(crowded.items.is_empty());
        assert!(
            crowded
                .skipped
                .iter()
                .any(|s| s.input == "vwap" && s.reason.contains("at most 0 researcher(s) or 0 alpha(s)")),
            "{:?}",
            crowded.skipped
        );
        assert!(
            r.items.iter().all(|i| !i.expression.contains("vwap")),
            "a crowded partner"
        );
        let ran: BTreeSet<&str> = r.items.iter().map(|i| i.operator.as_str()).collect();
        let regular: Vec<&str> = crate::opref::regular().map(|o| o.name.as_str()).collect();
        let silent: Vec<&&str> = regular
            .iter()
            // Blacklisted operators (ts_decay_linear) are filtered out of generation by design, so
            // they neither run nor are recorded as skipped — like an operator the account lacks.
            .filter(|n| {
                !crate::opref::blacklisted(n)
                    && !ran.contains(**n)
                    && !r.skipped.iter().any(|s| s.operator == **n)
            })
            .collect();
        assert!(silent.is_empty(), "left out without a reason: {silent:?}");
        let not_run: Vec<String> = regular
            .iter()
            .filter(|n| !ran.contains(**n) && !crate::opref::blacklisted(n))
            .map(|n| {
                let why: Vec<&str> = r
                    .skipped
                    .iter()
                    .filter(|s| s.operator == *n)
                    .map(|s| s.reason.as_str())
                    .collect();
                format!("{n}: {}", why.join(" | "))
            })
            .collect();
        // Operators that only make sense on positive data or a change (log_diff, ts_returns,
        // convert, ts_product's growth form) may not run on a field with no profile; every other
        // regular operator runs.
        assert!(
            not_run.len() <= 4,
            "{} did not run:\n{}",
            not_run.len(),
            not_run.join("\n")
        );
        // Partners and settings, as the rules say.
        let has = |p: &str| r.items.iter().any(|i| i.expression.starts_with(p));
        assert!(has("ts_corr(close, ts_delta(close, 1), "), "partner");
        // One field per alpha: partners are transformations of the input, never another field.
        let data = ["close", "volume", "returns", "cap", "vwap", "nws12_sentiment_vec"];
        for i in &r.items {
            let read: Vec<&String> = i.fields.iter().filter(|f| data.contains(&f.as_str())).collect();
            assert!(read.len() <= 1, "{} reads {read:?}", i.expression);
        }
        // No rank wrapped around another operator, no scaling to deciles.
        assert!(
            r.items
                .iter()
                .filter(|i| !matches!(i.operator.as_str(), "rank" | "bucket" | "group_cartesian_product"))
                .all(|i| !i.expression.contains("rank(close)") && !i.expression.contains("* 10")),
            "an operator wrapped in rank"
        );
        // Lookbacks turn through the cadence's set, not 21 days everywhere.
        let windows: BTreeSet<u32> = r.items.iter().filter_map(|i| i.window).collect();
        assert!(windows.len() >= 4, "{windows:?}");
        let quantiles: Vec<&str> = r
            .items
            .iter()
            .filter(|i| i.operator == "quantile")
            .map(|i| i.expression.as_str())
            .collect();
        assert!(quantiles.len() >= 3, "each driver: {quantiles:?}");
        assert!(has("group_neutralize(close, subindustry)"));
        assert!(has("vec_sum(nws12_sentiment_vec)"));
        // Every operator's first form comes before any second one.
        let first_second = r
            .items
            .iter()
            .position(|i| i.operator == "rank" && i.expression.contains("rate=0"));
        let last_first = r.items.iter().rposition(|i| i.operator == "zscore");
        if let (Some(a), Some(b)) = (first_second, last_first) {
            assert!(b < a, "zscore's only form comes before rank's second");
        }
    }

    #[test]
    fn strong_negative_results_rank_as_their_negation() {
        let j = |id: &str, sharpe: f64, fitness: f64| Judged {
            id: id.into(),
            expression: format!("rank({id})"),
            sharpe,
            fitness,
            turnover: 0.2,
            passes: sharpe > 0.0,
            unreliable: None,
            reversed: sharpe < 0.0,
            passes_reversed: sharpe < 0.0,
        };
        let all = vec![j("a", 1.3, 1.0), j("b", -2.0, -1.6), j("c", 0.4, 0.2)];
        let order: Vec<&str> = ranked(&all).iter().map(|x| x.id.as_str()).collect();
        assert_eq!(order, ["b", "a", "c"]);
        assert!(all[1].meets(&LadderSpec::default()));
        assert_eq!(all[1].signed_expression(), "-rank(b)");
        assert_eq!(negate("-rank(b)"), "rank(b)");
        assert_eq!(negate("rank(a) + rank(b)"), "-(rank(a) + rank(b))");
        assert_eq!(negate("-(rank(a) + rank(b))"), "rank(a) + rank(b)");
        assert_eq!(negate("-(a) * (b)"), "-(-(a) * (b))");
    }

    #[test]
    fn fitness_breaks_close_sharpe_bands_for_trusted_results() {
        let j = |id: &str, sharpe: f64, fitness: f64, unreliable: bool| Judged {
            id: id.into(),
            expression: id.into(),
            sharpe,
            fitness,
            turnover: 0.2,
            passes: true,
            unreliable: unreliable.then(|| "flat".to_string()),
            reversed: false,
            passes_reversed: false,
        };
        let all = vec![
            j("a", 2.0, 1.1, false),
            j("b", 2.42, 1.4, false),
            j("c", 9.0, 9.0, true),
            j("d", 2.5, 1.1, false),
        ];
        let order: Vec<&str> = ranked(&all).iter().map(|x| x.id.as_str()).collect();
        assert_eq!(order, ["b", "d", "a"]);
        let spec = LadderSpec::default();
        assert!(all[1].meets(&spec) && !all[2].meets(&spec));
    }
}
