//! Learning from BRAIN's refusals: when a simulation fails and BRAIN's message names a keyword
//! argument the expression used, that keyword with that value is remembered, and the compiler
//! refuses it from then on (FX0017) instead of spending another simulation on it. When the message
//! says a parameter is required (`Parameter "nth" is required for reducer_choose`) or must be given
//! by name, that is remembered for the operator in the expression it was about, and the compiler
//! asks for it from then on (FX0011, FX0012). Nothing is assumed about any operator: each account
//! learns from its own simulations.

use pw_fx::ast::{ExprKind, StmtKind};
use pw_store::Store;

/// Every `operator(…, keyword=value)` in an expression, the value as written. A choice BRAIN
/// fixes (`one_side`'s `side`) is left out: nothing is learned about it from a message.
pub fn keyword_uses(expression: &str) -> Vec<(String, String, String)> {
    keyword_uses_all(expression)
        .into_iter()
        .filter(|(op, kw, _)| pw_fx::catalog::fixed_choices(op, kw).is_none())
        .collect()
}

fn keyword_uses_all(expression: &str) -> Vec<(String, String, String)> {
    let parsed = pw_fx::parse(expression);
    let mut out = Vec::new();
    for stmt in &parsed.program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |e| {
            if let ExprKind::Call { callee, args } = &e.kind {
                for a in args {
                    if let Some(kw) = &a.name {
                        out.push((
                            callee.name.clone(),
                            kw.name.clone(),
                            pw_fx::printer::format_expr(&a.value),
                        ));
                    }
                }
            }
        });
    }
    out
}

/// Whether `word` appears in `text` as a word of its own (any case).
fn names(text: &str, word: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let word = word.to_ascii_lowercase();
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(&word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// What a refusal said about a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamNote {
    pub param: String,
    /// The operator the message names, as it names it (BRAIN may use an internal name:
    /// `reducer_choose` for `vec_choose`).
    pub operator: Option<String>,
    /// The parameter must be given by name (not by position).
    pub by_name: bool,
}

/// Words in quotes (`"nth"`, `'nth'`, `` `nth` ``, “nth”) that are identifiers.
fn quoted(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let close = match c {
            '"' | '\'' | '`' => Some(c),
            '\u{201c}' => Some('\u{201d}'),
            '\u{2018}' => Some('\u{2019}'),
            _ => None,
        };
        if let Some(close) = close
            && let Some(len) = chars[i + 1..].iter().position(|&x| x == close)
        {
            let word: String = chars[i + 1..i + 1 + len].iter().collect();
            if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.push(word);
            }
            i += len + 2;
            continue;
        }
        i += 1;
    }
    out
}

/// The identifier right after `word ` in `text` (`for reducer_choose` → `reducer_choose`).
fn after_word(text: &str, word: &str) -> Option<String> {
    // A space in front, so a message may start with the word ("Keyword side required").
    let padded = format!(" {text}");
    let lower = padded.to_ascii_lowercase();
    let at = lower.find(&format!(" {word} "))? + word.len() + 2;
    let rest = padded[at..].trim_start_matches(['"', '\'', '`', '\u{201c}']);
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Reads BRAIN's message for a rule about a parameter: that it is required, or that it must be
/// given by name. `None` when the message is about something else.
pub fn parameter_note(message: &str) -> Option<ParamNote> {
    let lower = message.to_ascii_lowercase();
    let required = lower.contains("is required")
        || lower.contains("are required")
        || lower.contains("missing required")
        || lower.contains("required parameter")
        || lower.contains("required argument")
        // "keyword side required", "side required".
        || lower.trim_end_matches(['.', '!']).ends_with(" required");
    let by_name = lower.contains("keyword")
        && (lower.contains("must")
            || lower.contains("only")
            || lower.contains("should")
            || lower.contains("positional"));
    if !required && !by_name {
        return None;
    }
    let words = quoted(message);
    let param = words
        .first()
        .cloned()
        .or_else(|| after_word(message, "parameter"))
        .or_else(|| after_word(message, "keyword"))
        .or_else(|| after_word(message, "argument"))?;
    let operator = after_word(message, "for")
        .or_else(|| after_word(message, "of"))
        .or_else(|| after_word(message, "in"))
        .or_else(|| words.get(1).cloned())
        .filter(|o| o != &param);
    Some(ParamNote {
        param,
        operator,
        by_name,
    })
}

/// Every operator called in an expression.
fn calls(expression: &str) -> Vec<String> {
    let parsed = pw_fx::parse(expression);
    let mut out: Vec<String> = Vec::new();
    for stmt in &parsed.program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |e| {
            if let ExprKind::Call { callee, .. } = &e.kind
                && !out.contains(&callee.name)
            {
                out.push(callee.name.clone());
            }
        });
    }
    out
}

