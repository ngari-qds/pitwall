//! Fast Expression → Python, by rules: the expression's tree written as a BRAIN Python alpha whose
//! every node is a history array (days × instruments) built from the fields' read-only arrays, so
//! time-series operators look back the way BRAIN's do; today's row is returned as float32. Only
//! operators with a known meaning are translated; anything else is named, so the AI Engineer (or
//! you) can take over. The result is checked like any Python alpha before it is offered.

use std::collections::BTreeSet;

use pw_fx::ast::{BinOp, Expr, ExprKind, StmtKind, UnaryOp};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Translation {
    /// The Python alpha, when every operator could be translated.
    pub code: Option<String>,
    /// Days of history it needs (the deepest look back of nested windows, plus one).
    pub lookback: u32,
    /// The data fields it reads.
    pub fields: Vec<String>,
    /// Operators (or constructs) the rules cannot translate.
    pub unsupported: Vec<String>,
    /// Keyword arguments set to something other than their default, which the rules leave out.
    pub notes: Vec<String>,
}

/// Group fields: these fallback rules have no group operators (the operator kit, tried first, has
/// them; Python alphas read group fields like any other).
const GROUPS: &[&str] = &[
    "industry",
    "subindustry",
    "sector",
    "market",
    "country",
    "exchange",
    "currency",
];

