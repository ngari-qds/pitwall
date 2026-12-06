//! Canonical form and semantic hashing.
//!
//! Two programs that BRAIN would simulate identically should get the same hash, so Pitwall never pays
//! quota twice for cosmetically different text. Every rewrite here is **conservative**: a false match
//! would skip a simulation that was needed, which is worse than a missed duplicate.
//!
//! Rewrites applied:
//! - comments, whitespace, statement layout and unused assignments are ignored;
//! - variables are inlined (as shared nodes, so hashing stays linear in program size);
//! - `+`, `*`, `&&`, `||` are flattened and their operands sorted; `==`/`!=` operands are sorted;
//! - `a > b` becomes `b < a` and `a >= b` becomes `b <= a`;
//! - unary plus is dropped, `- -x` becomes `x`, and `-<literal>` folds into the literal;
//! - numeric literals are compared by value (`5`, `5.0` and `5.00` are equal; `.5` equals `0.5`);
//! - keyword arguments are compared by name, independent of order;
//! - a keyword given its documented default (`rank(x, rate=2)`, `ts_decay_linear(x, d, dense=false)`)
//!   equals leaving it out, as BRAIN applies the default either way (only BRAIN's documented
//!   definitions are used, never an account's own, so the hash does not depend on what is synced).
//!
//! Deliberately **not** applied: infix vs function forms (`a + b` vs `add(a, b)`), constant folding
//! of expressions, or anything that depends on an operator's semantics.
//!
//! A second hash, the **family hash**, abstracts every data field and numeric literal. Expressions that
//! differ only in which field or window they use share a family, which feeds the "effective number of
//! trials" view (the structural-family idea ACE Studio calls Alpha DNA).

use std::collections::HashMap;
use std::rc::Rc;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::ast::{BinOp, Expr, ExprKind, Program, StmtKind, UnaryOp};

/// True when an argument is the literal a definition gives as a default (numbers by value, words
/// and strings by text, case aside).
fn same_literal(default: &str, value: &Expr) -> bool {
    let d = default.trim();
    match &value.kind {
        ExprKind::Number { value, .. } => d.parse::<f64>().is_ok_and(|x| x == *value),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => match &expr.kind {
            ExprKind::Number { value, .. } => d.parse::<f64>().is_ok_and(|x| x == -*value),
            _ => false,
        },
        ExprKind::Ident(name) => d.eq_ignore_ascii_case(name),
        ExprKind::Str { value, .. } => d.trim_matches(['"', '\'']) == value,
        _ => false,
    }
}
use crate::printer::is_commutative;

/// Identifiers that are language constants rather than data fields.
pub const CONSTANTS: &[&str] = &["nan", "NaN", "inf", "Inf", "true", "false"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Canonical {
    /// SHA-256 (hex) of the canonical expression.
    pub hash: String,
    /// SHA-256 (hex) of the structure with fields and numbers abstracted.
    pub family_hash: String,
    /// Canonical expression as an S-expression, truncated for very large programs.
    pub text: String,
}

const MAX_TEXT: usize = 8 * 1024;
const MAX_FLAT_ARGS: usize = 64;

/// Canonicalises a parsed program. Returns `None` if the program has no final expression or contains
/// parse-error nodes (such a program cannot be simulated, so it has no identity).
pub fn canonicalize(program: &Program) -> Option<Canonical> {
    let mut env: HashMap<&str, Rc<Node>> = HashMap::new();
    let mut result = None;
    let last = program.stmts.len().checked_sub(1)?;
    for (i, stmt) in program.stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                let node = build(value, &env)?;
                env.insert(name.name.as_str(), node);
            }
            StmtKind::Expr(e) if i == last => result = Some(build(e, &env)?),
            StmtKind::Expr(_) => {}
            StmtKind::Error => return None,
        }
    }
    let root = result?;
    let mut text = String::new();
    render(&root, &mut text);
    if text.len() > MAX_TEXT {
        let cut = (0..=MAX_TEXT)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        text.truncate(cut);
        text.push('…');
    }
    Some(Canonical {
        hash: hex::encode(root.hash),
        family_hash: hex::encode(root.family),
        text,
    })
}

