//! Fast Expression text compiled to a self-contained BRAIN Python alpha, with the operator kit:
//! 102 NumPy operators (four of them stateful) (`python/ops.py` and your own in `python/my_ops.py`) that behave like
//! BRAIN's, nested time-series operators included.
//!
//! What it does for you:
//! - Fast Expression syntax: `a = …;` statements, `cond ? a : b`, `&&`, `||`, `!`, keyword
//!   arguments (`std=4`, `driver=gaussian`), BRAIN's names (`abs`, `ts_std_dev`, `reverse`…).
//! - Nested time-series operators work as in BRAIN: `ts_mean(ts_delta(x, 1), 5)` looks back as far
//!   as it needs, and the alpha's lookback is the least the expression needs (at most 260 days).
//! - Each field is cleaned before use (missing-value markers and infinities become NaN), split-
//!   adjusted when you ask for it and it is a per-share price (share counts the inverse way; this
//!   reads `adjfactor`, so it is off unless chosen) and forward-filled by kind (fundamentals 250 days, analyst and sparse data 66, model scores 22, events 5), within
//!   the lookback.
//! - Stateful operators (`hump`, `ema`, `trade_when`, `cluster_neutralize`) get their `store`
//!   entries written for you.
//! - Only the operators the alpha uses are inlined, so each alpha is one self-contained cell.
//!
//! Ported from the operator kit's own compiler; the operators' Python is the kit's, unchanged.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::OnceLock;

use pw_fx::ast::{Arg, BinOp, Expr, ExprKind, StmtKind, UnaryOp};
use serde::Serialize;

/// The kit's operators (single source of truth for what they do).
pub const OPS_PY: &str = include_str!("../python/ops.py");
/// Operators of your own, used like the built-ins (a same-named one replaces a built-in).
pub const MY_OPS_PY: &str = include_str!("../python/my_ops.py");

/// The most history an alpha may read.
pub const MAX_LOOKBACK: u32 = 260;

const HEADER: &str = "from brain.alphas import alpha\nimport numpy as np\nimport numpy.typing as npt\n";

/// BRAIN's names → the kit's (the kit avoids shadowing Python's builtins).
const FE_ALIASES: &[(&str, &str)] = &[
    ("abs", "op_abs"),
    ("max", "op_max"),
    ("min", "op_min"),
    ("log", "op_log"),
    ("reverse", "neg"),
    ("ts_std_dev", "ts_std"),
    ("ts_decay_exp_window", "ts_decay_exp"),
    ("group_normalize", "group_zscore"),
    ("and", "and_"),
    ("or", "or_"),
    ("not", "not_"),
    ("greater", "gt"),
    ("less", "lt"),
    ("greater_equal", "ge"),
    ("less_equal", "le"),
    ("equal", "eq"),
    ("not_equal", "ne"),
    ("rank_gauss", "quantile"),
    ("ts_sharpe", "ts_ir"),
    ("ts_slope", "ts_trend"),
    ("ts_covar", "ts_covariance"),
    ("ts_skewness", "ts_skew"),
    ("ts_kurtosis", "ts_kurt"),
];

/// Operators BRAIN's settings already apply: written through.
const IDENTITY_OPS: &[&str] = &["pasteurize", "densify"];

/// Operators that keep state from day to day (the compiler writes their `store` entries).
/// A stateful operator: its name, parameters, defaults and what it does.
pub type StatefulOp = (
    &'static str,
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
    &'static str,
);

pub const STATEFUL: &[StatefulOp] = &[
    (
        "hump",
        &["x", "hump"],
        &[("hump", "0.01")],
        "Hold yesterday's value unless the change exceeds hump × sum(|x|) (less turnover).",
    ),
    (
        "ema",
        &["x", "a"],
        &[("a", "0.1")],
        "Exponential moving average kept in store; it can run far beyond the lookback.",
    ),
    (
        "trade_when",
        &["trigger", "x", "exit"],
        &[],
        "x when trigger > 0, NaN when exit > 0, otherwise yesterday's value.",
    ),
    (
        "cluster_neutralize",
        &["x", "r", "d", "k", "refresh"],
        &[("d", "60"), ("k", "20"), ("refresh", "20")],
        "Neutralize x within k-means clusters of r's last d days, re-clustered every `refresh` days.",
    ),
];

/// How the compiler feeds an operator its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OpKind {
    /// A window (days × instruments) to today's vector; the window parameter is `d`.
    Ts,
    /// Elementwise or per day across instruments, on whatever rows it gets.
    Row,
    /// Per day, values and their group codes.
    Group,
    /// A window to a window along time (`ffill`).
    Series,
    /// Plumbing the generated code uses; not callable from an expression.
    Internal,
    /// A helper (`_name`).
    Private,
}

/// One operator of the kit.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpSpec {
    /// The kit's function name (`ts_std`).
    pub name: String,
    /// BRAIN's name for it (`ts_std_dev` is `ts_std`'s; most are the same).
    pub fe_name: String,
    pub kind: OpKind,
    /// `time-series`, `cross-sectional`, `group`, `arithmetic`, `logic`, `prep`, `ml`, `custom`.
    pub category: String,
    pub params: Vec<String>,
    /// Defaults as written in Python.
    pub defaults: HashMap<String, String>,
    #[serde(skip)]
    pub pos_params: Vec<String>,
    #[serde(skip)]
    pub vararg: bool,
    #[serde(skip)]
    pub varkw: bool,
    /// The first line of its documentation.
    pub doc: String,
    #[serde(skip)]
    window: Option<String>,
    /// Rows beyond the window it needs: a number, or the name of a parameter holding it.
    #[serde(skip)]
    extra: Extra,
    #[serde(skip)]
    unbounded: u32,
    /// From `my_ops.py`.
    pub custom: bool,
}

impl OpSpec {
    /// How it is called in an expression: `ts_rank(x, d=20, constant=0.0)`.
    pub fn usage(&self) -> String {
        let mut parts: Vec<String> = self
            .params
            .iter()
            .map(|p| match self.defaults.get(p) {
                Some(d) => format!("{p}={d}"),
                None => p.clone(),
            })
            .collect();
        if self.vararg {
            parts.insert(1.min(parts.len()), "...".into());
        }
        format!("{}({})", self.fe_name, parts.join(", "))
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Extra {
    Fixed(u32),
    Param(String),
}

/// The kit's operators, read from their Python source.
pub struct Library {
    sources: HashMap<String, String>,
    order: Vec<String>,
    deps: HashMap<String, Vec<String>>,
    specs: HashMap<String, OpSpec>,
}

/// The library (read once).
pub fn library() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| Library::load(&[(OPS_PY, false), (MY_OPS_PY, true)]))
}

/// What `OP_META` in the kit says about operators the naming rules do not cover.
#[allow(clippy::type_complexity)]
fn meta(
    name: &str,
) -> (
    Option<OpKind>,
    Option<Extra>,
    Option<&'static str>,
    Option<&'static str>,
    Option<u32>,
) {
    // (kind, extra, category, window, unbounded)
    match name {
        "clean" | "finalize" | "today" | "adjust_per_share" | "call_row" | "rows_apply" | "roll"
        | "hump_step" | "ema_step" | "trade_when_step" | "kmeans_labels" => {
            (Some(OpKind::Internal), None, None, None, None)
        }
        "ts_delay" | "ts_delta" | "ts_returns" | "ts_up_ratio" | "ts_efficiency_ratio" => {
            (None, Some(Extra::Fixed(1)), None, None, None)
        }
        "ts_autocorr" => (None, Some(Extra::Param("lag".into())), None, None, None),
        "ffill" => (Some(OpKind::Series), None, Some("prep"), Some("limit"), Some(250)),
        "coverage_mask" => (Some(OpKind::Series), None, Some("prep"), Some("d"), None),
        "add" | "subtract" | "multiply" | "divide" | "neg" | "inverse" | "op_abs" | "sign" | "op_log"
        | "signed_log" | "sqrt" | "power" | "signed_power" | "exp" | "op_max" | "op_min" | "clip"
        | "tanh" | "sigmoid" => (None, None, Some("arithmetic"), None, None),
        "gt" | "lt" | "ge" | "le" | "eq" | "ne" | "and_" | "or_" | "not_" | "if_else" | "is_nan" => {
            (None, None, Some("logic"), None, None)
        }
        "fill_zero" | "fill_value" | "purify" | "to_nan" => (None, None, Some("prep"), None, None),
        "ts_fft_smooth" | "ts_pca_neutralize" => (None, None, Some("ml"), None, None),
        _ => (None, None, None, None, None),
    }
}

