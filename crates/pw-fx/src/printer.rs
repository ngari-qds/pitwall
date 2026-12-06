//! Formatter: prints a program in one stable, idempotent layout.
//!
//! Layout rules: one statement per line, `name = value;` for assignments, the final expression without a
//! trailing semicolon, single spaces around binary operators and `?`/`:`, `, ` between arguments,
//! keyword arguments as `name=value`, and parentheses only where precedence needs them. Literals keep
//! their source spelling. Comments are kept: a comment is printed on its own line before the statement
//! it precedes or sits inside; trailing comments go at the end.

use crate::ast::{Arg, BinOp, Expr, ExprKind, PREFIX_BP, Program, StmtKind, TERNARY_BP};
use crate::lexer::Comment;

/// Formats a whole program. Programs with parse errors should not be formatted (callers check first),
/// but if they are, error nodes print as `<error>` so nothing is silently dropped.
pub fn format_program(program: &Program) -> String {
    let mut out = String::new();
    let mut comments = program.comments.iter().peekable();
    let last = program.stmts.len().saturating_sub(1);

    for (i, stmt) in program.stmts.iter().enumerate() {
        while let Some(c) = comments.next_if(|c: &&Comment| c.span.start < stmt.span.end) {
            out.push_str(c.text.trim());
            out.push('\n');
        }
        match &stmt.kind {
            StmtKind::Assign { name, value } => {
                out.push_str(&name.name);
                out.push_str(" = ");
                out.push_str(&format_expr(value));
                out.push(';');
            }
            StmtKind::Expr(e) => {
                out.push_str(&format_expr(e));
                if i != last {
                    out.push(';');
                }
            }
            StmtKind::Error => out.push_str("<error>;"),
        }
        out.push('\n');
    }
    for c in comments {
        out.push_str(c.text.trim());
        out.push('\n');
    }
    out
}

/// Formats a single expression.
pub fn format_expr(expr: &Expr) -> String {
    let mut s = String::new();
    write_expr(&mut s, expr, 0);
    s
}

fn write_expr(out: &mut String, expr: &Expr, min_bp: u8) {
    match &expr.kind {
        ExprKind::Number { raw, .. } => out.push_str(raw),
        ExprKind::Str { value, quote } => {
            out.push(*quote);
            out.push_str(value);
            out.push(*quote);
        }
        ExprKind::Ident(name) => out.push_str(name),
        ExprKind::Unary { op, expr: inner } => {
            let paren = PREFIX_BP < min_bp;
            if paren {
                out.push('(');
            }
            out.push_str(op.symbol());
            // Avoid `--x` reading as one token, and keep `- -1` readable.
            if matches!(inner.kind, ExprKind::Unary { .. }) {
                out.push(' ');
            }
            write_expr(out, inner, PREFIX_BP);
            if paren {
                out.push(')');
            }
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let (l_bp, r_bp) = op.binding_power();
            let paren = l_bp < min_bp;
            if paren {
                out.push('(');
            }
            write_expr(out, lhs, l_bp);
            out.push(' ');
            out.push_str(op.symbol());
            out.push(' ');
            write_expr(out, rhs, r_bp);
            if paren {
                out.push(')');
            }
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            let paren = TERNARY_BP < min_bp;
            if paren {
                out.push('(');
            }
            write_expr(out, cond, TERNARY_BP + 1);
            out.push_str(" ? ");
            write_expr(out, then, 0);
            out.push_str(" : ");
            write_expr(out, otherwise, TERNARY_BP);
            if paren {
                out.push(')');
            }
        }
        ExprKind::Call { callee, args } => {
            out.push_str(&callee.name);
            out.push('(');
            write_args(out, args);
            out.push(')');
        }
        ExprKind::Member { object, field } => {
            write_expr(out, object, u8::MAX);
            out.push('.');
            out.push_str(&field.name);
        }
        ExprKind::Error => out.push_str("<error>"),
    }
}

fn write_args(out: &mut String, args: &[Arg]) {
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if let Some(name) = &arg.name {
            out.push_str(&name.name);
            out.push('=');
        }
        write_expr(out, &arg.value, 0);
    }
}

/// True if `op` is one of the operators whose operands may be reordered without changing meaning.
pub(crate) fn is_commutative(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or | BinOp::Eq | BinOp::Ne
    )
}

#[cfg(test)]
mod tests {
    use crate::parser::parse;

    fn fmt(src: &str) -> String {
        crate::printer::format_program(&parse(src).program)
    }

    #[test]
    fn normalises_spacing_and_keywords() {
        assert_eq!(
            fmt("ts_regression( x,y ,756,rettype = 2 )"),
            "ts_regression(x, y, 756, rettype=2)\n"
        );
        assert_eq!(fmt("a=rank(x);a*-1"), "a = rank(x);\na * -1\n");
    }

    #[test]
    fn keeps_needed_parentheses_only() {
        assert_eq!(fmt("(a + b) * c"), "(a + b) * c\n");
        assert_eq!(fmt("a + (b * c)"), "a + b * c\n");
        assert_eq!(fmt("a - (b - c)"), "a - (b - c)\n");
        assert_eq!(fmt("(a ? b : c) + 1"), "(a ? b : c) + 1\n");
        assert_eq!(fmt("-(a + b)"), "-(a + b)\n");
    }

    #[test]
    fn preserves_comments() {
        let out = fmt("/* idea */ a = rank(x); /* final */ a");
        assert_eq!(out, "/* idea */\na = rank(x);\n/* final */\na\n");
    }

    #[test]
    fn is_idempotent_on_examples() {
        for src in [
            "event=days_from_last_change(eps)<=5 && ts_delay(est_eps,10) <eps ; trade_when(event,rank(eps/est_eps),-1)",
            "rank(cap) < 0.6 ? rank(cap) > 0.1 ? cap : 0 : 0",
            "stats = generate_stats(alpha); innerCorr = self_corr(stats.returns, 500); 1 - reduce_max(innerCorr)",
        ] {
            let once = fmt(src);
            assert_eq!(fmt(&once), once, "not idempotent: {src}");
        }
    }
}