#[derive(Debug)]
enum Kind {
    Num(String),
    Str(String),
    Free(String),
    Call {
        name: String,
        args: Vec<Rc<Node>>,
        kwargs: Vec<(String, Rc<Node>)>,
    },
    Op {
        op: &'static str,
        args: Vec<Rc<Node>>,
    },
    Neg(Rc<Node>),
    Not(Rc<Node>),
    Ternary(Rc<Node>, Rc<Node>, Rc<Node>),
    Member(Rc<Node>, String),
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    hash: [u8; 32],
    family: [u8; 32],
}

fn canon_number(v: f64) -> String {
    if v == 0.0 { "0".to_string() } else { format!("{v}") }
}

fn build(expr: &Expr, env: &HashMap<&str, Rc<Node>>) -> Option<Rc<Node>> {
    Some(match &expr.kind {
        ExprKind::Number { value, .. } => leaf(Kind::Num(canon_number(*value))),
        ExprKind::Str { value, .. } => leaf(Kind::Str(value.clone())),
        ExprKind::Ident(name) => match env.get(name.as_str()) {
            Some(node) => Rc::clone(node),
            None => leaf(Kind::Free(name.clone())),
        },
        ExprKind::Unary {
            op: UnaryOp::Plus,
            expr,
        } => build(expr, env)?,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            expr,
        } => {
            let inner = build(expr, env)?;
            match &inner.kind {
                Kind::Num(n) => {
                    let v: f64 = n.parse().ok()?;
                    leaf(Kind::Num(canon_number(-v)))
                }
                Kind::Neg(x) => Rc::clone(x),
                _ => node(Kind::Neg(inner)),
            }
        }
        ExprKind::Unary {
            op: UnaryOp::Not,
            expr,
        } => node(Kind::Not(build(expr, env)?)),
        ExprKind::Binary { op, lhs, rhs } => {
            let (op, l, r) = match op {
                BinOp::Gt => (BinOp::Lt, rhs, lhs),
                BinOp::Ge => (BinOp::Le, rhs, lhs),
                _ => (*op, lhs, rhs),
            };
            let l = build(l, env)?;
            let r = build(r, env)?;
            let sym = op.symbol();
            let mut args = Vec::new();
            if matches!(op, BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or) {
                let flat_len = |n: &Node| match &n.kind {
                    Kind::Op {
                        op: child_op,
                        args: grand,
                    } if *child_op == sym => grand.len(),
                    _ => 1,
                };
                // Flattening through shared variables could grow exponentially; past a fixed cap we
                // keep the nesting. The cap depends only on structure, so equal inputs still match.
                if flat_len(&l) + flat_len(&r) <= MAX_FLAT_ARGS {
                    for child in [l, r] {
                        match &child.kind {
                            Kind::Op {
                                op: child_op,
                                args: grand,
                            } if *child_op == sym => args.extend(grand.iter().cloned()),
                            _ => args.push(child),
                        }
                    }
                } else {
                    args.push(l);
                    args.push(r);
                }
            } else {
                args.push(l);
                args.push(r);
            }
            if is_commutative(op) {
                args.sort_by_key(|a| a.hash);
            }
            node(Kind::Op { op: sym, args })
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => node(Kind::Ternary(
            build(cond, env)?,
            build(then, env)?,
            build(otherwise, env)?,
        )),
        ExprKind::Call { callee, args } => {
            let mut positional = Vec::new();
            let mut kwargs = Vec::new();
            let documented = crate::catalog::builtin_signature(&callee.name);
            for arg in args {
                // A keyword given its documented default says what leaving it out says.
                if let (Some(n), Some(sig)) = (&arg.name, &documented)
                    && sig
                        .params
                        .iter()
                        .find(|p| p.name == n.name)
                        .and_then(|p| p.default.as_deref())
                        .is_some_and(|d| same_literal(d, &arg.value))
                {
                    continue;
                }
                let value = build(&arg.value, env)?;
                match &arg.name {
                    Some(n) => kwargs.push((n.name.clone(), value)),
                    None => positional.push(value),
                }
            }
            kwargs.sort_by(|a, b| a.0.cmp(&b.0));
            node(Kind::Call {
                name: callee.name.clone(),
                args: positional,
                kwargs,
            })
        }
        ExprKind::Member { object, field } => node(Kind::Member(build(object, env)?, field.name.clone())),
        ExprKind::Error => return None,
    })
}

