//! What the compiler knows about the user's account: data fields and operators.
//!
//! Nothing here is bundled BRAIN content. A catalog is filled at run time from the user's own
//! `/data-fields` and `/operators` responses. With an empty catalog the compiler still parses, formats,
//! hashes and runs the structural lints; it simply skips checks that need account knowledge.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Grouping fields that BRAIN excludes when counting fields, datasets and pyramids.
pub const GROUPING_FIELDS: &[&str] = &[
    "country",
    "industry",
    "subindustry",
    "currency",
    "market",
    "sector",
    "exchange",
    "split",
    "adjfactor",
];

/// Group fields every BRAIN equity scope offers, known before any catalog sync (and in scopes whose
/// price-volume dataset is not synced yet). A synced catalog's own entry for a field wins, and a
/// dataset's other group fields come from the catalog.
pub const COMMON_GROUP_FIELDS: &[&str] = &[
    "sector",
    "industry",
    "subindustry",
    "market",
    "country",
    "exchange",
    "currency",
];

/// The built-in description of a common group field.
pub fn common_group(id: &str) -> Option<FieldInfo> {
    COMMON_GROUP_FIELDS.contains(&id).then(|| FieldInfo {
        id: id.to_string(),
        kind: FieldKind::Group,
        dataset: None,
        category: None,
    })
}

