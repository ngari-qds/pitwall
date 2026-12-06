//! Research recipes for Python alphas (from the operator kit): directions with their ideas, the
//! roles that say which fields may fill an idea's placeholders, variants (windows scaled,
//! wrappers), operator grids, and the rules that turn results into the next round.
//!
//! An idea: `-rank(ts_delta(X, 5))` with `X` a price field, and why it should work. Ideas are
//! filled with the chosen fields (each idea starting on a different field), then varied, until
//! the number of new, distinct alphas asked for is reached.

use std::collections::HashSet;

use pw_fx::ast::{Expr, ExprKind, StmtKind};
use serde::{Deserialize, Serialize};

use crate::kit::{self, OpKind, PrepKind};

/// An idea as written in a direction: (expression, roles of its placeholders, why).
pub type IdeaRow = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
);

/// A research direction: what it is about, its usual settings and its ideas.
pub struct Direction {
    pub name: &'static str,
    pub about: &'static str,
    pub decay: u32,
    pub neutralization: &'static str,
    /// (expression, roles of its placeholders, why).
    pub ideas: &'static [IdeaRow],
}

/// The kit's directions.
pub const DIRECTIONS: &[Direction] = &[
    Direction {
        name: "reversion",
        about: "Short-term overreaction that tends to reverse.",
        decay: 3,
        neutralization: "MARKET",
        ideas: &[
            ("-rank(ts_delta(X, 5))", &[("X", "price")], "5-day move reverses"),
            (
                "-ts_zscore(X, 20)",
                &[("X", "dense")],
                "stretched against its own month",
            ),
            (
                "-rank(X / ts_mean(X, 20) - 1)",
                &[("X", "price")],
                "distance from the 20-day mean",
            ),
            (
                "-ts_rank(rank(returns), 5)",
                &[],
                "recent winners across stocks give back",
            ),
            (
                "-rank(ts_av_diff(X, 10)) * rank(volume / ts_mean(volume, 20))",
                &[("X", "price")],
                "reversal stronger on heavy volume",
            ),
            (
                "-group_neutralize(ts_zscore(X, 10), bucket(rank(cap), 10))",
                &[("X", "dense")],
                "reversion within size buckets",
            ),
            (
                "-group_rank(ts_delta(X, 5), G)",
                &[("X", "price"), ("G", "group")],
                "reversal against its own industry",
            ),
        ],
    },
    Direction {
        name: "momentum",
        about: "Medium-term trends that persist.",
        decay: 2,
        neutralization: "MARKET",
        ideas: &[
            (
                "rank(ts_sum(returns, 120) - ts_sum(returns, 20))",
                &[],
                "6-month momentum skipping the last month",
            ),
            ("ts_rank(X, 120)", &[("X", "dense")], "near its 6-month high"),
            ("rank(ts_returns(X, 60))", &[("X", "price")], "3-month return"),
            (
                "rank(ts_trend(X, 60) / ts_std_dev(X, 60))",
                &[("X", "dense")],
                "trend strength against noise",
            ),
            ("rank(ts_ir(returns, 60))", &[], "steady gains"),
            (
                "rank(ts_efficiency_ratio(X, 40)) * sign(ts_delta(X, 40))",
                &[("X", "price")],
                "clean trends only",
            ),
        ],
    },
    Direction {
        name: "volume",
        about: "Price and volume together, and liquidity.",
        decay: 4,
        neutralization: "MARKET",
        ideas: &[
            (
                "-ts_corr(rank(X), rank(Y), 10)",
                &[("X", "price"), ("Y", "volume")],
                "price-volume divergence",
            ),
            (
                "-rank(ts_delta(X, 3)) * rank(Y / ts_mean(Y, 20))",
                &[("X", "price"), ("Y", "volume")],
                "volume-confirmed reversal",
            ),
            (
                "-ts_corr(X, Y, 20)",
                &[("X", "price"), ("Y", "volume")],
                "raw price-volume correlation",
            ),
            (
                "-rank(ts_zscore(Y, 20))",
                &[("Y", "volume")],
                "abnormal attention fades",
            ),
        ],
    },
    Direction {
        name: "volatility",
        about: "The low-risk anomaly and volatility regimes.",
        decay: 4,
        neutralization: "MARKET",
        ideas: &[
            (
                "-rank(ts_std_dev(returns, 20))",
                &[],
                "low volatility does better",
            ),
            (
                "-rank(ts_std_dev(returns, 5) / ts_std_dev(returns, 60))",
                &[],
                "volatility spikes fade",
            ),
            (
                "-rank(ts_std_dev(X, 20) / ts_mean(abs(X), 20))",
                &[("X", "dense")],
                "unstable series",
            ),
            (
                "-rank(ts_skewness(returns, 60))",
                &[],
                "lottery-like stocks do worse",
            ),
        ],
    },
    Direction {
        name: "value",
        about: "Cheap against expensive: fundamentals scaled by size.",
        decay: 0,
        neutralization: "SECTOR",
        ideas: &[
            ("rank(X / cap)", &[("X", "fundamental")], "fundamental yield"),
            (
                "group_neutralize(rank(X / cap), bucket(rank(cap), 10))",
                &[("X", "fundamental")],
                "yield within size buckets",
            ),
            (
                "group_zscore(X / cap, G)",
                &[("X", "fundamental"), ("G", "group")],
                "cheap for its sector",
            ),
            (
                "ts_rank(X / cap, 250)",
                &[("X", "fundamental")],
                "cheap against its own history",
            ),
        ],
    },
    Direction {
        name: "quality",
        about: "Profitability, efficiency, balance-sheet strength.",
        decay: 0,
        neutralization: "SECTOR",
        ideas: &[
            (
                "rank(X / Y)",
                &[("X", "fundamental"), ("Y", "fundamental")],
                "a fundamental ratio",
            ),
            (
                "ts_zscore(X / Y, 250)",
                &[("X", "fundamental"), ("Y", "fundamental")],
                "the ratio improving",
            ),
            (
                "-rank(ts_std_dev(X, 250) / abs(ts_mean(X, 250)))",
                &[("X", "fundamental")],
                "stable fundamentals",
            ),
        ],
    },
    Direction {
        name: "growth",
        about: "Improving fundamentals.",
        decay: 0,
        neutralization: "SECTOR",
        ideas: &[
            (
                "rank(ts_delta(X, 63) / abs(ts_delay(X, 63)))",
                &[("X", "fundamental")],
                "quarterly growth",
            ),
            ("ts_rank(X, 250)", &[("X", "fundamental")], "at a yearly high"),
            (
                "rank(ts_trend(X, 120) / ts_mean(abs(X), 120))",
                &[("X", "fundamental")],
                "steady improvement",
            ),
        ],
    },
    Direction {
        name: "analyst",
        about: "Estimate revisions and analysts' sentiment.",
        decay: 2,
        neutralization: "SECTOR",
        ideas: &[
            (
                "rank(ts_delta(X, 22) / abs(ts_delay(X, 22)))",
                &[("X", "analyst")],
                "monthly revision",
            ),
            ("ts_zscore(X, 66)", &[("X", "analyst")], "estimate unusually high"),
            ("rank(ts_delta(X, 5))", &[("X", "analyst")], "fresh revisions"),
            (
                "group_neutralize(rank(ts_delta(X, 22)), bucket(rank(cap), 10))",
                &[("X", "analyst")],
                "revisions within size buckets",
            ),
        ],
    },
    Direction {
        name: "sentiment",
        about: "News, social and event data.",
        decay: 4,
        neutralization: "MARKET",
        ideas: &[
            ("rank(ts_mean(X, 5))", &[("X", "event")], "recent tone"),
            (
                "ts_decay_linear(rank(X), 10)",
                &[("X", "event")],
                "decaying sentiment",
            ),
            (
                "rank(ts_mean(X, 5) - ts_mean(X, 60))",
                &[("X", "event")],
                "sentiment shift",
            ),
            (
                "-rank(ts_mean(X, 3)) * rank(ts_std_dev(returns, 20))",
                &[("X", "event")],
                "overreaction in volatile names",
            ),
        ],
    },
    Direction {
        name: "model",
        about: "Vendor model scores and risk factors.",
        decay: 2,
        neutralization: "MARKET",
        ideas: &[
            ("rank(X)", &[("X", "model")], "the score as it is"),
            (
                "ts_rank(X, 60)",
                &[("X", "model")],
                "the score against its own history",
            ),
            (
                "ts_decay_linear(zscore(X), 10)",
                &[("X", "model")],
                "smoothed score",
            ),
        ],
    },
    Direction {
        name: "ml",
        about: "Clustering, PCA and Fourier denoising (ideas only Python can express).",
        decay: 3,
        neutralization: "MARKET",
        ideas: &[
            (
                "cluster_neutralize(-ts_mean(returns, 5), returns, d=60, k=20, refresh=20)",
                &[],
                "reversal against correlation peers",
            ),
            (
                "ts_pca_neutralize(-ts_delta(X, 5), returns, 60, 3)",
                &[("X", "price")],
                "reversal net of statistical factors",
            ),
            (
                "-rank(X - ts_fft_smooth(X, 60, 4))",
                &[("X", "dense")],
                "deviation from the smooth part",
            ),
            (
                "cluster_neutralize(rank(X), returns, d=60, k=20, refresh=20)",
                &[("X", "any")],
                "a field against its correlation peers",
            ),
        ],
    },
    Direction {
        name: "explore",
        about: "A first look at any dataset.",
        decay: 2,
        neutralization: "MARKET",
        ideas: &[
            ("rank(X)", &[("X", "any")], "level"),
            ("ts_rank(X, 60)", &[("X", "any")], "against its own history"),
            ("-rank(ts_delta(X, 5))", &[("X", "any")], "recent change reverses"),
            (
                "ts_zscore(X, 120)",
                &[("X", "any")],
                "unusual against its own history",
            ),
            (
                "group_neutralize(rank(X), bucket(rank(cap), 10))",
                &[("X", "any")],
                "level within size buckets",
            ),
            (
                "rank(ts_delta(X, 22))",
                &[("X", "any")],
                "monthly change continues",
            ),
        ],
    },
];

