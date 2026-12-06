//! Semantic analysis: what an expression uses, how big it is, and whether it is well-formed
//! against the account catalog.
//!
//! Counts here are **estimates** that explain BRAIN's rules; BRAIN's own `/check` result decides.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::ast::{Expr, ExprKind, Program, StmtKind, UnaryOp, positional};
use crate::canon::CONSTANTS;
use crate::catalog::{Catalog, FieldKind, GROUPING_FIELDS, Scope, UNCOUNTED_OPERATORS, ValueKind};
use crate::diagnostic::Diagnostic;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VarInfo {
    pub name: String,
    pub span: Span,
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldUse {
    pub name: String,
    pub kind: FieldKind,
    pub dataset: Option<String>,
    pub category: Option<String>,
    /// First place the field appears.
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Classification {
    /// Operator count ≤ 8 and unique non-grouping fields ≤ 3 (the structural part of Power Pool rules).
    pub power_pool_structure: bool,
    /// Exactly one dataset (grouping fields excluded); `None` when datasets are unknown.
    pub single_dataset: Option<bool>,
    /// The research structure class; `None` without data fields or when the catalog cannot tell.
    pub structure: Option<Structure>,
}

/// How an alpha combines data, the unit Pitwall plans research in (see `docs/AUTOMATION.md`).
/// Grouping fields (`industry`, `sector`, …) never count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Structure {
    /// One data field.
    SingleField,
    /// Several fields, all from one dataset.
    SingleDataset,
    /// Fields from more than one dataset, spanning at most two data categories.
    CrossDataset,
    /// Fields from more than two data categories: outside Pitwall's research targets.
    Wide,
}

impl Structure {
    /// The class of a set of `(dataset, category)` pairs, one per distinct non-grouping field.
    /// `None` for no fields, or when a dataset (or, across datasets, a category) is unknown.
    pub fn of(fields: &[(Option<&str>, Option<&str>)]) -> Option<Self> {
        match fields.len() {
            0 => None,
            1 => Some(Structure::SingleField),
            _ => {
                let datasets: Option<BTreeSet<&str>> = fields.iter().map(|(d, _)| *d).collect();
                let datasets = datasets?;
                if datasets.len() == 1 {
                    return Some(Structure::SingleDataset);
                }
                let categories: Option<BTreeSet<&str>> = fields.iter().map(|(_, c)| *c).collect();
                Some(if categories?.len() <= 2 {
                    Structure::CrossDataset
                } else {
                    Structure::Wide
                })
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Structure::SingleField => "single field",
            Structure::SingleDataset => "single dataset",
            Structure::CrossDataset => "cross-dataset (≤ 2 categories)",
            Structure::Wide => "wide (> 2 categories)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Analysis {
    pub scope: Scope,
    pub variables: Vec<VarInfo>,
    /// Data fields (Regular scope) or properties (Selection/Combo scope), unique, in order of appearance.
    pub fields: Vec<FieldUse>,
    /// Call counts by operator name.
    pub calls: BTreeMap<String, usize>,
    /// Infix and prefix operator uses (`+`, `<`, `&&`, unary `-` on non-literals, `? :`).
    pub infix_operators: usize,
    /// BRAIN-style operator count estimate: calls (excluding `ts_backfill`/`group_backfill`) plus infix.
    pub operator_count: usize,
    pub unique_fields_excluding_groups: usize,
    pub datasets: Vec<String>,
    pub categories: Vec<String>,
    /// Largest literal window passed to a `ts_*` operator, a lower bound on the warm-up the alpha needs.
    pub max_lookback: Option<u32>,
    pub classification: Classification,
}

pub(crate) fn analyse(program: &Program, catalog: &dyn Catalog, scope: Scope) -> (Analysis, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let mut variables: Vec<VarInfo> = Vec::new();
    let mut defined: HashMap<String, usize> = HashMap::new();
    let assigned_later: HashSet<&str> = program
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Assign { name, .. } => Some(name.name.as_str()),
            _ => None,
        })
        .collect();

    let mut fields: Vec<FieldUse> = Vec::new();
    let mut seen_fields: HashSet<String> = HashSet::new();
    // Words given for a parameter that takes a choice (`side=short`): values, not data fields.
    let choices = choice_words(program, catalog);
    let mut calls: BTreeMap<String, usize> = BTreeMap::new();
    let mut infix_operators = 0usize;
    let mut max_lookback: Option<u32> = None;

    for stmt in &program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };

        value.walk(&mut |e| match &e.kind {
            ExprKind::Ident(name) => {
                if let Some(&i) = defined.get(name) {
                    variables[i].used = true;
                } else if CONSTANTS.contains(&name.as_str())
                    || crate::keywords::is_constant_word(name)
                    || choices.contains(&(e.span.start, e.span.end))
                {
                } else if assigned_later.contains(name.as_str()) {
                    diags.push(
                        Diagnostic::error(
                            "FX0004",
                            e.span,
                            format!("`{name}` is used before it is assigned"),
                        )
                        .with_help("Statements run top to bottom; move the assignment above this line."),
                    );
                } else if seen_fields.insert(name.clone()) {
                    let info = catalog.field(name);
                    fields.push(FieldUse {
                        name: name.clone(),
                        kind: info.as_ref().map_or(FieldKind::Unknown, |i| i.kind),
                        dataset: info.as_ref().and_then(|i| i.dataset.clone()),
                        category: info.as_ref().and_then(|i| i.category.clone()),
                        span: e.span,
                    });
                }
            }
            ExprKind::Call { callee, args } => {
                *calls.entry(callee.name.clone()).or_default() += 1;
                if callee.name.starts_with("ts_")
                    && let Some(window) = positional(args).nth(1).and_then(Expr::as_number)
                    && window >= 1.0
                    && window.fract() == 0.0
                    && window <= f64::from(u32::MAX)
                {
                    let w = window as u32;
                    max_lookback = Some(max_lookback.map_or(w, |m| m.max(w)));
                }
            }
            ExprKind::Binary { .. } | ExprKind::Ternary { .. } => infix_operators += 1,
            ExprKind::Unary {
                op: UnaryOp::Neg | UnaryOp::Not,
                expr,
            } if expr.as_number().is_none() => infix_operators += 1,
            _ => {}
        });

        if let StmtKind::Assign { name, .. } = &stmt.kind {
            defined.insert(name.name.clone(), variables.len());
            variables.push(VarInfo {
                name: name.name.clone(),
                span: name.span,
                used: false,
            });
        }
    }

    // A reassigned variable makes the earlier binding look unused; only report the last binding.
    let mut last_binding: HashMap<&str, usize> = HashMap::new();
    for (i, v) in variables.iter().enumerate() {
        last_binding.insert(v.name.as_str(), i);
    }
    for (i, v) in variables.iter().enumerate() {
        if !v.used && last_binding.get(v.name.as_str()) == Some(&i) {
            diags.push(
                Diagnostic::warning(
                    "FX0005",
                    v.span,
                    format!("`{}` is assigned but never used", v.name),
                )
                .with_help("Unused parts make an alpha harder to explain; remove them."),
            );
        }
    }

    check_catalog(program, catalog, scope, &fields, &mut diags);
    if scope == Scope::Regular {
        check_usage(program, catalog, &mut diags);
        diags.extend(crate::meaning::check(program, catalog));
    }

    let counted_calls: usize = calls
        .iter()
        .filter(|(name, _)| !UNCOUNTED_OPERATORS.contains(&name.as_str()))
        .map(|(_, n)| n)
        .sum();
    let operator_count = counted_calls + infix_operators;
    let unique_fields_excluding_groups = fields
        .iter()
        .filter(|f| !GROUPING_FIELDS.contains(&f.name.as_str()) && f.kind != FieldKind::Group)
        .count();
    let non_group = || {
        fields
            .iter()
            .filter(|f| !GROUPING_FIELDS.contains(&f.name.as_str()))
    };
    let datasets: Vec<String> = non_group()
        .filter_map(|f| f.dataset.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let categories: Vec<String> = non_group()
        .filter_map(|f| f.category.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let datasets_known = scope == Scope::Regular && non_group().all(|f| f.dataset.is_some());

    let data_fields: Vec<(Option<&str>, Option<&str>)> = fields
        .iter()
        .filter(|f| !GROUPING_FIELDS.contains(&f.name.as_str()) && f.kind != FieldKind::Group)
        .map(|f| (f.dataset.as_deref(), f.category.as_deref()))
        .collect();
    let classification = Classification {
        power_pool_structure: operator_count <= 8 && unique_fields_excluding_groups <= 3,
        single_dataset: datasets_known.then_some(datasets.len() == 1),
        structure: if scope == Scope::Regular {
            Structure::of(&data_fields)
        } else {
            None
        },
    };

    (
        Analysis {
            scope,
            variables,
            fields,
            calls,
            infix_operators,
            operator_count,
            unique_fields_excluding_groups,
            datasets,
            categories,
            max_lookback,
            classification,
        },
        diags,
    )
}

/// Where a bare word is given for a parameter whose definition takes a word (`one_side(x, side =
/// long)`, `quantile(x, driver = gaussian)`), or a quoted one written bare: the spans of those words.
fn choice_words(program: &Program, catalog: &dyn Catalog) -> HashSet<(usize, usize)> {
    let mut out = HashSet::new();
    for stmt in &program.stmts {
        let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
            continue;
        };
        value.walk(&mut |e| {
            let ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            let Some(sig) = catalog
                .operator(&callee.name)
                .and_then(|o| o.signature)
                .or_else(|| crate::catalog::builtin_signature(&callee.name))
            else {
                return;
            };
            let mut at = 0;
            for a in args {
                let p = match &a.name {
                    Some(n) => sig.param(&n.name),
                    None => {
                        at += 1;
                        (!sig.variadic).then(|| sig.params.get(at - 1)).flatten()
                    }
                };
                if let Some(p) = p
                    && matches!(p.value_kind(), ValueKind::Word | ValueKind::Quoted)
                    && let ExprKind::Ident(word) = &a.value.kind
                    && catalog.field(word).is_none()
                {
                    out.insert((a.value.span.start, a.value.span.end));
                }
            }
        });
    }
    out
}

fn check_catalog(
    program: &Program,
    catalog: &dyn Catalog,
    scope: Scope,
    fields: &[FieldUse],
    diags: &mut Vec<Diagnostic>,
) {
    if scope == Scope::Regular && catalog.knows_fields() {
        for f in fields {
            if catalog.field(&f.name).is_none() {
                diags.push(
                    Diagnostic::error("FX0006", f.span, format!("unknown data field `{}`", f.name)).with_help(
                        "It is not in your catalog for this region, delay and universe. Check the spelling, or \
                         sync the catalog if the field is new.",
                    ),
                );
            }
        }
    }

    // Where each vector field may legally appear: as the first argument of a `vec_*` reducer.
    let mut allowed_vector_spans: HashSet<(usize, usize)> = HashSet::new();

    for stmt in &program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |e| {
            let ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            if callee.name.starts_with("vec_")
                && let Some(first) = positional(args).next()
            {
                allowed_vector_spans.insert((first.span.start, first.span.end));
                if scope == Scope::Regular
                    && let ExprKind::Ident(name) = &first.kind
                    && let Some(info) = catalog.field(name)
                    && info.kind == FieldKind::Matrix
                {
                    diags.push(Diagnostic::error(
                        "FX0009",
                        first.span,
                        format!(
                            "`{}` expects a VECTOR field, but `{name}` is a MATRIX field",
                            callee.name
                        ),
                    ));
                }
                if first.as_number().is_some() {
                    diags.push(Diagnostic::error(
                        "FX0009",
                        first.span,
                        format!("`{}` needs event (VECTOR) data, not a constant", callee.name),
                    ));
                }
            }
            // Your catalog first; with no catalog of operators, what BRAIN documents.
            let op = if catalog.knows_operators() {
                let Some(op) = catalog.operator(&callee.name) else {
                    let diag = match catalog.withheld(&callee.name) {
                        Some(why) => Diagnostic::error(
                            "FX0007",
                            callee.span,
                            format!("`{}` is not used in this account: {why}", callee.name),
                        )
                        .with_help("Data → Operators lists which operators this account uses, and lets you turn one on if your account has it."),
                        None => Diagnostic::error(
                            "FX0007",
                            callee.span,
                            format!("unknown operator `{}`", callee.name),
                        )
                        .with_help("It is not in your operator catalog; your access level may not include it."),
                    };
                    diags.push(diag);
                    return;
                };
                if !op.scopes.is_empty() && !op.scopes.contains(&scope) {
                    diags.push(Diagnostic::error(
                        "FX0010",
                        callee.span,
                        format!("`{}` is not available in {scope:?} expressions", callee.name),
                    ));
                }
                Some(op)
            } else {
                None
            };
            // Keywords BRAIN refused before are refused here too.
            for a in args {
                let Some(kw) = &a.name else { continue };
                if let Some(r) = catalog.refusal(&callee.name, &kw.name) {
                    let value = crate::printer::format_expr(&a.value);
                    if r.values.is_empty() || r.values.len() >= 2 || r.values.contains(&value) {
                        diags.push(
                            Diagnostic::error(
                                "FX0017",
                                kw.span,
                                format!("BRAIN refused `{}={value}` in `{}` before", kw.name, callee.name),
                            )
                            .with_help(format!("It said: {}", r.message)),
                        );
                    }
                }
            }
            // A definition that is not a call (`input1 < input2`) still has a known shape.
            let (sig, from_catalog) = match op.and_then(|o| o.signature) {
                Some(sig) => (sig, true),
                None => match crate::catalog::builtin_signature(&callee.name) {
                    Some(sig) => (sig, true),
                    None => match crate::catalog::fallback_signature(&callee.name) {
                        Some(sig) => (sig, false),
                        None => {
                            // Nothing says which names it takes: a keyword cannot be checked, so
                            // it is not sent.
                            for a in args {
                                if let Some(kw) = &a.name {
                                    diags.push(
                                        Diagnostic::error(
                                            "FX0008",
                                            kw.span,
                                            format!(
                                                "Pitwall does not know the parameters of `{}`, so `{}=` cannot be checked",
                                                callee.name, kw.name
                                            ),
                                        )
                                        .with_help(
                                            "Sync the operators (Data screen) so its definition is known, or write it without keywords.",
                                        ),
                                    );
                                }
                            }
                            return;
                        }
                    },
                },
            };
            check_arguments(e, &callee.name, args, &sig, from_catalog, diags);
        });
    }

    if scope == Scope::Regular {
        for stmt in &program.stmts {
            let value = match &stmt.kind {
                StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
                StmtKind::Error => continue,
            };
            value.walk(&mut |e| {
                if let ExprKind::Ident(name) = &e.kind
                    && fields
                        .iter()
                        .any(|f| &f.name == name && f.kind == FieldKind::Vector)
                    && !allowed_vector_spans.contains(&(e.span.start, e.span.end))
                {
                    diags.push(
                        Diagnostic::error(
                            "FX0009",
                            e.span,
                            format!("vector field `{name}` must be reduced first"),
                        )
                        .with_help(format!(
                            "Wrap it in a vector operator such as `vec_avg({name})`, `vec_sum({name})` or \
                                 `vec_count({name})` before using matrix operators."
                        )),
                    );
                }
            });
        }
    }
}

