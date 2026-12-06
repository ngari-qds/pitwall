//! The coverage map (L7): where your research has gone, beside what you have submitted. For every
//! pyramid (region × delay × data category) this quarter: the simulations of the last days in it
//! (the data categories an expression uses, read by the compiler) and how many came out good, the
//! live alphas and this quarter's submissions, and BRAIN's multiplier. A pyramid open to you that
//! has had little research and few alphas is a gap; one with three or more this quarter is active.

use std::collections::BTreeMap;

use pw_fx::CheckOptions;
use pw_store::Store;
use serde::Serialize;

/// The most simulations read for one map.
const MAX_TRIALS: u32 = 20_000;
/// A result is good when its in-sample Sharpe and fitness reach BRAIN's usual submission floor.
const GOOD_SHARPE: f64 = 1.25;
const GOOD_FITNESS: f64 = 1.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageCell {
    pub region: String,
    pub delay: u8,
    pub category: String,
    /// Simulations in the window whose expression uses this category.
    pub simulated: u32,
    /// Of those, results with Sharpe ≥ 1.25 and fitness ≥ 1.
    pub good: u32,
    pub live: u32,
    pub this_quarter: u32,
    pub multiplier: Option<f64>,
    pub offered: bool,
    /// `active` (three or more this quarter), `gap` (open, little research, nothing this quarter),
    /// `worked` (researched, not active yet) or `quiet`.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageMap {
    pub quarter: String,
    pub days: u32,
    pub rows: Vec<(String, u8)>,
    pub categories: Vec<String>,
    pub labels: BTreeMap<String, String>,
    pub cells: Vec<CoverageCell>,
    /// Simulations read for the map, and how many of them could be placed in a pyramid.
    pub simulations: u32,
    pub placed: u32,
}

/// What a cell is, from its counts.
fn state_of(c: &CoverageCell) -> &'static str {
    if c.this_quarter >= 3 {
        "active"
    } else if c.offered && c.this_quarter == 0 && c.simulated < 20 {
        "gap"
    } else if c.simulated > 0 || c.live > 0 || c.this_quarter > 0 {
        "worked"
    } else {
        "quiet"
    }
}

/// The map for the last `days` days of simulations.
pub fn coverage_map(store: &Store, days: u32) -> pw_store::Result<CoverageMap> {
    let days = days.clamp(1, 3_650);
    let today = (pw_store::now_ms() / 86_400_000) as i32;
    let grid = store.pyramid_grid(today)?;
    let catalog = crate::catalog::compiler_catalog(store)?.unwrap_or_default();
    let since = pw_store::now_ms() - i64::from(days) * 86_400_000;
    let trials = store.trials_since(since, MAX_TRIALS)?;
    // (region, delay, category) → (simulated, good)
    let mut research: BTreeMap<(String, u8, String), (u32, u32)> = BTreeMap::new();
    let mut placed = 0;
    for t in &trials {
        let Ok(settings) = serde_json::from_str::<serde_json::Value>(&t.settings_json) else {
            continue;
        };
        let (Some(region), Some(delay)) = (
            settings.get("region").and_then(|v| v.as_str()),
            settings.get("delay").and_then(serde_json::Value::as_u64),
        ) else {
            continue;
        };
        let report = pw_fx::check(&t.expression, &catalog, &CheckOptions::default());
        let categories = report.analysis.map(|a| a.categories).unwrap_or_default();
        if categories.is_empty() {
            continue;
        }
        placed += 1;
        let good = t.state == "done"
            && t.sharpe.is_some_and(|s| s >= GOOD_SHARPE)
            && t.fitness.is_some_and(|f| f >= GOOD_FITNESS);
        for c in categories {
            let e = research.entry((region.to_string(), delay as u8, c)).or_default();
            e.0 += 1;
            if good {
                e.1 += 1;
            }
        }
    }
    let mut cells: Vec<CoverageCell> = grid
        .cells
        .iter()
        .map(|p| {
            let (simulated, good) = research
                .remove(&(p.region.clone(), p.delay, p.category.clone()))
                .unwrap_or_default();
            CoverageCell {
                region: p.region.clone(),
                delay: p.delay,
                category: p.category.clone(),
                simulated,
                good,
                live: p.live,
                this_quarter: p.this_quarter,
                multiplier: p.multiplier,
                offered: p.offered,
                state: String::new(),
            }
        })
        .collect();
    // Research in a pyramid the grid does not list (not offered to you, or not fetched yet).
    for ((region, delay, category), (simulated, good)) in research {
        cells.push(CoverageCell {
            region,
            delay,
            category,
            simulated,
            good,
            live: 0,
            this_quarter: 0,
            multiplier: None,
            offered: false,
            state: String::new(),
        });
    }
    for c in &mut cells {
        c.state = state_of(c).to_string();
    }
    let mut rows: Vec<(String, u8)> = cells.iter().map(|c| (c.region.clone(), c.delay)).collect();
    rows.sort();
    rows.dedup();
    let mut categories: Vec<String> = cells.iter().map(|c| c.category.clone()).collect();
    categories.sort();
    categories.dedup();
    Ok(CoverageMap {
        quarter: grid.quarter,
        days,
        rows,
        categories,
        labels: grid.labels,
        cells,
        simulations: trials.len() as u32,
        placed,
    })
}

