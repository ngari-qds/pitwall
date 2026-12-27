//! Semantic profiles: what each data field measures and how often it changes, and what each
//! operator needs and gives, so a draft combines data and operators that make sense together.
//!
//! - A **field profile** says the field's kind (a category code, a date, a yes/no flag, a count, a
//!   change, a price, a size, a ratio, a score, a level), how often it changes (daily, slowly such
//!   as quarterly fundamentals, or in sparse events such as news) and its unit. It is read from the
//!   field's id, BRAIN's description, its type, its dataset's category and its coverage; the AI
//!   Engineer may classify a dataset's fields, and you may correct any of them (both are kept).
//! - An **operator profile** says what an operator does (a time-series transform, a relation of two
//!   series, a smoother, a change, a dispersion, an order statistic, a group or vector operator, one
//!   that needs a positive input), read from the account's own operator list: its name, category and
//!   signature. Nothing is listed per operator.
//! - [`fit`] judges an operator on given fields: **good**, **poor** (drawn rarely), or **wrong**
//!   (never: `ts_regression` on a yes/no flag, `log` of a change, a category code ranked as a
//!   number, a 5-day change of a quarterly figure).
//! - [`review`] and [`repair`] read any expression (a template's instance, a mutation, the AI's
//!   draft, yours) and move what is wrong to the nearest thing that is right: a window too short for
//!   the data lengthened, a dispersion of a flag made its frequency, `log` of a signed value made
//!   `s_log_1p`; what has no near fix is said and the draft dropped.
//! - Data-category **recipes** start the bandit with what usually works in each category
//!   (fundamentals compared within industry over quarters, analyst revisions, news as decayed
//!   events…), and [`Learned`] steers operators toward the field kinds they have worked on in this
//!   account's own simulations.

use std::collections::HashMap;

use pw_fx::ast::{ExprKind, StmtKind};
use pw_fx::{MemoryCatalog, OperatorInfo};
use pw_store::catalog::PoolField;
use serde::{Deserialize, Serialize};

use crate::grammar::Shape;
use crate::rng::Rng;
use crate::semantics::Meaning;

/// What a field's values are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A label coded as a number (sector code, exchange, rating class): never ranked or averaged.
    Category,
    Timestamp,
    Flag,
    Count,
    Change,
    Price,
    Size,
    Ratio,
    Score,
    Level,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Category,
        Kind::Timestamp,
        Kind::Flag,
        Kind::Count,
        Kind::Change,
        Kind::Price,
        Kind::Size,
        Kind::Ratio,
        Kind::Score,
        Kind::Level,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Category => "category",
            Kind::Timestamp => "timestamp",
            Kind::Flag => "flag",
            Kind::Count => "count",
            Kind::Change => "change",
            Kind::Price => "price",
            Kind::Size => "size",
            Kind::Ratio => "ratio",
            Kind::Score => "score",
            Kind::Level => "level",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Kind::ALL
            .into_iter()
            .find(|k| k.as_str().eq_ignore_ascii_case(s.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Category => "category code",
            Kind::Timestamp => "date or time",
            Kind::Flag => "yes/no flag",
            Kind::Count => "count",
            Kind::Change => "change or return",
            Kind::Price => "price",
            Kind::Size => "size or amount",
            Kind::Ratio => "ratio",
            Kind::Score => "score",
            Kind::Level => "level",
        }
    }

    /// Positive by nature: may go into `log` or `sqrt`.
    pub fn positive(self) -> bool {
        matches!(self, Kind::Price | Kind::Size)
    }

    /// A continuous number that has a spread over time (it can be correlated or regressed).
    pub fn continuous(self) -> bool {
        matches!(
            self,
            Kind::Change | Kind::Price | Kind::Size | Kind::Ratio | Kind::Score | Kind::Level | Kind::Count
        )
    }

    /// The vector reducer that suits a VECTOR field of this kind.
    pub fn reducer(self) -> &'static str {
        match self {
            Kind::Timestamp | Kind::Flag => "vec_count",
            Kind::Count | Kind::Size => "vec_sum",
            _ => "vec_avg",
        }
    }
}

impl From<Meaning> for Kind {
    fn from(m: Meaning) -> Self {
        match m {
            Meaning::Timestamp => Kind::Timestamp,
            Meaning::Flag => Kind::Flag,
            Meaning::Count => Kind::Count,
            Meaning::Change => Kind::Change,
            Meaning::Price => Kind::Price,
            Meaning::Size => Kind::Size,
            Meaning::Ratio => Kind::Ratio,
            Meaning::Score => Kind::Score,
            Meaning::Level => Kind::Level,
        }
    }
}

