//! Splitting an expression into named steps, for a readable rewrite of the same alpha.
//!
//! Every operator call becomes one step (innermost first), its inputs referring to the steps before
//! it, and the last line combines them. Variables a program already has are followed through, so the
//! split always reads the alpha as BRAIN evaluates it. The split is mechanical: only the names of the
//! steps are chosen elsewhere (by you or the AI), and [`same_alpha`] proves the rendered program is
//! the original alpha before anything is simulated.
//!
//! ```
//! let split = pw_fx::steps::split("-ts_max(vec_range(oth416_topic_14), 90)").unwrap();
//! assert_eq!(split.steps.len(), 2);
//! let names = [("vec_range", "topic_spread"), ("ts_max", "peak_spread")];
//! let names = split
//!     .steps
//!     .iter()
//!     .zip(names)
//!     .map(|(s, (_, n))| (s.key.clone(), n.to_string()))
//!     .collect();
//! let code = split.render(&names, Some("/*\nHYPOTHESIS: ...\n*/")).unwrap();
//! assert!(code.ends_with("topic_spread = vec_range(oth416_topic_14);\npeak_spread = ts_max(topic_spread, 90);\n-peak_spread"));
//! assert!(pw_fx::steps::same_alpha("-ts_max(vec_range(oth416_topic_14), 90)", &code));
//! ```

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::ast::{Arg, Expr, ExprKind, Ident, StmtKind};
use crate::printer::format_expr;
use crate::span::Span;

/// One step of a split: an operator applied to fields, numbers and earlier steps.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// The step's placeholder (`step1`, `step2`…), replaced by its name when rendered.
    pub key: String,
    /// The operator this step applies.
    pub operator: String,
    /// The step with earlier steps by their placeholders, e.g. `ts_max(step1, 90)`.
    pub code: String,
    /// The same step written out in full, e.g. `ts_max(vec_range(oth416_topic_14), 90)`.
    pub full: String,
    /// The earlier steps it reads.
    pub inputs: Vec<String>,
    #[serde(skip)]
    expr: Expr,
}

/// An expression split into steps, and the last line that combines them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Split {
    pub steps: Vec<Step>,
    /// The last line with steps by their placeholders, e.g. `-step2`.
    pub result_code: String,
    /// The whole alpha as one expression, variables written out.
    pub inlined: String,
    #[serde(skip)]
    result: Expr,
}

const PREFIX: &str = "__pw_step";

fn key(n: usize) -> String {
    format!("{PREFIX}{n}__")
}

/// The placeholder's display form (`step1`) for a key.
pub fn display_key(key: &str) -> String {
    key.strip_prefix(PREFIX)
        .and_then(|k| k.strip_suffix("__"))
        .map(|n| format!("step{n}"))
        .unwrap_or_else(|| key.to_string())
}

fn ident(name: &str) -> Expr {
    Expr {
        kind: ExprKind::Ident(name.to_string()),
        span: Span::default(),
    }
}

struct Splitter {
    steps: Vec<Step>,
    seen: HashMap<String, String>,
    /// Each step's key → its expression written out in full.
    full: HashMap<String, Expr>,
}

