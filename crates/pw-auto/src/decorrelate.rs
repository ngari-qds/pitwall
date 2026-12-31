//! Lowering an alpha's correlation by changing how its signal is distributed, not what it says:
//! the same idea read against its own history instead of across stocks, smoothed, made relative
//! within groups, given another shape across stocks, with a common factor taken out, traded only
//! on active days, or over another horizon. The rewrites use the operators the account lists, by
//! what each does (time-series, group, cross-sectional, element-wise, neutralizing), so every
//! account gets its own; each is checked in the alpha's scope and written with its keyword
//! parameters. You choose which to simulate, and once their daily PnL is in, each is compared with
//! the original and with your live alphas.

use std::collections::{BTreeSet, HashMap, HashSet};

use pw_brain::Settings;
use pw_fx::{Catalog, CheckOptions};
use pw_store::Store;
use pw_store::integrity::CorrelationScope;
use serde::{Deserialize, Serialize};

/// The label every decorrelation variant is queued under: `decorrelate · <alpha id>`.
pub fn label_for(alpha_id: &str) -> String {
    format!("decorrelate · {alpha_id}")
}

/// What an alpha is reworked for: a lower correlation (the default), a lower turnover, or a
/// drawdown below its returns. Each goal writes its own variants and files them under its own
/// label, so the comparisons stay apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Goal {
    #[default]
    Correlation,
    Turnover,
    Drawdown,
}

impl Goal {
    pub fn parse(s: &str) -> Option<Goal> {
        match s.trim().to_ascii_lowercase().as_str() {
            "correlation" | "decorrelate" => Some(Goal::Correlation),
            "turnover" => Some(Goal::Turnover),
            "drawdown" => Some(Goal::Drawdown),
            _ => None,
        }
    }
}

/// The label a goal's variants are queued under (`turnover · <alpha id>`).
pub fn label_for_goal(alpha_id: &str, goal: Goal) -> String {
    match goal {
        Goal::Correlation => label_for(alpha_id),
        Goal::Turnover => format!("turnover · {alpha_id}"),
        Goal::Drawdown => format!("drawdown · {alpha_id}"),
    }
}

/// Operators that make an alpha trade less, by kind: smoothed over days, held until it moves
/// enough, or decayed to a target turnover.
pub const TURNOVER_CUTTERS: &[(&str, &str)] = &[
    ("ts_decay_linear", "smooth"),
    ("ts_mean", "smooth"),
    ("ts_decay_exp_window", "smooth"),
    ("ts_weighted_decay", "smooth"),
    ("ts_median", "smooth"),
    ("hump", "hold"),
    ("hump_decay", "hold"),
    ("jump_decay", "hold"),
    ("ts_target_tvr_decay", "target"),
    ("ts_target_tvr_hump", "target"),
];

/// Operators that cut a drawdown, by kind: extremes clipped and weights capped, values bounded
/// across stocks, or the signal smoothed so a bad day weighs less.
pub const DRAWDOWN_CUTTERS: &[(&str, &str)] = &[
    ("winsorize", "clip"),
    ("truncate", "clip"),
    ("rank", "bound"),
    ("tanh", "bound"),
    ("sigmoid", "bound"),
    ("ts_decay_linear", "smooth"),
    ("ts_mean", "smooth"),
    ("hump", "smooth"),
];

/// Lookbacks a goal's wraps try: a week, two, a month.
const GOAL_WINDOWS: [u32; 3] = [5, 10, 20];

/// The alpha wrapped by each of `ops` (one input, or one input and a lookback), in its rule's
/// forms; its last statement is what is wrapped, and nothing already wrapped by the same operator
/// is wrapped again.
fn goal_wraps(
    expression: &str,
    catalog: &dyn Catalog,
    ops: &[(&str, &'static str)],
    goal: Goal,
) -> Vec<Rewrite> {
    use crate::oprules::Needs;
    let knows = catalog.knows_operators();
    let names: Vec<String> = catalog
        .operator_names()
        .into_iter()
        .filter(|n| catalog.withheld(n).is_none())
        .collect();
    let mut out = Vec::new();
    for (name, kind) in ops {
        if crate::opref::blacklisted(name) {
            continue;
        }
        if knows && !names.iter().any(|n| n == name) {
            continue;
        }
        let Some(rule) = crate::oprules::rule(name) else {
            continue;
        };
        for (form, needs) in rule.forms {
            let one_input = ["{y}", "{z}", "{vol}", "{size}", "{g}"]
                .iter()
                .all(|p| !form.contains(p));
            if !one_input || *needs != Needs::Any || (knows && !crate::oprules::fits_account(form, &names)) {
                continue;
            }
            let windows: Vec<Option<u32>> = if form.contains("{d}") {
                GOAL_WINDOWS.iter().copied().map(Some).collect()
            } else {
                vec![None]
            };
            for w in windows {
                let Some(text) = crate::judge::with_last(expression, |last| {
                    (!crate::judge::outer_call(last).is_some_and(|(n, _)| n == *name)).then(|| {
                        let x = crate::oprules::operand(last);
                        let f = form.replace("{x}", &x);
                        match w {
                            Some(d) => f.replace("{d}", &d.to_string()),
                            None => f,
                        }
                    })
                }) else {
                    continue;
                };
                let over = w.map(|d| format!(" over {d} days")).unwrap_or_default();
                let why = match goal {
                    Goal::Turnover => {
                        "the same signal, traded less: positions change only as fast as the wrap lets them"
                    }
                    _ => {
                        "the same signal, with its worst days weighing less: losses are cut before they compound"
                    }
                };
                out.push((
                    text,
                    *kind,
                    format!("wrapped in {}: {}{over}", rule.name, rule.how),
                    why.to_string(),
                ));
            }
        }
    }
    out
}

/// The settings a goal tries on the alpha as it is: a longer decay to cut turnover; a lower
/// truncation and a finer neutralization to cut a drawdown.
fn goal_settings(settings: &Settings, goal: Goal, offered: &[String]) -> Vec<(Settings, String, String)> {
    let mut out = Vec::new();
    match goal {
        // Another neutralization: the same code bets against other peers.
        Goal::Correlation => {
            for n in offered
                .iter()
                .filter(|n| {
                    !n.eq_ignore_ascii_case(&settings.neutralization) && !n.eq_ignore_ascii_case("NONE")
                })
                .take(3)
            {
                let mut s = settings.clone();
                s.neutralization = n.clone();
                out.push((
                    s,
                    format!("neutralization {} → {n}", settings.neutralization),
                    "the same code against other peers: what moves with the market, sector or industry is taken out differently".into(),
                ));
            }
        }
        Goal::Turnover => {
            for decay in [settings.decay.max(1) * 2, settings.decay + 10] {
                if decay > settings.decay
                    && decay <= 512
                    && !out
                        .iter()
                        .any(|(s, ..): &(Settings, String, String)| s.decay == decay)
                {
                    let mut s = settings.clone();
                    s.decay = decay;
                    out.push((
                        s,
                        format!("decay {} → {decay}", settings.decay),
                        "BRAIN averages the positions over more days, so they change less from day to day"
                            .into(),
                    ));
                }
            }
        }
        Goal::Drawdown => {
            let lower = ((settings.truncation / 2.0) * 1000.0).round() / 1000.0;
            if settings.truncation > 0.0 && lower >= 0.01 {
                let mut s = settings.clone();
                s.truncation = lower;
                out.push((
                    s,
                    format!("truncation {} → {lower}", settings.truncation),
                    "no stock weighs as much, so one stock's bad day costs less".into(),
                ));
            }
            if let Some(n) = crate::judge::next_neutralization(&settings.neutralization, offered) {
                let mut s = settings.clone();
                s.neutralization = n.clone();
                out.push((
                    s,
                    format!("neutralization {} → {n}", settings.neutralization),
                    "bets within finer groups, so a move of a whole sector or industry costs less".into(),
                ));
            }
        }
    }
    out
}

/// One rewrite of the alpha.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub expression: String,
    /// What kind of change it is (`history`, `smooth`, `group`, `shape`, `factor`, `condition`,
    /// `horizon`).
    pub kind: String,
    /// What changed, in a few words.
    pub change: String,
    /// Why it should correlate less with the original (or trade less, or lose less).
    pub why: String,
    /// Settings of its own, for a variant that changes the settings rather than the code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    /// How it was made: `rewrite` (the signal distributed differently), `wrap` (inside another
    /// operator), `settings` (the alpha as it is, other settings) or `genetic` (its operators
    /// replaced).
    pub method: String,
}

/// An alpha to work on, with what identifies it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Original {
    pub alpha_id: String,
    pub expression: String,
    pub settings: Option<Settings>,
    pub status: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    #[serde(default)]
    pub returns: Option<f64>,
    #[serde(default)]
    pub drawdown: Option<f64>,
    /// Its strongest correlation with a live alpha, by local daily PnL, when known.
    pub max_live_rho: Option<f64>,
    pub max_live_with: Option<String>,
}