/// Wrappers that make a variant of an alpha (`E` is the alpha).
pub const WRAPPERS: &[(&str, &str)] = &[
    ("rank(E)", "ranked"),
    ("-(E)", "sign flipped"),
    ("ts_decay_linear(E, 5)", "smoothed (less turnover)"),
    (
        "group_neutralize(E, bucket(rank(cap), 10))",
        "neutral within size buckets",
    ),
    ("zscore(winsorize(E, std=3))", "winsorized z-score"),
    ("hump(E, 0.01)", "hump (less turnover)"),
    ("ts_mean(E, 3)", "3-day average"),
];

/// How windows are scaled for variants.
pub const WINDOW_FACTORS: &[f64] = &[0.5, 2.0, 1.5, 0.75, 3.0];

/// An idea to fill with fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Idea {
    pub expr: String,
    /// Placeholder → role (`price`, `dense`, `fundamental|analyst`, `any`…).
    #[serde(default)]
    pub roles: Vec<(String, String)>,
    #[serde(default)]
    pub why: String,
    /// `direction:momentum`, `yours`, `compose`, `refine`, `variant`…
    #[serde(default)]
    pub origin: String,
    /// The direction's usual decay and neutralization, when it has them.
    #[serde(default)]
    pub decay: Option<u32>,
    #[serde(default)]
    pub neutralization: Option<String>,
}