/// Helpers the code may use: each one's Python, emitted only when used.
const HELPERS: &[(&str, &str)] = &[
    (
        "_h",
        "def _h(x):\n    \"\"\"A field's history (days x instruments) as float64.\"\"\"\n    return np.asarray(x, dtype=np.float64)\n",
    ),
    (
        "_roll",
        "def _roll(x, d, f):\n    \"\"\"f over the window of d days ending at each day; NaN where fewer days exist.\"\"\"\n    x = np.asarray(x, dtype=np.float64)\n    d = max(1, int(d))\n    out = np.full(x.shape, np.nan)\n    for t in range(d - 1, x.shape[0]):\n        out[t] = f(x[t - d + 1:t + 1])\n    return out\n",
    ),
    (
        "_nmean",
        "def _nmean(w):\n    n = np.sum(~np.isnan(w), axis=0)\n    return np.where(n > 0, np.nansum(w, axis=0) / np.maximum(n, 1), np.nan)\n",
    ),
    (
        "_nstd",
        "def _nstd(w):\n    m = _nmean(w)\n    n = np.sum(~np.isnan(w), axis=0)\n    v = np.nansum((w - m) ** 2, axis=0) / np.maximum(n - 1, 1)\n    return np.where(n > 1, np.sqrt(v), np.nan)\n",
    ),
    (
        "_ts_mean",
        "def _ts_mean(x, d):\n    return _roll(x, d, _nmean)\n",
    ),
    (
        "_ts_sum",
        "def _ts_sum(x, d):\n    return _roll(x, d, lambda w: np.where(np.all(np.isnan(w), axis=0), np.nan, np.nansum(w, axis=0)))\n",
    ),
    (
        "_ts_std_dev",
        "def _ts_std_dev(x, d):\n    return _roll(x, d, _nstd)\n",
    ),
    (
        "_ts_max",
        "def _ts_max(x, d):\n    return _roll(x, d, lambda w: np.where(np.all(np.isnan(w), axis=0), np.nan, np.nanmax(np.where(np.isnan(w), -np.inf, w), axis=0)))\n",
    ),
    (
        "_ts_min",
        "def _ts_min(x, d):\n    return _roll(x, d, lambda w: np.where(np.all(np.isnan(w), axis=0), np.nan, np.nanmin(np.where(np.isnan(w), np.inf, w), axis=0)))\n",
    ),
    (
        "_ts_delay",
        "def _ts_delay(x, d):\n    x = np.asarray(x, dtype=np.float64)\n    d = int(d)\n    out = np.full(x.shape, np.nan)\n    if d < x.shape[0]:\n        out[d:] = x[:x.shape[0] - d]\n    return out\n",
    ),
    (
        "_ts_delta",
        "def _ts_delta(x, d):\n    return np.asarray(x, dtype=np.float64) - _ts_delay(x, d)\n",
    ),
    (
        "_ts_zscore",
        "def _ts_zscore(x, d):\n    s = _ts_std_dev(x, d)\n    return np.where(s > 0, (np.asarray(x, dtype=np.float64) - _ts_mean(x, d)) / np.where(s > 0, s, 1), np.nan)\n",
    ),
    (
        "_ts_rank",
        "def _ts_rank(x, d):\n    \"\"\"Where today stands in its window, from 0 (lowest) to 1 (highest).\"\"\"\n    def last(w):\n        n = np.sum(~np.isnan(w), axis=0)\n        below = np.sum(w < w[-1], axis=0)\n        return np.where((n > 1) & ~np.isnan(w[-1]), below / np.maximum(n - 1, 1), np.nan)\n    return _roll(x, d, last)\n",
    ),
    (
        "_ts_decay_linear",
        "def _ts_decay_linear(x, d):\n    def f(w):\n        k = np.arange(1, w.shape[0] + 1, dtype=np.float64)[:, None] * ~np.isnan(w)\n        s = np.sum(k, axis=0)\n        return np.where(s > 0, np.nansum(np.nan_to_num(w) * k, axis=0) / np.where(s > 0, s, 1), np.nan)\n    return _roll(x, d, f)\n",
    ),
    (
        "_ts_scale",
        "def _ts_scale(x, d):\n    lo, hi = _ts_min(x, d), _ts_max(x, d)\n    return np.where(hi > lo, (np.asarray(x, dtype=np.float64) - lo) / np.where(hi > lo, hi - lo, 1), np.nan)\n",
    ),
    (
        "_ts_corr",
        "def _ts_corr(x, y, d):\n    x = np.asarray(x, dtype=np.float64) + 0 * np.asarray(y, dtype=np.float64)\n    y = np.asarray(y, dtype=np.float64) + 0 * x\n    mx, my = _ts_mean(x, d), _ts_mean(y, d)\n    cov = _ts_mean(x * y, d) - mx * my\n    sx = np.sqrt(np.maximum(_ts_mean(x * x, d) - mx * mx, 0))\n    sy = np.sqrt(np.maximum(_ts_mean(y * y, d) - my * my, 0))\n    return np.where((sx > 0) & (sy > 0), cov / np.where(sx * sy > 0, sx * sy, 1), np.nan)\n",
    ),
    (
        "_ts_covariance",
        "def _ts_covariance(x, y, d):\n    x = np.asarray(x, dtype=np.float64) + 0 * np.asarray(y, dtype=np.float64)\n    y = np.asarray(y, dtype=np.float64) + 0 * x\n    return _ts_mean(x * y, d) - _ts_mean(x, d) * _ts_mean(y, d)\n",
    ),
    (
        "_rank",
        "def _rank(x):\n    \"\"\"Each day's cross-sectional rank, from 0 to 1 (NaN stays NaN).\"\"\"\n    x = np.atleast_2d(np.asarray(x, dtype=np.float64))\n    out = np.full(x.shape, np.nan)\n    for t in range(x.shape[0]):\n        ok = ~np.isnan(x[t])\n        n = int(ok.sum())\n        if n > 1:\n            order = np.argsort(np.argsort(x[t][ok], kind='stable'), kind='stable')\n            out[t][ok] = order / (n - 1)\n        elif n == 1:\n            out[t][ok] = 0.5\n    return out\n",
    ),
    (
        "_zscore",
        "def _zscore(x):\n    x = np.atleast_2d(np.asarray(x, dtype=np.float64))\n    m = np.nanmean(np.where(np.isnan(x), np.nan, x), axis=1, keepdims=True) if x.size else x\n    s = np.nanstd(x, axis=1, keepdims=True)\n    return np.where(s > 0, (x - m) / np.where(s > 0, s, 1), np.nan)\n",
    ),
    (
        "_scale",
        "def _scale(x):\n    x = np.atleast_2d(np.asarray(x, dtype=np.float64))\n    s = np.nansum(np.abs(x), axis=1, keepdims=True)\n    return np.where(s > 0, x / np.where(s > 0, s, 1), np.nan)\n",
    ),
    (
        "_normalize",
        "def _normalize(x):\n    x = np.atleast_2d(np.asarray(x, dtype=np.float64))\n    return x - np.nanmean(x, axis=1, keepdims=True)\n",
    ),
    (
        "_where",
        "def _where(c, a, b):\n    c = np.asarray(c, dtype=np.float64)\n    return np.where(np.isnan(c), np.nan, np.where(c > 0, a, b))\n",
    ),
    (
        "_cmp",
        "def _cmp(v, a, b):\n    a = np.asarray(a, dtype=np.float64)\n    b = np.asarray(b, dtype=np.float64)\n    return np.where(np.isnan(a) | np.isnan(b), np.nan, v.astype(np.float64))\n",
    ),
];