/// The original and its variants.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub original: Original,
    pub variants: Vec<Variant>,
    /// Its operator calls and the data it reads: what genetic engineering replaces, and the only
    /// data any variant may read.
    pub anatomy: crate::genetic::Anatomy,
    pub replacement_kinds: Vec<pw_fx::FieldKind>,
    /// The field the rewrites pair the alpha with (its own, chosen or the one it reads most).
    pub field: Option<String>,
}

/// The final expression's text and what comes before it (assignments).
fn split_final(source: &str) -> Option<(String, String)> {
    let parsed = pw_fx::parse(source);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return None;
    }
    let last = parsed.program.stmts.last()?;
    if !matches!(last.kind, pw_fx::ast::StmtKind::Expr(_)) {
        return None;
    }
    let (start, end) = (last.span.start.min(source.len()), last.span.end.min(source.len()));
    Some((
        source[..start].to_string(),
        source[start..end].trim().trim_end_matches(';').trim().to_string(),
    ))
}

/// One rewrite before checking: the text, its kind, what changed and why it should correlate less.
type Rewrite = (String, &'static str, String, String);

/// Rewrites of one kind kept at most (the account's operators are shuffled per alpha, so other
/// alphas get other operators).
const PER_KIND: usize = 6;

/// The first sentence of the account's description of an operator, if its catalog gives one.
fn about(descriptions: &HashMap<String, String>, op: &str) -> Option<String> {
    let d = descriptions.get(op)?.trim();
    let first = d
        .split_inclusive(". ")
        .next()
        .unwrap_or(d)
        .trim()
        .trim_end_matches('.');
    (!first.is_empty()).then(|| first.to_string())
}

/// `ops` in an order of their own for this alpha: every alpha gets a different handful.
fn shuffled(ops: &[String], seed: u64) -> Vec<String> {
    let mut ops = ops.to_vec();
    let mut rng = crate::rng::Rng::new(seed);
    for i in (1..ops.len()).rev() {
        ops.swap(i, rng.below(i + 1));
    }
    ops
}

/// The first of `ops` whose name holds one of `words`, else the first.
fn preferring<'a>(ops: &'a [String], words: &[&str]) -> Option<&'a str> {
    words
        .iter()
        .find_map(|w| ops.iter().find(|o| o.contains(w)))
        .or_else(|| ops.first())
        .map(String::as_str)
}

/// The rewrites of `expression`, before checking, from the operators the account lists, by what
/// each does: read against its own history or smoothed (time-series operators), made relative
/// within groups (group operators), given another shape across stocks (cross-sectional and
/// element-wise ones), with a common factor taken out (neutralizing pairs), traded only on active
/// days, or over another horizon. Nothing is written with an operator the account does not list.
fn rewrites(
    expression: &str,
    catalog: &dyn Catalog,
    descriptions: &HashMap<String, String>,
    own: Option<&str>,
) -> Vec<Rewrite> {
    use crate::grammar::Role;
    let Some((head, f)) = split_final(expression) else {
        return Vec::new();
    };
    if !catalog.knows_operators() {
        return Vec::new();
    }
    let mut listed = pw_fx::MemoryCatalog::default();
    for name in catalog.operator_names() {
        if crate::opref::blacklisted(&name) {
            continue;
        }
        if let Some(o) = catalog.operator(&name) {
            listed.add_operator(o);
        }
    }
    let vocab = crate::grammar::Vocabulary::from_catalog(&listed, &[]);
    let seed = pw_fx::canonical(&f).map_or(0, |c| {
        c.hash
            .bytes()
            .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)))
    });
    let mut out: Vec<Rewrite> = Vec::new();
    let operand = crate::oprules::operand(&f);
    for (method, expression, change) in [
        (
            "relative change",
            format!("{operand} / ts_delay({operand}, 21) - 1"),
            "ts_delay",
        ),
        (
            "deviation from mean",
            format!("{operand} - ts_mean({operand}, 21)"),
            "ts_mean",
        ),
        (
            "relative to mean",
            format!("{operand} / ts_mean({operand}, 63) - 1"),
            "ts_mean",
        ),
        (
            "deviation from median",
            format!("{operand} - ts_median({operand}, 63)"),
            "ts_median",
        ),
        (
            "short versus long mean",
            format!("ts_mean({operand}, 10) - ts_mean({operand}, 63)"),
            "ts_mean",
        ),
        (
            "local downside deviation",
            format!("{operand} / ts_std_dev(min({operand}, 0), 63)"),
            "ts_std_dev",
        ),
        (
            "volatility change",
            format!("ts_std_dev({operand}, 10) - ts_std_dev({operand}, 63)"),
            "ts_std_dev",
        ),
        (
            "change over volatility",
            format!("ts_delta({operand}, 21) / ts_std_dev({operand}, 63)"),
            "ts_std_dev",
        ),
        (
            "bounded change",
            format!("ts_delta({operand}, 21) / (1 + abs(ts_delta({operand}, 21)))"),
            "ts_delta",
        ),
        (
            "scale-free change",
            crate::grammar::relative_gap(&operand, &format!("ts_delay({operand}, 21)")),
            "ts_delay",
        ),
        (
            "difference acceleration",
            format!("ts_delta(ts_delta({operand}, 10), 10)"),
            "ts_delta",
        ),
        (
            "absolute activity surprise",
            format!("abs({operand}) - ts_mean(abs({operand}), 21)"),
            "ts_mean",
        ),
        (
            "volatility compression",
            format!("ts_std_dev({operand}, 10) / (ts_std_dev({operand}, 63) + 0.0001) - 1"),
            "ts_std_dev",
        ),
        (
            "median-normalized deviation",
            format!("({operand} - ts_median({operand}, 63)) / (abs(ts_median({operand}, 63)) + 0.0001)"),
            "ts_median",
        ),
        (
            "historical innovation",
            format!("({operand} - ts_mean({operand}, 63)) / (ts_std_dev({operand}, 63) + 0.0001)"),
            "ts_std_dev",
        ),
        (
            "surprise versus prior history",
            crate::grammar::lagged_innovation(&operand, "63"),
            "ts_delay",
        ),
        (
            "relative persistence",
            crate::grammar::relative_gap(&format!("ts_mean({operand}, 10)"), &format!("ts_mean({operand}, 63)")),
            "ts_mean",
        ),
        (
            "change versus prior dispersion",
            format!("ts_delta({operand}, 10) / (ts_delay(ts_std_dev({operand}, 63), 1) + 0.0001)"),
            "ts_std_dev",
        ),
    ] {
        if crate::features::is_locked("advanced-alpha")
            && matches!(method, "bounded change" | "scale-free change" | "historical innovation")
        {
            continue;
        }
        if listed.operators.contains_key(change) {
            out.push((
                format!("{head}{expression}"),
                "arithmetic",
                method.into(),
                "Compare the signal with its own history to change the exposures that drive it".into(),
            ));
        }
    }
    let mut add = |text: String, kind: &'static str, change: String, why: String| {
        out.push((format!("{head}{text}"), kind, change, why));
    };
    let say = |op: &str, fallback: &str| {
        about(descriptions, op).map_or_else(|| fallback.to_string(), |d| format!("{d}: {fallback}"))
    };
    // The outer cross-sectional operator, if the final expression is one (`rank(inner)`).
    let outer = vocab.ops(Role::Cs).iter().find_map(|op| {
        f.strip_prefix(&format!("{op}("))
            .and_then(|r| r.strip_suffix(')'))
            .filter(|inner| pw_fx::parse(inner).diagnostics.is_empty() && !inner.contains('='))
            .map(|inner| (op.clone(), inner.to_string()))
    });
    let windows = crate::crew::window_literals(&f);
    let w = windows.first().copied().unwrap_or(21);

    // Against its own history, or smoothed: the account's time-series operators.
    let ts = shuffled(vocab.ops(Role::Ts), seed);
    let (smooth, history): (Vec<&String>, Vec<&String>) = ts.iter().partition(|o| {
        crate::grammar::SMOOTHERS.contains(&o.as_str()) || o.contains("decay") || o.contains("mean")
    });
    for op in history.iter().take(PER_KIND) {
        let d = (w * 3).clamp(21, 252);
        add(
            format!("{op}({f}, {d})"),
            "history",
            format!("{op} over {d} days"),
            say(
                op,
                "it reads each stock against its own past instead of against other stocks today, so it holds different names on different days",
            ),
        );
    }
    for op in smooth.iter().take(PER_KIND.min(3)) {
        add(
            format!("{op}({f}, 10)"),
            "smooth",
            format!("{op} over 10 days"),
            say(
                op,
                "a slower version trades the signal's trend, not each day's value: lower turnover and other days' PnL",
            ),
        );
    }
    // Within groups: the account's group operators, each with a group it has.
    let groups: Vec<&str> = ["subindustry", "industry", "sector", "market"]
        .into_iter()
        .filter(|g| catalog.field(g).is_some())
        .collect();
    if !groups.is_empty() {
        if vocab.lists("group_neutralize") {
            for g in groups.iter().take(2) {
                add(
                    format!("0.5 * ({f}) + 0.5 * group_neutralize(({f}), {g})"),
                    "group",
                    format!("Partial {g} neutralization"),
                    "Take out half the peer mean and compare it with the unchanged signal and fully neutralized control.".into(),
                );
            }
        }
        for (i, op) in shuffled(vocab.ops(Role::Group), seed)
            .iter()
            .take(PER_KIND)
            .enumerate()
        {
            let g = groups[i % groups.len()];
            add(
                format!("{op}({f}, {g})"),
                "group",
                format!("{op} within {g}"),
                say(
                    op,
                    "it bets on stocks against their peers only, so group-wide moves no longer drive it",
                ),
            );
        }
    }
    // Another shape across stocks: the account's cross-sectional and element-wise operators.
    let target = outer.as_ref().map_or(f.as_str(), |(_, inner)| inner.as_str());
    let mut shapes = 0;
    for op in shuffled(vocab.ops(Role::Cs), seed) {
        if shapes >= PER_KIND || outer.as_ref().is_some_and(|(o, _)| *o == op) {
            continue;
        }
        shapes += 1;
        add(
            format!("{op}({target})"),
            "shape",
            match &outer {
                Some((o, _)) => format!("{op} instead of {o}"),
                None => format!("{op} across stocks"),
            },
            say(
                &op,
                "another weighting across stocks changes the positions at the extremes and in the middle",
            ),
        );
    }
    for op in shuffled(&[vocab.ops(Role::Unary), vocab.ops(Role::Wrap)].concat(), seed)
        .iter()
        .take(PER_KIND.min(4))
    {
        add(
            format!("{op}({f})"),
            "shape",
            format!("{op} of the signal"),
            say(op, "a reshaped signal puts its weight on other names"),
        );
    }
    // A common factor taken out: the account's neutralizing pairs against what the alpha's own
    // data shares with every alpha built on it (its level, its slow trend, its swings), never
    // another field.
    let ts_avg = preferring(vocab.ops(Role::Ts), &["mean", "decay"]);
    let ts_std = preferring(vocab.ops(Role::Ts), &["std"]);
    let cs_rank = preferring(vocab.ops(Role::Cs), &["rank"]);
    let mut factors: Vec<(String, String)> = Vec::new();
    if let Some(x) = own {
        if let Some(r) = cs_rank {
            factors.push((format!("{r}({x})"), format!("the plain level of {x}")));
        }
        if let Some(a) = ts_avg {
            factors.push((format!("{a}({x}, 63)"), format!("the slow trend of {x}")));
        }
        if let Some(sd) = ts_std.filter(|o| o.contains("std")) {
            factors.push((format!("{sd}({x}, 63)"), format!("how much {x} swings")));
        }
    }
    for (i, op) in shuffled(vocab.ops(Role::CsPair), seed)
        .iter()
        .take(PER_KIND.min(3))
        .enumerate()
    {
        let Some((factor, what)) = factors.get(i % factors.len().max(1)) else {
            break;
        };
        add(
            format!("{op}({f}, {factor})"),
            "factor",
            format!("{what} taken out ({op})"),
            say(
                op,
                "much of what correlates alphas is a shared factor; taking it out leaves what is particular to this idea",
            ),
        );
    }
    // Traded only while its own data moves more than usual: its recent swings above its usual.
    if vocab.lists("trade_when")
        && let Some(x) = own
    {
        let active = match (ts_std.filter(|o| o.contains("std")), ts_avg) {
            (Some(sd), _) => Some(format!("{sd}({x}, 5) > {sd}({x}, 63)")),
            (None, Some(a)) if catalog.operator("abs").is_some() => {
                Some(format!("abs(ts_delta({x}, 1)) > {a}(abs(ts_delta({x}, 1)), 20)"))
            }
            _ => None,
        };
        if let Some(cond) = active {
            add(
                format!("trade_when({cond}, {f}, -1)"),
                "condition",
                format!("traded only while {x} moves more than usual"),
                "it changes positions on fewer, more eventful days, so its daily PnL follows other days"
                    .into(),
            );
        }
    }
    // Another horizon: the same operators with other windows.
    if let Some(&w) = windows.first() {
        for to in [w.saturating_mul(2), (w / 2).max(2)] {
            if to != w {
                add(
                    crate::crew::replace_window(&f, w, to),
                    "horizon",
                    format!("{w}-day windows made {to} days"),
                    "the same mechanism over another horizon trades other moves".into(),
                );
            }
        }
    }
    out
}

