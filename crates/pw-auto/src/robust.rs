//! Robustness instruments (roadmap 5.5, docs/RESEARCH-INTEGRITY.md §3).
//!
//! Each instrument turns one alpha into a few variants and says what it costs before anything
//! runs: neighbouring windows on the canonical grid (plateau), the expression with one part removed
//! (ablation), other neutralizations and smaller universes (ladders), `rank(alpha)` (rank test), and
//! the other delay and other regions (transfer). Variants run as `diagnostic` trials linked to the
//! alpha's trial, so they never enter the deflated Sharpe's count; a variant simulated before is
//! reused at no cost. Results are read back by request, so a report is complete whoever ran them.
//!
//! Two checks cost nothing: risk and investability retention from the statistics BRAIN already
//! returned, and time stability from the alpha's daily PnL.

use std::collections::BTreeMap;

use pw_brain::{Settings, SimulationKind};
use pw_fx::Catalog;
use pw_fx::ast::{BinOp, Expr, ExprKind, Program, StmtKind, UnaryOp};
use pw_fx::printer::{format_expr, format_program};
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use pw_store::ledger::TrialKind;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::crew::{neighbour_windows, replace_window};
use crate::race::{
    Duplicate, ManualRequest, Queued, RaceError, Result, TrialLink, find_duplicate, hypothesis_budget,
    queue_linked, request_identity,
};

/// Worst neighbour over centre at or above this is a plateau; below [`KNIFE_EDGE`] a knife edge.
pub const PLATEAU: f64 = 0.7;
pub const KNIFE_EDGE: f64 = 0.4;
/// Removing a part and keeping this share of the Sharpe means the part carries nothing.
pub const DEAD_PART: f64 = 0.95;
/// At most this many ablation variants per alpha.
const MAX_ABLATIONS: usize = 8;
/// At most this many regions to transfer to.
const MAX_REGIONS: usize = 3;
/// The neutralization ladder, coarse to fine; only rungs the account is offered are used.
const LADDER: [&str; 5] = ["MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY", "COUNTRY"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Instrument {
    Plateau,
    Ablation,
    Neutralization,
    Universe,
    Rank,
    Delay,
    Region,
    Decay,
    Truncation,
}

pub const INSTRUMENTS: [Instrument; 9] = [
    Instrument::Plateau,
    Instrument::Ablation,
    Instrument::Neutralization,
    Instrument::Universe,
    Instrument::Decay,
    Instrument::Truncation,
    Instrument::Rank,
    Instrument::Delay,
    Instrument::Region,
];

impl Instrument {
    pub fn as_str(self) -> &'static str {
        match self {
            Instrument::Plateau => "plateau",
            Instrument::Ablation => "ablation",
            Instrument::Neutralization => "neutralization",
            Instrument::Universe => "universe",
            Instrument::Rank => "rank",
            Instrument::Delay => "delay",
            Instrument::Region => "region",
            Instrument::Decay => "decay",
            Instrument::Truncation => "truncation",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        INSTRUMENTS.into_iter().find(|i| i.as_str() == s)
    }

    pub fn title(self) -> &'static str {
        match self {
            Instrument::Plateau => "Plateau",
            Instrument::Ablation => "Ablation",
            Instrument::Neutralization => "Neutralization ladder",
            Instrument::Universe => "Universe ladder",
            Instrument::Rank => "Rank test",
            Instrument::Delay => "Delay transfer",
            Instrument::Region => "Region transfer",
            Instrument::Decay => "Decay ladder",
            Instrument::Truncation => "Truncation ladder",
        }
    }

    pub fn why(self) -> &'static str {
        match self {
            Instrument::Plateau => {
                "Each window moved to its neighbours on the grid 5, 10, 21, 42, 63, 126, 252. A good idea sits on a plateau; a knife edge is a fitted number."
            }
            Instrument::Ablation => {
                "The expression with one part removed at a time. A part whose removal keeps the Sharpe carries nothing: fewer operators and fields are better."
            }
            Instrument::Neutralization => {
                "The same alpha under coarser and finer neutralization. Stable Sharpe across the ladder matters more than the best rung."
            }
            Instrument::Universe => {
                "Smaller universes in the same region. BRAIN's sub-universe test asks for 0.75 × √(sub / universe) × Sharpe."
            }
            Instrument::Rank => {
                "rank(alpha) must keep a positive Sharpe: an alpha that only works on raw values is fragile."
            }
            Instrument::Delay => "The other delay. A delay-0 alpha should keep some delay-1 performance.",
            Instrument::Region => {
                "The idea in other regions you may use, with the same fields: BRAIN's strongest robustness signal."
            }
            Instrument::Decay => {
                "The same alpha with less and more decay. A real signal keeps its Sharpe as it is smoothed; one that needs an exact decay was tuned to it."
            }
            Instrument::Truncation => {
                "Tighter and looser caps on any one stock's weight. If the Sharpe falls when no stock may weigh much, a few names carry it."
            }
        }
    }
}

/// One variant and, once it has run, its result.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub label: String,
    pub expression: String,
    pub settings: Settings,
    pub request_hash: String,
    /// The Sharpe to beat, when the instrument has one (the sub-universe threshold).
    pub threshold: Option<f64>,
    /// `queued`, `running`, `done`, `failed`, or `None` when it has not run.
    pub state: Option<String>,
    pub alpha_id: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
}

/// `pass`, `warn`, `fail`, `pending` (not run, or still running) or `skip` (nothing to vary).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub state: String,
    pub detail: String,
}