/// Helpers that use other helpers.
fn needs(helper: &str) -> &'static [&'static str] {
    match helper {
        "_ts_mean" => &["_roll", "_nmean"],
        "_ts_sum" | "_ts_max" | "_ts_min" | "_ts_rank" | "_ts_decay_linear" => &["_roll"],
        "_ts_std_dev" => &["_roll", "_nstd", "_nmean"],
        "_nstd" => &["_nmean"],
        "_ts_delta" => &["_ts_delay"],
        "_ts_zscore" => &["_ts_std_dev", "_ts_mean", "_roll", "_nstd", "_nmean"],
        "_ts_scale" => &["_ts_min", "_ts_max", "_roll"],
        "_ts_corr" | "_ts_covariance" => &["_ts_mean", "_roll", "_nmean"],
        _ => &[],
    }
}

struct Ctx {
    used: BTreeSet<&'static str>,
    fields: Vec<String>,
    locals: BTreeSet<String>,
    unsupported: BTreeSet<String>,
    notes: Vec<String>,
}

impl Ctx {
    fn helper(&mut self, name: &'static str) -> &'static str {
        self.used.insert(name);
        for n in needs(name) {
            self.used.insert(n);
        }
        name
    }
}

/// An argument that must be a whole number (a window).
fn window(e: &Expr) -> Option<u32> {
    match &e.kind {
        ExprKind::Number { value, .. } if *value >= 1.0 && value.fract() == 0.0 => Some(*value as u32),
        _ => None,
    }
}

/// `expr` in Python, and the days of history it needs.
fn emit(e: &Expr, c: &mut Ctx) -> (String, u32) {
    match &e.kind {
        ExprKind::Number { value, .. } => (format!("{value:?}"), 1),
        ExprKind::Ident(name) => {
            if c.locals.contains(name) {
                return (name.clone(), 1);
            }
            if GROUPS.contains(&name.to_ascii_lowercase().as_str()) {
                c.unsupported.insert(format!(
                    "the group `{name}` (these rules have no group operators)"
                ));
                return ("np.nan".into(), 1);
            }
            if !c.fields.contains(name) {
                c.fields.push(name.clone());
            }
            (format!("{}(data.{name})", c.helper("_h")), 1)
        }
        ExprKind::Unary { op, expr } => {
            let (x, d) = emit(expr, c);
            match op {
                UnaryOp::Neg => (format!("(-{x})"), d),
                UnaryOp::Plus => (x, d),
                UnaryOp::Not => (
                    format!("np.where(np.isnan({x}), np.nan, ({x}) <= 0).astype(np.float64)"),
                    d,
                ),
            }
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let (a, da) = emit(lhs, c);
            let (b, db) = emit(rhs, c);
            let d = da.max(db);
            let text = match op {
                BinOp::Add => format!("({a} + {b})"),
                BinOp::Sub => format!("({a} - {b})"),
                BinOp::Mul => format!("({a} * {b})"),
                BinOp::Div => format!("({a} / {b})"),
                BinOp::And => format!("{}(({a} > 0) & ({b} > 0), {a}, {b})", c.helper("_cmp")),
                BinOp::Or => format!("{}(({a} > 0) | ({b} > 0), {a}, {b})", c.helper("_cmp")),
                other => format!("{}(({a}) {} ({b}), {a}, {b})", c.helper("_cmp"), other.symbol()),
            };
            (text, d)
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            let (k, dk) = emit(cond, c);
            let (a, da) = emit(then, c);
            let (b, db) = emit(otherwise, c);
            (
                format!("{}({k}, {a}, {b})", c.helper("_where")),
                dk.max(da).max(db),
            )
        }
        ExprKind::Call { callee, args } => call(&callee.name, args, c),
        ExprKind::Str { .. } | ExprKind::Member { .. } | ExprKind::Error => {
            c.unsupported.insert("a string or member access".into());
            ("np.nan".into(), 1)
        }
    }
}

fn call(name: &str, args: &[pw_fx::ast::Arg], c: &mut Ctx) -> (String, u32) {
    let positional: Vec<&Expr> = args
        .iter()
        .filter(|a| a.name.is_none())
        .map(|a| &a.value)
        .collect();
    for a in args.iter().filter(|a| a.name.is_some()) {
        let key = a.name.as_ref().map(|n| n.name.as_str()).unwrap_or_default();
        // Keyword arguments at their documented default change nothing here.
        let default = pw_fx::catalog::builtin_signature(name)
            .and_then(|s| s.params.into_iter().find(|p| p.name == key))
            .filter(|p| p.literal_default())
            .and_then(|p| p.default);
        let given = match &a.value.kind {
            ExprKind::Number { raw, .. } => raw.clone(),
            ExprKind::Ident(s) => s.clone(),
            _ => String::new(),
        };
        if default.as_deref().is_none_or(|d| !d.eq_ignore_ascii_case(&given)) {
            c.notes.push(format!(
                "{name}'s {key}={given} is not translated; the default behaviour is used"
            ));
        }
    }
    let one = |c: &mut Ctx, helper: &'static str| -> (String, u32) {
        let (x, d) = positional
            .first()
            .map(|e| emit(e, c))
            .unwrap_or(("np.nan".into(), 1));
        (format!("{}({x})", c.helper(helper)), d)
    };
    let ts = |c: &mut Ctx, helper: &'static str, extra: u32| -> (String, u32) {
        let (x, d) = positional
            .first()
            .map(|e| emit(e, c))
            .unwrap_or(("np.nan".into(), 1));
        match positional.get(1).and_then(|w| window(w)) {
            Some(w) => (format!("{}({x}, {w})", c.helper(helper)), d + w - 1 + extra),
            None => {
                c.unsupported
                    .insert(format!("{name} without a whole-number window"));
                ("np.nan".into(), d)
            }
        }
    };
    let elementwise = |c: &mut Ctx, f: &str| -> (String, u32) {
        let (x, d) = positional
            .first()
            .map(|e| emit(e, c))
            .unwrap_or(("np.nan".into(), 1));
        (format!("{f}({x})"), d)
    };
    match name {
        "rank" => one(c, "_rank"),
        "zscore" => one(c, "_zscore"),
        "scale" => one(c, "_scale"),
        "normalize" => one(c, "_normalize"),
        "ts_mean" => ts(c, "_ts_mean", 0),
        "ts_sum" => ts(c, "_ts_sum", 0),
        "ts_std_dev" => ts(c, "_ts_std_dev", 0),
        "ts_max" => ts(c, "_ts_max", 0),
        "ts_min" => ts(c, "_ts_min", 0),
        "ts_rank" => ts(c, "_ts_rank", 0),
        "ts_zscore" => ts(c, "_ts_zscore", 0),
        "ts_decay_linear" => ts(c, "_ts_decay_linear", 0),
        "ts_scale" => ts(c, "_ts_scale", 0),
        "ts_delay" | "delay" => ts(c, "_ts_delay", 1),
        "ts_delta" | "delta" => ts(c, "_ts_delta", 1),
        "ts_av_diff" => {
            let (x, d) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            match positional.get(1).and_then(|w| window(w)) {
                Some(w) => (format!("({x} - {}({x}, {w}))", c.helper("_ts_mean")), d + w - 1),
                None => {
                    c.unsupported
                        .insert("ts_av_diff without a whole-number window".into());
                    ("np.nan".into(), d)
                }
            }
        }
        "ts_corr" | "ts_covariance" => {
            let helper = if name == "ts_corr" {
                "_ts_corr"
            } else {
                "_ts_covariance"
            };
            let (x, dx) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            let (y, dy) = positional
                .get(1)
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            match positional.get(2).and_then(|w| window(w)) {
                Some(w) => (format!("{}({x}, {y}, {w})", c.helper(helper)), dx.max(dy) + w - 1),
                None => {
                    c.unsupported
                        .insert(format!("{name} without a whole-number window"));
                    ("np.nan".into(), dx.max(dy))
                }
            }
        }
        "abs" => elementwise(c, "np.abs"),
        "log" => elementwise(c, "np.log"),
        "sqrt" => elementwise(c, "np.sqrt"),
        "sign" => elementwise(c, "np.sign"),
        "inverse" => {
            let (x, d) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            (format!("(1.0 / {x})"), d)
        }
        "reverse" => {
            let (x, d) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            (format!("(-{x})"), d)
        }
        "s_log_1p" => {
            let (x, d) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            (format!("(np.sign({x}) * np.log1p(np.abs({x})))"), d)
        }
        "is_nan" => {
            let (x, d) = positional
                .first()
                .map(|e| emit(e, c))
                .unwrap_or(("np.nan".into(), 1));
            (format!("np.isnan({x}).astype(np.float64)"), d)
        }
        "add" | "subtract" | "multiply" | "divide" | "max" | "min" | "power" | "signed_power" => {
            let parts: Vec<(String, u32)> = positional.iter().map(|e| emit(e, c)).collect();
            let d = parts.iter().map(|p| p.1).max().unwrap_or(1);
            let xs: Vec<String> = parts.into_iter().map(|p| p.0).collect();
            let fold = |sep: &str| format!("({})", xs.join(sep));
            let text = match name {
                "add" => fold(" + "),
                "subtract" => fold(" - "),
                "multiply" => fold(" * "),
                "divide" => fold(" / "),
                "max" => xs
                    .iter()
                    .skip(1)
                    .fold(xs.first().cloned().unwrap_or_default(), |acc, x| {
                        format!("np.fmax({acc}, {x})")
                    }),
                "min" => xs
                    .iter()
                    .skip(1)
                    .fold(xs.first().cloned().unwrap_or_default(), |acc, x| {
                        format!("np.fmin({acc}, {x})")
                    }),
                "power" => format!(
                    "np.power({}, {})",
                    xs.first().cloned().unwrap_or_default(),
                    xs.get(1).cloned().unwrap_or("1.0".into())
                ),
                _ => {
                    let (x, p) = (
                        xs.first().cloned().unwrap_or_default(),
                        xs.get(1).cloned().unwrap_or("1.0".into()),
                    );
                    format!("(np.sign({x}) * np.power(np.abs({x}), {p}))")
                }
            };
            (text, d)
        }
        "if_else" => {
            let parts: Vec<(String, u32)> = positional.iter().map(|e| emit(e, c)).collect();
            let d = parts.iter().map(|p| p.1).max().unwrap_or(1);
            let get = |i: usize| parts.get(i).map(|p| p.0.clone()).unwrap_or("np.nan".into());
            (
                format!("{}({}, {}, {})", c.helper("_where"), get(0), get(1), get(2)),
                d,
            )
        }
        other => {
            c.unsupported.insert(other.to_string());
            for e in positional {
                let _ = emit(e, c);
            }
            ("np.nan".into(), 1)
        }
    }
}