/// How often a field's values change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cadence {
    /// Every day (prices, volumes, model outputs, daily estimates).
    Daily,
    /// A few times a year (quarterly and annual fundamentals): a short change is zero most days.
    Slow,
    /// In sparse events (news, filings, insider trades): mostly missing between events.
    Event,
}

impl Cadence {
    pub fn as_str(self) -> &'static str {
        match self {
            Cadence::Daily => "daily",
            Cadence::Slow => "slow",
            Cadence::Event => "event",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Cadence::Daily, Cadence::Slow, Cadence::Event]
            .into_iter()
            .find(|c| c.as_str().eq_ignore_ascii_case(s.trim()))
    }

    /// Windows (in trading days) that suit the cadence.
    pub fn windows(self) -> &'static [u32] {
        match self {
            Cadence::Daily => &[3, 5, 10, 21, 42, 63, 126, 252],
            Cadence::Slow => &[63, 126, 252, 504],
            Cadence::Event => &[5, 10, 21, 42, 63],
        }
    }

    /// The shortest window that means something here.
    pub fn min_window(self) -> u32 {
        self.windows()[0]
    }
}

/// What a quantity is measured in, so a ratio divides like with like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Money,
    Shares,
    /// Unitless or unknown.
    None,
}

/// Who said what a field is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Rules,
    Ai,
    You,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldProfile {
    pub kind: Kind,
    pub cadence: Cadence,
    pub unit: Unit,
    /// Fewer than half the instruments have a value on a typical day.
    pub sparse: bool,
    pub source: Source,
}

impl FieldProfile {
    pub fn summary(&self) -> String {
        format!("{} · {}", self.kind.label(), self.cadence.as_str())
    }
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// A field's profile by the rules: its id and description, type, dataset category and coverage.
pub fn rules(f: &PoolField) -> FieldProfile {
    let id = f.id.to_ascii_lowercase();
    let d = f.description.as_deref().unwrap_or_default().to_ascii_lowercase();
    let both = format!("{id} {d}");
    let category = f.category.as_deref().unwrap_or_default().to_ascii_lowercase();
    let vector = f.kind.eq_ignore_ascii_case("VECTOR");
    let kind = if f.kind.eq_ignore_ascii_case("GROUP")
        || has(
            &d,
            &[
                "classification code",
                "industry code",
                "sector code",
                "country code",
                "exchange code",
                "identifier",
                "categorical",
                "category of",
                "class of",
            ],
        )
        || ["_code", "_class", "_classification", "_cat"]
            .iter()
            .any(|s| id.ends_with(s))
    {
        Kind::Category
    } else {
        Kind::from(crate::semantics::meaning(&f.id, f.description.as_deref()))
    };
    let slow_words = [
        "quarterly",
        "annual",
        "fiscal",
        "ttm",
        "trailing twelve",
        "balance sheet",
        "income statement",
        "cash flow statement",
        "10-k",
        "10-q",
        "semi-annual",
        "yearly",
    ];
    let event_words = [
        "news",
        "article",
        "headline",
        "filing",
        "insider",
        "announcement",
        "event",
        "transcript",
        "tweet",
        "social",
        "conference call",
    ];
    let cadence = if has(&category, &["fundamental"]) || has(&both, &slow_words) {
        Cadence::Slow
    } else if vector
        || has(&category, &["news", "sentiment", "social", "insider", "event"])
        || has(&both, &event_words)
    {
        Cadence::Event
    } else {
        Cadence::Daily
    };
    let unit = match kind {
        Kind::Price => Unit::Money,
        Kind::Size if has(&both, &["volume", "shares", "adv", "float"]) => Unit::Shares,
        Kind::Size => Unit::Money,
        _ => Unit::None,
    };
    FieldProfile {
        kind,
        cadence,
        unit,
        sparse: cadence == Cadence::Event || f.coverage.is_some_and(|c| c < 0.5),
        source: Source::Rules,
    }
}

/// A stored correction (by you or the AI) applied over the rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Override {
    pub kind: Option<Kind>,
    pub cadence: Option<Cadence>,
    pub source: Source,
}

/// Profiles for fields, with corrections applied.
pub fn profiles<'a>(
    fields: impl IntoIterator<Item = &'a PoolField>,
    overrides: &HashMap<String, Override>,
) -> HashMap<String, FieldProfile> {
    fields
        .into_iter()
        .map(|f| {
            let mut p = rules(f);
            if let Some(o) = overrides.get(&f.id) {
                if let Some(k) = o.kind {
                    p.kind = k;
                    p.unit = match k {
                        Kind::Price => Unit::Money,
                        Kind::Size => p.unit,
                        _ => Unit::None,
                    };
                }
                if let Some(c) = o.cadence {
                    p.cadence = c;
                    p.sparse = c == Cadence::Event || p.sparse;
                }
                p.source = o.source;
            }
            (f.id.clone(), p)
        })
        .collect()
}

