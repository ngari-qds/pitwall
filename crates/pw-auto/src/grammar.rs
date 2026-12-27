//! New operator compositions from the account's own operator catalog.
//!
//! Templates repeat the operators their authors chose; the grammar reaches the rest of what the
//! account may use. Each operator BRAIN lists is given a role from its category and signature (a
//! time-series transform `op(x, d)`, a pair `op(x, y, d)`, a cross-sectional `op(x)`, a group
//! operator `op(x, group)`, a vector reducer `op(x)`), and a **shape** says how roles nest, such as
//! a cross-sectional of a time-series of a field. The bandit learns which shapes pay in which data
//! categories; operators inside a wave are drawn against their use so far, so a wave does not
//! become twenty variations of one operator. Nothing here names an operator the account does not
//! list.

use std::collections::{BTreeMap, HashMap};

use pw_fx::{MemoryCatalog, Scope, Structure};

use crate::archetypes::CANONICAL_WINDOWS;
use crate::profiles::{FieldProfile, Learned};
use crate::rng::Rng;

/// What an operator does, as far as composing goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// `op(x, d)`: a transform over a lookback.
    Ts,
    /// `op(x, y, d)`: a relation between two series over a lookback.
    TsPair,
    /// `op(x)`: a cross-sectional transform.
    Cs,
    /// `op(x, group)`: a transform within groups.
    Group,
    /// `op(x)` on a vector field: reduces it to one value per instrument.
    Vector,
    /// `op(x, y)` across the universe: `x` with `y`'s part taken out (`regression_neut`).
    CsPair,
    /// `op(x)` element by element, defined for any value (`abs`, `sign`, `s_log_1p`).
    Unary,
    /// `op(x)` that compresses a positive quantity (`log`, `sqrt`).
    Compress,
    /// `op(x)` that reshapes a finished signal (`hump`, `tanh`, `sigmoid`).
    Wrap,
}

/// Operators whose output is bookkeeping (counts, flags, back-fills, lags), not a signal.
const NOT_SIGNALS: &[&str] = &[
    "ts_backfill",
    "ts_count_nans",
    "ts_delay",
    "ts_step",
    "days_from_last_change",
    "last_diff_value",
    "kth_element",
    "group_backfill",
    "group_count",
    "vec_count",
];

/// Smoothing transforms, used when a result trades too much.
pub const SMOOTHERS: &[&str] = &["ts_decay_linear", "ts_mean", "ts_decay_exp_window"];

/// Element-wise operators that need a positive input.
const POSITIVE_ONLY: &[&str] = &["log", "sqrt", "inverse", "arc_cos", "arc_sin", "log_diff"];

/// One-input operators that are bookkeeping or need more than their input to mean anything.
const NOT_TRANSFORMS: &[&str] = &[
    "reverse",
    "negate",
    "is_nan",
    "is_not_nan",
    "is_finite",
    "is_not_finite",
    "to_nan",
    "pasteurize",
    "purify",
    "bucket",
    "clamp",
    "filter",
    "keep",
    "densify",
    "tail",
    "left_tail",
    "right_tail",
    "not",
    "inst_tvr",
    "generate_stats",
];

/// Operators used by name when the account lists them: conditions, events and extremes.
const NAMED: &[&str] = &[
    "if_else",
    "trade_when",
    "max",
    "min",
    "rank",
    "ts_rank",
    "ts_delta",
    "zscore",
    // A lag is bookkeeping as a signal, but the seasonality shape compares a quantity with itself
    // a year earlier through it.
    "ts_delay",
];

/// Time-series normalisers a pair spread is measured with, best first.
const SPREAD_NORMALISERS: &[&str] = &["ts_zscore", "ts_rank", "ts_scale"];

/// A year of trading days: the seasonal lag.
const YEAR: u32 = 252;

/// The operators this account offers, by role.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vocabulary {
    pub roles: BTreeMap<Role, Vec<String>>,
    /// Operators from [`NAMED`] the account lists.
    pub named: Vec<String>,
    /// The account's operators are known (synced). Before that, nothing is known to be missing.
    pub listed: bool,
    /// What each operator does (see [`crate::profiles::op_profile`]), to judge it on its data.
    pub profiles: HashMap<String, crate::profiles::OpProfile>,
    /// Every operator the account uses for regular alphas, by name: what the per-operator rules
    /// ([`crate::oprules`]) may write.
    pub usable: Vec<String>,
}

impl Vocabulary {
    /// Reads roles from the synced operator catalog (Regular scope only).
    pub fn from_catalog(catalog: &MemoryCatalog, exclude: &[String]) -> Self {
        let mut roles: BTreeMap<Role, Vec<String>> = BTreeMap::new();
        let mut named = Vec::new();
        let mut usable = Vec::new();
        for op in catalog.operators.values() {
            if crate::opref::blacklisted(&op.name)
                || exclude.iter().any(|e| e.eq_ignore_ascii_case(&op.name))
                || (!op.scopes.is_empty() && !op.scopes.contains(&Scope::Regular))
            {
                continue;
            }
            if !catalog.withheld.contains_key(&op.name) {
                usable.push(op.name.clone());
            }
            if NAMED.contains(&op.name.as_str()) {
                named.push(op.name.clone());
            }
            if NOT_SIGNALS.contains(&op.name.as_str()) {
                continue;
            }
            let Some(sig) = &op.signature else { continue };
            if sig.variadic {
                continue;
            }
            let category = op.category.as_deref().unwrap_or("").to_ascii_lowercase();
            // Every parameter a call must give, placeholders (`nth = k`) and what BRAIN said it
            // requires included: an operator is composed only with all of them filled in.
            let names: Vec<&str> = sig
                .params
                .iter()
                .filter(|p| p.required())
                .map(|p| p.name.as_str())
                .collect();
            let one = names.len() == 1 && !NOT_TRANSFORMS.contains(&op.name.as_str());
            let role = if category.contains("time series") {
                match names.as_slice() {
                    [_, "d"] => Some(Role::Ts),
                    [_, _, "d"] => Some(Role::TsPair),
                    _ => None,
                }
            } else if category.contains("cross sectional") {
                match names.len() {
                    1 => Some(Role::Cs),
                    2 if op.name.contains("neut") => Some(Role::CsPair),
                    _ => None,
                }
            } else if category.contains("group") {
                matches!(names.as_slice(), [_, "group"]).then_some(Role::Group)
            } else if category.contains("vector") {
                pw_fx::catalog::reduces_vectors(op).then_some(Role::Vector)
            } else if category.contains("arithmetic") && one {
                Some(if POSITIVE_ONLY.contains(&op.name.as_str()) {
                    Role::Compress
                } else {
                    Role::Unary
                })
            } else if category.contains("transformational") && one {
                Some(Role::Wrap)
            } else {
                None
            };
            if let Some(role) = role {
                roles.entry(role).or_default().push(op.name.clone());
            }
        }
        for ops in roles.values_mut() {
            ops.sort();
        }
        named.sort();
        usable.sort();
        Self {
            roles,
            named,
            usable,
            listed: !catalog.operators.is_empty(),
            profiles: crate::profiles::op_profiles(catalog),
        }
    }

