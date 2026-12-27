//! Rules that pick data fields by what they are rather than one by one: by the start of their id
//! (and not), by words in their id or description (and not), by type (matrix or vector), by
//! meaning (price, size, ratio, score…), by how many researchers and alphas use them, and by
//! coverage. They narrow whatever the categories and datasets allow, in every scope, so a mission
//! or the autopilot can carry them to scopes not chosen yet.

use pw_store::catalog::PoolField;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FieldRules {
    /// Only fields whose id starts with one of these (empty: any).
    pub prefixes: Vec<String>,
    /// No field whose id starts with one of these.
    pub exclude_prefixes: Vec<String>,
    /// Only fields whose id or description has one of these words (empty: any).
    pub contains: Vec<String>,
    /// No field whose id or description has one of these words.
    pub excludes: Vec<String>,
    /// `MATRIX`, `VECTOR` (empty: both).
    pub kinds: Vec<String>,
    /// Meanings, as Pitwall reads them (`price`, `size or amount`, `ratio`, `score`, `count`,
    /// `change or return`, `yes/no flag`, `date or time`, `level`); empty: any.
    pub meanings: Vec<String>,
    /// At most this many researchers use the field (fewer: less crowded).
    pub max_users: Option<i64>,
    /// At least, and at most, this many alphas use it.
    pub min_alphas: Option<i64>,
    pub max_alphas: Option<i64>,
    /// At least this coverage (0 to 1), on top of the campaign's floor.
    pub min_coverage: Option<f64>,
    /// At least this value score for the field's dataset (BRAIN scores datasets, not fields); a
    /// field whose dataset has none does not pass.
    pub min_value_score: Option<f64>,
    /// Require BRAIN's explicit flag in this exact scope.
    pub underutilized_fields: bool,
    pub underutilized_datasets: bool,
}