/// Operators that BRAIN does not count toward Power Pool operator limits.
pub const UNCOUNTED_OPERATORS: &[&str] = &["ts_backfill", "group_backfill"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FieldKind {
    Matrix,
    Vector,
    Group,
    Unknown,
}

impl FieldKind {
    /// Maps BRAIN's `type` strings (`MATRIX`, `VECTOR`, `GROUP`).
    pub fn from_brain(s: &str) -> Self {
        match s.to_ascii_uppercase().as_str() {
            "MATRIX" => FieldKind::Matrix,
            "VECTOR" => FieldKind::Vector,
            "GROUP" => FieldKind::Group,
            _ => FieldKind::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldInfo {
    pub id: String,
    pub kind: FieldKind,
    pub dataset: Option<String>,
    pub category: Option<String>,
}

/// Which kind of expression is being compiled. Operators carry the scopes they are valid in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum Scope {
    #[default]
    Regular,
    Selection,
    Combo,
}

impl Scope {
    pub fn from_brain(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "REGULAR" => Some(Scope::Regular),
            "SELECTION" => Some(Scope::Selection),
            "COMBO" => Some(Scope::Combo),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    /// Default value as written in the operator definition; `None` means the parameter is required.
    /// A default that only names a value to choose (`nth = k`, `lookback = d`) is a placeholder,
    /// not a value: the parameter is required all the same (see [`Param::required`]).
    pub default: Option<String>,
    /// BRAIN takes this parameter only by name (`kth_element(x, 20, k=1)`), as it said when a
    /// simulation gave it by position. Learned from the account's own refusals, never assumed.
    #[serde(default)]
    pub by_name: bool,
    /// From another form of the definition (`bucket(x, buckets = "…")` beside
    /// `bucket(x, range = "…")`): accepted by name, never written out by default.
    #[serde(default)]
    pub alternative: bool,
    /// How this account's BRAIN wants a word value written, learned from its refusals: quoted
    /// (`side="long"`) or bare (`side=long`). `None`: as the definition writes its default.
    #[serde(default)]
    pub quoted: Option<bool>,
}

/// The kind of value a keyword takes, as its definition's default shows it. Pitwall writes values
/// the way the account's own definition does: `one_side(x, side = long)` takes a bare word
/// (`side=short`), `ts_quantile(x, d, driver="gaussian")` a quoted one, `dense = false` a lowercase
/// boolean. Nothing is listed per operator: every operator's definition says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    Boolean,
    /// A number; `nan` and `inf` count.
    Number,
    /// A quoted string (`driver="gaussian"`, `range="0, 1, 0.1"`).
    Quoted,
    /// A bare word naming a choice (`side = long`, `driver = gaussian`).
    Word,
    /// Nothing is known (no default, or one that is not a value).
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub params: Vec<Param>,
    /// True when the definition ends with `...` (any number of further arguments).
    pub variadic: bool,
}

impl Signature {
    /// Parses a BRAIN operator definition such as `ts_rank(x, d, constant = 0)`. The first call
    /// gives the parameters, so `add(x, y, filter = false), x + y` gives `add`'s; a definition
    /// with several forms (`bucket(x, range = "…")` or `bucket(x, buckets = "…")`) adds the
    /// other forms' parameters as alternatives. Curly quotes and `…` are read as BRAIN's pages
    /// write them. Returns `None` for definitions that are not a call (`input1 < input2`).
    pub fn parse(definition: &str) -> Option<Self> {
        let definition = definition
            .replace(['\u{201c}', '\u{201d}'], "\"")
            .replace(['\u{2018}', '\u{2019}'], "'")
            .replace('\u{2026}', "...");
        let open = definition.find('(')?;
        let name = definition[..open].trim();
        if !is_identifier(name) {
            return None;
        }
        let mut sig = Self::parse_call(&definition[open + 1..])?;
        // Further forms of the same operator: their own parameters are alternatives.
        let mut rest = &definition[open + 1..];
        while let Some(at) = rest
            .find(&format!("{name}("))
            .or_else(|| rest.find(&format!("{name} (")))
        {
            let before = rest[..at].chars().next_back();
            let after = &rest[at + name.len()..];
            let Some(paren) = after.find('(') else { break };
            if !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                && let Some(other) = Self::parse_call(&after[paren + 1..])
            {
                for mut p in other.params {
                    if sig.param(&p.name).is_none() && p.default.is_some() {
                        p.alternative = true;
                        sig.params.push(p);
                    }
                }
            }
            rest = &after[paren + 1..];
        }
        Some(sig)
    }

    /// The parameters between a call's parentheses (`after_open` starts just after `(`).
    fn parse_call(after_open: &str) -> Option<Self> {
        let inner = balanced(after_open)?;
        let mut params = Vec::new();
        let mut variadic = false;
        for (n, piece) in split_top_level(inner).into_iter().enumerate() {
            let piece = piece.trim();
            if piece.is_empty() {
                continue;
            }
            // `ts_step(1)`: an example value stands for the one argument.
            if piece.parse::<f64>().is_ok() {
                params.push(Param {
                    name: format!("arg{}", n + 1),
                    default: None,
                    by_name: false,
                    alternative: false,
                    quoted: None,
                });
                continue;
            }
            // `..` outside quotes (`replace(x, target="v1 v2 ..vn")` has it inside one).
            if piece.split('"').step_by(2).any(|outside| outside.contains("..")) {
                variadic = true;
                let rest = piece.replace("...", "").replace("..", "");
                if rest.trim().is_empty() {
                    continue;
                }
                params.push(Param::positional(&rest)?);
                continue;
            }
            // `range = "0, 1, 0.1" or buckets = "2,5,6,7,10"`: one parameter or the other.
            for (i, piece) in split_or(piece).into_iter().enumerate() {
                match piece.split_once('=') {
                    Some((name, default)) if !name.contains(['"', '(']) && !default.starts_with('=') => {
                        let name = name.trim();
                        if !is_identifier(name) {
                            return None;
                        }
                        params.push(Param {
                            name: name.to_string(),
                            default: Some(default.trim().to_string()),
                            by_name: false,
                            alternative: i > 0,
                            quoted: None,
                        });
                    }
                    _ if i > 0 => {}
                    _ => params.push(Param::positional(piece)?),
                }
            }
        }
        Some(Signature { params, variadic })
    }

    /// How many arguments a call must give (placeholders such as `nth = k` included).
    pub fn required(&self) -> usize {
        self.params.iter().filter(|p| p.required()).count()
    }

    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|p| p.name == name)
    }

    /// How many arguments may be given by position. Parameters after the last one that is required
    /// (or whose default is a placeholder, as in `lookback = d`) have real defaults, and BRAIN
    /// accepts those only by name: `ts_rank(x, 20, constant = 1)`, never `ts_rank(x, 20, 1)`. A
    /// parameter BRAIN said it takes only by name ends the positions too.
    pub fn positional_limit(&self) -> usize {
        self.params
            .iter()
            .position(|p| p.by_name)
            .unwrap_or(self.params.len())
            .min(
                self.params
                    .iter()
                    .rposition(|p| p.required())
                    .map_or(0, |i| i + 1),
            )
    }

    /// Records what BRAIN said about a parameter: that a call must give it, and (when `by_name`)
    /// that it must be given by name. A parameter the definition did not list is added, so the
    /// compiler asks for it from then on.
    /// Records how BRAIN wants `param`'s word values written in this account (see [`Param::quoted`]).
    pub fn learn_quoting(&mut self, param: &str, quoted: bool) {
        if let Some(p) = self.params.iter_mut().find(|p| p.name == param) {
            p.quoted = Some(quoted);
        }
    }

    pub fn learn(&mut self, param: &str, by_name: bool) {
        match self.params.iter_mut().find(|p| p.name == param) {
            Some(p) => {
                if !by_name {
                    p.default = None;
                }
                p.by_name |= by_name;
            }
            None => self.params.push(Param {
                name: param.to_string(),
                default: None,
                by_name: true,
                alternative: false,
                quoted: None,
            }),
        }
    }
}

impl Param {
    fn positional(text: &str) -> Option<Self> {
        // `input 3` in a definition means `input3`; `rank(x)` (as in `bucket(rank(x), …)`) is an
        // example of what to pass for `x`.
        let mut text = text.trim();
        while let (Some(open), true) = (text.find('('), text.ends_with(')')) {
            text = text[open + 1..text.len() - 1].trim();
        }
        let name: String = text.split_whitespace().collect();
        is_identifier(&name).then_some(Param {
            name,
            default: None,
            by_name: false,
            alternative: false,
            quoted: None,
        })
    }

    /// True when the definition's default only names what to choose (`nth = k`, `lookback = d`,
    /// `factor = f`): a one-letter name standing for a value, not a value. BRAIN refuses a call
    /// that leaves such a parameter out ("Parameter "nth" is required"). Word defaults such as
    /// `driver = gaussian` or `side = long` are real values and stay optional.
    pub fn placeholder_default(&self) -> bool {
        self.default.as_deref().map(str::trim).is_some_and(|d| {
            // A single letter standing for a value (`nth = k`, `lookback = d`).
            let single = {
                let mut chars = d.chars();
                chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next().is_none()
            };
            // A list BRAIN writes with an ellipsis (`replace`'s `target = "v1 v2 ..vn"`,
            // `dest = "d1,d2,..dn"`): quoted placeholder names, never real values. The variadic
            // parse strips the unquoted ellipsis form, so any `..` left in a stored default is the
            // inside-quotes list form, a value only the caller can give. Without this, the default
            // looks like a real quoted word and gets written out verbatim, which BRAIN refuses
            // ("should be floating point numbers separated by one of ' '").
            let list = d.trim_matches(|c| c == '"' || c == '\'').contains("..");
            single || list
        })
    }

    /// True when a call must give this parameter: it has no default, or only a placeholder.
    pub fn required(&self) -> bool {
        !self.alternative && (self.default.is_none() || self.placeholder_default())
    }

    /// True when the parameter has a real default a call may leave out: it is then passed by name.
    pub fn optional(&self) -> bool {
        !self.required()
    }

    /// What kind of value this parameter takes, read from how the definition writes its default.
    pub fn value_kind(&self) -> ValueKind {
        let Some(d) = self.default.as_deref().map(str::trim).filter(|d| !d.is_empty()) else {
            return match self.quoted {
                Some(true) => ValueKind::Quoted,
                Some(false) => ValueKind::Word,
                None => ValueKind::Any,
            };
        };
        // What BRAIN said in this account wins over how the definition writes its default.
        if let Some(q) = self.quoted
            && !(d.eq_ignore_ascii_case("true")
                || d.eq_ignore_ascii_case("false")
                || d.parse::<f64>().is_ok())
        {
            return if q { ValueKind::Quoted } else { ValueKind::Word };
        }
        if d.eq_ignore_ascii_case("true") || d.eq_ignore_ascii_case("false") {
            ValueKind::Boolean
        } else if d.parse::<f64>().is_ok() || d.eq_ignore_ascii_case("nan") || d.eq_ignore_ascii_case("inf") {
            ValueKind::Number
        } else if d.starts_with(['"', '\'']) {
            ValueKind::Quoted
        } else if is_identifier(d)
            && !self.placeholder_default()
            && !["none", "null"].iter().any(|w| d.eq_ignore_ascii_case(w))
        {
            ValueKind::Word
        } else {
            ValueKind::Any
        }
    }

    /// True when the default is a literal (a number, a string, `true`/`false`, `nan`): such a
    /// parameter is passed by name.
    pub fn literal_default(&self) -> bool {
        let Some(d) = self.default.as_deref().map(str::trim) else {
            return false;
        };
        d.parse::<f64>().is_ok()
            || d.starts_with(['"', '\''])
            || ["true", "false", "nan", "inf", "none", "null"]
                .iter()
                .any(|w| d.eq_ignore_ascii_case(w))
    }
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The text up to the parenthesis that closes the one before it.
fn balanced(after_open: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (i, c) in after_open.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')') if depth == 0 => return Some(&after_open[..i]),
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// Splits `a = 1 or b = 2` (outside quotes) into its alternatives; anything else is one piece.
fn split_or(piece: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quote: Option<char> = None;
    let mut start = 0;
    let bytes = piece.as_bytes();
    for (i, c) in piece.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, ' ') if bytes.get(i + 1..i + 4) == Some(b"or ") => {
                out.push(&piece[start..i]);
                start = i + 4;
            }
            _ => {}
        }
    }
    out.push(&piece[start..]);
    if out.len() > 1 && out.iter().all(|p| p.contains('=')) {
        out.iter().map(|p| p.trim()).collect()
    } else {
        vec![piece]
    }
}

