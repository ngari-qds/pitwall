//! Near copies of your submitted alphas, found before a simulation is spent.
//!
//! BRAIN refuses a new alpha that correlates too much with one you already submitted, but only
//! after it has been simulated. An exact repeat is caught elsewhere (the same request); this module
//! catches the near copies: the same idea with other numbers (the same expression family), or the
//! same data through nearly the same operators. Such a draft almost always fails the
//! self-correlation check, so campaigns skip it and the benches warn before you send it.

use std::collections::BTreeSet;

use pw_fx::{Catalog, CheckOptions, FieldKind};
use pw_store::Store;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use serde::Serialize;

/// Likeness at or above which a draft is treated as a near copy.
pub const NEAR: f64 = 0.85;

/// What an expression is made of, for comparing ideas.
#[derive(Debug, Clone, PartialEq)]
pub struct Fingerprint {
    /// Data fields, groups left out (a group is how it is compared, not what it measures).
    pub fields: BTreeSet<String>,
    pub operators: BTreeSet<String>,
    /// The expression's structure with its fields and numbers taken out: two alphas of one family
    /// differ only in their data and windows.
    pub family: Option<String>,
}

/// Reads an expression's fingerprint; `None` when it does not parse.
pub fn fingerprint(expression: &str, catalog: &dyn Catalog) -> Option<Fingerprint> {
    let report = pw_fx::check(expression, catalog, &CheckOptions::default());
    let analysis = report.analysis.as_ref()?;
    Some(Fingerprint {
        fields: analysis
            .fields
            .iter()
            .filter(|f| {
                f.kind != FieldKind::Group && !pw_fx::catalog::GROUPING_FIELDS.contains(&f.name.as_str())
            })
            .map(|f| f.name.to_ascii_lowercase())
            .collect(),
        operators: analysis.calls.keys().cloned().collect(),
        family: report.canonical.as_ref().map(|c| c.family_hash.clone()),
    })
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let both = a.intersection(b).count() as f64;
    let either = a.union(b).count() as f64;
    if either == 0.0 { 0.0 } else { both / either }
}

/// Whether two ideas are the same expression up to their numbers: one family (structure) on the
/// same data.
fn same_expression(a: &Fingerprint, b: &Fingerprint) -> bool {
    a.family.is_some() && a.family == b.family && a.fields == b.fields
}

/// How alike two ideas are, 0 to 1: 1 for the same expression up to its numbers; otherwise mostly
/// the data they read, then the operators they read it through. Two ideas on different data are
/// never near, whatever their operators or shape.
pub fn likeness(a: &Fingerprint, b: &Fingerprint) -> f64 {
    if same_expression(a, b) {
        return 1.0;
    }
    let data = jaccard(&a.fields, &b.fields);
    if data == 0.0 {
        return 0.0;
    }
    0.6 * data + 0.4 * jaccard(&a.operators, &b.operators)
}

/// A submitted alpha a draft nearly copies.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NearSubmitted {
    pub alpha_id: String,
    /// 0 to 1.
    pub likeness: f64,
    /// In words, for the warning.
    pub why: String,
}

/// Your submitted alphas in one region and delay, fingerprinted once for many comparisons.
pub struct Submitted {
    rows: Vec<(String, Fingerprint)>,
}

impl Submitted {
    /// Your active (submitted) regular alphas in `region` at `delay`.
    pub fn load(store: &Store, catalog: &dyn Catalog, region: &str, delay: i64) -> pw_store::Result<Self> {
        let rows = store
            .alphas(&AlphaFilter {
                kind: Some("REGULAR".into()),
                region: Some(region.to_string()),
                delay: Some(delay),
                status: Some("ACTIVE".into()),
                order: AlphaOrder::default(),
                limit: Some(2_000),
                ..AlphaFilter::default()
            })?
            .into_iter()
            .filter_map(|a| {
                let code = a.code.as_deref()?;
                Some((a.alpha_id.clone(), fingerprint(code, catalog)?))
            })
            .collect();
        Ok(Self { rows })
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The submitted alpha this draft most nearly copies, when it is a near copy ([`NEAR`]).
    pub fn nearest(&self, draft: &Fingerprint) -> Option<NearSubmitted> {
        let (id, other, like) = self
            .rows
            .iter()
            .map(|(id, f)| (id, f, likeness(draft, f)))
            .max_by(|a, b| a.2.total_cmp(&b.2))?;
        if like < NEAR {
            return None;
        }
        let why = if same_expression(draft, other) {
            format!("the same expression as submitted alpha {id}, only its numbers differ")
        } else {
            let shared: Vec<&str> = draft
                .fields
                .intersection(&other.fields)
                .map(String::as_str)
                .collect();
            format!(
                "the same data as submitted alpha {id} ({}) through nearly the same operators",
                shared.join(", ")
            )
        };
        Some(NearSubmitted {
            alpha_id: id.clone(),
            likeness: (like * 100.0).round() / 100.0,
            why,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(expr: &str) -> Fingerprint {
        fingerprint(expr, &pw_fx::NoCatalog).unwrap()
    }

    #[test]
    fn numbers_alone_do_not_make_a_new_idea() {
        let a = fp("rank(ts_delta(close, 5))");
        let b = fp("rank(ts_delta(close, 20))");
        assert_eq!(likeness(&a, &b), 1.0, "same family");
    }

    #[test]
    fn same_data_and_operators_is_near_other_data_is_not() {
        let a = fp("rank(ts_delta(close, 5)) * rank(volume)");
        let b = fp("zscore(ts_delta(close, 5)) * rank(volume)");
        assert!(likeness(&a, &b) >= NEAR - 0.2, "{}", likeness(&a, &b));
        let c = fp("rank(ts_delta(eps, 5))");
        assert_eq!(likeness(&a, &c), 0.0, "different data is never near");
        // A group is how an idea is compared, not what it measures.
        let g1 = fp("group_rank(ts_delta(close, 5), industry)");
        let g2 = fp("group_rank(ts_delta(close, 5), sector)");
        assert_eq!(g1.fields, g2.fields);
    }

    #[test]
    fn the_nearest_submitted_alpha_is_named_with_why() {
        let submitted = Submitted {
            rows: vec![
                ("A1".into(), fp("rank(ts_delta(close, 5))")),
                ("A2".into(), fp("rank(ts_mean(eps, 63))")),
            ],
        };
        let near = submitted.nearest(&fp("rank(ts_delta(close, 10))")).unwrap();
        assert_eq!(near.alpha_id, "A1");
        assert!(near.why.contains("only its numbers differ"), "{}", near.why);
        assert!(submitted.nearest(&fp("rank(ts_delta(sales, 10))")).is_none());
    }
}