fn leaf(kind: Kind) -> Rc<Node> {
    node(kind)
}

fn node(kind: Kind) -> Rc<Node> {
    let (hash, family) = digest(&kind);
    Rc::new(Node { kind, hash, family })
}

fn digest(kind: &Kind) -> ([u8; 32], [u8; 32]) {
    let mut exact = Sha256::new();
    let mut fam = Sha256::new();
    let both = |e: &mut Sha256, f: &mut Sha256, bytes: &[u8]| {
        e.update(bytes);
        f.update(bytes);
    };
    let str_field = |h: &mut Sha256, s: &str| {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    };
    match kind {
        Kind::Num(n) => {
            exact.update(b"N");
            str_field(&mut exact, n);
            fam.update(b"N#");
        }
        Kind::Str(s) => {
            both(&mut exact, &mut fam, b"S");
            str_field(&mut exact, s);
            str_field(&mut fam, s);
        }
        Kind::Free(name) => {
            exact.update(b"F");
            str_field(&mut exact, name);
            if CONSTANTS.contains(&name.as_str()) {
                fam.update(b"F");
                str_field(&mut fam, name);
            } else {
                fam.update(b"F#");
            }
        }
        Kind::Call { name, args, kwargs } => {
            both(&mut exact, &mut fam, b"C");
            str_field(&mut exact, name);
            str_field(&mut fam, name);
            both(&mut exact, &mut fam, &(args.len() as u64).to_le_bytes());
            for a in args {
                exact.update(a.hash);
                fam.update(a.family);
            }
            both(&mut exact, &mut fam, &(kwargs.len() as u64).to_le_bytes());
            for (k, v) in kwargs {
                str_field(&mut exact, k);
                str_field(&mut fam, k);
                exact.update(v.hash);
                fam.update(v.family);
            }
        }
        Kind::Op { op, args } => {
            both(&mut exact, &mut fam, b"O");
            str_field(&mut exact, op);
            str_field(&mut fam, op);
            both(&mut exact, &mut fam, &(args.len() as u64).to_le_bytes());
            for a in args {
                exact.update(a.hash);
            }
            // Operand order inside a commutative node must not leak into the family hash.
            let mut fams: Vec<[u8; 32]> = args.iter().map(|a| a.family).collect();
            if matches!(*op, "+" | "*" | "&&" | "||" | "==" | "!=") {
                fams.sort();
            }
            for f in fams {
                fam.update(f);
            }
        }
        Kind::Neg(x) => {
            both(&mut exact, &mut fam, b"-");
            exact.update(x.hash);
            fam.update(x.family);
        }
        Kind::Not(x) => {
            both(&mut exact, &mut fam, b"!");
            exact.update(x.hash);
            fam.update(x.family);
        }
        Kind::Ternary(c, t, o) => {
            both(&mut exact, &mut fam, b"?");
            for x in [c, t, o] {
                exact.update(x.hash);
                fam.update(x.family);
            }
        }
        Kind::Member(obj, field) => {
            both(&mut exact, &mut fam, b".");
            exact.update(obj.hash);
            fam.update(obj.family);
            str_field(&mut exact, field);
            str_field(&mut fam, field);
        }
    }
    (exact.finalize().into(), fam.finalize().into())
}

