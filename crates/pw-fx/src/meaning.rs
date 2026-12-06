//! What a Regular expression means, beyond whether it compiles: the mistakes of combining data and
//! operators that BRAIN would simulate anyway, or refuse late, and that a researcher would never
//! mean. ACE Studio's validator checks operators' arguments; these check what the arguments are.
//!
//! Errors (never simulated):
//! - **FX0018** a group field (`industry`, `sector`, a dataset's GROUP field) used as a number:
//!   `rank(industry)`, `ts_mean(sector, 20)`, the signal slot of `group_neutralize(industry, sector)`.
//!   A group is a label; it belongs in a group slot, or in `==`/`!=`.
//! - **FX0019** a constant where a signal should be: `x - x`, `x / x`, `ts_corr(x, x, d)`.
//!
//! Warnings (shown; Pitwall's own drafts are dropped for them, see [`DRAFT_REJECTS`]):
//! - **FX0110** quantities in different units added, subtracted or compared: a price and a
//!   volume, a price and a market value. Rank or zscore each first.
//! - **FX0112** a condition that is a number, not a comparison (`trade_when(close, …)`).
//! - **FX0113** the alpha itself is a condition: every stock gets 0 or 1.
//! - **FX0114** `log`, `sqrt` or `inverse` of a value that can be zero or negative (a return, a
//!   change, a z-score): NaN or infinite for many stocks. `s_log_1p` takes any sign.

use std::collections::HashMap;

use crate::ast::{BinOp, Expr, ExprKind, Program, StmtKind, UnaryOp};
use crate::catalog::{Catalog, FieldKind, builtin_signature};
use crate::diagnostic::Diagnostic;

/// Warnings for which Pitwall's own drafts (the grammar, templates, mutation, the AI's drafts) are
/// dropped rather than offered: a researcher would not mean them.
pub const DRAFT_REJECTS: &[&str] = &["FX0110", "FX0112", "FX0113", "FX0114"];

/// Operators whose result has no unit (a rank, a score, a correlation, a sign).
const UNITLESS: &[&str] = &[
    "rank",
    "zscore",
    "scale",
    "normalize",
    "quantile",
    "sign",
    "tanh",
    "sigmoid",
    "ts_rank",
    "ts_zscore",
    "ts_corr",
    "ts_ir",
    "ts_entropy",
    "ts_skewness",
    "ts_kurtosis",
    "ts_arg_max",
    "ts_arg_min",
    "group_rank",
    "group_zscore",
    "group_scale",
    "group_normalize",
    "winsorize",
    "ts_quantile",
    "hump",
    "s_log_1p",
];

/// Operators whose result keeps the unit of their first input (an average, a lag, a change).
const KEEPS_UNIT: &[&str] = &[
    "ts_mean",
    "ts_median",
    "ts_delay",
    "ts_delta",
    "ts_max",
    "ts_min",
    "ts_sum",
    "ts_decay_linear",
    "ts_decay_exp_window",
    "ts_backfill",
    "ts_av_diff",
    "ts_std_dev",
    "ts_product",
    "abs",
    "group_mean",
    "group_median",
    "group_neutralize",
    "group_backfill",
    "max",
    "min",
    "ts_max_diff",
    "ts_min_diff",
    "last_diff_value",
    "kth_element",
    "trade_when",
    "if_else",
    "vec_avg",
    "vec_sum",
    "vec_max",
    "vec_min",
    "vec_median",
];

/// Operators whose result can be zero or negative whatever their input.
const SIGNED: &[&str] = &[
    "ts_delta",
    "ts_zscore",
    "zscore",
    "ts_av_diff",
    "subtract",
    "ts_regression",
    "group_neutralize",
    "regression_neut",
    "ts_corr",
    "ts_covariance",
    "group_zscore",
    "ts_skewness",
    "sign",
    "tanh",
    "ts_max_diff",
    "ts_min_diff",
    "last_diff_value",
    "normalize",
    "scale",
    "group_normalize",
    "reverse",
];

/// Element-wise operators that need a positive input.
const NEED_POSITIVE: &[&str] = &["log", "sqrt", "inverse"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Price,
    Volume,
    MarketValue,
    /// A rank, a score, a number: compatible with everything.
    None,
    Unknown,
}