/// Translates a Fast Expression into a BRAIN Python alpha by rules.
/// The best translation: the operator kit's compiler (every operator it has, statements, stateful
/// operators, field preparation), and these rules when the kit cannot compile it.
pub fn translate_best(source: &str) -> Translation {
    match crate::kit::compile(source, &crate::kit::Options::default()) {
        Ok(c) => Translation {
            code: Some(c.code),
            lookback: c.lookback.max(1),
            fields: c.fields,
            unsupported: Vec::new(),
            notes: c
                .prep
                .iter()
                .filter(|(_, s)| !s.is_empty())
                .map(|(f, s)| format!("{f} prepared: {}", s.join(", ")))
                .chain(c.warnings)
                .collect(),
        },
        Err(kit_error) => {
            let mut t = translate(source);
            t.notes
                .push(format!("the operator kit could not compile it ({kit_error})"));
            t
        }
    }
}

pub fn translate(source: &str) -> Translation {
    let parsed = pw_fx::parse(source);
    let mut c = Ctx {
        used: BTreeSet::new(),
        fields: Vec::new(),
        locals: BTreeSet::new(),
        unsupported: BTreeSet::new(),
        notes: Vec::new(),
    };
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        return Translation {
            code: None,
            lookback: 1,
            fields: Vec::new(),
            unsupported: vec!["the expression does not parse".into()],
            notes: Vec::new(),
        };
    }
    let mut body: Vec<String> = Vec::new();
    let mut result: Option<(String, u32)> = None;
    let mut depth_of: std::collections::HashMap<String, u32> = Default::default();
    for stmt in &parsed.program.stmts {
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                let (text, d) = emit(value, &mut c);
                // A variable's history depth carries into what uses it.
                let d = d + value_depth_bonus(value, &depth_of);
                depth_of.insert(name.name.clone(), d);
                c.locals.insert(name.name.clone());
                body.push(format!("        {} = {text}", name.name));
            }
            StmtKind::Expr(e) => {
                let (text, d) = emit(e, &mut c);
                result = Some((text, d + value_depth_bonus(e, &depth_of)));
            }
            StmtKind::Error => {}
        }
    }
    let Some((expr, depth)) = result else {
        return Translation {
            code: None,
            lookback: 1,
            fields: c.fields,
            unsupported: vec!["there is no final expression".into()],
            notes: c.notes,
        };
    };
    let unsupported: Vec<String> = c.unsupported.iter().cloned().collect();
    let lookback = depth.max(1);
    let code = if unsupported.is_empty() && !c.fields.is_empty() {
        let mut out = String::from("from brain.alphas import alpha\nimport numpy as np\n\n\n");
        for (name, text) in HELPERS {
            if c.used.contains(name) {
                out.push_str(text);
                out.push_str("\n\n");
            }
        }
        let one_line = source.split_whitespace().collect::<Vec<_>>().join(" ");
        let listed = c
            .fields
            .iter()
            .map(|f| format!("{f:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        let first = &c.fields[0];
        out.push_str(&format!(
            "@alpha(data=[{listed}], store=[])\ndef translated(data, store):\n    # Translated by Pitwall's rules from the Fast Expression:\n    #   {one_line}\n    # It needs {lookback} day(s) of history (the lookback setting).\n    with np.errstate(all=\"ignore\"):\n"
        ));
        for line in &body {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str(&format!(
            "        result = {expr}\n        today = np.broadcast_to(np.asarray(result, dtype=np.float64), np.shape(data.{first}))[-1]\n    alpha_values = np.where(np.isfinite(today), today, np.nan).astype(np.float32)\n    alpha_values[~data.universe[-1].astype(bool)] = np.nan\n    return alpha_values.astype(np.float32)\n"
        ));
        Some(out)
    } else {
        None
    };
    Translation {
        code,
        lookback,
        fields: c.fields,
        unsupported,
        notes: c.notes,
    }
}

/// The extra depth an expression takes on through the variables it reads.
fn value_depth_bonus(e: &Expr, depth_of: &std::collections::HashMap<String, u32>) -> u32 {
    let mut most = 0;
    e.walk(&mut |x| {
        if let ExprKind::Ident(n) = &x.kind
            && let Some(d) = depth_of.get(n)
        {
            most = most.max(d.saturating_sub(1));
        }
    });
    most
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_operators_translate_and_pass_the_checks() {
        let t = translate("a = ts_mean(returns, 5); rank(-ts_delta(close, 3) / ts_std_dev(a, 10))");
        let code = t.code.as_deref().expect("translated");
        assert!(t.unsupported.is_empty(), "{t:?}");
        assert_eq!(t.fields, ["returns", "close"]);
        // ts_std_dev(a, 10) over a 5-day mean needs 14 days; ts_delta(close, 3) needs 4.
        assert_eq!(t.lookback, 14, "{t:?}");
        let r = crate::check(code, &pw_fx::NoCatalog);
        assert!(r.is_simulatable(), "{:#?}\n{code}", r.diagnostics);
        assert!(
            code.contains("def _ts_mean") && code.contains("def _rank") && !code.contains("def _ts_corr")
        );
    }

    #[test]
    fn what_the_rules_cannot_translate_is_named() {
        let t = translate("group_neutralize(rank(close), industry)");
        assert!(t.code.is_none());
        assert!(
            t.unsupported.iter().any(|u| u.contains("group_neutralize")),
            "{t:?}"
        );
        assert!(t.unsupported.iter().any(|u| u.contains("industry")), "{t:?}");
        let k = translate("rank(close, rate=0)");
        assert!(
            k.code.is_some() && k.notes.iter().any(|n| n.contains("rate=0")),
            "{k:?}"
        );
        assert!(
            translate("rank(close, rate=2)").notes.is_empty(),
            "a default changes nothing"
        );
    }

    #[test]
    fn translations_run_in_the_harness() {
        for fx in [
            "rank(-ts_delta(close, 5))",
            "ts_zscore(volume, 10) * sign(ts_mean(returns, 3))",
            "if_else(ts_rank(close, 10) > 0.5, -rank(returns), rank(returns))",
            "ts_corr(close, volume, 8) + ts_decay_linear(returns, 4, dense=false)",
            "a = ts_sum(returns, 5); zscore(a) - ts_av_diff(close, 6)",
        ] {
            let t = translate(fx);
            let code = t.code.clone().unwrap_or_else(|| panic!("{fx}: {t:?}"));
            let options = crate::harness::HarnessOptions {
                lookback: t.lookback + 2,
                days: t.lookback + 12,
                ..crate::harness::HarnessOptions::default()
            };
            let r = crate::harness::run(&code, &t.fields, &options);
            if r.error
                .as_ref()
                .is_some_and(|e| e.kind == "python" || e.kind == "numpy")
            {
                return; // no Python and NumPy on this machine
            }
            assert!(r.ok, "{fx}: {r:#?}\n{code}");
        }
    }
}