impl Verdict {
    fn new(state: &str, detail: impl Into<String>) -> Self {
        Self {
            state: state.into(),
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentView {
    pub instrument: Instrument,
    pub title: &'static str,
    pub why: &'static str,
    /// Simulations still needed to complete it (results that exist cost nothing).
    pub cost: u32,
    pub variants: Vec<Variant>,
    /// Why some variants are missing (fields not in a region, nothing offered), if so.
    pub notes: Vec<String>,
    pub verdict: Verdict,
}

/// A check that costs no simulation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeCheck {
    pub key: &'static str,
    pub label: &'static str,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Robustness {
    pub alpha_id: String,
    pub expression: String,
    pub settings: Settings,
    pub sharpe: Option<f64>,
    /// The trial that produced the alpha, which diagnostics link to.
    pub base_trial: Option<String>,
    pub instruments: Vec<InstrumentView>,
    pub free: Vec<FreeCheck>,
    /// Simulations to run every instrument that is not complete.
    pub cost: u32,
}

impl Robustness {
    pub fn instrument(&self, i: Instrument) -> Option<&InstrumentView> {
        self.instruments.iter().find(|v| v.instrument == i)
    }
}

// ── Expression variants ──────────────────────────────────────────────────────────────────────────

fn children(e: &Expr) -> Vec<&Expr> {
    match &e.kind {
        ExprKind::Unary { expr, .. } => vec![expr],
        ExprKind::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => vec![cond, then, otherwise],
        ExprKind::Call { args, .. } => args.iter().map(|a| &a.value).collect(),
        ExprKind::Member { object, .. } => vec![object],
        _ => Vec::new(),
    }
}

fn preorder<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    out.push(e);
    for c in children(e) {
        preorder(c, out);
    }
}

fn statement_exprs(p: &Program) -> Vec<&Expr> {
    p.stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Assign { value, .. } => Some(value),
            StmtKind::Expr(e) => Some(e),
            StmtKind::Error => None,
        })
        .collect()
}

/// Replaces the `n`-th node (in the order [`preorder`] visits) with `with`.
fn replace_nth(p: &mut Program, n: usize, with: &Expr) {
    fn go(e: &mut Expr, n: usize, i: &mut usize, with: &Expr) -> bool {
        if *i == n {
            *e = with.clone();
            return true;
        }
        *i += 1;
        let kids: Vec<&mut Expr> = match &mut e.kind {
            ExprKind::Unary { expr, .. } => vec![expr],
            ExprKind::Binary { lhs, rhs, .. } => vec![lhs, rhs],
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => vec![cond, then, otherwise],
            ExprKind::Call { args, .. } => args.iter_mut().map(|a| &mut a.value).collect(),
            ExprKind::Member { object, .. } => vec![object],
            _ => Vec::new(),
        };
        kids.into_iter().any(|k| go(k, n, i, with))
    }
    let mut i = 0;
    for s in &mut p.stmts {
        let e = match &mut s.kind {
            StmtKind::Assign { value, .. } => value,
            StmtKind::Expr(e) => e,
            StmtKind::Error => continue,
        };
        if go(e, n, &mut i, with) {
            return;
        }
    }
}

fn short(e: &Expr) -> String {
    let t = format_expr(e);
    if t.chars().count() > 40 {
        format!("{}…", t.chars().take(39).collect::<String>())
    } else {
        t
    }
}

/// The ways one node can be simplified: a term dropped from a sum or product, or an operator
/// unwrapped to its input.
fn simplifications(e: &Expr) -> Vec<(String, Expr)> {
    match &e.kind {
        ExprKind::Binary { op, lhs, rhs } => match op {
            BinOp::Add => vec![
                (format!("without + {}", short(rhs)), (**lhs).clone()),
                (format!("without {} +", short(lhs)), (**rhs).clone()),
            ],
            BinOp::Sub => vec![
                (format!("without − {}", short(rhs)), (**lhs).clone()),
                (
                    format!("without {} −", short(lhs)),
                    Expr {
                        kind: ExprKind::Unary {
                            op: UnaryOp::Neg,
                            expr: rhs.clone(),
                        },
                        span: e.span,
                    },
                ),
            ],
            BinOp::Mul => vec![
                (format!("without × {}", short(rhs)), (**lhs).clone()),
                (format!("without {} ×", short(lhs)), (**rhs).clone()),
            ],
            BinOp::Div => vec![(format!("without ÷ {}", short(rhs)), (**lhs).clone())],
            _ => Vec::new(),
        },
        ExprKind::Call { callee, args } => {
            let first = args.iter().find(|a| a.name.is_none()).map(|a| &a.value);
            match first {
                Some(f) if !matches!(f.kind, ExprKind::Number { .. } | ExprKind::Str { .. }) => {
                    vec![(format!("without {}()", callee.name), f.clone())]
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// Simplified versions of an expression, one part removed each, in reading order.
pub fn ablations(expression: &str) -> Vec<(String, String)> {
    let parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return Vec::new();
    }
    let mut program = parsed.program;
    program.comments.clear();
    let original = format_program(&program);
    let mut nodes = Vec::new();
    for e in statement_exprs(&program) {
        preorder(e, &mut nodes);
    }
    let candidates: Vec<(usize, String, Expr)> = nodes
        .iter()
        .enumerate()
        .flat_map(|(n, e)| simplifications(e).into_iter().map(move |(l, x)| (n, l, x)))
        .collect();
    let mut out: Vec<(String, String)> = Vec::new();
    for (n, label, with) in candidates {
        let mut p = program.clone();
        replace_nth(&mut p, n, &with);
        let text = format_program(&p).trim_end().to_string();
        let trivial = p
            .result()
            .is_none_or(|r| matches!(r.kind, ExprKind::Number { .. } | ExprKind::Str { .. }));
        if trivial || text == original.trim_end() || out.iter().any(|(_, t)| *t == text) {
            continue;
        }
        out.push((label, text));
        if out.len() >= MAX_ABLATIONS {
            break;
        }
    }
    out
}

/// `rank(…)` around the final expression, or `None` when it is ranked already.
pub fn ranked(expression: &str) -> Option<String> {
    let parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    let mut program = parsed.program;
    program.comments.clear();
    let last = program.stmts.last_mut()?;
    let StmtKind::Expr(e) = &mut last.kind else {
        return None;
    };
    if matches!(&e.kind, ExprKind::Call { callee, .. } if callee.name == "rank") {
        return None;
    }
    let inner = e.clone();
    *e = Expr {
        span: inner.span,
        kind: ExprKind::Call {
            callee: pw_fx::ast::Ident {
                name: "rank".into(),
                span: inner.span,
            },
            args: vec![pw_fx::ast::Arg {
                name: None,
                span: inner.span,
                value: inner,
            }],
        },
    };
    Some(format_program(&program).trim_end().to_string())
}

/// The number in a TOP-N universe name (`TOP3000` → 3000, `TOPSP500` → 500).
pub fn universe_size(universe: &str) -> Option<f64> {
    let rest = universe.strip_prefix("TOP")?;
    let digits: String = rest
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<f64>().ok().filter(|n| *n > 0.0)
}

// ── Planning and results ─────────────────────────────────────────────────────────────────────────

/// Why some variants are missing, per instrument.
type Notes = BTreeMap<Instrument, Vec<String>>;

struct Planned {
    instrument: Instrument,
    label: String,
    expression: String,
    settings: Settings,
    threshold: Option<f64>,
}

fn regular(expression: &str, settings: &Settings) -> ManualRequest {
    ManualRequest {
        expression: expression.into(),
        settings: settings.clone(),
        label: None,
        hypothesis_id: None,
        kind: SimulationKind::Regular,
        selection: None,
        combo: None,
    }
}

/// Fields an expression uses that a scope's catalog does not list, or `None` when that scope's
/// catalog has not been fetched (nothing can be said).
fn missing_fields(store: &Store, fields: &[String], scope: &ScopeKey) -> Result<Option<Vec<String>>> {
    let known = store.fields_in_scope(scope)?;
    if known.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        fields
            .iter()
            .filter(|f| !known.iter().any(|(id, _, _)| id == *f))
            .cloned()
            .collect(),
    ))
}

fn pick<'a>(offered: &'a [String], wanted: &str) -> Option<&'a String> {
    offered.iter().find(|x| *x == wanted).or_else(|| offered.first())
}

