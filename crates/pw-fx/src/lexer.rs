//! Tokeniser for Fast Expression source text.
//!
//! The lexer never fails: malformed input becomes `Unknown` tokens or diagnostics so the parser can
//! keep going and report every problem in one pass.

use crate::diagnostic::{Diagnostic, Fix};
use crate::span::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Ident(String),
    /// A numeric literal with its parsed value and the exact source text.
    Number(f64, String),
    /// A string literal (contents only) and the quote character used.
    Str(String, char),
    LParen,
    RParen,
    Comma,
    Semicolon,
    Assign,
    Dot,
    Question,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    NotEq,
    AndAnd,
    OrOr,
    Bang,
    /// `^` or `**`: power, as BRAIN accepts it (parsed into `power(x, y)`).
    Caret,
    /// A character the language does not use.
    Unknown(char),
    Eof,
}

impl TokenKind {
    /// Short human-readable description used in "expected X, found Y" messages.
    pub fn describe(&self) -> String {
        match self {
            TokenKind::Ident(name) => format!("identifier `{name}`"),
            TokenKind::Number(_, raw) => format!("number `{raw}`"),
            TokenKind::Str(..) => "string".to_string(),
            TokenKind::Unknown(c) => format!("character `{c}`"),
            TokenKind::Eof => "end of expression".to_string(),
            other => format!("`{}`", other.symbol()),
        }
    }

    pub fn symbol(&self) -> &'static str {
        match self {
            TokenKind::LParen => "(",
            TokenKind::RParen => ")",
            TokenKind::Comma => ",",
            TokenKind::Semicolon => ";",
            TokenKind::Assign => "=",
            TokenKind::Dot => ".",
            TokenKind::Question => "?",
            TokenKind::Colon => ":",
            TokenKind::Plus => "+",
            TokenKind::Minus => "-",
            TokenKind::Star => "*",
            TokenKind::Slash => "/",
            TokenKind::Lt => "<",
            TokenKind::Le => "<=",
            TokenKind::Gt => ">",
            TokenKind::Ge => ">=",
            TokenKind::EqEq => "==",
            TokenKind::NotEq => "!=",
            TokenKind::AndAnd => "&&",
            TokenKind::Caret => "^",
            TokenKind::OrOr => "||",
            TokenKind::Bang => "!",
            _ => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// A `/* … */` block comment, kept so the formatter can preserve it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub text: String,
    pub span: Span,
}

#[derive(Debug, Default)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(source: &str) -> Lexed {
    let mut out = Lexed::default();
    let bytes = source.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let c = bytes[i];
        let start = i;

        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }

        // Block comment.
        if c == b'/' && bytes.get(i + 1) == Some(&b'*') {
            match source[i + 2..].find("*/") {
                Some(rel) => {
                    let end = i + 2 + rel + 2;
                    out.comments.push(Comment {
                        text: source[i..end].to_string(),
                        span: Span::new(i, end),
                    });
                    i = end;
                }
                None => {
                    out.diagnostics.push(
                        Diagnostic::error("FX0001", Span::new(i, source.len()), "unterminated comment")
                            .with_help("Close the comment with `*/`."),
                    );
                    out.comments.push(Comment {
                        text: source[i..].to_string(),
                        span: Span::new(i, source.len()),
                    });
                    i = bytes.len();
                }
            }
            continue;
        }

        // `//` comments are common muscle memory but not Fast Expression: BRAIN rejects them. Skip the
        // line so one mistake does not cascade into parse errors, and offer the block-comment form.
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = source[i..].find('\n').map_or(source.len(), |rel| i + rel);
            let text = source[i + 2..end].trim().replace("*/", "* /");
            out.diagnostics.push(
                Diagnostic::error(
                    "FX0001",
                    Span::new(i, end),
                    "`//` comments are not supported by BRAIN",
                )
                .with_help("Fast Expression only has block comments: `/* … */`.")
                .with_fix(Fix {
                    title: "Use a block comment".into(),
                    span: Span::new(i, end),
                    replacement: format!("/* {text} */"),
                }),
            );
            out.comments.push(Comment {
                text: source[i..end].to_string(),
                span: Span::new(i, end),
            });
            i = end;
            continue;
        }

        if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            out.tokens.push(Token {
                kind: TokenKind::Ident(source[start..i].to_string()),
                span: Span::new(start, i),
            });
            continue;
        }

        if c.is_ascii_digit() || (c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i = scan_number(bytes, i);
            let raw = &source[start..i];
            let span = Span::new(start, i);
            match raw.parse::<f64>() {
                Ok(v) if v.is_finite() => out.tokens.push(Token {
                    kind: TokenKind::Number(v, raw.to_string()),
                    span,
                }),
                _ => {
                    out.diagnostics.push(Diagnostic::error(
                        "FX0001",
                        span,
                        format!("invalid number `{raw}`"),
                    ));
                    out.tokens.push(Token {
                        kind: TokenKind::Number(0.0, raw.to_string()),
                        span,
                    });
                }
            }
            continue;
        }

        if c == b'"' || c == b'\'' {
            let quote = c;
            i += 1;
            let content_start = i;
            while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == quote {
                let text = source[content_start..i].to_string();
                i += 1;
                out.tokens.push(Token {
                    kind: TokenKind::Str(text, quote as char),
                    span: Span::new(start, i),
                });
            } else {
                let span = Span::new(start, i);
                out.diagnostics
                    .push(Diagnostic::error("FX0001", span, "unterminated string"));
                out.tokens.push(Token {
                    kind: TokenKind::Str(source[content_start..i].to_string(), quote as char),
                    span,
                });
            }
            continue;
        }

        let two = |a: u8, b: u8| c == a && bytes.get(i + 1) == Some(&b);
        let (kind, len) = if two(b'<', b'=') {
            (TokenKind::Le, 2)
        } else if two(b'>', b'=') {
            (TokenKind::Ge, 2)
        } else if two(b'=', b'=') {
            (TokenKind::EqEq, 2)
        } else if two(b'!', b'=') {
            (TokenKind::NotEq, 2)
        } else if two(b'&', b'&') {
            (TokenKind::AndAnd, 2)
        } else if two(b'|', b'|') {
            (TokenKind::OrOr, 2)
        } else if two(b'*', b'*') {
            (TokenKind::Caret, 2)
        } else {
            let k = match c {
                b'(' => TokenKind::LParen,
                b')' => TokenKind::RParen,
                b',' => TokenKind::Comma,
                b';' => TokenKind::Semicolon,
                b'=' => TokenKind::Assign,
                b'.' => TokenKind::Dot,
                b'?' => TokenKind::Question,
                b':' => TokenKind::Colon,
                b'+' => TokenKind::Plus,
                b'-' => TokenKind::Minus,
                b'*' => TokenKind::Star,
                b'/' => TokenKind::Slash,
                b'<' => TokenKind::Lt,
                b'>' => TokenKind::Gt,
                b'!' => TokenKind::Bang,
                b'^' => TokenKind::Caret,
                _ => {
                    // Consume one whole UTF-8 character.
                    let ch = source[i..].chars().next().unwrap_or('\u{fffd}');
                    let len = ch.len_utf8();
                    let span = Span::new(i, i + len);
                    let mut d = Diagnostic::error("FX0001", span, format!("unexpected character `{ch}`"));
                    if ch == '#' {
                        d = d.with_help("Comments use `/* … */`.");
                    }
                    out.diagnostics.push(d);
                    out.tokens.push(Token {
                        kind: TokenKind::Unknown(ch),
                        span,
                    });
                    i += len;
                    continue;
                }
            };
            (k, 1)
        };
        out.tokens.push(Token {
            kind,
            span: Span::new(i, i + len),
        });
        i += len;
    }

    out.tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(source.len(), source.len()),
    });
    out
}