/// Corrections stored for this account: `field id → override`.
pub fn load_overrides(store: &pw_store::Store) -> HashMap<String, Override> {
    store
        .field_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            (
                r.field_id,
                Override {
                    kind: r.kind.as_deref().and_then(Kind::parse),
                    cadence: r.cadence.as_deref().and_then(Cadence::parse),
                    source: match r.source.as_str() {
                        "ai" => Source::Ai,
                        _ => Source::You,
                    },
                },
            )
        })
        .collect()
}

// ── Operators ────────────────────────────────────────────────────────────────────────────────────

/// What an operator does, as far as meaning goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpProfile {
    /// Over a lookback (`ts_*`, the Time Series category).
    pub temporal: bool,
    /// A relation between two series (`ts_corr`, `ts_covariance`, `ts_regression`).
    pub pair: bool,
    /// Fits one series on another (`ts_regression`, `regression_neut`).
    pub regression: bool,
    /// An average or sum over time (`ts_mean`, `ts_decay_linear`, `ts_sum`).
    pub smoother: bool,
    /// A change over time (`ts_delta`, `ts_returns`).
    pub change: bool,
    /// A spread or shape over time (`ts_std_dev`, `ts_zscore`, `ts_skewness`, `ts_ir`).
    pub dispersion: bool,
    /// An order statistic (`rank`, `ts_rank`, `quantile`, `ts_arg_max`).
    pub order: bool,
    /// Needs a positive input (`log`, `sqrt`, `inverse`).
    pub positive_input: bool,
    pub group: bool,
    pub vector: bool,
}

/// An operator's profile from its name, category and signature (the account's own definition).
pub fn op_profile(op: &OperatorInfo) -> OpProfile {
    let name = op.name.to_ascii_lowercase();
    let category = op.category.as_deref().unwrap_or_default().to_ascii_lowercase();
    let stem = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let series = op
        .signature
        .as_ref()
        .map(|s| {
            s.params
                .iter()
                .filter(|p| p.required() && !["d", "group", "k", "n"].contains(&p.name.as_str()))
                .count()
        })
        .unwrap_or(1);
    let temporal = category.contains("time series") || name.starts_with("ts_");
    OpProfile {
        temporal,
        pair: temporal && (series >= 2 || stem(&["corr", "covariance", "regression", "_co_"])),
        regression: stem(&["regression", "_neut", "_proj", "theilsen"]),
        smoother: stem(&["mean", "decay", "sum", "average", "median", "product"]) && !stem(&["arg"]),
        change: stem(&["delta", "returns", "_diff", "log_diff", "momentum"]),
        dispersion: stem(&[
            "std", "variance", "zscore", "skew", "kurt", "entropy", "moment", "_ir", "scale",
        ]),
        order: stem(&["rank", "quantile", "arg_max", "arg_min", "percentage"]),
        positive_input: ["log", "sqrt", "inverse", "log_diff", "arc_cos", "arc_sin"].contains(&name.as_str()),
        group: category.contains("group") || name.starts_with("group_"),
        vector: category.contains("vector") || name.starts_with("vec_"),
    }
}

/// Profiles of every operator in a catalog.
pub fn op_profiles(catalog: &MemoryCatalog) -> HashMap<String, OpProfile> {
    catalog
        .operators
        .values()
        .map(|o| (o.name.clone(), op_profile(o)))
        .collect()
}

/// How well an operator suits its inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    Good,
    /// Rarely sensible: drawn far less often.
    Poor(String),
    /// Never sensible: not drawn, and repaired or dropped in a draft.
    Wrong(String),
}

impl Fit {
    pub fn weight(&self) -> f64 {
        match self {
            Fit::Good => 1.0,
            Fit::Poor(_) => 0.15,
            Fit::Wrong(_) => 0.0,
        }
    }

    pub fn is_wrong(&self) -> bool {
        matches!(self, Fit::Wrong(_))
    }

    fn worse(self, other: Fit) -> Fit {
        match (&self, &other) {
            (Fit::Wrong(_), _) => self,
            (_, Fit::Wrong(_)) => other,
            (Fit::Poor(_), _) => self,
            (_, Fit::Poor(_)) => other,
            _ => Fit::Good,
        }
    }
}