/// A data field whose simulations BRAIN does not count against the daily limit: no alpha anywhere
/// has used it yet (its alpha count is 0).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeField {
    pub id: String,
    pub kind: String,
    pub coverage: Option<f64>,
    /// BRAIN's value score of the field's dataset in this scope.
    pub value_score: Option<f64>,
}

/// One dataset's free fields in a scope.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeDataset {
    pub dataset: String,
    pub name: Option<String>,
    pub fields: Vec<FreeField>,
}

/// Where free (uncounted) simulations are in a scope. BRAIN does not count a simulation whose
/// expression reads only data fields no alpha has used yet (alpha count 0), with the PV1
/// price-and-volume fields always allowed beside them. Building from these lets research run without
/// spending the daily 5,000-simulation budget.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeFieldReport {
    pub scope: String,
    /// Free fields in all.
    pub total: usize,
    /// By dataset, the most free fields first.
    pub by_dataset: Vec<FreeDataset>,
    /// The PV1 price-and-volume fields BRAIN allows beside unused ones (open, close, volume, …).
    pub pv1_support: Vec<String>,
}

/// The scope's fields no alpha has used (free to simulate), grouped by dataset, plus the PV1 support
/// fields allowed beside them. Groups and bookkeeping fields are left out; data fields only.
pub fn free_fields(store: &Store, scope: &pw_store::catalog::ScopeKey) -> pw_store::Result<FreeFieldReport> {
    let fields = store.field_pool(scope)?;
    let names: BTreeMap<String, Option<String>> = store
        .dataset_pool(scope)?
        .into_iter()
        .map(|d| (d.id, d.name))
        .collect();
    let is_data = |f: &pw_store::catalog::PoolField| {
        f.kind.eq_ignore_ascii_case("MATRIX") || f.kind.eq_ignore_ascii_case("VECTOR")
    };
    let pv1_support: Vec<String> = fields
        .iter()
        .filter(|f| f.dataset_id.as_deref() == Some("pv1") && is_data(f))
        .map(|f| f.id.clone())
        .collect();
    let mut by: BTreeMap<String, Vec<FreeField>> = BTreeMap::new();
    for f in &fields {
        // Free only when confirmed unused (alpha count 0, not merely unknown), a data field (not a
        // group), and something to trade on (not a bookkeeping id, flag or timestamp).
        if f.alpha_count != Some(0) || !is_data(f) {
            continue;
        }
        if crate::untapped::not_a_signal(&f.id, f.description.as_deref()).is_some() {
            continue;
        }
        by.entry(f.dataset_id.clone().unwrap_or_else(|| "other".into()))
            .or_default()
            .push(FreeField {
                id: f.id.clone(),
                kind: f.kind.clone(),
                coverage: f.coverage,
                value_score: f.value_score,
            });
    }
    let total: usize = by.values().map(Vec::len).sum();
    let mut by_dataset: Vec<FreeDataset> = by
        .into_iter()
        .map(|(dataset, mut fields)| {
            fields.sort_by(|a, b| {
                b.coverage
                    .unwrap_or(0.0)
                    .total_cmp(&a.coverage.unwrap_or(0.0))
                    .then(a.id.cmp(&b.id))
            });
            FreeDataset {
                name: names.get(&dataset).cloned().flatten(),
                dataset,
                fields,
            }
        })
        .collect();
    by_dataset.sort_by(|a, b| {
        b.fields
            .len()
            .cmp(&a.fields.len())
            .then(a.dataset.cmp(&b.dataset))
    });
    Ok(FreeFieldReport {
        scope: scope.label(),
        total,
        by_dataset,
        pv1_support,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_store::ledger::{NewExpression, NewTrial, Origin, TrialKind};

    #[test]
    fn research_is_placed_in_pyramids_by_the_data_it_uses() {
        let store = Store::open_in_memory().unwrap();
        let usa = pw_store::catalog::ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
        store
            .upsert_fields(
                &usa,
                &[pw_store::catalog::FieldRow::from_brain(&serde_json::json!({
                    "id": "est_eps", "dataset": {"id": "analyst4"}, "type": "MATRIX", "coverage": 0.9
                }))
                .unwrap()],
            )
            .unwrap();
        store
            .upsert_datasets(
                &usa,
                &[pw_store::catalog::DatasetRow::from_brain(&serde_json::json!({
                    "id": "analyst4", "name": "analyst4", "category": {"id": "analyst"}
                }))
                .unwrap()],
            )
            .unwrap();
        for (i, code) in ["rank(est_eps)", "ts_rank(est_eps, 20)", "rank(close)"]
            .iter()
            .enumerate()
        {
            let e = store
                .intern_expression(&NewExpression {
                    canonical_hash: format!("h{i}"),
                    family_hash: format!("f{i}"),
                    canonical_text: code.to_string(),
                    source_text: code.to_string(),
                    ..NewExpression::default()
                })
                .unwrap();
            store
                .record_trial(&NewTrial {
                    hypothesis_id: None,
                    expression_id: e,
                    settings_json: r#"{"region":"USA","delay":1,"universe":"TOP3000"}"#.into(),
                    request_hash: format!("r{i}"),
                    kind: TrialKind::Selection,
                    origin: Origin::Human,
                    parent_trial_id: None,
                    negation_of: None,
                    capsule: serde_json::json!({}),
                })
                .unwrap();
        }
        let map = coverage_map(&store, 30).unwrap();
        assert_eq!(map.simulations, 3);
        assert_eq!(map.placed, 2, "close is in no fetched dataset");
        let cell = map
            .cells
            .iter()
            .find(|c| c.region == "USA" && c.delay == 1 && c.category == "analyst")
            .unwrap();
        assert_eq!((cell.simulated, cell.good), (2, 0));
        assert_eq!(cell.state, "gap", "open, little research, nothing this quarter");
        assert!(map.rows.contains(&("USA".to_string(), 1)));
    }

    /// Free fields: data fields no alpha has used (alpha count 0), grouped by dataset and best
    /// coverage first, with the PV1 support fields listed apart. Used, unknown, group and
    /// bookkeeping fields are left out.
    #[test]
    fn free_fields_are_the_unused_data_fields_plus_pv1_support() {
        let store = Store::open_in_memory().unwrap();
        let usa = pw_store::catalog::ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
        let field = |id: &str, ds: &str, kind: &str, alphas: Option<i64>, cov: f64, desc: &str| {
            let mut v = serde_json::json!({ "id": id, "dataset": {"id": ds}, "type": kind, "coverage": cov });
            if let Some(a) = alphas {
                v["alphaCount"] = serde_json::json!(a);
            }
            if !desc.is_empty() {
                v["description"] = serde_json::json!(desc);
            }
            pw_store::catalog::FieldRow::from_brain(&v).unwrap()
        };
        store
            .upsert_fields(
                &usa,
                &[
                    field("anl4_eps", "analyst4", "MATRIX", Some(0), 0.9, ""),
                    field("anl4_bps", "analyst4", "MATRIX", Some(0), 0.7, ""),
                    field("anl4_target", "analyst4", "MATRIX", Some(120), 0.9, ""),
                    field("anl4_pending", "analyst4", "MATRIX", None, 0.9, ""),
                    field("anl4_sector", "analyst4", "GROUP", Some(0), 0.9, ""),
                    field(
                        "anl4_updated",
                        "analyst4",
                        "MATRIX",
                        Some(0),
                        0.9,
                        "last update timestamp",
                    ),
                    field("close", "pv1", "MATRIX", Some(9000), 1.0, ""),
                ],
            )
            .unwrap();
        store
            .upsert_datasets(
                &usa,
                &[pw_store::catalog::DatasetRow::from_brain(&serde_json::json!({
                    "id": "analyst4", "name": "Analyst estimates", "category": {"id": "analyst"}
                }))
                .unwrap()],
            )
            .unwrap();
        let r = free_fields(&store, &usa).unwrap();
        assert_eq!(r.total, 2, "only the two unused analyst fields");
        assert_eq!(r.by_dataset.len(), 1);
        let d = &r.by_dataset[0];
        assert_eq!(
            (d.dataset.as_str(), d.name.as_deref()),
            ("analyst4", Some("Analyst estimates"))
        );
        assert_eq!(
            d.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["anl4_eps", "anl4_bps"],
            "best coverage first"
        );
        assert_eq!(r.pv1_support, vec!["close".to_string()]);
    }
}