/// Top-level commas of a parameter or argument list.
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut cur, mut quote) = (0i32, String::new(), None::<char>);
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

fn identifiers(text: &str) -> HashSet<&str> {
    let mut out = HashSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.insert(&text[start..i]);
        } else {
            i += 1;
        }
    }
    out
}

impl Library {
    fn load(files: &[(&str, bool)]) -> Self {
        let mut lib = Library {
            sources: HashMap::new(),
            order: Vec::new(),
            deps: HashMap::new(),
            specs: HashMap::new(),
        };
        for (text, custom) in files {
            lib.read(text, *custom);
        }
        let names: HashSet<String> = lib.sources.keys().cloned().collect();
        for (name, src) in &lib.sources {
            let mut d: Vec<String> = identifiers(src)
                .into_iter()
                .filter(|n| *n != name && names.contains(*n))
                .map(str::to_string)
                .collect();
            d.sort();
            lib.deps.insert(name.clone(), d);
        }
        lib
    }

    /// Each top-level `def`, with its source up to the next top-level line.
    fn read(&mut self, text: &str, custom: bool) {
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let Some(rest) = line.strip_prefix("def ") else {
                i += 1;
                continue;
            };
            let Some(open) = rest.find('(') else {
                i += 1;
                continue;
            };
            let name = rest[..open].trim().to_string();
            let close = rest.rfind(')').unwrap_or(rest.len());
            let params_text = &rest[open + 1..close.max(open + 1)];
            let mut end = i + 1;
            while end < lines.len() {
                let l = lines[end];
                if !l.is_empty() && !l.starts_with(' ') && !l.starts_with('\t') {
                    break;
                }
                end += 1;
            }
            let mut last = end;
            while last > i + 1 && lines[last - 1].trim().is_empty() {
                last -= 1;
            }
            let source = lines[i..last].join("\n");
            let doc = lines
                .get(i + 1)
                .map(|l| l.trim())
                .and_then(|l| l.strip_prefix("\"\"\""))
                .map(|l| l.trim_end_matches("\"\"\"").trim().to_string())
                .unwrap_or_default();
            let mut params = Vec::new();
            let mut pos_params = Vec::new();
            let mut defaults = HashMap::new();
            let (mut vararg, mut varkw, mut kwonly) = (false, false, false);
            for p in split_top(params_text) {
                if let Some(_kw) = p.strip_prefix("**") {
                    varkw = true;
                    continue;
                }
                if p == "*" {
                    kwonly = true;
                    continue;
                }
                if p.starts_with('*') {
                    vararg = true;
                    kwonly = true;
                    continue;
                }
                let (pname, default) = match p.split_once('=') {
                    Some((n, d)) => (n.trim().to_string(), Some(d.trim().to_string())),
                    None => (p.trim().to_string(), None),
                };
                if let Some(d) = default {
                    defaults.insert(pname.clone(), d);
                }
                if !kwonly {
                    pos_params.push(pname.clone());
                }
                params.push(pname);
            }
            let (mk, extra, cat, window, unbounded) = meta(&name);
            let kind = if name.starts_with('_') {
                OpKind::Private
            } else if let Some(k) = mk {
                k
            } else if name.starts_with("ts_") || name == "days_from_last_change" || name == "last_diff_value"
            {
                OpKind::Ts
            } else if name.starts_with("group_") {
                OpKind::Group
            } else {
                OpKind::Row
            };
            let window = match kind {
                OpKind::Ts => Some(window.unwrap_or("d").to_string()),
                OpKind::Series => Some(window.unwrap_or("d").to_string()),
                _ => None,
            };
            let category = if custom && cat.is_none() {
                "custom".to_string()
            } else {
                cat.unwrap_or(match kind {
                    OpKind::Ts => "time-series",
                    OpKind::Group => "group",
                    OpKind::Series => "prep",
                    _ => "cross-sectional",
                })
                .to_string()
            };
            let fe_name = match name.as_str() {
                "op_abs" => "abs",
                "op_max" => "max",
                "op_min" => "min",
                "op_log" => "log",
                "and_" => "and",
                "or_" => "or",
                "not_" => "not",
                "ts_std" => "ts_std_dev",
                "ts_skew" => "ts_skewness",
                "ts_kurt" => "ts_kurtosis",
                other => other,
            }
            .to_string();
            if !self.sources.contains_key(&name) {
                self.order.push(name.clone());
            }
            self.sources.insert(name.clone(), source);
            self.specs.insert(
                name.clone(),
                OpSpec {
                    name,
                    fe_name,
                    kind,
                    category,
                    params,
                    defaults,
                    pos_params,
                    vararg,
                    varkw,
                    doc,
                    window,
                    extra: extra.unwrap_or(Extra::Fixed(0)),
                    unbounded: unbounded.unwrap_or(250),
                    custom,
                },
            );
            i = end;
        }
    }

    fn canonical<'a>(&self, name: &'a str) -> &'a str {
        FE_ALIASES
            .iter()
            .find(|(fe, _)| *fe == name)
            .map(|(_, kit)| *kit)
            .unwrap_or(name)
    }

    /// The operator an expression calls by this name, if the kit has it.
    pub fn spec(&self, name: &str) -> Option<&OpSpec> {
        self.specs
            .get(self.canonical(name))
            .filter(|s| !matches!(s.kind, OpKind::Private | OpKind::Internal))
    }

    /// Every operator an expression can use, in the kit's order (stateful ones not included).
    pub fn operators(&self) -> Vec<&OpSpec> {
        self.order
            .iter()
            .filter_map(|n| self.specs.get(n))
            .filter(|s| !matches!(s.kind, OpKind::Private | OpKind::Internal))
            .collect()
    }

    /// Names close to an unknown one.
    fn suggest(&self, name: &str) -> Vec<String> {
        let mut all: Vec<String> = self.operators().iter().map(|s| s.fe_name.clone()).collect();
        all.extend(STATEFUL.iter().map(|s| s.0.to_string()));
        all.extend(FE_ALIASES.iter().map(|s| s.0.to_string()));
        let mut scored: Vec<(usize, String)> = all
            .into_iter()
            .map(|n| (distance(name, &n), n))
            .filter(|(d, n)| *d <= (n.len() / 3).max(2))
            .collect();
        scored.sort();
        scored.dedup_by(|a, b| a.1 == b.1);
        scored.into_iter().take(3).map(|(_, n)| n).collect()
    }

    /// The functions these names need, with their helpers, in the library's order.
    fn resolve(&self, names: &HashSet<String>) -> Vec<String> {
        let mut need: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = names
            .iter()
            .filter(|n| self.sources.contains_key(*n))
            .cloned()
            .collect();
        while let Some(n) = stack.pop() {
            if !need.insert(n.clone()) {
                continue;
            }
            for d in self.deps.get(&n).into_iter().flatten() {
                if !need.contains(d) {
                    stack.push(d.clone());
                }
            }
        }
        self.order.iter().filter(|n| need.contains(*n)).cloned().collect()
    }
}

/// Edit distance, for suggestions.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(ca != *cb))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

