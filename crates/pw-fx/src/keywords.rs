//! Every keyword parameter written out, as ACE Studio writes them: `ts_decay_linear(x, 20)`
//! becomes `ts_decay_linear(x, 20, dense=false)` and `ts_regression(y, x, 120)` becomes
//! `ts_regression(y, x, 120, lag=0, rettype=0)`. The values are the operator's declared defaults,
//! so the alpha means what it did; what changes is that each call says so, the way BRAIN's own
//! examples do, and a later edit of a keyword has a place to go.
//!
//! A keyword is left out when the call already gives it (by name or by position), when its default
//! is not a value (`none`, `null`), or when BRAIN refused that keyword with that value before.
//! The rest of the text is kept as written: only `, name=value` is inserted before each call's
//! closing parenthesis.
//!
//! It also corrects what can be corrected without changing what the alpha means: an argument BRAIN
//! takes only by name but written by position (`ts_rank(x, 20, 1)`, or a parameter BRAIN said it
//! takes by name) gets its name (`ts_rank(x, 20, constant=1)`). Every way Pitwall drafts an
//! expression goes through here before the compiler checks it, so the correction applies to all
//! of them. What cannot be corrected safely (a missing required value) is left for the compiler
//! to refuse.

use crate::ast::{ExprKind, StmtKind};
use crate::catalog::{Catalog, Signature, ValueKind, builtin_signature};
use crate::parser::parse;

/// The signature a call is written against: the account's catalog first, then the definitions
/// Pitwall ships. `None` when neither knows the operator (nothing is added then).
fn signature(catalog: &dyn Catalog, name: &str) -> Option<Signature> {
    catalog
        .operator(name)
        .and_then(|o| o.signature)
        .or_else(|| builtin_signature(name))
}