/// The operators in the expression a note is about. BRAIN's message may call an operator by an
/// internal name (`reducer_choose` for `vec_choose`), so the expression's operators that have the
/// parameter, or share the name's last word, are the ones meant.
fn about(store: &Store, expression: &str, note: &ParamNote) -> pw_store::Result<Vec<String>> {
    let used = calls(expression);
    if let Some(op) = &note.operator
        && used.contains(op)
    {
        return Ok(vec![op.clone()]);
    }
    let definitions: std::collections::HashMap<String, Option<pw_fx::Signature>> = store
        .operators(true)?
        .into_iter()
        .filter(|o| used.contains(&o.name))
        .map(|o| {
            (
                o.name.clone(),
                o.definition.as_deref().and_then(pw_fx::Signature::parse),
            )
        })
        .collect();
    let has_param = |op: &str| {
        definitions
            .get(op)
            .and_then(Option::as_ref)
            .is_some_and(|s| s.param(&note.param).is_some())
    };
    let last_word = |op: &str| op.rsplit('_').next().unwrap_or(op).to_ascii_lowercase();
    let same_word = |op: &str| {
        note.operator
            .as_deref()
            .is_some_and(|o| last_word(o) == last_word(op))
    };
    let found =
        |keep: &dyn Fn(&str) -> bool| -> Vec<String> { used.iter().filter(|o| keep(o)).cloned().collect() };
    let mut out = found(&|op| has_param(op) && same_word(op));
    if out.is_empty() {
        out = found(&same_word);
    }
    if out.is_empty() {
        out = found(&has_param);
    }
    Ok(out)
}

/// Remembers what BRAIN's refusal says: a parameter rule, or the keywords it names. Returns how
/// many things were new.
pub fn learn(store: &Store, expression: &str, message: &str) -> pw_store::Result<usize> {
    let mut learned = 0;
    // A field BRAIN treats as another type than the listing said: treated so from now on.
    if let Some((field, kind)) = kind_note(expression, message) {
        return learn_kind(store, &field, kind, message);
    }
    // An operator this account cannot use: never used here again (until you turn it on).
    if let Some(op) = refused_operator(expression, message) {
        return Ok(usize::from(store.deny_operator(&op, message)?));
    }
    // A bare keyword value BRAIN read as a variable (`side = long`): written quoted from now on.
    if let Some(word) = unknown_variable(message) {
        for (op, kw, value) in keyword_uses(expression) {
            if value == word && store.record_fx_quoting(&op, &kw, true, message)? {
                learned += 1;
            }
        }
        if learned > 0 {
            return Ok(learned);
        }
    }
    if let Some(note) = parameter_note(message) {
        // "Required" for a keyword the expression did give: BRAIN did not take it in that form
        // (`side=long` read as something else, or `side="long"` not read at all). That value in
        // that form is refused, and the other form is written from now on.
        let word = |v: &str| {
            let bare = v.trim_matches(|c| c == '"' || c == '\'');
            bare.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !["true", "false", "nan", "inf"]
                    .iter()
                    .any(|w| bare.eq_ignore_ascii_case(w))
        };
        let given: Vec<(String, String, String)> = keyword_uses(expression)
            .into_iter()
            .filter(|(_, kw, v)| *kw == note.param && word(v))
            .collect();
        if !note.by_name && !given.is_empty() {
            for (op, kw, value) in given {
                let quoted = value.starts_with('"') || value.starts_with('\'');
                if store.record_fx_refusal(&op, &kw, &value, message)? {
                    learned += 1;
                }
                if store.record_fx_quoting(&op, &kw, !quoted, message)? {
                    learned += 1;
                }
            }
            return Ok(learned);
        }
        // A message about a missing or positional parameter is not a refusal of any value.
        for op in about(store, expression, &note)? {
            if store.record_fx_param(&op, &note.param, note.by_name, message)? {
                learned += 1;
            }
        }
        return Ok(learned);
    }
    for (op, kw, value) in keyword_uses(expression) {
        // One-letter names (`k`, `d`) are named too often by accident to learn from.
        if kw.len() < 2 || !names(message, &kw) {
            continue;
        }
        if store.record_fx_refusal(&op, &kw, &value, message)? {
            learned += 1;
        }
        // A quoted word refused for this keyword: the bare word is tried from now on (once; a
        // later refusal of the bare word is a refused value).
        let bare = value.trim_matches(|c| c == '"' || c == '\'');
        if bare.len() + 2 == value.len()
            && !bare.is_empty()
            && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && store.record_fx_quoting(&op, &kw, false, message)?
        {
            learned += 1;
        }
    }
    Ok(learned)
}

