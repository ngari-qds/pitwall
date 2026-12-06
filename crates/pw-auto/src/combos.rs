//! SuperAlpha combos as small programs: series from `generate_stats` (returns, P&L, hold and trade
//! P&L, the book's counts and values…) through a measure over time, made positive, divided by a
//! risk spread, and two or three such ingredients joined (a product, an average, one tilting
//! another). A short combo is one ingredient on its own, or one of the forms BRAIN's documentation
//! recommends (inverse volatility, downside risk, diversification, information-ratio and skew
//! tilts, drawdown).
//!
//! Every weight stays positive (a negative weight flips an alpha) and turnover is never used.
//! Operators your combos use least are drawn first, so combos spread over BRAIN's operators; a combo
//! whose skeleton (its operators and series, any numbers) was written before is not written again;
//! and every call is checked against the account's operator definitions before a simulation.

use std::collections::{HashMap, HashSet};

use crate::rng::Rng;

/// Windows, in days: long, so weights change slowly (fast weights add turnover).
const WINDOWS: &[u32] = &[63, 126, 189, 252, 378, 504];

/// Series that swing above and below zero.
const SIGNED: &[&str] = &[
    "s.returns",
    "s.pnl",
    "s.hold_pnl",
    "s.trade_pnl",
    "s.hold_pnl - s.trade_pnl",
];
/// Series of the book's shape (never below zero), where less is better: trading against holding,
/// the short side against the long.
const BOOK: &[&str] = &[
    "s.trade_value / (s.hold_value + 1)",
    "s.short_value / (s.long_value + 1)",
    "abs(s.trade_pnl)",
];
/// Returns-like series a risk is measured on.
const RISK_SERIES: &[&str] = &["s.returns", "s.pnl"];

/// One series over time → a signal (any sign).
const MEASURES: &[&str] = &[
    "ts_mean",
    "ts_ir",
    "ts_sum",
    "ts_rank",
    "ts_zscore",
    "ts_skewness",
    "ts_median",
    "ts_av_diff",
    "ts_decay_linear",
    "ts_quantile",
    "ts_scale",
];
/// A signal → a positive weight (higher signal, higher weight).
const POSITIVE: &[(&str, &str)] = &[
    ("sigmoid", "sigmoid({m})"),
    ("tanh", "(1 + tanh({m}))"),
    ("rank", "rank({m})"),
    ("arc_tan", "(2 + arc_tan({m}))"),
    ("exp", "exp(rank({m}))"),
    ("sqrt", "sqrt(rank({m}))"),
];
/// A spread (≥ 0) → a positive weight, lower when it is bigger.
const SHRINK: &[(&str, &str)] = &[
    ("divide", "1 / (1 + {m})"),
    ("inverse", "inverse({m} + 0.0001)"),
    ("sqrt", "1 / sqrt({m} + 0.0001)"),
    ("log", "1 / log(2 + {m})"),
];
/// Spreads (≥ 0) of a series over time.
const SPREADS: &[(&str, &str)] = &[
    ("ts_std_dev", "ts_std_dev({x}, {w})"),
    ("abs", "ts_mean(abs({x}), {w})"),
    ("ts_max", "ts_max(abs({x}), {w})"),
];

/// How often each operator appears in combos written before.
pub fn usage<'a>(combos: impl IntoIterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut out: HashMap<String, usize> = HashMap::new();
    for c in combos {
        for op in crate::dossier::operators_used(c) {
            *out.entry(op).or_default() += 1;
        }
    }
    out
}