    /// Whether the account lists this operator (one of [`NAMED`]).
    pub fn lists(&self, name: &str) -> bool {
        self.named.iter().any(|n| n == name)
    }

    pub fn ops(&self, role: Role) -> &[String] {
        self.roles.get(&role).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn has(&self, role: Role) -> bool {
        !self.ops(role).is_empty()
    }

    /// The role of a named operator, if it has one.
    pub fn role_of(&self, name: &str) -> Option<Role> {
        self.roles
            .iter()
            .find(|(_, ops)| ops.iter().any(|o| o == name))
            .map(|(r, _)| *r)
    }

    /// Shapes this vocabulary can fill.
    pub fn shapes(&self) -> Vec<Shape> {
        SHAPES
            .iter()
            .copied()
            .filter(|shape| crate::features::is_enabled("advanced-alpha") || !matches!(shape, Shape::RiskAdjustedDrift | Shape::RelativeAcceleration | Shape::LaggedInnovation))
            .filter(|s| s.needs().iter().all(|r| self.has(*r)) && s.named().iter().all(|n| self.lists(n)))
            .filter(|s| {
                !matches!(s, Shape::Gated | Shape::Confirmed | Shape::Event | Shape::Regime)
                    || self.condition_op().is_some()
            })
            .filter(|s| match s {
                Shape::Regime => self.has_ts("ts_std_dev"),
                Shape::PairSpread => self.spread_normaliser().is_some(),
                Shape::RiskAdjustedDrift => self.has_ts("ts_std_dev") && self.usable.iter().any(|op| op == "ts_delta"),
                Shape::LaggedInnovation => self.has_ts("ts_mean") && self.has_ts("ts_std_dev") && self.lists("ts_delay"),
                Shape::RelativeAcceleration => self.usable.iter().any(|op| op == "ts_delta"),
                _ => true,
            })
            .collect()
    }

    /// Whether the account offers this time-series transform.
    fn has_ts(&self, name: &str) -> bool {
        self.ops(Role::Ts).iter().any(|o| o == name)
    }

    /// The time-series normaliser a pair spread is measured with ([`SPREAD_NORMALISERS`]).
    fn spread_normaliser(&self) -> Option<&'static str> {
        SPREAD_NORMALISERS.iter().copied().find(|n| self.has_ts(n))
    }

    /// How a condition on a quantity is written: `rank(b)` (between 0 and 1) when the account
    /// lists `rank`, else `ts_rank(b, w)`.
    fn condition_op(&self) -> Option<&'static str> {
        if self.lists("rank") {
            Some("rank")
        } else if self.lists("ts_rank") {
            Some("ts_rank")
        } else {
            None
        }
    }
}

/// How roles nest. `a` and `b` are data fields, `w` windows, `g` a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// `cs(ts(a, w))`
    CsTs,
    /// `cs(ts(ts(a, w_short), w))`
    CsTsTs,
    /// `group(ts(a, w), g)`
    GroupTs,
    /// `group(cs(ts(a, w)), g)`
    GroupCsTs,
    /// `cs(ts(a, w_short) - ts(a, w_long))`
    Crossover,
    /// `cs(ts(a, w)) - cs(ts(b, w))`
    Spread,
    /// `cs(ts(a, w)) * cs(b)`
    Conditioned,
    /// `cs(pair(a, b, w))`
    Pair,
    /// `cs(ts(a / b, w))`
    RatioTs,
    /// `cs(unary(ts(a, w)))`: an element-wise transform of a change or level.
    UnaryTs,
    /// `cs(ts(log(a), w))`: a positive quantity on a compressed scale.
    LogTs,
    /// `wrap(cs(ts(a, w)))`: a finished signal reshaped (`hump` trades less).
    Wrapped,
    /// `cs(ts(a, w)) + cs(ts(b, w2))`, or the larger/smaller of the two: two ideas added.
    Blend,
    /// `neut(cs(ts(a, w)), cs(b))`: a signal with the part a second quantity explains taken out.
    Neutralized,
    /// `rank(b) > t ? cs(ts(a, w)) : nan`: a signal traded only where a condition holds.
    Gated,
    /// `rank(b) > t && b > mean(b) ? cs(ts(a, w)) : nan`: two conditions that must both hold.
    Confirmed,
    /// `trade_when(rank(change(b)) > t, cs(ts(a, w)), rank(change(b)) < 1 - t)`: entered on an
    /// event in one quantity, held until it reverses.
    Event,
    /// `if_else(ts_rank(ts_std_dev(a, wv), 252) > t, -cs(ts(a, w)), cs(ts(a, w)))`: one signal that
    /// changes sign with the instrument's own volatility regime — followed when calm, faded when
    /// its volatility is high against its own past year.
    Regime,
    /// `cs(a / ts_delay(a, 252))` (year-over-year), or for a daily signed series the same month's
    /// average one and two years earlier: what a quantity did at this point of earlier years.
    Seasonality,
    /// `cs(-ts_zscore(cs(a) - cs(b), w))`: relative value — the gap between two related quantities
    /// measured against its own history and traded back toward its norm.
    PairSpread,
    RiskAdjustedDrift,
    RelativeAcceleration,
    LaggedInnovation,
}

/// Every shape, in a stable order.
pub const SHAPES: &[Shape] = &[
    Shape::CsTs,
    Shape::CsTsTs,
    Shape::GroupTs,
    Shape::GroupCsTs,
    Shape::Crossover,
    Shape::Spread,
    Shape::Conditioned,
    Shape::Pair,
    Shape::RatioTs,
    Shape::UnaryTs,
    Shape::LogTs,
    Shape::Wrapped,
    Shape::Blend,
    Shape::Neutralized,
    Shape::Gated,
    Shape::Confirmed,
    Shape::Event,
    Shape::Regime,
    Shape::Seasonality,
    Shape::PairSpread,
    Shape::RiskAdjustedDrift,
    Shape::RelativeAcceleration,
    Shape::LaggedInnovation,
];

