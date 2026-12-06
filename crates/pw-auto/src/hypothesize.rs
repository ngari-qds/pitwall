//! Writing a hypothesis for a potential alpha from its expression.
//!
//! A potential alpha is a trial that simulated well but was never filed under a hypothesis. The
//! Strategist reads its expression (with its operators' and fields' descriptions) and writes the
//! hypothesis it implies, so the trial can be filed and re-simulated under it. When no AI provider
//! is connected a starter hypothesis is derived from the expression's structure instead, for you to
//! edit — the feature works either way.

use std::collections::BTreeMap;

use pw_fx::{Catalog, CheckOptions};
use pw_store::ledger::HypothesisDraft;
use serde_json::{Value, json};

/// The facts sent to the Strategist: the expression, what its operators and fields measure, and its
/// in-sample numbers when known.
fn facts(catalog: &dyn Catalog, expression: &str, numbers: Option<&Value>) -> (Value, Vec<String>) {
    let report = pw_fx::check(expression, catalog, &CheckOptions::default());
    let fields: Vec<String> = report
        .analysis
        .as_ref()
        .map(|a| {
            a.fields
                .iter()
                .filter(|f| f.kind != pw_fx::FieldKind::Group)
                .map(|f| f.name.clone())
                .collect()
        })
        .unwrap_or_default();
    let ops: Vec<Value> = report
        .analysis
        .as_ref()
        .map(|a| {
            a.calls
                .keys()
                .map(|name| {
                    let r = crate::opref::reference().get(name);
                    json!({
                        "name": name,
                        "definition": r.map(|o| o.definition.clone()),
                        "description": r.map(|o| o.description.clone()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let field_facts: Vec<Value> = fields
        .iter()
        .map(|f| {
            let info = catalog.field(f);
            json!({"id": f, "kind": info.as_ref().map(|i| format!("{:?}", i.kind))})
        })
        .collect();
    (
        json!({
            "expression": expression,
            "operators": ops,
            "fields": field_facts,
            "numbers": numbers.cloned().unwrap_or(Value::Null),
        }),
        fields,
    )
}

/// A starter hypothesis read off the expression's structure, used when no AI can write one. It is
/// deliberately modest — a title, the shape of the idea, and the sign — for you to flesh out.
fn from_structure(expression: &str, fields: &[String]) -> HypothesisDraft {
    let outer = crate::judge::outer_call(expression).map(|(n, _)| n);
    let negated = expression.trim_start().starts_with('-');
    let field = fields.first().cloned().unwrap_or_else(|| "its data".into());
    let title = match &outer {
        Some(op) => format!("{op} of {field}"),
        None => format!("A signal from {field}"),
    };
    HypothesisDraft {
        title,
        idea: format!(
            "A signal built from {field}{}. It was promising in simulation; file it here and write why it should work before spending more on it.",
            outer
                .as_ref()
                .map(|o| format!(" through {o}"))
                .unwrap_or_default()
        ),
        mechanism: String::new(),
        counterparty: String::new(),
        data_rationale: format!(
            "Reads {}.",
            if fields.is_empty() {
                "a data field".into()
            } else {
                fields.join(", ")
            }
        ),
        expected_sign: Some(if negated { -1 } else { 1 }),
        ..Default::default()
    }
}

/// Reads a JSON hypothesis (the Strategist's answer) into a draft, keeping the expression's sign when
/// the model left it out.
fn from_json(v: &Value, expression: &str, fields: &[String]) -> HypothesisDraft {
    let s = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let sign = v
        .get("expectedSign")
        .and_then(Value::as_i64)
        .map(|n| if n < 0 { -1i8 } else { 1 })
        .or(Some(if expression.trim_start().starts_with('-') {
            -1
        } else {
            1
        }));
    let mut draft = from_structure(expression, fields);
    if !s("title").is_empty() {
        draft.title = s("title");
    }
    if !s("idea").is_empty() {
        draft.idea = s("idea");
    }
    draft.mechanism = s("mechanism");
    draft.counterparty = s("counterparty");
    if !s("dataRationale").is_empty() {
        draft.data_rationale = s("dataRationale");
    }
    draft.expected_sign = sign;
    draft
}

/// The hypothesis for a potential alpha, and whether the AI wrote it (`false`: the structural
/// starter, because no AI is connected or it declined).
pub struct Drafted {
    pub draft: HypothesisDraft,
    pub from_ai: bool,
    /// Why the AI did not write it, when it did not.
    pub note: Option<String>,
}

/// Writes the hypothesis a potential alpha's expression implies: the Strategist when an AI provider
/// is connected, else a starter read from the expression's structure.
pub async fn draft(
    catalog: &(dyn Catalog + Sync),
    crew: &dyn crate::crew::Crew,
    expression: &str,
    numbers: Option<&Value>,
) -> Drafted {
    let (facts, fields) = facts(catalog, expression, numbers);
    match crew.hypothesis(&facts).await {
        Ok(v) => Drafted {
            draft: from_json(&v, expression, &fields),
            from_ai: true,
            note: None,
        },
        Err(e) => Drafted {
            draft: from_structure(expression, &fields),
            from_ai: false,
            note: Some(e),
        },
    }
}

/// Field descriptions by id, for callers that already hold them (unused by the core path but handy
/// for the rules fallback's text).
pub type FieldText = BTreeMap<String, String>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_starter_hypothesis_reads_the_structure() {
        let fields = vec!["fnd6_sales".to_string()];
        let d = from_structure("-rank(ts_delta(fnd6_sales, 20))", &fields);
        assert!(d.title.contains("fnd6_sales"));
        assert_eq!(d.expected_sign, Some(-1), "the negation flips the sign");
        assert!(d.data_rationale.contains("fnd6_sales"));
        let up = from_structure("rank(ts_mean(close, 20))", &["close".into()]);
        assert_eq!(up.expected_sign, Some(1));
    }

    #[test]
    fn the_ai_answer_fills_the_draft_and_keeps_the_sign() {
        let v = json!({
            "title": "Sales momentum",
            "idea": "Firms with rising sales keep rising.",
            "mechanism": "Analysts underreact to sales trends.",
            "counterparty": "Slow-to-update index funds.",
            "dataRationale": "fnd6_sales is reported quarterly and trends.",
            "expectedSign": 1
        });
        let d = from_json(&v, "-rank(ts_delta(fnd6_sales, 20))", &["fnd6_sales".into()]);
        assert_eq!(d.title, "Sales momentum");
        assert_eq!(d.idea, "Firms with rising sales keep rising.");
        assert_eq!(d.counterparty, "Slow-to-update index funds.");
        // The model said +1, which wins over the expression's leading minus.
        assert_eq!(d.expected_sign, Some(1));
    }
}