/// Splits on commas outside brackets and quotes.
fn split_top_level(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// Operators that take any number of inputs (at least the declared ones) even where their
/// definition does not say so.
pub const VARIADIC_OPERATORS: &[&str] = &["add", "multiply", "max", "min", "and", "or"];

/// A minimal signature for an operator your catalog lists but whose definition is not a call
/// (`input1 < input2`) or does not parse (`if_else(input1, input2, input 3)` aside, which does).
/// Used for argument counts only: names are not checked against it.
pub fn fallback_signature(operator: &str) -> Option<Signature> {
    let definition = match operator {
        "less" | "less_equal" | "greater" | "greater_equal" | "equal" | "not_equal" => "f(x, y)",
        "and" | "or" => "f(x, y, ..)",
        "not" | "is_nan" | "abs" | "sign" | "log" | "inverse" | "reverse" | "sqrt" => "f(x)",
        "if_else" => "f(condition, true_value, false_value)",
        "trade_when" => "f(condition, alpha, exit)",
        "add" | "multiply" => "f(x, y, .., filter = false)",
        "max" | "min" => "f(x, y, ..)",
        "subtract" => "f(x, y, filter = false)",
        "divide" | "power" | "signed_power" => "f(x, y)",
        "bucket" => "f(x, range = \"\", buckets = \"\")",
        "densify" => "f(x)",
        _ => return None,
    };
    let mut sig = Signature::parse(definition)?;
    sig.variadic |= VARIADIC_OPERATORS.contains(&operator);
    Some(sig)
}

/// BRAIN's operator definitions as its documentation gives them, for operators your catalog has not
/// told Pitwall about (operators never synced, or a definition that is not a call). Your catalog's
/// own definition always wins.
const BUILTIN_DEFINITIONS: &[&str] = &[
    // Arithmetic
    "abs(x)",
    "add(x, y, filter = false)",
    "arc_cos(x)",
    "arc_sin(x)",
    "arc_tan(x)",
    "densify(x)",
    "divide(x, y)",
    "exp(x)",
    "fraction(x)",
    "inverse(x)",
    "log(x)",
    "max(x, y, ..)",
    "min(x, y, ..)",
    "multiply(x, y, .., filter = false)",
    "nan_out(x, lower = 0, upper = 0)",
    "power(x, y)",
    "reverse(x)",
    "s_log_1p(x)",
    "sigmoid(x)",
    "sign(x)",
    "signed_power(x, y)",
    "sqrt(x)",
    "subtract(x, y, filter = false)",
    "tanh(x)",
    "to_nan(x, value = 0, reverse = false)",
    // Logical
    "and(input1, input2)",
    "if_else(input1, input2, input3)",
    "is_nan(input)",
    "not(x)",
    "or(input1, input2)",
    // Time series
    "days_from_last_change(x)",
    "hump(x, hump = 0.01)",
    "jump_decay(x, d, sensitivity = 0.5, force = 0.1)",
    "kth_element(x, d, k, ignore = \"NaN\")",
    "last_diff_value(x, d)",
    "ts_arg_max(x, d)",
    "ts_arg_min(x, d)",
    "ts_av_diff(x, d)",
    "ts_backfill(x, lookback = d, k = 1)",
    "ts_co_kurtosis(y, x, d)",
    "ts_co_skewness(y, x, d)",
    "ts_corr(x, y, d)",
    "ts_count_nans(x, d)",
    "ts_covariance(y, x, d)",
    "ts_decay_exp_window(x, d, factor = f)",
    "ts_decay_linear(x, d, dense = false)",
    "ts_delay(x, d)",
    "ts_delta(x, d)",
    "ts_entropy(x, d)",
    "ts_ir(x, d)",
    "ts_kurtosis(x, d)",
    "ts_max(x, d)",
    "ts_max_diff(x, d)",
    "ts_mean(x, d)",
    "ts_median(x, d)",
    "ts_min(x, d)",
    "ts_min_diff(x, d)",
    "ts_min_max_cps(x, d, f = 2)",
    "ts_min_max_diff(x, d, f = 0.5)",
    "ts_moment(x, d, k = 0)",
    "ts_partial_corr(x, y, z, d)",
    "ts_percentage(x, d, percentage = 0.5)",
    "ts_poly_regression(y, x, d, k = 1)",
    "ts_product(x, d)",
    "ts_quantile(x, d, driver = \"gaussian\")",
    "ts_rank(x, d, constant = 0)",
    "ts_regression(y, x, d, lag = 0, rettype = 0)",
    "ts_returns(x, d, mode = 1)",
    "ts_scale(x, d, constant = 0)",
    "ts_skewness(x, d)",
    "ts_std_dev(x, d)",
    "ts_sum(x, d)",
    "ts_target_tvr_decay(x, lambda_min = 0, lambda_max = 1, target_tvr = 0.1)",
    "ts_target_tvr_delta_limit(x, y, lambda_min = 0, lambda_max = 1, target_tvr = 0.1)",
    "ts_target_tvr_hump(x, lambda_min = 0, lambda_max = 1, target_tvr = 0.1)",
    "ts_theilsen(x, y, d)",
    "ts_triple_corr(x, y, z, d)",
    "ts_vector_neut(x, y, d)",
    "ts_vector_proj(x, y, d)",
    "ts_weighted_decay(x, k = 0.5)",
    "ts_zscore(x, d)",
    // Cross sectional
    "normalize(x, useStd = false, limit = 0.0)",
    "quantile(x, driver = gaussian, sigma = 1.0)",
    "rank(x, rate = 2)",
    "rank_by_side(x, rate = 2, scale = 1)",
    "regression_neut(y, x)",
    "regression_proj(y, x)",
    "scale(x, scale = 1, longscale = 1, shortscale = 1)",
    "scale_down(x, constant = 0)",
    "truncate(x, maxPercent = 0.01)",
    "vector_neut(x, y)",
    "vector_proj(x, y)",
    "winsorize(x, std = 4)",
    "zscore(x)",
    // Vector
    "vec_avg(x)",
    "vec_choose(x, nth = k)",
    "vec_count(x)",
    "vec_ir(x)",
    "vec_kurtosis(x)",
    "vec_max(x)",
    "vec_min(x)",
    "vec_norm(x)",
    "vec_percentage(x, percentage = 0.5)",
    "vec_powersum(x, constant = 2)",
    "vec_range(x)",
    "vec_skewness(x)",
    "vec_stddev(x)",
    "vec_sum(x)",
    // Transformational
    "trade_when(x, y, z)",
    // Group
    "group_backfill(x, group, d, std = 4.0)",
    "group_cartesian_product(g1, g2)",
    "group_count(x, group)",
    "group_extra(x, weight, group)",
    "group_max(x, group)",
    "group_mean(x, weight, group)",
    "group_median(x, group)",
    "group_min(x, group)",
    "group_neutralize(x, group)",
    "group_normalize(x, group, constantCheck = false, tolerance = 0.01, scale = 1)",
    "group_percentage(x, group, percentage = 0.5)",
    "group_rank(x, group)",
    "group_scale(x, group)",
    "group_std_dev(x, group)",
    "group_sum(x, group)",
    "group_vector_neut(x, y, g)",
    "group_vector_proj(x, y, g)",
    "group_zscore(x, group)",
];

/// The signature BRAIN documents for an operator, when Pitwall knows it.
/// Keyword choices that are BRAIN's own, not learned: the values a keyword takes, always written
/// bare as BRAIN's definition writes them (`one_side(x, side=long)`, `one_side(x, side=short)`).
/// Nothing a simulation message says changes them.
pub const FIXED_CHOICES: &[(&str, &str, &[&str])] = &[("one_side", "side", &["long", "short"])];

/// The values a keyword of an operator must take, when BRAIN fixes them.
pub fn fixed_choices(operator: &str, param: &str) -> Option<&'static [&'static str]> {
    FIXED_CHOICES
        .iter()
        .find(|(o, p, _)| *o == operator && *p == param)
        .map(|(_, _, c)| *c)
}

