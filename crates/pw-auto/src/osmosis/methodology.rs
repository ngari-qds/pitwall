use std::collections::{BTreeMap, BTreeSet};

use pw_quant::{Moments, correlation::dated_pearson};
use pw_store::alphas::AlphaFilter;

use super::{AlphaInput, Constraints, Result, Store, WeightedBook};

const CORRELATION_LIMIT: f64 = 0.70;
const MIN_OVERLAP: usize = 60;
const PROVISIONAL_POINTS: u32 = 500;
const PROVISIONAL_BUDGET: u32 = 5_000;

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

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenEvidence {
    pub screened: usize,
    pub eligible: usize,
    pub eligible_missing_pnl: usize,
    pub weak: usize,
    pub missing_metrics: usize,
    pub provisional_eligible: usize,
    pub correlation_rejected: usize,
    pub concentration_rejected: usize,
    pub marginal_rejected: usize,
    pub provisional_selected: Vec<String>,
    pub is_only: bool,
}

pub(super) fn pick(
    store: &Store,
    alphas: &[super::OsmosisAlpha],
    inputs: &[AlphaInput],
    base: &Constraints,
) -> Result<(Vec<AlphaInput>, Vec<String>, ScreenEvidence)> {
    let by_id: BTreeMap<_, _> = inputs.iter().map(|input| (input.id.as_str(), input)).collect();
    let mut eligible = Vec::new();
    let mut provisional = Vec::new();
    let mut evidence = ScreenEvidence {
        screened: alphas.len(), eligible: 0, eligible_missing_pnl: 0, weak: 0, missing_metrics: 0,
        provisional_eligible: 0, correlation_rejected: 0, concentration_rejected: 0, marginal_rejected: 0,
        provisional_selected: Vec::new(),
        is_only: false,
    };
    for alpha in alphas {
        let id = alpha.alpha_id.as_str();
        let input = by_id.get(id).copied();
        let metric = store.alpha_metric(id, "os")?;
        if metric.as_ref().and_then(|m| m.sharpe).is_none() {
            // Only an absent OS Sharpe may use the provisional path. A failing OS score cannot.
            if let Some(input) = input
                && let Some(is_metric) = store.alpha_metric(id, "is")?
                && is_metric.sharpe.is_some_and(|s| s >= 1.2)
            {
                let end = input.os_start.map_or(input.pnl.len(), |start| input.days.partition_point(|day| *day < start));
                let windows: Vec<_> = input.pnl[end.saturating_sub(126)..end].chunks_exact(42)
                    .filter_map(Moments::of).map(|m| m.annual_sharpe()).collect();
                if windows.len() == 3 && windows.iter().all(|s| s.is_finite() && *s > 0.0) {
                    // Rank stability alongside reported IS quality. Unknown turnover gets no
                    // low-turnover bonus and never substitutes for the chronological evidence.
                    let worst = windows.into_iter().fold(f64::INFINITY, f64::min);
                    let sharpe = is_metric.sharpe.filter(|v| v.is_finite()).unwrap_or(0.0);
                    let fitness = is_metric.fitness.filter(|v| v.is_finite()).unwrap_or(0.0).clamp(0.0, 4.0);
                    let turnover = is_metric.turnover.filter(|v| v.is_finite()).unwrap_or(1.0).clamp(0.0, 1.0);
                    let score = (0.60 * worst + 0.25 * sharpe + 0.15 * fitness) / (1.0 + turnover);
                    provisional.push((score, id, input));
                }
            }
        }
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
    evidence.is_only = ranked.is_empty() && !provisional.is_empty();
    provisional.sort_by(|(score_a, id_a, _), (score_b, id_b, _)| score_b.total_cmp(score_a).then_with(|| id_a.cmp(id_b)));
    evidence.provisional_eligible = provisional.len();
    let provisional_ids: BTreeSet<_> = provisional.iter().map(|(_, id, _)| *id).collect();
    ranked.extend(provisional);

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
    let floor = PROVISIONAL_POINTS.max(base.min_points);
    for (_, id, candidate) in ranked {
        let provisional = provisional_ids.contains(id);
        let provisional_count = evidence.provisional_selected.len();
        let confirmed_count = selected.len() - provisional_count;
        let max_confirmed = (base.max_weight.min(1.0) * f64::from(constraints(base).total_points)).floor() as usize;
        let ready = selected.len() >= needed && confirmed_count * max_confirmed >= constraints(base).total_points as usize - provisional_count * floor as usize;
        if selected.len() >= (constraints(base).total_points / base.min_points.max(1)) as usize { break; }
        if provisional && !evidence.is_only && (confirmed_count == 0 || (provisional_count + 1) * floor as usize > PROVISIONAL_BUDGET as usize || floor != PROVISIONAL_POINTS) { continue; }
        if selected.iter().any(|other| !dated_pearson(&candidate.days, &candidate.pnl, &other.days, &other.pnl, Some(504))
            .is_some_and(|p| p.observations >= MIN_OVERLAP && p.rho.abs() <= CORRELATION_LIMIT)) {
            evidence.correlation_rejected += 1;
            continue;
        }
        let Some(row) = metadata.get(candidate.id.as_str()) else { continue; };
        let family = row.family_hash.clone().unwrap_or_else(|| [row.code.as_deref(), row.selection.as_deref(), row.combo.as_deref()].into_iter().flatten().map(|p| p.split_whitespace().collect::<String>()).collect::<Vec<_>>().join("\n"));
        if !family.is_empty() && families.contains(&family) {
            evidence.concentration_rejected += 1;
            continue;
        }
        let identifiers: BTreeSet<_> = [row.code.as_deref(), row.selection.as_deref(), row.combo.as_deref()].into_iter().flatten()
            .flat_map(pw_store::intel::code_identifiers).collect();
        let datasets: BTreeSet<_> = store.fields_described(&identifiers.into_iter().collect::<Vec<_>>())?.into_iter()
            .filter(|field| !field.kind.as_deref().is_some_and(|kind| kind.eq_ignore_ascii_case("GROUP")))
            .filter_map(|field| field.dataset_id).collect();
        let cap = dataset_limit.max((selected.len() + 1).div_ceil(3));
        if datasets.iter().any(|d| dataset_counts.get(d).copied().unwrap_or(0) >= cap) {
            evidence.concentration_rejected += 1;
            continue;
        }
        if ready && !diversifies(&selected, candidate, &evidence.provisional_selected, provisional) {
            evidence.marginal_rejected += 1;
            continue;
        }
        if !family.is_empty() { families.insert(family); }
        for d in datasets { *dataset_counts.entry(d).or_default() += 1; }
        selected.push(candidate.clone());
        if provisional { evidence.provisional_selected.push(id.to_owned()); }
    }
    let selected_count = selected.len();
    Ok((selected, vec![
        format!("Pitwall eligibility screen: {} of {} pass with observed metrics. {} lack required OS metrics, {} miss the Sharpe rules and {} of the passing alphas still need daily PnL for correlation.", evidence.eligible, evidence.screened, evidence.missing_metrics, evidence.weak, evidence.eligible_missing_pnl),
        format!("{selected_count} selected with a feasible floor of {needed}. Rejections: {} correlation or overlap, {} family or dataset concentration, {} marginal portfolio evidence. Pairwise |correlation| ≤ {CORRELATION_LIMIT:.2}.", evidence.correlation_rejected, evidence.concentration_rejected, evidence.marginal_rejected),
        if evidence.is_only {
            format!("IS-only proposal: {} of {} eligible candidates, equally weighted after correlation and concentration screening. Each passed three positive 42-day IS blocks. Review this lower-evidence book before applying.", evidence.provisional_selected.len(), evidence.provisional_eligible)
        } else {
            format!("{} of {} provisional IS candidates selected at {PROVISIONAL_POINTS} points each, up to {PROVISIONAL_BUDGET} per scope. Three positive 42-day IS blocks support stability screening.", evidence.provisional_selected.len(), evidence.provisional_eligible)
        },
    ], evidence))
}

fn diversifies(core: &[AlphaInput], candidate: &AlphaInput, provisional: &[String], candidate_is: bool) -> bool {
    let confirmed = core.len() - provisional.len();
    let reserve = f64::from(PROVISIONAL_POINTS) / 100_000.0;
    let remainder = 1.0 - reserve * provisional.len() as f64;
    let next_remainder = remainder - if candidate_is { reserve } else { 0.0 };
    let next_confirmed = confirmed + usize::from(!candidate_is);
    let before: Vec<_> = core.iter().map(|item| {
        let weight = if provisional.contains(&item.id) { reserve } else { remainder / confirmed as f64 };
        (item.id.clone(), weight)
    }).collect();
    let members = core.iter().map(|item| {
        (item, if provisional.contains(&item.id) { reserve } else { next_remainder / next_confirmed as f64 })
    }).chain(std::iter::once((candidate, if candidate_is { reserve } else { next_remainder / next_confirmed as f64 }))).collect();
    let book = WeightedBook { members };
    let rows = book.days(126, i32::MIN);
    if rows.len() < 126 { return false; }
    rows.chunks_exact(63).all(|block| {
        let old: Vec<_> = block.iter().map(|row| before.iter().zip(row).map(|((_, w), x)| w * x).sum()).collect();
        let new: Vec<_> = block.iter().map(|row| book.weighted(row)).collect();
        let (Some(old), Some(new)) = (Moments::of(&old), Moments::of(&new)) else { return false; };
        let gain = new.annual_sharpe() - old.annual_sharpe();
        (gain > 0.0 && new.std <= old.std * 1.005) || (new.std < old.std && gain >= -0.02)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_quant::osmosis::{Allocation, Diagnostics, Method};

    #[test]
    fn diverse_is_only_scope_can_fill_all_points() {
        let store = Store::open_in_memory().unwrap();
        let mut eligible = Vec::new();
        let mut inputs = Vec::new();
        for i in 1..=12 {
            let id = format!("IS{i}");
            let alpha = serde_json::from_value(serde_json::json!({
                "id": id, "type": "REGULAR", "status": "ACTIVE",
                "settings": pw_brain::Settings::usa_default(),
                "regular": {"code": format!("rank(field_{i})")},
                "is": {"sharpe": 1.8, "fitness": 1.3, "turnover": 0.2}
            })).unwrap();
            store.upsert_alpha(&alpha, None).unwrap();
            eligible.push(super::super::OsmosisAlpha {
                alpha_id: id.clone(), os_start: None, sharpe: Some(1.8), turnover: Some(0.2),
                investability_ratio: None, current_points: None, has_pnl: true, kind: "REGULAR".into(),
            });
            inputs.push(AlphaInput { id, days: (0..126).collect(),
                pnl: (0..126).map(|day| 0.2 + (std::f64::consts::TAU * f64::from(day * i) / 42.0).sin()).collect(),
                os_start: None, os_sharpe: None, is_sharpe: Some(1.8), turnover: Some(0.2), investability_ratio: None,
            });
        }
        let rules = constraints(&Constraints::default());
        let (selected, _, evidence) = pick(&store, &eligible, &inputs, &rules).unwrap();
        assert!(evidence.is_only);
        assert_eq!(selected.len(), 12);
        let mut allocation = pw_quant::osmosis::allocate(&selected, &Method::EqualWeight, &rules).unwrap();
        cap_provisional(&mut allocation, &evidence, &rules).unwrap();
        assert_eq!(allocation.points.iter().map(|(_, points)| points).sum::<u32>(), 100_000);
    }

    #[test]
    fn provisional_points_do_not_receive_the_core_equal_weight() {
        let mut allocation = Allocation {
            method: Method::EqualWeight,
            weights: Vec::new(),
            points: (0..10).map(|i| (i.to_string(), 10_000)).collect(),
            diagnostics: Diagnostics::default(),
        };
        let screen = ScreenEvidence {
            screened: 10, eligible: 8, eligible_missing_pnl: 0, weak: 0, missing_metrics: 2,
            provisional_selected: vec!["8".into(), "9".into()],
            is_only: false,
            provisional_eligible: 2, correlation_rejected: 0, concentration_rejected: 0, marginal_rejected: 0,
        };
        cap_provisional(&mut allocation, &screen, &Constraints::default()).unwrap();
        assert_eq!(allocation.points.iter().map(|(_, n)| n).sum::<u32>(), 100_000);
        assert_eq!(allocation.points[8].1, PROVISIONAL_POINTS);
        assert_eq!(allocation.points[9].1, PROVISIONAL_POINTS);
        let rules = Constraints { max_weight: 0.1, ..Constraints::default() };
        assert!(cap_provisional(&mut allocation, &screen, &rules).is_err());
    }
}

pub(super) fn cap_provisional(
    allocation: &mut pw_quant::osmosis::Allocation,
    screen: &ScreenEvidence,
    rules: &Constraints,
) -> std::result::Result<(), String> {
    if screen.is_only || screen.provisional_selected.is_empty() { return Ok(()); }
    let provisional = |id: &str| screen.provisional_selected.iter().any(|candidate| candidate == id);
    let n = allocation.points.iter().filter(|(id, _)| provisional(id)).count();
    let confirmed = allocation.points.len() - n;
    if confirmed == 0 { return Err("A provisional allocation requires an OS-qualified core.".into()); }
    let remaining = rules.total_points - n as u32 * PROVISIONAL_POINTS;
    let equal = remaining / confirmed as u32;
    let mut extra = remaining % confirmed as u32;
    for (id, points) in &mut allocation.points {
        *points = if provisional(id) { PROVISIONAL_POINTS } else {
            let plus = u32::from(extra > 0);
            extra -= plus;
            equal + plus
        };
        if *points < rules.min_points || f64::from(*points) > rules.max_weight * f64::from(rules.total_points) + 1e-8 {
            return Err("The OS-qualified core cannot absorb the remaining points within the scope caps.".into());
        }
    }
    allocation.weights = allocation.points.iter().map(|(id, p)| (id.clone(), f64::from(*p) / f64::from(rules.total_points))).collect();
    Ok(())
}

/// Fits one 500-point transfer and checks it on a later, disjoint block.
pub(super) fn small_reallocation(
    inputs: &[AlphaInput], base: &pw_quant::osmosis::Allocation, rules: &Constraints, screen: &ScreenEvidence,
) -> Option<pw_quant::osmosis::Allocation> {
    let book = WeightedBook::new(inputs, &base.weights)?;
    let rows = book.days(504, i32::MIN);
    if rows.len() < 189 { return None; }
    let split = rows.len() - 63;
    let portfolio: Vec<_> = rows.iter().map(|r| book.weighted(r)).collect();
    let base_fit = Moments::of(&portfolio[..split])?;
    let base_test = Moments::of(&portfolio[split..])?;
    let lambda = 1.0 / base_fit.std.max(1e-9);
    let transfer = 500;
    let shift = f64::from(transfer) / f64::from(rules.total_points);
    let cap = (rules.max_weight * f64::from(rules.total_points)).floor() as u32;
    let tail = |values: &[f64]| {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let k = sorted.len().div_ceil(20);
        sorted[..k].iter().sum::<f64>() / k as f64
    };
    let variance = |samples: &[f64]| Moments::of(samples).map_or(0.0, |m| m.std.powi(2));
    let variances: Vec<_> = (0..book.members.len()).map(|i| variance(&rows[..split].iter().map(|row| row[i]).collect::<Vec<_>>())).collect();
    let diagonal = |points: &[(String, u32)]| points.iter().zip(&variances).map(|((_, p), v)| (f64::from(*p) / f64::from(rules.total_points)).powi(2) * v).sum::<f64>();
    let objective = |m: &Moments, points: &[(String, u32)]| m.mean - lambda * (0.8 * m.std.powi(2) + 0.2 * diagonal(points));
    let mut best = None;
    let mut best_score = objective(&base_fit, &base.points);
    for (from, (source, before)) in base.points.iter().enumerate() {
        if *before < rules.min_points + transfer || screen.provisional_selected.contains(source) { continue; }
        for (to, (target, after)) in base.points.iter().enumerate() {
            if from == to || after + transfer > cap || screen.provisional_selected.contains(target) { continue; }
            let fit: Vec<_> = rows[..split].iter().zip(&portfolio).map(|(row, p)| p + shift * (row[to] - row[from])).collect();
            let Some(metrics) = Moments::of(&fit) else { continue; };
            let mut points = base.points.clone();
            points[from].1 -= transfer;
            points[to].1 += transfer;
            let score = objective(&metrics, &points);
            if score > best_score {
                best_score = score;
                best = Some((from, to, points, metrics.annual_sharpe()));
            }
        }
    }
    let (from, to, points, fit_sharpe) = best?;
    let test: Vec<_> = rows[split..].iter().zip(&portfolio[split..]).map(|(row, p)| p + shift * (row[to] - row[from])).collect();
    let performance = Moments::of(&test)?;
    if performance.std >= base_test.std || performance.annual_sharpe() < base_test.annual_sharpe() || tail(&test) < tail(&portfolio[split..]) {
        return None;
    }
    let mut allocation = base.clone();
    allocation.weights = points.iter().map(|(id, p)| (id.clone(), f64::from(*p) / f64::from(rules.total_points))).collect();
    allocation.points = points;
    allocation.diagnostics.fit_sharpe = Some(fit_sharpe);
    allocation.diagnostics.test_sharpe = Some(performance.annual_sharpe());
    allocation.diagnostics.baseline_test_sharpe = Some(base_test.annual_sharpe());
    allocation.diagnostics.notes.push(format!("500 points moved on the fixed roster. Final 63 shared days: daily PnL SD {:.3} → {:.3}; worst 5% mean PnL {:.3} → {:.3}.", base_test.std, performance.std, tail(&portfolio[split..]), tail(&test)));
    Some(allocation)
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