/// Variants of `expression` that compile in the scope, with keywords written, none the same as
/// the original or as each other, built only from the operators the account lists (`descriptions`
/// are the account's own words for them). Before the operators are fetched there are none.
/// Lookbacks the wraps turn through, one per operator, so the wraps try every horizon.
const WRAP_WINDOWS: [u32; 6] = [5, 10, 21, 63, 126, 252];

/// The whole alpha wrapped by every operator the account uses that needs only its input, or its
/// input and a lookback (as the Operator Ladder does): each operator in the forms its usage rule
/// gives ([`crate::oprules`]), none that needs a partner series, a group, positive values or a
/// vector; the lookbacks turn through 5 to 252 days, one per operator.
fn wraps(expression: &str, catalog: &dyn Catalog) -> Vec<Rewrite> {
    use crate::oprules::Needs;
    if !catalog.knows_operators() {
        return Vec::new();
    }
    let mut names: Vec<String> = catalog
        .operator_names()
        .into_iter()
        .filter(|n| catalog.withheld(n).is_none())
        .filter(|n| !crate::opref::blacklisted(n))
        .filter(|n| {
            catalog
                .operator(n)
                .is_some_and(|o| o.scopes.is_empty() || o.scopes.contains(&pw_fx::catalog::Scope::Regular))
        })
        .collect();
    names.sort();
    let x = crate::oprules::operand(expression);
    let mut out = Vec::new();
    for (nth, name) in names.iter().enumerate() {
        let Some(rule) = crate::oprules::rule(name) else {
            continue;
        };
        let window = WRAP_WINDOWS[nth % WRAP_WINDOWS.len()];
        for (form, needs) in rule.forms {
            // Only the input (and a lookback): no partner, no group, and no group or vector
            // operator written into the form (`group_coalesce`'s groups, say).
            let one_input = ["{y}", "{z}", "{vol}", "{size}", "{g}"]
                .iter()
                .all(|p| !form.contains(p))
                && crate::oprules::calls(form).iter().all(|c| {
                    !c.starts_with("group_") && !c.starts_with("vec_") && !matches!(*c, "bucket" | "densify")
                });
            if !one_input || *needs != Needs::Any || !crate::oprules::fits_account(form, &names) {
                continue;
            }
            let lookback = form.contains("{d}");
            let text = form.replace("{x}", &x).replace("{d}", &window.to_string());
            out.push((
                text,
                "wrap",
                format!(
                    "wrapped in {}: {}{}",
                    rule.name,
                    rule.how,
                    if lookback { format!(" over {window} days") } else { String::new() }
                ),
                "the same signal through another operator: how it is spread across stocks and days changes, and so does what it correlates with".to_string(),
            ));
        }
    }
    out
}

pub fn variants(
    expression: &str,
    catalog: &dyn Catalog,
    descriptions: &HashMap<String, String>,
) -> Vec<Variant> {
    goal_variants(expression, catalog, descriptions, Goal::Correlation, None)
}

