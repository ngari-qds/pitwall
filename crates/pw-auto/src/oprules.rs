//! How every operator is used: one or more forms per operator, each a template around an input,
//! so no operator is left out for taking more than one input, a group, a setting or a value. The
//! Operator Ladder builds each rung from these, and the generator's "wrap" mutation draws from them.
//!
//! Placeholders: `{x}` the input (a field or an alpha), `{d}` a window that suits the input's
//! cadence, `{g}` the grouping, `{y}` and `{z}` partner series (by the input's kind: volume for
//! prices, prices for volumes, returns and size otherwise), `{vol}` a volume series. Each form says
//! what data it needs: any, positive values (logs, roots, inverses), a change (a product of
//! `1 + x`), or a vector field (vector operators). Settings are written by name with the values a
//! form means (`driver=uniform`, `target_tvr=0.2`); an operator with several useful settings has a
//! form for each.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Serialize;

/// What a form needs of its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Needs {
    /// Any number.
    Any,
    /// Values above zero (a price, a size, a count).
    Positive,
    /// A change or a return (so `1 + x` is a growth factor).
    Change,
    /// A vector field (several values per instrument and day).
    Vector,
}

/// An operator's usage rule.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub name: &'static str,
    /// What it does with the input, in a few words.
    pub how: &'static str,
    pub forms: &'static [(&'static str, Needs)],
}

use Needs::{Any, Change, Positive, Vector};

macro_rules! rules {
    ($($name:literal => $how:literal: [$(($form:literal, $needs:ident)),* $(,)?]),* $(,)?) => {
        &[$(Rule { name: $name, how: $how, forms: &[$(($form, $needs)),*] }),*]
    };
}