pub fn builtin_signature(operator: &str) -> Option<Signature> {
    let definition = BUILTIN_DEFINITIONS
        .iter()
        .find(|d| d.split('(').next() == Some(operator))?;
    let mut sig = Signature::parse(definition)?;
    sig.variadic |= VARIADIC_OPERATORS.contains(&operator);
    Some(sig)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperatorInfo {
    pub name: String,
    pub scopes: Vec<Scope>,
    pub category: Option<String>,
    pub signature: Option<Signature>,
}

/// Account knowledge used by analysis and linting.
pub trait Catalog {
    fn field(&self, id: &str) -> Option<FieldInfo>;
    fn operator(&self, name: &str) -> Option<OperatorInfo>;
    /// False when no field metadata is loaded (unknown identifiers are then not errors).
    fn knows_fields(&self) -> bool;
    /// False when no operator metadata is loaded (unknown operators are then not errors).
    fn knows_operators(&self) -> bool;
    /// Why BRAIN refused this keyword of this operator before, with these values (the values as
    /// written, empty when any value was refused). `None` when it never did.
    fn refusal(&self, _operator: &str, _keyword: &str) -> Option<Refusal> {
        None
    }
    /// Every operator the catalog lists (empty when it cannot list them).
    fn operator_names(&self) -> Vec<String> {
        Vec::new()
    }
    /// Why an operator BRAIN lists is not used in this account (not open to every account and not
    /// shown to work here, refused by BRAIN, or turned off). `None` when it is used or unknown.
    fn withheld(&self, _name: &str) -> Option<String> {
        None
    }
}

/// The operator that reduces a VECTOR field to one value per instrument: `preferred` when the
/// account lists it, else another one-input operator of the account's Vector category (never one
/// that filters, which keeps a vector). Before the operators are synced, `preferred` (the
/// simulation's pre-flight then decides). `None` when the account lists no reducer at all.
pub fn vector_reducer(catalog: &dyn Catalog, preferred: &str) -> Option<String> {
    if !catalog.knows_operators() {
        return Some(preferred.to_string());
    }
    if catalog.operator(preferred).is_some_and(|o| reduces_vectors(&o)) {
        return Some(preferred.to_string());
    }
    let mut names = catalog.operator_names();
    names.sort();
    names
        .into_iter()
        .filter_map(|n| catalog.operator(&n))
        .find(reduces_vectors)
        .map(|o| o.name)
}

/// A one-input operator of the Vector category that keeps the shape of a value (not `vec_filter`).
pub fn reduces_vectors(o: &OperatorInfo) -> bool {
    o.category
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("vector"))
        && !o.name.contains("filter")
        && (o.scopes.is_empty() || o.scopes.contains(&Scope::Regular))
        && o.signature
            .as_ref()
            .is_some_and(|s| !s.variadic && s.required() == 1)
}