impl Splitter {
    /// `e` with every call lifted into a step; variables in `env` are followed through.
    fn lift(&mut self, e: &Expr, env: &HashMap<String, Expr>) -> Expr {
        let rebuilt = |kind| Expr { kind, span: e.span };
        match &e.kind {
            ExprKind::Ident(name) => env.get(name).cloned().unwrap_or_else(|| e.clone()),
            ExprKind::Unary { op, expr } => rebuilt(ExprKind::Unary {
                op: *op,
                expr: Box::new(self.lift(expr, env)),
            }),
            ExprKind::Binary { op, lhs, rhs } => rebuilt(ExprKind::Binary {
                op: *op,
                lhs: Box::new(self.lift(lhs, env)),
                rhs: Box::new(self.lift(rhs, env)),
            }),
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => rebuilt(ExprKind::Ternary {
                cond: Box::new(self.lift(cond, env)),
                then: Box::new(self.lift(then, env)),
                otherwise: Box::new(self.lift(otherwise, env)),
            }),
            ExprKind::Member { object, field } => rebuilt(ExprKind::Member {
                object: Box::new(self.lift(object, env)),
                field: field.clone(),
            }),
            ExprKind::Call { callee, args } => {
                let args: Vec<Arg> = args
                    .iter()
                    .map(|a| Arg {
                        name: a.name.clone(),
                        value: self.lift(&a.value, env),
                        span: a.span,
                    })
                    .collect();
                let call = rebuilt(ExprKind::Call {
                    callee: callee.clone(),
                    args,
                });
                let code = format_expr(&call);
                if let Some(k) = self.seen.get(&code) {
                    return ident(k);
                }
                let k = key(self.steps.len() + 1);
                let mut inputs = Vec::new();
                call.walk(&mut |x| {
                    if let ExprKind::Ident(n) = &x.kind
                        && n.starts_with(PREFIX)
                        && !inputs.contains(n)
                    {
                        inputs.push(n.clone());
                    }
                });
                let full = self.expand(&call);
                self.full.insert(k.clone(), full.clone());
                self.seen.insert(code.clone(), k.clone());
                self.steps.push(Step {
                    key: k.clone(),
                    operator: callee.name.clone(),
                    code: code.clone(),
                    full: format_expr(&full),
                    inputs,
                    expr: call,
                });
                ident(&k)
            }
            ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Error => e.clone(),
        }
    }

    /// `e` with every step placeholder replaced by the step written out in full.
    fn expand(&self, e: &Expr) -> Expr {
        rename(e, &|n| self.full.get(n).cloned())
    }
}

/// `e` with identifiers replaced where `f` gives a replacement.
fn rename(e: &Expr, f: &dyn Fn(&str) -> Option<Expr>) -> Expr {
    let rebuilt = |kind| Expr { kind, span: e.span };
    match &e.kind {
        ExprKind::Ident(n) => f(n).unwrap_or_else(|| e.clone()),
        ExprKind::Unary { op, expr } => rebuilt(ExprKind::Unary {
            op: *op,
            expr: Box::new(rename(expr, f)),
        }),
        ExprKind::Binary { op, lhs, rhs } => rebuilt(ExprKind::Binary {
            op: *op,
            lhs: Box::new(rename(lhs, f)),
            rhs: Box::new(rename(rhs, f)),
        }),
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => rebuilt(ExprKind::Ternary {
            cond: Box::new(rename(cond, f)),
            then: Box::new(rename(then, f)),
            otherwise: Box::new(rename(otherwise, f)),
        }),
        ExprKind::Member { object, field } => rebuilt(ExprKind::Member {
            object: Box::new(rename(object, f)),
            field: field.clone(),
        }),
        ExprKind::Call { callee, args } => rebuilt(ExprKind::Call {
            callee: Ident {
                name: callee.name.clone(),
                span: callee.span,
            },
            args: args
                .iter()
                .map(|a| Arg {
                    name: a.name.clone(),
                    value: rename(&a.value, f),
                    span: a.span,
                })
                .collect(),
        }),
        ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Error => e.clone(),
    }
}