impl Shape {
    pub fn id(self) -> &'static str {
        match self {
            Shape::CsTs => "cs-ts",
            Shape::CsTsTs => "cs-ts-ts",
            Shape::GroupTs => "group-ts",
            Shape::GroupCsTs => "group-cs-ts",
            Shape::Crossover => "crossover",
            Shape::Spread => "spread",
            Shape::Conditioned => "conditioned",
            Shape::Pair => "pair",
            Shape::RatioTs => "ratio-ts",
            Shape::UnaryTs => "unary-ts",
            Shape::LogTs => "log-ts",
            Shape::Wrapped => "wrapped",
            Shape::Blend => "blend",
            Shape::Neutralized => "neutralized",
            Shape::Gated => "gated",
            Shape::Confirmed => "confirmed",
            Shape::Event => "event",
            Shape::Regime => "regime",
            Shape::Seasonality => "seasonality",
            Shape::PairSpread => "pair-spread",
            Shape::RiskAdjustedDrift => "risk-adjusted-drift",
            Shape::RelativeAcceleration => "relative-acceleration",
            Shape::LaggedInnovation => "lagged-innovation",
        }
    }

    /// The research method (see [`crate::methods`]) this shape belongs to, which a user can turn off.
    pub fn method(self) -> &'static str {
        match self {
            Shape::Regime => "gen.regime",
            Shape::Seasonality => "gen.seasonality",
            Shape::PairSpread => "gen.pairspread",
            Shape::RiskAdjustedDrift => "gen.risk-adjusted-drift",
            Shape::RelativeAcceleration => "gen.relative-acceleration",
            Shape::LaggedInnovation => "gen.lagged-innovation",
            s => match s.kind() {
                "nesting" => "gen.grammar.nesting",
                "arithmetic" => "gen.grammar.arithmetic",
                "transform" => "gen.grammar.transform",
                _ => "gen.grammar.logic",
            },
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        SHAPES.iter().copied().find(|s| s.id() == id)
    }

    /// The kind of idea: `nesting`, `arithmetic`, `transform` or `logic`.
    pub fn kind(self) -> &'static str {
        match self {
            Shape::CsTs | Shape::CsTsTs | Shape::GroupTs | Shape::GroupCsTs | Shape::Pair => "nesting",
            Shape::Crossover
            | Shape::Spread
            | Shape::Conditioned
            | Shape::RatioTs
            | Shape::Blend
            | Shape::PairSpread | Shape::RiskAdjustedDrift | Shape::RelativeAcceleration | Shape::LaggedInnovation => "arithmetic",
            Shape::UnaryTs | Shape::LogTs | Shape::Wrapped | Shape::Neutralized | Shape::Seasonality => {
                "transform"
            }
            Shape::Gated | Shape::Confirmed | Shape::Event | Shape::Regime => "logic",
        }
    }

    /// How many data fields the shape takes.
    pub fn fields(self) -> usize {
        match self {
            Shape::CsTs
            | Shape::CsTsTs
            | Shape::GroupTs
            | Shape::GroupCsTs
            | Shape::Crossover
            | Shape::UnaryTs
            | Shape::LogTs
            | Shape::Wrapped
            | Shape::Regime
            | Shape::Seasonality | Shape::RiskAdjustedDrift | Shape::LaggedInnovation => 1,
            Shape::PairSpread | Shape::RelativeAcceleration
            | Shape::Spread
            | Shape::Conditioned
            | Shape::Pair
            | Shape::RatioTs
            | Shape::Blend
            | Shape::Neutralized
            | Shape::Gated
            | Shape::Confirmed
            | Shape::Event => 2,
        }
    }

    /// Whether the shape can make an alpha of this structure class.
    pub fn fits(self, structure: Structure) -> bool {
        match structure {
            Structure::SingleField => self.fields() == 1,
            Structure::SingleDataset | Structure::CrossDataset => self.fields() == 2,
            Structure::Wide => false,
        }
    }

    fn needs(self) -> &'static [Role] {
        match self {
            Shape::CsTs
            | Shape::CsTsTs
            | Shape::Crossover
            | Shape::Spread
            | Shape::Conditioned
            | Shape::RatioTs
            | Shape::Blend
            | Shape::Gated
            | Shape::Confirmed
            | Shape::Event
            | Shape::Regime
            | Shape::Seasonality
            | Shape::PairSpread => &[Role::Cs, Role::Ts],
            Shape::RiskAdjustedDrift | Shape::RelativeAcceleration | Shape::LaggedInnovation => &[Role::Cs],
            Shape::GroupTs => &[Role::Group, Role::Ts],
            Shape::GroupCsTs => &[Role::Group, Role::Cs, Role::Ts],
            Shape::Pair => &[Role::Cs, Role::TsPair],
            Shape::UnaryTs => &[Role::Cs, Role::Ts, Role::Unary],
            Shape::LogTs => &[Role::Cs, Role::Ts, Role::Compress],
            Shape::Wrapped => &[Role::Cs, Role::Ts, Role::Wrap],
            Shape::Neutralized => &[Role::Cs, Role::Ts, Role::CsPair],
        }
    }

    /// Operators the shape uses by name.
    fn named(self) -> &'static [&'static str] {
        match self {
            Shape::Event => &["trade_when"],
            Shape::Seasonality => &["ts_delay"],
            _ => &[],
        }
    }

    /// What the shape tests, for the candidate's rationale.
    pub fn rationale(self) -> &'static str {
        match self {
            Shape::CsTs => "A change or level of one quantity over a lookback, ranked across the universe.",
            Shape::CsTsTs => {
                "A smoothed quantity's own change over a longer lookback: slow information with the noise taken out first."
            }
            Shape::GroupTs => {
                "A quantity's recent behaviour compared within its peer group, which removes common shocks."
            }
            Shape::GroupCsTs => "A cross-sectional signal kept neutral within peer groups.",
            Shape::Crossover => {
                "A short-term average against a long-term one: momentum or reversal in one quantity."
            }
            Shape::Spread => "Two related quantities pulling apart: one has moved and the other has not yet.",
            Shape::Conditioned => "A signal that is stronger where a second quantity agrees.",
            Shape::Pair => {
                "How two quantities move together over a lookback; a broken relation tends to reassert itself."
            }
            Shape::RatioTs => {
                "The dynamics of a ratio of two related quantities, which makes companies comparable."
            }
            Shape::UnaryTs => {
                "The size or direction of a quantity's change, not the change itself: large moves in either direction, or a consistent sign."
            }
            Shape::LogTs => {
                "A positive quantity on a log scale, so proportional changes count alike for small and large companies."
            }
            Shape::Wrapped => {
                "A ranked signal reshaped after the fact: small changes ignored (less turnover) or extremes squashed."
            }
            Shape::Blend => {
                "Two independent ideas added together, or the stronger of the two: diversification inside one alpha."
            }
            Shape::Neutralized => {
                "A signal with the part that a second quantity already explains removed, leaving what is new."
            }
            Shape::Gated => {
                "A signal traded only where a second quantity is high: the effect should be concentrated there."
            }
            Shape::Confirmed => {
                "A signal traded only where a second quantity is both high and rising: two conditions that must agree."
            }
            Shape::Event => {
                "A signal entered when a second quantity jumps and held until the jump reverses: an event-driven trade."
            }
            Shape::Regime => {
                "One signal whose sign follows the instrument's own volatility regime: followed while calm, faded when volatility is high against its past year."
            }
            Shape::Seasonality => {
                "What a quantity did at this point of earlier years: year-over-year growth, or the same month's average in past years, which repeats."
            }
            Shape::RiskAdjustedDrift => "Price or fundamental movement scaled by its normal variation.",
            Shape::LaggedInnovation => "Compare a signal with the mean and dispersion observed before today.",
            Shape::RelativeAcceleration => "Compare how quickly two ranked signals are changing relative to their earlier trend.",
            Shape::PairSpread => {
                "Relative value: the gap between two related quantities against its own history, traded back toward its norm."
            }
        }
    }
}