/// Judges an operator on the fields it is given (each as profiled), with its lookback.
pub fn fit(op: &OpProfile, inputs: &[&FieldProfile], window: Option<u32>) -> Fit {
    let mut out = Fit::Good;
    for p in inputs {
        let f = fit_one(op, p, window);
        out = out.worse(f);
    }
    if op.pair && inputs.len() >= 2 {
        let (a, b) = (inputs[0], inputs[1]);
        if a.cadence != b.cadence && (a.cadence == Cadence::Slow || b.cadence == Cadence::Slow) {
            out = out.worse(Fit::Poor(
                "a quarterly figure and a daily one barely move together over a lookback".into(),
            ));
        }
        if a.sparse || b.sparse {
            out = out.worse(Fit::Poor(
                "sparse event data rarely overlaps enough days to relate two series".into(),
            ));
        }
    }
    out
}

fn fit_one(op: &OpProfile, p: &FieldProfile, window: Option<u32>) -> Fit {
    if op.group || op.vector {
        return Fit::Good;
    }
    match p.kind {
        Kind::Category => {
            return Fit::Wrong(
                "a category code is a label, not a number: use it as a group, never ranked or averaged"
                    .into(),
            );
        }
        Kind::Timestamp => {
            return Fit::Wrong("a date is not a number to transform: count the days since it changed".into());
        }
        Kind::Flag if op.pair || op.regression => {
            return Fit::Wrong(
                "a yes/no flag has no spread to correlate or regress; its frequency (a mean over the lookback) does".into(),
            );
        }
        Kind::Flag if op.dispersion => {
            return Fit::Wrong(
                "the spread of a yes/no flag says only how often it flips; take its mean over the lookback"
                    .into(),
            );
        }
        Kind::Flag if op.change => {
            return Fit::Poor("a flag's change is ±1 only on the days it flips".into());
        }
        _ => {}
    }
    if op.positive_input {
        match p.kind {
            Kind::Change | Kind::Score => {
                return Fit::Wrong(
                    "this needs a positive value and a change or score is often zero or negative".into(),
                );
            }
            Kind::Price | Kind::Size => {}
            _ => return Fit::Poor("this needs a positive value and this one may not be".into()),
        }
    }
    if op.temporal
        && let Some(w) = window
    {
        let min = p.cadence.min_window();
        if p.cadence == Cadence::Slow && w < min {
            return if op.change || op.dispersion || op.pair {
                Fit::Wrong(format!(
                    "a figure that changes a few times a year is flat over {w} days: use {min} days or more"
                ))
            } else {
                Fit::Poor(format!(
                    "a figure that changes a few times a year needs a lookback of {min} days or more"
                ))
            };
        }
        if p.cadence == Cadence::Event && w > 126 && op.change {
            return Fit::Poor("event data is mostly missing; a long change compares stale values".into());
        }
    }
    if op.pair && p.sparse {
        return Fit::Poor("sparse data rarely overlaps enough days to relate two series".into());
    }
    Fit::Good
}

/// A window within `[lo, hi]` that suits the cadence (the cadence's own windows when none fall in
/// the range).
pub fn window(rng: &mut Rng, cadence: Cadence, lo: u32, hi: u32) -> u32 {
    let grid: Vec<u32> = cadence
        .windows()
        .iter()
        .copied()
        .filter(|w| (lo..=hi).contains(w))
        .collect();
    let grid = if grid.is_empty() {
        cadence.windows().to_vec()
    } else {
        grid
    };
    grid[rng.below(grid.len())]
}

// ── Recipes: what usually works per data category ───────────────────────────────────────────────

/// The bandit's starting belief (α, β) for a grammar shape on a data category: what usually works
/// there starts ahead, what rarely does starts behind, and simulations decide from then on.
pub fn recipe_prior(category: &str, shape: Shape) -> (f64, f64) {
    use Shape::*;
    let c = category.to_ascii_lowercase();
    let (good, poor): (&[Shape], &[Shape]) = if c.contains("fundamental") {
        // Slow figures, compared with peers: ratios, levels within industry, long changes.
        (
            &[GroupTs, GroupCsTs, RatioTs, CsTsTs, Neutralized],
            &[Crossover, Event, Wrapped],
        )
    } else if c.contains("analyst") || c.contains("estimate") {
        // Revisions, surprises and dispersion of estimates.
        (&[CsTs, Spread, Event, GroupTs, Conditioned], &[LogTs])
    } else if c == "pv" || c.contains("price") || c.contains("volume") {
        // Reversal and momentum, price-volume relations, trading less.
        (&[Crossover, Pair, Wrapped, CsTs, UnaryTs], &[RatioTs])
    } else if c.contains("news") || c.contains("sentiment") || c.contains("social") {
        // Events, decayed and gated.
        (
            &[Event, Gated, Confirmed, CsTsTs, Conditioned],
            &[Pair, LogTs, RatioTs],
        )
    } else if c.contains("option") {
        // Implied against realised, skew and term spreads.
        (&[Spread, Pair, CsTs, Neutralized], &[LogTs])
    } else if c.contains("model") || c.contains("risk") {
        (&[CsTs, GroupCsTs, Blend, Neutralized], &[])
    } else if c.contains("insider") || c.contains("institution") || c.contains("short") {
        (&[Event, CsTsTs, Gated, Conditioned], &[Pair])
    } else {
        (&[], &[])
    };
    if good.contains(&shape) {
        (2.0, 1.0)
    } else if poor.contains(&shape) {
        (1.0, 2.0)
    } else {
        (1.0, 1.0)
    }
}

