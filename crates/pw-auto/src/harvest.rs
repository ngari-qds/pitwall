//! Understanding and acting on harvested unsubmitted alphas.
//!
//! A harvest fetches only the promising unsubmitted alphas (above the Sharpe and fitness
//! thresholds; see [`pw_store::harvest`] and `AlphaSyncOptions::min_sharpe`), never every one.
//! This module reads each one's payload — the fields it uses, the datasets and data categories
//! (pyramids) they belong to, and whether it is an *atom* (one operator on one field) or a
//! single-field-single-dataset idea — and recommends what to do with it by which pyramids are
//! still short of their target and by diversity. The correlation check that avoids BRAIN's
//! "correlation limit exceeded" is run one alpha at a time by the caller (it needs the session)
//! and filled into [`HarvestItem::self_correlation`]; [`decide`] folds it into the recommendation.

use std::collections::{BTreeSet, HashMap};

use pw_fx::Catalog;
use pw_store::Store;
use pw_store::harvest::HarvestRow;
use serde::Serialize;

use crate::recommend::PYRAMID_TARGET;

/// How much data an alpha reads, for understanding its payload at a glance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    /// One operator on one field — the smallest idea.
    Atom,
    /// One field of one dataset (more than one operator, but a single field and dataset).
    SingleField,
    /// Several fields or datasets.
    Multi,
}

/// What to do with a harvested alpha next.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Action {
    /// In a pyramid still short of its target: submitting it (once its correlation passes) helps
    /// fill the pyramid — the highest-value move.
    FillPyramid {
        category: String,
        have: u32,
        target: u32,
    },
    /// Its correlation with your book is too high: decorrelate it before it competes with your own.
    Decorrelate { reason: String },
    /// A filled pyramid, or a narrow idea: genetically engineer it onto other fields and datasets
    /// to reach pyramids you have not filled.
    Engineer { reason: String },
    /// Clean and diverse: nothing to flag.
    Submit,
}

/// A harvested alpha with its payload understood and a recommended action.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HarvestItem {
    pub alpha_id: String,
    pub expression: String,
    pub region: String,
    pub universe: String,
    pub delay: u8,
    pub neutralization: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    /// A local Pitwall simulation made it, so it is one of yours (it can reappear here on a
    /// refetch, which is fine — it is the same alpha).
    pub pitwall: bool,
    pub shape: Shape,
    pub fields: Vec<String>,
    pub datasets: Vec<String>,
    /// The data categories (pyramids) its fields belong to.
    pub categories: Vec<String>,
    pub action: Action,
    /// This quarter's alpha count in its first pyramid, and the target that activates it.
    pub pyramid_have: u32,
    pub pyramid_target: u32,
    /// Filled in by the live correlation check (the maximum correlation with your book), when run.
    pub self_correlation: Option<f64>,
}

/// The most correlation Pitwall allows before it advises decorrelating rather than submitting.
pub const MAX_SELF_CORRELATION: f64 = 0.7;