fn lower(v: &[String]) -> Vec<String> {
    v.iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

impl FieldRules {
    pub fn is_empty(&self) -> bool {
        *self == FieldRules::default()
    }

    pub(crate) fn underutilization_allows(&self, f: &PoolField) -> bool {
        (!self.underutilized_fields || f.underutilized == Some(true))
            && (!self.underutilized_datasets || f.dataset_underutilized == Some(true))
    }

    /// Whether a field passes every rule.
    pub fn allows(&self, f: &PoolField) -> bool {
        if !self.underutilization_allows(f) {
            return false;
        }
        let id = f.id.to_ascii_lowercase();
        let text = format!(
            "{id} {}",
            f.description.as_deref().unwrap_or_default().to_ascii_lowercase()
        );
        let prefixes = lower(&self.prefixes);
        if !prefixes.is_empty() && !prefixes.iter().any(|p| id.starts_with(p.as_str())) {
            return false;
        }
        if lower(&self.exclude_prefixes)
            .iter()
            .any(|p| id.starts_with(p.as_str()))
        {
            return false;
        }
        let contains = lower(&self.contains);
        if !contains.is_empty() && !contains.iter().any(|w| text.contains(w.as_str())) {
            return false;
        }
        if lower(&self.excludes).iter().any(|w| text.contains(w.as_str())) {
            return false;
        }
        if !self.kinds.is_empty() && !self.kinds.iter().any(|k| k.eq_ignore_ascii_case(&f.kind)) {
            return false;
        }
        if !self.meanings.is_empty() {
            let m = crate::semantics::meaning(&f.id, f.description.as_deref()).label();
            if !self.meanings.iter().any(|x| x.eq_ignore_ascii_case(m)) {
                return false;
            }
        }
        if let Some(n) = self.max_users
            && f.user_count.is_some_and(|u| u > n)
        {
            return false;
        }
        if let Some(n) = self.min_alphas
            && f.alpha_count.unwrap_or(0) < n
        {
            return false;
        }
        if let Some(n) = self.max_alphas
            && f.alpha_count.is_some_and(|a| a > n)
        {
            return false;
        }
        if let Some(c) = self.min_coverage
            && f.coverage.unwrap_or(1.0) < c
        {
            return false;
        }
        if let Some(v) = self.min_value_score
            && f.value_score.is_none_or(|s| s < v)
        {
            return false;
        }
        true
    }

    /// The rules in a few words, for plans and reports.
    pub fn label(&self) -> String {
        let list = |v: &[String]| v.join("/");
        let mut parts = Vec::new();
        if self.underutilized_datasets {
            parts.push("BRAIN underutilized datasets".into());
        }
        if self.underutilized_fields {
            parts.push("BRAIN underutilized fields".into());
        }
        if !self.prefixes.is_empty() {
            parts.push(format!("starting {}", list(&self.prefixes)));
        }
        if !self.exclude_prefixes.is_empty() {
            parts.push(format!("not starting {}", list(&self.exclude_prefixes)));
        }
        if !self.contains.is_empty() {
            parts.push(format!("with {}", list(&self.contains)));
        }
        if !self.excludes.is_empty() {
            parts.push(format!("without {}", list(&self.excludes)));
        }
        if !self.kinds.is_empty() {
            parts.push(list(&self.kinds).to_ascii_lowercase());
        }
        if !self.meanings.is_empty() {
            parts.push(list(&self.meanings));
        }
        if let Some(n) = self.max_users {
            parts.push(format!("≤ {n} users"));
        }
        if let Some(n) = self.min_alphas {
            parts.push(format!("≥ {n} alphas"));
        }
        if let Some(n) = self.max_alphas {
            parts.push(format!("≤ {n} alphas"));
        }
        if let Some(c) = self.min_coverage {
            parts.push(format!("coverage ≥ {:.0}%", c * 100.0));
        }
        if let Some(v) = self.min_value_score {
            parts.push(format!("value score ≥ {v}"));
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(id: &str, kind: &str, users: i64, alphas: i64, coverage: f64) -> PoolField {
        PoolField {
            underutilized: None,
            dataset_underutilized: None,
            id: id.into(),
            kind: kind.into(),
            description: Some(format!("{id} description")),
            dataset_id: Some("d".into()),
            category: Some("c".into()),
            coverage: Some(coverage),
            user_count: Some(users),
            alpha_count: Some(alphas),
            value_score: None,
        }
    }

    /// A field passes a value floor only when its dataset's value score reaches it.
    #[test]
    fn rules_pick_fields_by_their_datasets_value_score() {
        let valued = |v: Option<f64>| PoolField {
            underutilized: None,
            dataset_underutilized: None,
            value_score: v,
            ..field("fnd6_sales", "MATRIX", 3, 9, 0.9)
        };
        let rules = FieldRules {
            min_value_score: Some(2.0),
            ..FieldRules::default()
        };
        assert!(rules.allows(&valued(Some(2.5))));
        assert!(!rules.allows(&valued(Some(1.5))));
        assert!(!rules.allows(&valued(None)), "no score: not shown to reach it");
        assert!(FieldRules::default().allows(&valued(None)));
        assert_eq!(rules.label(), "value score ≥ 2");
    }

    #[test]
    fn rules_pick_fields_by_prefix_words_type_crowding_and_coverage() {
        let fields = [
            field("anl4_eps_mean", "MATRIX", 10, 50, 0.9),
            field("anl4_rev_count", "VECTOR", 400, 900, 0.8),
            field("fnd6_sales", "MATRIX", 50, 20, 0.95),
            field("close", "MATRIX", 9000, 90000, 1.0),
        ];
        let pick = |r: &FieldRules| -> Vec<&str> {
            fields
                .iter()
                .filter(|f| r.allows(f))
                .map(|f| f.id.as_str())
                .collect()
        };
        assert!(FieldRules::default().is_empty());
        assert_eq!(pick(&FieldRules::default()).len(), 4);
        let r = FieldRules {
            prefixes: vec!["ANL4_".into()],
            ..FieldRules::default()
        };
        assert_eq!(
            pick(&r),
            ["anl4_eps_mean", "anl4_rev_count"],
            "case does not matter"
        );
        let r = FieldRules {
            exclude_prefixes: vec!["anl4".into()],
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["fnd6_sales", "close"]);
        let r = FieldRules {
            kinds: vec!["vector".into()],
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["anl4_rev_count"]);
        let r = FieldRules {
            contains: vec!["eps".into(), "sales".into()],
            excludes: vec!["mean".into()],
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["fnd6_sales"]);
        let r = FieldRules {
            max_users: Some(100),
            min_coverage: Some(0.92),
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["fnd6_sales"]);
        let r = FieldRules {
            min_alphas: Some(30),
            max_alphas: Some(1000),
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["anl4_eps_mean", "anl4_rev_count"]);
        let r = FieldRules {
            meanings: vec!["count".into()],
            ..FieldRules::default()
        };
        assert_eq!(pick(&r), ["anl4_rev_count"]);
        assert!(r.label().contains("count"));
        let round: FieldRules =
            serde_json::from_value(serde_json::json!({"excludePrefixes": ["pv"], "maxUsers": 5})).unwrap();
        assert_eq!(round.exclude_prefixes, ["pv"]);
        assert_eq!(round.max_users, Some(5));
    }
}