/// Splits a Fast Expression into steps. `None` when it does not parse or has no final expression.
pub fn split(source: &str) -> Option<Split> {
    let parsed = crate::parse(source);
    if parsed
        .diagnostics
        .iter()
        .any(|d| d.severity == crate::Severity::Error)
    {
        return None;
    }
    let mut s = Splitter {
        steps: Vec::new(),
        seen: HashMap::new(),
        full: HashMap::new(),
    };
    let mut env: HashMap<String, Expr> = HashMap::new();
    let last = parsed.program.stmts.len().checked_sub(1)?;
    let mut result = None;
    for (i, stmt) in parsed.program.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                let lifted = s.lift(value, &env);
                env.insert(name.name.clone(), lifted);
            }
            StmtKind::Expr(e) if i == last => result = Some(s.lift(e, &env)),
            StmtKind::Expr(_) => {}
            StmtKind::Error => return None,
        }
    }
    let result = result?;
    let inlined = format_expr(&s.expand(&result));
    // Only the steps the result needs (an unused assignment adds nothing to the alpha).
    let mut needed: Vec<String> = Vec::new();
    let mut stack: Vec<Expr> = vec![result.clone()];
    while let Some(e) = stack.pop() {
        e.walk(&mut |x| {
            if let ExprKind::Ident(n) = &x.kind
                && n.starts_with(PREFIX)
                && !needed.contains(n)
            {
                needed.push(n.clone());
                if let Some(step) = s.steps.iter().find(|st| &st.key == n) {
                    stack.push(step.expr.clone());
                }
            }
        });
    }
    let kept: Vec<Step> = s
        .steps
        .into_iter()
        .filter(|st| needed.contains(&st.key))
        .collect();
    // Renumber so the placeholders run step1, step2… in order.
    let renumber: BTreeMap<String, String> = kept
        .iter()
        .enumerate()
        .map(|(i, st)| (st.key.clone(), key(i + 1)))
        .collect();
    let swap = |e: &Expr| rename(e, &|n| renumber.get(n).map(|k| ident(k)));
    let steps = kept
        .into_iter()
        .map(|st| {
            let expr = swap(&st.expr);
            Step {
                key: renumber[&st.key].clone(),
                operator: st.operator,
                code: format_expr(&expr),
                full: st.full,
                inputs: st
                    .inputs
                    .iter()
                    .filter_map(|k| renumber.get(k).cloned())
                    .collect(),
                expr,
            }
        })
        .collect();
    let result = swap(&result);
    Some(Split {
        steps,
        result_code: format_expr(&result),
        inlined,
        result,
    })
}

impl Split {
    /// The program with each step under its name (`names`: placeholder key → name), after an
    /// optional comment. Every step needs a name.
    pub fn render(&self, names: &BTreeMap<String, String>, comment: Option<&str>) -> Result<String, String> {
        for st in &self.steps {
            if names.get(&st.key).is_none_or(|n| n.trim().is_empty()) {
                return Err(format!("{} has no name", display_key(&st.key)));
            }
        }
        let named = |e: &Expr| rename(e, &|n| names.get(n).map(|m| ident(m.trim())));
        let mut out = String::new();
        if let Some(c) = comment.map(str::trim).filter(|c| !c.is_empty()) {
            out.push_str(c);
            out.push('\n');
        }
        for st in &self.steps {
            out.push_str(names[&st.key].trim());
            out.push_str(" = ");
            out.push_str(&format_expr(&named(&st.expr)));
            out.push_str(";\n");
        }
        out.push_str(&format_expr(&named(&self.result)));
        Ok(out)
    }
}

/// True when BRAIN would simulate both programs identically: same canonical hash (comments,
/// layout and variables aside).
pub fn same_alpha(a: &str, b: &str) -> bool {
    match (crate::canonical(a), crate::canonical(b)) {
        (Some(x), Some(y)) => x.hash == y.hash,
        _ => false,
    }
}

/// Text made safe inside a `/* … */` comment and for BRAIN: plain ASCII, no comment markers.
pub fn comment_safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '\u{2032}' => out.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201F}' | '\u{2033}' => out.push('"'),
            '\u{2010}'..='\u{2015}' | '\u{2212}' => out.push('-'),
            '\u{2026}' => out.push_str("..."),
            '\u{00A0}' | '\u{2009}' | '\u{202F}' => out.push(' '),
            '\t' => out.push(' '),
            '\n' | '\r' => out.push(c),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => {}
        }
    }
    let mut s = out;
    while s.contains("*/") || s.contains("/*") {
        s = s.replace("*/", "* /").replace("/*", "/ *");
    }
    s
}