fn pick_neutralization(offered: &[String], wanted: &str) -> Option<String> {
    if offered.iter().any(|n| n == wanted) {
        return Some(wanted.to_string());
    }
    LADDER
        .iter()
        .find(|l| offered.iter().any(|n| n == *l))
        .map(|s| s.to_string())
        .or_else(|| offered.iter().find(|n| *n != "NONE").cloned())
}

fn plan(
    store: &Store,
    base: &Settings,
    expression: &str,
    sharpe: Option<f64>,
    fields: &[String],
) -> Result<(Vec<Planned>, Notes)> {
    let mut out = Vec::new();
    let mut notes = Notes::new();
    let mut push = |instrument, label: String, expression: String, settings: Settings, threshold| {
        // Shown and sent with every keyword parameter written out (`rank(x, rate=2)`).
        let expression = pw_fx::complete_keywords(&expression, &pw_fx::NoCatalog).unwrap_or(expression);
        out.push(Planned {
            instrument,
            label,
            expression,
            settings,
            threshold,
        })
    };

    for (from, to) in neighbour_windows(expression) {
        push(
            Instrument::Plateau,
            format!("window {from} → {to}"),
            replace_window(expression, from, to),
            base.clone(),
            None,
        );
    }
    for (label, text) in ablations(expression) {
        push(Instrument::Ablation, label, text, base.clone(), None);
    }
    match ranked(expression) {
        Some(text) => push(Instrument::Rank, "rank(alpha)".into(), text, base.clone(), None),
        None => notes
            .entry(Instrument::Rank)
            .or_default()
            .push("The alpha is ranked already; the test is its own result.".into()),
    }

    // Decay: none, half, double and a long one, within what BRAIN takes (0 to 512).
    let mut decays: Vec<u32> = vec![
        0,
        base.decay / 2,
        base.decay.saturating_mul(2).max(4),
        base.decay + 10,
    ];
    decays.retain(|d| *d != base.decay && *d <= 512);
    decays.sort_unstable();
    decays.dedup();
    for d in decays.into_iter().take(3) {
        let mut s = base.clone();
        s.decay = d;
        push(
            Instrument::Decay,
            format!("decay {d}"),
            expression.into(),
            s,
            None,
        );
    }
    // Truncation: tighter (a few names may not carry it) and looser.
    for t in [0.01, 0.03, 0.1] {
        if (t - base.truncation).abs() < 1e-9 {
            continue;
        }
        let mut s = base.clone();
        s.truncation = t;
        push(
            Instrument::Truncation,
            format!("truncation {t}"),
            expression.into(),
            s,
            None,
        );
    }

    let Some(schema) = store.settings_schema()? else {
        for i in [
            Instrument::Neutralization,
            Instrument::Universe,
            Instrument::Delay,
            Instrument::Region,
        ] {
            notes.entry(i).or_default().push(
                "Sync what this account may use (Data screen) to see the ladders and transfers.".into(),
            );
        }
        return Ok((out, notes));
    };
    let it = base.instrument_type.as_str();

    let offered = schema.neutralizations(it, &base.region, base.delay);
    for rung in LADDER {
        if rung != base.neutralization && offered.iter().any(|n| n == rung) {
            let mut s = base.clone();
            s.neutralization = rung.into();
            push(
                Instrument::Neutralization,
                format!("neutralization {rung}"),
                expression.into(),
                s,
                None,
            );
        }
    }

    match universe_size(&base.universe) {
        Some(size) => {
            let mut smaller: Vec<(f64, String)> = schema
                .universes(it, &base.region, base.delay)
                .into_iter()
                .filter_map(|u| universe_size(&u).map(|n| (n, u)))
                .filter(|(n, _)| *n < size)
                .collect();
            smaller.sort_by(|a, b| b.0.total_cmp(&a.0));
            smaller.dedup_by(|a, b| a.0 == b.0);
            for (n, u) in smaller.into_iter().take(3) {
                let mut s = base.clone();
                s.universe = u.clone();
                push(
                    Instrument::Universe,
                    format!("universe {u}"),
                    expression.into(),
                    s,
                    sharpe.map(|sr| pw_quant::brain::sub_universe_threshold(sr, n, size)),
                );
            }
        }
        None => notes.entry(Instrument::Universe).or_default().push(format!(
            "{} is not a TOP-N universe; there is no smaller one to step to.",
            base.universe
        )),
    }

    for d in schema.delays(it, &base.region) {
        if d == base.delay {
            continue;
        }
        let universes = schema.universes(it, &base.region, d);
        let (Some(u), Some(n)) = (
            pick(&universes, &base.universe),
            pick_neutralization(&schema.neutralizations(it, &base.region, d), &base.neutralization),
        ) else {
            continue;
        };
        let scope = ScopeKey::new(it, &base.region, d, u);
        if let Some(missing) = missing_fields(store, fields, &scope)?
            && !missing.is_empty()
        {
            notes
                .entry(Instrument::Delay)
                .or_default()
                .push(format!("Delay {d}: not offered there: {}", missing.join(", ")));
            continue;
        }
        let mut s = base.clone();
        s.delay = d;
        s.universe = u.clone();
        s.neutralization = n;
        push(
            Instrument::Delay,
            format!("delay {d} · {u}"),
            expression.into(),
            s,
            None,
        );
    }

    let mut regions = 0;
    for r in schema.regions(it) {
        if r == base.region || regions >= MAX_REGIONS {
            continue;
        }
        let delays = schema.delays(it, &r);
        let Some(d) = delays
            .iter()
            .copied()
            .find(|d| *d == base.delay)
            .or(delays.first().copied())
        else {
            continue;
        };
        let universes = schema.universes(it, &r, d);
        let Some(u) = universes
            .iter()
            .max_by(|a, b| {
                universe_size(a)
                    .unwrap_or(0.0)
                    .total_cmp(&universe_size(b).unwrap_or(0.0))
            })
            .cloned()
        else {
            continue;
        };
        let scope = ScopeKey::new(it, &r, d, &u);
        if store.may_use(&scope)? == Some(false) {
            continue;
        }
        let Some(n) = pick_neutralization(&schema.neutralizations(it, &r, d), &base.neutralization) else {
            continue;
        };
        match missing_fields(store, fields, &scope)? {
            Some(missing) if !missing.is_empty() => {
                notes
                    .entry(Instrument::Region)
                    .or_default()
                    .push(format!("{r}: not offered there: {}", missing.join(", ")));
                continue;
            }
            None => notes.entry(Instrument::Region).or_default().push(format!(
                "{r}: its catalog is not fetched, so the fields were not checked."
            )),
            _ => {}
        }
        let mut s = base.clone();
        s.region = r.clone();
        s.delay = d;
        s.universe = u.clone();
        s.neutralization = n;
        push(
            Instrument::Region,
            format!("{r} · D{d} · {u}"),
            expression.into(),
            s,
            None,
        );
        regions += 1;
    }
    Ok((out, notes))
}