/// `source` with every missing keyword parameter written out. `None` when it does not parse
/// (nothing is guessed about broken text); `Some(source)` unchanged when nothing is missing.
pub fn complete_keywords(source: &str, catalog: &dyn Catalog) -> Option<String> {
    let parsed = parse(source);
    if parsed
        .diagnostics
        .iter()
        .any(|d| d.severity == crate::Severity::Error)
    {
        return None;
    }
    // Edits as (start, end, text): an insertion has start == end.
    let mut inserts: Vec<(usize, usize, String)> = Vec::new();
    for stmt in &parsed.program.stmts {
        let (StmtKind::Assign { value, .. } | StmtKind::Expr(value)) = &stmt.kind else {
            continue;
        };
        value.walk(&mut |e| {
            let ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            let Some(sig) = signature(catalog, &callee.name) else {
                return;
            };
            let positional = args.iter().filter(|a| a.name.is_none()).count();
            // Arguments past the ones BRAIN takes by position get their parameter's name.
            let limit = sig.positional_limit();
            if !sig.variadic && positional > limit && positional <= sig.params.len() {
                for (i, a) in args.iter().filter(|a| a.name.is_none()).enumerate().skip(limit) {
                    let p = &sig.params[i];
                    let named_too = args
                        .iter()
                        .any(|b| b.name.as_ref().is_some_and(|n| n.name == p.name));
                    if !named_too && a.span.start < source.len() {
                        inserts.push((a.span.start, a.span.start, format!("{}=", p.name)));
                    }
                }
            }
            // A window placeholder given by name (`ts_backfill(x, lookback=20)`) is written as a
            // plain integer in its place (`ts_backfill(x, 20)`), as BRAIN takes it.
            if let Some(a) = args.get(positional)
                && let Some(n) = &a.name
                && let Some(at) = sig.params.iter().position(|p| p.name == n.name)
                && at == positional
                && sig.params[at].default.as_deref().map(str::trim) == Some("d")
                && args[..positional].iter().all(|b| b.name.is_none())
                && n.span.start < a.value.span.start
                && a.value.span.start <= source.len()
            {
                inserts.push((n.span.start, a.value.span.start, String::new()));
            }
            // Each value written the way the definition writes its default.
            for (i, a) in args.iter().enumerate() {
                let p = match &a.name {
                    Some(n) => sig.param(&n.name),
                    None if !sig.variadic => {
                        let at = args[..i].iter().filter(|b| b.name.is_none()).count();
                        sig.params.get(at)
                    }
                    None => None,
                };
                let Some(p) = p else { continue };
                // A choice BRAIN fixes is written bare, in lower case (`side="Short"` → `side=short`).
                if crate::catalog::fixed_choices(&callee.name, &p.name).is_some() {
                    let given = match &a.value.kind {
                        ExprKind::Ident(x) => Some(x.clone()),
                        ExprKind::Str { value, .. } => Some(value.trim().to_string()),
                        _ => None,
                    };
                    if let Some(g) = given
                        && a.value.span.end <= source.len()
                        && source[a.value.span.start..a.value.span.end] != g.to_ascii_lowercase()
                    {
                        inserts.push((a.value.span.start, a.value.span.end, g.to_ascii_lowercase()));
                    }
                    continue;
                }
                if let Some(text) = written_as(p, &a.value)
                    && a.value.span.end <= source.len()
                {
                    inserts.push((a.value.span.start, a.value.span.end, text));
                }
            }
            let mut add = Vec::new();
            for (i, p) in sig.params.iter().enumerate() {
                // A word choice (`side = long`, `driver = gaussian`) is written out too: BRAIN
                // refuses `one_side(x)` without its side.
                let word =
                    matches!(p.value_kind(), ValueKind::Word | ValueKind::Quoted) && !p.placeholder_default();
                // A placeholder default (`target = "v1 v2 ..vn"`) is required but has no real value
                // to write — it reads as a quoted literal, so guard it here or it would be emitted
                // verbatim and refused by BRAIN.
                if p.placeholder_default() || !(p.literal_default() || word) || p.alternative {
                    continue;
                }
                let Some(default) = p.default.as_deref().map(str::trim) else {
                    continue;
                };
                let given = args
                    .iter()
                    .any(|a| a.name.as_ref().is_some_and(|n| n.name == p.name))
                    || (i < positional && !sig.variadic);
                if given || ["none", "null"].iter().any(|w| default.eq_ignore_ascii_case(w)) {
                    continue;
                }
                // Written the way BRAIN takes it in this account (a word quoted once BRAIN read
                // it as a variable), else in the other form when BRAIN refused that one; left out
                // only when BRAIN refused every form.
                let refused = |text: &str| {
                    catalog
                        .refusal(&callee.name, &p.name)
                        .is_some_and(|r| r.values.is_empty() || r.values.iter().any(|v| v.trim() == text))
                };
                // A choice BRAIN fixes: its default, bare, whatever was learned.
                let fixed = crate::catalog::fixed_choices(&callee.name, &p.name)
                    .map(|_| default.trim_matches(|c| c == '"' || c == '\'').to_string());
                let Some(text) =
                    fixed.or_else(|| default_forms(p, default).into_iter().find(|t| !refused(t)))
                else {
                    continue;
                };
                add.push(format!("{}={text}", p.name));
            }
            if add.is_empty() || e.span.end == 0 || e.span.end > source.len() {
                return;
            }
            // The call's text ends at its closing parenthesis.
            let close = e.span.end - 1;
            if source.as_bytes().get(close) != Some(&b')') {
                return;
            }
            let sep = if args.is_empty() { "" } else { ", " };
            inserts.push((close, close, format!("{sep}{}", add.join(", "))));
        });
    }
    if inserts.is_empty() {
        return Some(source.to_string());
    }
    // From the end, so earlier positions stay valid; at one position a value is rewritten before
    // its name goes in front of it.
    inserts.sort_by_key(|b| std::cmp::Reverse((b.0, b.1)));
    let mut out = source.to_string();
    for (start, end, text) in inserts {
        out.replace_range(start..end, &text);
    }
    Some(out)
}