/// A compiled alpha.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compiled {
    /// The `@alpha` function's name.
    pub name: String,
    /// The whole cell, ready for BRAIN's Python editor or a simulation.
    pub code: String,
    /// The lookback setting it needs: the rows it reads, today included (at most 260).
    pub lookback: u32,
    /// The expression with its placeholders filled.
    pub resolved: String,
    /// Data fields it reads (in order).
    pub fields: Vec<String>,
    /// Each field's preparation (`close: clean > adjust_split`).
    pub prep: Vec<(String, Vec<String>)>,
    /// BRAIN names of the operators it uses.
    pub operators: Vec<String>,
    /// Things worth knowing (a field not in the scope, a shortened forward-fill…).
    pub warnings: Vec<String>,
}

/// A field's kind, for its preparation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrepKind {
    Price,
    Volume,
    Returns,
    Fundamental,
    Analyst,
    Event,
    Model,
    Sparse,
    /// Group labels (sector, industry…): cleaned only, never filled or winsorized.
    Group,
    Other,
}

/// The group fields every equity scope has.
pub const GROUP_NAMES: &[&str] = &[
    "sector",
    "industry",
    "subindustry",
    "market",
    "country",
    "exchange",
    "currency",
];

/// How a field is prepared: its kind, and whether it is a per-share price or a share count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldPrep {
    pub kind: PrepKind,
    pub per_share: bool,
    pub share_count: bool,
}

/// How much preparation: none beyond cleaning, the kind's default, or the default plus winsorizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrepMode {
    Minimal,
    #[default]
    Auto,
    Robust,
}

impl FieldPrep {
    /// The kit's reading of a field from its id (and its dataset's category, when known).
    pub fn infer(id: &str, category: Option<&str>) -> Self {
        let low = id.to_ascii_lowercase();
        let std = |kind, per_share, share_count| FieldPrep {
            kind,
            per_share,
            share_count,
        };
        match low.as_str() {
            "close" | "open" | "high" | "low" | "vwap" => return std(PrepKind::Price, true, false),
            "returns" => return std(PrepKind::Returns, false, false),
            "volume" | "sharesout" => return std(PrepKind::Volume, false, true),
            "adv20" | "cap" => return std(PrepKind::Volume, false, false),
            "adjfactor" | "split" => return std(PrepKind::Other, false, false),
            "dividend" => return std(PrepKind::Fundamental, false, false),
            l if GROUP_NAMES.contains(&l) => return std(PrepKind::Group, false, false),
            _ => {}
        }
        let per_share = ["eps", "bps", "bvps", "dps", "cfps", "sps"]
            .iter()
            .any(|k| low.split('_').any(|p| p == *k))
            || low.contains("per_share")
            || low.ends_with("_ps")
            || low.contains("_ps_");
        let cat = category.unwrap_or("").to_ascii_lowercase();
        let by_cat = match cat.as_str() {
            "fundamental" => Some(PrepKind::Fundamental),
            "analyst" | "earnings" => Some(PrepKind::Analyst),
            "news" | "sentiment" | "socialmedia" | "social media" | "imbalance" => Some(PrepKind::Event),
            "model" | "risk" | "option" | "macro" => Some(PrepKind::Model),
            "insiders" | "institutions" | "shortinterest" | "short interest" => Some(PrepKind::Sparse),
            _ => None,
        };
        if let Some(k) = by_cat {
            return std(k, per_share, false);
        }
        if cat == "pv" || cat == "price volume" {
            if low.contains("volume") || low.contains("adv") {
                return std(PrepKind::Volume, false, false);
            }
            if low.contains("ret") {
                return std(PrepKind::Returns, false, false);
            }
            return std(PrepKind::Price, per_share, false);
        }
        for (pre, k) in [
            ("fnd", PrepKind::Fundamental),
            ("fn_", PrepKind::Fundamental),
            ("fundamental", PrepKind::Fundamental),
            ("anl", PrepKind::Analyst),
            ("est", PrepKind::Analyst),
            ("nws", PrepKind::Event),
            ("news", PrepKind::Event),
            ("snt", PrepKind::Event),
            ("scl", PrepKind::Event),
            ("rsk", PrepKind::Model),
            ("mdl", PrepKind::Model),
            ("opt", PrepKind::Model),
            ("oth", PrepKind::Other),
            ("pv", PrepKind::Price),
        ] {
            if low.starts_with(pre) {
                return std(k, per_share, false);
            }
        }
        if low.contains("volume") || low.starts_with("adv") {
            return std(PrepKind::Volume, false, false);
        }
        if low.contains("return") {
            return std(PrepKind::Returns, false, false);
        }
        if low.contains("price") || low.contains("close") {
            return std(PrepKind::Price, true, false);
        }
        std(PrepKind::Other, per_share, false)
    }

    /// The preparation steps for this field.
    /// The preparation steps for this field. Split adjustment is only added when `split_adjust`
    /// asks for it: it reads `adjfactor`, a field you did not choose, so an alpha reads only your
    /// fields (and the groups you name) unless you opt in.
    pub fn steps(&self, mode: PrepMode, split_adjust: bool) -> Vec<String> {
        let mut steps = Vec::new();
        if mode == PrepMode::Minimal || self.kind == PrepKind::Group {
            return steps;
        }
        if split_adjust && self.per_share {
            steps.push("adjust_split".into());
        }
        if split_adjust && self.share_count {
            steps.push("adjust_split_inverse".into());
        }
        if let Some(limit) = match self.kind {
            PrepKind::Fundamental => Some(250),
            PrepKind::Sparse | PrepKind::Analyst => Some(66),
            PrepKind::Event => Some(5),
            PrepKind::Model => Some(22),
            _ => None,
        } {
            steps.push(format!("ffill(limit={limit})"));
        }
        if mode == PrepMode::Robust {
            steps.push("winsorize(std=4)".into());
        }
        steps
    }
}

/// What to compile with.
pub struct Options<'a> {
    /// Placeholders (`X`, `Y`) and the fields they stand for.
    pub bindings: HashMap<String, String>,
    /// A field's preparation steps.
    pub prep: &'a dyn Fn(&str) -> Vec<String>,
    pub max_lookback: u32,
    /// Whether an operator (its BRAIN name and category) may be used.
    pub allowed: &'a dyn Fn(&str, &str) -> bool,
    /// The fields that exist, when known (an unknown one is a warning).
    pub known_fields: Option<&'a HashSet<String>>,
    /// The function's name; `None`: one made from its operators.
    pub name: Option<String>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        static NONE: fn(&str) -> Vec<String> = |id| FieldPrep::infer(id, None).steps(PrepMode::Auto, false);
        static ANY: fn(&str, &str) -> bool = |_, _| true;
        Options {
            bindings: HashMap::new(),
            prep: &NONE,
            max_lookback: MAX_LOOKBACK,
            allowed: &ANY,
            known_fields: None,
            name: None,
        }
    }
}