/// Every call in an expression with the bare field names among its arguments: `(operator,
/// fields)`.
fn calls_on_fields(expression: &str) -> Vec<(String, Vec<String>)> {
    let parsed = pw_fx::parse(expression);
    let mut out = Vec::new();
    for stmt in &parsed.program.stmts {
        let value = match &stmt.kind {
            StmtKind::Assign { value, .. } | StmtKind::Expr(value) => value,
            StmtKind::Error => continue,
        };
        value.walk(&mut |e| {
            if let ExprKind::Call { callee, args } = &e.kind {
                let fields: Vec<String> = args
                    .iter()
                    .filter(|a| a.name.is_none())
                    .filter_map(|a| match &a.value.kind {
                        ExprKind::Ident(n) => Some(n.clone()),
                        _ => None,
                    })
                    .collect();
                if !fields.is_empty() {
                    out.push((callee.name.clone(), fields));
                }
            }
        });
    }
    out
}

/// What a refusal says about a field's type, when it says something: `(field, MATRIX)` when a
/// vector operator was refused a field it was given as it is (BRAIN reads the field as a matrix,
/// whatever the listing said), `(field, VECTOR)` when another operator was refused a field as
/// event (vector) data. Only when the message names the operator or the field.
pub fn kind_note(expression: &str, message: &str) -> Option<(String, &'static str)> {
    let lower = message.to_ascii_lowercase();
    let about_kind = ["vector", "event", "matrix"].iter().any(|w| lower.contains(w));
    let refusal = [
        "incompatible",
        "not support",
        "unsupported",
        "expect",
        "require",
        "must be",
        "cannot",
        "invalid",
        "unit",
    ]
    .iter()
    .any(|w| lower.contains(w));
    if !about_kind || !refusal {
        return None;
    }
    for (op, fields) in calls_on_fields(expression) {
        let named = |f: &str| names(message, &op) || names(message, f);
        let vector_op = op.starts_with("vec_");
        for f in fields {
            if !named(&f) {
                continue;
            }
            if vector_op && (lower.contains("matrix") || !lower.contains("event")) {
                return Some((f, "MATRIX"));
            }
            if !vector_op
                && (lower.contains("event") || lower.contains("vector"))
                && !lower.contains("matrix")
            {
                return Some((f, "VECTOR"));
            }
        }
    }
    None
}