/// The ways a parameter's default may be written, the one BRAIN takes in this account first: a
/// word bare or quoted (as BRAIN last asked, else as the definition writes it), then the other
/// form; a boolean in lower case; anything else as written.
fn default_forms(p: &crate::catalog::Param, default: &str) -> Vec<String> {
    let bare = default.trim_matches(|c| c == '"' || c == '\'');
    let is_word = !bare.is_empty()
        && bare
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !is_constant_word(bare);
    match p.value_kind() {
        ValueKind::Boolean => vec![default.to_ascii_lowercase()],
        ValueKind::Quoted if is_word => vec![format!("\"{bare}\""), bare.to_string()],
        ValueKind::Word if is_word => vec![bare.to_string(), format!("\"{bare}\"")],
        _ => vec![default.to_string()],
    }
}

/// The value as the parameter's definition writes such values, when it is written otherwise:
/// `False` → `false`; `"short"` → `short` for a bare-word choice (`side = long`); `gaussian` →
/// `"gaussian"` for a quoted one (`driver="gaussian"`). `None` leaves it as it is.
fn written_as(p: &crate::catalog::Param, value: &crate::ast::Expr) -> Option<String> {
    let word = |s: &str| {
        let mut c = s.chars();
        c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    match (p.value_kind(), &value.kind) {
        (ValueKind::Boolean, ExprKind::Ident(x))
            if (x.eq_ignore_ascii_case("true") || x.eq_ignore_ascii_case("false"))
                && x.chars().any(|c| c.is_ascii_uppercase()) =>
        {
            Some(x.to_ascii_lowercase())
        }
        (ValueKind::Word, ExprKind::Str { value: v, .. }) if word(v.trim()) => Some(v.trim().to_string()),
        (ValueKind::Quoted, ExprKind::Ident(x)) if word(x) && !is_constant_word(x) => {
            // The definition's own quote mark when its default is quoted; else a double quote.
            let quote = p
                .default
                .as_deref()
                .map(str::trim)
                .and_then(|d| d.chars().next())
                .filter(|c| *c == '"' || *c == '\'')
                .unwrap_or('"');
            Some(format!("{quote}{x}{quote}"))
        }
        _ => None,
    }
}

/// `nan`, `inf`, `true`, `false` in any letter case: values, never data fields or choices.
pub(crate) fn is_constant_word(x: &str) -> bool {
    ["nan", "inf", "true", "false"]
        .iter()
        .any(|w| x.eq_ignore_ascii_case(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{FieldInfo, FieldKind, MemoryCatalog, NoCatalog, OperatorInfo, Refusal};

    #[test]
    fn keyword_parameters_are_written_with_their_defaults() {
        let c = NoCatalog;
        assert_eq!(
            complete_keywords("rank(ts_decay_linear(close, 20))", &c).unwrap(),
            "rank(ts_decay_linear(close, 20, dense=false), rate=2)"
        );
        assert_eq!(
            complete_keywords("ts_rank(ts_regression(returns, ts_mean(close, 5), 120), 21)", &c).unwrap(),
            "ts_rank(ts_regression(returns, ts_mean(close, 5), 120, lag=0, rettype=0), 21, constant=0)"
        );
        // Given by name, or by position: kept as written.
        assert_eq!(
            complete_keywords("ts_decay_linear(close, 20, dense=true)", &c).unwrap(),
            "ts_decay_linear(close, 20, dense=true)"
        );
        // Text around the calls is kept; broken text is not touched.
        assert_eq!(
            complete_keywords("a = hump(rank(x));\na * 2", &c).unwrap(),
            "a = hump(rank(x, rate=2), hump=0.01);\na * 2"
        );
        assert!(complete_keywords("rank(", &c).is_none());
        // Operators without keyword parameters, and unknown ones, are left alone.
        assert_eq!(complete_keywords("abs(-returns)", &c).unwrap(), "abs(-returns)");
        assert_eq!(complete_keywords("mystery_op(x)", &c).unwrap(), "mystery_op(x)");
    }

    /// `replace`'s `target`/`dest` defaults are BRAIN list placeholders (`"v1 v2 ..vn"`,
    /// `"d1,d2,..dn"`), not real values: they are required, and never written out — writing
    /// them verbatim made BRAIN refuse the call ("should be floating point numbers separated
    /// by one of ' '").
    #[test]
    fn list_placeholder_keywords_are_required_and_never_written() {
        let mut c = MemoryCatalog::default();
        c.add_operator_definition(
            "replace(x, target=\"v1 v2 ..vn\", dest=\"d1,d2,..dn\")",
            &[],
            Some("Arithmetic"),
        );
        // Nothing is invented for the placeholder keywords.
        assert_eq!(complete_keywords("replace(close)", &c).unwrap(), "replace(close)");
        // A call that gives real values is left exactly as written.
        assert_eq!(
            complete_keywords("replace(close, target=\"0\", dest=\"nan\")", &c).unwrap(),
            "replace(close, target=\"0\", dest=\"nan\")"
        );
        let op = c.operator("replace").unwrap();
        let sig = op.signature.as_ref().unwrap();
        assert!(sig.param("target").unwrap().placeholder_default());
        assert!(sig.param("target").unwrap().required());
        assert!(sig.param("dest").unwrap().required());
    }

    /// Values are written as the account's definition writes them: a bare word for a choice
    /// (`side = long`), quotes where the default is quoted, lowercase booleans; and the checker
    /// takes them as values, never as data fields.
    #[test]
    fn values_are_written_the_way_the_definition_writes_them() {
        let mut c = MemoryCatalog::default();
        for (d, cat) in [
            ("one_side(x , side = long )", "Transformational"),
            ("quantile(x, driver = gaussian, sigma = 1.0)", "Cross Sectional"),
            ("ts_quantile(x,d, driver=\"gaussian\" )", "Time Series"),
            (
                "group_normalize(x, group, constantCheck=False, tolerance=0.01, scale=1)",
                "Group",
            ),
            ("vec_filter(vec, value=nan)", "Vector"),
            ("vec_avg(x)", "Vector"),
        ] {
            c.add_operator_definition(d, &[], Some(cat));
        }
        for (id, kind) in [
            ("close", FieldKind::Matrix),
            ("industry", FieldKind::Group),
            ("evs", FieldKind::Vector),
        ] {
            c.add_field(FieldInfo {
                id: id.into(),
                kind,
                dataset: Some("d".into()),
                category: Some("c".into()),
            });
        }
        let cases = [
            ("one_side(close, side=short)", "one_side(close, side=short)"),
            ("one_side(close, side=\"short\")", "one_side(close, side=short)"),
            ("one_side(close, short)", "one_side(close, side=short)"),
            (
                "quantile(close, driver=cauchy)",
                "quantile(close, driver=cauchy, sigma=1.0)",
            ),
            (
                "ts_quantile(close, 20, driver=uniform)",
                "ts_quantile(close, 20, driver=\"uniform\")",
            ),
            (
                "group_normalize(close, industry)",
                "group_normalize(close, industry, constantCheck=false, tolerance=0.01, scale=1)",
            ),
            (
                "group_normalize(close, industry, constantCheck=True)",
                "group_normalize(close, industry, constantCheck=true, tolerance=0.01, scale=1)",
            ),
            ("vec_avg(vec_filter(evs))", "vec_avg(vec_filter(evs, value=nan))"),
        ];
        for (given, sent) in cases {
            let done = complete_keywords(given, &c).unwrap();
            assert_eq!(done, sent);
            let report = crate::check(&done, &c, &crate::CheckOptions::default());
            assert!(report.is_simulatable(), "{done}: {:?}", report.diagnostics);
            // As typed, before completion, it is not refused either, except a choice given by
            // position, which is told to name it (and completion does).
            let typed = crate::check(given, &c, &crate::CheckOptions::default());
            if given == "one_side(close, short)" {
                assert!(
                    typed
                        .diagnostics
                        .iter()
                        .any(|d| d.code == "FX0012" && d.message.contains("side=short"))
                );
            } else {
                assert!(typed.is_simulatable(), "{given}: {:?}", typed.diagnostics);
            }
        }
        // A field or a number is not a choice.
        for wrong in ["one_side(close, side=close)", "one_side(close, side=1)"] {
            let report = crate::check(wrong, &c, &crate::CheckOptions::default());
            assert!(
                report.diagnostics.iter().any(|d| d.code == "FX0016"),
                "{wrong}: {:?}",
                report.diagnostics
            );
        }
        // A word nobody defined is still an unknown field outside a choice.
        let report = crate::check("rank(short)", &c, &crate::CheckOptions::default());
        assert!(report.diagnostics.iter().any(|d| d.code == "FX0006"));
    }

    /// `ts_backfill`'s lookback is a plain integer by position, never `lookback=`.
    #[test]
    fn a_lookback_is_an_integer_in_its_place() {
        let mut m = MemoryCatalog::default();
        m.add_operator_definition("ts_backfill(x,lookback = d, k=1)", &[], Some("Time Series"));
        assert_eq!(
            complete_keywords("ts_backfill(close, lookback=20)", &m).unwrap(),
            "ts_backfill(close, 20, k=1)"
        );
        assert_eq!(
            complete_keywords("ts_backfill(close, 20)", &m).unwrap(),
            "ts_backfill(close, 20, k=1)"
        );
        assert_eq!(
            complete_keywords("rank(ts_backfill(close, lookback = 63, k=2))", &m).unwrap(),
            "rank(ts_backfill(close, 63, k=2), rate=2)"
        );
        let report = crate::check("ts_backfill(close, 20, k=1)", &m, &crate::CheckOptions::default());
        assert!(report.is_simulatable(), "{:?}", report.diagnostics);
    }

    #[test]
    fn arguments_brain_takes_by_name_are_given_their_name() {
        let c = NoCatalog;
        assert_eq!(
            complete_keywords("ts_rank(close, 20, 1)", &c).unwrap(),
            "ts_rank(close, 20, constant=1)"
        );
        assert_eq!(
            complete_keywords("rank(ts_decay_linear(close, 10, true), 2)", &c).unwrap(),
            "rank(ts_decay_linear(close, 10, dense=true), rate=2)"
        );
        // What BRAIN said it takes by name, for this account.
        let mut m = MemoryCatalog::default();
        m.add_operator_definition("kth_element(x, d, k)", &[], Some("Time Series"));
        assert_eq!(
            complete_keywords("kth_element(close, 20, 3)", &m).unwrap(),
            "kth_element(close, 20, 3)"
        );
        m.operators
            .get_mut("kth_element")
            .unwrap()
            .signature
            .as_mut()
            .unwrap()
            .learn("k", true);
        assert_eq!(
            complete_keywords("kth_element(close, 20, 3)", &m).unwrap(),
            "kth_element(close, 20, k=3)"
        );
        let report = crate::check("kth_element(close, 20, k=3)", &m, &crate::CheckOptions::default());
        assert!(report.is_simulatable(), "{:?}", report.diagnostics);
    }

    #[test]
    fn the_accounts_signatures_and_brains_refusals_decide() {
        let mut c = MemoryCatalog::default();
        c.operators.insert(
            "ts_quantile".into(),
            OperatorInfo {
                name: "ts_quantile".into(),
                scopes: Vec::new(),
                category: Some("Time Series".into()),
                signature: Signature::parse("ts_quantile(x, d, driver = \"gaussian\")"),
            },
        );
        assert_eq!(
            complete_keywords("ts_quantile(close, 20)", &c).unwrap(),
            "ts_quantile(close, 20, driver=\"gaussian\")"
        );
        c.refusals.insert(
            "ts_decay_linear.dense".into(),
            Refusal {
                message: "unknown parameter".into(),
                values: Vec::new(),
            },
        );
        assert_eq!(
            complete_keywords("ts_decay_linear(close, 20)", &c).unwrap(),
            "ts_decay_linear(close, 20)",
            "a keyword BRAIN refused is not written"
        );
    }
}