fn result_of(store: &Store, catalog: &dyn Catalog, p: &Planned) -> Result<Option<Variant>> {
    let req = regular(&p.expression, &p.settings);
    let Some((canonical, request_hash)) = request_identity(&req, catalog) else {
        return Ok(None);
    };
    let mut v = Variant {
        label: p.label.clone(),
        expression: p.expression.clone(),
        settings: p.settings.clone(),
        request_hash: request_hash.clone(),
        threshold: p.threshold,
        state: None,
        alpha_id: None,
        sharpe: None,
        fitness: None,
        turnover: None,
    };
    let (state, alpha) = match find_duplicate(store, &canonical, &request_hash, &p.settings)? {
        Some(Duplicate::Trial { state, alpha_id, .. }) => (Some(state), alpha_id),
        Some(Duplicate::Mirrored { alpha_id }) => (Some("done".to_string()), Some(alpha_id)),
        None => (None, None),
    };
    v.state = state;
    if let Some(a) = &alpha
        && let Some(m) = store.alpha_metric(a, "is")?
    {
        v.sharpe = m.sharpe;
        v.fitness = m.fitness;
        v.turnover = m.turnover;
    }
    v.alpha_id = alpha;
    Ok(Some(v))
}

fn done(vs: &[Variant]) -> Vec<(&Variant, f64)> {
    vs.iter()
        .filter(|v| v.state.as_deref() == Some("done"))
        .filter_map(|v| v.sharpe.map(|s| (v, s)))
        .collect()
}

fn pending(vs: &[Variant]) -> Verdict {
    let running = vs
        .iter()
        .filter(|v| {
            matches!(
                v.state.as_deref(),
                Some("queued" | "running" | "sent" | "planned")
            )
        })
        .count();
    if running > 0 {
        Verdict::new("pending", format!("{running} running"))
    } else {
        Verdict::new("pending", "not run yet")
    }
}

