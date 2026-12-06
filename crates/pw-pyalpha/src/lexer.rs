//! Just enough of Python's tokenizer for the checks: names, numbers, strings, operators and the
//! indentation of each logical line. Comments are dropped, strings keep their contents, and lines
//! inside brackets or after a backslash join the logical line they continue.

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Name(String),
    Number(String),
    Str(String),
    Op(String),
}

/// A token with the 1-based line it starts on.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

/// A logical line: its indentation (columns, a tab counting as 8) and its tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub indent: usize,
    pub line: usize,
    pub tokens: Vec<Token>,
}

/// What [`lex`] could not make sense of.
#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub line: usize,
    pub message: String,
}

const OPS3: [&str; 4] = ["**=", "//=", ">>=", "<<="];
const OPS2: [&str; 18] = [
    "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**", "//", "->", ":=", "<<",
    ">>",
];

/// The logical lines of `source`, or where its brackets or strings do not close.
pub fn lex(source: &str) -> Result<Vec<Line>, LexError> {
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    let mut line = 1;
    let mut out: Vec<Line> = Vec::new();
    let mut current: Option<Line> = None;
    let mut depth: Vec<(char, usize)> = Vec::new();
    let mut at_line_start = true;
    let mut continued = false;
    while i < chars.len() {
        let c = chars[i];
        if at_line_start && depth.is_empty() && !continued {
            // Indentation of a new logical line.
            let mut col = 0;
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                col = if chars[i] == '\t' {
                    (col / 8 + 1) * 8
                } else {
                    col + 1
                };
                i += 1;
            }
            at_line_start = false;
            if i >= chars.len() {
                break;
            }
            if chars[i] == '\n' || chars[i] == '#' || chars[i] == '\r' {
                // A blank or comment-only line has no indentation of its own.
                if chars[i] == '#' {
                    while i < chars.len() && chars[i] != '\n' {
                        i += 1;
                    }
                }
                continue;
            }
            if let Some(l) = current.take()
                && !l.tokens.is_empty()
            {
                out.push(l);
            }
            current = Some(Line {
                indent: col,
                line,
                tokens: Vec::new(),
            });
            continue;
        }
        at_line_start = false;
        continued = false;
        let push = |cur: &mut Option<Line>, tok: Tok, line: usize| {
            if let Some(l) = cur.as_mut() {
                l.tokens.push(Token { tok, line });
            }
        };
        match c {
            '\n' => {
                line += 1;
                i += 1;
                at_line_start = true;
            }
            '\r' | ' ' | '\t' | '\x0c' => i += 1,
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '\\' if chars.get(i + 1) == Some(&'\n') => {
                i += 2;
                line += 1;
                at_line_start = true;
                continued = true;
            }
            '"' | '\'' => {
                let start = line;
                let (text, next, lines) = string(&chars, i).ok_or_else(|| LexError {
                    line: start,
                    message: "a string does not close".into(),
                })?;
                line += lines;
                i = next;
                push(&mut current, Tok::Str(text), start);
            }
            c if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) => {
                let s = i;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric()
                        || chars[i] == '.'
                        || chars[i] == '_'
                        || ((chars[i] == '+' || chars[i] == '-')
                            && matches!(chars[i - 1], 'e' | 'E')
                            && !chars[s..i].iter().any(|x| matches!(x, 'x' | 'X'))))
                {
                    i += 1;
                }
                push(&mut current, Tok::Number(chars[s..i].iter().collect()), line);
            }
            c if c.is_alphabetic() || c == '_' => {
                let s = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let name: String = chars[s..i].iter().collect();
                // A string prefix (f"", r'', b"" …) belongs to the string.
                if i < chars.len()
                    && (chars[i] == '"' || chars[i] == '\'')
                    && name.len() <= 2
                    && name.chars().all(|x| "rRbBfFuU".contains(x))
                {
                    continue;
                }
                push(&mut current, Tok::Name(name), line);
            }
            _ => {
                let rest: String = chars[i..chars.len().min(i + 3)].iter().collect();
                let op = OPS3
                    .iter()
                    .find(|o| rest.starts_with(**o))
                    .map(|o| o.to_string())
                    .or_else(|| OPS2.iter().find(|o| rest.starts_with(**o)).map(|o| o.to_string()))
                    .unwrap_or_else(|| c.to_string());
                match c {
                    '(' | '[' | '{' => depth.push((c, line)),
                    ')' | ']' | '}' => {
                        let want = match c {
                            ')' => '(',
                            ']' => '[',
                            _ => '{',
                        };
                        match depth.pop() {
                            Some((open, _)) if open == want => {}
                            _ => {
                                return Err(LexError {
                                    line,
                                    message: format!("`{c}` closes nothing that is open"),
                                });
                            }
                        }
                    }
                    _ => {}
                }
                i += op.chars().count();
                push(&mut current, Tok::Op(op), line);
            }
        }
    }
    if let Some((open, at)) = depth.pop() {
        return Err(LexError {
            line: at,
            message: format!("`{open}` is never closed"),
        });
    }
    if let Some(l) = current.take()
        && !l.tokens.is_empty()
    {
        out.push(l);
    }
    Ok(out)
}

/// A string starting at `i`: its contents, the index after it, and the newlines it spans.
fn string(chars: &[char], i: usize) -> Option<(String, usize, usize)> {
    let q = chars[i];
    let triple = chars.get(i + 1) == Some(&q) && chars.get(i + 2) == Some(&q);
    let mut j = if triple { i + 3 } else { i + 1 };
    let mut text = String::new();
    let mut lines = 0;
    while j < chars.len() {
        let c = chars[j];
        if c == '\\' && j + 1 < chars.len() {
            if chars[j + 1] == '\n' {
                lines += 1;
            }
            text.push(chars[j + 1]);
            j += 2;
            continue;
        }
        if c == '\n' {
            if !triple {
                return None;
            }
            lines += 1;
        }
        if c == q && (!triple || (chars.get(j + 1) == Some(&q) && chars.get(j + 2) == Some(&q))) {
            return Some((text, if triple { j + 3 } else { j + 1 }, lines));
        }
        text.push(c);
        j += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(l: &Line) -> Vec<String> {
        l.tokens
            .iter()
            .map(|t| match &t.tok {
                Tok::Name(s) | Tok::Number(s) | Tok::Op(s) => s.clone(),
                Tok::Str(s) => format!("'{s}'"),
            })
            .collect()
    }

    #[test]
    fn logical_lines_indentation_strings_and_brackets() {
        let src = "from brain.alphas import alpha\n\n@alpha\ndef f(data,\n      store):  # the cell\n    x = data['close'][-1] ** 2\n    s = \"\"\"a\nb\"\"\"\n    return x.astype(np.float32)\n";
        let lines = lex(src).unwrap();
        assert_eq!(lines.len(), 6, "{lines:#?}");
        assert_eq!(lines[0].indent, 0);
        assert_eq!(
            names(&lines[2]),
            ["def", "f", "(", "data", ",", "store", ")", ":"]
        );
        assert_eq!(lines[3].indent, 4);
        assert_eq!(
            names(&lines[3]),
            [
                "x", "=", "data", "[", "'close'", "]", "[", "-", "1", "]", "**", "2"
            ]
        );
        assert_eq!(lines[5].line, 9, "the triple-quoted string spans a line");
        assert!(lex("x = (1, 2").is_err());
        assert!(lex("x = 'open").is_err());
        assert!(lex("x = 1)").is_err());
        assert_eq!(
            names(&lex("y = f'{a}' + 1e-3").unwrap()[0]),
            ["y", "=", "'{a}'", "+", "1e-3"]
        );
    }
}
