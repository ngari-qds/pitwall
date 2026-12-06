//! Carrying your winners to other regions.
//!
//! An alpha that passes in one region often works in another when the same data is listed there.
//! For each of your regular alphas that passes (Sharpe and fitness at BRAIN's bars), every other
//! region you may use at the same delay is a target when every field the alpha reads is listed
//! there. Targets are ranked by how such moves have gone for you before: the same expression in two
//! regions, counted as a success when it also passed in the second (Beta(1,1) to start, so an
//! untried pair is an even bet). Nothing is simulated here; the plan lists what to send, with the
//! settings (the source's own, moved to the target's universe, with a neutralization the target
//! offers).

use std::collections::{BTreeSet, HashMap};

use pw_store::Store;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use pw_store::catalog::ScopeKey;
use serde::Serialize;

/// BRAIN's bars a source alpha must reach.
const MIN_SHARPE: f64 = 1.25;
const MIN_FITNESS: f64 = 1.0;

/// One move worth simulating.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferCandidate {
    pub alpha_id: String,
    pub expression: String,
    /// `USA · D1 · TOP3000`.
    pub from: String,
    pub to: String,
    pub source_sharpe: Option<f64>,
    /// Your past success rate moving from the source region to this one (0 to 1).
    pub rate: f64,
    /// Past moves this rate is made of.
    pub tried: u32,
    pub settings: pw_brain::Settings,
}

/// Your transfer record by (from region, to region): (passed there, tried), from alphas that share
/// an expression across regions.
pub fn record(store: &Store) -> pw_store::Result<HashMap<(String, String), (u32, u32)>> {
    let rows = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        order: AlphaOrder::default(),
        limit: Some(20_000),
        ..AlphaFilter::default()
    })?;
    let mut by_code: HashMap<String, Vec<(String, bool)>> = HashMap::new();
    for a in rows {
        let (Some(code), Some(region)) = (a.code.as_deref(), a.region.clone()) else {
            continue;
        };
        let passed = a.is.as_ref().is_some_and(|m| {
            m.sharpe.is_some_and(|s| s >= MIN_SHARPE) && m.fitness.is_some_and(|f| f >= MIN_FITNESS)
        });
        by_code.entry(normalise(code)).or_default().push((region, passed));
    }
    let mut out: HashMap<(String, String), (u32, u32)> = HashMap::new();
    for group in by_code.values() {
        let regions: BTreeSet<&String> = group.iter().map(|(r, _)| r).collect();
        if regions.len() < 2 {
            continue;
        }
        for (from, _) in group.iter().filter(|(_, passed)| *passed) {
            for (to, to_passed) in group.iter().filter(|(r, _)| r != from) {
                let e = out.entry((from.clone(), to.clone())).or_default();
                e.1 += 1;
                if *to_passed {
                    e.0 += 1;
                }
            }
        }
    }
    Ok(out)
}

