//! Changes to the campaign's best results so far.
//!
//! A result close to the gates is a better starting point than a fresh draw: one change at a time
//! (another field from the same dataset, another operator of the same role, another peer group, a
//! smoother when it trades too much, the opposite sign when it is reliably wrong) explores the
//! neighbourhood that already works. Windows are not mutated here: the refinement step moves
//! survivors' windows to their neighbours and checks for a plateau.

use pw_fx::ast::{Arg, Expr, ExprKind, Ident, StmtKind, UnaryOp};
use pw_fx::printer::format_program;

use crate::grammar::{Role, SMOOTHERS, Vocabulary, pick_op};
use crate::rng::Rng;

/// A simulated candidate worth changing.
#[derive(Debug, Clone, PartialEq)]
pub struct Parent {
    pub id: String,
    pub expression: String,
    pub sharpe: f64,
    pub fitness: f64,
    /// Daily turnover as a fraction.
    pub turnover: f64,
}

impl Parent {
    /// How promising the parent is, whichever its sign.
    pub fn quality(&self) -> f64 {
        (0.6 * self.fitness + 0.4 * self.sharpe).abs()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mutation {
    /// The opposite position: for results that are reliably wrong.
    Flip,
    /// Another field, from the same dataset where possible.
    Field,
    /// Another operator with the same role and signature.
    Operator,
    /// Another peer group, or a group operator around the whole expression.
    Group,
    /// A smoother around the whole expression, for results that trade too much.
    Smooth,
    /// Standardize the parent's innovation against its prior history.
    Innovation,
    /// Traded only where a related field is high (`rank(f) > t ? parent : nan`).
    Gate,
    /// Added to another good result, both ranked: two ideas in one alpha.
    Combine,
    /// Wrapped by an operator it does not use yet, in a form that operator's rule gives
    /// ([`crate::oprules`]): every operator of the account gets used, each as it should be.
    Wrap,
}

pub const MUTATIONS: [Mutation; 9] = [
    Mutation::Flip,
    Mutation::Field,
    Mutation::Operator,
    Mutation::Group,
    Mutation::Smooth,
    Mutation::Innovation,
    Mutation::Gate,
    Mutation::Combine,
    Mutation::Wrap,
];

impl Mutation {
    pub fn id(self) -> &'static str {
        match self {
            Mutation::Flip => "flip",
            Mutation::Field => "field",
            Mutation::Operator => "operator",
            Mutation::Group => "group",
            Mutation::Smooth => "smooth",
            Mutation::Innovation => "lagged-innovation",
            Mutation::Gate => "gate",
            Mutation::Combine => "combine",
            Mutation::Wrap => "wrap",
        }
    }

    pub fn arm(self) -> String {
        format!("m:{}", self.id())
    }

    pub fn rationale(self) -> &'static str {
        match self {
            Mutation::Flip => "The opposite of a result that was reliably wrong.",
            Mutation::Field => "The same idea on another field from the same source.",
            Mutation::Operator => "The same idea through another operator of the same kind.",
            Mutation::Group => "The same idea compared within another peer group.",
            Mutation::Smooth => "The same idea smoothed, so it trades less.",
            Mutation::Innovation => "The parent's surprise against the mean and dispersion available before today.",
            Mutation::Gate => {
                "The same idea traded only where a related quantity is high, where it should be strongest."
            }
            Mutation::Combine => "Two results that work, ranked and added: diversification inside one alpha.",
            Mutation::Wrap => {
                "The same idea through an operator it does not use yet, written as that operator's rule says."
            }
        }
    }

    /// Whether this change makes sense for the parent.
    pub fn applies(self, p: &Parent, vocab: &Vocabulary) -> bool {
        match self {
            Mutation::Flip => p.sharpe < 0.0,
            Mutation::Field => p.sharpe > 0.0,
            Mutation::Operator => p.sharpe > 0.0 && (vocab.has(Role::Ts) || vocab.has(Role::Cs)),
            Mutation::Group => p.sharpe > 0.0 && vocab.has(Role::Group),
            Mutation::Smooth => p.sharpe > 0.0 && p.turnover > 0.25 && smoother(vocab).is_some(),
            Mutation::Innovation => p.sharpe > 0.0
                && crate::features::is_enabled("advanced-alpha")
                && ["ts_mean", "ts_std_dev", "ts_delay"].iter().all(|name| vocab.usable.iter().any(|op| op == name)),
            Mutation::Gate => p.sharpe > 0.0 && vocab.lists("rank"),
            Mutation::Combine => p.sharpe > 0.0 && vocab.lists("rank"),
            Mutation::Wrap => {
                p.sharpe > 0.0 && vocab.usable.iter().any(|n| crate::oprules::rule(n).is_some())
            }
        }
    }
}