/// Picks one operator of a role, preferring ones this wave has used least.
pub fn pick_op(
    vocab: &Vocabulary,
    role: Role,
    used: &HashMap<String, usize>,
    rng: &mut Rng,
) -> Option<String> {
    pick_op_for(vocab, role, used, rng, &[], None, &Learned::default())
}

/// Picks one operator of a role that suits its inputs (see [`crate::profiles::fit`]): never one
/// that is wrong for them, rarely one that is poor, more often one that has worked on such data in
/// this account, and the least used of this wave first. `None` when none of the role suits.
pub fn pick_op_for(
    vocab: &Vocabulary,
    role: Role,
    used: &HashMap<String, usize>,
    rng: &mut Rng,
    inputs: &[&FieldProfile],
    window: Option<u32>,
    learned: &Learned,
) -> Option<String> {
    let ops = vocab.ops(role);
    let w: Vec<f64> = ops
        .iter()
        .map(|o| {
            let usage = 1.0 / (1.0 + used.get(o).copied().unwrap_or(0) as f64).powi(2);
            let fits = match vocab.profiles.get(o) {
                Some(p) if !inputs.is_empty() => crate::profiles::fit(p, inputs, window).weight(),
                _ => 1.0,
            };
            let worked: f64 = inputs.iter().map(|i| learned.factor(o, i.kind)).product();
            usage * fits * worked
        })
        .collect();
    if w.iter().all(|x| *x <= 0.0) {
        return None;
    }
    Some(ops[rng.weighted(&w)].clone())
}

/// A window from the canonical grid, within `[lo, hi]`.
pub fn window(rng: &mut Rng, lo: u32, hi: u32) -> u32 {
    let grid: Vec<u32> = CANONICAL_WINDOWS
        .iter()
        .copied()
        .filter(|w| (lo..=hi).contains(w))
        .collect();
    if grid.is_empty() {
        21
    } else {
        grid[rng.below(grid.len())]
    }
}