/// A combo's skeleton: its operators and series with every number taken out, so two combos that
/// differ only in their windows are the same idea.
pub fn skeleton(expr: &str) -> String {
    let mut out = String::new();
    let mut in_number = false;
    for c in expr.chars() {
        let digit = c.is_ascii_digit() || (in_number && c == '.');
        let starts = c.is_ascii_digit()
            && !out
                .chars()
                .last()
                .is_some_and(|p| p.is_ascii_alphanumeric() || p == '_');
        if digit && (in_number || starts) {
            if !in_number {
                out.push('#');
            }
            in_number = true;
            continue;
        }
        in_number = false;
        if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}

/// Picks among `items` with weights `1 / (1 + uses)²` of their operator, so the least used come
/// first more often, never only them.
fn least<'a, T>(
    rng: &mut Rng,
    items: &'a [T],
    name: impl Fn(&T) -> &str,
    usage: &HashMap<String, usize>,
    has: &dyn Fn(&str) -> bool,
) -> Option<&'a T> {
    // Blacklisted operators (ts_decay_linear) are never drawn into a combo, whatever the account lists.
    let usable: Vec<&T> = items
        .iter()
        .filter(|i| has(name(i)) && !crate::opref::blacklisted(name(i)))
        .collect();
    if usable.is_empty() {
        return None;
    }
    let weights: Vec<f64> = usable
        .iter()
        .map(|i| 1.0 / (1.0 + usage.get(name(i)).copied().unwrap_or(0) as f64).powi(2))
        .collect();
    let total: f64 = weights.iter().sum();
    let mut r = rng.uniform() * total;
    for (i, w) in usable.iter().zip(&weights) {
        r -= w;
        if r <= 0.0 {
            return Some(i);
        }
    }
    usable.last().copied()
}

fn window(rng: &mut Rng) -> u32 {
    WINDOWS[rng.below(WINDOWS.len())]
}

fn fill(template: &str, m: &str) -> String {
    template.replace("{m}", m)
}

/// A risk ingredient: a spread of returns, shrunk to a weight.
fn risk(rng: &mut Rng, usage: &HashMap<String, usize>, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let x = RISK_SERIES[rng.below(RISK_SERIES.len())];
    let (_, spread) = least(rng, SPREADS, |s| s.0, usage, has)?;
    let (_, shrink) = least(rng, SHRINK, |s| s.0, usage, &|n| n == "divide" || has(n))?;
    let w = window(rng);
    Some(fill(
        shrink,
        &spread.replace("{x}", x).replace("{w}", &w.to_string()),
    ))
}

/// A tilt ingredient: a signed series through a measure, made positive.
fn tilt(rng: &mut Rng, usage: &HashMap<String, usize>, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let x = SIGNED[rng.below(SIGNED.len())];
    let measure = least(rng, MEASURES, |m| m, usage, has)?;
    let (_, pos) = least(rng, POSITIVE, |p| p.0, usage, has)?;
    let w = window(rng);
    Some(fill(pos, &format!("{measure}({x}, {w})")))
}

/// A book ingredient: less trading against holding (or a lighter short side) weighs more.
fn book(rng: &mut Rng, usage: &HashMap<String, usize>, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let x = BOOK[rng.below(BOOK.len())];
    let (_, shrink) = least(rng, SHRINK, |s| s.0, usage, &|n| n == "divide" || has(n))?;
    let w = window(rng);
    if !has("ts_mean") {
        return None;
    }
    Some(fill(shrink, &format!("ts_mean({x}, {w})")))
}

/// A diversification ingredient: less alike the other selected alphas weighs more.
///
/// `self_corr(x, K)` is the alphas' N×N inner-correlation matrix, whose diagonal is each alpha's
/// correlation with itself (1.0). A reducer must drop that diagonal first, or `reduce_max` is
/// always 1 (so `1 - reduce_max` is a dead 0) and `reduce_avg` is biased toward 1 — both describe
/// the alpha as maximally crowded. `if_else(c == 1.0, nan, c)` removes the diagonal and the reduce
/// operators then ignore the nan, so the weight reflects only the peer correlations. if_else is
/// required for either reducer; without it there is no correct self_corr diversification here (the
/// peer and risk ingredients still spread the combo).
fn diversify(rng: &mut Rng, has: &dyn Fn(&str) -> bool) -> Option<String> {
    if !has("if_else") {
        return None;
    }
    let w = window(rng);
    let peers = format!("if_else(self_corr(s.returns, {w}) == 1.0, nan, self_corr(s.returns, {w}))");
    if rng.below(2) == 0 && has("reduce_max") {
        Some(format!("max(1 - reduce_max({peers}), 0)"))
    } else if has("reduce_avg") {
        Some(format!("max(1 - reduce_avg({peers}), 0)"))
    } else {
        None
    }
}

/// Peer-relative reducers a combo may centre an alpha against the others with (least used first).
const PEER_REDUCERS: &[&str] = &["reduce_avg", "reduce_sum"];

