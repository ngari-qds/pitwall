//! What worked, per region and data category: the operator changes that improved an alpha, learned
//! from the research ledger by comparing each simulated offspring with its parent. It is a record,
//! not a guarantee — a place to start from when working a category or a pyramid, and a dataset a
//! model could be trained on (knowledge of what has and has not helped).

use std::collections::BTreeMap;

use pw_fx::{Catalog, CheckOptions};
use pw_store::Store;
use pw_store::ledger::OffspringPair;
use serde::Serialize;

/// The metrics a change is judged on, and whether a higher value is better (turnover and drawdown
/// are better lower).
const METRICS: &[(&str, bool)] = &[
    ("sharpe", true),
    ("fitness", true),
    ("returns", true),
    ("turnover", false),
    ("drawdown", false),
];

/// How many offspring-parent pairs to read at most.
const MAX_PAIRS: u32 = 5_000;

/// The running tally per (region, category, from operator, to operator, metric).
#[derive(Default)]
struct Cell {
    wins: u32,
    trials: u32,
    gain_sum: f64,
    losses: u32,
    loss_sum: f64,
}
type Tally = BTreeMap<(String, String, String, String, &'static str), Cell>;

/// One operator change and how a metric moved when it was made, in a region and data category. Used
/// both for what helped (`wins`, `avg_gain` the average improvement) and for what hurt (`wins` then
/// counts how often it made the metric worse and `avg_gain` is the average size of that harm).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorWin {
    pub region: String,
    pub category: String,
    /// The operator replaced (`(added)` when the change only added one).
    pub from_op: String,
    /// The operator brought in.
    pub to_op: String,
    pub metric: String,
    /// How often the change moved the metric the way this list is about, out of how often it was tried.
    pub wins: u32,
    pub trials: u32,
    /// Average size of the move over the times it did (improvement for `wins`, harm for `harms`).
    pub avg_gain: f64,
}

/// What the ledger has taught about operator changes in a region (or all regions): what has helped
/// and what has hurt, so the record holds both sides of every modification.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Learnings {
    pub region: Option<String>,
    pub days: u32,
    /// Offspring-parent pairs read.
    pub pairs: usize,
    /// The changes that have helped, best win rate first.
    pub wins: Vec<OperatorWin>,
    /// The changes that have hurt more often than they helped, worst first — what to avoid.
    pub harms: Vec<OperatorWin>,
}

/// The operators an expression calls and the data categories it reads, by the compiler.
fn anatomy(expr: &str, catalog: &dyn Catalog) -> (Vec<String>, Vec<String>) {
    let report = pw_fx::check(expr, catalog, &CheckOptions::default());
    match report.analysis {
        Some(a) => (a.calls.into_keys().collect(), a.categories),
        None => (Vec::new(), Vec::new()),
    }
}

/// What has worked in `region` (or every region when `None`) over the last `days` days: operator
/// changes that improved a metric, by data category, best win rate first.
pub fn learnings(
    store: &Store,
    catalog: &dyn Catalog,
    region: Option<&str>,
    days: u32,
) -> pw_store::Result<Learnings> {
    let days = days.clamp(1, 3_650);
    let since = pw_store::now_ms() - i64::from(days) * 86_400_000;
    let pairs = store.offspring_pairs(region, since, MAX_PAIRS)?;
    let (wins, harms) = tally_both(&pairs, catalog);
    Ok(Learnings {
        region: region.map(str::to_string),
        days,
        pairs: pairs.len(),
        wins,
        harms,
    })
}

/// The operator-change wins in a set of offspring-parent pairs, best win rate first (what helped).
pub fn tally(pairs: &[OffspringPair], catalog: &dyn Catalog) -> Vec<OperatorWin> {
    tally_both(pairs, catalog).0
}