/// Every regular operator BRAIN lists (the bundled reference catalog), with its forms.
pub const RULES: &[Rule] = rules! {
    // Each operator runs on its own: no rank around it, no scaling to deciles. An operator of two
    // or three inputs pairs the input with a partner ({y}, {z}: in the Ladder a transformation of
    // the same field, elsewhere another series); threshold operators take the z-score, because
    // their limits only mean something on a common scale.
    // ── Arithmetic ────────────────────────────────────────────────────────────────────────────
    "abs" => "magnitude": [("abs({x})", Any)],
    "add" => "plus its change, or plus a partner": [("add({x}, ts_delta({x}, {d}))", Any), ("add({x}, {y}, filter=true)", Any)],
    "arc_cos" => "arc cosine": [("arc_cos({x})", Any)],
    "arc_sin" => "arc sine": [("arc_sin({x})", Any)],
    "arc_tan" => "arc tangent": [("arc_tan({x})", Any)],
    "ceiling" => "rounded up": [("ceiling({x})", Any)],
    "densify" => "a dense grouping to neutralize within": [("group_neutralize({x}, densify({g}))", Any)],
    "divide" => "risk-scaled, or a ratio to a partner": [("divide({x}, ts_std_dev({x}, {d}))", Any), ("divide({x}, {y})", Any)],
    "exp" => "exponential": [("exp({x})", Any)],
    "floor" => "rounded down": [("floor({x})", Any)],
    "fraction" => "the fractional part": [("fraction({x})", Any)],
    "inverse" => "the reciprocal": [("inverse({x})", Any)],
    "log" => "the logarithm": [("log({x})", Positive)],
    "log_diff" => "the daily log change": [("log_diff({x})", Positive)],
    "max" => "the larger of it and its mean, or of it and a partner": [("max({x}, ts_mean({x}, {d}))", Any), ("max({x}, {y})", Any)],
    "min" => "the smaller of it and its mean, or of it and a partner": [("min({x}, ts_mean({x}, {d}))", Any), ("min({x}, {y})", Any)],
    "multiply" => "times its own change, or times a partner": [("multiply({x}, ts_delta({x}, {d}))", Any), ("multiply({x}, {y}, filter=true)", Any)],
    "nan_mask" => "only where it is rising": [("nan_mask({x}, ts_delta({x}, {d}))", Any)],
    "nan_out" => "extremes taken out (on its z-score)": [("nan_out(zscore({x}), lower=-3, upper=3)", Any)],
    "pasteurize" => "cleaned of values outside the universe": [("pasteurize({x})", Any)],
    "power" => "squared, or square-rooted": [("power({x}, 2)", Any), ("power({x}, 0.5)", Positive)],
    "purify" => "cleaned of infinities": [("purify({x})", Any)],
    "replace" => "zeros as missing": [("replace({x}, target=\"0\", dest=\"nan\")", Any)],
    "reverse" => "the opposite side": [("reverse({x})", Any)],
    "round" => "rounded": [("round({x})", Any)],
    "round_down" => "rounded down to a step": [("round_down({x}, f=1)", Any)],
    "s_log_1p" => "a signed log": [("s_log_1p({x})", Any)],
    "sigmoid" => "squashed": [("sigmoid({x})", Any)],
    "sign" => "its sign": [("sign({x})", Any)],
    "signed_power" => "stretched or compressed, sign kept": [("signed_power({x}, 2)", Any), ("signed_power({x}, 0.5)", Any)],
    "sqrt" => "the square root": [("sqrt({x})", Positive)],
    "subtract" => "distance from its mean, or from a partner": [("subtract({x}, ts_mean({x}, {d}))", Any), ("subtract({x}, {y}, filter=true)", Any)],
    "tanh" => "squashed": [("tanh({x})", Any)],
    "to_nan" => "zeros as missing": [("to_nan({x}, value=0)", Any)],
    // ── Cross sectional ───────────────────────────────────────────────────────────────────────
    "generalized_rank" => "rank with a curvature": [("generalized_rank({x}, m=2)", Any)],
    "multi_regression" => "what its partners do not explain": [("multi_regression({x}, {y}, {z}, days={d})", Any)],
    "normalize" => "demeaned, or scaled by its spread": [("normalize({x})", Any), ("normalize({x}, useStd=true, limit=3)", Any)],
    "one_side" => "the long side only, or the short": [("one_side({x}, side=long)", Any), ("one_side({x}, side=short)", Any)],
    "quantile" => "mapped to a distribution": [("quantile({x}, driver=gaussian)", Any), ("quantile({x}, driver=uniform)", Any), ("quantile({x}, driver=cauchy)", Any)],
    "rank" => "the cross-sectional rank": [("rank({x})", Any), ("rank({x}, rate=0)", Any)],
    "rank_by_side" => "each side ranked on its own": [("rank_by_side({x})", Any)],
    "rank_gmean_amean_diff" => "how unevenly its signals agree": [("rank_gmean_amean_diff({x}, {y}, ts_delta({x}, {d}))", Any)],
    "regression_neut" => "neutral to a partner": [("regression_neut({x}, {y})", Any)],
    "regression_proj" => "the part a partner explains": [("regression_proj({x}, {y})", Any)],
    "scale" => "scaled to book size, or tilted long": [("scale({x})", Any), ("scale({x}, longscale=1, shortscale=0.5)", Any)],
    "scale_down" => "scaled into [0, 1]": [("scale_down({x})", Any)],
    "truncate" => "no position over 5%": [("truncate({x}, maxPercent=0.05)", Any)],
    "vector_neut" => "orthogonal to a partner": [("vector_neut({x}, {y})", Any)],
    "vector_proj" => "projected on a partner": [("vector_proj({x}, {y})", Any)],
    "winsorize" => "tails clipped": [("winsorize({x}, std=3)", Any), ("winsorize({x}, std=4)", Any)],
    "zscore" => "the cross-sectional z-score": [("zscore({x})", Any)],
    // ── Group ─────────────────────────────────────────────────────────────────────────────────
    "group_backfill" => "gaps filled within its group": [("group_backfill({x}, {g}, {d})", Any)],
    "group_cartesian_product" => "neutral within buckets of a size series in each group": [("group_neutralize({x}, group_cartesian_product({g}, bucket(rank({size}), range=\"0, 1, 0.25\")))", Any)],
    "group_coalesce" => "neutral within the finest group known": [("group_neutralize({x}, group_coalesce(subindustry, industry, sector))", Any)],
    "group_count" => "how many in its group": [("group_count({x}, {g})", Any)],
    "group_extra" => "gaps filled with the group's mean": [("group_extra({x}, 1, {g})", Any)],
    "group_max" => "its group's largest": [("group_max({x}, {g})", Any)],
    "group_mean" => "its group's mean (equal or size weighted)": [("group_mean({x}, 1, {g})", Any), ("group_mean({x}, abs({size}), {g})", Any)],
    "group_median" => "its group's median": [("group_median({x}, {g})", Any)],
    "group_min" => "its group's smallest": [("group_min({x}, {g})", Any)],
    "group_multi_regression" => "what its partners do not explain, within groups": [("group_multi_regression({x}, {y}, {z}, {g}, days={d})", Any)],
    "group_neutralize" => "neutral within its group": [("group_neutralize({x}, {g})", Any)],
    "group_normalize" => "normalized within its group": [("group_normalize({x}, {g})", Any)],
    "group_percentage" => "its group's median, or its upper fifth": [("group_percentage({x}, {g}, percentage=0.5)", Any), ("group_percentage({x}, {g}, percentage=0.8)", Any)],
    "group_rank" => "ranked within its group": [("group_rank({x}, {g})", Any)],
    "group_scale" => "scaled within its group": [("group_scale({x}, {g})", Any)],
    "group_std_dev" => "its group's spread": [("group_std_dev({x}, {g})", Any)],
    "group_sum" => "its group's sum": [("group_sum({x}, {g})", Any)],
    "group_vector_neut" => "orthogonal to a partner within groups": [("group_vector_neut({x}, {y}, {g})", Any)],
    "group_vector_proj" => "projected on a partner within groups": [("group_vector_proj({x}, {y}, {g})", Any)],
    "group_zscore" => "z-score within its group": [("group_zscore({x}, {g})", Any)],
    // ── Logical: the field itself, kept where a condition on its own transformations holds ────
    // (a bare condition would give every stock 0 or 1)
    "and" => "itself, only when above its mean and rising": [("{x} * and({x} > ts_mean({x}, {d}), ts_delta({x}, {d}) > 0)", Any)],
    "equal" => "itself, only at its high": [("{x} * ({x} == ts_max({x}, {d}))", Any)],
    "greater" => "itself, only above its mean": [("{x} * ({x} > ts_mean({x}, {d}))", Any)],
    "greater_equal" => "itself, only at or above its mean": [("{x} * ({x} >= ts_mean({x}, {d}))", Any)],
    "if_else" => "itself above its mean, its mean below": [("if_else({x} > ts_mean({x}, {d}), {x}, ts_mean({x}, {d}))", Any)],
    "is_finite" => "itself where it has a value": [("{x} * is_finite({x})", Any)],
    "is_nan" => "gaps filled from its past": [("if_else(is_nan({x}), ts_backfill({x}, {d}), {x})", Any)],
    "is_not_finite" => "non-finite values filled from its past": [("if_else(is_not_finite({x}), ts_backfill({x}, {d}), {x})", Any)],
    "is_not_nan" => "itself where it has a value": [("{x} * is_not_nan({x})", Any)],
    "less" => "itself, only below its mean": [("{x} * ({x} < ts_mean({x}, {d}))", Any)],
    "less_equal" => "itself, only at or below its mean": [("{x} * ({x} <= ts_mean({x}, {d}))", Any)],
    "negate" => "itself, only when not above its mean": [("{x} * negate({x} > ts_mean({x}, {d}))", Any)],
    "not" => "itself, only when not rising": [("{x} * not(ts_delta({x}, {d}) > 0)", Any)],
    "not_equal" => "itself, only when it changed": [("{x} * ({x} != ts_delay({x}, 1))", Any)],
    "or" => "itself, when rising or above its mean": [("{x} * or(ts_delta({x}, {d}) > 0, {x} > ts_mean({x}, {d}))", Any)],
    // ── Special ───────────────────────────────────────────────────────────────────────────────
    "convert" => "dollars as shares": [("convert({x}, mode=\"dollar2share\")", Positive)],
    "inst_pnl" => "its own PnL per stock": [("inst_pnl({x})", Any)],
    // ── Time series ───────────────────────────────────────────────────────────────────────────
    "days_from_last_change" => "days since it changed": [("days_from_last_change({x})", Any)],
    "hump" => "changes only past a threshold": [("hump({x}, hump=0.01)", Any), ("hump({x}, hump=0.05)", Any)],
    "hump_decay" => "small changes ignored": [("hump_decay({x}, p=0.01)", Any)],
    "inst_tvr" => "its own turnover per stock": [("inst_tvr({x}, {d})", Any)],
    "jump_decay" => "jumps decayed": [("jump_decay({x}, {d})", Any), ("jump_decay({x}, {d}, sensitivity=0.3, force=0.2)", Any)],
    "kth_element" => "the last valid value": [("kth_element({x}, {d}, k=1)", Any)],
    "last_diff_value" => "its last different value": [("last_diff_value({x}, {d})", Any)],
    "ts_arg_max" => "days since its high": [("ts_arg_max({x}, {d})", Any)],
    "ts_arg_min" => "days since its low": [("ts_arg_min({x}, {d})", Any)],
    "ts_av_diff" => "distance from its average": [("ts_av_diff({x}, {d})", Any)],
    "ts_backfill" => "gaps filled from its past": [("ts_backfill({x}, {d})", Any)],
    "ts_co_kurtosis" => "co-kurtosis with a partner": [("ts_co_kurtosis({x}, {y}, {d})", Any)],
    "ts_co_skewness" => "co-skewness with a partner": [("ts_co_skewness({x}, {y}, {d})", Any)],
    "ts_corr" => "correlation with a partner, or with its own past": [("ts_corr({x}, {y}, {d})", Any), ("ts_corr({x}, ts_delay({x}, 1), {d})", Any)],
    "ts_count_nans" => "how many gaps": [("ts_count_nans({x}, {d})", Any)],
    "ts_covariance" => "covariance with a partner": [("ts_covariance({x}, {y}, {d})", Any)],
    "ts_decay_exp_window" => "exponentially decayed (fast or slow)": [("ts_decay_exp_window({x}, {d}, factor=0.5)", Any), ("ts_decay_exp_window({x}, {d}, factor=0.8)", Any)],
    "ts_decay_linear" => "linearly decayed": [("ts_decay_linear({x}, {d})", Any)],
    "ts_delay" => "its past value": [("ts_delay({x}, {d})", Any)],
    "ts_delta" => "its change": [("ts_delta({x}, {d})", Any)],
    "ts_delta_limit" => "its change, limited by a volume series": [("ts_delta_limit({x}, {vol}, limit_volume=0.1)", Any)],
    "ts_entropy" => "how disordered it has been": [("ts_entropy({x}, {d})", Any)],
    "ts_ir" => "its information ratio": [("ts_ir({x}, {d})", Any)],
    "ts_kurtosis" => "its kurtosis": [("ts_kurtosis({x}, {d})", Any)],
    "ts_max" => "its high": [("ts_max({x}, {d})", Any)],
    "ts_max_diff" => "distance from its high": [("ts_max_diff({x}, {d})", Any)],
    "ts_mean" => "its average": [("ts_mean({x}, {d})", Any)],
    "ts_median" => "its median": [("ts_median({x}, {d})", Any)],
    "ts_min" => "its low": [("ts_min({x}, {d})", Any)],
    "ts_min_diff" => "distance from its low": [("ts_min_diff({x}, {d})", Any)],
    "ts_min_max_cps" => "where it sits in its range": [("ts_min_max_cps({x}, {d}, f=2)", Any)],
    "ts_min_max_diff" => "where it sits in its range": [("ts_min_max_diff({x}, {d}, f=0.5)", Any)],
    "ts_moment" => "its variance, skew or kurtosis moment": [("ts_moment({x}, {d}, k=2)", Any), ("ts_moment({x}, {d}, k=3)", Any), ("ts_moment({x}, {d}, k=4)", Any)],
    "ts_partial_corr" => "correlation with a partner, a second held out": [("ts_partial_corr({x}, {y}, {z}, {d})", Any)],
    "ts_percentage" => "its median, or its upper fifth": [("ts_percentage({x}, {d}, percentage=0.5)", Any), ("ts_percentage({x}, {d}, percentage=0.8)", Any)],
    "ts_poly_regression" => "what a curve on a partner does not explain": [("ts_poly_regression({x}, {y}, {d}, k=2)", Any)],
    "ts_product" => "compounded growth": [("ts_product(1 + {x}, {d})", Change), ("ts_product({x}, {d})", Positive)],
    "ts_quantile" => "mapped to a distribution over time": [("ts_quantile({x}, {d}, driver=\"gaussian\")", Any), ("ts_quantile({x}, {d}, driver=\"uniform\")", Any)],
    "ts_rank" => "its rank over time": [("ts_rank({x}, {d})", Any)],
    "ts_rank_gmean_amean_diff" => "how unevenly its signals agree over time": [("ts_rank_gmean_amean_diff({x}, {y}, ts_delta({x}, 1), {d})", Any)],
    "ts_regression" => "what a partner does not explain, or its trend": [("ts_regression({x}, {y}, {d})", Any), ("ts_regression({x}, ts_step(1), {d}, rettype=2)", Any)],
    "ts_returns" => "its return (simple or log)": [("ts_returns({x}, {d})", Positive), ("ts_returns({x}, {d}, mode=2)", Positive)],
    "ts_scale" => "scaled within its range": [("ts_scale({x}, {d})", Any)],
    "ts_skewness" => "its skew": [("ts_skewness({x}, {d})", Any)],
    "ts_std_dev" => "its volatility": [("ts_std_dev({x}, {d})", Any)],
    "ts_step" => "how steadily it trends": [("ts_corr({x}, ts_step(1), {d})", Any)],
    "ts_sum" => "its sum": [("ts_sum({x}, {d})", Any)],
    "ts_target_tvr_decay" => "decayed to a target turnover": [("ts_target_tvr_decay({x}, lambda_min=0, lambda_max=1, target_tvr=0.1)", Any), ("ts_target_tvr_decay({x}, lambda_min=0, lambda_max=1, target_tvr=0.2)", Any)],
    "ts_target_tvr_delta_limit" => "volume-limited to a target turnover": [("ts_target_tvr_delta_limit({x}, {vol}, lambda_min=0, lambda_max=1, target_tvr=0.1)", Any)],
    "ts_target_tvr_hump" => "humped to a target turnover": [("ts_target_tvr_hump({x}, lambda_min=0, lambda_max=1, target_tvr=0.1)", Any)],
    "ts_theilsen" => "a robust slope on a partner, or its trend": [("ts_theilsen({x}, {y}, {d})", Any), ("ts_theilsen({x}, ts_step(1), {d})", Any)],
    "ts_triple_corr" => "how it moves with two partners": [("ts_triple_corr({x}, {y}, {z}, {d})", Any)],
    "ts_vector_neut" => "orthogonal to a partner over time": [("ts_vector_neut({x}, {y}, {d})", Any)],
    "ts_vector_proj" => "projected on a partner over time": [("ts_vector_proj({x}, {y}, {d})", Any)],
    "ts_weighted_decay" => "decayed (half or most weight today)": [("ts_weighted_decay({x}, k=0.5)", Any), ("ts_weighted_decay({x}, k=0.8)", Any)],
    "ts_zscore" => "its z-score over time": [("ts_zscore({x}, {d})", Any)],
    // ── Transformational ──────────────────────────────────────────────────────────────────────
    "bucket" => "neutral within buckets of a size series, or ranked within a partner's buckets": [("group_neutralize({x}, bucket(rank({size}), range=\"0.1, 1, 0.1\"))", Any), ("group_rank({x}, bucket(rank({y}), range=\"0, 1, 0.2\"))", Any)],
    "clamp" => "clamped to three standard deviations (on its z-score)": [("clamp(zscore({x}), lower=-3, upper=3)", Any)],
    "filter" => "filtered over its last days": [("filter({x}, h=\"1, 2, 3, 4\", t=\"0.5\")", Any)],
    "keep" => "kept while rising": [("keep({x}, ts_delta({x}, {d}) > 0, period=5)", Any)],
    "left_tail" => "its low tail only (on its z-score)": [("left_tail(zscore({x}), maximum=-1)", Any), ("left_tail({x}, maximum=0)", Any)],
    "right_tail" => "its high tail only (on its z-score)": [("right_tail(zscore({x}), minimum=1)", Any), ("right_tail({x}, minimum=0)", Any)],
    "tail" => "the middle set aside (on its z-score)": [("tail(zscore({x}), lower=-1, upper=1, newval=0)", Any)],
    "trade_when" => "traded when it changes, or when it moves more than usual": [("trade_when(ts_delta({x}, 1) != 0, {x}, -1)", Any), ("trade_when({vol} > ts_mean({vol}, 20), {x}, -1)", Any)],
    // ── Vector: on vector fields ──────────────────────────────────────────────────────────────
    "vec_avg" => "the average": [("vec_avg({x})", Vector)],
    "vec_choose" => "the first value": [("vec_choose({x}, nth=0)", Vector)],
    "vec_count" => "how many values": [("vec_count({x})", Vector)],
    "vec_filter" => "missing values dropped, then averaged": [("vec_avg(vec_filter({x}, value=nan))", Vector)],
    "vec_ir" => "the information ratio": [("vec_ir({x})", Vector)],
    "vec_kurtosis" => "the kurtosis": [("vec_kurtosis({x})", Vector)],
    "vec_max" => "the largest": [("vec_max({x})", Vector)],
    "vec_min" => "the smallest": [("vec_min({x})", Vector)],
    "vec_norm" => "the norm": [("vec_norm({x})", Vector)],
    "vec_percentage" => "the median": [("vec_percentage({x}, percentage=0.5)", Vector)],
    "vec_powersum" => "the sum of squares": [("vec_powersum({x}, constant=2)", Vector)],
    "vec_range" => "the range": [("vec_range({x})", Vector)],
    "vec_skewness" => "the skew": [("vec_skewness({x})", Vector)],
    "vec_stddev" => "the spread": [("vec_stddev({x})", Vector)],
    "vec_sum" => "the sum": [("vec_sum({x})", Vector)],
};