/// Removes one operator occurrence while preserving its first positional input and the rest
/// of the program. The caller checks the result against the scope catalog.
fn ablations(expression: &str) -> Vec<Rewrite> {
    use pw_fx::ast::{BinOp, ExprKind, StmtKind};
    if crate::features::is_locked("advanced-alpha") {
        return Vec::new();
    }
    let parsed = pw_fx::parse(expression);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return Vec::new();
    }
    let mut variants = Vec::new();
    for stmt in &parsed.program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |node| {
            let mut add = |branch: String, label: String| {
                if variants.len() >= 64 { return; }
                let mut changed = expression.to_owned();
                changed.replace_range(node.span.start..node.span.end, &format!("({branch})"));
                variants.push((changed, "ablation", label,
                    "Measure how this branch contributes to the signal and its correlation.".into()));
            };
            match &node.kind {
                ExprKind::Call { callee, args } => {
                    if let Some(arg) = args.first().filter(|arg| arg.name.is_none()) {
                        add(pw_fx::printer::format_expr(&arg.value), format!("Remove {} at position {}", callee.name, callee.span.start + 1));
                    }
                }
                ExprKind::Binary { op: op @ (BinOp::Add | BinOp::Sub), lhs, rhs } => {
                    add(pw_fx::printer::format_expr(lhs), format!("Drop the right term at position {}", node.span.start + 1));
                    let right = pw_fx::printer::format_expr(rhs);
                    add(if *op == BinOp::Sub { format!("-({right})") } else { right }, format!("Drop the left term at position {}", node.span.start + 1));
                }
                _ => {}
            }
        });
    }
    variants
}

/// The field the rewrites pair an alpha with: `chosen` when the alpha reads it, else the field it
/// reads most.
pub fn own_field(expression: &str, catalog: &dyn Catalog, chosen: Option<&str>) -> Option<String> {
    let fields = crate::genetic::fields_of(expression, catalog);
    if let Some(c) = chosen.map(str::trim).filter(|c| !c.is_empty())
        && fields.iter().any(|f| f == c)
    {
        return Some(c.to_string());
    }
    fields
        .iter()
        .max_by_key(|f| {
            (
                expression.matches(f.as_str()).count(),
                std::cmp::Reverse(fields.iter().position(|x| x == *f)),
            )
        })
        .cloned()
}