/// Treats a field as `kind` from now on (a learned correction, which never replaces yours), and,
/// once two fields of its dataset were learned the same way, the whole dataset. How many
/// corrections were written.
fn learn_kind(store: &Store, field: &str, kind: &str, message: &str) -> pw_store::Result<usize> {
    let reason = format!("BRAIN: {}", message.chars().take(300).collect::<String>());
    store.set_kind_correction(&format!("field:{field}"), Some(kind), "learned", Some(&reason))?;
    let mut n = 1;
    let (dataset, _) = store.listed_kinds(field)?;
    if let Some(d) = dataset {
        let same = store
            .kind_corrections()?
            .into_iter()
            .filter(|c| c.source == "learned" && c.kind == kind)
            .filter_map(|c| c.target.strip_prefix("field:").map(str::to_string))
            .filter(|f| store.listed_kinds(f).ok().and_then(|(ds, _)| ds).as_deref() == Some(d.as_str()))
            .count();
        if same >= 2 {
            store.set_kind_correction(
                &format!("dataset:{d}"),
                Some(kind),
                "learned",
                Some(&format!(
                    "{same} of its fields were refused as another type; {reason}"
                )),
            )?;
            n += 1;
        }
    }
    Ok(n)
}

/// The operator BRAIN said this account cannot use (`Attempted to use inaccessible or unknown
/// operator "one_side"`), when the expression calls it.
pub fn refused_operator(expression: &str, message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    let refused = lower.contains("operator")
        && [
            "inaccessible",
            "unknown",
            "not available",
            "not allowed",
            "no access",
            "permission",
            "not found",
        ]
        .iter()
        .any(|w| lower.contains(w));
    if !refused {
        return None;
    }
    let used = calls(expression);
    quoted(message)
        .into_iter()
        .chain(
            message
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map(str::to_string),
        )
        .find(|w| used.contains(w))
}

/// The word BRAIN read as an unknown variable (`Attempted to use unknown variable "long"`).
pub fn unknown_variable(message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    if !(lower.contains("variable") || lower.contains("identifier"))
        || !(lower.contains("unknown") || lower.contains("undefined") || lower.contains("not defined"))
    {
        return None;
    }
    quoted(message).into_iter().next()
}

/// After a trial failed: learn from BRAIN's message, if it names a keyword the trial used.
pub fn learn_from_trial(store: &Store, trial_id: &str, message: &str) {
    if let Ok(Some(expression)) = store.trial_expression(trial_id) {
        let _ = learn(store, &expression, message);
    }
}

/// Once per database: learn from the simulations that failed before Pitwall read parameter rules,
/// so a failure seen last week is not repeated tonight.
pub fn learn_from_history(store: &Store) -> pw_store::Result<usize> {
    // Read again once with the operator and quoting rules.
    const DONE: &str = "fx.params.history.2";
    if store.meta(DONE)?.is_some() {
        return Ok(0);
    }
    let mut learned = 0;
    for (_, expression, message) in
        store.failed_trials_mentioning(&["required", "keyword", "operator", "variable"], 2_000)?
    {
        learned += learn(store, &expression, &message)?;
    }
    store.set_meta(DONE, "1")?;
    Ok(learned)
}

#[cfg(test)]
mod tests {

