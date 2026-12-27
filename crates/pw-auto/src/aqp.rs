//! Monthly AQP selections from the account's existing research record.

use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::series::Series;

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
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub event_id: String,
    pub allocated: usize,
    pub candidates: Vec<Candidate>,
}

pub fn plan(store: &Store, event_id: &str, allocated: usize) -> pw_store::Result<Plan> {
    let mut ranked = Vec::new();
    let mut picked = Vec::new();
    for alpha in store.alphas(&AlphaFilter {
        status: Some("ACTIVE".into()),
        kind: Some("REGULAR".into()),
        region: Some("USA".into()),
        limit: Some(u32::MAX),
        ..Default::default()
    })? {
        if alpha.tags.iter().any(|tag| tag.eq_ignore_ascii_case(event_id)) {
            if let Some(pnl) = store.series(&alpha.alpha_id, pw_sync::pnl::PNL)? {
                picked.push(pnl);
            }
        }
        if alpha.tags.iter().any(|tag| is_aqp_tag(tag)) || allocated_before(store, &alpha.alpha_id)? {
            continue;
        }
        let os = store
            .alpha_metric(&alpha.alpha_id, "os")?
            .and_then(|stats| stats.sharpe);
        let is = alpha.is.as_ref().and_then(|stats| stats.sharpe);
        let (sharpe, sample) = match (os, is) {
            (Some(value), _) if value.is_finite() => (value, "OS"),
            (_, Some(value)) if value.is_finite() => (value, "IS"),
            _ => continue,
        };
        if sharpe <= 0.0 {
            continue;
        }
        ranked.push((
            Candidate {
                alpha_id: alpha.alpha_id,
                name: alpha.name,
                sharpe,
                sample,
                max_overlap: None,
            },
            alpha.family_hash,
        ));
    }
    let quality = |candidate: &Candidate| candidate.sharpe * if candidate.sample == "OS" { 1.0 } else { 0.5 };
    ranked.sort_by(|a, b| {
        quality(&b.0)
            .total_cmp(&quality(&a.0))
            .then_with(|| a.0.alpha_id.cmp(&b.0.alpha_id))
    });
    ranked.truncate(120);
    let ids = ranked
        .iter()
        .map(|(candidate, _)| candidate.alpha_id.clone())
        .collect::<Vec<_>>();
    let mut histories: std::collections::HashMap<_, _> =
        store.series_many(&ids, pw_sync::pnl::PNL)?.into_iter().collect();
    let mut ranked: Vec<_> = ranked
        .into_iter()
        .map(|(candidate, family)| {
            let pnl = histories.remove(&candidate.alpha_id);
            (candidate, pnl, family)
        })
        .collect();
    let mut families = std::collections::HashSet::new();
    let mut candidates = Vec::new();
    while candidates.len() < MONTHLY_TARGET.saturating_sub(allocated) && !ranked.is_empty() {
        let overlap = |pnl: &Option<Series>| {
            pnl.as_ref().and_then(|series| {
                picked
                    .iter()
                    .filter_map(|other| {
                        pw_quant::correlation::dated_pearson(
                            &series.days,
                            &series.values,
                            &other.days,
                            &other.values,
                            Some(252),
                        )
                        .map(|c| c.rho)
                    })
                    .map(f64::abs)
                    .reduce(f64::max)
            })
        };
        let mut best: Option<(usize, f64, Option<f64>)> = None;
        for (i, (candidate, pnl, family)) in ranked.iter().enumerate() {
            if family.as_ref().is_some_and(|family| families.contains(family)) {
                continue;
            }
            let rho = overlap(pnl);
            // Risk discount for sample selection and a penalty for duplicate return streams.
            let score = quality(candidate) * (1.0 - rho.unwrap_or(0.5));
            if best.is_none_or(|(_, previous, _)| score > previous) {
                best = Some((i, score, rho));
            }
        }
        let Some((i, _, max_overlap)) = best else { break };
        let (mut chosen, pnl, family) = ranked.swap_remove(i);
        chosen.max_overlap = max_overlap;
        candidates.push(chosen);
        picked.extend(pnl);
        families.extend(family);
    }
    Ok(Plan {
        event_id: event_id.into(),
        allocated,
        candidates,
    })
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
}