/// Both sides of every operator change in a set of pairs: `(wins, harms)`. A win improved the metric;
/// a harm made it worse more often than it helped (tried at least twice), so the record holds what to
/// reach for and what to avoid.
pub fn tally_both(pairs: &[OffspringPair], catalog: &dyn Catalog) -> (Vec<OperatorWin>, Vec<OperatorWin>) {
    let mut tally: Tally = BTreeMap::new();
    for p in pairs {
        let (p_ops, _) = anatomy(&p.parent_expr, catalog);
        let (c_ops, c_cats) = anatomy(&p.child_expr, catalog);
        let added: Vec<&String> = c_ops.iter().filter(|o| !p_ops.contains(o)).collect();
        let removed: Vec<&String> = p_ops.iter().filter(|o| !c_ops.contains(o)).collect();
        // A clean single swap (one operator in); a multi-operator change is too noisy to credit.
        if added.len() != 1 {
            continue;
        }
        let to_op = added[0].clone();
        let from_op = match removed.as_slice() {
            [one] => (*one).clone(),
            _ => "(added)".to_string(),
        };
        let category = c_cats.first().cloned().unwrap_or_else(|| "other".into());
        for (metric, up) in METRICS {
            let (pv, cv) = match *metric {
                "sharpe" => (p.parent.sharpe, p.child.sharpe),
                "fitness" => (p.parent.fitness, p.child.fitness),
                "returns" => (p.parent.returns, p.child.returns),
                "turnover" => (p.parent.turnover, p.child.turnover),
                "drawdown" => (p.parent.drawdown.map(f64::abs), p.child.drawdown.map(f64::abs)),
                _ => (None, None),
            };
            let (Some(pv), Some(cv)) = (pv, cv) else { continue };
            let gain = if *up { cv - pv } else { pv - cv };
            let e = tally
                .entry((
                    p.region.clone(),
                    category.clone(),
                    from_op.clone(),
                    to_op.clone(),
                    metric,
                ))
                .or_default();
            e.trials += 1;
            if gain > 1e-9 {
                e.wins += 1;
                e.gain_sum += gain;
            } else if gain < -1e-9 {
                e.losses += 1;
                e.loss_sum += -gain;
            }
        }
    }
    let mut wins: Vec<OperatorWin> = Vec::new();
    let mut harms: Vec<OperatorWin> = Vec::new();
    for ((region, category, from_op, to_op, metric), c) in tally {
        if c.wins > 0 {
            wins.push(OperatorWin {
                region: region.clone(),
                category: category.clone(),
                from_op: from_op.clone(),
                to_op: to_op.clone(),
                metric: metric.to_string(),
                avg_gain: c.gain_sum / f64::from(c.wins),
                wins: c.wins,
                trials: c.trials,
            });
        }
        // A harm: it hurt the metric more often than it helped, and was tried at least twice.
        if c.losses > c.wins && c.trials >= 2 {
            harms.push(OperatorWin {
                region,
                category,
                from_op,
                to_op,
                metric: metric.to_string(),
                avg_gain: c.loss_sum / f64::from(c.losses.max(1)),
                wins: c.losses,
                trials: c.trials,
            });
        }
    }
    // Wins: higher win rate, then more wins, then a bigger average gain. Harms: higher harm rate first.
    let rate = |w: &OperatorWin| f64::from(w.wins) / f64::from(w.trials.max(1));
    let best = |a: &OperatorWin, b: &OperatorWin| {
        rate(b)
            .total_cmp(&rate(a))
            .then(b.wins.cmp(&a.wins))
            .then(b.avg_gain.total_cmp(&a.avg_gain))
    };
    wins.sort_by(&best);
    harms.sort_by(&best);
    wins.truncate(200);
    harms.truncate(200);
    (wins, harms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> pw_fx::MemoryCatalog {
        use pw_fx::catalog::Scope;
        let mut c = pw_fx::MemoryCatalog::default();
        for o in crate::opref::reference().values() {
            let scopes: Vec<Scope> = o.scopes.iter().filter_map(|s| Scope::from_brain(s)).collect();
            let def = o.definition.lines().next().unwrap_or(&o.definition);
            c.add_named_operator(&o.name, def, &scopes, Some(&o.category));
        }
        c.add_field(pw_fx::FieldInfo {
            id: "close".into(),
            kind: pw_fx::FieldKind::Matrix,
            dataset: Some("pv1".into()),
            category: Some("pv".into()),
        });
        c
    }

    fn metrics(sharpe: f64) -> pw_store::alphas::Metrics {
        pw_store::alphas::Metrics {
            sharpe: Some(sharpe),
            fitness: Some(1.0),
            ..Default::default()
        }
    }

    fn pair(region: &str, parent: &str, child: &str, ps: f64, cs: f64) -> OffspringPair {
        OffspringPair {
            region: region.into(),
            delay: 1,
            parent_expr: parent.into(),
            child_expr: child.into(),
            parent: metrics(ps),
            child: metrics(cs),
        }
    }

    #[test]
    fn operator_changes_that_improved_a_metric_are_learned_per_region() {
        let cat = catalog();
        // In USA, swapping ts_mean → ts_rank improved Sharpe twice; in EUR it hurt it twice.
        let pairs = vec![
            pair("USA", "ts_mean(close, 5)", "ts_rank(close, 5)", 1.0, 1.6),
            pair("USA", "ts_mean(close, 10)", "ts_rank(close, 10)", 1.2, 1.5),
            pair("EUR", "ts_mean(close, 5)", "ts_rank(close, 5)", 1.4, 1.1),
            pair("EUR", "ts_mean(close, 10)", "ts_rank(close, 10)", 1.5, 1.2),
        ];
        let (wins, harms) = tally_both(&pairs, &cat);
        let sharpe_win = wins
            .iter()
            .find(|w| {
                w.region == "USA" && w.metric == "sharpe" && w.to_op == "ts_rank" && w.from_op == "ts_mean"
            })
            .expect("the ts_mean → ts_rank Sharpe win in USA");
        assert_eq!((sharpe_win.wins, sharpe_win.trials), (2, 2));
        assert!(sharpe_win.avg_gain > 0.0);
        // The EUR change hurt Sharpe, so it is not a win there…
        assert!(
            !wins.iter().any(|w| w.region == "EUR" && w.metric == "sharpe"),
            "a change that hurt the metric is not a win: {wins:?}"
        );
        // …and it is recorded as a harm, with the average size of the deterioration.
        let harm = harms
            .iter()
            .find(|w| w.region == "EUR" && w.metric == "sharpe" && w.to_op == "ts_rank")
            .expect("the ts_mean → ts_rank Sharpe harm in EUR");
        assert_eq!((harm.wins, harm.trials), (2, 2));
        assert!((harm.avg_gain - 0.3).abs() < 1e-6, "avg harm {}", harm.avg_gain);
        assert!(
            !harms.iter().any(|w| w.region == "USA"),
            "USA change helped, not a harm"
        );
    }
}
