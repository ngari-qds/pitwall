//! Monthly AQP selections from the account's existing research record.

use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::series::{Series, day_number};
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

pub const MONTHLY_TARGET: usize = 3;

pub fn is_aqp_tag(tag: &str) -> bool {
    tag.get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("AQP"))
        && tag.len() == 9
        && tag.as_bytes()[3..].iter().all(u8::is_ascii_digit)
        && tag[7..]
            .parse::<u8>()
            .is_ok_and(|month| (1..=12).contains(&month))
}

pub fn allocated_before(store: &Store, alpha_id: &str) -> pw_store::Result<bool> {
    Ok(store.meta(&format!("aqp.alpha.{alpha_id}"))?.is_some())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub alpha_id: String,
    pub name: Option<String>,
    pub sharpe: f64,
    pub sample: &'static str,
    pub max_overlap: Option<f64>,
    pub aligned_days: usize,
    pub holdout_gain: f64,
    pub earlier_gain: f64,
    pub turnover: Option<f64>,
    pub datasets: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub event_id: String,
    pub allocated: usize,
    pub candidates: Vec<Candidate>,
    pub book_size: usize,
    pub book_missing_history: usize,
    pub unlabeled_os: usize,
    pub missing_candidate_history: usize,
}

/// The sample is standardized using only its earlier slice. The final 63 common
/// trading days are scored with those same scales.
fn profile(days: &[i32], values: &[f64]) -> Option<BTreeMap<i32, f64>> {
    let first = values.len().saturating_sub(315);
    let train_end = values.len().checked_sub(63)?;
    if train_end < first + 63 { return None; }
    let fit = &values[first..train_end];
    let mean = fit.iter().sum::<f64>() / fit.len() as f64;
    let vol = (fit.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / fit.len() as f64).sqrt();
    (vol > 0.0 && vol.is_finite()).then(|| days[first..].iter().copied()
        .zip(values[first..].iter().map(|v| v / vol)).collect())
}