/// The rule for an operator, by name.
pub fn rule(name: &str) -> Option<&'static Rule> {
    static INDEX: OnceLock<HashMap<&'static str, &'static Rule>> = OnceLock::new();
    INDEX
        .get_or_init(|| RULES.iter().map(|r| (r.name, r)).collect())
        .get(name)
        .copied()
}

/// What an input is, for choosing forms and partners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// A price or anything else above zero.
    Positive,
    /// A change or a return.
    Change,
    /// A volume or a size.
    Volume,
    /// A vector field.
    Vector,
    /// Anything else (and any alpha being wrapped).
    Other,
}

impl InputKind {
    /// From a field profile's kind (what the field measures).
    pub fn of(kind: Option<crate::profiles::Kind>, vector: bool) -> Self {
        use crate::profiles::Kind as K;
        if vector {
            return InputKind::Vector;
        }
        match kind {
            Some(K::Price | K::Count) => InputKind::Positive,
            Some(K::Size) => InputKind::Volume,
            Some(K::Change) => InputKind::Change,
            _ => InputKind::Other,
        }
    }

    fn admits(self, needs: Needs) -> bool {
        match needs {
            Needs::Any => self != InputKind::Vector,
            Needs::Positive => matches!(self, InputKind::Positive | InputKind::Volume),
            Needs::Change => self == InputKind::Change,
            Needs::Vector => self == InputKind::Vector,
        }
    }
}