/// Checks a call's arguments against the operator's signature, as BRAIN does: required ones are
/// given, no more than it takes, parameters with literal defaults by name only, and only names it
/// has.
fn check_arguments(
    e: &Expr,
    name: &str,
    args: &[crate::ast::Arg],
    sig: &crate::catalog::Signature,
    from_catalog: bool,
    diags: &mut Vec<Diagnostic>,
) {
    let n_positional = positional(args).count();
    let limit = sig.positional_limit();
    let mut supplied: HashSet<&str> = sig
        .params
        .iter()
        .take(if sig.variadic {
            n_positional.min(limit)
        } else {
            n_positional
        })
        .map(|p| p.name.as_str())
        .collect();
    for arg in args {
        let Some(kw) = &arg.name else { continue };
        if sig.param(&kw.name).is_none() {
            let message = format!("`{name}` has no parameter named `{}`", kw.name);
            let names: Vec<&str> = sig.params.iter().map(|p| p.name.as_str()).collect();
            let help = format!("Its parameters are: {}.", names.join(", "));
            // A guessed signature does not know every name; your catalog's definition does.
            diags.push(if from_catalog {
                Diagnostic::error("FX0008", kw.span, message).with_help(help)
            } else {
                Diagnostic::warning("FX0008", kw.span, message)
            });
        } else if !supplied.insert(kw.name.as_str()) {
            diags.push(Diagnostic::error(
                "FX0008",
                kw.span,
                format!("`{}` is given more than once", kw.name),
            ));
        }
    }
    if !sig.variadic && n_positional > sig.params.len() {
        diags.push(Diagnostic::error(
            "FX0011",
            e.span,
            format!(
                "`{name}` takes at most {} arguments, got {n_positional}",
                sig.params.len()
            ),
        ));
    } else if !sig.variadic && n_positional > limit {
        let p = &sig.params[limit];
        let value = positional(args).nth(limit).map(crate::printer::format_expr);
        let example = format!("{}={}", p.name, value.as_deref().unwrap_or("…"));
        diags.push(
            Diagnostic::error(
                "FX0012",
                positional(args).nth(limit).map_or(e.span, |a| a.span),
                format!("`{name}` takes `{}` by name: write `{example}`", p.name),
            )
            .with_help(
                "BRAIN accepts parameters that have a default only as keyword arguments; given by \
                 position, the simulation fails.",
            ),
        );
    }
    let missing: Vec<&crate::catalog::Param> = sig
        .params
        .iter()
        .filter(|p| p.required() && !supplied.contains(p.name.as_str()))
        .collect();
    if !missing.is_empty() {
        let names: Vec<&str> = missing.iter().map(|p| p.name.as_str()).collect();
        let mut d = Diagnostic::error(
            "FX0011",
            e.span,
            format!("`{name}` is missing required argument(s): {}", names.join(", ")),
        );
        // A placeholder default (`nth = k`) or a parameter BRAIN takes by name is written by name.
        let by_name: Vec<String> = missing
            .iter()
            // A window placeholder (`lookback = d`) is a plain integer by position, not by name.
            .filter(|p| {
                p.by_name
                    || (p.placeholder_default() && p.default.as_deref().map(str::trim) != Some("d"))
                    || n_positional >= limit
            })
            .map(|p| format!("{}=…", p.name))
            .collect();
        if !by_name.is_empty() {
            d = d.with_help(format!(
                "BRAIN refuses the call without it (\"Parameter is required\"): add {}.",
                by_name.join(", ")
            ));
        }
        diags.push(d);
    }
}