/// Fills a shape. `leaves` are the data operands as they appear in the expression (a field id, or
/// a vector reducer around one); `fields` their profiles, in the same order (empty when unknown:
/// then any operator of a role may be drawn). Operators are drawn to suit the data they get,
/// windows to suit how often it changes. Returns the expression and the operators it used.
#[allow(clippy::too_many_arguments)]
pub fn compose(
    shape: Shape,
    vocab: &Vocabulary,
    leaves: &[String],
    groups: &[String],
    used: &HashMap<String, usize>,
    rng: &mut Rng,
    fields: &[FieldProfile],
    learned: &Learned,
) -> Option<(String, Vec<String>)> {
    let a = leaves.first()?;
    let pa = fields.first();
    let pb = fields.get(1);
    let mut ops: Vec<String> = Vec::new();
    // Windows that suit how often the data changes (the canonical grid when it is not known).
    let win = |rng: &mut Rng, p: Option<&FieldProfile>, lo: u32, hi: u32| match p {
        Some(p) => crate::profiles::window(rng, p.cadence, lo, hi),
        None => window(rng, lo, hi),
    };
    // A longer window than `short`, for a slow average against a fast one.
    let longer = |rng: &mut Rng, p: Option<&FieldProfile>, short: u32, lo: u32, hi: u32| {
        let w = win(rng, p, lo.max(short + 1), hi);
        if w > short { w } else { short * 2 }
    };
    let take = |role: Role,
                on: &[Option<&FieldProfile>],
                w: Option<u32>,
                rng: &mut Rng,
                ops: &mut Vec<String>|
     -> Option<String> {
        let inputs: Vec<&FieldProfile> = on.iter().flatten().copied().collect();
        let op = pick_op_for(vocab, role, used, rng, &inputs, w, learned)?;
        ops.push(op.clone());
        Some(op)
    };
    // A smoother the account offers that suits the data, else any time-series transform that does.
    let smooth =
        |on: Option<&FieldProfile>, w: u32, rng: &mut Rng, ops: &mut Vec<String>| -> Option<String> {
            let suits = |name: &str| match (vocab.profiles.get(name), on) {
                (Some(p), Some(f)) => !crate::profiles::fit(p, &[f], Some(w)).is_wrong(),
                _ => true,
            };
            match SMOOTHERS
                .iter()
                .find(|s| vocab.ops(Role::Ts).iter().any(|o| o == *s) && suits(s))
            {
                Some(s) => {
                    ops.push(s.to_string());
                    Some(s.to_string())
                }
                None => take(Role::Ts, &[on], Some(w), rng, ops),
            }
        };
    let g = (!groups.is_empty()).then(|| groups[rng.below(groups.len())].clone());
    let expr = match shape {
        Shape::CsTs => {
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({ts}({a}, {w}))")
        }
        Shape::CsTsTs => {
            let inner_w = win(rng, pa, 5, 10);
            let outer_w = longer(rng, pa, inner_w, 21, 126);
            let inner = smooth(pa, inner_w, rng, &mut ops)?;
            let outer = take(Role::Ts, &[pa], Some(outer_w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({outer}({inner}({a}, {inner_w}), {outer_w}))")
        }
        Shape::GroupTs => {
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let gr = take(Role::Group, &[], None, rng, &mut ops)?;
            format!("{gr}({ts}({a}, {w}), {})", g.as_ref()?)
        }
        Shape::GroupCsTs => {
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let gr = take(Role::Group, &[], None, rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{gr}({cs}({ts}({a}, {w})), {})", g.as_ref()?)
        }
        Shape::Crossover => {
            let short = win(rng, pa, 5, 10);
            let long = longer(rng, pa, short, 42, 252);
            let ts = smooth(pa, short, rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({ts}({a}, {short}) - {ts}({a}, {long}))")
        }
        Shape::Spread => {
            let b = leaves.get(1)?;
            // One lookback for both: the slower of the two decides.
            let slow = [pa, pb]
                .into_iter()
                .flatten()
                .max_by_key(|p| p.cadence.min_window());
            let w = win(rng, slow, 5, 252);
            let ts = take(Role::Ts, &[pa, pb], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({ts}({a}, {w})) - {cs}({ts}({b}, {w}))")
        }
        Shape::Conditioned => {
            let b = leaves.get(1)?;
            let w = win(rng, pa, 5, 126);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            // `b` is ranked as a number: never a category code or a date.
            let cs = take(Role::Cs, &[pb], None, rng, &mut ops)?;
            format!("{cs}({ts}({a}, {w})) * {cs}({b})")
        }
        Shape::Pair => {
            let b = leaves.get(1)?;
            let slow = [pa, pb]
                .into_iter()
                .flatten()
                .max_by_key(|p| p.cadence.min_window());
            let w = win(rng, slow, 21, 252);
            let pair = take(Role::TsPair, &[pa, pb], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({pair}({a}, {b}, {w}))")
        }
        Shape::RatioTs => {
            let b = leaves.get(1)?;
            // A ratio divides like with like: two prices, two amounts of money, two share counts.
            let alike = match (pa, pb) {
                (Some(x), Some(y)) => x.kind.positive() && y.kind.positive() && x.unit == y.unit,
                _ => positive_by_nature(a) && positive_by_nature(b),
            };
            if !alike {
                return None;
            }
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            match rng.below(6) {
                0 => format!("{cs}({a} / {b})"),
                1 => format!("{cs}(({a} - {b}) / ({a} + {b}))"),
                2 => format!("{cs}({a} / {ts}({b}, {w}))"),
                3 if vocab.lists("ts_mean") => format!("{cs}(ts_mean({a}, {w}) / ts_mean({b}, {w}))"),
                4 if vocab.lists("ts_median") => format!("{cs}({a} / {b} - ts_median({a} / {b}, {w}))"),
                _ => format!("{cs}({ts}({a} / {b}, {w}))"),
            }
        }
        Shape::UnaryTs => {
            let w = win(rng, pa, 5, 126);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let un = take(Role::Unary, &[], None, rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({un}({ts}({a}, {w})))")
        }
        Shape::LogTs => {
            // Only a quantity that is positive by nature (prices, volumes, sizes) goes into `log`.
            let positive = pa.map_or_else(|| positive_by_nature(a), |p| p.kind.positive());
            if !positive {
                return None;
            }
            let w = win(rng, pa, 5, 252);
            let cmp = take(Role::Compress, &[pa], None, rng, &mut ops)?;
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{cs}({ts}({cmp}({a}), {w}))")
        }
        Shape::Wrapped => {
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let wrap = take(Role::Wrap, &[], None, rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            format!("{wrap}({cs}({ts}({a}, {w})))")
        }
        Shape::Blend => {
            let b = leaves.get(1)?;
            let w1 = win(rng, pa, 5, 63);
            let w2 = win(rng, pb, 21, 252);
            let ts1 = take(Role::Ts, &[pa], Some(w1), rng, &mut ops)?;
            let ts2 = take(Role::Ts, &[pb], Some(w2), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            let left = format!("{cs}({ts1}({a}, {w1}))");
            let right = format!("{cs}({ts2}({b}, {w2}))");
            let extremes: Vec<&str> = ["max", "min"].into_iter().filter(|o| vocab.lists(o)).collect();
            if !extremes.is_empty() && rng.below(3) == 0 {
                let op = extremes[rng.below(extremes.len())];
                ops.push(op.to_string());
                format!("{op}({left}, {right})")
            } else {
                format!("{left} + {right}")
            }
        }
        Shape::Neutralized => {
            let b = leaves.get(1)?;
            let w = win(rng, pa, 5, 252);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[pb], None, rng, &mut ops)?;
            let neut = take(Role::CsPair, &[pa, pb], None, rng, &mut ops)?;
            format!("{neut}({cs}({ts}({a}, {w})), {cs}({b}))")
        }
        Shape::Gated | Shape::Confirmed | Shape::Event => {
            let b = leaves.get(1)?;
            // `b` is a condition's quantity: ranked, so never a category code or a date.
            if pb.is_some_and(|p| {
                matches!(
                    p.kind,
                    crate::profiles::Kind::Category | crate::profiles::Kind::Timestamp
                )
            }) {
                return None;
            }
            let cond = vocab.condition_op()?;
            ops.push(cond.to_string());
            let level = |x: &str, rng: &mut Rng| match cond {
                "rank" => format!("rank({x})"),
                _ => format!("ts_rank({x}, {})", win(rng, pb, 21, 252)),
            };
            let w = win(rng, pa, 5, 126);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            let signal = format!("{cs}({ts}({a}, {w}))");
            let t = [0.3, 0.5, 0.7][rng.below(3)];
            match shape {
                Shape::Gated => {
                    let condition = format!("{} > {t}", level(b, rng));
                    conditional(vocab, &condition, &signal, &mut ops)
                }
                Shape::Confirmed => {
                    let wb = win(rng, pb, 10, 63);
                    let smooth = smooth(pb, wb, rng, &mut ops)?;
                    let rising = format!("{b} > {smooth}({b}, {wb})");
                    let condition = format!("{} > {t} && {rising}", level(b, rng));
                    conditional(vocab, &condition, &signal, &mut ops)
                }
                _ => {
                    // A jump in `b`: its change ranks high; the trade ends when the change reverses.
                    let wb = win(rng, pb, 5, 10);
                    let change = if vocab.ops(Role::Ts).iter().any(|o| o == "ts_delta")
                        && pb.is_none_or(|p| {
                            vocab
                                .profiles
                                .get("ts_delta")
                                .is_none_or(|o| !crate::profiles::fit(o, &[p], Some(wb)).is_wrong())
                        }) {
                        format!("ts_delta({b}, {wb})")
                    } else {
                        let ts = take(Role::Ts, &[pb], Some(wb), rng, &mut ops)?;
                        format!("{ts}({b}, {wb})")
                    };
                    let hi = [0.8, 0.9][rng.below(2)];
                    ops.push("trade_when".into());
                    format!(
                        "trade_when({} > {hi}, {signal}, {} < {:.1})",
                        level(&change, rng),
                        level(&change, rng),
                        1.0 - hi
                    )
                }
            }
        }
        Shape::Regime => {
            if pa.is_some_and(|p| not_a_quantity(p.kind)) || !vocab.has_ts("ts_std_dev") {
                return None;
            }
            let w = win(rng, pa, 5, 63);
            let ts = take(Role::Ts, &[pa], Some(w), rng, &mut ops)?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            let signal = format!("{cs}({ts}({a}, {w}))");
            // The instrument's own volatility against its past year: scale-free, so a high-priced
            // stock is not "volatile" just for its price.
            let wv = longer(rng, pa, w, 63, 252);
            ops.push("ts_std_dev".into());
            let vol = format!("ts_std_dev({a}, {wv})");
            let level = if vocab.has_ts("ts_rank") {
                ops.push("ts_rank".into());
                format!("ts_rank({vol}, {YEAR})")
            } else {
                let cond = vocab.condition_op()?;
                ops.push(cond.to_string());
                format!("{cond}({vol})")
            };
            let t = [0.5, 0.7, 0.8][rng.below(3)];
            let condition = format!("{level} > {t}");
            if vocab.lists("if_else") {
                ops.push("if_else".into());
                format!("if_else({condition}, -{signal}, {signal})")
            } else {
                format!("{condition} ? -{signal} : {signal}")
            }
        }
        Shape::Seasonality => {
            if pa.is_some_and(|p| not_a_quantity(p.kind)) || !vocab.lists("ts_delay") {
                return None;
            }
            ops.push("ts_delay".into());
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            let positive = pa.map_or_else(|| positive_by_nature(a), |p| p.kind.positive());
            let slow = pa.is_some_and(|p| p.cadence.min_window() >= 63);
            if positive {
                // Year-over-year growth: the seasonal pattern compared away.
                format!("{cs}({a} / ts_delay({a}, {YEAR}))")
            } else if slow {
                // A quarterly figure against the same quarter a year earlier.
                format!("{cs}({a} - ts_delay({a}, {YEAR}))")
            } else {
                // A daily signed series (a return): the coming month's average in each of the last
                // two years — what this time of year has done before.
                let month = 21;
                let sm = smooth(pa, month, rng, &mut ops)?;
                let one = YEAR - month;
                let two = 2 * YEAR - month;
                format!("{cs}(ts_delay({sm}({a}, {month}), {one}) + ts_delay({sm}({a}, {month}), {two}))")
            }
        }
        Shape::RiskAdjustedDrift => {
            if pa.is_some_and(|p| not_a_quantity(p.kind)) { return None; }
            let short = win(rng, pa, 5, 63);
            let long = longer(rng, pa, short, 21, 252);
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            ops.extend(["ts_delta".into(), "ts_std_dev".into()]);
            if ["ts_backfill", "abs"].iter().all(|name| vocab.usable.iter().any(|op| op == name)) && rng.below(2) == 0 {
                ops.extend(["ts_backfill".into(), "abs".into()]);
                format!("x = ts_backfill({a}, {long}); r = ts_delta(x, {short}) / (ts_std_dev(x, {long}) + 0.0001); {cs}(r / (1 + abs(r)))")
            } else {
                format!("{cs}(ts_delta({a}, {short}) / (ts_std_dev({a}, {long}) + 0.0001))")
            }
        }
        Shape::LaggedInnovation => {
            if pa.is_some_and(|p| not_a_quantity(p.kind)) { return None; }
            let window = win(rng, pa, 21, 126);
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            ops.extend(["ts_delay".into(), "ts_mean".into(), "ts_std_dev".into()]);
            format!("{cs}({})", lagged_innovation(a, &window.to_string()))
        }
        Shape::RelativeAcceleration => {
            let b = leaves.get(1)?;
            if [pa, pb].into_iter().flatten().any(|p| not_a_quantity(p.kind)) { return None; }
            let slow = [pa, pb].into_iter().flatten().max_by_key(|p| p.cadence.min_window());
            let short = win(rng, slow, 5, 63);
            let long = longer(rng, slow, short, 21, 252);
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            ops.push("ts_delta".into());
            let gap = format!("({cs}({a}) - {cs}({b}))");
            format!("{cs}(ts_delta({gap}, {short}) / {short} - ts_delta({gap}, {long}) / {long})")
        }
        Shape::PairSpread => {
            let b = leaves.get(1)?;
            if [pa, pb].into_iter().flatten().any(|p| not_a_quantity(p.kind)) {
                return None;
            }
            let norm = vocab.spread_normaliser()?;
            let cs = take(Role::Cs, &[], None, rng, &mut ops)?;
            if vocab.usable.iter().any(|op| op == "abs") && rng.below(3) == 0 {
                ops.push("abs".into());
                let left = format!("{cs}({a})");
                let right = format!("{cs}({b})");
                return Some((relative_gap(&left, &right), ops));
            }
            let slow = [pa, pb]
                .into_iter()
                .flatten()
                .max_by_key(|p| p.cadence.min_window());
            let w = win(rng, slow, 21, 252);
            ops.push(norm.to_string());
            // Ranked first, so the two are comparable whatever their units; the gap is measured
            // against its own history and faded.
            format!("{cs}(-{norm}({cs}({a}) - {cs}({b}), {w}))")
        }
    };
    Some((expr, ops))
}

/// A field that is a label, a date or a yes/no flag: never measured as a quantity over time.
fn not_a_quantity(kind: crate::profiles::Kind) -> bool {
    matches!(
        kind,
        crate::profiles::Kind::Category | crate::profiles::Kind::Timestamp | crate::profiles::Kind::Flag
    )
}

/// `condition ? signal : nan` (with `if_else` when the account lists it): instruments where the
/// condition fails are left out, rather than given a weight.
fn conditional(vocab: &Vocabulary, condition: &str, signal: &str, ops: &mut Vec<String>) -> String {
    if vocab.lists("if_else") {
        ops.push("if_else".into());
        format!("if_else({condition}, {signal}, nan)")
    } else {
        format!("{condition} ? {signal} : nan")
    }
}

/// Normalize against the history available before the current observation.
pub(crate) const LAGGED_INNOVATION: &str = "({f1} - ts_delay(ts_mean({f1}, {w}), 1)) / (ts_delay(ts_std_dev({f1}, {w}), 1) + 0.0001)";

pub(crate) fn lagged_innovation(operand: &str, window: &str) -> String {
    LAGGED_INNOVATION.replace("{f1}", operand).replace("{w}", window)
}

/// A bounded, symmetric spread that also works for signed inputs.
pub(crate) fn relative_gap(left: &str, right: &str) -> String {
    format!("(({left}) - ({right})) / (abs({left}) + abs({right}) + 0.0001)")
}

/// Whether a field is positive by nature (a price, a volume, a size), judged from its id.
pub fn positive_by_nature(operand: &str) -> bool {
    if operand.starts_with("days_from_last_change(") || operand.starts_with("vec_count(") {
        return false;
    }
    let id = crate::generator::field_of(operand).to_ascii_lowercase();
    const SIGNED: &[&str] = &[
        "return", "ret_", "chg", "change", "delta", "diff", "surprise", "growth", "_ni_", "income", "eps",
        "flow",
    ];
    const POSITIVE: &[&str] = &[
        "close",
        "open",
        "high",
        "low",
        "vwap",
        "volume",
        "adv",
        "cap",
        "assets",
        "sales",
        "revenue",
        "shares",
        "price",
        "employees",
        "liabilities",
        "debt",
        "equity",
        "cash",
        "inventory",
        "volatility",
    ];
    !SIGNED.iter().any(|s| id.contains(s)) && POSITIVE.iter().any(|p| id.contains(p))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn catalog() -> MemoryCatalog {
        let mut c = MemoryCatalog::default();
        let r = [Scope::Regular];
        for (def, cat) in [
            ("rank(x, rate=2)", "Cross Sectional"),
            ("zscore(x)", "Cross Sectional"),
            ("winsorize(x, std=4)", "Cross Sectional"),
            ("vector_neut(x, y)", "Cross Sectional"),
            ("ts_mean(x, d)", "Time Series"),
            ("ts_delta(x, d)", "Time Series"),
            ("ts_rank(x, d, constant = 0)", "Time Series"),
            ("ts_zscore(x, d)", "Time Series"),
            ("ts_decay_linear(x, d, dense = false)", "Time Series"),
            ("ts_corr(x, y, d)", "Time Series"),
            ("ts_count_nans(x, d)", "Time Series"),
            ("ts_std_dev(x, d)", "Time Series"),
            ("ts_delay(x, d)", "Time Series"),
            ("group_rank(x, group)", "Group"),
            ("group_neutralize(x, group)", "Group"),
            ("group_mean(x, weight, group)", "Group"),
            ("vec_avg(x)", "Vector"),
            ("add(x, y, filter = false)", "Arithmetic"),
            ("abs(x)", "Arithmetic"),
            ("s_log_1p(x)", "Arithmetic"),
            ("log(x)", "Arithmetic"),
            ("reverse(x)", "Arithmetic"),
            ("max(x, y, ..)", "Arithmetic"),
            ("min(x, y, ..)", "Arithmetic"),
            ("hump(x, hump = 0.01)", "Transformational"),
            ("trade_when(x, y, z)", "Transformational"),
            ("if_else(input1, input2, input 3)", "Logical"),
            ("regression_neut(y, x)", "Cross Sectional"),
        ] {
            c.add_operator_definition(def, &r, Some(cat));
        }
        c.add_operator_definition("generate_stats(alpha)", &[Scope::Combo], Some("Special"));
        c
    }

    #[test]
    fn roles_come_from_the_accounts_catalog() {
        let v = Vocabulary::from_catalog(&catalog(), &["zscore".into()]);
        assert_eq!(
            v.ops(Role::Cs),
            ["rank", "winsorize"],
            "excluded and two-argument ones left out"
        );
        assert!(v.ops(Role::Ts).contains(&"ts_rank".to_string()));
        assert!(
            !v.ops(Role::Ts).contains(&"ts_count_nans".to_string()),
            "bookkeeping is not a signal"
        );
        assert_eq!(v.ops(Role::TsPair), ["ts_corr"]);
        assert_eq!(v.ops(Role::Group), ["group_neutralize", "group_rank"]);
        assert_eq!(v.ops(Role::Vector), ["vec_avg"]);
        assert_eq!(v.shapes().len(), SHAPES.len());
        // Without a group operator, no group shapes.
        let mut c = catalog();
        c.operators.retain(|k, _| !k.starts_with("group_"));
        let v = Vocabulary::from_catalog(&c, &[]);
        assert!(v.shapes().iter().all(|s| !s.needs().contains(&Role::Group)));
        assert!(
            Vocabulary::from_catalog(&MemoryCatalog::default(), &[])
                .shapes()
                .is_empty()
        );
    }

    #[test]
    fn every_shape_composes_valid_expressions() {
        let cat = catalog();
        let v = Vocabulary::from_catalog(&cat, &[]);
        let mut rng = Rng::for_wave(1, 1, "grammar");
        let used = HashMap::new();
        for shape in v.shapes() {
            for _ in 0..10 {
                let leaves = vec!["close".to_string(), "volume".to_string()];
                let (expr, ops) = compose(
                    shape,
                    &v,
                    &leaves,
                    &["industry".into(), "sector".into()],
                    &used,
                    &mut rng,
                    &[],
                    &Learned::default(),
                )
                .unwrap();
                assert!(!ops.is_empty());
                let report = pw_fx::check(&expr, &cat, &pw_fx::CheckOptions::default());
                assert!(report.is_simulatable(), "{expr}: {:?}", report.diagnostics);
                let fields = report.analysis.unwrap().unique_fields_excluding_groups;
                assert_eq!(fields, shape.fields(), "{expr}");
            }
        }
    }

    #[test]
    fn new_shapes_use_arithmetic_logic_and_conditions() {
        let cat = catalog();
        let v = Vocabulary::from_catalog(&cat, &[]);
        assert_eq!(
            v.ops(Role::Unary),
            ["abs", "s_log_1p"],
            "reverse is only a sign flip"
        );
        assert_eq!(v.ops(Role::Compress), ["log"]);
        assert_eq!(v.ops(Role::Wrap), ["hump"]);
        assert_eq!(v.ops(Role::CsPair), ["regression_neut", "vector_neut"]);
        let mut rng = Rng::for_wave(7, 1, "grammar");
        let leaves = vec!["close".to_string(), "volume".to_string()];
        let mut seen = String::new();
        for shape in [
            Shape::Gated,
            Shape::Confirmed,
            Shape::Event,
            Shape::Blend,
            Shape::LogTs,
            Shape::Neutralized,
        ] {
            for _ in 0..6 {
                let (e, _) = compose(
                    shape,
                    &v,
                    &leaves,
                    &[],
                    &HashMap::new(),
                    &mut rng,
                    &[],
                    &Learned::default(),
                )
                .unwrap();
                seen.push_str(&e);
                seen.push('\n');
            }
        }
        for needle in [
            "if_else(",
            "&&",
            "trade_when(",
            " + ",
            "log(",
            "regression_neut(",
            ", nan)",
        ] {
            assert!(seen.contains(needle), "{needle} not in\n{seen}");
        }
        // `log` only of a quantity that is positive by nature.
        assert!(
            compose(
                Shape::LogTs,
                &v,
                &["returns".into()],
                &[],
                &HashMap::new(),
                &mut rng,
                &[],
                &Learned::default(),
            )
            .is_none()
        );
        assert!(positive_by_nature("vec_avg(mdl_market_cap)"));
        assert!(!positive_by_nature("eps_surprise"));
    }

    #[test]
    fn operators_and_windows_suit_the_data_they_get() {
        use crate::profiles::{Cadence, FieldProfile, Kind, Source, Unit};
        let cat = catalog();
        let v = Vocabulary::from_catalog(&cat, &[]);
        let mut rng = Rng::for_wave(11, 1, "grammar");
        let profile = |kind, cadence| FieldProfile {
            kind,
            cadence,
            unit: Unit::None,
            sparse: cadence == Cadence::Event,
            source: Source::Rules,
        };
        let flag = profile(Kind::Flag, Cadence::Daily);
        let price = profile(Kind::Price, Cadence::Daily);
        let quarterly = profile(Kind::Size, Cadence::Slow);
        let none = Learned::default();
        // A yes/no flag is never correlated or regressed.
        for _ in 0..20 {
            assert!(
                compose(
                    Shape::Pair,
                    &v,
                    &["news_flag".into(), "close".into()],
                    &[],
                    &HashMap::new(),
                    &mut rng,
                    &[flag, price],
                    &none,
                )
                .is_none()
            );
        }
        // A quarterly figure gets quarterly lookbacks.
        for _ in 0..20 {
            let (e, _) = compose(
                Shape::CsTs,
                &v,
                &["assets".into()],
                &[],
                &HashMap::new(),
                &mut rng,
                &[quarterly],
                &none,
            )
            .unwrap();
            let w: u32 = e
                .rsplit(", ")
                .next()
                .unwrap()
                .trim_end_matches(')')
                .parse()
                .unwrap();
            assert!(w >= 63, "{e}");
        }
        // What has worked on this kind of data here is drawn more often.
        let mut learned = Learned::default();
        for op in v.ops(Role::Ts) {
            let tries = if op == "ts_mean" {
                (12.0, 12.0)
            } else {
                (0.0, 12.0)
            };
            learned.stats.insert((op.clone(), Kind::Price), tries);
        }
        let mut means = 0;
        for _ in 0..60 {
            let (e, _) = compose(
                Shape::CsTs,
                &v,
                &["close".into()],
                &[],
                &HashMap::new(),
                &mut rng,
                &[price],
                &learned,
            )
            .unwrap();
            means += usize::from(e.contains("ts_mean("));
        }
        assert!(means > 30, "{means} of 60");
    }

    #[test]
    fn regime_seasonality_and_pair_spread_compose_from_the_account() {
        use crate::profiles::{Cadence, FieldProfile, Kind, Source, Unit};
        let cat = catalog();
        let v = Vocabulary::from_catalog(&cat, &[]);
        for s in [Shape::Regime, Shape::Seasonality, Shape::PairSpread] {
            assert!(v.shapes().contains(&s), "{s:?} offered");
            assert_eq!(Shape::from_id(s.id()), Some(s));
            assert!(
                crate::methods::catalog().iter().any(|m| m.id == s.method()),
                "{s:?} is a method"
            );
        }
        let mut rng = Rng::for_wave(5, 2, "grammar");
        let none = Learned::default();
        let mk = |shape, leaves: &[&str], profiles: &[FieldProfile], rng: &mut Rng| {
            let leaves: Vec<String> = leaves.iter().map(|s| s.to_string()).collect();
            compose(shape, &v, &leaves, &[], &HashMap::new(), rng, profiles, &none)
        };
        let check = |e: &str| {
            let r = pw_fx::check(e, &cat, &pw_fx::CheckOptions::default());
            assert!(r.is_simulatable(), "{e}: {:?}", r.diagnostics);
        };
        // Regime: the sign follows the instrument's own volatility regime.
        let (e, _) = mk(Shape::Regime, &["close"], &[], &mut rng).unwrap();
        assert!(
            e.contains("ts_std_dev(close") && e.contains("if_else(") && e.contains(", -"),
            "{e}"
        );
        check(&e);
        // Seasonality: year-over-year for a positive quantity, the seasonal month for a return.
        let (yoy, _) = mk(Shape::Seasonality, &["close"], &[], &mut rng).unwrap();
        assert!(yoy.contains("close / ts_delay(close, 252)"), "{yoy}");
        check(&yoy);
        let (month, _) = mk(Shape::Seasonality, &["returns"], &[], &mut rng).unwrap();
        assert!(
            month.contains("ts_delay(") && month.contains(", 231)") && month.contains(", 483)"),
            "{month}"
        );
        check(&month);
        let quarterly = FieldProfile {
            kind: Kind::Change,
            cadence: Cadence::Slow,
            unit: Unit::None,
            sparse: false,
            source: Source::Rules,
        };
        let (q, _) = mk(Shape::Seasonality, &["eps"], &[quarterly], &mut rng).unwrap();
        assert!(q.contains("eps - ts_delay(eps, 252)"), "{q}");
        // Pair spread: two ranked quantities, the gap normalised over time and faded.
        let (p, _) = mk(Shape::PairSpread, &["close", "volume"], &[], &mut rng).unwrap();
        assert!(
            p.contains("(-ts_zscore(") && p.contains("(close) - ") && p.contains("(volume)"),
            "{p}"
        );
        check(&p);
        // A flag is never treated as a quantity.
        let flag = FieldProfile {
            kind: Kind::Flag,
            cadence: Cadence::Daily,
            unit: Unit::None,
            sparse: true,
            source: Source::Rules,
        };
        assert!(mk(Shape::Regime, &["news_flag"], &[flag], &mut rng).is_none());
        // Without ts_std_dev there is no regime shape.
        let mut c = catalog();
        c.operators.retain(|k, _| k != "ts_std_dev");
        assert!(
            !Vocabulary::from_catalog(&c, &[])
                .shapes()
                .contains(&Shape::Regime)
        );
    }

    #[test]
    fn operators_used_in_the_wave_are_drawn_less() {
        let v = Vocabulary::from_catalog(&catalog(), &[]);
        let mut rng = Rng::for_wave(3, 1, "ops");
        let mut used: HashMap<String, usize> = HashMap::new();
        used.insert("ts_mean".into(), 5);
        let n = (0..200)
            .filter(|_| pick_op(&v, Role::Ts, &used, &mut rng).as_deref() == Some("ts_mean"))
            .count();
        assert!(n < 10, "{n}");
    }
}
