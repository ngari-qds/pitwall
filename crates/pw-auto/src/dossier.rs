//! Dossiers and descriptions: the Scribe's deterministic fallback.
//!
//! The description follows the Idea · Data · Operators format, built from the archetype's rationale
//! and the expression itself, so it describes what the code actually does.

use std::fmt::Write as _;

use pw_store::campaigns::{Candidate, GateRecord};
use pw_store::knowledge::Archetype;

/// An Idea · Data · Operators description (at least 100 characters).
pub fn description(
    candidate: &Candidate,
    archetype: Option<&Archetype>,
    field_notes: &[(String, String)],
) -> String {
    let idea = archetype
        .map(|a| a.rationale.clone())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| candidate.rationale.clone());
    let data = if field_notes.is_empty() {
        candidate.fields.join(", ")
    } else {
        field_notes
            .iter()
            .map(|(f, d)| {
                if d.is_empty() {
                    f.clone()
                } else {
                    format!("{f} ({d})")
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let operators = operators_used(&candidate.expression);
    let structure = match candidate.structure.as_deref() {
        Some("singleField") => "a single data field",
        Some("singleDataset") => "two fields from one dataset",
        Some("crossDataset") => "two fields from different datasets",
        _ => "its data fields",
    };
    format!(
        "Idea: {idea}\nData: {data}. The alpha uses {structure}.\nOperators: {}. Expression: {}",
        operators.join(", "),
        candidate.expression
    )
}

/// Operator names in an expression, in order of first use.
pub fn operators_used(expression: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes: Vec<char> = expression.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == '_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == '_') {
                i += 1;
            }
            let word: String = bytes[start..i].iter().collect();
            let mut j = i;
            while j < bytes.len() && bytes[j] == ' ' {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == '(' && !out.contains(&word) {
                out.push(word);
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A Markdown dossier for review.
pub fn markdown(
    candidate: &Candidate,
    archetype: Option<&Archetype>,
    trail: &[GateRecord],
    campaign_name: &str,
    settings_label: &str,
) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# {}", candidate.alpha_id.as_deref().unwrap_or(&candidate.id));
    let _ = writeln!(md);
    let _ = writeln!(md, "- Campaign: {campaign_name}");
    let _ = writeln!(md, "- Settings: {settings_label}");
    if let Some(a) = archetype {
        let _ = writeln!(md, "- Archetype: {} (v{})", a.name, a.version);
    }
    if let Some(s) = &candidate.structure {
        let _ = writeln!(md, "- Structure: {s}");
    }
    let _ = writeln!(md, "- Stage: {}", candidate.stage.as_str());
    let _ = writeln!(md);
    let _ = writeln!(md, "```\n{}\n```", candidate.expression);
    let _ = writeln!(md);
    let _ = writeln!(
        md,
        "## Description\n\n{}\n",
        candidate
            .description
            .clone()
            .unwrap_or_else(|| description(candidate, archetype, &[]))
    );
    let _ = writeln!(md, "## Funnel trail\n");
    let _ = writeln!(md, "| Gate | Class | Value | Threshold | Verdict | Detail |");
    let _ = writeln!(md, "| --- | --- | --- | --- | --- | --- |");
    for g in trail {
        let num = |v: Option<f64>| v.map(|v| format!("{v:.3}")).unwrap_or_else(|| "—".into());
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} | {} | {} |",
            g.gate,
            g.class,
            num(g.value),
            num(g.threshold),
            if g.passed { "pass" } else { "**fail**" },
            g.detail.replace('|', "/")
        );
    }
    if !candidate.metrics.is_null() {
        let _ = writeln!(
            md,
            "\n## Metrics\n\n```json\n{}\n```",
            serde_json::to_string_pretty(&candidate.metrics).unwrap_or_default()
        );
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_name_idea_data_and_operators() {
        let c = Candidate {
            id: "c1".into(),
            campaign_id: "k".into(),
            spec_version: 1,
            wave: 1,
            arm: "sd-ratio|fundamental".into(),
            archetype_id: Some("sd-ratio".into()),
            archetype_version: Some(1),
            expression: "rank(operating_income / assets)".into(),
            canonical_hash: None,
            family_hash: None,
            structure: Some("singleDataset".into()),
            fields: vec!["operating_income".into(), "assets".into()],
            settings: serde_json::json!({}),
            request_hash: "r".into(),
            rationale: "Profitability scaled by size.".into(),
            origin: "generator".into(),
            parent_id: None,
            stage: pw_store::campaigns::Stage::Shortlisted,
            reject_gate: None,
            trial_id: None,
            alpha_id: Some("A1".into()),
            metrics: serde_json::Value::Null,
            score: None,
            description: None,
            created_at: 0,
            updated_at: 0,
        };
        let d = description(&c, None, &[("assets".into(), "total assets".into())]);
        assert!(d.starts_with("Idea: Profitability"));
        assert!(d.contains("Operators: rank."));
        assert!(d.len() >= 100);
        assert_eq!(
            operators_used("-rank(ts_delta(close, 5)) * rank (x)"),
            vec!["rank", "ts_delta"]
        );
        let md = markdown(&c, None, &[], "EUR fundamentals", "EUR·1·TOP2500");
        assert!(md.contains("# A1") && md.contains("## Funnel trail"));
    }
}
