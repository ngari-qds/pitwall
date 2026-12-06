//! Research-hygiene lints.
//!
//! These encode BRAIN's research guidance (economic simplicity, reasonable parameters, sound
//! neutralization) as editor diagnostics. They never block a simulation on their own; each can be
//! dismissed with a reason, which Pitwall records in the research ledger.

use serde::{Deserialize, Serialize};

use crate::analysis::Analysis;
use crate::ast::{BinOp, Expr, ExprKind, Program, StmtKind, UnaryOp, positional};
use crate::catalog::Scope;
use crate::diagnostic::{Diagnostic, Fix};
use crate::printer::format_expr;

/// Settings context and preferences that affect linting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LintOptions {
    pub scope: Scope,
    /// Simulation NaN handling, if known (`true` = ON).
    pub nan_handling: Option<bool>,
    /// Simulation neutralization setting, if known (for example `"NONE"`, `"INDUSTRY"`).
    pub neutralization: Option<String>,
    /// Window lengths considered reasonable; anything else gets an informational note.
    pub canonical_windows: Vec<u32>,
    /// Conditional branches (`? :`, `if_else`, `trade_when`) allowed before warning.
    pub max_branches: usize,
    /// The Power Pool structural limits for this account: the most operators and the most data
    /// fields an alpha may use and still be Power Pool eligible. BRAIN sets these per account and
    /// competition, so they are read from the account rather than fixed; the default is BRAIN's
    /// usual 8 operators and 3 fields.
    pub power_pool_operators: usize,
    pub power_pool_fields: usize,
}

impl Default for LintOptions {
    fn default() -> Self {
        Self {
            scope: Scope::Regular,
            nan_handling: None,
            neutralization: None,
            canonical_windows: DEFAULT_CANONICAL_WINDOWS.to_vec(),
            max_branches: 2,
            power_pool_operators: 8,
            power_pool_fields: 3,
        }
    }
}

/// Simple, defensible lookbacks: days, weeks, months, quarters, half-years, years and multiples.
pub const DEFAULT_CANONICAL_WINDOWS: &[u32] = &[
    1, 2, 3, 5, 10, 20, 21, 22, 40, 42, 60, 63, 66, 120, 121, 126, 250, 252, 500, 504, 756, 1000,
];

const SIZE_FIELDS: &[&str] = &["cap", "assets", "market_cap", "mktcap"];
const NEUTRALIZING_OPERATORS: &[&str] = &[
    "group_neutralize",
    "vector_neut",
    "regression_neut",
    "group_vector_neut",
];
const AMBIGUOUS_ZERO_OPERATORS: &[&str] = &["ts_zscore", "zscore", "ts_rank"];
const CONDITIONAL_OPERATORS: &[&str] = &["if_else", "trade_when"];

pub(crate) fn lint(
    program: &Program,
    source: &str,
    analysis: &Analysis,
    options: &LintOptions,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let Some(result) = program.result() else {
        return out;
    };
    let regular = options.scope == Scope::Regular;
    let mut branches = 0usize;
    let mut neutralizes_in_code = false;
    let mut ambiguous_zero: Option<&Expr> = None;

    for stmt in &program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |e| match &e.kind {
            ExprKind::Ternary { .. } => branches += 1,
            ExprKind::Call { callee, args } => {
                let name = callee.name.as_str();
                if CONDITIONAL_OPERATORS.contains(&name) {
                    branches += 1;
                }
                if NEUTRALIZING_OPERATORS.contains(&name) {
                    neutralizes_in_code = true;
                }
                if AMBIGUOUS_ZERO_OPERATORS.contains(&name) && ambiguous_zero.is_none() {
                    ambiguous_zero = Some(e);
                }
                if regular {
                    window_lint(name, args, options, &mut out);
                    sequential_neutralize(e, name, args, source, &mut out);
                    trade_when_exit(e, name, args, &mut out);
                }
            }
            ExprKind::Binary { op, lhs, rhs } if regular => size_multiplier(*op, lhs, rhs, &mut out),
            _ => {}
        });
    }

    if branches > options.max_branches {
        out.push(
            Diagnostic::warning(
                "FX0102",
                result.span,
                format!(
                    "{branches} conditional branches; more than {} is an overfitting smell",
                    options.max_branches
                ),
            )
            .with_help(
                "BRAIN's guidance: don't overfit with many if/else branches. Simplify the idea first.",
            ),
        );
    }

    if !regular {
        return out;
    }

    if let Some(e) = ambiguous_zero
        && options.nan_handling == Some(true)
    {
        out.push(
            Diagnostic::warning(
                "FX0106",
                e.span,
                "with NaN handling ON, missing data becomes 0, which this operator also returns for 'at the mean'",
            )
            .with_help("Turn NaN handling OFF and handle gaps explicitly, for example with `ts_backfill` or `is_nan`."),
        );
    }

    if options
        .neutralization
        .as_deref()
        .is_some_and(|n| n.eq_ignore_ascii_case("NONE"))
        && !neutralizes_in_code
    {
        out.push(
            Diagnostic::warning(
                "FX0107",
                result.span,
                "neutralization is NONE and the expression does not neutralize",
            )
            .with_help("Pick a neutralization, or neutralize in code with `group_neutralize(x, group)`."),
        );
    }

    if analysis.fields.is_empty() {
        out.push(Diagnostic::warning(
            "FX0111",
            result.span,
            "this alpha uses no data fields",
        ));
    }

    if analysis.categories.len() > 1 {
        out.push(
            Diagnostic::info(
                "FX0108",
                result.span,
                format!("blends {} data categories: {}", analysis.categories.len(), analysis.categories.join(", ")),
            )
            .with_help("Record why these sources belong together in the hypothesis; blends without a reason overfit."),
        );
    }

    let mut limits = Vec::new();
    if analysis.operator_count > options.power_pool_operators {
        limits.push(format!(
            "{} operators (limit {})",
            analysis.operator_count, options.power_pool_operators
        ));
    }
    if analysis.unique_fields_excluding_groups > options.power_pool_fields {
        limits.push(format!(
            "{} fields (limit {})",
            analysis.unique_fields_excluding_groups, options.power_pool_fields
        ));
    }
    if !limits.is_empty() {
        out.push(Diagnostic::info(
            "FX0109",
            result.span,
            format!("not Power Pool eligible: {}", limits.join(", ")),
        ));
    }

    out
}

