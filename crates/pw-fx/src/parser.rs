//! Pratt parser with error recovery.
//!
//! Grammar (informal):
//!
//! ```text
//! program   := (stmt (';' stmt)*)? ';'?
//! stmt      := IDENT '=' expr | expr
//! expr      := ternary
//! ternary   := binary ('?' expr ':' ternary)?
//! binary    := unary (BINOP unary)*            precedence: || < && < == != < relational < + - < * /
//! unary     := ('-' | '+' | '!') unary | postfix
//! postfix   := primary ('(' args? ')' | '.' IDENT)*
//! args      := arg (',' arg)* ','?
//! arg       := IDENT '=' expr | expr
//! primary   := NUMBER | STRING | IDENT | '(' expr ')'
//! ```

use crate::ast::{
    Arg, BinOp, Expr, ExprKind, Ident, PREFIX_BP, Program, Stmt, StmtKind, TERNARY_BP, UnaryOp,
};
use crate::diagnostic::Diagnostic;
use crate::lexer::{Token, TokenKind, lex};
use crate::span::Span;

/// Left and right binding powers of `^` / `**`: above prefix minus (15) and `*` `/`; right-associative.
const POWER_BP: (u8, u8) = (17, 16);

/// Result of parsing: always a tree (possibly with `Error` nodes) plus every problem found.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse(source: &str) -> Parsed {
    let lexed = lex(source);
    let mut parser = Parser {
        tokens: lexed.tokens,
        pos: 0,
        diagnostics: lexed.diagnostics,
    };
    let stmts = parser.program();
    let mut diagnostics = parser.diagnostics;

    match stmts.last().map(|s| &s.kind) {
        None => diagnostics.push(
            Diagnostic::error("FX0002", Span::new(0, source.len()), "the expression is empty")
                .with_help("The last statement is the alpha BRAIN simulates, for example `rank(-returns)`."),
        ),
        Some(StmtKind::Assign { name, .. }) => {
            let span = stmts.last().map_or(Span::default(), |s| s.span);
            diagnostics.push(
                Diagnostic::error(
                    "FX0002",
                    span,
                    format!(
                        "the last statement assigns `{}` but the alpha must be an expression",
                        name.name
                    ),
                )
                .with_help(format!(
                    "End with the expression to simulate, for example `{}`.",
                    name.name
                )),
            );
        }
        _ => {}
    }

    // A program with an earlier bare expression silently discards it on BRAIN.
    for stmt in stmts.iter().take(stmts.len().saturating_sub(1)) {
        if let StmtKind::Expr(_) = stmt.kind {
            diagnostics.push(
                Diagnostic::warning("FX0003", stmt.span, "this expression's value is discarded")
                    .with_help("Only the last statement is simulated. Assign it to a variable or remove it."),
            );
        }
    }

    diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
    Parsed {
        program: Program {
            stmts,
            comments: lexed.comments,
        },
        diagnostics,
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Parser {
    fn peek(&self) -> &TokenKind {
        &self.tokens[self.pos].kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        let i = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[i].kind
    }

    fn span(&self) -> Span {
        self.tokens[self.pos].span
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span
    }

    fn bump(&mut self) -> Token {
        let tok = self.tokens[self.pos].clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        tok
    }

    fn at(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(self.peek()) == std::mem::discriminant(kind)
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, context: &str) -> bool {
        if self.eat(kind) {
            return true;
        }
        let found = self.peek().describe();
        self.diagnostics.push(Diagnostic::error(
            "FX0001",
            self.span(),
            format!("expected `{}` {context}, found {found}", kind.symbol()),
        ));
        false
    }

    fn program(&mut self) -> Vec<Stmt> {
        let mut stmts = Vec::new();
        loop {
            while self.eat(&TokenKind::Semicolon) {}
            if self.at(&TokenKind::Eof) {
                break;
            }
            let stmt = self.statement();
            stmts.push(stmt);
            if self.at(&TokenKind::Eof) {
                break;
            }
            if !self.eat(&TokenKind::Semicolon) {
                let found = self.peek().describe();
                self.diagnostics.push(
                    Diagnostic::error(
                        "FX0001",
                        self.span(),
                        format!("expected `;` between statements, found {found}"),
                    )
                    .with_help("Separate statements with `;`."),
                );
                self.recover_to_statement_end();
            }
        }
        stmts
    }

    fn recover_to_statement_end(&mut self) {
        while !matches!(self.peek(), TokenKind::Semicolon | TokenKind::Eof) {
            self.bump();
        }
    }

    fn statement(&mut self) -> Stmt {
        let start = self.span();
        if let (TokenKind::Ident(name), TokenKind::Assign) = (self.peek().clone(), self.peek_at(1).clone()) {
            let name_tok = self.bump();
            self.bump(); // '='
            let value = self.expr(0);
            let span = start.to(value.span);
            return Stmt {
                kind: StmtKind::Assign {
                    name: Ident {
                        name,
                        span: name_tok.span,
                    },
                    value,
                },
                span,
            };
        }
        let errors_before = self.diagnostics.len();
        let expr = self.expr(0);
        if matches!(expr.kind, ExprKind::Error) && self.diagnostics.len() > errors_before {
            self.recover_to_statement_end();
            return Stmt {
                kind: StmtKind::Error,
                span: start.to(self.prev_span()),
            };
        }
        let span = expr.span;
        Stmt {
            kind: StmtKind::Expr(expr),
            span,
        }
    }

    fn expr(&mut self, min_bp: u8) -> Expr {
        let mut lhs = self.prefix();

        loop {
            if self.at(&TokenKind::Question) {
                if TERNARY_BP < min_bp {
                    break;
                }
                self.bump();
                let then = self.expr(0);
                if !self.expect(&TokenKind::Colon, "in a conditional `a ? b : c`") {
                    let span = lhs.span.to(then.span);
                    lhs = Expr {
                        kind: ExprKind::Ternary {
                            cond: Box::new(lhs),
                            then: Box::new(then),
                            otherwise: Box::new(Expr {
                                kind: ExprKind::Error,
                                span,
                            }),
                        },
                        span,
                    };
                    break;
                }
                // Right-associative: `a ? b : c ? d : e` == `a ? b : (c ? d : e)`.
                let otherwise = self.expr(TERNARY_BP);
                let span = lhs.span.to(otherwise.span);
                lhs = Expr {
                    kind: ExprKind::Ternary {
                        cond: Box::new(lhs),
                        then: Box::new(then),
                        otherwise: Box::new(otherwise),
                    },
                    span,
                };
                continue;
            }

            // `x ^ y` and `x ** y` are power, which BRAIN accepts: binding tighter than `*` and
            // unary minus on its left (`-2 ^ 2` is `-(2 ^ 2)`), right-associative. Parsed into
            // `power(x, y)` so every later stage sees an ordinary call.
            if matches!(self.peek(), TokenKind::Caret) {
                if POWER_BP.0 < min_bp {
                    break;
                }
                let op_span = self.bump().span;
                let rhs = self.expr(POWER_BP.1);
                let span = lhs.span.to(rhs.span);
                lhs = Expr {
                    kind: ExprKind::Call {
                        callee: Ident {
                            name: "power".into(),
                            span: op_span,
                        },
                        args: vec![
                            Arg {
                                name: None,
                                span: lhs.span,
                                value: lhs,
                            },
                            Arg {
                                name: None,
                                span: rhs.span,
                                value: rhs,
                            },
                        ],
                    },
                    span,
                };
                continue;
            }
            let Some(op) = binop(self.peek()) else { break };
            let (l_bp, r_bp) = op.binding_power();
            if l_bp < min_bp {
                break;
            }
            self.bump();
            let rhs = self.expr(r_bp);
            let span = lhs.span.to(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        lhs
    }

    fn prefix(&mut self) -> Expr {
        let op = match self.peek() {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Plus => Some(UnaryOp::Plus),
            TokenKind::Bang => Some(UnaryOp::Not),
            _ => None,
        };
        if let Some(op) = op {
            let start = self.bump().span;
            let operand = self.expr(PREFIX_BP);
            let span = start.to(operand.span);
            return Expr {
                kind: ExprKind::Unary {
                    op,
                    expr: Box::new(operand),
                },
                span,
            };
        }
        let primary = self.primary();
        self.postfix(primary)
    }

    fn postfix(&mut self, mut expr: Expr) -> Expr {
        loop {
            match self.peek() {
                TokenKind::LParen => {
                    let callee = match &expr.kind {
                        ExprKind::Ident(name) => Ident {
                            name: name.clone(),
                            span: expr.span,
                        },
                        _ => {
                            self.diagnostics.push(Diagnostic::error(
                                "FX0001",
                                self.span(),
                                "only a named operator can be called, for example `rank(x)`",
                            ));
                            Ident {
                                name: String::new(),
                                span: expr.span,
                            }
                        }
                    };
                    self.bump();
                    let args = self.args();
                    let close = self.span();
                    if !self.expect(&TokenKind::RParen, "to close the argument list") {
                        // Skip to something sensible without consuming the statement separator.
                        while !matches!(
                            self.peek(),
                            TokenKind::RParen | TokenKind::Semicolon | TokenKind::Eof
                        ) {
                            self.bump();
                        }
                        self.eat(&TokenKind::RParen);
                    }
                    let span = expr.span.to(close);
                    expr = Expr {
                        kind: ExprKind::Call { callee, args },
                        span,
                    };
                }
                TokenKind::Dot => {
                    self.bump();
                    match self.peek().clone() {
                        TokenKind::Ident(name) => {
                            let tok = self.bump();
                            let span = expr.span.to(tok.span);
                            expr = Expr {
                                kind: ExprKind::Member {
                                    object: Box::new(expr),
                                    field: Ident { name, span: tok.span },
                                },
                                span,
                            };
                        }
                        other => {
                            self.diagnostics.push(Diagnostic::error(
                                "FX0001",
                                self.span(),
                                format!("expected a property name after `.`, found {}", other.describe()),
                            ));
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
        expr
    }

    fn args(&mut self) -> Vec<Arg> {
        let mut args = Vec::new();
        if self.at(&TokenKind::RParen) {
            return args;
        }
        loop {
            let start = self.span();
            let name = if let (TokenKind::Ident(n), TokenKind::Assign) =
                (self.peek().clone(), self.peek_at(1).clone())
            {
                let tok = self.bump();
                self.bump();
                Some(Ident {
                    name: n,
                    span: tok.span,
                })
            } else {
                None
            };
            let value = self.expr(0);
            let span = start.to(value.span);
            args.push(Arg { name, value, span });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
            if self.at(&TokenKind::RParen) {
                break; // trailing comma
            }
        }
        args
    }

    fn primary(&mut self) -> Expr {
        let tok = self.peek().clone();
        let span = self.span();
        match tok {
            TokenKind::Number(value, raw) => {
                self.bump();
                Expr {
                    kind: ExprKind::Number { value, raw },
                    span,
                }
            }
            TokenKind::Str(value, quote) => {
                self.bump();
                Expr {
                    kind: ExprKind::Str { value, quote },
                    span,
                }
            }
            TokenKind::Ident(name) => {
                self.bump();
                Expr {
                    kind: ExprKind::Ident(name),
                    span,
                }
            }
            TokenKind::LParen => {
                self.bump();
                let inner = self.expr(0);
                let close = self.span();
                self.expect(&TokenKind::RParen, "to close the parenthesis");
                // Keep the parenthesised span so diagnostics cover the brackets.
                Expr {
                    kind: inner.kind,
                    span: span.to(close),
                }
            }
            other => {
                self.diagnostics.push(Diagnostic::error(
                    "FX0001",
                    span,
                    format!("expected an expression, found {}", other.describe()),
                ));
                // Consume the offending token unless it ends a statement or a list.
                if !matches!(
                    other,
                    TokenKind::Semicolon
                        | TokenKind::Eof
                        | TokenKind::RParen
                        | TokenKind::Comma
                        | TokenKind::Colon
                ) {
                    self.bump();
                }
                Expr {
                    kind: ExprKind::Error,
                    span,
                }
            }
        }
    }
}

fn binop(kind: &TokenKind) -> Option<BinOp> {
    Some(match kind {
        TokenKind::Plus => BinOp::Add,
        TokenKind::Minus => BinOp::Sub,
        TokenKind::Star => BinOp::Mul,
        TokenKind::Slash => BinOp::Div,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::Le => BinOp::Le,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::Ge => BinOp::Ge,
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::NotEq => BinOp::Ne,
        TokenKind::AndAnd => BinOp::And,
        TokenKind::OrOr => BinOp::Or,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::has_errors;

    fn ok(src: &str) -> Program {
        let parsed = parse(src);
        assert!(
            !has_errors(&parsed.diagnostics),
            "{src}: {:#?}",
            parsed.diagnostics
        );
        parsed.program
    }

    #[test]
    fn precedence_and_associativity() {
        let p = ok("a + b * c - d");
        let ExprKind::Binary {
            op: BinOp::Sub, lhs, ..
        } = &p.result().unwrap().kind
        else {
            panic!()
        };
        assert!(matches!(lhs.kind, ExprKind::Binary { op: BinOp::Add, .. }));
    }

    #[test]
    fn unary_minus_binds_tighter_than_multiplication() {
        let p = ok("-x * y");
        assert!(matches!(
            p.result().unwrap().kind,
            ExprKind::Binary { op: BinOp::Mul, .. }
        ));
    }

    #[test]
    fn nested_ternary_is_right_associative() {
        let p = ok("rank(cap) < 0.6 ? rank(cap) > 0.1 ? cap : 0 : 0");
        let ExprKind::Ternary { then, .. } = &p.result().unwrap().kind else {
            panic!()
        };
        assert!(matches!(then.kind, ExprKind::Ternary { .. }));
    }

    #[test]
    fn keyword_arguments_and_members() {
        let p = ok("stats = generate_stats(alpha); ts_ir(stats.returns, 250)");
        assert_eq!(p.stmts.len(), 2);
        let p = ok("ts_regression(ts_sum(x, 252), ts_step(1), 756, rettype = 2)");
        let ExprKind::Call { args, .. } = &p.result().unwrap().kind else {
            panic!()
        };
        assert_eq!(args[3].name.as_ref().unwrap().name, "rettype");
    }

    #[test]
    fn logical_operators_bind_looser_than_comparisons() {
        let p = ok("days_from_last_change(eps)<=5 && ts_delay(est_eps,10) <eps");
        assert!(matches!(
            p.result().unwrap().kind,
            ExprKind::Binary { op: BinOp::And, .. }
        ));
    }

    #[test]
    fn last_statement_must_be_an_expression() {
        let parsed = parse("a = rank(x);");
        assert!(parsed.diagnostics.iter().any(|d| d.code == "FX0002"));
    }

    #[test]
    fn recovers_and_reports_several_errors() {
        let parsed = parse("a = rank(x,; b = ts_mean(y 5); a + b");
        assert!(parsed.diagnostics.iter().filter(|d| d.code == "FX0001").count() >= 2);
        assert_eq!(parsed.program.stmts.len(), 3);
    }

    #[test]
    fn empty_program_is_an_error() {
        assert!(
            parse("  /* nothing */ ")
                .diagnostics
                .iter()
                .any(|d| d.code == "FX0002")
        );
    }

    #[test]
    fn discarded_expression_warns() {
        assert!(
            parse("rank(x); rank(y)")
                .diagnostics
                .iter()
                .any(|d| d.code == "FX0003")
        );
    }
}

#[cfg(test)]
mod power_tests {
    use crate::diagnostic::Severity;
    use crate::printer::format_expr as print_expr;

    fn shape(src: &str) -> String {
        let p = super::parse(src);
        assert!(
            p.diagnostics.iter().all(|d| d.severity != Severity::Error),
            "{src}: {:?}",
            p.diagnostics
        );
        print_expr(p.program.result().unwrap())
    }

    #[test]
    fn caret_and_double_star_are_power() {
        assert_eq!(shape("x ^ 2"), shape("power(x, 2)"));
        assert_eq!(shape("x ** 2"), shape("power(x, 2)"));
        // Tighter than `*` and unary minus; right-associative.
        assert_eq!(shape("a * b ^ 2"), shape("a * power(b, 2)"));
        assert_eq!(shape("-2 ^ 2"), shape("-power(2, 2)"));
        assert_eq!(shape("a ^ b ^ c"), shape("power(a, power(b, c))"));
        assert_eq!(
            shape("rank(close) ^ 0.5 - 1"),
            shape("power(rank(close), 0.5) - 1")
        );
        assert_eq!(shape("x ^ -1"), shape("power(x, -1)"));
    }
}