fn render(node: &Node, out: &mut String) {
    if out.len() > MAX_TEXT {
        return;
    }
    match &node.kind {
        Kind::Num(n) => out.push_str(n),
        Kind::Str(s) => {
            out.push('"');
            out.push_str(s);
            out.push('"');
        }
        Kind::Free(name) => out.push_str(name),
        Kind::Call { name, args, kwargs } => {
            out.push('(');
            out.push_str(name);
            for a in args {
                out.push(' ');
                render(a, out);
            }
            for (k, v) in kwargs {
                out.push(' ');
                out.push(':');
                out.push_str(k);
                out.push(' ');
                render(v, out);
            }
            out.push(')');
        }
        Kind::Op { op, args } => {
            out.push('(');
            out.push_str(op);
            for a in args {
                out.push(' ');
                render(a, out);
            }
            out.push(')');
        }
        Kind::Neg(x) => {
            out.push_str("(neg ");
            render(x, out);
            out.push(')');
        }
        Kind::Not(x) => {
            out.push_str("(not ");
            render(x, out);
            out.push(')');
        }
        Kind::Ternary(c, t, o) => {
            out.push_str("(if ");
            render(c, out);
            out.push(' ');
            render(t, out);
            out.push(' ');
            render(o, out);
            out.push(')');
        }
        Kind::Member(obj, field) => {
            out.push_str("(. ");
            render(obj, out);
            out.push(' ');
            out.push_str(field);
            out.push(')');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    fn canon(src: &str) -> Canonical {
        let parsed = parse(src);
        canonicalize(&parsed.program).unwrap_or_else(|| panic!("no canonical form for {src}"))
    }

    fn same(a: &str, b: &str) {
        assert_eq!(
            canon(a).hash,
            canon(b).hash,
            "\n{a}\n{b}\n{}\n{}",
            canon(a).text,
            canon(b).text
        );
    }

    fn different(a: &str, b: &str) {
        assert_ne!(canon(a).hash, canon(b).hash, "\n{a}\n{b}");
    }

    #[test]
    fn cosmetic_differences_collapse() {
        same("rank( -returns )", "/* reversion */ rank(-returns)");
        same("a = ts_mean(close, 20); rank(a)", "rank(ts_mean(close, 20.0))");
        same("x = close; unused = volume; rank(x)", "rank(close)");
        same(
            "ts_regression(y, x, 252, rettype=2, lag=1)",
            "ts_regression(y, x, 252, lag = 1, rettype = 2)",
        );
        same("+close", "close");
        same("- -close", "close");
        same("0.5 * x", ".5 * x");
    }

    #[test]
    fn commutative_operators_are_order_free() {
        same("a + b + c", "c + (b + a)");
        same("rank(x) * volume", "volume * rank(x)");
        same("p && q", "q && p");
        same("x > 0", "0 < x");
        same("x >= y", "y <= x");
        same("a == b", "b == a");
    }

    #[test]
    fn meaningful_differences_are_kept() {
        different("a - b", "b - a");
        different("a / b", "b / a");
        different("ts_mean(x, 20)", "ts_mean(x, 21)");
        different("rank(close)", "rank(open)");
        different("a + b", "add(a, b)");
        // A documented default written out says what leaving it out says; another value does not.
        same("ts_rank(x, 20)", "ts_rank(x, 20, constant=0)");
        same("rank(x)", "rank(x, rate=2)");
        same("ts_decay_linear(x, 5)", "ts_decay_linear(x, 5, dense=false)");
        different("ts_rank(x, 20)", "ts_rank(x, 20, constant=1)");
        different("a ? b : c", "a ? c : b");
        different("-x", "x");
    }

    #[test]
    fn family_abstracts_fields_and_windows() {
        let a = canon("rank(ts_delta(close, 5))");
        let b = canon("rank(ts_delta(open, 20))");
        let c = canon("rank(ts_mean(close, 5))");
        assert_eq!(a.family_hash, b.family_hash);
        assert_ne!(a.hash, b.hash);
        assert_ne!(a.family_hash, c.family_hash);
        // Constants are part of the structure, not abstracted.
        assert_ne!(
            canon("if_else(x == 1, nan, x)").family_hash,
            canon("if_else(x == 1, y, x)").family_hash
        );
    }

    #[test]
    fn family_ignores_commutative_order_with_different_fields() {
        assert_eq!(canon("a + rank(b)").family_hash, canon("rank(d) + c").family_hash);
    }

    #[test]
    fn variables_shadow_in_order() {
        same("a = close; a = a + 1; rank(a)", "rank(close + 1)");
    }

    #[test]
    fn shared_variables_do_not_blow_up() {
        let mut src = String::from("a0 = close;\n");
        for i in 1..60 {
            src.push_str(&format!("a{i} = a{} + a{};\n", i - 1, i - 1));
        }
        src.push_str("a59");
        let c = canon(&src);
        assert_eq!(c.hash.len(), 64);
        assert!(c.text.len() <= MAX_TEXT + 4);
    }

    #[test]
    fn invalid_programs_have_no_identity() {
        assert!(canonicalize(&parse("rank(").program).is_none());
        assert!(canonicalize(&parse("a = 1;").program).is_none());
    }
}