/// Starting beliefs for grammar arms (`g:shape|category`, or `|cat1+cat2`) that have none yet.
pub fn arm_priors(arms: &[String], posteriors: &mut HashMap<String, (f64, f64)>) {
    for arm in arms {
        if posteriors.contains_key(arm) {
            continue;
        }
        let Some(rest) = arm.strip_prefix("g:") else {
            continue;
        };
        let Some((shape, cats)) = rest.split_once('|') else {
            continue;
        };
        let Some(shape) = Shape::from_id(shape) else {
            continue;
        };
        let first = cats.split('+').next().unwrap_or(cats);
        let prior = recipe_prior(first, shape);
        if prior != (1.0, 1.0) {
            posteriors.insert(arm.clone(), prior);
        }
    }
}

// ── Learning: which operators work on which kinds of data, here ─────────────────────────────────

/// Per operator and field kind, how often a simulation with them did well in this account.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Learned {
    pub stats: HashMap<(String, Kind), (f64, f64)>,
}

impl Learned {
    /// From finished simulations: `(expression, Sharpe)`; a Sharpe at or beyond `good` (either
    /// sign: a negated signal is as good) counts as a success.
    pub fn from_results(
        results: &[(String, f64)],
        profiles: &HashMap<String, FieldProfile>,
        good: f64,
    ) -> Self {
        let mut stats: HashMap<(String, Kind), (f64, f64)> = HashMap::new();
        for (expression, sharpe) in results {
            let Some(analysis) =
                pw_fx::check(expression, &pw_fx::NoCatalog, &pw_fx::CheckOptions::default()).analysis
            else {
                continue;
            };
            let kinds: Vec<Kind> = analysis
                .fields
                .iter()
                .filter_map(|f| profiles.get(&f.name).map(|p| p.kind))
                .collect();
            let win = f64::from(sharpe.abs() >= good);
            for op in analysis.calls.keys() {
                for k in &kinds {
                    let s = stats.entry((op.clone(), *k)).or_default();
                    s.0 += win;
                    s.1 += 1.0;
                }
            }
        }
        Self { stats }
    }

    /// A weight around 1: above for an operator that has worked on this kind here, below for one
    /// that keeps failing (needs a few tries before it moves much).
    pub fn factor(&self, op: &str, kind: Kind) -> f64 {
        match self.stats.get(&(op.to_string(), kind)) {
            Some((wins, tries)) => {
                let mean = (wins + 1.0) / (tries + 4.0);
                (mean / 0.25).clamp(0.4, 2.5)
            }
            None => 1.0,
        }
    }
}

/// Learned weights from this account's finished simulations (the latest two thousand).
pub fn learned(store: &pw_store::Store, profiles: &HashMap<String, FieldProfile>) -> Learned {
    let results = store.trial_results(2_000).unwrap_or_default();
    Learned::from_results(&results, profiles, 1.0)
}

// ── Review and repair of any expression ─────────────────────────────────────────────────────────

/// Something an expression does that does not make sense for its data.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub operator: String,
    pub field: String,
    pub problem: String,
    /// `wrong` or `poor`.
    pub level: &'static str,
    /// What the repair does about it, when it can.
    pub fix: Option<String>,
}

/// The data field an argument stands for, as the operator sees it: the field itself; a vector
/// reducer around it (`vec_count` of dates or flags is a count of events); a back-fill of it (no
/// longer sparse); the days since a date changed (a daily count).
fn field_arg(
    e: &pw_fx::ast::Expr,
    profiles: &HashMap<String, FieldProfile>,
) -> Option<(String, FieldProfile)> {
    match &e.kind {
        ExprKind::Ident(x) => profiles.get(x).map(|p| (x.clone(), *p)),
        ExprKind::Call { callee, args } => {
            let (f, mut p) = field_arg(&args.first()?.value, profiles)?;
            match callee.name.as_str() {
                "vec_count" => p.kind = Kind::Count,
                "days_from_last_change" => {
                    p.kind = Kind::Count;
                    p.cadence = Cadence::Daily;
                    p.sparse = false;
                }
                "ts_backfill" => p.sparse = false,
                n if n.starts_with("vec_") => {}
                _ => return None,
            }
            Some((f, p))
        }
        _ => None,
    }
}