impl Unit {
    fn label(self) -> &'static str {
        match self {
            Unit::Price => "a price",
            Unit::Volume => "a volume (shares)",
            Unit::MarketValue => "a market value",
            Unit::None | Unit::Unknown => "a number",
        }
    }
}

/// The unit of a raw field, judged from its id: only the fields every scope shares, so nothing is
/// guessed about an unfamiliar dataset.
fn field_unit(id: &str) -> Unit {
    match id {
        "open" | "close" | "high" | "low" | "vwap" => Unit::Price,
        "volume" | "sharesout" => Unit::Volume,
        "cap" => Unit::MarketValue,
        _ => Unit::Unknown,
    }
}

/// True when a raw field can hold zero or negative values, judged from its id.
fn signed_field(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id == "returns"
        || [
            "return", "_ret", "chg", "change", "delta", "diff", "growth", "surprise", "revision", "zscore",
            "spread",
        ]
        .iter()
        .any(|w| id.contains(w))
}

struct Ctx<'a> {
    catalog: &'a dyn Catalog,
    vars: HashMap<&'a str, &'a Expr>,
    diags: Vec<Diagnostic>,
}

impl<'a> Ctx<'a> {
    /// A variable's value (one level: chains are followed by the recursion itself).
    fn value(&self, e: &'a Expr) -> &'a Expr {
        let mut cur = e;
        for _ in 0..8 {
            match &cur.kind {
                ExprKind::Ident(id) => match self.vars.get(id.as_str()) {
                    Some(v) => cur = v,
                    None => return cur,
                },
                _ => return cur,
            }
        }
        cur
    }

    fn is_group(&self, e: &'a Expr) -> bool {
        match &self.value(e).kind {
            ExprKind::Ident(id) => self.catalog.field(id).is_some_and(|f| f.kind == FieldKind::Group),
            ExprKind::Call { callee, .. } => {
                matches!(
                    callee.name.as_str(),
                    "bucket" | "densify" | "group_cartesian_product" | "group_coalesce"
                )
            }
            _ => false,
        }
    }

    fn unit(&self, e: &'a Expr) -> Unit {
        let e = self.value(e);
        match &e.kind {
            ExprKind::Number { .. } => Unit::None,
            ExprKind::Ident(id) => field_unit(id),
            ExprKind::Unary { expr, .. } => self.unit(expr),
            ExprKind::Call { callee, args } => {
                let name = callee.name.as_str();
                if UNITLESS.contains(&name) {
                    Unit::None
                } else if KEEPS_UNIT.contains(&name) {
                    let first = if name == "trade_when" || name == "if_else" {
                        args.iter().filter(|a| a.name.is_none()).nth(1)
                    } else {
                        args.iter().find(|a| a.name.is_none())
                    };
                    first.map_or(Unit::Unknown, |a| self.unit(&a.value))
                } else {
                    Unit::Unknown
                }
            }
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinOp::Add | BinOp::Sub => {
                    let (a, b) = (self.unit(lhs), self.unit(rhs));
                    if a == b || b == Unit::None {
                        a
                    } else if a == Unit::None {
                        b
                    } else {
                        Unit::Unknown
                    }
                }
                BinOp::Mul | BinOp::Div => match (self.unit(lhs), self.unit(rhs)) {
                    (a, Unit::None) => a,
                    (Unit::None, b) if *op == BinOp::Mul => b,
                    _ => Unit::Unknown,
                },
                _ => Unit::None,
            },
            ExprKind::Ternary { then, otherwise, .. } => {
                let (a, b) = (self.unit(then), self.unit(otherwise));
                if a == b { a } else { Unit::Unknown }
            }
            _ => Unit::Unknown,
        }
    }

    /// True when a value can be zero or negative.
    fn signed(&self, e: &'a Expr) -> bool {
        let e = self.value(e);
        match &e.kind {
            ExprKind::Number { value, .. } => *value <= 0.0,
            ExprKind::Ident(id) => signed_field(id),
            ExprKind::Unary { op: UnaryOp::Neg, .. } => true,
            ExprKind::Unary { expr, .. } => self.signed(expr),
            ExprKind::Binary { op: BinOp::Sub, .. } => true,
            ExprKind::Binary {
                op: BinOp::Add | BinOp::Mul | BinOp::Div,
                lhs,
                rhs,
            } => self.signed(lhs) || self.signed(rhs),
            ExprKind::Call { callee, args } => {
                let name = callee.name.as_str();
                SIGNED.contains(&name)
                    || (KEEPS_UNIT.contains(&name)
                        && !name.starts_with("vec_")
                        && args
                            .iter()
                            .find(|a| a.name.is_none())
                            .is_some_and(|a| self.signed(&a.value)))
            }
            _ => false,
        }
    }
}

