//! A SuperAlpha's components chosen for you: your least-correlated set with the best combined
//! Sharpe.
//!
//! From your regular alphas in one region and delay that have daily PnL, it starts with the one
//! with the best Sharpe and keeps adding the alpha that raises the equal-weight combination's
//! Sharpe most, never one correlating with a member above the cap, until the size you asked for or
//! no addition helps. The set is written as a SuperAlpha: a tag for its members (the selection
//! `in(tags, "…")` picks exactly them once BRAIN has the tag) and a diversification combo.

use std::collections::BTreeMap;

use pw_store::Store;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use serde::Serialize;

/// Days two series must share for their correlation to count.
const MIN_OVERLAP: usize = 250;

/// One member of the set.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub alpha_id: String,
    pub sharpe: f64,
    /// Its highest correlation with an earlier member (0 for the first).
    pub max_corr: f64,
    /// The combination's Sharpe once it joined.
    pub combined_after: f64,
}

/// The set, and the SuperAlpha that would trade it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ensemble {
    pub members: Vec<Member>,
    pub combined_sharpe: f64,
    pub best_single_sharpe: f64,
    /// Alphas with daily PnL that were considered.
    pub considered: usize,
    /// The tag to put on the members (on BRAIN) so the selection picks exactly them.
    pub tag: String,
    pub selection: String,
    pub combo: String,
}

/// Annualised Sharpe of a daily series.
fn sharpe(v: &[f64]) -> f64 {
    pw_quant::Moments::of(v).map_or(0.0, |m| m.annual_sharpe())
}

/// The equal-weight combination of daily series (each day the mean of the members trading it).
fn combine(series: &[&BTreeMap<i32, f64>]) -> Vec<f64> {
    let mut sum: BTreeMap<i32, (f64, u32)> = BTreeMap::new();
    for s in series {
        for (d, v) in s.iter() {
            let e = sum.entry(*d).or_default();
            e.0 += v;
            e.1 += 1;
        }
    }
    sum.values().map(|(s, n)| s / f64::from(*n)).collect()
}

fn correlation(a: &BTreeMap<i32, f64>, b: &BTreeMap<i32, f64>) -> Option<f64> {
    let (x, y): (Vec<f64>, Vec<f64>) = a.iter().filter_map(|(d, v)| b.get(d).map(|w| (*v, *w))).unzip();
    if x.len() < MIN_OVERLAP {
        return None;
    }
    pw_quant::correlation::pearson(&x, &y).map(|c| c.rho)
}

/// Greedy choice over prepared series: (id, series by day).
pub fn choose(pool: &[(String, BTreeMap<i32, f64>)], size: usize, max_corr: f64) -> Vec<Member> {
    let mut members: Vec<Member> = Vec::new();
    let mut chosen: Vec<usize> = Vec::new();
    let mut current = f64::NEG_INFINITY;
    while chosen.len() < size {
        let mut best: Option<(usize, f64, f64)> = None;
        for (i, (_, s)) in pool.iter().enumerate() {
            if chosen.contains(&i) {
                continue;
            }
            let worst = chosen
                .iter()
                .filter_map(|j| correlation(s, &pool[*j].1))
                .fold(0.0_f64, |m, c| m.max(c.abs()));
            if worst > max_corr {
                continue;
            }
            let mut with: Vec<&BTreeMap<i32, f64>> = chosen.iter().map(|j| &pool[*j].1).collect();
            with.push(s);
            let combined = sharpe(&combine(&with));
            if best.is_none_or(|(_, b, _)| combined > b) {
                best = Some((i, combined, worst));
            }
        }
        let Some((i, combined, worst)) = best else { break };
        // After the first few, a member must improve the combination.
        if chosen.len() >= 2 && combined <= current {
            break;
        }
        current = combined;
        chosen.push(i);
        members.push(Member {
            alpha_id: pool[i].0.clone(),
            sharpe: (sharpe(&pool[i].1.values().copied().collect::<Vec<_>>()) * 100.0).round() / 100.0,
            max_corr: (worst * 100.0).round() / 100.0,
            combined_after: (combined * 100.0).round() / 100.0,
        });
    }
    members
}