/// A direction's ideas.
pub fn direction_ideas(name: &str) -> Option<Vec<Idea>> {
    let d = DIRECTIONS
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(name.trim()))?;
    Some(
        d.ideas
            .iter()
            .map(|(e, roles, why)| Idea {
                expr: (*e).into(),
                roles: roles.iter().map(|(p, r)| ((*p).into(), (*r).into())).collect(),
                why: (*why).into(),
                origin: format!("direction:{}", d.name),
                decay: Some(d.decay),
                neutralization: Some(d.neutralization.into()),
            })
            .collect(),
    )
}

/// Every alpha an operator grid makes: each start (`X`, `X / Y`) through one choice per layer,
/// `_` standing for what comes in (`rank(_)`, `ts_rank(_, 20)`, `-_`).
pub fn compose(starts: &[String], layers: &[Vec<String>]) -> Vec<String> {
    let mut out: Vec<String> = starts.to_vec();
    for layer in layers {
        let mut next = Vec::new();
        for e in &out {
            for pat in layer {
                next.push(fill_underscore(pat, e));
            }
        }
        out = next;
    }
    let mut seen = HashSet::new();
    out.retain(|e| seen.insert(e.replace(' ', "")));
    out
}

/// `_` (a name of its own) replaced by `(e)`.
fn fill_underscore(pat: &str, e: &str) -> String {
    let chars: Vec<char> = pat.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let word = |k: Option<&char>| k.is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '.');
        if *c == '_' && !word(i.checked_sub(1).and_then(|j| chars.get(j))) && !word(chars.get(i + 1)) {
            if pat.trim() == "_" || !needs_brackets(e) {
                out.push_str(e);
            } else {
                out.push('(');
                out.push_str(e);
                out.push(')');
            }
        } else {
            out.push(*c);
        }
    }
    out
}