/// A peer ingredient: an alpha that stands out from the others on a reduce-op measure weighs more.
/// Built from reduce_* operators (never a group operator), so it adds a different, cross-alpha
/// mechanism to the combo and spreads generation over more reduce operators.
fn peer(rng: &mut Rng, usage: &HashMap<String, usize>, has: &dyn Fn(&str) -> bool) -> Option<String> {
    let x = SIGNED[rng.below(SIGNED.len())];
    let w = window(rng);
    let reducer = least(rng, PEER_REDUCERS, |r| r, usage, has)?;
    Some(match *reducer {
        // Its share of the peers' total upside: a bigger slice weighs more.
        "reduce_sum" => format!("max(ts_ir({x}, {w}), 0) / (reduce_sum(max(ts_ir({x}, {w}), 0)) + 0.0001)"),
        // How far above the peer average it stands on the same signal.
        _ => format!("max(ts_ir({x}, {w}) - reduce_avg(ts_ir({x}, {w})), 0)"),
    })
}

/// The forms BRAIN's SuperAlpha documentation recommends, written in one line.
fn classic(rng: &mut Rng) -> (String, &'static str) {
    let w = window(rng);
    let w2 = window(rng);
    let head = "s = generate_stats(alpha); r = s.returns; ";
    match rng.below(8) {
        0 => (format!("{head}1 / (ts_std_dev(r, {w}) + 0.0001)"), "invvol"),
        1 => (
            format!("{head}1 / (ts_std_dev(min(r, 0), {w}) + 0.0001)"),
            "downside",
        ),
        2 => (
            format!(
                "{head}c = self_corr(r, {w}); ic = if_else(c == 1.0, nan, c); max(1 - reduce_max(ic), 0) / (ts_std_dev(r, {w2}) + 0.0001)"
            ),
            "diversify",
        ),
        3 => (
            // Strip the self_corr diagonal (each alpha's 1.0 self-correlation) before reduce_avg,
            // so the weight follows the average *peer* correlation, not a 1.0-biased mean.
            format!(
                "{head}c = self_corr(r, {w}); ic = if_else(c == 1.0, nan, c); max(1 - reduce_avg(ic), 0) / (ts_std_dev(r, {w2}) + 0.0001)"
            ),
            "diversify",
        ),
        4 => (
            format!("{head}sigmoid(ts_ir(r, {w})) / (ts_std_dev(r, {w2}) + 0.0001)"),
            "irtilt",
        ),
        5 => (
            format!("{head}sigmoid(ts_skewness(r, {w})) / (ts_std_dev(r, {w}) + 0.0001)"),
            "skew",
        ),
        6 => (
            format!("{head}rank(ts_ir(r, {w})) / (ts_std_dev(r, {w2}) + 0.0001)"),
            "rankir",
        ),
        _ => (
            format!("{head}1 / ((1 + abs(ts_mean(s.drawdown, {w}))) * (ts_std_dev(r, {w2}) + 0.0001))"),
            "drawdown",
        ),
    }
}

/// A new combo and its kind (`classic:invvol`, `mix:tilt+risk`…). `usage` counts the operators of
/// combos written before; `has` says whether the account lists an operator.
pub fn combo(
    rng: &mut Rng,
    usage: &HashMap<String, usize>,
    has: &dyn Fn(&str) -> bool,
) -> Option<(String, String)> {
    // A third are the documented forms; the rest are programs of ingredients.
    if rng.below(3) == 0 {
        let (c, k) = classic(rng);
        return Some((c, format!("classic:{k}")));
    }
    let n = 1 + rng.below(3); // one, two or three ingredients
    let mut kinds: Vec<&'static str> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    let menu: [&'static str; 5] = ["tilt", "risk", "book", "diversify", "peer"];
    let mut tries = 0;
    while parts.len() < n && tries < 20 {
        tries += 1;
        let k = menu[rng.below(menu.len())];
        if kinds.contains(&k) {
            continue;
        }
        let made = match k {
            "tilt" => tilt(rng, usage, has),
            "risk" => risk(rng, usage, has),
            "book" => book(rng, usage, has),
            "peer" => peer(rng, usage, has),
            _ => diversify(rng, has),
        };
        if let Some(p) = made {
            kinds.push(k);
            parts.push(p);
        }
    }
    if parts.is_empty() {
        return None;
    }
    // A single tilt is scaled by risk, so a weight never just follows recent luck.
    if parts.len() == 1 && kinds[0] == "tilt" {
        let w = window(rng);
        let text = format!(
            "s = generate_stats(alpha); {} / (ts_std_dev(s.returns, {w}) + 0.0001)",
            parts[0]
        );
        return Some((text, "mix:tilt/risk".into()));
    }
    let names = ["a", "b", "c"];
    let mut text = String::from("s = generate_stats(alpha); ");
    for (name, p) in names.iter().zip(&parts) {
        text.push_str(&format!("{name} = {p}; "));
    }
    let vars: Vec<&str> = names.iter().take(parts.len()).copied().collect();
    let join = match (vars.len(), rng.below(3)) {
        (1, _) => vars[0].to_string(),
        (_, 0) => vars.join(" * "),
        (2, 1) => format!("({} + {}) / 2", vars[0], vars[1]),
        (2, _) => format!("{} * (1 + {})", vars[0], vars[1]),
        (_, 1) => format!("({}) / {}", vars.join(" + "), vars.len()),
        _ => format!("{} * (1 + {} * {})", vars[0], vars[1], vars[2]),
    };
    text.push_str(&join);
    Some((text, format!("mix:{}", kinds.join("+"))))
}