/// The argument given for a parameter: by name, or by its position in the signature.
fn argument<'a>(
    args: &'a [crate::ast::Arg],
    sig: &crate::catalog::Signature,
    param: &str,
) -> Option<&'a Expr> {
    if let Some(a) = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.name == param))
    {
        return Some(&a.value);
    }
    let index = sig.params.iter().position(|p| p.name == param)?;
    positional(args).nth(index)
}

/// What each argument holds, checked against what the operator expects, so a simulation is never
/// refused for it: a window is a whole number of days, a group slot holds a group, a keyword's value
/// has the type of its default, and a `vec_*` operator reduces a vector field.
fn typed_arguments(
    name: &str,
    args: &[crate::ast::Arg],
    catalog: &dyn Catalog,
    variables: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) {
    let sig = catalog
        .operator(name)
        .and_then(|o| o.signature)
        .or_else(|| crate::catalog::builtin_signature(name))
        .or_else(|| crate::catalog::fallback_signature(name));
    // A time-series window: a whole, positive number of days.
    let window = match &sig {
        Some(sig) => ["d", "lookback"].iter().find_map(|p| argument(args, sig, p)),
        None if name.starts_with("ts_") => {
            let at = if matches!(name, "ts_corr" | "ts_covariance" | "ts_regression") {
                2
            } else {
                1
            };
            positional(args).nth(at)
        }
        None => None,
    };
    if let Some(w) = window {
        match (&w.kind, w.as_number()) {
            (_, Some(v)) if v.fract() != 0.0 || v == 0.0 => diags.push(
                Diagnostic::error(
                    "FX0015",
                    w.span,
                    format!("`{name}` needs a whole number of days, not {v}"),
                )
                .with_help("Use a positive whole number such as 5, 20, 60 or 252."),
            ),
            (ExprKind::Ident(id), None)
                if !variables.contains(id.as_str()) && catalog.field(id).is_some() =>
            {
                diags.push(Diagnostic::error(
                    "FX0015",
                    w.span,
                    format!("`{name}` needs a number of days as its window, not the field `{id}`"),
                ));
            }
            (ExprKind::Call { .. } | ExprKind::Binary { .. } | ExprKind::Ternary { .. }, None) => {
                diags.push(Diagnostic::error(
                    "FX0015",
                    w.span,
                    format!("`{name}` needs a fixed number of days as its window, not an expression"),
                ));
            }
            _ => {}
        }
    }
    // A group slot: a group field, a variable holding one, or a group built by bucket/densify.
    if let Some(sig) = &sig
        && let Some(g) = argument(args, sig, "group")
    {
        let ok = match &g.kind {
            ExprKind::Ident(id) => {
                variables.contains(id.as_str())
                    || catalog
                        .field(id)
                        .is_none_or(|f| matches!(f.kind, FieldKind::Group | FieldKind::Unknown))
            }
            ExprKind::Call { callee, .. } => matches!(
                callee.name.as_str(),
                "bucket" | "densify" | "group_cartesian_product" | "group_coalesce"
            ),
            _ => false,
        };
        if !ok {
            diags.push(
                Diagnostic::error("FX0015", g.span, format!("`{name}` needs a group here")).with_help(
                    "A group field such as industry, subindustry, sector or market, or bucket(...).",
                ),
            );
        }
    }
    // Keyword values of the type their defaults have.
    if let Some(sig) = &sig {
        for a in args {
            let Some(kw) = &a.name else { continue };
            let Some(default) = sig
                .param(&kw.name)
                .and_then(|p| p.default.as_deref())
                .map(str::trim)
            else {
                continue;
            };
            let kind = sig.param(&kw.name).map_or(ValueKind::Any, |p| p.value_kind());
            let string = kind == ValueKind::Quoted;
            let v = &a.value;
            let word = |x: &str| catalog.field(x).is_none() && !variables.contains(x);
            let fits = match kind {
                ValueKind::Boolean => {
                    matches!(&v.kind, ExprKind::Ident(x) if x.eq_ignore_ascii_case("true") || x.eq_ignore_ascii_case("false"))
                }
                // `nan` and `inf` are numbers too (`vec_filter(x, value=nan)`).
                ValueKind::Number => {
                    v.as_number().is_some()
                        || matches!(&v.kind, ExprKind::Ident(x) if x.eq_ignore_ascii_case("nan") || x.eq_ignore_ascii_case("inf"))
                }
                // A bare word is sent quoted, as the definition writes it.
                ValueKind::Quoted => {
                    matches!(&v.kind, ExprKind::Str { .. })
                        || matches!(&v.kind, ExprKind::Ident(x) if word(x))
                }
                // A choice (`side = long`): a word, bare or quoted, not a field or a number.
                ValueKind::Word => {
                    matches!(&v.kind, ExprKind::Str { .. })
                        || matches!(&v.kind, ExprKind::Ident(x) if word(x))
                }
                ValueKind::Any => true,
            };
            // A choice BRAIN fixes (`side` of `one_side`): one of its values, bare or quoted.
            if fits && let Some(choices) = crate::catalog::fixed_choices(name, &kw.name) {
                let given = match &v.kind {
                    ExprKind::Ident(x) => Some(x.as_str()),
                    ExprKind::Str { value, .. } => Some(value.trim()),
                    _ => None,
                };
                if !given.is_some_and(|g| choices.iter().any(|c| c.eq_ignore_ascii_case(g))) {
                    diags.push(Diagnostic::error(
                        "FX0016",
                        v.span,
                        format!("`{}` of `{name}` takes {}", kw.name, choices.join(" or ")),
                    ));
                    continue;
                }
            }
            if !fits {
                let what = match kind {
                    ValueKind::Boolean => "true or false".to_string(),
                    ValueKind::Number => "a number".to_string(),
                    ValueKind::Word => format!("a word naming a choice, such as `{default}`"),
                    _ => "a quoted string".to_string(),
                };
                diags.push(Diagnostic::error(
                    "FX0016",
                    v.span,
                    format!(
                        "`{}` of `{name}` takes {what} (its default is {default})",
                        kw.name
                    ),
                ));
            }
            if string
                && kw.name == "range"
                && let ExprKind::Str { value, .. } = &v.kind
                && (value.split(',').count() != 3
                    || value.split(',').any(|x| x.trim().parse::<f64>().is_err()))
            {
                diags.push(Diagnostic::error(
                    "FX0016",
                    v.span,
                    "`range` is three numbers: \"start, end, step\"",
                ));
            }
        }
    }
    // Values BRAIN accepts for parameters with a fixed range.
    for a in args {
        let Some(kw) = &a.name else { continue };
        if let Some(problem) = keyword_domain(name, &kw.name, &a.value) {
            diags.push(Diagnostic::error(
                "FX0016",
                a.value.span,
                format!("`{}` of `{name}` {problem}", kw.name),
            ));
        }
    }
    // A vector reducer reduces a vector field (or a variable holding one, or what a vector
    // operator that keeps vectors returns, such as `vec_filter`), not an expression.
    let keeps_vectors = |op: &str| {
        op.starts_with("vec_")
            && catalog
                .operator(op)
                .map_or(op.contains("filter"), |o| !crate::catalog::reduces_vectors(&o))
    };
    if name.starts_with("vec_")
        && let Some(first) = positional(args).next()
        && first.as_number().is_none()
        && !matches!(first.kind, ExprKind::Ident(_))
        && !matches!(&first.kind, ExprKind::Call { callee, .. } if keeps_vectors(&callee.name))
    {
        diags.push(Diagnostic::error(
            "FX0009",
            first.span,
            format!("`{name}` reduces a VECTOR field; give it the field itself"),
        ));
    }
}