/// Checked variants from texts: keywords written, simulatable in the scope, reading no data the
/// original does not, none repeating the original or another.
fn checked(
    expression: &str,
    all: Vec<(Rewrite, &'static str)>,
    catalog: &dyn Catalog,
    seen: &mut HashSet<String>,
) -> Vec<Variant> {
    let options = CheckOptions::default();
    let allowed: std::collections::BTreeSet<String> = crate::genetic::fields_of(expression, catalog)
        .into_iter()
        .collect();
    let mut out = Vec::new();
    for ((text, kind, change, why), method) in all {
        let text = pw_fx::complete_keywords(&text, catalog).unwrap_or(text);
        if !crate::genetic::reads_only(&text, &allowed, catalog) {
            continue;
        }
        let report = pw_fx::check(&text, catalog, &options);
        if !report.is_simulatable() {
            continue;
        }
        let Some(canon) = report.canonical else { continue };
        if !seen.insert(canon.hash) {
            continue;
        }
        out.push(Variant {
            expression: text,
            kind: kind.into(),
            change,
            why,
            settings: None,
            method: method.into(),
        });
    }
    out
}

/// The variants that serve `goal`, checked in the catalog's scope: for a lower correlation, the
/// rewrites and every one-input wrap; for a lower turnover or drawdown, the wraps that cut it.
pub fn goal_variants(
    expression: &str,
    catalog: &dyn Catalog,
    descriptions: &HashMap<String, String>,
    goal: Goal,
    field: Option<&str>,
) -> Vec<Variant> {
    let original = pw_fx::canonical(expression).map(|c| c.hash);
    let mut seen: HashSet<String> = original.into_iter().collect();
    let own = own_field(expression, catalog, field);
    let all: Vec<(Rewrite, &'static str)> = match goal {
        Goal::Correlation => rewrites(expression, catalog, descriptions, own.as_deref())
            .into_iter()
            .map(|r| (r, "rewrite"))
            .chain(catalog.knows_operators().then(|| ablations(expression)).into_iter().flatten().map(|r| (r, "rewrite")))
            .chain(wraps(expression, catalog).into_iter().map(|r| (r, "wrap")))
            .collect(),
        Goal::Turnover => goal_wraps(expression, catalog, TURNOVER_CUTTERS, goal)
            .into_iter()
            .map(|r| (r, "wrap"))
            .collect(),
        Goal::Drawdown => goal_wraps(expression, catalog, DRAWDOWN_CUTTERS, goal)
            .into_iter()
            .map(|r| (r, "wrap"))
            .collect(),
    };
    checked(expression, all, catalog, &mut seen)
}

/// Offspring of the alpha with its operators replaced as `spec` asks (see [`crate::genetic`]),
/// checked like every other variant: keywords written, simulatable in the scope, its own data only.
pub fn genetic_variants(
    expression: &str,
    catalog: &dyn Catalog,
    spec: &crate::genetic::GeneticSpec,
    goal: Goal,
) -> Vec<Variant> {
    let original = pw_fx::canonical(expression).map(|c| c.hash);
    let mut seen: HashSet<String> = original.into_iter().collect();
    let why = match goal {
        Goal::Correlation => {
            "the same data and structure carried by other operators: another mechanism, other days' PnL"
        }
        Goal::Turnover => "the same data and structure with operators that trade less",
        Goal::Drawdown => "the same data and structure with operators that bound its losses",
    };
    let all: Vec<(Rewrite, &'static str)> = crate::genetic::breed(expression, catalog, spec, goal)
        .into_iter()
        .map(|o| ((o.expression, "genetic", o.change, why.to_string()), "genetic"))
        .collect();
    let mut out = checked(expression, all, catalog, &mut seen);
    if !spec.swap_fields.is_empty() {
        out.extend(field_swap_variants(
            expression,
            catalog,
            &spec.swap_fields,
            &mut seen,
        ));
    }
    out
}

/// Datafield engineering: the alpha's structure carried onto other data. Each field the alpha reads
/// is swapped for every provided field of the same kind (a vector field for a vector field, a
/// matrix for a matrix), giving one variant per compatible pair — the same idea on fresh data, other days'
/// PnL. Unlike every other variant these read the new field, not the alpha's own, so each is checked
/// against an allowed set that holds the swapped-in field rather than through [`checked`]; it is
/// still written with its keywords, simulatable in the scope, and dedup'd against what came before.
pub fn field_swap_variants(
    expression: &str,
    catalog: &dyn Catalog,
    fields: &[String],
    seen: &mut HashSet<String>,
) -> Vec<Variant> {
    let own = crate::genetic::fields_of(expression, catalog);
    if own.is_empty() {
        return Vec::new();
    }
    let kind_of = |id: &str| catalog.field(id).map(|f| f.kind);
    let options = CheckOptions::default();
    let mut out = Vec::new();
    for from in &own {
        let from_kind = kind_of(from);
        for to in fields {
            let to = to.trim();
            let mut chars = to.chars();
            let identifier = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !identifier || own.iter().any(|f| f.as_str() == to) {
                continue;
            }
            // Same kind only: a vector field for a vector field, a matrix for a matrix. When either
            // kind is unknown the simulatability check below is the guard.
            if let (Some(a), Some(b)) = (from_kind, kind_of(to))
                && a != b
            {
                continue;
            }
            let text = crate::genetic::swap_field(expression, from, to);
            if text == expression {
                continue;
            }
            let text = pw_fx::complete_keywords(&text, catalog).unwrap_or(text);
            // What this offspring may read: the alpha's fields with `from` replaced by `to`.
            let allowed: std::collections::BTreeSet<String> = own
                .iter()
                .filter(|f| f.as_str() != from.as_str())
                .cloned()
                .chain(std::iter::once(to.to_string()))
                .collect();
            if !crate::genetic::reads_only(&text, &allowed, catalog) {
                continue;
            }
            let report = pw_fx::check(&text, catalog, &options);
            if !report.is_simulatable() {
                continue;
            }
            let Some(canon) = report.canonical else { continue };
            if !seen.insert(canon.hash) {
                continue;
            }
            out.push(Variant {
                expression: text,
                kind: "field".into(),
                change: format!("{from} → {to}"),
                why: format!("the same structure on {to} instead of {from}: fresh data, other days' PnL"),
                settings: None,
                method: "field".into(),
            });
        }
    }
    out
}

/// An alpha's code and figures, with its strongest live correlation when its daily PnL is stored.
pub fn original(store: &Store, alpha_id: &str) -> pw_store::Result<Original> {
    let a = store.alpha(alpha_id)?;
    let is = a.in_sample.as_ref();
    let strongest = store
        .local_correlations(alpha_id, CorrelationScope::Submitted, 1)?
        .and_then(|v| v.into_iter().next());
    Ok(Original {
        alpha_id: a.id.clone(),
        expression: a
            .regular
            .as_ref()
            .and_then(|c| c.code.clone())
            .unwrap_or_default(),
        settings: a.settings.clone(),
        status: a.status.clone(),
        sharpe: is.and_then(|s| s.sharpe),
        fitness: is.and_then(|s| s.fitness),
        turnover: is.and_then(|s| s.turnover),
        returns: is.and_then(|s| s.returns),
        drawdown: is.and_then(|s| s.drawdown),
        max_live_rho: strongest.as_ref().map(|c| c.rho),
        max_live_with: strongest.map(|c| c.alpha_id),
    })
}

/// Fetches an alpha from BRAIN by its id (yours, or any BRAIN lets this account read) and keeps
/// it, its code and settings included, so it can be worked on like one already synced. BRAIN may
/// ask to wait while it prepares the alpha: a few short waits, then the reason.
pub async fn fetch_from_brain(
    session: &pw_session::SessionManager,
    store: &Store,
    alpha_id: &str,
) -> Result<(), String> {
    let id = alpha_id.trim().to_string();
    if id.is_empty() {
        return Err("give an alpha id".into());
    }
    for _ in 0..5 {
        let got = session
            .run(|c| {
                let id = id.clone();
                async move { c.get_alpha(&id).await }
            })
            .await
            .map_err(|e| format!("BRAIN did not give alpha {id}: {e}"))?;
        match got {
            pw_brain::Fetch::Ready(a) => {
                let hashes = pw_sync::code_hashes(&a);
                store
                    .upsert_alpha(&a, hashes.as_ref())
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            pw_brain::Fetch::Wait(d) => {
                tokio::time::sleep(d.min(std::time::Duration::from_secs(3))).await;
            }
        }
    }
    Err(format!(
        "BRAIN is still preparing alpha {id}: try again in a moment"
    ))
}

/// The alpha and its variants, checked in its own scope.
pub fn plan(store: &Store, catalog: &dyn Catalog, alpha_id: &str) -> pw_store::Result<Plan> {
    plan_for(store, catalog, alpha_id, Goal::Correlation, None)
}

/// The alpha and the variants that serve `goal`, checked in its own scope; for a lower turnover
/// or drawdown, the settings that cut it too (the alpha as it is, simulated with them).
pub fn plan_for(
    store: &Store,
    catalog: &dyn Catalog,
    alpha_id: &str,
    goal: Goal,
    field: Option<&str>,
) -> pw_store::Result<Plan> {
    let original = original(store, alpha_id)?;
    let descriptions: HashMap<String, String> = store
        .operators(true)?
        .into_iter()
        .filter_map(|o| o.description.map(|d| (o.name, d)))
        .collect();
    let scoped = original.settings.as_ref().map(|s| crate::catalog::ScopedCatalog::new(store, catalog, s)).transpose()?;
    let catalog = scoped.as_ref().map_or(catalog, |scoped| scoped as &dyn Catalog);
    let mut variants = goal_variants(&original.expression, catalog, &descriptions, goal, field);
    let anatomy = crate::genetic::anatomy(&original.expression, catalog);
    let field = own_field(&original.expression, catalog, field);
    let mut replacement_kinds = Vec::new();
    for id in &anatomy.fields {
        if let Some(info) = catalog.field(id)
            && matches!(info.kind, pw_fx::FieldKind::Matrix | pw_fx::FieldKind::Vector)
            && !replacement_kinds.contains(&info.kind)
        {
            replacement_kinds.push(info.kind);
        }
    }
    if let Some(s) = &original.settings {
        if goal == Goal::Correlation && ["rank", "bucket", "densify", "group_neutralize"]
            .iter().all(|op| catalog.operator(op).is_some() && catalog.withheld(op).is_none())
        {
            let scope = pw_store::catalog::ScopeKey::new(&s.instrument_type, &s.region, s.delay, &s.universe);
            let scoped_fields = store.fields_in_scope(&scope)?;
            let mut seen: BTreeSet<_> = variants.iter().filter_map(|v| pw_fx::canonical(&v.expression).map(|c| c.hash)).collect();
            for (field, label) in [("cap", "Size-matched peer spread"), ("adv20", "Liquidity-matched peer spread")] {
                if !scoped_fields.iter().any(|(id, kind, _)| id == field && kind.eq_ignore_ascii_case("matrix")) { continue; }
                let Some(expression) = crate::judge::with_last(&original.expression, |last| Some(format!(
                    "group_neutralize(({last}), densify(bucket(rank({field}), range=\"0,1,0.2\")))"
                ))) else { continue };
                let checked = pw_fx::check(&expression, catalog, &Default::default());
                if checked.fit_to_draft() && checked.canonical.is_some_and(|c| seen.insert(c.hash)) {
                    variants.push(Variant { expression, kind: "group".into(), change: label.into(),
                        why: format!("Subtract the mean among peers in each {field} quintile. This adds {field} as a matrix input."),
                        settings: None, method: "rewrite".into() });
                }
            }
        }
        let offered = store.neutralizations_for(&s.instrument_type, &s.region, s.delay)?;
        for (settings, change, why) in goal_settings(s, goal, &offered) {
            variants.push(Variant {
                expression: original.expression.clone(),
                kind: "settings".into(),
                change,
                why,
                settings: Some(settings),
                method: "settings".into(),
            });
        }
    }
    Ok(Plan {
        original,
        variants,
        anatomy,
        replacement_kinds,
        field,
    })
}

/// The alpha's genetic offspring, checked in its own scope.
pub fn genetic_for(
    store: &Store,
    catalog: &dyn Catalog,
    alpha_id: &str,
    goal: Goal,
    spec: &crate::genetic::GeneticSpec,
) -> pw_store::Result<Vec<Variant>> {
    let original = original(store, alpha_id)?;
    Ok(match &original.settings {
        Some(s) => {
            let scoped = crate::catalog::ScopedCatalog::new(store, catalog, s)?;
            genetic_variants(&original.expression, &scoped, spec, goal)
        }
        None => genetic_variants(&original.expression, catalog, spec, goal),
    })
}

/// Field substitutions for a saved alpha, checked against its simulation scope.
pub fn field_swaps_for(
    store: &Store,
    catalog: &dyn Catalog,
    alpha_id: &str,
    fields: &[String],
) -> pw_store::Result<Vec<Variant>> {
    let original = original(store, alpha_id)?;
    let scoped = original
        .settings
        .as_ref()
        .map(|settings| crate::catalog::ScopedCatalog::new(store, catalog, settings))
        .transpose()?;
    let catalog = scoped
        .as_ref()
        .map_or(catalog, |scoped| scoped as &dyn Catalog);
    Ok(field_swap_variants(
        &original.expression,
        catalog,
        fields,
        &mut HashSet::new(),
    ))
}

/// Promising alphas to work on: your unsubmitted regular alphas, best Sharpe first.
pub fn candidates(store: &Store, limit: u32) -> pw_store::Result<Vec<Original>> {
    let rows = store.alphas(&pw_store::alphas::AlphaFilter {
        kind: Some("REGULAR".into()),
        status: Some("UNSUBMITTED".into()),
        min_sharpe: Some(1.0),
        order: pw_store::alphas::AlphaOrder::SharpeDesc,
        limit: Some(limit.clamp(1, 500)),
        ..Default::default()
    })?;
    Ok(rows
        .into_iter()
        .map(|r| Original {
            alpha_id: r.alpha_id,
            expression: r.code.unwrap_or_default(),
            settings: None,
            status: r.status,
            sharpe: r.is.as_ref().and_then(|m| m.sharpe),
            fitness: r.is.as_ref().and_then(|m| m.fitness),
            turnover: r.is.as_ref().and_then(|m| m.turnover),
            returns: r.is.as_ref().and_then(|m| m.returns),
            drawdown: r.is.as_ref().and_then(|m| m.drawdown),
            max_live_rho: None,
            max_live_with: None,
        })
        .collect())
}

/// One simulated variant, compared.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    pub trial_id: String,
    pub alpha_id: Option<String>,
    pub expression: String,
    pub state: String,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    /// It passes the other bars (Sharpe 1.25, fitness 1, turnover 1% to 70%, a drawdown below
    /// its returns), so BRAIN's own checks are worth running on it.
    pub passes_bars: bool,
    /// BRAIN's checks were run on it (its submission checks, correlations included).
    pub checked: bool,
    /// The checks BRAIN failed it on, and the ones it warned about or has not decided yet.
    pub failed_checks: Vec<String>,
    pub open_checks: Vec<String>,
    /// Correlation of its daily PnL with the original's.
    pub rho_original: Option<f64>,
    pub pnl_dependence: Option<pw_quant::correlation::PnlDependence>,
    pub overlap: Option<OverlapEvidence>,
    /// Its strongest correlation with a live alpha.
    pub max_live_rho: Option<f64>,
    pub max_live_with: Option<String>,
    /// Daily PnL not stored yet (fetch it to compare).
    pub needs_pnl: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlapEvidence {
    pub reference: String,
    pub shared_fields: Vec<String>,
    pub shared_datasets: Vec<String>,
    pub pnl: Option<pw_quant::correlation::PnlDependence>,
    pub directions: Vec<&'static str>,
}

/// What the variants of an alpha did, once simulated.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub original: Original,
    pub rows: Vec<Compared>,
    /// Alphas (the original and finished variants) whose daily PnL is not stored yet.
    pub missing_pnl: Vec<String>,
}

/// Whether a result passes the bars other than BRAIN's own checks: Sharpe 1.25, fitness 1,
/// turnover between 1% and 70%, and a drawdown below its returns.
pub fn passes_bars(
    sharpe: Option<f64>,
    fitness: Option<f64>,
    turnover: Option<f64>,
    returns: Option<f64>,
    drawdown: Option<f64>,
) -> bool {
    sharpe.is_some_and(|s| s >= 1.25)
        && fitness.is_some_and(|f| f >= 1.0)
        && turnover.is_some_and(|t| (0.01..=0.7).contains(&t))
        && matches!((returns, drawdown), (Some(r), Some(d)) if d.abs() < r)
}

/// Every variant queued for `alpha_id` (by its label), compared with it and with your live alphas.
pub fn compare(store: &Store, alpha_id: &str) -> pw_store::Result<Comparison> {
    compare_for(store, alpha_id, Goal::Correlation)
}

/// The variants queued for `alpha_id` under `goal`'s label, compared with it and with your live
/// alphas, with what BRAIN's checks said of those that pass the other bars. A lower correlation
/// sorts the least correlated first; a lower turnover the lowest turnover that keeps 80% of the
/// Sharpe; a drawdown the smallest drawdown for its returns.
pub fn compare_for(store: &Store, alpha_id: &str, goal: Goal) -> pw_store::Result<Comparison> {
    let original = original(store, alpha_id)?;
    let own = store.series(alpha_id, pw_sync::pnl::PNL)?;
    let label = label_for_goal(alpha_id, goal);
    let mut missing: Vec<String> = Vec::new();
    if own.is_none() {
        missing.push(alpha_id.to_string());
    }
    let mut rows = Vec::new();
    for t in store.manual_trials_for_label(Some(&label), 5_000)? {
        let mut row = Compared {
            trial_id: t.id.clone(),
            alpha_id: t.alpha_id.clone(),
            expression: t.expression.clone(),
            state: t.state.clone(),
            sharpe: t.sharpe,
            fitness: t.fitness,
            turnover: t.turnover,
            returns: t.returns,
            drawdown: t.drawdown,
            passes_bars: passes_bars(t.sharpe, t.fitness, t.turnover, t.returns, t.drawdown),
            checked: false,
            failed_checks: Vec::new(),
            open_checks: Vec::new(),
            rho_original: None,
            pnl_dependence: None,
            overlap: None,
            max_live_rho: None,
            max_live_with: None,
            needs_pnl: false,
        };
        if let Some(id) = &t.alpha_id {
            row.checked = store.review_record(id)?.checks_at.is_some();
            if row.checked {
                for c in store.alpha_checks(id)? {
                    match c.result.as_deref().map(str::to_ascii_uppercase).as_deref() {
                        Some("FAIL" | "ERROR") => row.failed_checks.push(c.name),
                        Some("WARNING" | "PENDING") => row.open_checks.push(c.name),
                        _ => {}
                    }
                }
            }
        }
        if let Some(id) = &t.alpha_id {
            match store.series(id, pw_sync::pnl::PNL)? {
                Some(s) => {
                    if let Some(o) = &own {
                        if goal == Goal::Correlation {
                            row.pnl_dependence = pw_quant::correlation::dated_dependence(&s.days, &s.values, &o.days, &o.values);
                        }
                        row.rho_original = pw_quant::correlation::dated_pearson(
                            &s.days,
                            &s.values,
                            &o.days,
                            &o.values,
                            Some(1_000),
                        )
                        .map(|c| c.rho);
                    }
                    if let Some(best) = store
                        .local_correlations(id, CorrelationScope::Submitted, 1)?
                        .and_then(|v| v.into_iter().next())
                    {
                        row.max_live_rho = Some(best.rho);
                        row.max_live_with = Some(best.alpha_id);
                    }
                    if goal == Goal::Correlation {
                        let reference = row.max_live_with.as_deref().filter(|reference| *reference != id);
                        let mut evidence = None;
                        if let Some(reference) = reference {
                            if let (Ok(alpha), Some(series)) = (store.alpha(reference), store.series(reference, pw_sync::pnl::PNL)?) {
                                let code = [alpha.regular.as_ref(), alpha.selection.as_ref(), alpha.combo.as_ref()]
                                    .into_iter().flatten().filter_map(|part| part.code.as_deref()).collect::<Vec<_>>().join("\n");
                                evidence = Some(overlap_evidence(store, reference, &t.expression, &code,
                                    pw_quant::correlation::dated_dependence(&s.days, &s.values, &series.days, &series.values))?);
                            }
                        }
                        row.overlap = match evidence {
                            Some(known) => Some(known),
                            None => Some(overlap_evidence(store, alpha_id, &t.expression, &original.expression, row.pnl_dependence)?),
                        };
                    }
                }
                None => {
                    row.needs_pnl = true;
                    missing.push(id.clone());
                }
            }
        }
        rows.push(row);
    }
    let base = original.sharpe.unwrap_or(0.0).abs();
    let key = |r: &Compared| -> f64 {
        match goal {
            // Least correlated with the live alphas first, then with the original.
            Goal::Correlation => r.max_live_rho.or(r.rho_original).map_or(f64::INFINITY, f64::abs),
            // The lowest turnover that keeps 80% of the Sharpe, then the rest.
            Goal::Turnover => {
                let kept = r.sharpe.is_some_and(|s| s.abs() >= 0.8 * base);
                r.turnover
                    .map_or(f64::INFINITY, |t| if kept { t } else { 10.0 + t })
            }
            // The smallest drawdown for its returns.
            Goal::Drawdown => match (r.drawdown, r.returns) {
                (Some(d), Some(ret)) if ret > 0.0 => d.abs() / ret,
                _ => f64::INFINITY,
            },
        }
    };
    rows.sort_by(|a, b| {
        key(a)
            .total_cmp(&key(b))
            .then_with(|| a.trial_id.cmp(&b.trial_id))
    });
    Ok(Comparison {
        original,
        rows,
        missing_pnl: missing,
    })
}

fn overlap_evidence(
    store: &Store, reference: &str, expression: &str, other: &str,
    pnl: Option<pw_quant::correlation::PnlDependence>,
) -> pw_store::Result<OverlapEvidence> {
    let catalog_fields = |code: &str| {
        let ids = pw_store::intel::code_identifiers(code).into_iter().collect::<Vec<_>>();
        store.fields_described(&ids)
    };
    let fields = catalog_fields(expression)?;
    let peer = catalog_fields(other)?;
    let shared_fields = fields.iter().filter(|field| peer.iter().any(|other| other.id == field.id))
        .map(|field| field.id.clone()).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    let datasets: BTreeSet<_> = peer.iter().filter_map(|field| field.dataset_id.as_ref()).collect();
    let shared_datasets = fields.into_iter().filter_map(|field| field.dataset_id)
        .filter(|id| datasets.contains(id)).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    let mut directions = Vec::new();
    if !shared_fields.is_empty() || !shared_datasets.is_empty() {
        directions.push("Try one field swap from a different dataset, then rerun on the same scope.");
    }
    if pnl.is_some_and(|p| p.observations >= 60 && p.joint_loss_rate - p.expected_joint_loss_rate >= 0.05) {
        directions.push("Losses coincide more often than the marginal loss rates imply. Compare peer-group neutralization and check tail PnL.");
    }
    if pnl.is_some_and(|p| p.observations >= 63 && matches!((p.recent_pearson, p.spearman), (Some(r), Some(s)) if r.abs() >= s.abs() + 0.2)) {
        directions.push("Recent Pearson exceeds full-window rank dependence. Try a timing change and compare the same dates.");
    }
    if directions.is_empty() {
        directions.push("Try one exposure adjustment and retest it on matched dates. The available evidence does not isolate a cause.");
    }
    Ok(OverlapEvidence { reference: reference.into(), shared_fields, shared_datasets, pnl, directions })
}

/// Runs BRAIN's checks (its submission checks, correlations included) on every variant of
/// `alpha_id` under `goal` that passes the other bars and has not been checked yet, one after
/// another; how many were checked. A check BRAIN is still computing is left for the next run.
pub async fn check_passing(
    session: &pw_session::SessionManager,
    store: &Store,
    alpha_id: &str,
    goal: Goal,
) -> Result<usize, String> {
    let rows = compare_for(store, alpha_id, goal)
        .map_err(|e| e.to_string())?
        .rows;
    let mut n = 0;
    for r in rows.iter().filter(|r| r.passes_bars && !r.checked) {
        let Some(id) = &r.alpha_id else { continue };
        match crate::race::fetch_step(session, store, id, pw_store::race::ReviewStep::Checks).await {
            Ok(true) => n += 1,
            Ok(false) => {}
            Err(e) => return Err(format!("BRAIN's checks for {id}: {e}")),
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ablation_changes_one_occurrence_and_preserves_assignments() {
        let variants = ablations("x = rank(close); rank(x) + rank(volume)");
        let expressions: BTreeSet<_> = variants.iter().map(|variant| variant.0.as_str()).collect();
        assert_eq!(expressions, BTreeSet::from([
            "x = (close); rank(x) + rank(volume)",
            "x = rank(close); (x) + rank(volume)",
            "x = rank(close); rank(x) + (volume)",
            "x = rank(close); (rank(x))",
            "x = rank(close); (rank(volume))",
        ]));
        assert!(ablations("close - open").iter().any(|variant| variant.0 == "(-(open))"));
    }

    fn account() -> pw_fx::MemoryCatalog {
        let mut c = pw_fx::MemoryCatalog::default();
        for (def, cat) in [
            ("ts_delta(x, d)", "Time Series"),
            ("ts_rank(x, d, constant = 0)", "Time Series"),
            ("ts_zscore(x, d)", "Time Series"),
            ("ts_mean(x, d)", "Time Series"),
            ("ts_std_dev(x, d)", "Time Series"),
            ("ts_decay_linear(x, d, dense = false)", "Time Series"),
            ("rank(x, rate=2)", "Cross Sectional"),
            ("zscore(x)", "Cross Sectional"),
            ("scale(x, scale=1, longscale=1, shortscale=1)", "Cross Sectional"),
            ("vector_neut(x, y)", "Cross Sectional"),
            ("group_neutralize(x, group)", "Group"),
            ("group_rank(x, group)", "Group"),
            ("s_log_1p(x)", "Arithmetic"),
            ("trade_when(x, y, z)", "Transformational"),
        ] {
            c.add_operator_definition(def, &[pw_fx::Scope::Regular], Some(cat));
        }
        c
    }

    /// Genetic offspring are checked like every variant: simulatable, keywords written, its own
    /// data only, none repeating another.
    #[test]
    fn genetic_offspring_are_checked_variants() {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        c.add_field(pw_fx::FieldInfo {
            id: "close".into(),
            kind: pw_fx::FieldKind::Matrix,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        let spec = crate::genetic::GeneticSpec {
            mode: crate::genetic::Mode::All,
            count: 25,
            ..Default::default()
        };
        let v = genetic_variants("rank(ts_delta(close, 5))", &c, &spec, Goal::Correlation);
        assert!(v.len() >= 10, "{}", v.len());
        for x in &v {
            assert_eq!((x.method.as_str(), x.kind.as_str()), ("genetic", "genetic"));
            assert!(pw_fx::check(&x.expression, &c, &CheckOptions::default()).is_simulatable());
            assert_eq!(
                crate::genetic::fields_of(&x.expression, &c),
                ["close"],
                "{}",
                x.expression
            );
            assert!(
                x.change.contains(" → ") && x.change.contains("; "),
                "both sites: {}",
                x.change
            );
        }
        assert_eq!(
            own_field("rank(ts_delta(close, 5)) * rank(close)", &c, None).as_deref(),
            Some("close")
        );
        assert_eq!(
            own_field("rank(close)", &c, Some("volume")).as_deref(),
            Some("close"),
            "only a field it reads"
        );
    }

    /// Datafield engineering: the alpha's structure carried onto each provided field of the same
    /// kind — one offspring per field (never a mismatched kind, itself, or a repeat).
    #[test]
    fn field_swaps_carry_the_structure_onto_each_field() {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        for (id, kind) in [
            ("close", pw_fx::FieldKind::Matrix),
            ("volume", pw_fx::FieldKind::Matrix),
            ("open", pw_fx::FieldKind::Matrix),
            ("nws_vec", pw_fx::FieldKind::Vector),
        ] {
            c.add_field(pw_fx::FieldInfo {
                id: id.into(),
                kind,
                dataset: Some("pv1".into()),
                category: Some("pv".into()),
            });
        }
        let mut seen: HashSet<String> = pw_fx::canonical("rank(ts_delta(close, 5))")
            .map(|c| c.hash)
            .into_iter()
            .collect();
        let fields = [
            "volume".to_string(),
            "open".to_string(),
            "nws_vec".to_string(),
            "close".to_string(),
            "volume+open".to_string(),
        ];
        let v = field_swap_variants("rank(ts_delta(close, 5))", &c, &fields, &mut seen);
        // One per matrix field the alpha does not already read: volume and open. The vector field is
        // another kind (rejected), and the alpha's own field cannot replace itself.
        let changes: Vec<&str> = v.iter().map(|x| x.change.as_str()).collect();
        assert_eq!(v.len(), 2, "{changes:?}");
        assert!(
            changes.contains(&"close → volume") && changes.contains(&"close → open"),
            "{changes:?}"
        );
        for x in &v {
            assert_eq!((x.method.as_str(), x.kind.as_str()), ("field", "field"));
            assert!(pw_fx::check(&x.expression, &c, &CheckOptions::default()).is_simulatable());
            assert!(
                !x.expression.contains("close"),
                "its data is swapped out: {}",
                x.expression
            );
        }
        // Wired through genetic_variants: the field offspring ride alongside the operator offspring.
        let spec = crate::genetic::GeneticSpec {
            mode: crate::genetic::Mode::One,
            count: 20,
            swap_fields: vec!["volume".into(), "open".into()],
            ..Default::default()
        };
        let all = genetic_variants("rank(ts_delta(close, 5))", &c, &spec, Goal::Correlation);
        assert_eq!(
            all.iter().filter(|x| x.method == "field").count(),
            2,
            "one per field"
        );
        assert!(all.iter().any(|x| x.method == "genetic"), "operators bred too");
    }

    /// A high-turnover alpha is wrapped only by what makes it trade less, over a few lookbacks; a
    /// deep drawdown only by what cuts it; neither is wrapped twice by the same operator.
    #[test]
    fn goals_wrap_with_the_operators_that_serve_them() {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        c.add_field(pw_fx::FieldInfo {
            id: "close".into(),
            kind: pw_fx::FieldKind::Matrix,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        let outer = |e: &str| e.split('(').next().unwrap_or_default().to_string();
        let t = goal_variants(
            "rank(ts_delta(close, 5))",
            &c,
            &HashMap::new(),
            Goal::Turnover,
            None,
        );
        let ops: HashSet<String> = t.iter().map(|v| outer(&v.expression)).collect();
        for want in ["ts_mean", "hump", "ts_target_tvr_decay"] {
            assert!(ops.contains(want), "{want} missing: {ops:?}");
        }
        // ts_decay_linear is blacklisted from alpha creation, so it is never a generated wrap.
        assert!(!ops.contains("ts_decay_linear"), "blacklisted: {ops:?}");
        assert!(
            ops.iter().all(|o| TURNOVER_CUTTERS.iter().any(|(n, _)| n == o)),
            "only turnover cutters: {ops:?}"
        );
        let smoothed: Vec<&str> = t
            .iter()
            .map(|v| v.expression.as_str())
            .filter(|e| e.starts_with("ts_mean(rank(ts_delta(close, 5)"))
            .collect();
        assert!(
            [", 5", ", 10", ", 20"]
                .iter()
                .all(|d| smoothed.iter().any(|e| e.contains(&format!("){d}")))),
            "{smoothed:?}"
        );
        assert!(t.iter().all(|v| v.settings.is_none()));
        let again = goal_variants(
            "ts_mean(rank(close), 10)",
            &c,
            &HashMap::new(),
            Goal::Turnover,
            None,
        );
        assert!(
            again
                .iter()
                .all(|v| !v.expression.starts_with("ts_mean(ts_mean(")),
            "not twice"
        );

        let d = goal_variants("ts_delta(close, 5)", &c, &HashMap::new(), Goal::Drawdown, None);
        let ops: HashSet<String> = d.iter().map(|v| outer(&v.expression)).collect();
        for want in ["winsorize", "rank", "ts_mean"] {
            assert!(ops.contains(want), "{want} missing: {ops:?}");
        }
        // ts_decay_linear is blacklisted from alpha creation, so it is never a generated wrap.
        assert!(!ops.contains("ts_decay_linear"), "blacklisted: {ops:?}");
        assert!(
            ops.iter().all(|o| DRAWDOWN_CUTTERS.iter().any(|(n, _)| n == o)),
            "{ops:?}"
        );
        assert_eq!(label_for_goal("A1", Goal::Turnover), "turnover · A1");
        assert_eq!(label_for_goal("A1", Goal::Correlation), label_for("A1"));

        // Settings that cut each: a longer decay; a lower truncation and a finer neutralization.
        let s = Settings {
            decay: 4,
            truncation: 0.08,
            neutralization: "MARKET".into(),
            ..Settings::usa_default()
        };
        let tv = goal_settings(&s, Goal::Turnover, &[]);
        assert_eq!(tv.iter().map(|(x, ..)| x.decay).collect::<Vec<_>>(), [8, 14]);
        let dd = goal_settings(
            &s,
            Goal::Drawdown,
            &["MARKET".into(), "SECTOR".into(), "INDUSTRY".into()],
        );
        assert!(dd.iter().any(|(x, ..)| x.truncation == 0.04));
        assert!(dd.iter().any(|(x, ..)| x.neutralization != "MARKET"));
        assert!(passes_bars(
            Some(1.5),
            Some(1.1),
            Some(0.2),
            Some(0.1),
            Some(0.05)
        ));
        assert!(
            !passes_bars(Some(1.5), Some(1.1), Some(0.2), Some(0.05), Some(0.07)),
            "drawdown"
        );
        assert!(
            !passes_bars(Some(1.5), Some(1.1), Some(0.8), Some(0.1), Some(0.05)),
            "turnover"
        );
    }

    /// Like the Ladder: the alpha wrapped by every one-input operator (and one input with a
    /// lookback) the account uses, in its rule's forms, lookbacks turning, `ts_backfill`'s an
    /// integer in its place; none needing a group, a partner or a vector.
    #[test]
    fn the_alpha_is_wrapped_by_every_one_input_operator() {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        c.add_field(pw_fx::FieldInfo {
            id: "close".into(),
            kind: pw_fx::FieldKind::Matrix,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        let v = variants("rank(ts_delta(close, 5))", &c, &HashMap::new());
        let wraps: Vec<&Variant> = v.iter().filter(|x| x.kind == "wrap").collect();
        let ops: HashSet<&str> = wraps
            .iter()
            .filter_map(|w| w.change.strip_prefix("wrapped in ")?.split(':').next())
            .collect();
        assert!(ops.len() >= 60, "{} operators: {ops:?}", ops.len());
        // An operator another rewrite already uses the same way is there once, under that kind.
        for want in [
            "ts_rank",
            "ts_zscore",
            "zscore",
            "sigmoid",
            "ts_backfill",
            "one_side",
            "winsorize",
        ] {
            assert!(
                ops.contains(want) || v.iter().any(|x| x.expression.starts_with(&format!("{want}("))),
                "{want} missing"
            );
        }
        // ts_decay_linear is blacklisted from alpha creation, so it is never a generated wrap.
        assert!(
            !ops.contains("ts_decay_linear")
                && !v.iter().any(|x| x.expression.starts_with("ts_decay_linear(")),
            "blacklisted operator present"
        );
        assert!(
            wraps
                .iter()
                .all(|w| w.expression.contains("rank(ts_delta(close, 5)")),
            "the whole alpha inside"
        );
        assert!(wraps.iter().all(|w| !w.expression.contains("lookback=")));
        assert!(wraps.iter().any(|w| {
            w.expression
                .starts_with("ts_backfill(rank(ts_delta(close, 5), rate=2), ")
        }));
        assert!(
            wraps
                .iter()
                .all(|w| !w.expression.contains("group_") && !w.expression.contains("vec_")),
            "no group, partner or vector operator"
        );
        let windows: HashSet<&str> = ["5)", "10)", "21)", "63)", "126)", "252)"]
            .into_iter()
            .filter(|d| wraps.iter().any(|w| w.expression.contains(&format!(", {d}"))))
            .collect();
        assert!(windows.len() >= 4, "lookbacks turn: {windows:?}");
    }

    #[test]
    fn variants_come_from_the_accounts_operators_and_keep_the_idea() {
        let c = account();
        let about: HashMap<String, String> = [(
            "ts_zscore".to_string(),
            "Z-score of x over the past d days. More text.".to_string(),
        )]
        .into();
        let v = variants("rank(ts_delta(close, 5))", &c, &about);
        let kinds: HashSet<&str> = v.iter().map(|x| x.kind.as_str()).collect();
        for k in [
            "history",
            "smooth",
            "group",
            "shape",
            "factor",
            "condition",
            "horizon",
        ] {
            assert!(kinds.contains(k), "{k} missing: {v:#?}");
        }
        assert!(
            v.iter().filter(|x| x.kind != "ablation").all(|x| x.expression.contains("ts_delta(close")),
            "the idea is kept"
        );
        // Its own data only: no returns, volume or size brought in.
        assert!(
            v.iter().all(|x| ["returns", "volume", "cap"]
                .iter()
                .all(|f| !x.expression.contains(f))),
            "{v:#?}"
        );
        assert!(
            v.iter()
                .any(|x| x.kind == "condition" && x.expression.contains("ts_std_dev(close, 5)")),
            "{v:#?}"
        );
        assert!(
            v.iter().any(|x| x.expression == "zscore(ts_delta(close, 5))"),
            "the outer rank swapped: {v:#?}"
        );
        assert!(
            v.iter().any(|x| x.expression.contains("ts_delta(close, 10)")),
            "another horizon"
        );
        // Keyword defaults are written out. ts_decay_linear (dense=false) is blacklisted from
        // creation, so this checks rank's own default (rate=2) on the kept inner operator instead.
        assert!(
            v.iter().any(|x| x.expression.contains("rate=2")),
            "keywords written: {v:#?}"
        );
        assert!(
            v.iter()
                .any(|x| x.why.starts_with("Z-score of x over the past d days")),
            "the account's own description: {v:#?}"
        );
        // Every operator used is one the account lists.
        let listed: HashSet<String> = c.operators.keys().cloned().collect();
        for x in &v {
            let report = pw_fx::check(&x.expression, &c, &CheckOptions::default());
            for op in report.analysis.unwrap().calls.keys() {
                assert!(listed.contains(op), "{op} is not listed: {}", x.expression);
            }
        }
        let hashes: HashSet<String> = v
            .iter()
            .filter_map(|x| pw_fx::canonical(&x.expression).map(|c| c.hash))
            .collect();
        assert_eq!(hashes.len(), v.len(), "no two the same");
        // An account without group operators gets no group variants.
        let mut fewer = c.clone();
        fewer.operators.retain(|k, _| !k.starts_with("group_"));
        assert!(
            variants("rank(ts_delta(close, 5))", &fewer, &HashMap::new())
                .iter()
                .all(|x| x.kind != "group")
        );
        // Assignments are kept; only the final expression is rewritten.
        let a = variants("m = ts_mean(returns, 10);\nrank(m)", &c, &HashMap::new());
        assert!(
            !a.is_empty()
                && a.iter()
                    .filter(|x| x.kind != "ablation")
                    .all(|x| x.expression.starts_with("m = ts_mean(returns, 10);")),
            "{a:#?}"
        );
        assert!(variants("rank(", &c, &HashMap::new()).is_empty());
        // Before the operators are fetched, nothing is guessed.
        assert!(variants("rank(ts_delta(close, 5))", &pw_fx::NoCatalog, &HashMap::new()).is_empty());
    }
}