/// True when an expression is a condition: a comparison, a logical combination, a boolean test.
fn is_condition(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Binary { op, .. } => matches!(
            op,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or
        ),
        ExprKind::Unary { op: UnaryOp::Not, .. } => true,
        ExprKind::Ident(id) => matches!(id.as_str(), "true" | "false"),
        ExprKind::Call { callee, .. } => matches!(
            callee.name.as_str(),
            "and"
                | "or"
                | "not"
                | "is_nan"
                | "is_not_nan"
                | "is_finite"
                | "is_not_finite"
                | "equal"
                | "not_equal"
                | "greater"
                | "greater_equal"
                | "less"
                | "less_equal"
        ),
        _ => false,
    }
}

/// Positional arguments, the way BRAIN binds them.
fn positional(args: &[crate::ast::Arg]) -> Vec<&Expr> {
    args.iter()
        .filter(|a| a.name.is_none())
        .map(|a| &a.value)
        .collect()
}

/// Whether a parameter, by its name in the definition, takes a group: `group`, `original_group`,
/// `group2`, `g`, `g1`.
fn group_param(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("group") || (n.starts_with('g') && n[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Which arguments of a call (by position) are its group slots, read from the operator's
/// definition (the account's, else the documented one); named ones are judged by their name.
fn group_slots(catalog: &dyn Catalog, name: &str, args: &[crate::ast::Arg]) -> Vec<usize> {
    let n = positional(args).len();
    if name == "densify" {
        return vec![0];
    }
    let sig = catalog
        .operator(name)
        .and_then(|o| o.signature)
        .or_else(|| builtin_signature(name));
    match sig {
        Some(sig) if sig.params.iter().any(|p| group_param(&p.name)) => {
            let mut slots: Vec<usize> = sig
                .params
                .iter()
                .enumerate()
                .filter(|(_, p)| group_param(&p.name))
                .map(|(i, _)| i)
                .collect();
            // `group_coalesce(original_group, group2, group3, …)`: the rest are groups too.
            let declared = sig.params.iter().filter(|p| p.required()).count();
            if sig.variadic
                && sig
                    .params
                    .get(declared.saturating_sub(1))
                    .is_some_and(|p| group_param(&p.name))
            {
                slots.extend(declared..n);
            }
            slots
        }
        // `group_rank`, and the older spellings such as `groupmax`.
        _ if name.starts_with("group") && n >= 2 => vec![1],
        _ => Vec::new(),
    }
}

fn same(a: &Expr, b: &Expr) -> bool {
    crate::printer::format_expr(a) == crate::printer::format_expr(b)
}

fn walk<'a>(ctx: &mut Ctx<'a>, e: &'a Expr, group_slot: bool, compared: bool) {
    match &e.kind {
        ExprKind::Ident(id) => {
            if !group_slot && !compared && !ctx.vars.contains_key(id.as_str()) && ctx.is_group(e) {
                ctx.diags.push(
                    Diagnostic::error(
                        "FX0018",
                        e.span,
                        format!("`{id}` is a group (a label), not a number"),
                    )
                    .with_help(
                        "Use a group as the group of a group operator (group_rank(x, industry)), in \
                             densify, or in == and !=.",
                    ),
                );
            }
        }
        ExprKind::Unary { expr, .. } => walk(ctx, expr, false, false),
        ExprKind::Binary { op, lhs, rhs } => {
            if matches!(op, BinOp::Sub | BinOp::Div) && same(lhs, rhs) {
                ctx.diags.push(
                    Diagnostic::error(
                        "FX0019",
                        e.span,
                        if *op == BinOp::Sub {
                            "this is always zero: the same value minus itself"
                        } else {
                            "this is always one: the same value divided by itself"
                        },
                    )
                    .with_help("Compare two different things, or the same thing at two times (ts_delay)."),
                );
            }
            if matches!(
                op,
                BinOp::Add | BinOp::Sub | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
            ) {
                let (a, b) = (ctx.unit(lhs), ctx.unit(rhs));
                let known = |u: Unit| !matches!(u, Unit::None | Unit::Unknown);
                if known(a) && known(b) && a != b {
                    ctx.diags.push(
                        Diagnostic::warning(
                            "FX0110",
                            e.span,
                            format!(
                                "`{}` {} {} with {}: their units differ",
                                op.symbol(),
                                if matches!(op, BinOp::Add | BinOp::Sub) {
                                    "combines"
                                } else {
                                    "compares"
                                },
                                a.label(),
                                b.label()
                            ),
                        )
                        .with_help(
                            "Rank or zscore each side first, or divide to make a ratio of like with like.",
                        ),
                    );
                }
            }
            let eq = matches!(op, BinOp::Eq | BinOp::Ne);
            walk(ctx, lhs, false, eq);
            walk(ctx, rhs, false, eq);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            if !is_condition(ctx.value(cond)) {
                ctx.diags.push(condition_warning(cond.span, "?:"));
            }
            walk(ctx, cond, false, false);
            walk(ctx, then, false, false);
            walk(ctx, otherwise, false, false);
        }
        ExprKind::Call { callee, args } => {
            let name = callee.name.as_str();
            let pos = positional(args);
            if name == "ts_corr" && pos.len() >= 2 && same(pos[0], pos[1]) {
                ctx.diags.push(
                    Diagnostic::error(
                        "FX0019",
                        e.span,
                        "`ts_corr` of a series with itself is always one",
                    )
                    .with_help("Correlate two different series."),
                );
            }
            let conditions: &[usize] = match name {
                "if_else" => &[0],
                "trade_when" => &[0, 2],
                _ => &[],
            };
            for &i in conditions {
                if let Some(c) = pos.get(i) {
                    let c = ctx.value(c);
                    // A number as trade_when's exit (`-1`: never exit) is how BRAIN documents it.
                    let constant = matches!(c.kind, ExprKind::Number { .. })
                        || matches!(&c.kind, ExprKind::Unary { expr, .. } if matches!(expr.kind, ExprKind::Number { .. }));
                    if !is_condition(c) && !constant {
                        ctx.diags.push(condition_warning(c.span, name));
                    }
                }
            }
            if NEED_POSITIVE.contains(&name)
                && let Some(x) = pos.first()
                && ctx.signed(x)
            {
                ctx.diags.push(
                    Diagnostic::warning(
                        "FX0114",
                        x.span,
                        format!("`{name}` of a value that can be zero or negative gives NaN or infinity for many stocks"),
                    )
                    .with_help("Use s_log_1p, which takes any sign, or a positive quantity (a price, a volume, a size)."),
                );
            }
            let slots = group_slots(ctx.catalog, name, args);
            let mut i = 0;
            for a in args {
                if let Some(kw) = &a.name {
                    walk(ctx, &a.value, group_param(&kw.name), false);
                } else {
                    walk(ctx, &a.value, slots.contains(&i), false);
                    i += 1;
                }
            }
        }
        _ => {}
    }
}

fn condition_warning(span: crate::span::Span, op: &str) -> Diagnostic {
    Diagnostic::warning(
        "FX0112",
        span,
        format!("the condition of `{op}` is a number, not a comparison: every non-zero value counts as true"),
    )
    .with_help("Compare it: rank(x) > 0.5, ts_delta(x, 5) > 0, x != 0.")
}

/// The meaning checks of a Regular program.
pub(crate) fn check(program: &Program, catalog: &dyn Catalog) -> Vec<Diagnostic> {
    let mut ctx = Ctx {
        catalog,
        vars: HashMap::new(),
        diags: Vec::new(),
    };
    let last = program.stmts.len().saturating_sub(1);
    for (i, stmt) in program.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                // A variable holding a group is a group: checked where it is used.
                let group = ctx.is_group(value);
                walk(&mut ctx, value, group, false);
                ctx.vars.insert(name.name.as_str(), value);
            }
            StmtKind::Expr(value) => {
                let condition = is_condition(ctx.value(value));
                if i == last && condition {
                    ctx.diags.push(
                        Diagnostic::warning("FX0113", value.span, "the alpha is a condition: every stock gets 0 or 1")
                            .with_help("Use the condition to gate a signal: trade_when(cond, signal, -1) or if_else(cond, signal, nan)."),
                    );
                }
                walk(&mut ctx, value, false, false);
            }
            StmtKind::Error => {}
        }
    }
    // A variable that holds a group, used as a number.
    for stmt in &program.stmts {
        let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
            continue;
        };
        let mut found = Vec::new();
        find_group_vars(&ctx, value, false, false, &mut found);
        ctx.diags.extend(found);
    }
    ctx.diags
}