/// BRAIN refused a keyword argument before: what it said, and the values it refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub message: String,
    pub values: Vec<String>,
}

/// A catalog that knows nothing: structural checks only.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoCatalog;

impl Catalog for NoCatalog {
    fn field(&self, id: &str) -> Option<FieldInfo> {
        common_group(id)
    }
    fn operator(&self, _name: &str) -> Option<OperatorInfo> {
        None
    }
    fn knows_fields(&self) -> bool {
        false
    }
    fn knows_operators(&self) -> bool {
        false
    }
}

/// An in-memory catalog, typically loaded from the local database.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct MemoryCatalog {
    pub fields: HashMap<String, FieldInfo>,
    pub operators: HashMap<String, OperatorInfo>,
    /// Keyword arguments BRAIN refused before, by `operator.keyword`.
    #[serde(default)]
    pub refusals: HashMap<String, Refusal>,
    /// Operators BRAIN lists that this account does not use, with why.
    #[serde(default)]
    pub withheld: HashMap<String, String>,
}

impl MemoryCatalog {
    pub fn add_field(&mut self, info: FieldInfo) -> &mut Self {
        self.fields.insert(info.id.clone(), info);
        self
    }

    pub fn add_operator(&mut self, info: OperatorInfo) -> &mut Self {
        self.operators.insert(info.name.clone(), info);
        self
    }