fn scan_number(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' && bytes.get(i + 1).is_none_or(|b| !b.is_ascii_alphabetic()) {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        if j < bytes.len() && bytes[j].is_ascii_digit() {
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        lex(src).tokens.into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn lexes_calls_keywords_and_operators() {
        let k = kinds("ts_regression(x, y, 756, rettype = 2) >= -1.5e-3 && a != b");
        assert_eq!(k[0], TokenKind::Ident("ts_regression".into()));
        assert!(k.contains(&TokenKind::Assign));
        assert!(k.contains(&TokenKind::Ge));
        assert!(k.contains(&TokenKind::AndAnd));
        assert!(k.contains(&TokenKind::NotEq));
        assert!(k.contains(&TokenKind::Number(1.5e-3, "1.5e-3".into())));
        assert_eq!(k.last(), Some(&TokenKind::Eof));
    }

    #[test]
    fn line_comments_are_explained_and_fixable() {
        let lexed = lex("// drift\nrank(close)");
        assert_eq!(lexed.diagnostics.len(), 1);
        let d = &lexed.diagnostics[0];
        assert_eq!(d.code, "FX0001");
        assert_eq!(d.fix.as_ref().unwrap().replacement, "/* drift */");
        assert!(
            lexed
                .tokens
                .iter()
                .any(|t| t.kind == TokenKind::Ident("rank".into()))
        );
        // `a // b` mid-line, and a division stays a division.
        assert_eq!(lex("a / b").diagnostics.len(), 0);
    }

    #[test]
    fn keeps_comments_and_both_quote_styles() {
        let lexed = lex("/* note */ in(tags, 'x') + \"y\"");
        assert_eq!(lexed.comments.len(), 1);
        assert_eq!(lexed.comments[0].text, "/* note */");
        let k: Vec<_> = lexed.tokens.into_iter().map(|t| t.kind).collect();
        assert!(k.contains(&TokenKind::Str("x".into(), '\'')));
        assert!(k.contains(&TokenKind::Str("y".into(), '"')));
    }

    #[test]
    fn lexes_power_operators() {
        // BRAIN accepts `^` and `**` (power); both lex to one token, with no diagnostic.
        for src in ["close ^ 2", "close ** 2"] {
            let lexed = lex(src);
            assert!(lexed.diagnostics.is_empty(), "{src}: {:?}", lexed.diagnostics);
            assert!(lexed.tokens.iter().any(|t| t.kind == TokenKind::Caret), "{src}");
        }
    }

    #[test]
    fn leading_dot_numbers_and_member_access_are_distinct() {
        assert_eq!(kinds(".5")[0], TokenKind::Number(0.5, ".5".into()));
        let k = kinds("stats.returns");
        assert_eq!(k[1], TokenKind::Dot);
    }

    #[test]
    fn unterminated_comment_is_an_error() {
        assert_eq!(lex("rank(x) /* oops").diagnostics.len(), 1);
    }
}