/// Reads each harvested row's payload and recommends an action from the pyramids' fill and
/// diversity. Correlation is not known yet (it is checked live, one alpha at a time); call
/// [`decide`] once it is to fold it in.
pub fn analyze(store: &Store, catalog: &dyn Catalog, rows: &[HarvestRow], today: i32) -> Vec<HarvestItem> {
    // field id → dataset id, and dataset id → category, to read each alpha's pyramids.
    let field_dataset: HashMap<String, String> = store
        .all_fields()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, _, ds)| ds.map(|d| (id, d)))
        .collect();
    let dataset_category = store.dataset_categories().unwrap_or_default();
    // (region, delay, category) → alphas you submitted this quarter, from BRAIN's pyramid grid.
    let filled: HashMap<(String, u8, String), u32> = store
        .pyramid_grid(today)
        .map(|g| {
            g.cells
                .into_iter()
                .map(|c| ((c.region, c.delay, c.category), c.this_quarter))
                .collect()
        })
        .unwrap_or_default();

    rows.iter()
        .map(|row| {
            let fields = crate::genetic::fields_of(&row.code, catalog);
            let datasets: Vec<String> = fields
                .iter()
                .filter_map(|f| field_dataset.get(f).cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let categories: Vec<String> = datasets
                .iter()
                .filter_map(|d| dataset_category.get(d).cloned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let operators = pw_store::catalog::calls_in(&row.code).len();
            let shape = if fields.len() > 1 || datasets.len() > 1 {
                Shape::Multi
            } else if operators <= 1 {
                Shape::Atom
            } else {
                Shape::SingleField
            };
            // The alpha's own pyramid: its (region, delay) and its first data category.
            let have = categories
                .first()
                .and_then(|c| filled.get(&(row.region.clone(), row.delay, c.clone())).copied())
                .unwrap_or(0);
            let mut item = HarvestItem {
                alpha_id: row.alpha_id.clone(),
                expression: row.code.clone(),
                region: row.region.clone(),
                universe: row.universe.clone(),
                delay: row.delay,
                neutralization: row.neutralization.clone(),
                sharpe: row.sharpe,
                fitness: row.fitness,
                turnover: row.turnover,
                returns: row.returns,
                pitwall: row.pitwall,
                shape,
                fields,
                datasets,
                categories,
                action: Action::Submit,
                pyramid_have: have,
                pyramid_target: PYRAMID_TARGET as u32,
                self_correlation: None,
            };
            item.action = decide(&item);
            item
        })
        .collect()
}

/// The recommended action for one item, from its pyramid fill, shape and (when known) its
/// correlation with your book. Correlation wins: a correlated alpha is decorrelated first.
pub fn decide(item: &HarvestItem) -> Action {
    if item.self_correlation.is_some_and(|c| c > MAX_SELF_CORRELATION) {
        return Action::Decorrelate {
            reason: format!(
                "correlates {:.2} with your book (over {MAX_SELF_CORRELATION:.2}): lower it before it competes with your own",
                item.self_correlation.unwrap_or_default()
            ),
        };
    }
    let category = item.categories.first().cloned().unwrap_or_default();
    if !category.is_empty() && item.pyramid_have < item.pyramid_target {
        return Action::FillPyramid {
            category,
            have: item.pyramid_have,
            target: item.pyramid_target,
        };
    }
    if matches!(item.shape, Shape::Atom | Shape::SingleField) {
        return Action::Engineer {
            reason: "a single-field idea in a filled pyramid: engineer it onto other fields and datasets to reach the pyramids you have not filled".into(),
        };
    }
    Action::Submit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(shape: Shape, category: &str, have: u32, corr: Option<f64>) -> HarvestItem {
        HarvestItem {
            alpha_id: "A".into(),
            expression: "rank(close)".into(),
            region: "USA".into(),
            universe: "TOP3000".into(),
            delay: 1,
            neutralization: None,
            sharpe: Some(2.0),
            fitness: Some(1.2),
            turnover: Some(0.2),
            returns: Some(0.1),
            pitwall: false,
            shape,
            fields: vec!["close".into()],
            datasets: vec!["pv1".into()],
            categories: if category.is_empty() {
                vec![]
            } else {
                vec![category.into()]
            },
            action: Action::Submit,
            pyramid_have: have,
            pyramid_target: PYRAMID_TARGET as u32,
            self_correlation: corr,
        }
    }

    #[test]
    fn correlation_takes_precedence_over_everything() {
        let a = item(Shape::Multi, "pv", 0, Some(0.85));
        assert!(matches!(decide(&a), Action::Decorrelate { .. }));
    }

    #[test]
    fn an_unfilled_pyramid_is_filled_first() {
        let a = item(Shape::SingleField, "fundamental", 1, Some(0.1));
        match decide(&a) {
            Action::FillPyramid { have, target, .. } => assert_eq!((have, target), (1, 3)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_narrow_idea_in_a_filled_pyramid_is_engineered_wider() {
        let a = item(Shape::Atom, "pv", 3, Some(0.1));
        assert!(matches!(decide(&a), Action::Engineer { .. }));
    }

    #[test]
    fn a_diverse_alpha_in_a_filled_pyramid_is_clean() {
        let a = item(Shape::Multi, "pv", 5, Some(0.2));
        assert_eq!(decide(&a), Action::Submit);
    }
}