/// A leaf as the generator writes it (a field, `vec_sum(x)`, `days_from_last_change(x)`), profiled
/// the way an operator sees it.
pub fn leaf_profile(leaf: &str, profiles: &HashMap<String, FieldProfile>) -> Option<FieldProfile> {
    let parsed = pw_fx::parse(leaf);
    let stmt = parsed.program.stmts.first()?;
    let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
        return None;
    };
    field_arg(value, profiles).map(|(_, p)| p)
}

/// A call's lookback: its `d` argument (by name, or the number after its series).
fn window_arg(args: &[pw_fx::ast::Arg]) -> Option<(u32, pw_fx::Span)> {
    let named = args.iter().find(|a| {
        a.name
            .as_ref()
            .is_some_and(|n| n.name == "d" || n.name == "lookback")
    });
    let a = named.or_else(|| {
        args.iter()
            .filter(|a| a.name.is_none())
            .find(|a| matches!(a.value.kind, ExprKind::Number { .. }))
    })?;
    match &a.value.kind {
        ExprKind::Number { value, .. } if *value >= 1.0 => Some((*value as u32, a.value.span)),
        _ => None,
    }
}

/// What makes no sense in an expression, given its fields' profiles.
pub fn review(
    expression: &str,
    ops: &HashMap<String, OpProfile>,
    profiles: &HashMap<String, FieldProfile>,
) -> Vec<Finding> {
    visit(expression, ops, profiles)
        .into_iter()
        .map(|(f, _)| f)
        .collect()
}

/// A finding with the edit that repairs it, if any: (start, end, replacement).
type Repairable = (Finding, Option<(usize, usize, String)>);

fn visit(
    expression: &str,
    ops: &HashMap<String, OpProfile>,
    profiles: &HashMap<String, FieldProfile>,
) -> Vec<Repairable> {
    let parsed = pw_fx::parse(expression);
    let mut out: Vec<Repairable> = Vec::new();
    for stmt in &parsed.program.stmts {
        let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
            continue;
        };
        value.walk(&mut |e| {
            let ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            let Some(op) = ops.get(&callee.name) else {
                return;
            };
            if op.vector || op.group || callee.name == "ts_backfill" || callee.name == "days_from_last_change"
            {
                return;
            }
            let fields: Vec<(String, FieldProfile)> = args
                .iter()
                .filter(|a| a.name.is_none())
                .filter_map(|a| field_arg(&a.value, profiles))
                .collect();
            if fields.is_empty() {
                return;
            }
            let window = window_arg(args);
            let refs: Vec<&FieldProfile> = fields.iter().map(|(_, p)| p).collect();
            let verdict = fit(op, &refs, window.map(|w| w.0));
            let (level, problem) = match verdict {
                Fit::Good => return,
                Fit::Poor(p) => ("poor", p),
                Fit::Wrong(p) => ("wrong", p),
            };
            let field = fields
                .iter()
                .map(|(f, _)| f.clone())
                .collect::<Vec<_>>()
                .join(", ");
            // The nearest thing that makes sense.
            let slow = fields.iter().map(|(_, p)| p).find(|p| p.cadence == Cadence::Slow);
            let edit: Option<(usize, usize, String, String)> = if let (Some(p), Some((w, span))) =
                (slow, window)
                && w < p.cadence.min_window()
            {
                let to = p.cadence.min_window();
                Some((
                    span.start,
                    span.end,
                    to.to_string(),
                    format!("lookback {w} → {to} days"),
                ))
            } else if fields.len() == 1
                && fields[0].1.kind == Kind::Flag
                && op.dispersion
                && ops.contains_key("ts_mean")
                && let Some((w, _)) = window
            {
                Some((
                    e.span.start,
                    e.span.end,
                    format!("ts_mean({}, {w})", fields[0].0),
                    format!("{}(…) → ts_mean (how often the flag is set)", callee.name),
                ))
            } else if op.positive_input && ops.contains_key("s_log_1p") && callee.name == "log" {
                Some((
                    callee.span.start,
                    callee.span.end,
                    "s_log_1p".into(),
                    "log → s_log_1p (defined for any sign)".into(),
                ))
            } else {
                None
            };
            out.push((
                Finding {
                    operator: callee.name.clone(),
                    field,
                    problem,
                    level,
                    fix: edit.as_ref().map(|x| x.3.clone()),
                },
                edit.map(|(s, e, t, _)| (s, e, t)),
            ));
        });
    }
    out
}

/// The outcome of [`repair`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repaired {
    pub expression: String,
    /// What was changed, in words.
    pub changes: Vec<String>,
    /// What is still wrong (no near fix): the draft should be dropped.
    pub wrong: Vec<Finding>,
    /// What is still only poor: kept, with a note.
    pub poor: Vec<Finding>,
}