fn smoother(vocab: &Vocabulary) -> Option<String> {
    SMOOTHERS
        .iter()
        .find(|s| vocab.ops(Role::Ts).iter().any(|o| o == *s))
        .map(|s| s.to_string())
}

/// Proposes another field for one in the expression (given the fields already present).
pub type SwapField<'a> = dyn FnMut(&str, &[String], &mut Rng) -> Option<String> + 'a;

/// What a mutation may draw on.
pub struct Context<'a> {
    pub vocab: &'a Vocabulary,
    pub groups: &'a [String],
    /// Whether an identifier is a data field (not a group or a variable).
    pub is_field: &'a dyn Fn(&str) -> bool,
    /// Another field to stand in for this one, or `None`.
    pub swap_field: &'a mut SwapField<'a>,
    /// Another good result to combine with, if there is one.
    pub partner: Option<&'a str>,
}

/// The final expression of a program as text, when it has no assignments.
fn single(expression: &str) -> Option<String> {
    let parsed = pw_fx::parse(expression);
    (parsed.diagnostics.is_empty() && parsed.program.stmts.len() == 1)
        .then(|| format_program(&parsed.program).trim().to_string())
}

/// Replaces the root with a parsed expression.
fn replace_root(root: &mut Expr, text: &str) -> bool {
    let parsed = pw_fx::parse(text);
    match parsed.program.stmts.into_iter().last().map(|s| s.kind) {
        Some(StmtKind::Expr(e)) if parsed.diagnostics.is_empty() => {
            *root = e;
            true
        }
        _ => false,
    }
}

fn visit(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    f(e);
    match &mut e.kind {
        ExprKind::Unary { expr, .. } => visit(expr, f),
        ExprKind::Binary { lhs, rhs, .. } => {
            visit(lhs, f);
            visit(rhs, f);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            visit(cond, f);
            visit(then, f);
            visit(otherwise, f);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                visit(&mut a.value, f);
            }
        }
        ExprKind::Member { object, .. } => visit(object, f),
        _ => {}
    }
}

/// Visits every node, then changes the `k`-th one `matches` accepts (chosen at random).
fn change_one(
    root: &mut Expr,
    rng: &mut Rng,
    matches: &dyn Fn(&Expr) -> bool,
    change: &mut dyn FnMut(&mut Expr, &mut Rng) -> bool,
) -> bool {
    let mut n = 0;
    visit(root, &mut |e| {
        if matches(e) {
            n += 1;
        }
    });
    if n == 0 {
        return false;
    }
    let target = rng.below(n);
    let mut i = 0;
    let mut changed = false;
    visit(root, &mut |e| {
        if matches(e) {
            if i == target {
                changed = change(e, rng);
            }
            i += 1;
        }
    });
    changed
}

fn ident(name: &str, span: pw_fx::Span) -> Expr {
    Expr {
        kind: ExprKind::Ident(name.to_string()),
        span,
    }
}

fn call(name: &str, args: Vec<Expr>, span: pw_fx::Span) -> Expr {
    Expr {
        kind: ExprKind::Call {
            callee: Ident {
                name: name.to_string(),
                span,
            },
            args: args
                .into_iter()
                .map(|value| Arg {
                    name: None,
                    span: value.span,
                    value,
                })
                .collect(),
        },
        span,
    }
}

fn number(n: u32, span: pw_fx::Span) -> Expr {
    Expr {
        kind: ExprKind::Number {
            value: f64::from(n),
            raw: n.to_string(),
        },
        span,
    }
}