/// Whether an expression has an operator outside brackets (`a + b`, `-x`), so it needs brackets
/// to stay whole inside another.
fn needs_brackets(e: &str) -> bool {
    let mut depth = 0i32;
    for (i, c) in e.trim().chars().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '*' | '/' | '<' | '>' | '=' | '&' | '|' | '?' | ':' | ' ' if depth == 0 => return true,
            '-' if depth == 0 && i > 0 => return true,
            '-' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// The wrappers around an alpha.
pub fn wrapper_variants(expr: &str) -> Vec<(String, String)> {
    WRAPPERS
        .iter()
        .map(|(w, why)| (w.replace('E', &format!("({expr})")), (*why).to_string()))
        .collect()
}

/// The alpha with every time-series window scaled by each factor (2 to 250 days), keeping the
/// rest of its text as written.
pub fn window_variants(expr: &str, factors: &[f64]) -> Vec<(String, String)> {
    let parsed = pw_fx::parse(expr);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return Vec::new();
    }
    let lib = kit::library();
    let mut sites: Vec<(usize, usize, f64)> = Vec::new();
    fn walk(e: &Expr, lib: &kit::Library, sites: &mut Vec<(usize, usize, f64)>) {
        match &e.kind {
            ExprKind::Call { callee, args } => {
                if let Some(sp) = lib.spec(&callee.name).filter(|s| s.kind == OpKind::Ts) {
                    let window = "d";
                    let at = sp.pos_params.iter().position(|p| p == window);
                    let positional: Vec<&pw_fx::ast::Arg> =
                        args.iter().filter(|a| a.name.is_none()).collect();
                    let mut target = at.and_then(|i| positional.get(i).map(|a| &a.value));
                    if let Some(a) = args
                        .iter()
                        .find(|a| a.name.as_ref().is_some_and(|n| n.name == window))
                    {
                        target = Some(&a.value);
                    }
                    if let Some(t) = target
                        && let ExprKind::Number { value, .. } = t.kind
                    {
                        sites.push((t.span.start, t.span.end, value));
                    }
                }
                args.iter().for_each(|a| walk(&a.value, lib, sites));
            }
            ExprKind::Unary { expr, .. } => walk(expr, lib, sites),
            ExprKind::Binary { lhs, rhs, .. } => {
                walk(lhs, lib, sites);
                walk(rhs, lib, sites);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                walk(cond, lib, sites);
                walk(then, lib, sites);
                walk(otherwise, lib, sites);
            }
            _ => {}
        }
    }
    for st in &parsed.program.stmts {
        match &st.kind {
            StmtKind::Assign { value, .. } => walk(value, lib, &mut sites),
            StmtKind::Expr(e) => walk(e, lib, &mut sites),
            StmtKind::Error => {}
        }
    }
    if sites.is_empty() {
        return Vec::new();
    }
    sites.sort_by_key(|s| s.0);
    let mut out = Vec::new();
    for f in factors {
        let mut text = String::new();
        let mut last = 0;
        let mut changed = false;
        for (start, end, v) in &sites {
            let new = ((v * f).round() as i64).clamp(2, 250);
            if new != *v as i64 {
                changed = true;
            }
            text.push_str(&expr[last..*start]);
            text.push_str(&new.to_string());
            last = *end;
        }
        text.push_str(&expr[last..]);
        if changed && !out.iter().any(|(t, _)| *t == text) {
            out.push((text, format!("windows ×{f}")));
        }
    }
    out
}