    /// A vector operator refused a field it was given as it is: the field is a matrix, and once
    /// two fields of a dataset were refused so, the whole dataset; another operator refused event
    /// data: the field is a vector.
    #[test]
    fn a_refusal_about_vector_data_corrects_the_fields_type() {
        assert_eq!(
            kind_note(
                "vec_avg(fnd90_sales)",
                "Operator vec_avg expects a vector input but fnd90_sales is a matrix"
            ),
            Some(("fnd90_sales".into(), "MATRIX"))
        );
        assert_eq!(
            kind_note(
                "rank(ts_mean(nws_vec, 5))",
                "Operator ts_mean does not support event inputs"
            ),
            Some(("nws_vec".into(), "VECTOR"))
        );
        assert_eq!(kind_note("rank(close)", "Simulation timed out"), None);
        assert_eq!(
            kind_note("vec_avg(fnd90_sales)", "Attempted to use unknown variable \"x\""),
            None
        );

        let store = Store::open_in_memory().unwrap();
        let scope = pw_store::catalog::ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
        let row = |id: &str| {
            pw_store::catalog::FieldRow::from_brain(
                &serde_json::json!({"id": id, "dataset": {"id": "fundamental90"}, "type": "VECTOR"}),
            )
            .unwrap()
        };
        store
            .upsert_fields(
                &scope,
                &[row("fnd90_sales"), row("fnd90_assets"), row("fnd90_debt")],
            )
            .unwrap();
        let msg = "Incompatible unit for input of \"vec_sum\" at index 0: expected vector, found matrix";
        assert_eq!(learn(&store, "vec_sum(fnd90_sales)", msg).unwrap(), 1);
        assert_eq!(
            learn(&store, "vec_sum(fnd90_assets)", msg).unwrap(),
            2,
            "and the dataset"
        );
        let kinds: Vec<(String, String)> = store
            .field_pool(&scope)
            .unwrap()
            .into_iter()
            .map(|f| (f.id, f.kind))
            .collect();
        assert!(kinds.iter().all(|(_, k)| k == "MATRIX"), "{kinds:?}");
        assert!(
            store
                .kind_corrections()
                .unwrap()
                .iter()
                .any(|c| c.target == "dataset:fundamental90" && c.source == "learned")
        );
    }

    use super::*;

    #[test]
    fn a_required_parameter_is_learned_for_the_operator_it_was_about() {
        assert_eq!(
            parameter_note(
                "Parameter \"nth\" is required for reducer_choose. <linkToCommonErrorMessages>Learn more</linkToCommonErrorMessages>"
            ),
            Some(ParamNote {
                param: "nth".into(),
                operator: Some("reducer_choose".into()),
                by_name: false
            })
        );
        assert_eq!(
            parameter_note("Keyword argument 'k' must be given by name in kth_element")
                .map(|n| (n.param, n.by_name)),
            Some(("k".into(), true))
        );
        assert!(parameter_note("Attempted to use unknown operator \"foo\"").is_none());
        assert!(parameter_note("Invalid number of inputs : 1, should be exactly 2 input(s)").is_none());

        let store = Store::open_in_memory().unwrap();
        let op = |name: &str, category: &str, definition: &str| pw_store::catalog::OperatorRow {
            name: name.into(),
            scopes: vec!["REGULAR".into()],
            category: Some(category.into()),
            definition: Some(definition.into()),
            description: None,
            level: None,
            available: true,
            access: String::new(),
            access_note: None,
        };
        store
            .sync_operators(&[
                op("vec_choose", "Vector", "vec_choose(x,nth=k)"),
                op("rank", "Cross Sectional", "rank(x, rate=2)"),
            ])
            .unwrap();
        let expr = "rank(vec_choose(nws_events, nth=0), rate=2)";
        let msg = "Parameter \"nth\" is required for reducer_choose.";
        // `reducer_choose` is BRAIN's name for it: the expression's `vec_choose` has `nth`.
        assert_eq!(learn(&store, "rank(vec_choose(nws_events))", msg).unwrap(), 1);
        assert_eq!(
            learn(&store, "rank(vec_choose(nws_events))", msg).unwrap(),
            0,
            "known"
        );
        let learned = store.fx_params().unwrap();
        assert_eq!(
            (learned[0].operator.as_str(), learned[0].param.as_str()),
            ("vec_choose", "nth")
        );
        // A message about a required parameter is not a refusal of the value someone wrote.
        assert_eq!(learn(&store, expr, msg).unwrap(), 0);
        assert!(store.fx_refusals().unwrap().is_empty());
        // An expression without that operator learns nothing from the message.
        assert_eq!(learn(&store, "rank(close)", msg).unwrap(), 0);

        let cat = crate::catalog::compiler_catalog(&store).unwrap().unwrap();
        let report = pw_fx::check(
            "rank(vec_choose(nws_events))",
            &cat,
            &pw_fx::CheckOptions::default(),
        );
        assert!(
            report.diagnostics.iter().any(|d| d.code == "FX0011"),
            "{:?}",
            report.diagnostics
        );
    }