/// What BRAIN accepts for a keyword whose values are limited; `None` when the value is fine (or
/// nothing is known about it). The problem is phrased to follow "`kw` of `op`".
fn keyword_domain(op: &str, kw: &str, value: &Expr) -> Option<String> {
    let number = value.as_number();
    // A value that is not a number at all is reported once, by the check on its default's type.
    let whole = |lo: f64, hi: f64| match number {
        None => None,
        Some(v) if v.fract() == 0.0 && (lo..=hi).contains(&v) => None,
        _ if hi.is_infinite() => Some(format!("is a whole number from {lo}")),
        _ => Some(format!("is a whole number from {lo} to {hi}")),
    };
    let between = |lo: f64, hi: f64, open_low: bool| match number {
        None => None,
        Some(v) if (if open_low { v > lo } else { v >= lo }) && v <= hi => None,
        _ if hi.is_infinite() => Some(if open_low {
            format!("is a number above {lo}")
        } else {
            format!("is a number from {lo}")
        }),
        _ => Some(format!(
            "is a number {} {lo} and up to {hi}",
            if open_low { "above" } else { "from" }
        )),
    };
    match (op, kw) {
        (_, "driver") => {
            let text = match &value.kind {
                ExprKind::Str { value, .. } => Some(value.as_str()),
                ExprKind::Ident(x) => Some(x.as_str()),
                _ => None,
            };
            match text.map(str::to_ascii_lowercase).as_deref() {
                Some("gaussian" | "uniform" | "cauchy") => None,
                _ => Some("is \"gaussian\", \"uniform\" or \"cauchy\"".into()),
            }
        }
        ("ts_regression", "rettype") => whole(0.0, 9.0),
        ("ts_regression", "lag") => whole(0.0, f64::INFINITY),
        ("ts_backfill" | "kth_element" | "ts_poly_regression", "k") => whole(1.0, f64::INFINITY),
        ("ts_moment", "k") => whole(0.0, f64::INFINITY),
        ("ts_weighted_decay", "k") => between(0.0, 1.0, false),
        ("ts_returns", "mode") => whole(1.0, 2.0),
        ("ts_entropy", "buckets") => whole(2.0, f64::INFINITY),
        ("vec_choose", "nth") => whole(0.0, f64::INFINITY),
        (_, "std") | (_, "sigma") => between(0.0, f64::INFINITY, true),
        ("rank" | "rank_by_side", "rate") => between(0.0, f64::INFINITY, false),
        ("hump", "hump") => between(0.0, f64::INFINITY, false),
        (_, "percentage") | (_, "target_tvr") | ("truncate", "maxPercent") => between(0.0, 1.0, true),
        (_, "lambda_min") | (_, "lambda_max") => between(0.0, 1.0, false),
        ("ts_decay_exp_window", "factor") => between(0.0, 1.0, true),
        ("normalize", "limit") => between(0.0, f64::INFINITY, false),
        _ => None,
    }
}