/// A field that can fill a placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolField {
    pub id: String,
    pub kind: PrepKind,
    /// Researchers using it, when known.
    #[serde(default)]
    pub user_count: Option<i64>,
}

/// The fields a role allows: a kind (`price`), several (`fundamental|analyst`), a set (`dense`
/// = price, volume, returns, model, other; `slow` = fundamental, analyst, sparse), `group` (group
/// labels: sector, industry…) or `any` (any field but a group label).
pub fn fields_for_role<'a>(role: &str, pool: &'a [PoolField]) -> Vec<&'a PoolField> {
    let role = role.trim().to_ascii_lowercase();
    if role.is_empty() || role == "any" {
        return pool.iter().filter(|f| f.kind != PrepKind::Group).collect();
    }
    let mut kinds: HashSet<PrepKind> = HashSet::new();
    for k in role.split('|') {
        match k.trim() {
            "dense" => kinds.extend([
                PrepKind::Price,
                PrepKind::Volume,
                PrepKind::Returns,
                PrepKind::Model,
                PrepKind::Other,
            ]),
            "slow" => kinds.extend([PrepKind::Fundamental, PrepKind::Analyst, PrepKind::Sparse]),
            "group" => {
                kinds.insert(PrepKind::Group);
            }
            "price" => {
                kinds.insert(PrepKind::Price);
            }
            "volume" => {
                kinds.insert(PrepKind::Volume);
            }
            "returns" => {
                kinds.insert(PrepKind::Returns);
            }
            "fundamental" => {
                kinds.insert(PrepKind::Fundamental);
            }
            "analyst" => {
                kinds.insert(PrepKind::Analyst);
            }
            "event" => {
                kinds.insert(PrepKind::Event);
            }
            "model" => {
                kinds.insert(PrepKind::Model);
            }
            "sparse" => {
                kinds.insert(PrepKind::Sparse);
            }
            "other" => {
                kinds.insert(PrepKind::Other);
            }
            _ => {}
        }
    }
    pool.iter().filter(|f| kinds.contains(&f.kind)).collect()
}

/// One alpha to compile: an idea's expression with its placeholders bound to fields.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub expr: String,
    pub bindings: Vec<(String, String)>,
    pub why: String,
    pub origin: String,
    pub decay: Option<u32>,
    pub neutralization: Option<String>,
}

/// Ideas filled with the pool's fields, round-robin over the ideas so early candidates use many
/// different ideas and fields; then, until `want` are produced, window variants and wrappers of
/// the ideas. `keep` decides whether a candidate counts (it compiles, is new…).
pub fn candidates(
    ideas: &[Idea],
    pool: &[PoolField],
    want: usize,
    keep: &mut dyn FnMut(&Candidate) -> bool,
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut take = |c: Candidate, out: &mut Vec<Candidate>| {
        let key = format!("{}|{:?}", c.expr.replace(' ', ""), c.bindings);
        if out.len() < want && seen.insert(key) && keep(&c) {
            out.push(c);
        }
    };
    // Level 0: the ideas themselves; then their window variants; then their wrappers.
    let mut levels: Vec<Vec<Idea>> = vec![ideas.to_vec(), Vec::new(), Vec::new()];
    for i in ideas {
        for (e, why) in window_variants(&i.expr, WINDOW_FACTORS) {
            levels[1].push(Idea {
                expr: e,
                why: format!("{} ({why})", i.why),
                origin: "variant".into(),
                ..i.clone()
            });
        }
        for (e, why) in wrapper_variants(&i.expr) {
            levels[2].push(Idea {
                expr: e,
                why: format!("{} ({why})", i.why),
                origin: "variant".into(),
                ..i.clone()
            });
        }
    }
    for level in levels {
        let mut streams: Vec<Box<dyn Iterator<Item = Candidate>>> = level
            .iter()
            .enumerate()
            .map(|(k, idea)| Box::new(bindings_for(idea, pool, k)) as Box<dyn Iterator<Item = Candidate>>)
            .collect();
        // Round-robin over the ideas.
        while out.len() < want && !streams.is_empty() {
            let mut alive = Vec::new();
            for mut s in streams {
                if let Some(c) = s.next() {
                    take(c, &mut out);
                    alive.push(s);
                }
            }
            streams = alive;
        }
        if out.len() >= want {
            break;
        }
    }
    out
}