    #[test]
    fn a_refused_keyword_is_refused_by_the_compiler_from_then_on() {
        let store = Store::open_in_memory().unwrap();
        let expr = "ts_rank(close, 20, constant=1) + rank(close, rate=2)";
        assert_eq!(
            keyword_uses(expr),
            vec![
                ("ts_rank".into(), "constant".into(), "1".into()),
                ("rank".into(), "rate".into(), "2".into())
            ]
        );
        // The message names `constant` only.
        let learned = learn(&store, expr, "Invalid value for keyword argument 'constant'").unwrap();
        assert_eq!(learned, 1);
        assert_eq!(
            learn(&store, expr, "Invalid value for 'constant'").unwrap(),
            0,
            "known"
        );
        assert!(!names("constantly wrong", "constant"));

        let mut cat = pw_fx::MemoryCatalog::default();
        cat.add_named_operator(
            "ts_rank",
            "ts_rank(x, d, constant = 0)",
            &[pw_fx::Scope::Regular],
            None,
        );
        cat.add_named_operator("rank", "rank(x, rate=2)", &[pw_fx::Scope::Regular], None);
        crate::catalog::add_refusals(&mut cat, &store.fx_refusals().unwrap());
        let codes = |src: &str| -> Vec<&'static str> {
            pw_fx::check(src, &cat, &pw_fx::CheckOptions::default())
                .diagnostics
                .iter()
                .filter(|d| d.severity == pw_fx::Severity::Error)
                .map(|d| d.code)
                .collect()
        };
        assert_eq!(codes("ts_rank(close, 20, constant=1)"), ["FX0017"]);
        // Another value is not refused until BRAIN refuses two.
        assert!(codes("ts_rank(close, 20, constant=0)").is_empty());
        store.record_fx_refusal("ts_rank", "constant", "0", "no").unwrap();
        let mut cat2 = cat.clone();
        crate::catalog::add_refusals(&mut cat2, &store.fx_refusals().unwrap());
        let report = pw_fx::check(
            "ts_rank(close, 20, constant=5)",
            &cat2,
            &pw_fx::CheckOptions::default(),
        );
        assert!(report.diagnostics.iter().any(|d| d.code == "FX0017"));
        assert!(codes("rank(close, rate=2)").is_empty());
    }

    /// `one_side` takes `side=long` or `side=short`, written bare: as the grammar writes it (no
    /// `side`) it gets `side=long`; a quoted or capitalised side is written bare; and nothing a
    /// message says (a word read as a variable, "side required", a refused value) changes that.
    #[test]
    fn one_side_always_gets_side_long_or_short_bare() {
        let store = Store::open_in_memory().unwrap();
        let op = |name: &str, definition: &str| pw_store::catalog::OperatorRow {
            name: name.into(),
            scopes: vec!["REGULAR".into()],
            category: Some("Cross Sectional".into()),
            definition: Some(definition.into()),
            description: None,
            level: Some("ALL".into()),
            available: true,
            access: String::new(),
            access_note: None,
        };
        store
            .sync_operators(&[op("one_side", "one_side(x , side = long )")])
            .unwrap();
        let complete = |s: &Store, e: &str| {
            let cat = crate::catalog::compiler_catalog(s).unwrap().unwrap();
            pw_fx::complete_keywords(e, &cat).unwrap()
        };
        assert_eq!(complete(&store, "one_side(close)"), "one_side(close, side=long)");
        assert_eq!(
            complete(&store, "one_side(close, side=\"short\")"),
            "one_side(close, side=short)"
        );
        assert_eq!(
            complete(&store, "one_side(close, side=Short)"),
            "one_side(close, side=short)"
        );
        for (expr, msg) in [
            (
                "one_side(close, side=long)",
                "Attempted to use unknown variable \"long\"",
            ),
            ("one_side(close, side=\"long\")", "Keyword side required"),
            ("one_side(close, side=long)", "Invalid value for keyword side"),
            ("one_side(close)", "Parameter \"side\" is required for one_side"),
        ] {
            learn(&store, expr, msg).unwrap();
            assert_eq!(
                complete(&store, "one_side(close)"),
                "one_side(close, side=long)",
                "after {msg}"
            );
            assert_eq!(
                complete(&store, "one_side(close, side=short)"),
                "one_side(close, side=short)"
            );
        }
        let cat = crate::catalog::compiler_catalog(&store).unwrap().unwrap();
        for ok in ["one_side(close, side=long)", "one_side(close, side=short)"] {
            assert!(
                pw_fx::check(ok, &cat, &pw_fx::CheckOptions::default()).is_simulatable(),
                "{ok}"
            );
        }
        let wrong = pw_fx::check(
            "one_side(close, side=both)",
            &cat,
            &pw_fx::CheckOptions::default(),
        );
        assert!(
            wrong
                .diagnostics
                .iter()
                .any(|d| d.code == "FX0016" && d.message.contains("long or short")),
            "{:?}",
            wrong.diagnostics
        );
        // Other keywords still learn: "Keyword … required" is read as a required parameter.
        assert!(parameter_note("Keyword side required").is_some_and(|n| n.param == "side"));
    }

    #[test]
    fn an_operator_brain_refuses_is_withheld_and_a_word_read_as_a_variable_is_quoted() {
        let store = Store::open_in_memory().unwrap();
        let op = |name: &str, level: &str, definition: &str| pw_store::catalog::OperatorRow {
            name: name.into(),
            scopes: vec!["REGULAR".into()],
            category: Some("Cross Sectional".into()),
            definition: Some(definition.into()),
            description: None,
            level: (!level.is_empty()).then(|| level.to_string()),
            available: true,
            access: String::new(),
            access_note: None,
        };
        store
            .sync_operators(&[
                op("rank", "ALL", "rank(x, rate=2)"),
                op("one_side", "", "one_side(x , side = long )"),
                op("quantile", "ALL", "quantile(x, driver = gaussian, sigma = 1.0)"),
            ])
            .unwrap();
        store.set_operator_access("one_side", Some(true)).unwrap();

        // `gaussian` written bare, and BRAIN read it as a variable: quoted from now on.
        let msg = "Attempted to use unknown variable \"gaussian\"";
        assert_eq!(unknown_variable(msg).as_deref(), Some("gaussian"));
        assert_eq!(
            learn(&store, "quantile(rank(close), driver=gaussian)", msg).unwrap(),
            1
        );
        let cat = crate::catalog::compiler_catalog(&store).unwrap().unwrap();
        assert_eq!(
            pw_fx::complete_keywords("quantile(rank(close), driver=gaussian)", &cat).as_deref(),
            Some("quantile(rank(close, rate=2), driver=\"gaussian\", sigma=1.0)")
        );
        // A choice BRAIN fixes keeps its form whatever was learned.
        assert_eq!(
            pw_fx::complete_keywords("one_side(close)", &cat).as_deref(),
            Some("one_side(close, side=long)")
        );

        // BRAIN says the account cannot use it: withheld, and a hand-written one says why.
        store.set_operator_access("one_side", None).unwrap();
        let msg = "Attempted to use inaccessible or unknown operator \"one_side\"";
        assert_eq!(
            refused_operator("one_side(rank(close))", msg).as_deref(),
            Some("one_side")
        );
        assert!(
            refused_operator("rank(close)", msg).is_none(),
            "not in the expression"
        );
        assert_eq!(learn(&store, "one_side(rank(close))", msg).unwrap(), 1);
        assert!(
            !store
                .operators(true)
                .unwrap()
                .iter()
                .any(|o| o.name == "one_side")
        );
        let cat = crate::catalog::compiler_catalog(&store).unwrap().unwrap();
        let report = pw_fx::check("one_side(rank(close))", &cat, &pw_fx::CheckOptions::default());
        let d = report.diagnostics.iter().find(|d| d.code == "FX0007").unwrap();
        assert!(
            d.message.contains("not used in this account") && d.message.contains("BRAIN refused it"),
            "{}",
            d.message
        );
    }
}
