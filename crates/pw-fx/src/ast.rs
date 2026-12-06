//! Syntax tree for Fast Expression programs.

use crate::lexer::Comment;
use crate::span::Span;

/// A whole program: zero or more assignments followed by the final alpha expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub stmts: Vec<Stmt>,
    pub comments: Vec<Comment>,
}

impl Program {
    /// The final expression statement, which BRAIN evaluates as the alpha.
    pub fn result(&self) -> Option<&Expr> {
        match self.stmts.last().map(|s| &s.kind) {
            Some(StmtKind::Expr(e)) => Some(e),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Assign {
        name: Ident,
        value: Expr,
    },
    Expr(Expr),
    /// A statement that failed to parse; its diagnostics were already reported.
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Number {
        value: f64,
        raw: String,
    },
    Str {
        value: String,
        quote: char,
    },
    Ident(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Call {
        callee: Ident,
        args: Vec<Arg>,
    },
    Member {
        object: Box<Expr>,
        field: Ident,
    },
    /// Placeholder for an expression that failed to parse.
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    /// `Some` for keyword arguments such as `rettype=2`.
    pub name: Option<Ident>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Plus,
    Not,
}

impl UnaryOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Plus => "+",
            UnaryOp::Not => "!",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    /// Left and right binding powers; higher binds tighter. All binary operators are left-associative.
    pub fn binding_power(self) -> (u8, u8) {
        match self {
            BinOp::Or => (3, 4),
            BinOp::And => (5, 6),
            BinOp::Eq | BinOp::Ne => (7, 8),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => (9, 10),
            BinOp::Add | BinOp::Sub => (11, 12),
            BinOp::Mul | BinOp::Div => (13, 14),
        }
    }
}

/// Binding power of prefix operators (`-x`, `!x`).
pub const PREFIX_BP: u8 = 15;
/// Left binding power of the ternary `? :` operator (lowest precedence, right-associative).
pub const TERNARY_BP: u8 = 2;

impl Expr {
    /// Calls `visit` for this node and every descendant, parents before children.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a Expr)) {
        visit(self);
        match &self.kind {
            ExprKind::Unary { expr, .. } => expr.walk(visit),
            ExprKind::Binary { lhs, rhs, .. } => {
                lhs.walk(visit);
                rhs.walk(visit);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                cond.walk(visit);
                then.walk(visit);
                otherwise.walk(visit);
            }
            ExprKind::Call { args, .. } => {
                for arg in args {
                    arg.value.walk(visit);
                }
            }
            ExprKind::Member { object, .. } => object.walk(visit),
            ExprKind::Number { .. } | ExprKind::Str { .. } | ExprKind::Ident(_) | ExprKind::Error => {}
        }
    }

    /// The callee name when this node is a call.
    pub fn call_name(&self) -> Option<&str> {
        match &self.kind {
            ExprKind::Call { callee, .. } => Some(callee.name.as_str()),
            _ => None,
        }
    }

    /// The numeric value when this node is a literal, including a negated literal such as `-1`.
    pub fn as_number(&self) -> Option<f64> {
        match &self.kind {
            ExprKind::Number { value, .. } => Some(*value),
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            } => expr.as_number().map(|v| -v),
            ExprKind::Unary {
                op: UnaryOp::Plus,
                expr,
            } => expr.as_number(),
            _ => None,
        }
    }
}

impl Arg {
    pub fn is_keyword(&self) -> bool {
        self.name.is_some()
    }
}

/// Positional arguments of a call, in order.
pub fn positional(args: &[Arg]) -> impl Iterator<Item = &Expr> {
    args.iter().filter(|a| a.name.is_none()).map(|a| &a.value)
}

/// The value of keyword argument `name`, if present.
pub fn keyword<'a>(args: &'a [Arg], name: &str) -> Option<&'a Expr> {
    args.iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.name == name))
        .map(|a| &a.value)
}