/// Operators BRAIN only accepts used a certain way, whatever your catalog says: `bucket` builds a
/// group (so it is the group of a `group_*` operator, inside `densify`, or kept in a variable),
/// `densify` takes a group, `clamp` needs a bound, `ts_regression` regresses on something other
/// than its target, and time-series windows are positive.
fn check_usage(program: &Program, catalog: &dyn Catalog, diags: &mut Vec<Diagnostic>) {
    let variables: HashSet<&str> = program
        .stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Assign { name, .. } => Some(name.name.as_str()),
            _ => None,
        })
        .collect();
    for stmt in &program.stmts {
        match &stmt.kind {
            // A variable may hold a group: `g = bucket(rank(cap), range="0,1,0.1")`.
            StmtKind::Assign { value, .. } => usage(value, Some("="), catalog, &variables, diags),
            StmtKind::Expr(value) => usage(value, None, catalog, &variables, diags),
            StmtKind::Error => {}
        }
    }
}

fn usage(
    e: &Expr,
    parent: Option<&str>,
    catalog: &dyn Catalog,
    variables: &HashSet<&str>,
    diags: &mut Vec<Diagnostic>,
) {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            let name = callee.name.as_str();
            let mut pos = positional(args);
            match name {
                "bucket" => {
                    let as_group =
                        parent.is_some_and(|p| p == "=" || p.starts_with("group_") || p == "densify");
                    if !as_group {
                        diags.push(
                            Diagnostic::error("FX0013", callee.span, "`bucket` builds a group, not a signal")
                                .with_help(
                                    "Use it as the group of a group operator, such as \
                                     `group_zscore(x, bucket(rank(cap), range=\"0,1,0.1\"))`, or inside `densify`.",
                                ),
                        );
                    }
                    let named = |n: &str| args.iter().any(|a| a.name.as_ref().is_some_and(|k| k.name == n));
                    if !named("range") && !named("buckets") {
                        diags.push(Diagnostic::error(
                            "FX0013",
                            e.span,
                            "`bucket` needs `range=\"start,end,step\"` or `buckets=\"a,b,c\"`",
                        ));
                    }
                }
                "densify" => {
                    if let Some(first) = pos.next() {
                        let group = match &first.kind {
                            ExprKind::Call { callee, .. } => {
                                matches!(
                                    callee.name.as_str(),
                                    "bucket" | "group_cartesian_product" | "densify" | "group_coalesce"
                                )
                            }
                            ExprKind::Ident(id) => {
                                variables.contains(id.as_str())
                                    || catalog.field(id).is_none_or(|f| {
                                        matches!(f.kind, FieldKind::Group | FieldKind::Unknown)
                                    })
                            }
                            _ => false,
                        };
                        if !group {
                            diags.push(Diagnostic::error(
                                "FX0013",
                                first.span,
                                "`densify` takes a group (a group field or a `bucket(...)`), not a signal",
                            ));
                        }
                    }
                }
                "clamp" => {
                    let named = |n: &str| args.iter().any(|a| a.name.as_ref().is_some_and(|k| k.name == n));
                    if !named("lower") && !named("upper") {
                        diags.push(Diagnostic::error(
                            "FX0013",
                            e.span,
                            "`clamp` needs a bound: `lower=…`, `upper=…` or both",
                        ));
                    }
                }
                "ts_regression" => {
                    if let (Some(y), Some(x)) = (pos.next(), pos.next())
                        && crate::printer::format_expr(y) == crate::printer::format_expr(x)
                    {
                        diags.push(Diagnostic::error(
                            "FX0013",
                            x.span,
                            "`ts_regression` regresses a series on itself; use a different `x`",
                        ));
                    }
                }
                n if n.starts_with("ts_") && !matches!(n, "ts_corr" | "ts_covariance" | "ts_regression") => {
                    if let Some(w) = positional(args).nth(1)
                        && w.as_number().is_some_and(|v| v < 0.0)
                    {
                        diags.push(
                            Diagnostic::error("FX0014", w.span, "a negative window looks into the future")
                                .with_help("Windows count days back; use a positive number."),
                        );
                    }
                }
                _ => {}
            }
            typed_arguments(name, args, catalog, variables, diags);
            for a in args {
                usage(&a.value, Some(name), catalog, variables, diags);
            }
        }
        ExprKind::Unary { expr, .. } => usage(expr, Some("op"), catalog, variables, diags),
        ExprKind::Binary { op, lhs, rhs } => {
            if *op == crate::ast::BinOp::Div && rhs.as_number() == Some(0.0) {
                diags.push(Diagnostic::error("FX0016", rhs.span, "division by zero"));
            }
            usage(lhs, Some("op"), catalog, variables, diags);
            usage(rhs, Some("op"), catalog, variables, diags);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            for x in [cond, then, otherwise] {
                usage(x, Some("op"), catalog, variables, diags);
            }
        }
        ExprKind::Member { object, .. } => usage(object, Some("op"), catalog, variables, diags),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{FieldInfo, MemoryCatalog, NoCatalog};
    use crate::parser::parse;

    fn run(src: &str, catalog: &dyn Catalog) -> (Analysis, Vec<Diagnostic>) {
        let parsed = parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        analyse(&parsed.program, catalog, Scope::Regular)
    }

    fn field(id: &str, kind: FieldKind, dataset: &str, category: &str) -> FieldInfo {
        FieldInfo {
            id: id.into(),
            kind,
            dataset: Some(dataset.into()),
            category: Some(category.into()),
        }
    }

    #[test]
    fn counts_operators_like_brain_estimates() {
        let (a, _) = run(
            "ts_rank(ts_backfill(operating_income, 60), 252) * -1 + group_rank(x, industry)",
            &NoCatalog,
        );
        // ts_rank, group_rank counted (ts_backfill not), plus `*` and `+`; `-1` is a literal.
        assert_eq!(a.operator_count, 4);
        assert_eq!(a.unique_fields_excluding_groups, 2);
        assert_eq!(a.max_lookback, Some(252));
        assert!(a.classification.power_pool_structure);
        assert_eq!(a.classification.single_dataset, None);
    }

    #[test]
    fn variables_are_not_fields_and_unused_ones_warn() {
        let (a, d) = run("a = rank(close); b = volume; a", &NoCatalog);
        let names: Vec<_> = a.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["close", "volume"]);
        assert!(d.iter().any(|d| d.code == "FX0005" && d.message.contains("`b`")));
    }

    #[test]
    fn use_before_assignment_is_an_error() {
        let (_, d) = run("x = y + 1; y = close; x", &NoCatalog);
        assert!(d.iter().any(|d| d.code == "FX0004"));
    }

    #[test]
    fn catalog_checks_fields_vectors_and_datasets() {
        let mut cat = MemoryCatalog::default();
        cat.add_field(field(
            "nws12_afterhsz_120_min",
            FieldKind::Vector,
            "news12",
            "news",
        ))
        .add_field(field("close", FieldKind::Matrix, "pv1", "pv"))
        .add_field(field("industry", FieldKind::Group, "pv1", "pv"));

        let (a, d) = run(
            "group_rank(ts_decay_linear(vec_count(nws12_afterhsz_120_min), 10), industry)",
            &cat,
        );
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(a.datasets, ["news12"]);
        assert_eq!(a.classification.single_dataset, Some(true));

        let (_, d) = run("rank(nws12_afterhsz_120_min)", &cat);
        assert!(d.iter().any(|d| d.code == "FX0009"));

        let (_, d) = run("vec_avg(close)", &cat);
        assert!(
            d.iter()
                .any(|d| d.code == "FX0009" && d.message.contains("MATRIX"))
        );

        let (_, d) = run("rank(clsoe)", &cat);
        assert!(d.iter().any(|d| d.code == "FX0006"));
    }

    #[test]
    fn catalog_checks_operators_and_arity() {
        let mut cat = MemoryCatalog::default();
        cat.add_operator_definition(
            "ts_rank(x, d, constant = 0)",
            &[Scope::Regular],
            Some("Time Series"),
        )
        .add_operator_definition("rank(x, rate=2)", &[Scope::Regular], Some("Cross Sectional"))
        .add_operator_definition("generate_stats(alpha)", &[Scope::Combo], Some("Special"));

        let (_, d) = run("ts_rank(close, 20, constant=1)", &cat);
        assert!(d.is_empty(), "{d:?}");
        let (_, d) = run("ts_rank(close)", &cat);
        assert!(
            d.iter()
                .any(|d| d.code == "FX0011" && d.message.contains("missing"))
        );
        let (_, d) = run("rank(close, 2, 3)", &cat);
        assert!(
            d.iter()
                .any(|d| d.code == "FX0011" && d.message.contains("at most"))
        );
        let (_, d) = run("rank(close, speed=1)", &cat);
        assert!(d.iter().any(|d| d.code == "FX0008"));
        let (_, d) = run("ts_zscore(close, 20)", &cat);
        assert!(d.iter().any(|d| d.code == "FX0007"));
        let (_, d) = run("generate_stats(close)", &cat);
        assert!(d.iter().any(|d| d.code == "FX0010"));
    }

    #[test]
    fn structure_classes_follow_fields_datasets_and_categories() {
        use Structure::*;
        assert_eq!(Structure::of(&[]), None);
        assert_eq!(Structure::of(&[(None, None)]), Some(SingleField));
        assert_eq!(
            Structure::of(&[(Some("pv1"), None), (Some("pv1"), None)]),
            Some(SingleDataset)
        );
        assert_eq!(
            Structure::of(&[(Some("fnd6"), Some("fundamental")), (Some("pv1"), Some("pv"))]),
            Some(CrossDataset)
        );
        assert_eq!(
            Structure::of(&[
                (Some("fnd6"), Some("fundamental")),
                (Some("fnd2"), Some("fundamental")),
                (Some("pv1"), Some("pv"))
            ]),
            Some(CrossDataset)
        );
        assert_eq!(
            Structure::of(&[
                (Some("fnd6"), Some("fundamental")),
                (Some("news12"), Some("news")),
                (Some("pv1"), Some("pv"))
            ]),
            Some(Wide)
        );
        assert_eq!(Structure::of(&[(Some("a"), None), (None, None)]), None);
        assert_eq!(Structure::of(&[(Some("a"), Some("x")), (Some("b"), None)]), None);
    }
}