fn verdict(i: Instrument, vs: &[Variant], base: Option<f64>, notes: &[String]) -> Verdict {
    if vs.is_empty() {
        return Verdict::new(
            "skip",
            notes
                .first()
                .cloned()
                .unwrap_or_else(|| "nothing to vary".to_string()),
        );
    }
    let got = done(vs);
    let complete = got.len() == vs.len();
    if got.is_empty() {
        return pending(vs);
    }
    let Some(base) = base.filter(|b| b.abs() > 1e-9) else {
        return Verdict::new("warn", "the alpha has no in-sample Sharpe to compare with");
    };
    let partial = if complete { "" } else { " (so far)" };
    match i {
        Instrument::Plateau => {
            let (worst, s) = got
                .iter()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(v, s)| (v.label.clone(), *s))
                .unwrap_or_default();
            let score = s / base;
            let state = if score >= PLATEAU {
                "pass"
            } else if score >= KNIFE_EDGE {
                "warn"
            } else {
                "fail"
            };
            Verdict::new(
                state,
                format!(
                    "plateau score {score:.2}{partial}: the worst neighbour ({worst}) keeps {:.0}% of the Sharpe{}",
                    score * 100.0,
                    if state == "fail" { "; a knife edge" } else { "" }
                ),
            )
        }
        Instrument::Ablation => {
            let dead: Vec<String> = got
                .iter()
                .filter(|(_, s)| *s >= DEAD_PART * base)
                .map(|(v, _)| v.label.clone())
                .collect();
            if dead.is_empty() {
                Verdict::new("pass", format!("every part carries Sharpe{partial}"))
            } else {
                Verdict::new(
                    "warn",
                    format!(
                        "dead parts{partial}: {}. A simpler alpha does as well.",
                        dead.join("; ")
                    ),
                )
            }
        }
        Instrument::Neutralization => {
            let all: Vec<f64> = got.iter().map(|(_, s)| *s).chain([base]).collect();
            let lo = all.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let text = format!("Sharpe from {lo:.2} to {hi:.2} across the ladder{partial}");
            if lo <= 0.0 {
                Verdict::new("fail", format!("{text}; the sign does not hold"))
            } else if lo < 0.5 * hi {
                Verdict::new("warn", format!("{text}; it depends on the rung"))
            } else {
                Verdict::new("pass", text)
            }
        }
        Instrument::Universe => {
            let failing: Vec<String> = got
                .iter()
                .filter(|(v, s)| v.threshold.is_some_and(|t| *s < t))
                .map(|(v, s)| format!("{} {s:.2} < {:.2}", v.label, v.threshold.unwrap_or_default()))
                .collect();
            if failing.is_empty() {
                Verdict::new(
                    "pass",
                    format!("every smaller universe clears its threshold{partial}"),
                )
            } else {
                Verdict::new(
                    "fail",
                    format!("below the sub-universe threshold: {}", failing.join("; ")),
                )
            }
        }
        Instrument::Rank => {
            let s = got[0].1;
            if s > 0.0 {
                Verdict::new("pass", format!("rank(alpha) keeps Sharpe {s:.2}"))
            } else {
                Verdict::new("fail", format!("rank(alpha) loses it: Sharpe {s:.2}"))
            }
        }
        Instrument::Decay => {
            let all: Vec<f64> = got.iter().map(|(_, s)| *s).chain([base]).collect();
            let lo = all.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let text = format!("Sharpe from {lo:.2} to {hi:.2} across decays{partial}");
            if lo <= 0.0 {
                Verdict::new("fail", format!("{text}; the sign does not hold"))
            } else if lo < 0.6 * base.abs() {
                Verdict::new("warn", format!("{text}; it needs its exact decay"))
            } else {
                Verdict::new("pass", text)
            }
        }
        Instrument::Truncation => {
            let tight: Vec<(String, f64)> = got
                .iter()
                .filter(|(v, _)| v.settings.truncation < 0.05)
                .map(|(v, s)| (v.label.clone(), *s))
                .collect();
            let parts: Vec<String> = got.iter().map(|(v, s)| format!("{} {s:.2}", v.label)).collect();
            let text = parts.join(" · ");
            match tight.iter().min_by(|a, b| a.1.total_cmp(&b.1)) {
                Some((l, s)) if *s < 0.5 * base => Verdict::new(
                    "warn",
                    format!(
                        "{text}; under {l} it keeps {:.0}%: a few names carry it",
                        s / base * 100.0
                    ),
                ),
                _ if got.iter().any(|(_, s)| *s <= 0.0) => {
                    Verdict::new("warn", format!("{text}; the sign does not hold everywhere"))
                }
                _ => Verdict::new("pass", format!("{text}{partial}")),
            }
        }
        Instrument::Delay | Instrument::Region => {
            let parts: Vec<String> = got.iter().map(|(v, s)| format!("{} {s:.2}", v.label)).collect();
            let text = parts.join(" · ");
            if got.iter().any(|(_, s)| *s <= 0.0) {
                Verdict::new("warn", format!("{text}; it does not travel everywhere"))
            } else if got.iter().all(|(_, s)| *s >= 0.5 * base) {
                Verdict::new("pass", format!("{text}{partial}"))
            } else {
                Verdict::new("warn", format!("{text}; weaker away from home"))
            }
        }
    }
}