/// Compiles `source` (Fast Expression text) to a Python alpha.
pub fn compile(source: &str, opts: &Options) -> Result<Compiled, String> {
    let parsed = pw_fx::parse(source);
    if pw_fx::diagnostic::has_errors(&parsed.diagnostics) {
        let first = parsed
            .diagnostics
            .iter()
            .find(|d| d.severity == pw_fx::Severity::Error)
            .map(|d| d.message.clone())
            .unwrap_or_default();
        return Err(format!("does not parse: {first}"));
    }
    let mut env: HashMap<String, Expr> = HashMap::new();
    let mut last: Option<Expr> = None;
    for st in &parsed.program.stmts {
        match &st.kind {
            StmtKind::Assign { name, value } => {
                let v = subst(value, &env);
                env.insert(name.name.clone(), v.clone());
                last = Some(v);
            }
            StmtKind::Expr(e) => last = Some(subst(e, &env)),
            StmtKind::Error => return Err("a statement does not parse".into()),
        }
    }
    let fin = last.ok_or("the expression is empty")?;
    let mut c = Compiler {
        lib: library(),
        opts,
        lines: Vec::new(),
        memo: HashMap::new(),
        k: 0,
        need: HashMap::new(),
        order: Vec::new(),
        store: Vec::new(),
        ops_used: Vec::new(),
        warn: Vec::new(),
        nstate: 0,
    };
    let out = c.emit(&fin, 1)?;
    if !out.starts_with("_t") || c.order.is_empty() {
        return Err("the expression is constant (it uses no data field)".into());
    }
    let (load_lines, data_ids, lookback, prep_used) = c.loads()?;
    let body: Vec<String> = load_lines.into_iter().chain(c.lines.iter().cloned()).collect();
    let body_text = body.join("\n");
    let mut names: HashSet<String> = identifiers(&body_text).into_iter().map(str::to_string).collect();
    names.insert("clean".into());
    names.insert("finalize".into());
    let ops = c.lib.resolve(&names);
    let resolved = render(&resolve_bindings(&fin, &opts.bindings));
    let used: Vec<String> = dedup(&c.ops_used);
    let hash = short_hash(&format!("{resolved}|{prep_used:?}"));
    let slug: String = used
        .iter()
        .map(|o| {
            o.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("_")
        .chars()
        .take(28)
        .collect();
    let mut fname = opts
        .name
        .clone()
        .unwrap_or_else(|| format!("a_{}_{hash}", if slug.is_empty() { "alpha".into() } else { slug }));
    if !is_identifier(&fname) {
        fname = format!("a_{hash}");
    }
    let prep_txt = prep_used
        .iter()
        .map(|(f, s)| {
            let mut all = vec!["clean".to_string()];
            all.extend(s.iter().cloned());
            format!("{f}: {}", all.join(" > "))
        })
        .collect::<Vec<_>>()
        .join("; ");
    let mut code = String::new();
    let _ = write!(
        code,
        "# expression: {}\n# resolved:   {resolved}\n# prep:       {prep_txt}\n# lookback:   {lookback}\n{HEADER}\n\n",
        source.split_whitespace().collect::<Vec<_>>().join(" ")
    );
    code.push_str(
        &ops.iter()
            .filter_map(|n| c.lib.sources.get(n))
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n\n"),
    );
    let _ = write!(
        code,
        "\n\n\n@alpha(\n    data=[{}],\n    store=[{}],\n)\ndef {fname}(data, store) -> npt.NDArray[np.float32]:\n{body_text}\n    return finalize({out}, data.universe[-1])\n",
        data_ids
            .iter()
            .map(|d| format!("\"{d}\""))
            .collect::<Vec<_>>()
            .join(", "),
        c.store.join(", ")
    );
    Ok(Compiled {
        name: fname,
        code,
        lookback,
        resolved,
        fields: c.order.clone(),
        prep: prep_used,
        operators: used,
        warnings: c.warn.clone(),
    })
}

fn dedup(v: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    v.iter().filter(|x| seen.insert((*x).clone())).cloned().collect()
}

fn is_identifier(s: &str) -> bool {
    let mut ch = s.chars();
    matches!(ch.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && ch.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(
            s,
            "def"
                | "return"
                | "class"
                | "if"
                | "else"
                | "for"
                | "while"
                | "and"
                | "or"
                | "not"
                | "in"
                | "is"
                | "lambda"
        )
}

fn short_hash(s: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(s.as_bytes())[..4])
}

/// A name usable as a Python variable.
fn ident(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out = format!("f_{out}");
    }
    out
}

/// Assigned names replaced by what they hold.
fn subst(e: &Expr, env: &HashMap<String, Expr>) -> Expr {
    let kind = match &e.kind {
        ExprKind::Ident(n) => match env.get(n) {
            Some(v) => return v.clone(),
            None => ExprKind::Ident(n.clone()),
        },
        ExprKind::Unary { op, expr } => ExprKind::Unary {
            op: *op,
            expr: Box::new(subst(expr, env)),
        },
        ExprKind::Binary { op, lhs, rhs } => ExprKind::Binary {
            op: *op,
            lhs: Box::new(subst(lhs, env)),
            rhs: Box::new(subst(rhs, env)),
        },
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => ExprKind::Ternary {
            cond: Box::new(subst(cond, env)),
            then: Box::new(subst(then, env)),
            otherwise: Box::new(subst(otherwise, env)),
        },
        ExprKind::Call { callee, args } => ExprKind::Call {
            callee: callee.clone(),
            args: args
                .iter()
                .map(|a| Arg {
                    name: a.name.clone(),
                    value: subst(&a.value, env),
                    span: a.span,
                })
                .collect(),
        },
        other => other.clone(),
    };
    Expr { kind, span: e.span }
}

/// Placeholders replaced by their fields (for the record of what was compiled).
fn resolve_bindings(e: &Expr, b: &HashMap<String, String>) -> Expr {
    let env: HashMap<String, Expr> = b
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                Expr {
                    kind: ExprKind::Ident(v.clone()),
                    span: e.span,
                },
            )
        })
        .collect();
    subst(e, &env)
}