/// What a form is filled with.
#[derive(Debug, Clone)]
pub struct Fill<'a> {
    pub x: &'a str,
    pub kind: InputKind,
    pub windows: &'a [u32],
    pub group: &'a str,
    /// Partner series (`{y}`, `{z}`) and a volume series (`{vol}`); each may be written in terms
    /// of the input (`ts_delay({x}, {d})`).
    pub y: &'a str,
    pub z: &'a str,
    pub vol: &'a str,
    /// A size series (`{size}`: market cap, or another size field); empty when none may be used,
    /// and then the forms that need one are left out.
    pub size: &'a str,
}

/// Partners for an input of a kind: what it is usually compared with.
pub fn partners(kind: InputKind) -> (&'static str, &'static str) {
    match kind {
        InputKind::Positive => ("volume", "returns"),
        InputKind::Volume => ("close", "returns"),
        InputKind::Change => ("volume", "cap"),
        _ => ("returns", "volume"),
    }
}

/// One expression a rule makes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub expression: String,
    pub window: Option<u32>,
    pub how: &'static str,
}

/// The operators a form calls (its own and the helpers around it: `rank`, `ts_mean`…).
pub fn calls(form: &str) -> Vec<&str> {
    let b = form.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let quoted = start > 0 && b[start - 1] == b'"';
            if !quoted && b.get(i) == Some(&b'(') && !out.contains(&&form[start..i]) {
                out.push(&form[start..i]);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether every operator a form calls is one the account uses (`usable` empty: not known yet).
pub fn fits_account(form: &str, usable: &[String]) -> bool {
    usable.is_empty() || calls(form).iter().all(|c| usable.iter().any(|u| u == c))
}

/// An input written so it stays one operand inside a form (`a + b` → `(a + b)`).
pub fn operand(text: &str) -> String {
    let t = text.trim();
    let parsed = pw_fx::parse(t);
    let atom = parsed.diagnostics.is_empty()
        && parsed.program.stmts.len() == 1
        && matches!(
            parsed.program.stmts[0].kind,
            pw_fx::ast::StmtKind::Expr(pw_fx::ast::Expr {
                kind: pw_fx::ast::ExprKind::Ident(_)
                    | pw_fx::ast::ExprKind::Call { .. }
                    | pw_fx::ast::ExprKind::Number { .. },
                ..
            })
        );
    if atom { t.to_string() } else { format!("({t})") }
}

/// The expressions a rule makes for an input (one per form, and per window for forms with
/// `{d}`), or why it makes none.
pub fn expand(rule: &Rule, fill: &Fill<'_>) -> Result<Vec<Made>, String> {
    let mut out = Vec::new();
    let mut needs_seen: Vec<Needs> = Vec::new();
    let mut needs_size = false;
    for (form, needs) in rule.forms {
        if !fill.kind.admits(*needs) {
            needs_seen.push(*needs);
            continue;
        }
        if form.contains("{size}") && fill.size.is_empty() {
            needs_size = true;
            continue;
        }
        let x = operand(fill.x);
        // Partners first: one may be written in terms of the input and the window.
        let base = form
            .replace("{y}", fill.y)
            .replace("{z}", fill.z)
            .replace("{vol}", fill.vol)
            .replace("{size}", fill.size)
            .replace("{x}", &x)
            .replace("{g}", fill.group);
        if base.contains("{d}") {
            for w in fill.windows {
                out.push(Made {
                    expression: base.replace("{d}", &w.to_string()),
                    window: Some(*w),
                    how: rule.how,
                });
            }
        } else {
            out.push(Made {
                expression: base,
                window: None,
                how: rule.how,
            });
        }
    }
    if out.is_empty() {
        if needs_size && needs_seen.is_empty() {
            return Err("needs a size series, and none may be used here".into());
        }
        return Err(match needs_seen.first() {
            Some(Needs::Vector) => "takes a vector field".into(),
            Some(Needs::Positive) => "needs values above zero (a price, a size, a count)".into(),
            Some(Needs::Change) => "needs a change or a return".into(),
            _ => "takes data, not a vector field (reduce it first)".into(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every regular operator in the reference catalog has a rule, and every form compiles against
    /// the catalog built from the reference's own definitions.
    #[test]
    fn every_regular_operator_has_forms_that_compile() {
        let mut catalog = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<pw_fx::catalog::Scope> = o
                .scopes
                .iter()
                .filter_map(|s| pw_fx::catalog::Scope::from_brain(s))
                .collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            catalog.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        let missing: Vec<&str> = crate::opref::regular()
            .map(|o| o.name.as_str())
            .filter(|n| rule(n).is_none())
            .collect();
        assert!(missing.is_empty(), "no rule for {missing:?}");
        let mut failed = Vec::new();
        for r in RULES {
            for (form, needs) in r.forms {
                let x = if *needs == Needs::Vector {
                    "nws_vec"
                } else {
                    "close"
                };
                let e = form
                    .replace("{x}", x)
                    .replace("{d}", "21")
                    .replace("{g}", "subindustry")
                    .replace("{y}", "volume")
                    .replace("{z}", "returns")
                    .replace("{vol}", "volume")
                    .replace("{size}", "cap");
                let rep = pw_fx::check(&e, &catalog, &pw_fx::CheckOptions::default());
                if !rep.is_simulatable() {
                    failed.push(format!(
                        "{}: {e}: {}",
                        r.name,
                        rep.diagnostics
                            .iter()
                            .filter(|d| d.severity == pw_fx::Severity::Error)
                            .map(|d| d.message.clone())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ));
                }
            }
        }
        assert!(
            failed.is_empty(),
            "{} form(s) do not compile:\n{}",
            failed.len(),
            failed.join("\n")
        );
    }

    /// No form wraps the input in a rank or scales it ("rank(x) * 10"): an operator runs on its
    /// own. Only `rank` itself and `bucket` (which takes a rank by definition) write one.
    #[test]
    fn operators_run_on_their_own() {
        for r in RULES {
            for (form, _) in r.forms {
                if matches!(r.name, "rank" | "bucket" | "group_cartesian_product") {
                    continue;
                }
                assert!(!form.contains("rank({x})"), "{}: {form}", r.name);
                assert!(
                    !form.contains("* 10") && !form.contains("* 5"),
                    "{}: {form}",
                    r.name
                );
            }
        }
    }

    #[test]
    fn forms_follow_what_the_input_is() {
        let fill = |kind| Fill {
            x: "close",
            kind,
            windows: &[21, 63],
            group: "industry",
            y: "volume",
            z: "returns",
            vol: "volume",
            size: "cap",
        };
        let log = rule("log").unwrap();
        let pos = expand(log, &fill(InputKind::Positive)).unwrap();
        assert_eq!(pos[0].expression, "log(close)");
        assert!(
            expand(log, &fill(InputKind::Other))
                .unwrap_err()
                .contains("above zero")
        );
        // Each operator on its own: no rank around it.
        assert_eq!(
            expand(rule("ceiling").unwrap(), &fill(InputKind::Other)).unwrap()[0].expression,
            "ceiling(close)"
        );
        assert!(
            expand(rule("log_diff").unwrap(), &fill(InputKind::Other))
                .unwrap_err()
                .contains("above zero")
        );
        let corr = expand(rule("ts_corr").unwrap(), &fill(InputKind::Positive)).unwrap();
        assert_eq!(corr.len(), 4, "two forms × two windows");
        assert!(corr[0].expression == "ts_corr(close, volume, 21)");
        assert!(
            expand(rule("vec_sum").unwrap(), &fill(InputKind::Other))
                .unwrap_err()
                .contains("vector")
        );
        assert_eq!(partners(InputKind::Volume).0, "close");
        let wrapped = Fill {
            x: "rank(a) + rank(b)",
            ..fill(InputKind::Other)
        };
        let gt = expand(rule("greater").unwrap(), &wrapped).unwrap();
        assert_eq!(
            gt[0].expression,
            "(rank(a) + rank(b)) * ((rank(a) + rank(b)) > ts_mean((rank(a) + rank(b)), 21))"
        );
        assert_eq!(operand("ts_mean(close, 5)"), "ts_mean(close, 5)");
        assert_eq!(
            calls("divide({x}, ts_std_dev({x}, {d}))"),
            ["divide", "ts_std_dev"]
        );
        let usable = vec!["divide".to_string()];
        assert!(!fits_account("divide({x}, ts_std_dev({x}, {d}))", &usable));
        assert!(fits_account("divide({x}, 2)", &usable));
    }
}
