//! # pw-pyalpha: Python alphas, checked before BRAIN sees them
//!
//! BRAIN runs a Python alpha as one function decorated with `@alpha` that takes `(data, store)`
//! and returns this day's vector, as `float32`, one value per instrument. Its documented failure
//! modes all cost a remote simulation to find: the vector is not float32, a read-only data array is
//! changed, `store.extend` is given a plain Python number, the alpha cell imports something else,
//! back-indexing runs past the warm-up window. [`check`] finds them in the text; [`harness::run`]
//! runs the alpha on synthetic data with your own Python and NumPy.
//!
//! Codes: `PY0001`–`PY0049` are errors (BRAIN would refuse or fail); `PY0050` and up are warnings.

pub mod compose;
pub mod generate;
pub mod harness;
pub mod kit;
pub mod lexer;
pub mod recipes;
pub mod translate;

use lexer::{Line, Tok, Token};
use pw_fx::{Catalog, FieldKind};
use serde::Serialize;

/// The Fast Expression a compiled Python alpha was made from (its `# resolved:` line), if any.
pub fn stated_resolved(code: &str) -> Option<String> {
    code.lines()
        .find_map(|l| l.trim().strip_prefix("# resolved:"))
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
}

/// The lookback a Python alpha's code states: `# lookback: N` (written by the compiler) or
/// `LOOKBACK_DAYS = N` (written by the drafts).
pub fn stated_lookback(code: &str) -> Option<u32> {
    code.lines().find_map(|l| {
        let l = l.trim();
        let rest = l
            .strip_prefix("# lookback:")
            .or_else(|| l.strip_prefix("LOOKBACK_DAYS ="))
            .or_else(|| l.strip_prefix("LOOKBACK_DAYS="))?;
        rest.trim().parse().ok()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyDiagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub message: String,
    /// 1-based.
    pub line: usize,
    /// How to fix it, in a few words.
    pub fix: Option<String>,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyReport {
    pub diagnostics: Vec<PyDiagnostic>,
    /// The `@alpha` function's name.
    pub function: Option<String>,
    /// Data fields the alpha reads (`data.close`, `data["close"]`), in order of first use.
    pub fields: Vec<String>,
    /// Lines in the alpha cell.
    pub lines: usize,
}

impl PyReport {
    /// True when nothing at error severity was found.
    pub fn is_simulatable(&self) -> bool {
        !self.diagnostics.iter().any(|d| d.severity == Severity::Error)
    }
}

/// A name Python can use: letters, digits and underscores, not starting with a digit.
pub fn is_identifier(name: &str) -> bool {
    let mut c = name.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// The days of history an alpha reads, as far as its text says: the deepest `[-N]` or `[-N:]`
/// it indexes, and any `LOOKBACK… = N` it sets. 1 when it says nothing.
pub fn lookback_needed(source: &str) -> u32 {
    let mut most = 1u32;
    let b = source.as_bytes();
    for (i, w) in source.match_indices("[-") {
        let _ = w;
        let digits: String = source[i + 2..].chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<u32>() {
            let next = b.get(i + 2 + digits.len()).copied();
            // `x[-1]` is today: one day; `x[-N:]` is N days; `x[-1 - N]` is read below.
            if matches!(next, Some(b']') | Some(b':')) {
                most = most.max(n);
            }
        }
    }
    for line in source.lines() {
        let t = line.trim();
        if let Some((name, value)) = t.split_once('=')
            && name.trim().to_ascii_uppercase().starts_with("LOOKBACK")
            && let Ok(n) = value.trim().parse::<u32>()
        {
            most = most.max(n);
        }
    }
    most.min(512)
}

/// What a source looks like when it is a Python alpha rather than a Fast Expression: an `@alpha`
/// decorator, a `def`, or an import of `brain.alphas`.
pub fn looks_like_python(source: &str) -> bool {
    source.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("@alpha")
            || t.starts_with("def ")
            || t.starts_with("from brain")
            || t.starts_with("import ")
    })
}

/// Grouping fields every scope has (they are not in the data catalog).
const GROUP_FIELDS: &[&str] = &[
    "market",
    "sector",
    "industry",
    "subindustry",
    "exchange",
    "country",
    "currency",
];

/// NumPy dtypes `store.extend` accepts as scalars (`np.float32(0)` …).
const NUMPY_SCALARS: &[&str] = &[
    "float16", "float32", "float64", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32",
    "uint64", "bool_",
];

/// In-place methods of a NumPy array: called on a data array they fail (it is read-only).
const IN_PLACE: &[&str] = &["fill", "sort", "put", "resize", "itemset", "partition"];

fn name(t: &Token) -> Option<&str> {
    match &t.tok {
        Tok::Name(s) => Some(s),
        _ => None,
    }
}

fn op(t: &Token) -> Option<&str> {
    match &t.tok {
        Tok::Op(s) => Some(s),
        _ => None,
    }
}

fn is_op(t: Option<&Token>, o: &str) -> bool {
    t.and_then(op) == Some(o)
}

fn is_name(t: Option<&Token>, n: &str) -> bool {
    t.and_then(name) == Some(n)
}

/// The index just after the bracket that closes the one at `open`.
fn closing(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match op(t) {
            Some("(" | "[" | "{") => depth += 1,
            Some(")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// Checks a Python alpha against BRAIN's rules. `catalog` says which fields are matrices (Python
/// alphas take matrix fields only); with no field metadata, field kinds are not checked.
pub fn check(source: &str, catalog: &dyn Catalog) -> PyReport {
    let mut d: Vec<PyDiagnostic> = Vec::new();
    let mut add =
        |code: &'static str, severity: Severity, line: usize, message: String, fix: Option<&str>| {
            d.push(PyDiagnostic {
                code,
                severity,
                message,
                line,
                fix: fix.map(str::to_string),
            });
        };
    let lines = match lexer::lex(source) {
        Ok(l) => l,
        Err(e) => {
            add(
                "PY0011",
                Severity::Error,
                e.line,
                format!("This is not valid Python: {}.", e.message),
                None,
            );
            return PyReport {
                diagnostics: d,
                function: None,
                fields: Vec::new(),
                lines: source.lines().count(),
            };
        }
    };

    // Imports: `from brain.alphas import alpha`, and NumPy (`import numpy as np`,
    // `import numpy.typing as npt`), as BRAIN's own Python alphas use them; nothing else.
    let mut imports_alpha = false;
    let numpy = |m: &str| m == "numpy" || m.starts_with("numpy.");
    for l in &lines {
        let t = &l.tokens;
        let first = t.first().and_then(name);
        if first == Some("from") {
            let module: String = t[1..]
                .iter()
                .take_while(|x| !is_name(Some(x), "import"))
                .map(|x| name(x).or_else(|| op(x)).unwrap_or_default())
                .collect();
            if module == "brain.alphas" {
                imports_alpha = true;
                let rest: Vec<&str> = t
                    .iter()
                    .skip_while(|x| !is_name(Some(x), "import"))
                    .skip(1)
                    .filter_map(name)
                    .collect();
                if rest.iter().any(|n| *n != "alpha") {
                    add(
                        "PY0003",
                        Severity::Error,
                        l.line,
                        "Only `alpha` may be imported from brain.alphas.".into(),
                        Some("from brain.alphas import alpha"),
                    );
                }
            } else if !numpy(&module) {
                add(
                    "PY0003",
                    Severity::Error,
                    l.line,
                    format!("`{module}` cannot be imported in an alpha: only brain.alphas and NumPy can."),
                    Some("remove the import; NumPy covers what an alpha needs"),
                );
            }
        } else if first == Some("import") {
            // `import a as x, b as y`: every module named.
            let mut modules: Vec<String> = Vec::new();
            let mut cur = String::new();
            let mut skip = false;
            for x in &t[1..] {
                if is_op(Some(x), ",") {
                    modules.push(std::mem::take(&mut cur));
                    skip = false;
                } else if is_name(Some(x), "as") {
                    skip = true;
                } else if !skip {
                    cur.push_str(name(x).or_else(|| op(x)).unwrap_or_default());
                }
            }
            modules.push(cur);
            for m in modules.into_iter().filter(|m| !m.is_empty() && !numpy(m)) {
                add(
                    "PY0003",
                    Severity::Error,
                    l.line,
                    format!(
                        "`import {m}` is not allowed in an alpha: only brain.alphas and NumPy can be imported."
                    ),
                    Some("remove the import"),
                );
            }
        }
    }

    // Exactly one @alpha function, taking (data, store).
    let mut alphas: Vec<(usize, usize)> = Vec::new(); // (index of the def line, its indentation)
    let mut decorators: Vec<usize> = Vec::new();
    for (k, l) in lines.iter().enumerate() {
        let t = &l.tokens;
        if is_op(t.first(), "@")
            && (is_name(t.get(1), "alpha") || (is_name(t.get(1), "alphas") && is_name(t.get(3), "alpha")))
        {
            // The decorated def is the next line that starts with `def` (other decorators between).
            if let Some((j, dl)) = lines
                .iter()
                .enumerate()
                .skip(k + 1)
                .find(|(_, x)| !is_op(x.tokens.first(), "@"))
            {
                if is_name(dl.tokens.first(), "def") {
                    alphas.push((j, dl.indent));
                    decorators.push(k);
                } else {
                    add(
                        "PY0001",
                        Severity::Error,
                        l.line,
                        "`@alpha` must decorate a function.".into(),
                        None,
                    );
                }
            }
        }
    }
    if alphas.is_empty() {
        add(
            "PY0001",
            Severity::Error,
            1,
            "No function is decorated with `@alpha`: BRAIN runs the one that is.".into(),
            Some("@alpha above `def my_alpha(data, store):`"),
        );
    } else if alphas.len() > 1 {
        add(
            "PY0001",
            Severity::Error,
            lines[alphas[1].0].line,
            format!(
                "{} functions are decorated with `@alpha`; BRAIN runs exactly one.",
                alphas.len()
            ),
            Some("keep one @alpha"),
        );
    }
    if !alphas.is_empty() && !imports_alpha {
        add(
            "PY0012",
            Severity::Error,
            lines[alphas[0].0].line,
            "`alpha` is used but never imported.".into(),
            Some("from brain.alphas import alpha"),
        );
    }
    let Some(&(def_at, def_indent)) = alphas.first() else {
        return PyReport {
            diagnostics: d,
            function: None,
            fields: Vec::new(),
            lines: source.lines().count(),
        };
    };
    let def = &lines[def_at];
    let function = def.tokens.get(1).and_then(name).map(str::to_string);
    let params: Vec<String> = {
        let t = &def.tokens;
        let open = t.iter().position(|x| is_op(Some(x), "("));
        let close = open.map(|o| closing(t, o)).unwrap_or(0);
        let mut out = Vec::new();
        if let Some(o) = open {
            let mut expect = true;
            let mut depth = 0;
            for x in &t[o + 1..close.saturating_sub(1)] {
                match op(x) {
                    Some("(" | "[" | "{") => depth += 1,
                    Some(")" | "]" | "}") => depth -= 1,
                    Some(",") if depth == 0 => expect = true,
                    _ => {
                        if expect
                            && depth == 0
                            && let Some(n) = name(x)
                        {
                            out.push(n.to_string());
                        }
                        expect = false;
                    }
                }
            }
        }
        out
    };
    if params != ["data", "store"] {
        add(
            "PY0002",
            Severity::Error,
            def.line,
            format!(
                "The alpha takes `({})`; BRAIN calls it with `(data, store)`.",
                params.join(", ")
            ),
            Some("def my_alpha(data, store):"),
        );
    }

    // What the decorator declares: @alpha(data=["close", "market"], store=["last"]). BRAIN gives the
    // alpha only the fields it lists (and `universe`).
    let declared = |key: &str| -> Option<Vec<String>> {
        let t = &lines[decorators[0]].tokens;
        let at = t
            .windows(2)
            .position(|w| is_name(Some(&w[0]), key) && is_op(Some(&w[1]), "="))?;
        if !is_op(t.get(at + 2), "[") {
            return None;
        }
        let end = closing(t, at + 2);
        Some(
            t[at + 3..end.saturating_sub(1)]
                .iter()
                .filter_map(|x| match &x.tok {
                    Tok::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
        )
    };
    let declared_data = declared("data");
    let declared_store = declared("store");
    if declared_data.is_none() {
        add(
            "PY0053",
            Severity::Warning,
            lines[decorators[0]].line,
            "The decorator does not list the fields: BRAIN's form is @alpha(data=[\"field\", …], store=[])."
                .into(),
            Some("@alpha(data=[\"close\"], store=[])"),
        );
    }

    // The body: every logical line indented deeper than the def that follows it.
    let body: Vec<&Line> = lines[def_at + 1..]
        .iter()
        .take_while(|l| l.indent > def_indent)
        .collect();
    let all: Vec<&Token> = body.iter().flat_map(|l| l.tokens.iter()).collect();
    let guarded = all
        .windows(3)
        .any(|w| is_name(Some(w[0]), "len") && is_op(Some(w[1]), "("))
        || all
            .windows(2)
            .any(|w| is_op(Some(w[0]), ".") && is_name(Some(w[1]), "shape"));

    let mut fields: Vec<String> = Vec::new();
    let mut seen_unknown: Vec<String> = Vec::new();
    let mut uses_universe = false;
    let mut store_names: Vec<(String, usize)> = Vec::new();
    for l in &body {
        let t = &l.tokens;
        for k in 0..t.len() {
            if !is_name(t.get(k), "data") || is_op(k.checked_sub(1).and_then(|p| t.get(p)), ".") {
                continue;
            }
            // data.<field> or data["field"]
            let (field, after) = if is_op(t.get(k + 1), ".")
                && let Some(n) = t.get(k + 2).and_then(name)
            {
                (n.to_string(), k + 3)
            } else if is_op(t.get(k + 1), "[")
                && let Some(Tok::Str(s)) = t.get(k + 2).map(|x| &x.tok)
                && is_op(t.get(k + 3), "]")
            {
                (s.clone(), k + 4)
            } else {
                continue;
            };
            // `universe` is given to every alpha: today's members, for masking the rest.
            if field == "universe" {
                uses_universe = true;
                continue;
            }
            if !fields.contains(&field) {
                fields.push(field.clone());
            }
            // Writing into a data array: it is read-only.
            let mut j = after;
            let mut indexed = false;
            while is_op(t.get(j), "[") {
                // Back-indexing past the warm-up window: data.x[-2] needs as many rows.
                if is_op(t.get(j + 1), "-")
                    && let Some(Tok::Number(n)) = t.get(j + 2).map(|x| &x.tok)
                    && is_op(t.get(j + 3), "]")
                    && n.parse::<u32>().is_ok_and(|n| n >= 2)
                    && !guarded
                {
                    add(
                        "PY0057",
                        Severity::Warning,
                        l.line,
                        format!(
                            "`data.{field}[-{n}]` needs {n} days of history: the lookback setting must be at least {n}."
                        ),
                        Some("set the lookback to at least N, or guard: if len(data.FIELD) >= N: …"),
                    );
                }
                j = closing(t, j);
                indexed = true;
            }
            let assigns = t.get(j).and_then(op).is_some_and(|o| {
                o == "=" || (o.len() >= 2 && o.ends_with('=') && !matches!(o, "==" | "!=" | "<=" | ">="))
            });
            if assigns && (indexed || t.get(j).and_then(op) != Some("=")) {
                add(
                    "PY0006",
                    Severity::Error,
                    l.line,
                    format!(
                        "`data.{field}` is read-only: changing it fails on BRAIN (\"assignment destination is read-only\")."
                    ),
                    Some("copy first: x = data.FIELD.copy()"),
                );
            }
            if is_op(t.get(j), ".")
                && let Some(m) = t.get(j + 1).and_then(name)
                && IN_PLACE.contains(&m)
                && is_op(t.get(j + 2), "(")
            {
                add(
                    "PY0006",
                    Severity::Error,
                    l.line,
                    format!("`data.{field}.{m}()` changes a read-only array."),
                    Some("use np.sort(…) or a copy"),
                );
            }
            // Python alphas take matrix fields only.
            if catalog.knows_fields() {
                match catalog.field(&field).map(|f| f.kind) {
                    // Group fields (market, sector…) are given as labels BRAIN's examples group by.
                    Some(FieldKind::Matrix) | Some(FieldKind::Unknown) | Some(FieldKind::Group) => {}
                    Some(kind) => add(
                        "PY0009",
                        Severity::Error,
                        l.line,
                        format!(
                            "`{field}` is a {} field; Python alphas take matrix fields only.",
                            format!("{kind:?}").to_lowercase()
                        ),
                        Some("choose a matrix field"),
                    ),
                    None if !seen_unknown.contains(&field) && !GROUP_FIELDS.contains(&field.as_str()) => {
                        seen_unknown.push(field.clone());
                        add(
                            "PY0051",
                            Severity::Warning,
                            l.line,
                            format!("`{field}` is not in this scope's catalog."),
                            None,
                        );
                    }
                    None => {}
                }
            }
        }
        // store.extend(...): every value a NumPy scalar.
        for k in 0..t.len() {
            if !(is_name(t.get(k), "store")
                && is_op(t.get(k + 1), ".")
                && is_name(t.get(k + 2), "extend")
                && is_op(t.get(k + 3), "("))
            {
                continue;
            }
            let end = closing(t, k + 3);
            let args = &t[k + 4..end.saturating_sub(1)];
            let mut parts: Vec<&[Token]> = Vec::new();
            let (mut start, mut depth) = (0, 0);
            for (q, x) in args.iter().enumerate() {
                match op(x) {
                    Some("(" | "[" | "{") => depth += 1,
                    Some(")" | "]" | "}") => depth -= 1,
                    Some(",") if depth == 0 => {
                        parts.push(&args[start..q]);
                        start = q + 1;
                    }
                    _ => {}
                }
            }
            if start < args.len() {
                parts.push(&args[start..]);
            }
            for p in parts {
                // name=value: the value is after the `=`.
                let v = if p.len() > 2 && is_op(p.get(1), "=") {
                    &p[2..]
                } else {
                    p
                };
                let numpy_scalar = is_name(v.first(), "np")
                    && is_op(v.get(1), ".")
                    && v.get(2)
                        .and_then(name)
                        .is_some_and(|n| NUMPY_SCALARS.contains(&n))
                    && is_op(v.get(3), "(");
                if !numpy_scalar {
                    let shown: String = v
                        .iter()
                        .map(|x| match &x.tok {
                            Tok::Name(s) | Tok::Number(s) | Tok::Op(s) => s.clone(),
                            Tok::Str(s) => format!("{s:?}"),
                        })
                        .collect();
                    add(
                        "PY0004",
                        Severity::Error,
                        l.line,
                        format!(
                            "`store.extend` is given `{shown}`: its values must be NumPy scalars, or BRAIN fails when the universe grows."
                        ),
                        Some("np.float32(…), np.int32(…)"),
                    );
                }
            }
        }
    }

    // Every field read is declared in the decorator, and every one declared is read.
    if let Some(listed) = &declared_data {
        for f in fields.iter().filter(|f| !listed.iter().any(|x| x == *f)) {
            let at = body
                .iter()
                .find(|l| {
                    l.tokens.windows(3).any(|w| {
                        is_name(Some(&w[0]), "data") && is_op(Some(&w[1]), ".") && is_name(Some(&w[2]), f)
                    })
                })
                .map_or(def.line, |l| l.line);
            add(
                "PY0013",
                Severity::Error,
                at,
                format!(
                    "`data.{f}` is read but not listed in @alpha(data=[…]): BRAIN gives the alpha only the fields it lists."
                ),
                Some("add it to data=[…]"),
            );
        }
        for f in listed.iter().filter(|f| !fields.contains(f)) {
            add(
                "PY0055",
                Severity::Warning,
                lines[decorators[0]].line,
                format!("`{f}` is listed in data=[…] but never read."),
                None,
            );
        }
    }
    for l in &body {
        let t = &l.tokens;
        for w in t.windows(3) {
            if is_name(Some(&w[0]), "store")
                && is_op(Some(&w[1]), ".")
                && let Some(n) = name(&w[2])
                && n != "extend"
                && !store_names.iter().any(|(x, _)| x == n)
            {
                store_names.push((n.to_string(), l.line));
            }
        }
    }
    if let Some(listed) = &declared_store {
        for (n, at) in store_names.iter().filter(|(n, _)| !listed.iter().any(|x| x == n)) {
            add(
                "PY0056",
                Severity::Warning,
                *at,
                format!("`store.{n}` is used but not listed in @alpha(store=[…])."),
                Some("add it to store=[…]"),
            );
        }
    }
    if !uses_universe && !fields.is_empty() {
        add(
            "PY0054",
            Severity::Warning,
            def.line,
            "Instruments outside today's universe are not masked: BRAIN's examples set them to NaN.".into(),
            Some("a[~data.universe[-1].astype(bool)] = np.nan"),
        );
    }

    // The returned vector must be float32.
    let returns: Vec<&&Line> = body
        .iter()
        .filter(|l| is_name(l.tokens.first(), "return"))
        .collect();
    // A return is float32 when it says so itself (`x.astype(np.float32)`, `dtype=np.float32`), or
    // returns a name last assigned that way.
    let f32 = |toks: &[Token]| {
        toks.iter()
            .any(|x| matches!(&x.tok, Tok::Name(s) | Tok::Str(s) if s == "float32"))
    };
    let mut float_names: Vec<String> = Vec::new();
    for l in &body {
        let t = &l.tokens;
        if let Some(n) = t.first().and_then(name)
            && is_op(t.get(1), "=")
        {
            if f32(&t[2..]) {
                float_names.push(n.to_string());
            } else {
                float_names.retain(|x| x != n);
            }
        }
    }
    if returns.is_empty() {
        add(
            "PY0010",
            Severity::Error,
            def.line,
            "The alpha returns nothing: BRAIN needs this day's vector, one float32 per instrument.".into(),
            Some("return x.astype(np.float32)"),
        );
    }
    // Helpers in the cell whose every return is float32 (`finalize(...)` in compiled alphas).
    let mut float_helpers: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let t = &lines[i].tokens;
        if lines[i].indent == 0
            && is_name(t.first(), "def")
            && let Some(helper) = t.get(1).and_then(name)
        {
            let inner: Vec<&Line> = lines[i + 1..].iter().take_while(|l| l.indent > 0).collect();
            let rets: Vec<&&Line> = inner
                .iter()
                .filter(|l| is_name(l.tokens.first(), "return"))
                .collect();
            if !rets.is_empty() && rets.iter().all(|r| f32(&r.tokens[1..])) {
                float_helpers.push(helper.to_string());
            }
            i += 1 + inner.len();
            continue;
        }
        i += 1;
    }
    for r in returns {
        let value = &r.tokens[1..];
        let named = value.len() == 1
            && value
                .first()
                .and_then(name)
                .is_some_and(|n| float_names.iter().any(|x| x == n));
        let helper = value
            .first()
            .and_then(name)
            .is_some_and(|n| float_helpers.iter().any(|h| h == n))
            && is_op(value.get(1), "(");
        if !f32(value) && !named && !helper {
            add(
                "PY0008",
                Severity::Error,
                r.line,
                "The returned vector is not made float32 (\"Alpha vector is not float32\").".into(),
                Some("return x.astype(np.float32)"),
            );
        }
    }
    if fields.is_empty() {
        add(
            "PY0052",
            Severity::Warning,
            def.line,
            "The alpha reads no data field.".into(),
            None,
        );
    }
    d.sort_by_key(|x| (x.line, x.code));
    PyReport {
        diagnostics: d,
        function,
        fields,
        lines: source.lines().count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_fx::{FieldInfo, MemoryCatalog, NoCatalog};

    /// An alpha in BRAIN's form: NumPy imported, the fields listed in the decorator, helpers at
    /// module level with type hints, the universe masked, a float32 return.
    const GOOD: &str = r#"from brain.alphas import alpha
import numpy as np
import numpy.typing as npt


def cs_rank(values: npt.NDArray[np.float32]) -> npt.NDArray[np.float32]:
    out = np.full_like(values, np.nan, dtype=np.float32)
    valid = ~np.isnan(values)
    n = np.sum(valid)
    if n > 1:
        order = np.argsort(values[valid])
        r = np.empty(n, dtype=np.float32)
        r[order] = np.arange(n, dtype=np.float32) / np.float32(n - 1.0)
        out[valid] = r
    return out.astype(np.float32)


@alpha(data=["close"], store=["last"])
def reversal(data, store) -> npt.NDArray[np.float32]:
    if len(data.close) < 6:
        return np.full(data.close.shape[1], np.nan, dtype=np.float32)
    x = cs_rank(-(data.close[-1] / data.close[-6] - 1))
    store.extend(last=np.float32(0))
    x[~data.universe[-1].astype(bool)] = np.nan
    return x.astype(np.float32)
"#;

    fn codes(src: &str, catalog: &dyn Catalog) -> Vec<&'static str> {
        check(src, catalog).diagnostics.iter().map(|d| d.code).collect()
    }

    #[test]
    fn an_alpha_in_brains_form_passes_cleanly() {
        let r = check(GOOD, &NoCatalog);
        assert!(r.diagnostics.is_empty(), "{:#?}", r.diagnostics);
        assert_eq!(r.function.as_deref(), Some("reversal"));
        assert_eq!(r.fields, ["close"]);
        assert!(looks_like_python(GOOD));
        assert!(!looks_like_python("rank(-returns)"));
        // Grouping by a listed group field, with a ndim switch, as BRAIN's examples do.
        let grouped = GOOD
            .replace(r#"data=["close"]"#, r#"data=["close", "market"]"#)
            .replace(
                "    x = cs_rank(",
                "    g = data.market[-1] if data.market.ndim == 2 else data.market\n    x = g * cs_rank(",
            );
        assert!(
            check(&grouped, &NoCatalog).diagnostics.is_empty(),
            "{:#?}",
            check(&grouped, &NoCatalog).diagnostics
        );
    }

    #[test]
    fn a_return_through_a_helper_is_float32_only_when_the_helper_says_so() {
        let via = |helper_return: &str| {
            GOOD.replace("    return x.astype(np.float32)", "    return fin(x)")
                .replace(
                    "@alpha(",
                    &format!("def fin(x):\n    {helper_return}\n\n\n@alpha("),
                )
        };
        let ok = via("return x.astype(np.float32)");
        assert!(
            !codes(&ok, &NoCatalog).contains(&"PY0008"),
            "{ok}\n{:#?}",
            check(&ok, &NoCatalog).diagnostics
        );
        assert!(codes(&via("return x"), &NoCatalog).contains(&"PY0008"));
    }

    #[test]
    fn every_documented_failure_is_caught() {
        // Not float32.
        assert!(
            codes(
                &GOOD.replace("    return x.astype(np.float32)", "    return x"),
                &NoCatalog
            )
            .contains(&"PY0008")
        );
        let named = GOOD.replace(
            "    return x.astype(np.float32)",
            "    v = x.astype(np.float32)\n    return v",
        );
        assert!(
            check(&named, &NoCatalog).is_simulatable(),
            "a name made float32 may be returned"
        );
        // Read-only data.
        let at = "    store.extend(";
        assert!(
            codes(
                &GOOD.replace(at, &format!("    data.close[0] = 0\n{at}")),
                &NoCatalog
            )
            .contains(&"PY0006")
        );
        assert!(
            codes(
                &GOOD.replace(at, &format!("    data.close += 1\n{at}")),
                &NoCatalog
            )
            .contains(&"PY0006")
        );
        assert!(
            codes(
                &GOOD.replace(at, &format!("    data.close.sort()\n{at}")),
                &NoCatalog
            )
            .contains(&"PY0006")
        );
        assert!(
            !codes(
                &GOOD.replace(at, &format!("    y = data.close.copy()\n    y[0] = 0\n{at}")),
                &NoCatalog
            )
            .contains(&"PY0006"),
            "a copy may change"
        );
        assert!(
            !codes(GOOD, &NoCatalog).contains(&"PY0006"),
            "masking a result with data.universe is no write to data"
        );
        // extend with a plain number.
        assert!(codes(&GOOD.replace("np.float32(0)", "0.0"), &NoCatalog).contains(&"PY0004"));
        assert!(
            codes(&GOOD.replace("np.float32(0)", "np.nan"), &NoCatalog).contains(&"PY0004"),
            "np.nan is a Python float"
        );
        // Imports: NumPy is fine, anything else is not.
        assert!(codes(&format!("import pandas as pd\n{GOOD}"), &NoCatalog).contains(&"PY0003"));
        assert!(codes(&format!("from scipy import stats\n{GOOD}"), &NoCatalog).contains(&"PY0003"));
        assert!(!codes(&format!("from numpy import nan\n{GOOD}"), &NoCatalog).contains(&"PY0003"));
        assert!(codes(&GOOD.replace("from brain.alphas import alpha\n", ""), &NoCatalog).contains(&"PY0012"));
        // Unguarded back-indexing.
        let unguarded = GOOD.replace("    if len(data.close) < 6:\n        return np.full(data.close.shape[1], np.nan, dtype=np.float32)\n", "");
        assert!(
            codes(&unguarded, &NoCatalog).contains(&"PY0057"),
            "{:?}",
            codes(&unguarded, &NoCatalog)
        );
        // Signature, decorator.
        assert!(codes(&GOOD.replace("(data, store) ->", "(data) ->"), &NoCatalog).contains(&"PY0002"));
        assert!(
            codes(
                &GOOD.replace(r#"@alpha(data=["close"], store=["last"])"#, ""),
                &NoCatalog
            )
            .contains(&"PY0001")
        );
        assert!(codes(&format!("{GOOD}\n@alpha(data=[\"close\"], store=[])\ndef other(data, store):\n    return data.close[-1].astype(np.float32)\n"), &NoCatalog).contains(&"PY0001"));
        assert!(codes("def f(data, store:\n    return 1", &NoCatalog).contains(&"PY0011"));
        // What the decorator declares.
        let undeclared = GOOD.replace(r#"data=["close"]"#, r#"data=["open"]"#);
        let c = codes(&undeclared, &NoCatalog);
        assert!(c.contains(&"PY0013") && c.contains(&"PY0055"), "{c:?}");
        assert!(
            codes(
                &GOOD.replace(r#"store=["last"]"#, "store=[]").replace(
                    "    store.extend(last=np.float32(0))",
                    "    store.extend(last=np.float32(0))\n    store.last = x"
                ),
                &NoCatalog
            )
            .contains(&"PY0056")
        );
        assert!(
            codes(
                &GOOD.replace(r#"@alpha(data=["close"], store=["last"])"#, "@alpha"),
                &NoCatalog
            )
            .contains(&"PY0053")
        );
        assert!(
            codes(
                &GOOD.replace("    x[~data.universe[-1].astype(bool)] = np.nan\n", ""),
                &NoCatalog
            )
            .contains(&"PY0054")
        );
    }

    #[test]
    fn matrix_fields_and_groups_but_no_vectors() {
        let mut c = MemoryCatalog::default();
        for (id, kind) in [("close", FieldKind::Matrix), ("news_vec", FieldKind::Vector)] {
            c.add_field(FieldInfo {
                id: id.into(),
                kind,
                dataset: None,
                category: None,
            });
        }
        assert!(check(GOOD, &c).is_simulatable());
        let v = GOOD
            .replace("data.close[-6]", "data.news_vec[-6]")
            .replace(r#"data=["close"]"#, r#"data=["close", "news_vec"]"#);
        assert!(codes(&v, &c).contains(&"PY0009"));
        let u = GOOD
            .replace("data.close[-6]", "data.nothing[-6]")
            .replace(r#"data=["close"]"#, r#"data=["close", "nothing"]"#);
        assert!(codes(&u, &c).contains(&"PY0051"));
    }
}

/// The code as tokens, one logical line per line (comments, blank lines and spacing dropped), so a
/// cosmetic edit is not a new alpha; with `numbers` false every number reads `N` (its family).
/// `None` when it is not valid Python.
pub fn canonical_text(source: &str, numbers: bool) -> Option<String> {
    let lines = lexer::lex(source).ok()?;
    Some(
        lines
            .iter()
            .map(|l| {
                let body: Vec<String> = l
                    .tokens
                    .iter()
                    .map(|t| match &t.tok {
                        Tok::Name(s) | Tok::Op(s) => s.clone(),
                        Tok::Number(s) => {
                            if numbers {
                                s.clone()
                            } else {
                                "N".into()
                            }
                        }
                        Tok::Str(s) => format!("{s:?}"),
                    })
                    .collect();
                format!("{}{}", " ".repeat(l.indent), body.join(" "))
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod canonical_tests {
    #[test]
    fn spacing_and_comments_do_not_change_the_identity() {
        let a = "@alpha\ndef f(data, store):\n    return (data.close[-1]*2).astype(np.float32)\n";
        let b = "@alpha  # mine\ndef f( data,store ):\n\n    return ( data.close[-1] * 2 ).astype( np.float32 )\n";
        assert_eq!(super::canonical_text(a, true), super::canonical_text(b, true));
        let c = a.replace("* 2", "*3").replace("*2", "*3");
        assert_ne!(super::canonical_text(a, true), super::canonical_text(&c, true));
        assert_eq!(
            super::canonical_text(a, false),
            super::canonical_text(&c, false),
            "one family"
        );
    }
}

#[cfg(test)]
mod lookback_tests {
    #[test]
    fn the_history_an_alpha_reads_is_read_from_its_text() {
        assert_eq!(super::lookback_needed("a = data.close[-1]"), 1);
        assert_eq!(
            super::lookback_needed("a = data.close[-21] + data.close[-60:].mean()"),
            60
        );
        assert_eq!(super::lookback_needed("LOOKBACK_DAYS = 120\nx = 1"), 120);
        assert!(
            super::is_identifier("close_1")
                && !super::is_identifier("1close")
                && !super::is_identifier("a b")
        );
    }
}
