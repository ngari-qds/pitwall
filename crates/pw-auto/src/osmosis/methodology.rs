use std::collections::{BTreeMap, BTreeSet};

use pw_quant::{Moments, correlation::dated_pearson};
use pw_store::alphas::AlphaFilter;

use super::{AlphaInput, Constraints, Result, Store, WeightedBook};

const CORRELATION_LIMIT: f64 = 0.70;
const MIN_OVERLAP: usize = 60;

pub(super) fn constraints(base: &Constraints) -> Constraints {
    Constraints {
        total_points: Constraints::default().total_points,
        min_alphas: base.min_alphas.max(Constraints::default().min_alphas),
        max_alphas: None,
        min_investability: 0.0,
        prune_drawdown_corr: None,
        ..base.clone()
    }
}

fn percentile(sorted: &[f64], value: f64) -> f64 {
    let first = sorted.partition_point(|x| *x < value);
    let last = sorted.partition_point(|x| *x <= value);
    (first + last) as f64 / (2.0 * sorted.len() as f64)
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenEvidence {
    pub screened: usize,
    pub eligible: usize,
    pub eligible_missing_pnl: usize,
    pub weak: usize,
    pub missing_metrics: usize,
}

pub(super) fn pick(
    store: &Store,
    alphas: &[super::OsmosisAlpha],
    inputs: &[AlphaInput],
    base: &Constraints,
) -> Result<(Vec<AlphaInput>, Vec<String>, ScreenEvidence)> {
    let by_id: BTreeMap<_, _> = inputs.iter().map(|input| (input.id.as_str(), input)).collect();
    let mut eligible = Vec::new();
    let mut evidence = ScreenEvidence {
        screened: alphas.len(), eligible: 0, eligible_missing_pnl: 0, weak: 0, missing_metrics: 0,
    };
    for alpha in alphas {
        let id = alpha.alpha_id.as_str();
        let input = by_id.get(id).copied();
        let metric = store.alpha_metric(id, "os")?;
        let Some((overall, [margin, returns, low_turnover])) = metric.and_then(|m| {
            Some((m.sharpe?, [m.margin?, m.returns?, -m.turnover?]))
        }).filter(|(s, factors)| s.is_finite() && factors.iter().all(|x| x.is_finite())) else {
            evidence.missing_metrics += 1;
            continue;
        };
        let os = input.and_then(|input| {
            let start = input.os_start?;
            Some(&input.pnl[input.days.partition_point(|day| *day < start)..])
        }).unwrap_or_default();
        let trailing = |n| Moments::of(&os[os.len().saturating_sub(n)..]).map(|m| m.annual_sharpe());
        if overall < 1.2 || (os.len() >= 125 && trailing(60).is_some_and(|s| s < 0.0) && trailing(125).is_some_and(|s| s < 0.0)) {
            evidence.weak += 1;
            continue;
        }
        evidence.eligible += 1;
        evidence.eligible_missing_pnl += usize::from(input.is_none());
        eligible.push((id, input, [margin, returns, low_turnover]));
    }

    let mut distributions: [Vec<f64>; 3] = std::array::from_fn(|i| eligible.iter().map(|(_, _, factors)| factors[i]).collect());
    for distribution in &mut distributions { distribution.sort_by(f64::total_cmp); }
    let mut ranked: Vec<_> = eligible.into_iter().filter_map(|(id, input, factors)| {
        let input = input?;
        let weight = [0.60, 0.25, 0.15];
        let score: f64 = (0..3).map(|i| weight[i] * percentile(&distributions[i], factors[i])).sum();
        Some((score, id, input))
    }).collect();
    ranked.sort_by(|(score_a, id_a, _), (score_b, id_b, _)| score_b.total_cmp(score_a).then_with(|| id_a.cmp(id_b)));

    let rows = if ranked.is_empty() { Vec::new() } else {
        store.alphas(&AlphaFilter {
            ids: Some(ranked.iter().map(|(_, id, _)| (*id).to_owned()).collect()),
            limit: Some(10_000),
            ..AlphaFilter::default()
        })?
    };
    let metadata: BTreeMap<_, _> = rows.iter().map(|a| (a.alpha_id.as_str(), a)).collect();
    let needed = constraints(base).min_alphas.max((1.0 / base.max_weight.max(0.01)).ceil() as usize);
    let dataset_limit = needed.div_ceil(3);
    let mut selected: Vec<AlphaInput> = Vec::new();
    let mut families = BTreeSet::new();
    let mut dataset_counts = BTreeMap::<String, usize>::new();
    for (_, _, candidate) in ranked {
        if selected.len() >= needed { break; }
        if selected.iter().any(|other| !dated_pearson(&candidate.days, &candidate.pnl, &other.days, &other.pnl, Some(504))
            .is_some_and(|p| p.observations >= MIN_OVERLAP && p.rho.abs() <= CORRELATION_LIMIT)) { continue; }
        let Some(row) = metadata.get(candidate.id.as_str()) else { continue; };
        let family = row.family_hash.clone().unwrap_or_else(|| [row.code.as_deref(), row.selection.as_deref(), row.combo.as_deref()].into_iter().flatten().map(|p| p.split_whitespace().collect::<String>()).collect::<Vec<_>>().join("\n"));
        if !family.is_empty() && families.contains(&family) { continue; }
        let identifiers: BTreeSet<_> = [row.code.as_deref(), row.selection.as_deref(), row.combo.as_deref()].into_iter().flatten()
            .flat_map(pw_store::intel::code_identifiers).collect();
        let datasets: BTreeSet<_> = store.fields_described(&identifiers.into_iter().collect::<Vec<_>>())?.into_iter()
            .filter(|field| !field.kind.as_deref().is_some_and(|kind| kind.eq_ignore_ascii_case("GROUP")))
            .filter_map(|field| field.dataset_id).collect();
        if datasets.iter().any(|d| dataset_counts.get(d).copied().unwrap_or(0) >= dataset_limit) { continue; }
        if !family.is_empty() { families.insert(family); }
        for d in datasets { *dataset_counts.entry(d).or_default() += 1; }
        selected.push(candidate.clone());
    }
    Ok((selected, vec![
        format!("November screen: {} of {} pass with observed metrics. {} lack required OS metrics, {} miss the Sharpe rules and {} of the passing alphas still need daily PnL for correlation.", evidence.eligible, evidence.screened, evidence.missing_metrics, evidence.weak, evidence.eligible_missing_pnl),
        format!("Compact target: {needed} alphas. At most one per known formula family and {dataset_limit} per known dataset. Pairwise |correlation| ≤ {CORRELATION_LIMIT:.2} with ≥ {MIN_OVERLAP} aligned days. SuperAlpha component datasets may be unknown."),
        "A missing recent OS window is permitted with a qualifying overall OS summary. Missing summary factors are excluded. Formula and dataset caps reconstruct thresholds absent from the source.".into(),
    ], evidence))
}

pub(super) fn stress(inputs: &[AlphaInput], points: &[(String, u32)]) -> Vec<String> {
    let weights: Vec<_> = points.iter().map(|(id, p)| (id.clone(), f64::from(*p))).collect();
    let Some(book) = WeightedBook::new(inputs, &weights) else { return Vec::new(); };
    let rows = book.days(504, i32::MIN);
    let average_variance = |from: usize, until: usize| -> f64 {
        let columns = book.members.len();
        (0..columns).filter_map(|i| {
            let pnl: Vec<_> = rows[from..until].iter().map(|r| r[i]).collect();
            Moments::of(&pnl).map(|m| m.std.powi(2))
        }).sum::<f64>() / columns as f64
    };
    let (mut low, mut high) = (Vec::new(), Vec::new());
    for day in 126..rows.len() {
        let long = average_variance(day - 126, day);
        if long <= 0.0 { continue; }
        let ratio = average_variance(day - 20, day) / long;
        if ratio < 0.80 { low.push(book.weighted(&rows[day])); }
        if ratio > 1.25 { high.push(book.weighted(&rows[day])); }
    }
    let summarize = |values: &[f64]| Moments::of(values).map_or_else(|| "insufficient data".to_owned(), |m| format!("daily PnL SD {:.2} over {} days", m.std, m.n));
    vec![format!("Prior-day 20/126 average variance regimes on {} common days: low {}; high {}.", rows.len(), summarize(&low), summarize(&high))]
}