/// An expression written out (also the key of what was already computed).
pub fn render(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Number { raw, .. } => raw.clone(),
        ExprKind::Str { value, quote } => format!("{quote}{value}{quote}"),
        ExprKind::Ident(n) => n.clone(),
        ExprKind::Unary { op, expr } => format!("{}{}", op.symbol(), wrap(expr)),
        ExprKind::Binary { op, lhs, rhs } => format!("{} {} {}", wrap(lhs), op.symbol(), wrap(rhs)),
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            format!("{} ? {} : {}", wrap(cond), wrap(then), wrap(otherwise))
        }
        ExprKind::Call { callee, args } => format!(
            "{}({})",
            callee.name,
            args.iter()
                .map(|a| match &a.name {
                    Some(n) => format!("{}={}", n.name, render(&a.value)),
                    None => render(&a.value),
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ExprKind::Member { object, field } => format!("{}.{}", render(object), field.name),
        ExprKind::Error => "?".into(),
    }
}

fn wrap(e: &Expr) -> String {
    match e.kind {
        ExprKind::Binary { .. } | ExprKind::Ternary { .. } => format!("({})", render(e)),
        _ => render(e),
    }
}

/// A constant, as Python writes it.
#[derive(Debug, Clone, PartialEq)]
enum Const {
    Num(f64, bool),
    Str(String),
    Bool(bool),
}

impl Const {
    fn py(&self) -> String {
        match self {
            Const::Num(v, true) => format!("{}", *v as i64),
            Const::Num(v, false) => {
                if v.is_nan() {
                    "np.nan".into()
                } else {
                    format!("{v:?}")
                }
            }
            Const::Str(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
            Const::Bool(b) => if *b { "True" } else { "False" }.into(),
        }
    }

    fn num(&self) -> Option<f64> {
        match self {
            Const::Num(v, _) => Some(*v),
            Const::Bool(b) => Some(f64::from(u8::from(*b))),
            Const::Str(_) => None,
        }
    }
}

fn const_of(e: &Expr) -> Option<Const> {
    match &e.kind {
        ExprKind::Number { value, raw } => {
            let int = value.fract() == 0.0 && !raw.contains(['.', 'e', 'E']) && value.abs() < 1e15;
            Some(Const::Num(*value, int))
        }
        ExprKind::Str { value, .. } => Some(Const::Str(value.clone())),
        ExprKind::Ident(n) if n == "true" || n == "True" => Some(Const::Bool(true)),
        ExprKind::Ident(n) if n == "false" || n == "False" => Some(Const::Bool(false)),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => match const_of(expr)? {
            Const::Num(v, i) => Some(Const::Num(-v, i)),
            _ => None,
        },
        ExprKind::Unary {
            op: UnaryOp::Plus,
            expr,
        } => const_of(expr),
        ExprKind::Binary { op, lhs, rhs } => {
            let (Const::Num(a, ia), Const::Num(b, ib)) = (const_of(lhs)?, const_of(rhs)?) else {
                return None;
            };
            let both = ia && ib;
            match op {
                BinOp::Add => Some(Const::Num(a + b, both)),
                BinOp::Sub => Some(Const::Num(a - b, both)),
                BinOp::Mul => Some(Const::Num(a * b, both)),
                BinOp::Div if b != 0.0 => Some(Const::Num(a / b, false)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// An argument as bound to a parameter: an expression, or a word taken as text (`driver=gaussian`).
#[derive(Clone)]
enum Bound<'e> {
    Expr(&'e Expr),
    /// A window the compiler settled.
    Int(i64),
    Text(String),
}

struct Compiler<'a> {
    lib: &'static Library,
    opts: &'a Options<'a>,
    lines: Vec<String>,
    memo: HashMap<(String, u32), String>,
    k: u32,
    need: HashMap<String, u32>,
    order: Vec<String>,
    store: Vec<String>,
    ops_used: Vec<String>,
    warn: Vec<String>,
    nstate: u32,
}

impl Compiler<'_> {
    fn new_var(&mut self, code: String) -> String {
        self.k += 1;
        let v = format!("_t{}", self.k);
        self.lines.push(format!("    {v} = {code}"));
        v
    }

    fn field(&mut self, fid: &str, n: u32) -> Result<String, String> {
        if fid == "universe" {
            return Err("'universe' is given to every alpha; it cannot be used as a field".into());
        }
        if let Some(k) = self.opts.known_fields
            && !k.contains(fid)
        {
            self.warn.push(format!(
                "field '{fid}' is not among this scope's fields (check its spelling)"
            ));
        }
        if !self.need.contains_key(fid) {
            self.order.push(fid.to_string());
        }
        let e = self.need.entry(fid.to_string()).or_insert(0);
        *e = (*e).max(n);
        let key = (format!("field:{fid}"), n);
        if let Some(v) = self.memo.get(&key) {
            return Ok(v.clone());
        }
        let v = self.new_var(format!("_tail(fv_{}, {n})", ident(fid)));
        self.memo.insert(key, v.clone());
        Ok(v)
    }

    fn emit(&mut self, e: &Expr, n: u32) -> Result<String, String> {
        if let Some(c) = const_of(e) {
            return Ok(c.py());
        }
        let key = (render(e), n);
        if let Some(v) = self.memo.get(&key) {
            return Ok(v.clone());
        }
        let out = self.emit_inner(e, n)?;
        self.memo.insert(key, out.clone());
        Ok(out)
    }

    fn emit_inner(&mut self, e: &Expr, n: u32) -> Result<String, String> {
        match &e.kind {
            ExprKind::Ident(name) => {
                if name == "nan" || name == "NaN" {
                    return Ok("np.nan".into());
                }
                if let Some(f) = self.opts.bindings.get(name) {
                    let f = f.clone();
                    return self.field(&f, n);
                }
                if name == "market" {
                    return Ok("np.zeros(data.universe.shape[1])".into());
                }
                if is_placeholder(name) {
                    return Err(format!("placeholder {name} has no field assigned"));
                }
                if self.lib.spec(name).is_some() || STATEFUL.iter().any(|s| s.0 == name) {
                    return Err(format!("'{name}' is an operator; call it like {name}(…)"));
                }
                self.field(name, n)
            }
            ExprKind::Unary { op, expr } => {
                let c = self.emit(expr, n)?;
                match op {
                    UnaryOp::Neg => self.row("neg", &[c]),
                    UnaryOp::Plus => Ok(c),
                    UnaryOp::Not => self.row("not_", &[c]),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let kit = match op {
                    BinOp::Add => "add",
                    BinOp::Sub => "subtract",
                    BinOp::Mul => "multiply",
                    BinOp::Div => "divide",
                    BinOp::Lt => "lt",
                    BinOp::Le => "le",
                    BinOp::Gt => "gt",
                    BinOp::Ge => "ge",
                    BinOp::Eq => "eq",
                    BinOp::Ne => "ne",
                    BinOp::And => "and_",
                    BinOp::Or => "or_",
                };
                let a = self.emit(lhs, n)?;
                let b = self.emit(rhs, n)?;
                self.row(kit, &[a, b])
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let c = self.emit(cond, n)?;
                let a = self.emit(then, n)?;
                let b = self.emit(otherwise, n)?;
                self.row("if_else", &[c, a, b])
            }
            ExprKind::Call { callee, args } => self.call(&callee.name, args, n),
            ExprKind::Member { .. } => Err(format!("'{}' is not supported in Python alphas", render(e))),
            ExprKind::Number { .. } | ExprKind::Str { .. } => unreachable!("constants are emitted before"),
            ExprKind::Error => Err("the expression does not parse".into()),
        }
    }

    fn row(&mut self, kit: &str, args: &[String]) -> Result<String, String> {
        self.use_op(kit)?;
        Ok(self.new_var(format!("call_row({kit}, {})", args.join(", "))))
    }

    fn use_op(&mut self, kit: &str) -> Result<(), String> {
        let (fe, cat) = match self.lib.specs.get(kit) {
            Some(s) => (s.fe_name.clone(), s.category.clone()),
            None => (kit.to_string(), "stateful".to_string()),
        };
        if !(self.opts.allowed)(&fe, &cat) {
            return Err(format!("operator '{fe}' is not allowed here"));
        }
        self.ops_used.push(fe);
        Ok(())
    }

    /// Arguments matched to parameters (keyword words that are not fields become text).
    fn bind<'e>(
        &self,
        fname: &str,
        args: &'e [Arg],
        params: &[String],
        pos_params: &[String],
        vararg: bool,
        varkw: bool,
    ) -> Result<(HashMap<String, Bound<'e>>, Vec<&'e Expr>), String> {
        let mut got: HashMap<String, Bound<'e>> = HashMap::new();
        let positional: Vec<&Expr> = args
            .iter()
            .filter(|a| a.name.is_none())
            .map(|a| &a.value)
            .collect();
        if positional.len() > pos_params.len() && !vararg {
            return Err(format!(
                "{fname}() takes at most {} positional arguments: {}",
                pos_params.len(),
                params.join(", ")
            ));
        }
        for (p, a) in pos_params.iter().zip(&positional) {
            got.insert(p.clone(), Bound::Expr(a));
        }
        let extra: Vec<&Expr> = positional.iter().skip(pos_params.len()).copied().collect();
        for a in args.iter().filter(|a| a.name.is_some()) {
            let name = a.name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
            if !params.contains(&name) && !varkw {
                return Err(format!(
                    "{fname}() has no parameter '{name}'. Parameters: {}",
                    params.join(", ")
                ));
            }
            let word = match &a.value.kind {
                ExprKind::Ident(w)
                    if !self.opts.bindings.contains_key(w)
                        && !["true", "false", "True", "False", "nan", "NaN"].contains(&w.as_str())
                        && !self.opts.known_fields.is_some_and(|k| k.contains(w)) =>
                {
                    Some(w.clone())
                }
                _ => None,
            };
            got.insert(
                name,
                match word {
                    Some(w) => Bound::Text(w),
                    None => Bound::Expr(&a.value),
                },
            );
        }
        Ok((got, extra))
    }

    fn const_int(b: &Bound, what: &str) -> Result<i64, String> {
        match b {
            Bound::Int(v) => Ok(*v),
            Bound::Expr(e) => const_of(e)
                .and_then(|c| c.num())
                .map(|v| v as i64)
                .ok_or_else(|| format!("{what} must be a number")),
            Bound::Text(_) => Err(format!("{what} must be a number")),
        }
    }

    fn code(&mut self, b: &Bound, n_child: u32) -> Result<String, String> {
        match b {
            Bound::Text(t) => Ok(Const::Str(t.clone()).py()),
            Bound::Int(v) => Ok(v.to_string()),
            Bound::Expr(e) => {
                if const_of(e).is_some() {
                    self.emit(e, 1)
                } else {
                    self.emit(e, n_child)
                }
            }
        }
    }

    /// Positional parameters in order (until the first gap), extra inputs, then keywords.
    fn args_code(
        &mut self,
        sp: &OpSpec,
        got: &HashMap<String, Bound>,
        extra: &[&Expr],
        n_child: u32,
    ) -> Result<Vec<String>, String> {
        let (mut pos, mut kw, mut gap) = (Vec::new(), Vec::new(), false);
        for p in &sp.pos_params {
            match got.get(p) {
                Some(b) if !gap => pos.push(self.code(b, n_child)?),
                Some(b) => {
                    let c = self.code(b, n_child)?;
                    kw.push(format!("{p}={c}"));
                }
                None => gap = true,
            }
        }
        if !extra.is_empty() && gap {
            return Err(format!(
                "{}(): give every parameter before the extra inputs",
                sp.fe_name
            ));
        }
        for e in extra {
            pos.push(self.code(&Bound::Expr(e), n_child)?);
        }
        for p in &sp.params {
            if !sp.pos_params.contains(p)
                && let Some(b) = got.get(p)
            {
                let c = self.code(b, n_child)?;
                kw.push(format!("{p}={c}"));
            }
        }
        pos.extend(kw);
        Ok(pos)
    }

    fn call(&mut self, raw: &str, args: &[Arg], n: u32) -> Result<String, String> {
        if raw.starts_with("vec_") {
            return Err(format!(
                "{raw}: vector fields and operators are not available in Python alphas"
            ));
        }
        if IDENTITY_OPS.contains(&raw) {
            let first = args.first().ok_or_else(|| format!("{raw}() needs an argument"))?;
            return self.emit(&first.value, n);
        }
        if STATEFUL.iter().any(|s| s.0 == raw) {
            return self.stateful(raw, args, n);
        }
        let lib = self.lib;
        let Some(sp) = lib.spec(raw) else {
            let sug = lib.suggest(raw);
            let hint = if sug.is_empty() {
                String::new()
            } else {
                format!(" Did you mean: {}?", sug.join(", "))
            };
            return Err(format!("unknown operator '{raw}'.{hint}"));
        };
        let sp = sp.clone();
        self.use_op(&sp.name)?;
        let (mut got, extra) = self.bind(raw, args, &sp.params, &sp.pos_params, sp.vararg, sp.varkw)?;
        match sp.kind {
            OpKind::Ts => {
                let wname = sp.window.clone().unwrap_or_else(|| "d".into());
                let w = match got.get(&wname) {
                    Some(b) => Self::const_int(b, &format!("{raw}(): window '{wname}'"))?,
                    None => sp
                        .defaults
                        .get(&wname)
                        .and_then(|d| d.parse::<f64>().ok())
                        .map(|v| v as i64)
                        .ok_or_else(|| format!("{raw}(): window '{wname}' is required"))?,
                };
                if w < 1 {
                    return Err(format!("{raw}(): the window must be at least 1"));
                }
                let extra_rows = match &sp.extra {
                    Extra::Fixed(x) => i64::from(*x),
                    Extra::Param(p) => match got.get(p) {
                        Some(b) => Self::const_int(b, p)?,
                        None => sp
                            .defaults
                            .get(p)
                            .and_then(|d| d.parse::<f64>().ok())
                            .unwrap_or(0.0) as i64,
                    },
                };
                let need = n + (w as u32) - 1 + (extra_rows.max(0) as u32);
                got.insert(wname, Bound::Int(w));
                let a = self.args_code(&sp, &got, &extra, need)?;
                Ok(self.new_var(format!("roll({}, {n}, {})", sp.name, a.join(", "))))
            }
            OpKind::Series => {
                let wname = sp.window.clone().unwrap_or_else(|| "d".into());
                let w = match got.get(&wname) {
                    Some(b) => Self::const_int(b, &wname)? as u32,
                    None => sp
                        .defaults
                        .get(&wname)
                        .and_then(|d| d.parse::<f64>().ok())
                        .map(|v| v as u32)
                        .unwrap_or(0),
                };
                let w = if w == 0 { sp.unbounded } else { w };
                let a = self.args_code(&sp, &got, &extra, n + w)?;
                Ok(self.new_var(format!("_tail({}({}), {n})", sp.name, a.join(", "))))
            }
            OpKind::Group => {
                let a = self.args_code(&sp, &got, &extra, n)?;
                Ok(self.new_var(format!("rows_apply({}, {})", sp.name, a.join(", "))))
            }
            _ => {
                let a = self.args_code(&sp, &got, &extra, n)?;
                Ok(self.new_var(format!("call_row({}, {})", sp.name, a.join(", "))))
            }
        }
    }

    fn stateful(&mut self, raw: &str, args: &[Arg], n: u32) -> Result<String, String> {
        if n != 1 {
            return Err(format!(
                "{raw}() keeps state from day to day, so it cannot sit inside a time-series operator; put it outermost"
            ));
        }
        let (_, params, defaults, _) = STATEFUL.iter().find(|s| s.0 == raw).copied().ok_or("unknown")?;
        if !(self.opts.allowed)(raw, "stateful") {
            return Err(format!("operator '{raw}' is not allowed here"));
        }
        self.ops_used.push(raw.to_string());
        let params: Vec<String> = params.iter().map(|p| p.to_string()).collect();
        let (got, extra) = self.bind(raw, args, &params, &params, false, false)?;
        if !extra.is_empty() {
            return Err(format!("{raw}() takes: {}", params.join(", ")));
        }
        let get = |p: &str| -> Option<Bound> { got.get(p).cloned() };
        let num = |p: &str| -> Result<String, String> {
            match get(p) {
                Some(Bound::Expr(e)) => const_of(e)
                    .filter(|c| c.num().is_some())
                    .map(|c| c.py())
                    .ok_or_else(|| format!("{raw}(): '{p}' must be a number")),
                Some(Bound::Int(v)) => Ok(v.to_string()),
                Some(Bound::Text(_)) => Err(format!("{raw}(): '{p}' must be a number")),
                None => defaults
                    .iter()
                    .find(|(k, _)| *k == p)
                    .map(|(_, v)| v.to_string())
                    .ok_or_else(|| format!("{raw}() needs '{p}'")),
            }
        };
        let expr_of = |p: &str| -> Result<Expr, String> {
            match get(p) {
                Some(Bound::Expr(e)) => Ok(e.clone()),
                _ => Err(format!("{raw}() needs '{p}'")),
            }
        };
        self.nstate += 1;
        let s = format!("s{}", self.nstate);
        let decl =
            |nm: &str| format!("{{\"name\": \"{nm}\", \"dims\": \"i\", \"extend\": np.float64(np.nan)}}");
        let v = match raw {
            "hump" => {
                let x = self.emit(&expr_of("x")?, 1)?;
                let h = num("hump")?;
                self.store.push(decl(&s));
                self.new_var(format!("hump_step({x}, store.{s}, {h})[np.newaxis, :]"))
            }
            "ema" => {
                let x = self.emit(&expr_of("x")?, 1)?;
                let a = num("a")?;
                self.store.push(decl(&s));
                self.new_var(format!("ema_step({x}, store.{s}, {a})[np.newaxis, :]"))
            }
            "trade_when" => {
                let t = self.emit(&expr_of("trigger")?, 1)?;
                let x = self.emit(&expr_of("x")?, 1)?;
                let e = self.emit(&expr_of("exit")?, 1)?;
                self.store.push(decl(&s));
                self.new_var(format!(
                    "trade_when_step({t}, {x}, {e}, store.{s})[np.newaxis, :]"
                ))
            }
            _ => {
                let d: u32 = num("d")?
                    .parse::<f64>()
                    .map(|v| v as u32)
                    .map_err(|_| "d must be a number")?;
                let x = self.emit(&expr_of("x")?, 1)?;
                let r = self.emit(&expr_of("r")?, d)?;
                let (k, refresh) = (num("k")?, num("refresh")?);
                self.store.push(decl(&s));
                self.store.push(format!("\"{s}_age\""));
                self.lines.push(format!(
                    "    if store.{s} is None or store.{s}_age is None or store.{s}_age >= {refresh}:"
                ));
                self.lines.push(format!(
                    "        store.{s} = kmeans_labels(_tail({r}, {d}).T, {k})"
                ));
                self.lines.push(format!("        store.{s}_age = 0"));
                self.lines.push(format!("    store.{s}_age = store.{s}_age + 1"));
                // kmeans_labels and group_neutralize are inlined through these names.
                self.ops_used.push("group_neutralize".into());
                return Ok(self.new_var(format!("group_neutralize({x}, store.{s})[np.newaxis, :]")));
            }
        };
        self.lines.push(format!("    store.{s} = {v}[-1]"));
        Ok(v)
    }

    /// The fields' loading and preparation lines, the data the decorator lists, the lookback.
    #[allow(clippy::type_complexity)]
    fn loads(&mut self) -> Result<(Vec<String>, Vec<String>, u32, Vec<(String, Vec<String>)>), String> {
        let mut lines = Vec::new();
        let mut data_ids = Vec::new();
        let mut lookback = 0u32;
        let mut prep_used = Vec::new();
        let mut need_adj = false;
        for fid in self.order.clone() {
            let base = self.need[&fid].saturating_sub(1);
            if base > self.opts.max_lookback {
                return Err(format!(
                    "the windows on '{fid}' need {base} days of history; the most is {}: use shorter windows",
                    self.opts.max_lookback
                ));
            }
            let room = self.opts.max_lookback - base;
            let mut used = 0u32;
            let var = format!("fv_{}", ident(&fid));
            let access = if is_identifier(&fid) {
                format!("data.{fid}")
            } else {
                format!("getattr(data, \"{fid}\")")
            };
            lines.push(format!("    {var} = clean({access})"));
            let mut applied = Vec::new();
            for step in (self.opts.prep)(&fid) {
                let step = step.trim().to_string();
                if fid == "adjfactor" {
                    break;
                }
                if step == "adjust_split" || step == "adjust_split()" {
                    need_adj = true;
                    lines.push(format!("    {var} = adjust_per_share({var}, _adj)"));
                    applied.push("adjust_split".to_string());
                    continue;
                }
                if step.starts_with("adjust_split_inverse") {
                    need_adj = true;
                    lines.push(format!("    {var} = adjust_per_share({var}, _adj, inverse=True)"));
                    applied.push("adjust_split_inverse".to_string());
                    continue;
                }
                let (name, kws) = parse_step(&step)?;
                let Some(sp) = self.lib.spec(&name).cloned() else {
                    return Err(format!("preparation step '{step}': unknown operator"));
                };
                if !matches!(sp.kind, OpKind::Row | OpKind::Series) {
                    return Err(format!(
                        "preparation step '{step}' must be a row or series operator"
                    ));
                }
                let mut kws = kws;
                if sp.name == "ffill" {
                    let want: u32 = kws
                        .iter()
                        .find(|(k, _)| k == "limit")
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(250);
                    let lim = want.min(room.saturating_sub(used));
                    if lim < want {
                        self.warn.push(format!(
                            "{fid}: forward-fill shortened from {want} to {lim} days to fit the lookback"
                        ));
                    }
                    if lim == 0 {
                        continue;
                    }
                    used += lim;
                    kws.retain(|(k, _)| k != "limit");
                    kws.push(("limit".into(), lim.to_string()));
                }
                self.ops_used.push(sp.fe_name.clone());
                let args: String = kws.iter().map(|(k, v)| format!(", {k}={v}")).collect();
                lines.push(format!("    {var} = {}({var}{args})", sp.name));
                applied.push(if kws.is_empty() {
                    sp.name.clone()
                } else {
                    format!(
                        "{}({})",
                        sp.name,
                        kws.iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                });
            }
            prep_used.push((fid.clone(), applied));
            data_ids.push(fid.clone());
            lookback = lookback.max(base + used);
        }
        if need_adj {
            if !data_ids.iter().any(|d| d == "adjfactor") {
                data_ids.push("adjfactor".into());
            }
            lines.insert(0, "    _adj = data.adjfactor".into());
        }
        // The rows the alpha reads, today included: one more than the days before today, so the
        // setting is enough whether or not BRAIN counts today in its lookback.
        let lookback = (lookback + 1).min(self.opts.max_lookback);
        Ok((lines, data_ids, lookback, prep_used))
    }
}

/// A preparation step (`winsorize(std=3)`, `ffill(limit=66)`, `rank`) as name and keywords.
fn parse_step(step: &str) -> Result<(String, Vec<(String, String)>), String> {
    let Some(open) = step.find('(') else {
        return Ok((step.to_string(), Vec::new()));
    };
    let name = step[..open].trim().to_string();
    let inner = step[open + 1..].trim_end_matches(')');
    let mut kws = Vec::new();
    let positional_names = ["std", "limit"];
    for (i, part) in split_top(inner).into_iter().enumerate() {
        match part.split_once('=') {
            Some((k, v)) => kws.push((k.trim().to_string(), v.trim().to_string())),
            None if i == 0 && name == "winsorize" => kws.push((positional_names[0].into(), part)),
            None if i == 0 && name == "ffill" => kws.push((positional_names[1].into(), part)),
            None => return Err(format!("preparation step '{step}': name its values (std=3)")),
        }
    }
    Ok((name, kws))
}

/// `X`, `Y`, `Z`, `X2`: a field to fill in.
pub fn is_placeholder(name: &str) -> bool {
    let mut c = name.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_uppercase()) && {
        let rest: String = c.collect();
        rest.is_empty() || (rest.len() == 1 && rest.chars().all(|d| d.is_ascii_digit()))
    }
}

/// The placeholders an expression uses, sorted.
pub fn placeholders(source: &str) -> Vec<String> {
    let parsed = pw_fx::parse(source);
    let mut out: Vec<String> = Vec::new();
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Ident(n) if is_placeholder(n) => {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
            ExprKind::Unary { expr, .. } => walk(expr, out),
            ExprKind::Binary { lhs, rhs, .. } => {
                walk(lhs, out);
                walk(rhs, out);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                walk(cond, out);
                walk(then, out);
                walk(otherwise, out);
            }
            ExprKind::Call { args, .. } => args.iter().for_each(|a| walk(&a.value, out)),
            _ => {}
        }
    }
    let mut assigned = HashSet::new();
    for st in &parsed.program.stmts {
        match &st.kind {
            StmtKind::Assign { name, value } => {
                walk(value, &mut out);
                assigned.insert(name.name.clone());
            }
            StmtKind::Expr(e) => walk(e, &mut out),
            StmtKind::Error => {}
        }
    }
    out.retain(|p| !assigned.contains(p));
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts_with<'a>(b: &[(&str, &str)]) -> Options<'a> {
        Options {
            bindings: b.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Options::default()
        }
    }

    #[test]
    fn the_library_reads_every_operator_with_its_kind() {
        let lib = library();
        let ops = lib.operators();
        assert!(ops.len() + STATEFUL.len() >= 102, "{}", ops.len());
        let get = |n: &str| lib.spec(n).unwrap_or_else(|| panic!("{n}"));
        assert_eq!(get("ts_std_dev").name, "ts_std");
        assert_eq!(get("ts_mean").kind, OpKind::Ts);
        assert_eq!(get("rank").kind, OpKind::Row);
        assert_eq!(get("group_rank").kind, OpKind::Group);
        assert_eq!(get("ffill").kind, OpKind::Series);
        assert_eq!(get("ts_efficiency_ratio").category, "custom");
        assert!(lib.spec("clean").is_none(), "plumbing is not an operator");
        assert_eq!(get("add").params, ["filter"]);
        assert!(get("add").vararg);
        assert!(lib.suggest("ts_men").contains(&"ts_mean".to_string()));
    }

    #[test]
    fn nested_windows_set_the_lookback_and_only_used_operators_are_inlined() {
        let c = compile("ts_mean(ts_delta(close, 5), 10)", &Options::default()).unwrap();
        // 10-day mean of a 5-day change: 10 + 5 rows (the change needs one more than its window).
        assert_eq!(c.lookback, 15, "{}", c.code);
        assert!(c.code.contains("def ts_mean(") && c.code.contains("def ts_delta("));
        assert!(!c.code.contains("def ts_corr("), "only what it uses");
        // Only the field you chose: no adjfactor unless split adjustment is asked for.
        assert!(c.code.contains("@alpha(\n    data=[\"close\"]"), "{}", c.code);
        assert!(!c.code.contains("adjfactor"), "{}", c.code);
        assert_eq!(c.fields, ["close"]);
        assert_eq!(c.operators, ["ts_mean", "ts_delta"]);
        // Asked for, a per-share price is split-adjusted through adjfactor.
        static ADJUST: fn(&str) -> Vec<String> = |id| FieldPrep::infer(id, None).steps(PrepMode::Auto, true);
        let adjusted = compile(
            "ts_mean(ts_delta(close, 5), 10)",
            &Options {
                prep: &ADJUST,
                ..Options::default()
            },
        )
        .unwrap();
        assert!(
            adjusted
                .code
                .contains("@alpha(\n    data=[\"close\", \"adjfactor\"]"),
            "{}",
            adjusted.code
        );
        assert!(
            adjusted.code.contains("adjust_per_share(fv_close, _adj)"),
            "a per-share price is split-adjusted"
        );
    }

    #[test]
    fn fast_expression_syntax_compiles() {
        let c = compile(
            "a = rank(ts_delta(X, 5)); b = ts_zscore(Y, 20); a > 0.5 && !(b < 0) ? -a : winsorize(b, std=3)",
            &opts_with(&[("X", "fnd6_sales"), ("Y", "volume")]),
        )
        .unwrap();
        assert_eq!(c.fields, ["fnd6_sales", "volume"]);
        assert!(
            c.resolved.contains("fnd6_sales") && !c.resolved.contains('X'),
            "{}",
            c.resolved
        );
        assert!(
            c.code.contains("ffill(fv_fnd6_sales, limit="),
            "a fundamental is forward-filled: {}",
            c.code
        );
        assert!(c.code.contains("winsorize, "), "{}", c.code);
        assert!(c.code.contains("std=3"), "{}", c.code);
        assert!(
            compile("rank(X)", &Options::default())
                .unwrap_err()
                .contains("placeholder X")
        );
        assert!(
            compile("rank(1)", &Options::default())
                .unwrap_err()
                .contains("constant")
        );
        assert!(
            compile("ts_men(close, 5)", &Options::default())
                .unwrap_err()
                .contains("ts_mean")
        );
        assert!(compile("vec_sum(close)", &Options::default()).is_err());
        assert!(
            compile("ts_mean(close, 400)", &Options::default())
                .unwrap_err()
                .contains("the most is 260")
        );
    }

    #[test]
    fn stateful_operators_get_their_store_and_must_be_outermost() {
        let c = compile("hump(rank(close), 0.02)", &Options::default()).unwrap();
        assert!(
            c.code.contains("store=[{\"name\": \"s1\", \"dims\": \"i\""),
            "{}",
            c.code
        );
        assert!(c.code.contains("store.s1 = "));
        assert!(
            compile("ts_mean(hump(close), 5)", &Options::default())
                .unwrap_err()
                .contains("outermost")
        );
        let k = compile(
            "cluster_neutralize(-ts_mean(returns, 5), returns, d=60, k=20, refresh=20)",
            &Options::default(),
        )
        .unwrap();
        assert!(
            k.code.contains("kmeans_labels(") && k.code.contains("def kmeans_labels("),
            "{}",
            k.code
        );
        assert_eq!(k.lookback, 60, "60 days of returns to cluster on");
    }

    /// Compiled alphas pass BRAIN's rules as Pitwall checks them, and run for every day of a
    /// synthetic history (the universe growing half-way) with the local Python and NumPy.
    #[test]
    fn compiled_alphas_pass_the_checks_and_run() {
        let exprs = [
            "-rank(ts_delta(close, 5))",
            "ts_mean(ts_delta(close, 1), 5)",
            "rank(ts_sum(returns, 120) - ts_sum(returns, 20))",
            "-ts_corr(rank(close), rank(volume), 10)",
            "group_neutralize(rank(fnd6_sales / cap), bucket(rank(cap), 10))",
            "a = ts_zscore(close, 20); b = rank(volume); a > 0 && b < 0.5 ? -a : zscore(winsorize(a, std=3))",
            "hump(-rank(ts_delta(close, 3)), 0.01)",
            "ema(rank(returns), 0.2)",
            "trade_when(ts_delta(close, 1), -rank(returns), volume < 0)",
            "cluster_neutralize(-ts_mean(returns, 5), returns, d=20, k=4, refresh=5)",
            "ts_pca_neutralize(-ts_delta(close, 5), returns, 30, 2)",
            "-rank(close - ts_fft_smooth(close, 40, 4))",
            "rank(ts_efficiency_ratio(close, 20)) * sign(ts_delta(close, 20))",
            "ts_regression(close, volume, 30, rettype=2)",
            "quantile(ts_rank(close, 20), driver=gaussian)",
        ];
        let python = crate::harness::find_python("");
        for e in exprs {
            let c = compile(e, &Options::default()).unwrap_or_else(|err| panic!("{e}: {err}"));
            let report = crate::check(&c.code, &pw_fx::NoCatalog);
            assert!(
                report.is_simulatable(),
                "{e}: {:#?}\n{}",
                report.diagnostics,
                c.code
            );
            if python.is_none() {
                continue;
            }
            let run = crate::harness::run(
                &c.code,
                &c.fields,
                &crate::harness::HarnessOptions {
                    lookback: c.lookback.max(1),
                    days: 24,
                    instruments: 40,
                    ..Default::default()
                },
            );
            if run.error.as_ref().is_some_and(|x| x.kind == "numpy") {
                eprintln!("no NumPy here: the run was skipped");
                return;
            }
            assert!(run.ok, "{e}: {:?}\n{}", run.error, c.code);
            assert_eq!(run.days_run, 24, "{e}");
        }
    }

    #[test]
    fn placeholders_are_found_and_preparation_follows_the_kind() {
        assert_eq!(placeholders("a = rank(X); a + ts_mean(Y, 5) + close"), ["X", "Y"]);
        let f = FieldPrep::infer("anl4_eps_mean", Some("analyst"));
        assert_eq!(f.kind, PrepKind::Analyst);
        assert!(f.per_share);
        // Split adjustment (which reads adjfactor) only when asked for.
        assert_eq!(f.steps(PrepMode::Auto, false), ["ffill(limit=66)"]);
        assert_eq!(f.steps(PrepMode::Auto, true), ["adjust_split", "ffill(limit=66)"]);
        assert_eq!(
            FieldPrep::infer("volume", None).steps(PrepMode::Robust, true),
            ["adjust_split_inverse", "winsorize(std=4)"]
        );
        assert_eq!(
            FieldPrep::infer("volume", None).steps(PrepMode::Robust, false),
            ["winsorize(std=4)"]
        );
        assert!(
            FieldPrep::infer("x", None)
                .steps(PrepMode::Minimal, true)
                .is_empty()
        );
    }

    #[test]
    fn group_fields_are_read_as_labels_cleaned_only() {
        let c = compile("group_rank(ts_delta(close, 5), industry)", &Options::default()).unwrap();
        assert!(c.warnings.is_empty(), "{:?}", c.warnings);
        assert!(c.code.contains("data=[\"close\", \"industry\""), "{}", c.code);
        assert!(
            c.code.contains("# prep:       close: clean; industry: clean\n"),
            "{}",
            c.code
        );
        assert_eq!(
            FieldPrep::infer("sector", Some("fundamental")).kind,
            PrepKind::Group
        );
        assert!(
            FieldPrep::infer("industry", None)
                .steps(PrepMode::Robust, true)
                .is_empty()
        );
    }
}