/// The parent changed once, or `None` when the change does not apply to its expression.
pub fn mutate(parent: &Parent, kind: Mutation, ctx: &mut Context<'_>, rng: &mut Rng) -> Option<String> {
    let mut parsed = pw_fx::parse(&parent.expression);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    parsed.program.comments.clear();
    let fields_in: Vec<String> = {
        let mut out = Vec::new();
        for stmt in &mut parsed.program.stmts {
            if let StmtKind::Assign { value: e, .. } | StmtKind::Expr(e) = &mut stmt.kind {
                visit(e, &mut |n| {
                    if let ExprKind::Ident(name) = &n.kind
                        && (ctx.is_field)(name)
                        && !out.contains(name)
                    {
                        out.push(name.clone());
                    }
                });
            }
        }
        out
    };
    let Some(StmtKind::Expr(root)) = parsed.program.stmts.last_mut().map(|s| &mut s.kind) else {
        return None;
    };
    let span = root.span;
    let changed = match kind {
        Mutation::Innovation => {
            let body = crate::oprules::operand(&pw_fx::printer::format_expr(root));
            let window = crate::grammar::window(rng, 21, 126);
            replace_root(root, &crate::grammar::lagged_innovation(&body, &window.to_string()))
        }
        Mutation::Flip => {
            let inner = std::mem::replace(&mut root.kind, ExprKind::Error);
            root.kind = match inner {
                ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr,
                } => expr.kind,
                other => ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(Expr { kind: other, span }),
                },
            };
            true
        }
        Mutation::Field => {
            let is_field = ctx.is_field;
            let swap = &mut *ctx.swap_field;
            change_one(
                root,
                rng,
                &|e| matches!(&e.kind, ExprKind::Ident(n) if is_field(n)),
                &mut |e, rng| {
                    let ExprKind::Ident(name) = &e.kind else {
                        return false;
                    };
                    match swap(name, &fields_in, rng) {
                        Some(other) if other != *name => {
                            e.kind = ExprKind::Ident(other);
                            true
                        }
                        _ => false,
                    }
                },
            )
        }
        Mutation::Operator => {
            let vocab = ctx.vocab;
            change_one(
                root,
                rng,
                &|e| {
                    matches!(&e.kind, ExprKind::Call { callee, args }
                        if args.iter().all(|a| a.name.is_none())
                            && vocab.role_of(&callee.name).is_some_and(|r| vocab.ops(r).len() > 1))
                },
                &mut |e, rng| {
                    let ExprKind::Call { callee, .. } = &mut e.kind else {
                        return false;
                    };
                    let Some(role) = vocab.role_of(&callee.name) else {
                        return false;
                    };
                    let mut used = std::collections::HashMap::new();
                    used.insert(callee.name.clone(), usize::MAX / 2);
                    match pick_op(vocab, role, &used, rng) {
                        Some(op) if op != callee.name => {
                            callee.name = op;
                            true
                        }
                        _ => false,
                    }
                },
            )
        }
        Mutation::Group => {
            let vocab = ctx.vocab;
            let groups = ctx.groups;
            if groups.is_empty() {
                return None;
            }
            let has_group_op = {
                let mut found = false;
                visit(root, &mut |e| {
                    if let ExprKind::Call { callee, .. } = &e.kind {
                        found |= vocab.role_of(&callee.name) == Some(Role::Group);
                    }
                });
                found
            };
            if has_group_op {
                change_one(
                    root,
                    rng,
                    &|e| {
                        matches!(&e.kind, ExprKind::Call { callee, args }
                            if vocab.role_of(&callee.name) == Some(Role::Group)
                                && matches!(args.get(1).map(|a| &a.value.kind), Some(ExprKind::Ident(_))))
                    },
                    &mut |e, rng| {
                        let ExprKind::Call { args, .. } = &mut e.kind else {
                            return false;
                        };
                        let Some(arg) = args.get_mut(1) else {
                            return false;
                        };
                        let ExprKind::Ident(current) = &arg.value.kind else {
                            return false;
                        };
                        let others: Vec<&String> = groups.iter().filter(|g| *g != current).collect();
                        if others.is_empty() {
                            return false;
                        }
                        arg.value.kind = ExprKind::Ident(others[rng.below(others.len())].clone());
                        true
                    },
                )
            } else {
                let op = pick_op(vocab, Role::Group, &Default::default(), rng)?;
                let g = &groups[rng.below(groups.len())];
                let inner = std::mem::replace(root, ident("x", span));
                *root = call(&op, vec![inner, ident(g, span)], span);
                true
            }
        }
        Mutation::Smooth => {
            let op = smoother(ctx.vocab)?;
            let w = [5, 10][rng.below(2)];
            let inner = std::mem::replace(root, ident("x", span));
            *root = call(&op, vec![inner, number(w, span)], span);
            true
        }
        Mutation::Gate => {
            // A related field: another one from the same source as a field the parent uses.
            let base = fields_in.first()?;
            let other = (ctx.swap_field)(base, &fields_in, rng)?;
            let t = [0.3, 0.5][rng.below(2)];
            let body = pw_fx::printer::format_expr(root);
            let condition = format!("rank({other}) > {t}");
            let text = if ctx.vocab.lists("if_else") {
                format!("if_else({condition}, {body}, nan)")
            } else {
                format!("{condition} ? {body} : nan")
            };
            replace_root(root, &text)
        }
        Mutation::Wrap => {
            let body = pw_fx::printer::format_expr(root);
            let mut present: Vec<String> = Vec::new();
            visit(root, &mut |e| {
                if let ExprKind::Call { callee, .. } = &e.kind {
                    present.push(callee.name.clone());
                }
            });
            let is_field = ctx.is_field;
            let partner = |avoid: &[&str]| -> Option<String> {
                ["returns", "volume", "close", "cap", "vwap"]
                    .into_iter()
                    .find(|p| is_field(p) && !fields_in.iter().any(|f| f == p) && !avoid.contains(p))
                    .map(str::to_string)
            };
            let y = partner(&[]);
            let z = y.as_deref().and_then(|y| partner(&[y]));
            let vol = ["volume", "adv20"]
                .into_iter()
                .find(|v| is_field(v))
                .map(str::to_string);
            let size = ["cap", "market_cap"]
                .into_iter()
                .find(|v| is_field(v))
                .map(str::to_string);
            let long = body.len() > 120;
            let forms: Vec<(&'static str, &'static str)> = ctx
                .vocab
                .usable
                .iter()
                .filter(|n| !present.contains(n))
                .filter_map(|n| crate::oprules::rule(n))
                .flat_map(|r| r.forms.iter().map(move |(f, needs)| (r.name, *f, *needs)))
                .filter(|(_, f, needs)| {
                    *needs == crate::oprules::Needs::Any
                        && (!f.contains("{y}") || y.is_some())
                        && (!f.contains("{z}") || z.is_some())
                        && (!f.contains("{vol}") || vol.is_some())
                        && (!f.contains("{size}") || size.is_some())
                        && (!f.contains("{g}") || !ctx.groups.is_empty())
                        && (!long || f.matches("{x}").count() == 1)
                        && crate::oprules::fits_account(f, &ctx.vocab.usable)
                })
                .map(|(n, f, _)| (n, f))
                .collect();
            if forms.is_empty() {
                return None;
            }
            let (_, form) = forms[rng.below(forms.len())];
            let group = if ctx.groups.is_empty() {
                String::new()
            } else {
                ctx.groups[rng.below(ctx.groups.len())].clone()
            };
            let d = [5, 21, 63][rng.below(3)];
            let text = form
                .replace("{x}", &crate::oprules::operand(&body))
                .replace("{d}", &d.to_string())
                .replace("{g}", &group)
                .replace("{y}", y.as_deref().unwrap_or_default())
                .replace("{z}", z.as_deref().unwrap_or_default())
                .replace("{vol}", vol.as_deref().unwrap_or_default())
                .replace("{size}", size.as_deref().unwrap_or_default());
            replace_root(root, &text)
        }
        Mutation::Combine => {
            let partner = single(ctx.partner?)?;
            let body = pw_fx::printer::format_expr(root);
            if partner == body {
                return None;
            }
            replace_root(root, &format!("rank({body}) + rank({partner})"))
        }
    };
    if !changed {
        return None;
    }
    let out = format_program(&parsed.program).trim().to_string();
    (out != parent.expression.trim()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab() -> Vocabulary {
        let mut c = pw_fx::MemoryCatalog::default();
        let r = [pw_fx::Scope::Regular];
        for (def, cat) in [
            ("rank(x, rate=2)", "Cross Sectional"),
            ("zscore(x)", "Cross Sectional"),
            ("ts_mean(x, d)", "Time Series"),
            ("ts_delta(x, d)", "Time Series"),
            ("ts_decay_linear(x, d, dense = false)", "Time Series"),
            ("group_rank(x, group)", "Group"),
            ("group_neutralize(x, group)", "Group"),
        ] {
            c.add_operator_definition(def, &r, Some(cat));
        }
        Vocabulary::from_catalog(&c, &[])
    }

    fn parent(expr: &str, sharpe: f64, turnover: f64) -> Parent {
        Parent {
            id: "c1".into(),
            expression: expr.into(),
            sharpe,
            fitness: sharpe * 0.8,
            turnover,
        }
    }

    #[test]
    fn each_mutation_changes_one_thing() {
        let v = vocab();
        let groups = vec!["industry".to_string(), "sector".to_string()];
        let is_field = |n: &str| ["close", "volume", "returns"].contains(&n);
        let mut swap = |n: &str, used: &[String], _: &mut Rng| {
            ["close", "volume", "returns"]
                .iter()
                .find(|f| **f != n && !used.iter().any(|u| u == *f))
                .map(|f| f.to_string())
        };
        let mut ctx = Context {
            vocab: &v,
            groups: &groups,
            is_field: &is_field,
            swap_field: &mut swap,
            partner: Some("zscore(ts_mean(returns, 63))"),
        };
        let mut rng = Rng::for_wave(1, 1, "mutate");
        let good = parent("rank(ts_delta(close, 21))", 1.1, 0.5);

        let f = mutate(&good, Mutation::Field, &mut ctx, &mut rng).unwrap();
        assert_eq!(f, "rank(ts_delta(volume, 21))");
        let o = mutate(&good, Mutation::Operator, &mut ctx, &mut rng).unwrap();
        assert!(
            o.starts_with("zscore(") || o.contains("ts_mean(") || o.contains("ts_decay_linear("),
            "{o}"
        );
        let g = mutate(&good, Mutation::Group, &mut ctx, &mut rng).unwrap();
        assert!(
            g.starts_with("group_") && (g.ends_with(", industry)") || g.ends_with(", sector)")),
            "{g}"
        );
        let swapped = mutate(
            &parent("group_rank(close, industry)", 1.0, 0.1),
            Mutation::Group,
            &mut ctx,
            &mut rng,
        );
        assert_eq!(swapped.as_deref(), Some("group_rank(close, sector)"));
        // ts_decay_linear is blacklisted from alpha creation, so the smoother falls back to the
        // next operator in SMOOTHERS the account lists (ts_mean here).
        let s = mutate(&good, Mutation::Smooth, &mut ctx, &mut rng).unwrap();
        assert!(s.starts_with("ts_mean(rank(ts_delta(close, 21)), "), "{s}");

        let bad = parent("rank(close) - rank(volume)", -1.4, 0.2);
        assert_eq!(
            mutate(&bad, Mutation::Flip, &mut ctx, &mut rng).as_deref(),
            Some("-(rank(close) - rank(volume))")
        );
        let neg = parent("-rank(close)", -1.4, 0.2);
        assert_eq!(
            mutate(&neg, Mutation::Flip, &mut ctx, &mut rng).as_deref(),
            Some("rank(close)")
        );

        // Logic and arithmetic: a condition on a related field, and two good results added.
        let gated = mutate(&good, Mutation::Gate, &mut ctx, &mut rng).unwrap();
        assert!(
            gated.starts_with("rank(volume) > 0.") && gated.ends_with("? rank(ts_delta(close, 21)) : nan"),
            "{gated}"
        );
        let combined = mutate(&good, Mutation::Combine, &mut ctx, &mut rng).unwrap();
        assert_eq!(
            combined,
            "rank(rank(ts_delta(close, 21))) + rank(zscore(ts_mean(returns, 63)))"
        );
        assert!(Mutation::Gate.applies(&good, &v) && !Mutation::Combine.applies(&bad, &v));

        // Wrapped by an operator the parent does not use, in its rule's form, with only operators
        // the account lists.
        assert!(Mutation::Wrap.applies(&good, &v));
        for _ in 0..20 {
            let w = mutate(&good, Mutation::Wrap, &mut ctx, &mut rng).unwrap();
            assert!(
                w.contains("rank(ts_delta(close, 21))") && w != "rank(ts_delta(close, 21))",
                "{w}"
            );
            let used = crate::oprules::calls(&w);
            assert!(used.iter().all(|c| v.usable.iter().any(|u| u == c)), "{w}");
            assert!(pw_fx::canonical(&w).is_some(), "{w}");
        }

        // Which changes apply depends on the result.
        assert!(Mutation::Flip.applies(&bad, &v) && !Mutation::Field.applies(&bad, &v));
        assert!(Mutation::Smooth.applies(&good, &v));
        assert!(!Mutation::Smooth.applies(&parent("rank(close)", 1.0, 0.05), &v));
        for out in [f, o, g, s, gated, combined] {
            assert!(pw_fx::canonical(&out).is_some(), "{out}");
        }
    }
}