/// An idea's placeholders bound to fields of their roles: each idea starts on a different field
/// (`offset`), and combinations walk the diagonal so early ones use different fields.
fn bindings_for(idea: &Idea, pool: &[PoolField], offset: usize) -> impl Iterator<Item = Candidate> {
    let phs = kit::placeholders(&idea.expr);
    let mut lists: Vec<Vec<String>> = Vec::new();
    for ph in &phs {
        let role = idea
            .roles
            .iter()
            .find(|(p, _)| p == ph)
            .map(|(_, r)| r.as_str())
            .unwrap_or("any");
        let mut l: Vec<String> = fields_for_role(role, pool)
            .into_iter()
            .map(|f| f.id.clone())
            .collect();
        if !l.is_empty() {
            let k = offset % l.len();
            l.rotate_left(k);
        }
        lists.push(l);
    }
    let empty = lists.iter().any(Vec::is_empty);
    let total: usize = if phs.is_empty() {
        1
    } else if empty {
        0
    } else {
        lists.iter().map(Vec::len).product::<usize>().min(100_000)
    };
    let idea = idea.clone();
    (0..total).filter_map(move |k| {
        let mut rem = k;
        let mut combo = Vec::new();
        let first_idx = k % lists.first().map_or(1, Vec::len).max(1);
        for (i, l) in lists.iter().enumerate() {
            let n = l.len();
            let idx = rem % n;
            rem /= n;
            // Shift the later ones by the first index, so the first pass walks the diagonal.
            let at = if i == 0 { idx } else { (idx + first_idx) % n };
            combo.push(l[at].clone());
        }
        let distinct: HashSet<&String> = combo.iter().collect();
        if distinct.len() < combo.len() {
            return None;
        }
        Some(Candidate {
            expr: idea.expr.clone(),
            bindings: phs.iter().cloned().zip(combo).collect(),
            why: idea.why.clone(),
            origin: idea.origin.clone(),
            decay: idea.decay,
            neutralization: idea.neutralization.clone(),
        })
    })
}

/// A finished simulation, for refining.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Result {
    /// The expression with its fields filled in.
    pub resolved: String,
    pub sharpe: Option<f64>,
    pub turnover: Option<f64>,
}