/// Moves what does not make sense to the nearest thing that does (up to three passes), and says
/// what is left.
pub fn repair(
    expression: &str,
    ops: &HashMap<String, OpProfile>,
    profiles: &HashMap<String, FieldProfile>,
) -> Repaired {
    let mut text = expression.to_string();
    let mut changes = Vec::new();
    for _ in 0..3 {
        let found = visit(&text, ops, profiles);
        // The innermost edit first; one per pass, since spans move.
        let Some((finding, Some((s, e, t)))) = found
            .into_iter()
            .filter(|(_, edit)| edit.is_some())
            .min_by_key(|(_, edit)| edit.as_ref().map(|x| x.1 - x.0).unwrap_or(usize::MAX))
        else {
            break;
        };
        if let Some(fix) = finding.fix {
            changes.push(format!("{} on {}: {fix}", finding.operator, finding.field));
        }
        text.replace_range(s..e, &t);
    }
    let left = review(&text, ops, profiles);
    let (wrong, poor): (Vec<Finding>, Vec<Finding>) = left.into_iter().partition(|f| f.level == "wrong");
    Repaired {
        expression: text,
        changes,
        wrong,
        poor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(id: &str, kind: &str, category: &str, description: &str) -> PoolField {
        PoolField {
            underutilized: None,
            dataset_underutilized: None,
            id: id.into(),
            kind: kind.into(),
            description: Some(description.into()),
            dataset_id: Some("ds".into()),
            category: Some(category.into()),
            coverage: Some(0.9),
            user_count: None,
            alpha_count: None,
            value_score: None,
        }
    }

    fn catalog() -> MemoryCatalog {
        let mut cat = MemoryCatalog::default();
        for (name, cat_name, def) in [
            (
                "ts_regression",
                "Time Series",
                "ts_regression(y, x, d, lag = 0, rettype = 0)",
            ),
            ("ts_corr", "Time Series", "ts_corr(x, y, d)"),
            ("ts_std_dev", "Time Series", "ts_std_dev(x, d)"),
            ("ts_mean", "Time Series", "ts_mean(x, d)"),
            ("ts_delta", "Time Series", "ts_delta(x, d)"),
            ("rank", "Cross Sectional", "rank(x, rate=2)"),
            ("log", "Arithmetic", "log(x)"),
            ("s_log_1p", "Arithmetic", "s_log_1p(x)"),
            ("group_rank", "Group", "group_rank(x, group)"),
        ] {
            cat.add_named_operator(name, def, &[pw_fx::Scope::Regular], Some(cat_name));
        }
        cat
    }

    #[test]
    fn fields_are_profiled_by_kind_cadence_and_unit() {
        let p = rules(&field(
            "assets",
            "MATRIX",
            "Fundamental",
            "Total assets, quarterly",
        ));
        assert_eq!(
            (p.kind, p.cadence, p.unit),
            (Kind::Size, Cadence::Slow, Unit::Money)
        );
        let p = rules(&field("volume", "MATRIX", "Price Volume", "Daily traded shares"));
        assert_eq!(
            (p.kind, p.cadence, p.unit),
            (Kind::Size, Cadence::Daily, Unit::Shares)
        );
        let p = rules(&field(
            "nws_flag",
            "MATRIX",
            "News",
            "1 if there was news about the company",
        ));
        assert_eq!((p.kind, p.cadence), (Kind::Flag, Cadence::Event));
        assert!(p.sparse);
        let p = rules(&field(
            "sector_code",
            "MATRIX",
            "Model",
            "Sector classification code",
        ));
        assert_eq!(p.kind, Kind::Category);
        let mut over = HashMap::new();
        over.insert(
            "volume".to_string(),
            Override {
                kind: Some(Kind::Count),
                cadence: None,
                source: Source::You,
            },
        );
        let f = [field("volume", "MATRIX", "Price Volume", "Daily traded shares")];
        let ps = profiles(f.iter(), &over);
        assert_eq!(
            (ps["volume"].kind, ps["volume"].source),
            (Kind::Count, Source::You)
        );
    }

    #[test]
    fn operators_are_judged_on_the_data_they_get() {
        let ops = op_profiles(&catalog());
        let flag = rules(&field("nws_flag", "MATRIX", "News", "1 if there was news"));
        let close = rules(&field("close", "MATRIX", "Price Volume", "Close price"));
        let ret = rules(&field("returns", "MATRIX", "Price Volume", "Daily return"));
        let assets = rules(&field("assets", "MATRIX", "Fundamental", "Total assets"));
        assert!(ops["ts_regression"].pair && ops["ts_regression"].regression);
        assert!(fit(&ops["ts_regression"], &[&flag, &close], Some(20)).is_wrong());
        assert!(fit(&ops["ts_std_dev"], &[&flag], Some(20)).is_wrong());
        assert_eq!(fit(&ops["ts_mean"], &[&flag], Some(20)), Fit::Good);
        assert!(fit(&ops["log"], &[&ret], None).is_wrong());
        assert_eq!(fit(&ops["log"], &[&close], None), Fit::Good);
        assert!(fit(&ops["ts_delta"], &[&assets], Some(5)).is_wrong());
        assert_eq!(fit(&ops["ts_delta"], &[&assets], Some(126)), Fit::Good);
        assert!(matches!(
            fit(&ops["ts_corr"], &[&assets, &close], Some(63)),
            Fit::Poor(_)
        ));
        assert_eq!(fit(&ops["ts_corr"], &[&ret, &close], Some(63)), Fit::Good);
        let mut rng = Rng::new(3);
        for _ in 0..20 {
            assert!(window(&mut rng, Cadence::Slow, 5, 252) >= 63);
        }
    }

    #[test]
    fn drafts_are_repaired_to_the_nearest_sensible_form_or_flagged() {
        let ops = op_profiles(&catalog());
        let fields = [
            field("nws_flag", "MATRIX", "News", "1 if there was news"),
            field("assets", "MATRIX", "Fundamental", "Total assets"),
            field("returns", "MATRIX", "Price Volume", "Daily return"),
            field("close", "MATRIX", "Price Volume", "Close price"),
        ];
        let profiles = profiles(fields.iter(), &HashMap::new());
        let r = repair("rank(ts_delta(assets, 5))", &ops, &profiles);
        assert_eq!(r.expression, "rank(ts_delta(assets, 63))");
        assert!(r.wrong.is_empty() && r.changes[0].contains("5 → 63"), "{r:?}");
        let r = repair("rank(ts_std_dev(nws_flag, 20))", &ops, &profiles);
        assert_eq!(r.expression, "rank(ts_mean(nws_flag, 20))");
        let r = repair("rank(log(returns))", &ops, &profiles);
        assert_eq!(r.expression, "rank(s_log_1p(returns))");
        let r = repair("rank(ts_regression(nws_flag, close, 20))", &ops, &profiles);
        assert_eq!(r.wrong.len(), 1, "no near fix: dropped");
        // A count of events is a number, whatever the events were.
        let mut with_dates = profiles.clone();
        with_dates.insert(
            "nws_dates".into(),
            rules(&field("nws_dates", "VECTOR", "News", "Timestamps of news items")),
        );
        assert_eq!(with_dates["nws_dates"].kind, Kind::Timestamp);
        assert!(review("rank(ts_mean(vec_count(nws_dates), 20))", &ops, &with_dates).is_empty());
        assert!(!review("rank(ts_mean(nws_dates, 20))", &ops, &with_dates).is_empty());
        assert_eq!(
            leaf_profile("vec_count(nws_dates)", &with_dates).map(|p| p.kind),
            Some(Kind::Count)
        );
        assert!(
            repair("rank(ts_corr(returns, close, 63))", &ops, &profiles)
                .wrong
                .is_empty()
        );
    }

    #[test]
    fn recipes_start_the_bandit_on_what_usually_works() {
        assert_eq!(recipe_prior("Fundamental", Shape::GroupTs), (2.0, 1.0));
        assert_eq!(recipe_prior("Fundamental", Shape::Crossover), (1.0, 2.0));
        assert_eq!(recipe_prior("News", Shape::Event), (2.0, 1.0));
        assert_eq!(
            recipe_prior("pv", Shape::Crossover),
            (2.0, 1.0),
            "BRAIN's id for price and volume"
        );
        let mut post = HashMap::new();
        post.insert("g:event|news".to_string(), (5.0, 9.0));
        arm_priors(
            &[
                "g:event|news".into(),
                "g:group-ts|fundamental".into(),
                "m:negate".into(),
            ],
            &mut post,
        );
        assert_eq!(post["g:event|news"], (5.0, 9.0), "what was learned stays");
        assert_eq!(post["g:group-ts|fundamental"], (2.0, 1.0));
        let close = rules(&field("close", "MATRIX", "Price Volume", "Close price"));
        let mut ps = HashMap::new();
        ps.insert("close".to_string(), close);
        let l = Learned::from_results(
            &[
                ("rank(ts_mean(close, 5))".into(), 1.6),
                ("rank(ts_mean(close, 10))".into(), -1.4),
                ("rank(ts_delta(close, 5))".into(), 0.2),
            ],
            &ps,
            1.0,
        );
        assert!(l.factor("ts_mean", Kind::Price) > l.factor("ts_delta", Kind::Price));
        assert_eq!(l.factor("ts_rank", Kind::Price), 1.0);
    }
}