/// Your best uncorrelated set in `region` at `delay`, at most `size` alphas.
pub fn build(
    store: &Store,
    region: &str,
    delay: i64,
    size: usize,
    max_corr: f64,
) -> pw_store::Result<Ensemble> {
    let rows = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        region: Some(region.to_string()),
        delay: Some(delay),
        order: AlphaOrder::default(),
        limit: Some(400),
        ..AlphaFilter::default()
    })?;
    let mut pool: Vec<(String, BTreeMap<i32, f64>)> = Vec::new();
    for a in rows {
        if let Some(s) = store.series(&a.alpha_id, pw_sync::pnl::PNL)?
            && s.values.len() >= MIN_OVERLAP
        {
            pool.push((
                a.alpha_id.clone(),
                s.days.iter().copied().zip(s.values.iter().copied()).collect(),
            ));
        }
    }
    let considered = pool.len();
    let best_single = pool
        .iter()
        .map(|(_, s)| sharpe(&s.values().copied().collect::<Vec<_>>()))
        .fold(0.0_f64, f64::max);
    let members = choose(&pool, size.clamp(2, 60), max_corr.clamp(0.05, 0.95));
    let combined = members.last().map_or(0.0, |m| m.combined_after);
    let tag = format!(
        "pw-ens-{}-{}",
        region.to_ascii_lowercase(),
        pw_store::now_ms() / 60_000 % 1_000_000
    );
    Ok(Ensemble {
        members,
        combined_sharpe: combined,
        best_single_sharpe: (best_single * 100.0).round() / 100.0,
        considered,
        selection: format!("own && in(tags, \"{tag}\")"),
        // Weight by how little each correlates with the others (the self_corr diagonal dropped),
        // scaled by its risk.
        combo: "s = generate_stats(alpha); r = s.returns; c = self_corr(r, 252); ic = if_else(c == 1.0, nan, c); max(1 - reduce_avg(ic), 0) / (ts_std_dev(r, 252) + 0.0001)".into(),
        tag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(f: impl Fn(i32) -> f64) -> BTreeMap<i32, f64> {
        (0..400).map(|d| (d, f(d))).collect()
    }

    #[test]
    fn uncorrelated_ideas_beat_copies_of_the_best() {
        // Two independent noisy signals and a near copy of the first.
        let wave = |seed: i32| move |d: i32| 0.001 + 0.01 * (((d * seed) % 17) as f64 - 8.0) / 8.0;
        let a = series(wave(3));
        let copy = series(|d| wave(3)(d) * 1.01 + 0.00001);
        let b = series(wave(7));
        let pool = vec![("A".into(), a), ("A2".into(), copy), ("B".into(), b)];
        let m = choose(&pool, 3, 0.7);
        let ids: Vec<&str> = m.iter().map(|x| x.alpha_id.as_str()).collect();
        assert!(ids.contains(&"B"), "{ids:?}");
        assert!(
            !(ids.contains(&"A") && ids.contains(&"A2")),
            "a near copy never joins its original: {ids:?}"
        );
    }

    #[test]
    fn the_combination_is_the_daily_mean_of_those_trading() {
        let a: BTreeMap<i32, f64> = [(1, 1.0), (2, 3.0)].into();
        let b: BTreeMap<i32, f64> = [(2, 1.0), (3, 5.0)].into();
        assert_eq!(combine(&[&a, &b]), vec![1.0, 2.0, 5.0]);
    }

    #[test]
    fn the_superalpha_it_writes_compiles() {
        let store = Store::open_in_memory().unwrap();
        let e = build(&store, "USA", 1, 10, 0.6).unwrap();
        assert!(
            e.members.is_empty() && e.considered == 0,
            "no PnL in an empty store"
        );
        let check = |text: &str, scope| {
            pw_fx::check(
                text,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope,
                    ..pw_fx::CheckOptions::default()
                },
            )
            .is_simulatable()
        };
        assert!(check(&e.selection, pw_fx::Scope::Selection), "{}", e.selection);
        assert!(check(&e.combo, pw_fx::Scope::Combo), "{}", e.combo);
    }
}