fn normalise(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The moves worth simulating, best first, at most `limit`.
pub fn plan(store: &Store, limit: usize) -> pw_store::Result<Vec<TransferCandidate>> {
    let scopes = {
        let access = store.accessible_scopes()?;
        if access.is_empty() {
            store.catalog_scopes()?
        } else {
            access
        }
    };
    // One universe per region and delay: the one with the richest synced catalog.
    let mut targets: Vec<(ScopeKey, usize)> = Vec::new();
    for s in scopes {
        let n = store.field_pool(&s)?.len();
        if n == 0 {
            continue;
        }
        match targets.iter_mut().find(|(t, _)| {
            t.instrument_type == s.instrument_type && t.region == s.region && t.delay == s.delay
        }) {
            Some(slot) if n > slot.1 => *slot = (s, n),
            Some(_) => {}
            None => targets.push((s, n)),
        }
    }
    let fields_of = |s: &ScopeKey| -> pw_store::Result<BTreeSet<String>> {
        Ok(store
            .field_pool(s)?
            .into_iter()
            .map(|f| f.id.to_ascii_lowercase())
            .collect())
    };
    let mut field_sets: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (t, _) in &targets {
        field_sets.insert(t.label(), fields_of(t)?);
    }
    let history = record(store)?;
    let winners = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        min_sharpe: Some(MIN_SHARPE),
        min_fitness: Some(MIN_FITNESS),
        order: AlphaOrder::default(),
        limit: Some(500),
        ..AlphaFilter::default()
    })?;
    // What is already in each region, so a move is never proposed twice.
    let mut present: HashMap<String, BTreeSet<String>> = HashMap::new();
    for a in store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        limit: Some(20_000),
        ..AlphaFilter::default()
    })? {
        if let (Some(code), Some(region)) = (a.code.as_deref(), a.region.clone()) {
            present.entry(region).or_default().insert(normalise(code));
        }
    }
    let mut out: Vec<TransferCandidate> = Vec::new();
    for w in winners {
        let (Some(code), Some(region), Some(delay)) = (w.code.clone(), w.region.clone(), w.delay) else {
            continue;
        };
        let Ok(alpha) = store.alpha(&w.alpha_id) else {
            continue;
        };
        let Some(base) = alpha.settings.clone() else {
            continue;
        };
        let read: BTreeSet<String> = pw_store::intel::code_identifiers(&code)
            .into_iter()
            .map(|i| i.to_ascii_lowercase())
            .collect();
        let from_label = format!("{region} · D{delay} · {}", w.universe.clone().unwrap_or_default());
        for (t, _) in &targets {
            if t.region.eq_ignore_ascii_case(&region)
                || i64::from(t.delay) != delay
                || !t.instrument_type.eq_ignore_ascii_case(&base.instrument_type)
            {
                continue;
            }
            if present
                .get(&t.region)
                .is_some_and(|p| p.contains(&normalise(&code)))
            {
                continue;
            }
            // The fields among what the code names (its source scope's listing tells fields from
            // operators): every one must be listed in the target too.
            let source = ScopeKey::new(&base.instrument_type, &region, delay as u8, &base.universe);
            if let std::collections::hash_map::Entry::Vacant(e) = field_sets.entry(source.label()) {
                e.insert(fields_of(&source)?);
            }
            let source_fields = &field_sets[&source.label()];
            let listed = &field_sets[&t.label()];
            let data: Vec<&String> = read.iter().filter(|i| source_fields.contains(*i)).collect();
            if data.is_empty() || !data.iter().all(|f| listed.contains(*f)) {
                continue;
            }
            let (won, tried) = history
                .get(&(region.clone(), t.region.clone()))
                .copied()
                .unwrap_or((0, 0));
            let rate = (f64::from(won) + 1.0) / (f64::from(tried) + 2.0);
            let mut settings = base.clone();
            settings.region = t.region.clone();
            settings.universe = t.universe.clone();
            let offered = store.neutralizations_for(&t.instrument_type, &t.region, t.delay)?;
            if !offered.is_empty()
                && !offered
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case(&settings.neutralization))
            {
                settings.neutralization = offered
                    .iter()
                    .find(|n| n.eq_ignore_ascii_case("SUBINDUSTRY"))
                    .or_else(|| offered.first())
                    .cloned()
                    .unwrap_or_else(|| settings.neutralization.clone());
            }
            out.push(TransferCandidate {
                alpha_id: w.alpha_id.clone(),
                expression: code.clone(),
                from: from_label.clone(),
                to: t.label(),
                source_sharpe: w.is.as_ref().and_then(|m| m.sharpe),
                rate,
                tried,
                settings,
            });
        }
    }
    // The likeliest moves first, the strongest sources breaking ties.
    out.sort_by(|a, b| {
        let score = |c: &TransferCandidate| c.rate * c.source_sharpe.unwrap_or(0.0);
        score(b).total_cmp(&score(a))
    });
    out.truncate(limit);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_does_not_make_another_expression() {
        assert_eq!(normalise("rank( close )"), normalise("rank(close)"));
        assert_ne!(normalise("rank(close)"), normalise("rank(open)"));
    }
}