fn window_lint(name: &str, args: &[crate::ast::Arg], options: &LintOptions, out: &mut Vec<Diagnostic>) {
    if !name.starts_with("ts_") {
        return;
    }
    let Some(window) = positional(args).nth(1) else {
        return;
    };
    let Some(v) = window.as_number() else { return };
    if v < 1.0 || v.fract() != 0.0 || v > f64::from(u32::MAX) {
        return;
    }
    let w = v as u32;
    if !options.canonical_windows.contains(&w) {
        let nearest = options
            .canonical_windows
            .iter()
            .min_by_key(|c| c.abs_diff(w))
            .copied();
        let mut d = Diagnostic::info(
            "FX0101",
            window.span,
            format!("window {w} is not a conventional lookback"),
        )
        .with_help(
            "BRAIN's guidance: restrict parameters to simple values (5, 20, 60, 120, 252) rather than \
                 tuned ones like 37 or 14. Unusual windows are a common sign of parameter fitting.",
        );
        if let Some(n) = nearest {
            d = d.with_fix(Fix {
                title: format!("Use {n}"),
                span: window.span,
                replacement: n.to_string(),
            });
        }
        out.push(d);
    }
}

fn sequential_neutralize(
    e: &Expr,
    name: &str,
    args: &[crate::ast::Arg],
    source: &str,
    out: &mut Vec<Diagnostic>,
) {
    if name != "group_neutralize" {
        return;
    }
    let mut pos = positional(args);
    let (Some(inner), Some(outer_group)) = (pos.next(), pos.next()) else {
        return;
    };
    let ExprKind::Call {
        callee,
        args: inner_args,
    } = &inner.kind
    else {
        return;
    };
    if callee.name != "group_neutralize" {
        return;
    }
    let mut ipos = positional(inner_args);
    let (Some(x), Some(inner_group)) = (ipos.next(), ipos.next()) else {
        return;
    };
    let text = |e: &Expr| {
        source
            .get(e.span.start..e.span.end)
            .map_or_else(|| format_expr(e), str::to_string)
    };
    let replacement = format!(
        "group_neutralize({}, densify(group_cartesian_product({}, {})))",
        text(x),
        text(inner_group),
        text(outer_group)
    );
    out.push(
        Diagnostic::warning(
            "FX0104",
            e.span,
            "the second neutralization partially undoes the first",
        )
        .with_help("Neutralize once over the combined groups (double neutralization).")
        .with_fix(Fix {
            title: "Neutralize by the combined groups".into(),
            span: e.span,
            replacement,
        }),
    );
}