/// New combos not written before (by skeleton), at most `want`, each compiling as a combo with the
/// account's operators when `check` is given.
pub fn fresh(
    rng: &mut Rng,
    want: usize,
    used: &[String],
    has: &dyn Fn(&str) -> bool,
    check: &dyn Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let mut usage = usage(used.iter().map(String::as_str));
    let mut seen: HashSet<String> = used.iter().map(|c| skeleton(c)).collect();
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < want && tries < want * 60 {
        tries += 1;
        let Some((c, kind)) = combo(rng, &usage, has) else {
            continue;
        };
        if c.contains("turnover") || !seen.insert(skeleton(&c)) || !check(&c) {
            continue;
        }
        for op in crate::dossier::operators_used(&c) {
            *usage.entry(op).or_default() += 4;
        }
        out.push((c, kind));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeletons_ignore_numbers_but_keep_names() {
        assert_eq!(
            skeleton("ts_mean(s.returns, 63) + 0.0001"),
            skeleton("ts_mean(s.returns, 252) + 0.5")
        );
        assert_ne!(
            skeleton("ts_mean(s.returns, 63)"),
            skeleton("ts_ir(s.returns, 63)")
        );
        assert_eq!(skeleton("ts_rank2(x, 5)"), "ts_rank2(x,#)");
    }

    #[test]
    fn combos_are_positive_programs_that_compile_and_spread_over_operators() {
        let mut rng = Rng::for_wave(3, 1, "combos");
        let check = |c: &str| {
            pw_fx::check(
                c,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope: pw_fx::Scope::Combo,
                    ..pw_fx::CheckOptions::default()
                },
            )
            .is_simulatable()
        };
        let got = fresh(&mut rng, 24, &[], &|_| true, &check);
        assert_eq!(got.len(), 24);
        let skeletons: HashSet<String> = got.iter().map(|(c, _)| skeleton(c)).collect();
        assert_eq!(skeletons.len(), got.len(), "no two alike");
        assert!(
            got.iter()
                .all(|(c, _)| c.starts_with("s = generate_stats(alpha); ") && !c.contains("turnover"))
        );
        assert!(
            got.iter().any(|(_, k)| k.starts_with("mix:"))
                && got.iter().any(|(_, k)| k.starts_with("classic:"))
        );
        // Operators spread: more than the documented forms' handful.
        let ops: HashSet<String> = got
            .iter()
            .flat_map(|(c, _)| crate::dossier::operators_used(c))
            .collect();
        assert!(ops.len() >= 10, "{ops:?}");
        // Combos draw on cross-alpha reduce operators and never on group operators (a combo has no
        // group dimension), so they stay diverse through reduce ops, as asked.
        assert!(
            ops.iter().any(|o| o.starts_with("reduce_")),
            "a reduce op is used: {ops:?}"
        );
        assert!(
            got.iter().all(|(c, _)| !c.contains("group_")),
            "no group operators in combos"
        );
        // An account without an operator never gets it.
        let no_tanh = fresh(
            &mut Rng::for_wave(3, 2, "combos"),
            12,
            &[],
            &|n| n != "tanh",
            &check,
        );
        assert!(no_tanh.iter().all(|(c, _)| !c.contains("tanh(")));
    }
}