/// The comment block above a rewritten alpha.
pub fn comment_block(hypothesis: &str, implementation: &str) -> String {
    format!(
        "/*\nHYPOTHESIS: {}\n\nIMPLEMENTATION: {}\n*/",
        comment_safe(hypothesis.trim()),
        comment_safe(implementation.trim())
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn names(split: &Split, ns: &[&str]) -> BTreeMap<String, String> {
        split
            .steps
            .iter()
            .zip(ns)
            .map(|(s, n)| (s.key.clone(), n.to_string()))
            .collect()
    }

    #[test]
    fn the_worked_example_splits_into_two_steps() {
        let src = "-ts_max(vec_range(oth416_topic_14), 90)";
        let s = split(src).unwrap();
        assert_eq!(s.steps.len(), 2);
        assert_eq!(s.steps[0].operator, "vec_range");
        assert_eq!(s.steps[1].code, format!("ts_max({}, 90)", s.steps[0].key));
        assert_eq!(s.steps[1].full, "ts_max(vec_range(oth416_topic_14), 90)");
        assert_eq!(s.steps[1].inputs, vec![s.steps[0].key.clone()]);
        let code = s
            .render(
                &names(&s, &["topic_spread", "peak_spread"]),
                Some(&comment_block(
                    "Wide spread underperforms.",
                    "vec_range then ts_max.",
                )),
            )
            .unwrap();
        assert_eq!(
            code,
            "/*\nHYPOTHESIS: Wide spread underperforms.\n\nIMPLEMENTATION: vec_range then ts_max.\n*/\n\
             topic_spread = vec_range(oth416_topic_14);\npeak_spread = ts_max(topic_spread, 90);\n-peak_spread"
        );
        assert!(same_alpha(src, &code));
        assert!(!same_alpha(src, "ts_max(vec_range(oth416_topic_14), 90)"));
        assert_eq!(split(&code).unwrap().inlined, src);
    }

    #[test]
    fn shared_parts_become_one_step_and_variables_are_followed() {
        let s = split("a = rank(close); b = a - rank(volume); unused = ts_mean(close, 5); b * a").unwrap();
        let ops: Vec<&str> = s.steps.iter().map(|st| st.operator.as_str()).collect();
        assert_eq!(ops, vec!["rank", "rank"], "{s:?}");
        let code = s
            .render(&names(&s, &["close_rank", "volume_rank"]), None)
            .unwrap();
        assert_eq!(
            code,
            "close_rank = rank(close);\nvolume_rank = rank(volume);\n(close_rank - volume_rank) * close_rank"
        );
        assert!(same_alpha(
            "a = rank(close); b = a - rank(volume); unused = ts_mean(close, 5); b * a",
            &code
        ));
    }

    #[test]
    fn keyword_arguments_and_groups_survive() {
        let src = "group_neutralize(ts_rank(close, 20, constant=0), subindustry)";
        let s = split(src).unwrap();
        let code = s.render(&names(&s, &["close_rank", "neutral"]), None).unwrap();
        assert!(code.contains("ts_rank(close, 20, constant=0)"));
        assert!(code.ends_with("neutral"));
        assert!(same_alpha(src, &code));
    }

    #[test]
    fn a_missing_name_is_refused_and_bad_input_is_none() {
        let s = split("rank(close)").unwrap();
        assert!(s.render(&BTreeMap::new(), None).is_err());
        assert!(split("rank(").is_none());
        assert!(split("").is_none());
        let plain = split("-returns").unwrap();
        assert!(plain.steps.is_empty());
        assert_eq!(plain.render(&BTreeMap::new(), None).unwrap(), "-returns");
    }

    #[test]
    fn comments_are_made_safe() {
        assert_eq!(comment_safe("a */ b /* c"), "a * / b / * c");
        assert_eq!(comment_safe("“quoted” — it’s…"), "\"quoted\" - it's...");
        assert_eq!(comment_safe("**/"), "** /");
    }
}