fn trade_when_exit(e: &Expr, name: &str, args: &[crate::ast::Arg], out: &mut Vec<Diagnostic>) {
    if name != "trade_when" {
        return;
    }
    if positional(args)
        .nth(2)
        .and_then(Expr::as_number)
        .is_some_and(|v| v < 0.0)
    {
        out.push(
            Diagnostic::warning("FX0105", e.span, "`trade_when` never exits: the exit condition is a negative constant")
                .with_help("Positions are held until the next event. Add an exit trigger such as a stop-loss or time limit."),
        );
    }
}

fn is_size_rank(e: &Expr) -> bool {
    let ExprKind::Call { callee, args } = &e.kind else {
        return false;
    };
    if !matches!(callee.name.as_str(), "rank" | "group_rank") {
        return false;
    }
    let Some(arg) = positional(args).next() else {
        return false;
    };
    let arg = match &arg.kind {
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => expr,
        _ => arg,
    };
    matches!(&arg.kind, ExprKind::Ident(n) if SIZE_FIELDS.contains(&n.as_str()))
}

fn size_multiplier(op: BinOp, lhs: &Expr, rhs: &Expr, out: &mut Vec<Diagnostic>) {
    let flagged = match op {
        BinOp::Mul => [lhs, rhs].into_iter().find(|e| is_size_rank(e)),
        BinOp::Sub if lhs.as_number() == Some(1.0) && is_size_rank(rhs) => Some(rhs),
        _ => None,
    };
    if let Some(e) = flagged {
        out.push(
            Diagnostic::warning("FX0103", e.span, "size multiplier shifts weight between liquid and illiquid stocks")
                .with_help("BRAIN warns that multipliers like rank(cap) or rank(-assets) often fail the sub-universe test."),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::analyse;
    use crate::catalog::NoCatalog;
    use crate::parser::parse;

    fn codes(src: &str, options: &LintOptions) -> Vec<&'static str> {
        let parsed = parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let (analysis, _) = analyse(&parsed.program, &NoCatalog, options.scope);
        lint(&parsed.program, src, &analysis, options)
            .into_iter()
            .map(|d| d.code)
            .collect()
    }

    #[test]
    fn unusual_windows_get_a_fix() {
        let src = "ts_mean(close, 37)";
        let parsed = parse(src);
        let (analysis, _) = analyse(&parsed.program, &NoCatalog, Scope::Regular);
        let diags = lint(&parsed.program, src, &analysis, &LintOptions::default());
        let d = diags.iter().find(|d| d.code == "FX0101").unwrap();
        assert_eq!(d.fix.as_ref().unwrap().replacement, "40");
        assert!(codes("ts_mean(close, 20)", &LintOptions::default()).is_empty());
    }

    #[test]
    fn sequential_neutralization_is_rewritten() {
        let src = "group_neutralize(group_neutralize(ts_rank(eps, 252), industry), country)";
        let parsed = parse(src);
        let (analysis, _) = analyse(&parsed.program, &NoCatalog, Scope::Regular);
        let diags = lint(&parsed.program, src, &analysis, &LintOptions::default());
        let fix = diags
            .iter()
            .find(|d| d.code == "FX0104")
            .unwrap()
            .fix
            .clone()
            .unwrap();
        assert_eq!(
            fix.replacement,
            "group_neutralize(ts_rank(eps, 252), densify(group_cartesian_product(industry, country)))"
        );
    }

    #[test]
    fn hygiene_rules_fire() {
        let o = LintOptions::default();
        assert!(codes("trade_when(volume > adv20, rank(eps), -1)", &o).contains(&"FX0105"));
        assert!(codes("signal * rank(-assets)", &o).contains(&"FX0103"));
        assert!(codes("1 - rank(cap)", &o).contains(&"FX0103"));
        assert!(codes("a ? b : c ? d : if_else(e, f, g)", &o).contains(&"FX0102"));
        assert!(codes("1", &o).contains(&"FX0111"));
        let o = LintOptions {
            nan_handling: Some(true),
            neutralization: Some("NONE".into()),
            ..LintOptions::default()
        };
        let c = codes("ts_zscore(etz_eps, 252)", &o);
        assert!(c.contains(&"FX0106") && c.contains(&"FX0107"));
        assert!(!codes("group_neutralize(ts_zscore(x, 252), industry)", &o).contains(&"FX0107"));
    }

    #[test]
    fn power_pool_limits_are_reported() {
        let src = "rank(a) + rank(b) + rank(c) + rank(d) + rank(e)";
        assert!(codes(src, &LintOptions::default()).contains(&"FX0109"));
    }

    #[test]
    fn selection_scope_skips_data_lints() {
        let o = LintOptions {
            scope: Scope::Selection,
            ..LintOptions::default()
        };
        assert!(codes("turnover < 0.3 && ts_mean(x, 37) > 0", &o).is_empty());
    }
}