fn utility(pnl: &[f64]) -> f64 {
    let n = pnl.len() as f64;
    let mean = pnl.iter().sum::<f64>() / n;
    let vol = (pnl.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
    let mut equity: f64 = 0.0;
    let mut peak: f64 = 0.0;
    let mut drawdown: f64 = 0.0;
    for value in pnl {
        equity += value;
        peak = peak.max(equity);
        drawdown = drawdown.max(peak - equity);
    }
    // Common regularization keeps a short low-vol slice from winning by division.
    252_f64.sqrt() * (mean - 0.12 * drawdown / n) / vol.hypot(0.25)
}

type Profile = BTreeMap<i32, f64>;

fn contribution(candidate: &Profile, book: &[&Profile]) -> Option<(usize, f64, f64, Option<f64>)> {
    let quorum = (book.len() * 4).div_ceil(5);
    let aligned: Vec<_> = candidate.iter().filter_map(|(day, value)| {
        let known: Vec<_> = book.iter().filter_map(|series| series.get(day)).copied().collect();
        (known.len() >= quorum).then(|| {
            let baseline = known.iter().sum::<f64>() / known.len().max(1) as f64;
            let slots = known.len() as f64;
            (baseline, (baseline * slots + value) / (slots + 1.0), *value)
        })
    }).collect();
    if aligned.len() < 126 { return None; }
    let split = aligned.len() - 63;
    let gain = |rows: &[(f64, f64, f64)]| {
        let old: Vec<_> = rows.iter().map(|(old, _, _)| *old).collect();
        let new: Vec<_> = rows.iter().map(|(_, new, _)| *new).collect();
        utility(&new) - utility(&old)
    };
    let correlation = (!book.is_empty()).then(|| {
        let old: Vec<_> = aligned.iter().map(|row| row.0).collect();
        let individual: Vec<_> = aligned.iter().map(|row| row.2).collect();
        pw_quant::correlation::pearson(&old, &individual).map(|c| c.rho * old.len() as f64 / (old.len() as f64 + 30.0))
    }).flatten();
    Some((aligned.len(), gain(&aligned[..split]), gain(&aligned[split..]), correlation))
}

pub fn plan(store: &Store, event_id: &str, allocated: usize) -> pw_store::Result<Plan> {
    let rows = store.alphas(&AlphaFilter {
        status: Some("ACTIVE".into()), kind: Some("REGULAR".into()), region: Some("USA".into()),
        limit: Some(u32::MAX), ..Default::default()
    })?;
    let mut ranked = Vec::new();
    let mut book_rows = Vec::new();
    for alpha in rows {
        if alpha.tags.iter().any(|tag| is_aqp_tag(tag)) || allocated_before(store, &alpha.alpha_id)? {
            book_rows.push(alpha);
            continue;
        }
        let os = store.alpha_metric(&alpha.alpha_id, "os")?.and_then(|stats| stats.sharpe);
        let is = alpha.is.as_ref().and_then(|stats| stats.sharpe);
        if let Some(sharpe) = os.or(is).filter(|v| v.is_finite() && *v > 0.0) {
            ranked.push((alpha, sharpe, os.is_some()));
        }
    }
    ranked.sort_by(|(a, x, x_os), (b, y, y_os)| {
        (y * if *y_os { 1.0 } else { 0.5 }).total_cmp(&(x * if *x_os { 1.0 } else { 0.5 }))
            .then_with(|| a.alpha_id.cmp(&b.alpha_id))
    });
    ranked.truncate(160);
    let ids: Vec<_> = ranked.iter().map(|(a, _, _)| a.alpha_id.clone())
        .chain(book_rows.iter().map(|a| a.alpha_id.clone())).collect();
    let mut histories: HashMap<String, Series> = store.series_many(&ids, pw_sync::pnl::PNL)?.into_iter().collect();
    let scope_fields: HashMap<_, _> = store.all_fields()?.into_iter()
        .filter_map(|(id, _, dataset)| dataset.map(|dataset| (id, dataset))).collect();
    let datasets = |code: Option<&str>| -> Vec<String> {
        let mut sets: Vec<_> = code.unwrap_or_default().split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter_map(|token| scope_fields.get(token).cloned()).collect();
        sets.sort_unstable();
        sets.dedup();
        sets
    };
    let mut book_datasets = HashSet::new();
    let mut families = HashSet::new();
    let book_size = book_rows.len();
    let mut book = Vec::new();
    for row in book_rows {
        families.extend(row.family_hash);
        book_datasets.extend(datasets(row.code.as_deref()));
        if let Some(pnl) = histories.remove(&row.alpha_id) {
            let full = store.alpha(&row.alpha_id)?;
            let start = full.os_start_date().or(row.date_submitted.as_deref()).and_then(day_number);
            if let Some(series) = start.and_then(|day| {
                let (days, values) = pnl.since(day);
                profile(days, values)
            }) { book.push(series); }
        }
    }
    let book_missing_history = book_size - book.len();
    let mut missing_candidate_history = 0;
    let mut unlabeled_os = 0;
    let mut pool = Vec::new();
    for (row, sharpe, reported_os) in ranked {
        if row.family_hash.as_ref().is_some_and(|family| families.contains(family)) { continue; }
        let full = store.alpha(&row.alpha_id)?;
        if full.in_sample.as_ref().is_some_and(|stats| crate::judge::unreliable(stats).is_some()) { continue; }
        let os_start = full.os_start_date().and_then(day_number).filter(|_| reported_os);
        if reported_os && os_start.is_none() { unlabeled_os += 1; }
        let Some(pnl) = histories.remove(&row.alpha_id) else { missing_candidate_history += 1; continue; };
        let (days, values) = os_start.map_or((&pnl.days[..], &pnl.values[..]), |start| pnl.since(start));
        let Some(series) = profile(days, values) else { missing_candidate_history += 1; continue; };
        let turnover = row.is.as_ref().and_then(|metrics| metrics.turnover);
        let provisional = os_start.is_none();
        let Some(sharpe) = (!provisional).then_some(sharpe)
            .or_else(|| row.is.as_ref().and_then(|metrics| metrics.sharpe))
            .filter(|v| v.is_finite() && *v > 0.0) else { continue; };
        pool.push((Candidate {
            alpha_id: row.alpha_id, name: row.name, sharpe, sample: if provisional { "IS" } else { "OS" },
            max_overlap: None, aligned_days: 0, earlier_gain: 0.0, holdout_gain: 0.0, turnover,
            datasets: datasets(row.code.as_deref()),
        }, row.family_hash, series));
    }
    let mut candidates = Vec::new();
    while candidates.len() < MONTHLY_TARGET.saturating_sub(allocated) {
        // If the existing book is materially unobserved, leave the places open.
        if book_size > 0 && book_missing_history * 5 > book_size { break; }
        let benchmark: Vec<_> = book.iter().collect();
        let allow_is = !candidates.iter().any(|candidate: &Candidate| candidate.sample == "IS");
        let selected = pool.iter().enumerate().filter_map(|(index, (candidate, family, series))| {
            if family.as_ref().is_some_and(|f| families.contains(f)) { return None; }
            if candidate.sample == "IS" && (!allow_is || benchmark.is_empty()) { return None; }
            let (days, earlier, holdout, overlap) = contribution(series, &benchmark)?;
            if earlier <= 0.0 || holdout <= 0.0 || (candidate.sample == "IS" && days < 189) { return None; }
            let reused = candidate.datasets.iter().filter(|d| book_datasets.contains(*d)).count() as f64;
            let score = earlier.min(holdout) - 0.12 * candidate.turnover.unwrap_or(0.5) - 0.025 * reused
                - 0.08 * overlap.unwrap_or(0.0).max(0.0) - if candidate.sample == "IS" { 0.12 } else { 0.0 };
            (score > 0.0).then_some((index, score, days, earlier, holdout, overlap))
        }).max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)));
        let Some((index, _, days, earlier, holdout, overlap)) = selected else { break; };
        let (mut candidate, family, series) = pool.remove(index);
        candidate.aligned_days = days;
        candidate.earlier_gain = earlier;
        candidate.holdout_gain = holdout;
        candidate.max_overlap = overlap;
        book_datasets.extend(candidate.datasets.iter().cloned());
        families.extend(family);
        book.push(series);
        candidates.push(candidate);
    }
    Ok(Plan { event_id: event_id.into(), allocated, candidates, book_size, book_missing_history,
        unlabeled_os, missing_candidate_history })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_aqp_tags_are_recognised() {
        assert!(is_aqp_tag("aqp202611"));
        assert!(is_aqp_tag("AQP202612"));
        assert!(!is_aqp_tag("AQP202614"));
        assert!(!is_aqp_tag("AQP202611draft"));
    }

    #[test]
    fn contribution_requires_matching_dates_and_rewards_a_diversifier() {
        let days: Vec<i32> = (0..252).collect();
        let first: Vec<f64> = days.iter().map(|d| 0.12 + if d % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let hedge: Vec<f64> = first.iter().map(|v| 0.24 - v).collect();
        let book = profile(&days, &first).unwrap();
        let duplicate = contribution(&book, &[&book]).unwrap();
        let spread = contribution(&profile(&days, &hedge).unwrap(), &[&book]).unwrap();
        assert!(spread.1 > duplicate.1 && spread.2 > duplicate.2);
        assert!(spread.3.unwrap() < 0.0);
        let shifted: Vec<i32> = days.iter().map(|d| d + 400).collect();
        assert!(contribution(&profile(&shifted, &hedge).unwrap(), &[&book]).is_none());
    }
}