fn free_checks(store: &Store, alpha_id: &str, base: Option<f64>) -> Result<Vec<FreeCheck>> {
    let mut out = Vec::new();
    let retention = |period: &str| -> Result<Option<f64>> {
        Ok(store
            .alpha_metric(alpha_id, period)?
            .and_then(|m| m.sharpe)
            .zip(base.filter(|b| b.abs() > 1e-9))
            .map(|(s, b)| s / b))
    };
    let rn = retention("rn")?;
    let ic = retention("ic")?;
    let verdict = if rn.is_none() && ic.is_none() {
        Verdict::new(
            "skip",
            "BRAIN reported no risk-neutralised or investability-constrained statistics for this alpha",
        )
    } else {
        let parts: Vec<String> = [("risk-neutralised", rn), ("investability-constrained", ic)]
            .iter()
            .filter_map(|(l, r)| r.map(|r| format!("{l} keeps {:.0}%", r * 100.0)))
            .collect();
        let low = [rn, ic].iter().flatten().any(|r| *r < 0.5);
        Verdict::new(if low { "warn" } else { "pass" }, parts.join(" · "))
    };
    out.push(FreeCheck {
        key: "retention",
        label: "Risk and investability retention",
        verdict,
    });

    let verdict = match store.series(alpha_id, pw_sync::pnl::PNL)? {
        Some(s) if s.len() >= 252 => {
            let mut years: BTreeMap<String, Vec<f64>> = BTreeMap::new();
            for (d, v) in s.days.iter().zip(&s.values) {
                let y = pw_store::series::date_string(*d);
                years.entry(y[..4].to_string()).or_default().push(*v);
            }
            let yearly: Vec<(String, f64)> = years
                .into_iter()
                .filter(|(_, v)| v.len() >= 60)
                .filter_map(|(y, v)| pw_quant::brain::summarize(&v).map(|m| (y, m.sharpe)))
                .collect();
            let recent = s.values.len().saturating_sub(504);
            let last2 = pw_quant::brain::summarize(&s.values[recent..]).map(|m| m.sharpe);
            let full = pw_quant::brain::summarize(&s.values).map(|m| m.sharpe);
            let negative: Vec<&str> = yearly
                .iter()
                .filter(|(_, s)| *s < 0.0)
                .map(|(y, _)| y.as_str())
                .collect();
            let text = format!(
                "{}{}",
                yearly
                    .iter()
                    .map(|(y, s)| format!("{y} {s:.2}"))
                    .collect::<Vec<_>>()
                    .join(" · "),
                last2
                    .map(|s| format!(" · last two years {s:.2}"))
                    .unwrap_or_default()
            );
            let fading = last2.zip(full).is_some_and(|(r, f)| r < 0.5 * f);
            if !negative.is_empty() || fading {
                Verdict::new(
                    "warn",
                    format!("{text}{}", if fading { "; fading recently" } else { "" }),
                )
            } else {
                Verdict::new("pass", text)
            }
        }
        _ => Verdict::new(
            "skip",
            "Fetch the alpha's daily PnL (Data screen) for yearly Sharpe",
        ),
    };
    out.push(FreeCheck {
        key: "stability",
        label: "Time stability",
        verdict,
    });
    out.extend(pnl_checks(store.series(alpha_id, pw_sync::pnl::PNL)?.as_ref()));
    out.extend(stat_checks(store.alpha_metric(alpha_id, "is")?.as_ref()));

    // Correlation with what is live, by local daily PnL.
    let verdict = match store.local_correlations(
        alpha_id,
        pw_store::integrity::CorrelationScope::Submitted,
        3,
    )? {
        Some(top) if !top.is_empty() => {
            let best = &top[0];
            let text = format!(
                "strongest with a live alpha: {:.2} ({}){}",
                best.rho,
                best.alpha_id,
                if top.len() > 1 {
                    format!(
                        ", then {}",
                        top[1..]
                            .iter()
                            .map(|c| format!("{:.2}", c.rho))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                } else {
                    String::new()
                }
            );
            if best.rho.abs() > 0.7 {
                Verdict::new(
                    "fail",
                    format!(
                        "{text}; above BRAIN's 0.7 self-correlation limit: Workbench → Decorrelate for variants"
                    ),
                )
            } else if best.rho.abs() > 0.5 {
                Verdict::new("warn", format!("{text}; it adds less diversification"))
            } else {
                Verdict::new("pass", text)
            }
        }
        Some(_) => Verdict::new("pass", "no live alpha with daily PnL to correlate with"),
        None => Verdict::new(
            "skip",
            "Fetch the alpha's daily PnL (Data screen) to correlate it with your live alphas",
        ),
    };
    out.push(FreeCheck {
        key: "correlation",
        label: "Correlation with live alphas",
        verdict,
    });

    // Selection luck: the deflated Sharpe against its family.
    let verdict = match store.family_integrity(alpha_id, 1_260)? {
        Some(f) => {
            let text = format!(
                "deflated Sharpe {:.2} (rank {} of {} in its family; luck alone would reach {:.2})",
                f.deflated, f.rank, f.family_size, f.luck_benchmark
            );
            if f.deflated < 0.5 {
                Verdict::new(
                    "fail",
                    format!("{text}: more likely the best of many tries than skill"),
                )
            } else if f.deflated < 0.9 {
                Verdict::new("warn", text)
            } else {
                Verdict::new("pass", text)
            }
        }
        None => Verdict::new("skip", "No family or in-sample Sharpe to judge selection luck by"),
    };
    out.push(FreeCheck {
        key: "luck",
        label: "Selection luck",
        verdict,
    });
    Ok(out)
}

/// The longest stretch, in days, that cumulative PnL spent below its previous high.
fn longest_underwater(values: &[f64]) -> usize {
    let (mut cum, mut peak, mut run, mut longest) = (0.0f64, 0.0f64, 0usize, 0usize);
    for v in values {
        cum += v;
        if cum >= peak {
            peak = cum;
            run = 0;
        } else {
            run += 1;
            longest = longest.max(run);
        }
    }
    longest
}

/// Checks from the daily PnL alone: how much of it a few days made, the longest time under water,
/// and how steady its rolling one-year Sharpe is.
fn pnl_checks(series: Option<&pw_store::series::Series>) -> Vec<FreeCheck> {
    let skip = |key, label, why: &str| FreeCheck {
        key,
        label,
        verdict: Verdict::new("skip", why),
    };
    let Some(s) = series.filter(|s| s.len() >= 252) else {
        let why = "Fetch the alpha's daily PnL (Data screen) for this check";
        return vec![
            skip("concentration", "PnL concentration", why),
            skip("underwater", "Time under water", why),
            skip("rolling", "Rolling one-year Sharpe", why),
        ];
    };
    let v = &s.values;
    let mut out = Vec::new();
    // A few days making most of it is luck more than a repeatable edge.
    let total: f64 = v.iter().sum();
    let verdict = if total <= 0.0 {
        Verdict::new("fail", "the PnL does not add up to a gain")
    } else {
        let mut sorted = v.clone();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let best: f64 = sorted.iter().take(10).sum();
        let share = best / total;
        let text = format!(
            "the best 10 of {} days make {:.0}% of the PnL",
            v.len(),
            share * 100.0
        );
        if share > 0.8 {
            Verdict::new("fail", format!("{text}: a few days carry it"))
        } else if share > 0.4 {
            Verdict::new("warn", text)
        } else {
            Verdict::new("pass", text)
        }
    };
    out.push(FreeCheck {
        key: "concentration",
        label: "PnL concentration",
        verdict,
    });
    let days = longest_underwater(v);
    let text = format!(
        "longest time below its previous high: {days} trading days (about {:.1} years)",
        days as f64 / 252.0
    );
    let verdict = if days > 504 {
        Verdict::new("fail", text)
    } else if days > 252 {
        Verdict::new("warn", text)
    } else {
        Verdict::new("pass", text)
    };
    out.push(FreeCheck {
        key: "underwater",
        label: "Time under water",
        verdict,
    });
    // One-year windows, a month apart.
    let rolling: Vec<f64> = (252..=v.len())
        .step_by(21)
        .filter_map(|end| pw_quant::brain::summarize(&v[end - 252..end]).map(|m| m.sharpe))
        .collect();
    let verdict = if rolling.is_empty() {
        Verdict::new("skip", "not a full year of daily PnL")
    } else {
        let positive = rolling.iter().filter(|x| **x > 0.0).count() as f64 / rolling.len() as f64;
        let worst = rolling.iter().copied().fold(f64::INFINITY, f64::min);
        let text = format!(
            "positive in {:.0}% of one-year windows; the worst {worst:.2}",
            positive * 100.0
        );
        if positive < 0.6 {
            Verdict::new("fail", text)
        } else if positive < 0.85 || worst < -1.0 {
            Verdict::new("warn", text)
        } else {
            Verdict::new("pass", text)
        }
    };
    out.push(FreeCheck {
        key: "rolling",
        label: "Rolling one-year Sharpe",
        verdict,
    });
    out
}

/// Checks from BRAIN's in-sample statistics: what is left after trading costs, and how many
/// stocks it holds on each side.
fn stat_checks(is: Option<&pw_store::alphas::Metrics>) -> Vec<FreeCheck> {
    let mut out = Vec::new();
    let verdict = match is.and_then(|m| m.margin) {
        Some(m) => {
            let bps = m * 10_000.0;
            let text = format!("margin {bps:.1} bps a trade");
            if bps < 2.0 {
                Verdict::new("fail", format!("{text}: costs would take most of it"))
            } else if bps < 5.0 {
                Verdict::new("warn", format!("{text}: thin after costs"))
            } else {
                Verdict::new("pass", text)
            }
        }
        None => Verdict::new("skip", "BRAIN reported no margin for this alpha"),
    };
    out.push(FreeCheck {
        key: "margin",
        label: "Cost sensitivity",
        verdict,
    });
    let verdict = match is.and_then(|m| m.long_count.zip(m.short_count)) {
        Some((l, s)) => {
            let text = format!("{l:.0} long and {s:.0} short on average");
            let thin = l.min(s);
            let lopsided = l.max(s) / thin.max(1.0);
            if thin < 30.0 {
                Verdict::new("fail", format!("{text}: too few names on one side"))
            } else if thin < 100.0 || lopsided > 3.0 {
                Verdict::new(
                    "warn",
                    format!(
                        "{text}: {}",
                        if thin < 100.0 {
                            "few names on one side"
                        } else {
                            "one side much larger"
                        }
                    ),
                )
            } else {
                Verdict::new("pass", text)
            }
        }
        None => Verdict::new("skip", "BRAIN reported no long and short counts for this alpha"),
    };
    out.push(FreeCheck {
        key: "breadth",
        label: "Breadth of positions",
        verdict,
    });
    out
}

/// Every instrument for an alpha: its variants, what is left to run and the verdict so far.
pub fn robustness(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> Result<Robustness> {
    let a = store.alpha(alpha_id)?;
    if a.kind == Some(SimulationKind::Super) {
        return Err(RaceError::Invalid(
            "robustness instruments vary a regular alpha's expression and settings; a SuperAlpha has none to vary".into(),
        ));
    }
    let expression = a
        .regular
        .as_ref()
        .and_then(|c| c.code.clone())
        .filter(|c| !c.trim().is_empty())
        .ok_or_else(|| RaceError::Invalid(format!("alpha {alpha_id} has no expression in the warehouse")))?;
    let settings = a
        .settings
        .clone()
        .ok_or_else(|| RaceError::Invalid(format!("alpha {alpha_id} has no settings in the warehouse")))?;
    let sharpe = store
        .alpha_metric(alpha_id, "is")?
        .and_then(|m| m.sharpe)
        .or_else(|| a.in_sample.as_ref().and_then(|s| s.sharpe));
    let report = pw_fx::check(&expression, catalog, &pw_fx::CheckOptions::default());
    let fields: Vec<String> = report
        .analysis
        .as_ref()
        .map(|an| {
            an.fields
                .iter()
                .filter(|f| pw_fx::catalog::common_group(&f.name).is_none())
                .map(|f| f.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let (planned, mut notes) = plan(store, &settings, &expression, sharpe, &fields)?;
    let mut by: BTreeMap<Instrument, Vec<Variant>> = BTreeMap::new();
    for p in &planned {
        match result_of(store, catalog, p)? {
            Some(v) => by.entry(p.instrument).or_default().push(v),
            None => notes
                .entry(p.instrument)
                .or_default()
                .push(format!("{} does not compile; left out", p.label)),
        }
    }
    let instruments: Vec<InstrumentView> = INSTRUMENTS
        .iter()
        .map(|&i| {
            let variants = by.remove(&i).unwrap_or_default();
            let notes = notes.remove(&i).unwrap_or_default();
            InstrumentView {
                instrument: i,
                title: i.title(),
                why: i.why(),
                cost: variants.iter().filter(|v| v.state.is_none()).count() as u32,
                verdict: verdict(i, &variants, sharpe, &notes),
                variants,
                notes,
            }
        })
        .collect();
    Ok(Robustness {
        alpha_id: alpha_id.into(),
        cost: instruments.iter().map(|i| i.cost).sum(),
        base_trial: store.trial_for_alpha(alpha_id)?.map(|t| t.id),
        free: free_checks(store, alpha_id, sharpe)?,
        instruments,
        expression,
        settings,
        sharpe,
    })
}

/// Queues the variants of these instruments that have no result yet, as diagnostic trials linked to
/// the alpha's trial (and its hypothesis, when it still takes trials).
pub fn queue_robustness(
    store: &Store,
    catalog: &dyn Catalog,
    alpha_id: &str,
    instruments: &[Instrument],
) -> Result<Vec<Queued>> {
    let r = robustness(store, catalog, alpha_id)?;
    let hypothesis = match &r.base_trial {
        Some(t) => match store.hypothesis_of_trial(t)? {
            Some(h) if hypothesis_budget(store, &h)?.refused.is_none() => Some(h),
            _ => None,
        },
        None => None,
    };
    let mut requests: Vec<(ManualRequest, TrialLink)> = Vec::new();
    for view in r
        .instruments
        .iter()
        .filter(|v| instruments.contains(&v.instrument))
    {
        for v in view.variants.iter().filter(|v| v.state.is_none()) {
            let mut req = regular(&v.expression, &v.settings);
            req.label = Some(format!("robustness · {} · {}", view.instrument.as_str(), v.label));
            req.hypothesis_id = hypothesis.clone();
            requests.push((
                req,
                TrialLink {
                    origin: pw_store::ledger::Origin::Human,
                    kind: TrialKind::Diagnostic,
                    parent_trial_id: r.base_trial.clone(),
                    capsule: json!({ "robustOf": alpha_id, "instrument": view.instrument.as_str(), "variant": v.label }),
                },
            ));
        }
    }
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let linked: Vec<(&ManualRequest, TrialLink)> = requests.iter().map(|(r, l)| (r, l.clone())).collect();
    queue_linked(store, catalog, &linked, false)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn ablation_drops_one_part_at_a_time() {
        let v = ablations("rank(ts_mean(close, 21)) + rank(volume)");
        let texts: Vec<&str> = v.iter().map(|(_, t)| t.as_str()).collect();
        assert!(texts.contains(&"rank(ts_mean(close, 21))"));
        assert!(texts.contains(&"rank(volume)"));
        assert!(texts.contains(&"ts_mean(close, 21) + rank(volume)"));
        assert!(texts.contains(&"rank(close) + rank(volume)"));
        assert!(v.iter().any(|(l, _)| l == "without + rank(volume)"));
        assert!(v.len() <= MAX_ABLATIONS);
        // A subtraction keeps its sign when the first term goes.
        let s = ablations("rank(close) - rank(volume)");
        assert!(s.iter().any(|(_, t)| t == "-rank(volume)"));
        // Assignments are simplified too.
        let p = ablations("r = ts_mean(returns, 21);\ngroup_neutralize(rank(r), industry)");
        assert!(p.iter().any(|(_, t)| t.starts_with("r = returns;")));
        assert!(p.iter().any(|(_, t)| t.ends_with("\nrank(r)")));
        assert!(ablations("rank(").is_empty());
    }

    #[test]
    fn the_rank_test_wraps_the_final_expression_once() {
        assert_eq!(ranked("ts_mean(close, 5)").unwrap(), "rank(ts_mean(close, 5))");
        assert_eq!(ranked("x = close;\n-x").unwrap(), "x = close;\nrank(-x)");
        assert!(ranked("rank(close)").is_none());
    }

    #[test]
    fn universe_sizes_come_from_their_names() {
        assert_eq!(universe_size("TOP3000"), Some(3000.0));
        assert_eq!(universe_size("TOPSP500"), Some(500.0));
        assert_eq!(universe_size("MINVOL1M"), None);
    }
}

#[cfg(test)]
mod free_check_tests {
    use super::*;

    fn series(values: Vec<f64>) -> pw_store::series::Series {
        let days: Vec<i32> = (0..values.len() as i32).map(|d| 18_000 + d).collect();
        pw_store::series::Series::new(days, values).unwrap()
    }

    fn state(checks: &[FreeCheck], key: &str) -> String {
        checks
            .iter()
            .find(|c| c.key == key)
            .map(|c| c.verdict.state.clone())
            .unwrap_or_default()
    }

    #[test]
    fn free_checks_read_what_is_stored() {
        assert_eq!(longest_underwater(&[1.0, -1.0, -1.0, 0.5, 2.0, -0.1]), 3);
        // A steady earner: many small gains, losses spread out.
        let steady: Vec<f64> = (0..1_000).map(|i| if i % 4 == 0 { -0.6 } else { 0.5 }).collect();
        let c = pnl_checks(Some(&series(steady)));
        assert_eq!(state(&c, "concentration"), "pass", "{c:#?}");
        assert_eq!(state(&c, "underwater"), "pass");
        assert_eq!(state(&c, "rolling"), "pass");
        // A few big days and a long slide.
        let mut lucky: Vec<f64> = vec![-0.05; 1_000];
        for d in [10, 20, 30] {
            lucky[d] = 30.0;
        }
        let c = pnl_checks(Some(&series(lucky)));
        assert_eq!(state(&c, "concentration"), "fail", "{c:#?}");
        assert_eq!(state(&c, "underwater"), "fail");
        assert!(pnl_checks(None).iter().all(|c| c.verdict.state == "skip"));
        let m = pw_store::alphas::Metrics {
            margin: Some(0.0003),
            long_count: Some(40.0),
            short_count: Some(900.0),
            ..Default::default()
        };
        let c = stat_checks(Some(&m));
        assert_eq!(state(&c, "margin"), "warn");
        assert_eq!(state(&c, "breadth"), "warn");
    }
}