/// Variables holding a group, used outside a group slot.
fn find_group_vars(ctx: &Ctx<'_>, e: &Expr, group_slot: bool, compared: bool, out: &mut Vec<Diagnostic>) {
    match &e.kind {
        ExprKind::Ident(id) => {
            if !group_slot
                && !compared
                && let Some(v) = ctx.vars.get(id.as_str())
                && ctx.is_group(v)
            {
                out.push(Diagnostic::error(
                    "FX0018",
                    e.span,
                    format!("`{id}` holds a group (a label), not a number"),
                ));
            }
        }
        ExprKind::Unary { expr, .. } => find_group_vars(ctx, expr, false, false, out),
        ExprKind::Binary { op, lhs, rhs } => {
            let eq = matches!(op, BinOp::Eq | BinOp::Ne);
            find_group_vars(ctx, lhs, false, eq, out);
            find_group_vars(ctx, rhs, false, eq, out);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            for x in [cond, then, otherwise] {
                find_group_vars(ctx, x, false, false, out);
            }
        }
        ExprKind::Call { callee, args } => {
            let slots = group_slots(ctx.catalog, &callee.name, args);
            let mut i = 0;
            for a in args {
                if let Some(kw) = &a.name {
                    find_group_vars(ctx, &a.value, group_param(&kw.name), false, out);
                } else {
                    find_group_vars(ctx, &a.value, slots.contains(&i), false, out);
                    i += 1;
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::{FieldInfo, FieldKind, MemoryCatalog};

    fn catalog() -> MemoryCatalog {
        let mut c = MemoryCatalog::default();
        for (id, kind) in [
            ("close", FieldKind::Matrix),
            ("volume", FieldKind::Matrix),
            ("cap", FieldKind::Matrix),
            ("returns", FieldKind::Matrix),
            ("industry", FieldKind::Group),
            ("sector", FieldKind::Group),
        ] {
            c.add_field(FieldInfo {
                id: id.into(),
                kind,
                dataset: Some("pv1".into()),
                category: Some("pv".into()),
            });
        }
        c
    }

    fn codes(e: &str) -> Vec<&'static str> {
        crate::check(e, &catalog(), &crate::CheckOptions::default())
            .diagnostics
            .into_iter()
            .filter(|d| d.code.starts_with("FX001") || d.code.starts_with("FX011"))
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn groups_are_labels_not_numbers() {
        for e in [
            "rank(industry)",
            "industry + close",
            "ts_mean(industry, 20)",
            "group_neutralize(industry, sector)",
            "a = industry; rank(a)",
        ] {
            assert!(codes(e).contains(&"FX0018"), "{e}: {:?}", codes(e));
        }
        for e in [
            "group_rank(close, industry)",
            "a = industry; group_rank(close, a)",
            "densify(industry)",
            "if_else(industry == sector, close, -close)",
        ] {
            assert!(!codes(e).contains(&"FX0018"), "{e}: {:?}", codes(e));
        }
    }

    #[test]
    fn constants_conditions_signs_and_units() {
        for e in ["close - close", "close / close", "ts_corr(close, close, 20)"] {
            assert!(codes(e).contains(&"FX0019"), "{e}");
        }
        assert!(codes("ts_mean(close, 5) - ts_mean(close, 20)").is_empty());
        assert!(codes("trade_when(close, rank(close), -1)").contains(&"FX0112"));
        assert!(!codes("trade_when(volume > ts_mean(volume, 20), rank(close), -1)").contains(&"FX0112"));
        assert!(codes("close > volume").contains(&"FX0113"));
        assert!(!codes("if_else(close > 0, close, returns)").contains(&"FX0113"));
        assert!(codes("log(returns)").contains(&"FX0114"));
        assert!(codes("sqrt(ts_delta(close, 5))").contains(&"FX0114"));
        assert!(!codes("log(close)").contains(&"FX0114"));
        assert!(codes("close + volume").contains(&"FX0110"));
        assert!(codes("cap - ts_mean(close, 20)").contains(&"FX0110"));
        assert!(!codes("rank(close) + rank(volume)").contains(&"FX0110"));
        assert!(!codes("close + 1").contains(&"FX0110"));
    }
}