    /// Adds an operator from a BRAIN-style definition string, valid in the given scopes.
    pub fn add_operator_definition(
        &mut self,
        definition: &str,
        scopes: &[Scope],
        category: Option<&str>,
    ) -> &mut Self {
        let name = definition
            .split('(')
            .next()
            .unwrap_or(definition)
            .trim()
            .to_string();
        self.add_named_operator(&name, definition, scopes, category)
    }

    /// Adds an operator by its name, with BRAIN's definition (which may not name it: `less` is
    /// defined as `input1 < input2`).
    pub fn add_named_operator(
        &mut self,
        name: &str,
        definition: &str,
        scopes: &[Scope],
        category: Option<&str>,
    ) -> &mut Self {
        let mut signature = Signature::parse(definition);
        if let Some(sig) = signature.as_mut() {
            sig.variadic |= VARIADIC_OPERATORS.contains(&name);
        }
        self.add_operator(OperatorInfo {
            name: name.to_string(),
            scopes: scopes.to_vec(),
            category: category.map(str::to_string),
            signature,
        })
    }
}

impl Catalog for MemoryCatalog {
    fn field(&self, id: &str) -> Option<FieldInfo> {
        self.fields.get(id).cloned().or_else(|| common_group(id))
    }
    fn operator(&self, name: &str) -> Option<OperatorInfo> {
        self.operators.get(name).cloned()
    }
    fn knows_fields(&self) -> bool {
        !self.fields.is_empty()
    }
    fn knows_operators(&self) -> bool {
        !self.operators.is_empty()
    }
    fn refusal(&self, operator: &str, keyword: &str) -> Option<Refusal> {
        self.refusals.get(&format!("{operator}.{keyword}")).cloned()
    }
    fn operator_names(&self) -> Vec<String> {
        self.operators.keys().cloned().collect()
    }
    fn withheld(&self, name: &str) -> Option<String> {
        self.withheld.get(name).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_group_fields_are_known_before_any_sync() {
        assert_eq!(NoCatalog.field("industry").unwrap().kind, FieldKind::Group);
        assert!(NoCatalog.field("close").is_none());
        let mut c = MemoryCatalog::default();
        c.add_field(FieldInfo {
            id: "close".into(),
            kind: FieldKind::Matrix,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        assert_eq!(
            c.field("subindustry").unwrap().kind,
            FieldKind::Group,
            "known even when pv1's groups are not synced"
        );
        // A synced entry wins over the built-in one.
        c.add_field(FieldInfo {
            id: "sector".into(),
            kind: FieldKind::Group,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        assert_eq!(c.field("sector").unwrap().dataset.as_deref(), Some("pv1"));
        let report = crate::check(
            "group_neutralize(rank(close), industry)",
            &c,
            &crate::CheckOptions::default(),
        );
        assert!(report.is_simulatable(), "{:?}", report.diagnostics);
    }

    #[test]
    fn parses_definitions_with_defaults_and_variadics() {
        let s = Signature::parse("ts_rank(x, d, constant = 0)").unwrap();
        assert_eq!(s.required(), 2);
        assert_eq!(s.param("constant").unwrap().default.as_deref(), Some("0"));
        assert!(!s.variadic);

        let s = Signature::parse("bucket(x, range=\"0, 1, 0.1\")").unwrap();
        assert_eq!(
            s.param("range").unwrap().default.as_deref(),
            Some("\"0, 1, 0.1\"")
        );

        let s = Signature::parse("max(x, y, ..)").unwrap();
        assert!(s.variadic);
        assert_eq!(s.required(), 2);
    }

    #[test]
    fn non_call_definitions_have_no_signature() {
        assert!(Signature::parse("x + y").is_none());
        assert!(Signature::parse("").is_none());
    }

    #[test]
    fn field_kind_from_brain_strings() {
        assert_eq!(FieldKind::from_brain("vector"), FieldKind::Vector);
        assert_eq!(FieldKind::from_brain("GROUP"), FieldKind::Group);
        assert_eq!(FieldKind::from_brain("?"), FieldKind::Unknown);
    }
}