/// The next round from the best results (by |Sharpe|): a reliably wrong one flipped, a fast one
/// smoothed or held with hump, each made neutral within size buckets, and its windows halved and
/// doubled.
pub fn refine(results: &[Result], top: usize, min_sharpe: f64) -> Vec<Idea> {
    let mut best: Vec<&Result> = results.iter().filter(|r| r.sharpe.is_some()).collect();
    best.sort_by(|a, b| {
        b.sharpe
            .unwrap_or(0.0)
            .abs()
            .partial_cmp(&a.sharpe.unwrap_or(0.0).abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut ideas = Vec::new();
    let idea = |expr: String, why: String| Idea {
        expr,
        roles: Vec::new(),
        why,
        origin: "refine".into(),
        decay: None,
        neutralization: None,
    };
    for r in best.into_iter().take(top) {
        let (sh, to) = (r.sharpe.unwrap_or(0.0), r.turnover.unwrap_or(0.0));
        let mut e = r.resolved.clone();
        if sh < -min_sharpe {
            e = format!("-({e})");
            ideas.push(idea(e.clone(), format!("flipped: Sharpe was {sh:.2}")));
        } else {
            ideas.push(idea(e.clone(), format!("the base, Sharpe {:.2}", sh.abs())));
        }
        if to > 0.4 {
            ideas.push(idea(
                format!("ts_decay_linear({e}, 5)"),
                format!("turnover {:.0}% is too high", to * 100.0),
            ));
            ideas.push(idea(
                format!("hump({e}, 0.01)"),
                format!("turnover {:.0}% is too high", to * 100.0),
            ));
        }
        ideas.push(idea(
            format!("group_neutralize({e}, bucket(rank(cap), 10))"),
            "neutral within size buckets".into(),
        ));
        for (v, why) in window_variants(&e, &[0.5, 2.0]) {
            ideas.push(idea(v, why));
        }
    }
    ideas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool() -> Vec<PoolField> {
        [
            "close",
            "vwap",
            "volume",
            "fnd6_sales",
            "fnd6_assets",
            "anl4_eps",
            "nws12_sentiment",
            "mdl175_score",
        ]
        .iter()
        .map(|id| PoolField {
            id: (*id).into(),
            kind: kit::FieldPrep::infer(id, None).kind,
            user_count: None,
        })
        .collect()
    }

    #[test]
    fn every_direction_idea_compiles_with_fields_of_its_roles() {
        let pool = pool();
        for d in DIRECTIONS {
            let ideas = direction_ideas(d.name).unwrap();
            let mut keep = |c: &Candidate| {
                let opts = kit::Options {
                    bindings: c.bindings.iter().cloned().collect(),
                    ..kit::Options::default()
                };
                kit::compile(&c.expr, &opts).is_ok()
            };
            let got = candidates(&ideas, &pool, 4, &mut keep);
            assert!(!got.is_empty(), "{}: nothing compiled", d.name);
        }
        assert_eq!(
            fields_for_role("event", &pool[..6]).len(),
            0,
            "no news data, no sentiment ideas"
        );
        assert_eq!(fields_for_role("slow", &pool).len(), 3);
    }

    #[test]
    fn the_target_count_is_reached_with_variants_and_without_repeats() {
        let pool = pool();
        let ideas = direction_ideas("reversion").unwrap();
        let mut keep = |_: &Candidate| true;
        let got = candidates(&ideas, &pool, 60, &mut keep);
        assert_eq!(got.len(), 60);
        let distinct: HashSet<String> = got
            .iter()
            .map(|c| format!("{}|{:?}", c.expr, c.bindings))
            .collect();
        assert_eq!(distinct.len(), 60);
        assert!(
            got.iter().any(|c| c.origin == "variant"),
            "variants fill the count"
        );
        // The first few use different ideas.
        let first: HashSet<&str> = got.iter().take(4).map(|c| c.expr.as_str()).collect();
        assert_eq!(first.len(), 4);
    }

    #[test]
    fn grids_windows_wrappers_and_refinements() {
        let g = compose(
            &["X".into()],
            &[
                vec!["rank(_)".into(), "zscore(_)".into()],
                vec!["ts_rank(_, 20)".into()],
                vec!["_".into(), "-_".into()],
            ],
        );
        assert_eq!(
            g,
            [
                "ts_rank(rank(X), 20)",
                "-ts_rank(rank(X), 20)",
                "ts_rank(zscore(X), 20)",
                "-ts_rank(zscore(X), 20)"
            ]
        );
        assert_eq!(
            compose(&["X / Y".into()], &[vec!["rank(_)".into()], vec!["-_".into()]]),
            ["-rank((X / Y))"]
        );
        let w = window_variants("ts_mean(close, 20) - ts_rank(volume, d=10)", &[0.5, 2.0]);
        assert_eq!(w[0].0, "ts_mean(close, 10) - ts_rank(volume, d=5)");
        assert_eq!(w[1].0, "ts_mean(close, 40) - ts_rank(volume, d=20)");
        assert_eq!(wrapper_variants("x").len(), WRAPPERS.len());
        let next = refine(
            &[
                Result {
                    resolved: "rank(ts_delta(close, 5))".into(),
                    sharpe: Some(-1.4),
                    turnover: Some(0.6),
                },
                Result {
                    resolved: "rank(volume)".into(),
                    sharpe: Some(0.2),
                    turnover: Some(0.1),
                },
            ],
            1,
            0.5,
        );
        assert_eq!(
            next[0].expr, "-(rank(ts_delta(close, 5)))",
            "a reliably wrong sign is flipped"
        );
        assert!(
            next.iter().any(|i| i.expr.starts_with("hump(")),
            "fast ones are held"
        );
        assert!(next.iter().all(|i| !i.expr.contains("volume")), "only the best");
    }
}
