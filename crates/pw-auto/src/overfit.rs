//! The SuperAlpha anti-overfit check (docs/AUTOMATION.md §7). A selection picks alphas for how they
//! did, so a SuperAlpha's in-sample record flatters it. The check re-runs it with every component
//! counted only from its out-of-sample start and rejects the candidate when the gain disappears:
//! the out-of-sample re-run keeps less than half the whole-history Sharpe, or loses money.
//!
//! The components are the alphas BRAIN lists for the selection, with their daily PnL synced. When
//! BRAIN lists none (or their PnL is missing) and the selection is your own alphas, the SuperAlpha's
//! own daily PnL is split at the median OS start of your submitted alphas in its region and delay,
//! the day from which most of what it could pick was out of sample. A non-self selection with no
//! listed components is not judged: its components are other people's alphas.

use pw_quant::osmosis::AlphaInput;
use pw_quant::pool::os_rerun;
use pw_store::Store;
use pw_store::campaigns::GateRecord;
use pw_store::series::day_number;

/// The out-of-sample re-run keeps at least this share of the whole-history Sharpe.
pub const MIN_RETENTION: f64 = 0.5;
/// Days out of sample needed to judge.
pub const MIN_OS_DAYS: usize = 60;
/// The gate's name in the funnel trail.
pub const GATE: &str = "os-rerun";

fn record(value: Option<f64>, passed: bool, detail: String) -> GateRecord {
    GateRecord {
        gate: GATE.into(),
        class: "local".into(),
        value,
        threshold: Some(MIN_RETENTION),
        passed,
        detail,
        at: 0,
    }
}

fn verdict(retention: f64, os_sharpe: f64) -> bool {
    retention >= MIN_RETENTION && os_sharpe > 0.0
}

/// A SuperAlpha's own Sharpe at least matches the equal-weight line of its components (unknown, or
/// a line that loses money, does not hold it back).
pub fn beats_equal_weight(own: Option<f64>, equal_weight: f64) -> bool {
    match own {
        Some(o) if equal_weight > 0.0 => o >= equal_weight,
        _ => true,
    }
}

fn sharpe(x: &[f64]) -> f64 {
    pw_quant::stats::Moments::of(x).map_or(0.0, |m| m.annual_sharpe())
}

/// The check for SuperAlpha `alpha_id` in `region`/`delay`: `listed` are the alphas BRAIN listed
/// for its selection, `own` whether the selection keeps to your alphas.
pub fn check(
    store: &Store,
    alpha_id: &str,
    region: &str,
    delay: u8,
    listed: &[String],
    own: bool,
) -> pw_store::Result<GateRecord> {
    let pool = store.pool_rows(true, Some(region), Some(delay))?;
    let os_start = |id: &str| {
        pool.iter()
            .find(|r| r.alpha_id == id)
            .and_then(|r| r.os_start.as_deref().or(r.date_submitted.as_deref()))
            .and_then(day_number)
    };
    let mut inputs = Vec::new();
    for id in listed {
        if let Some(s) = store.series(id, pw_sync::pnl::PNL)?
            && s.days.len() >= 20
        {
            inputs.push(AlphaInput {
                id: id.clone(),
                days: s.days,
                pnl: s.values,
                os_start: os_start(id),
                os_sharpe: None,
                is_sharpe: None,
                turnover: None,
                investability_ratio: None,
            });
        }
    }
    if let Some(r) = os_rerun(&inputs).filter(|r| r.os_days >= MIN_OS_DAYS) {
        // A combo earns its place by beating the plain equal-weight line of what it combines.
        let own_sharpe = store
            .alpha(alpha_id)
            .ok()
            .and_then(|a| a.in_sample)
            .and_then(|s| s.sharpe);
        let beats = beats_equal_weight(own_sharpe, r.full_sharpe);
        return Ok(record(
            Some(r.retention),
            verdict(r.retention, r.os_sharpe) && beats,
            format!(
                "{} of {} listed component(s) with daily PnL: equal-weight Sharpe {:.2} over {} days, {:.2} counting each only from its OS start ({} days){}{}",
                r.components,
                listed.len(),
                r.full_sharpe,
                r.full_days,
                r.os_sharpe,
                r.os_days,
                r.best_single_os
                    .map(|b| format!("; best single component out of sample {b:.2}"))
                    .unwrap_or_default(),
                match own_sharpe {
                    Some(o) if beats => format!("; its own Sharpe {o:.2} beats the equal-weight line"),
                    Some(o) => format!(
                        "; its own Sharpe {o:.2} does not beat the equal-weight line, so its combo adds nothing"
                    ),
                    None => String::new(),
                }
            ),
        ));
    }
    let why_not_components = if listed.is_empty() {
        "BRAIN listed no components".to_string()
    } else {
        format!(
            "{} of {} listed component(s) have daily PnL and too few days out of sample",
            inputs.len(),
            listed.len()
        )
    };
    if !own {
        return Ok(record(
            None,
            true,
            format!("not judged: {why_not_components}, and a non-self selection picks other people's alphas"),
        ));
    }
    let mut starts: Vec<i32> = pool
        .iter()
        .filter_map(|r| r.os_start.as_deref().or(r.date_submitted.as_deref()))
        .filter_map(day_number)
        .collect();
    starts.sort_unstable();
    let series = store.series(alpha_id, pw_sync::pnl::PNL)?;
    let (Some(split), Some(series)) = (starts.get(starts.len() / 2).copied(), series) else {
        return Ok(record(
            None,
            true,
            format!(
                "not judged: {why_not_components}, and no submitted alphas with an OS start or no daily PnL to split"
            ),
        ));
    };
    let after: Vec<f64> = series
        .days
        .iter()
        .zip(&series.values)
        .filter(|(d, _)| **d >= split)
        .map(|(_, v)| *v)
        .collect();
    if after.len() < MIN_OS_DAYS {
        return Ok(record(
            None,
            true,
            format!(
                "not judged: {why_not_components}, and only {} of its days fall after the median OS start of your {region} D{delay} alphas",
                after.len()
            ),
        ));
    }
    let whole = sharpe(&series.values);
    let os = sharpe(&after);
    let retention = if whole > 0.0 { os / whole } else { 0.0 };
    Ok(record(
        Some(retention),
        verdict(retention, os),
        format!(
            "{why_not_components}; its own Sharpe {whole:.2} over {} days, {os:.2} over the {} days after the median OS start of your {region} D{delay} alphas",
            series.days.len(),
            after.len()
        ),
    ))
}

/// The whole check for a simulated SuperAlpha in your store: BRAIN lists the alphas its selection
/// picks (no simulation spent), the daily PnL of up to 200 of them that lack it is synced (paced by
/// the governor), then [`check`] runs. `fallback` stands in for an alpha without its settings or
/// selection stored (a campaign candidate's own).
pub async fn run(
    session: &pw_session::SessionManager,
    governor: &pw_governor::Governor,
    store: &Store,
    alpha_id: &str,
    fallback: Option<(&pw_brain::Settings, &str)>,
) -> Result<GateRecord, crate::driver::DriverError> {
    let stored = store.alpha(alpha_id).ok();
    let settings = stored
        .as_ref()
        .and_then(|a| a.settings.clone())
        .or_else(|| fallback.map(|f| f.0.clone()));
    let selection = stored
        .as_ref()
        .and_then(|a| a.selection.as_ref())
        .and_then(|c| c.code.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| fallback.map(|f| f.1.to_string()))
        .unwrap_or_default();
    let Some(settings) = settings else {
        return Ok(record(
            None,
            false,
            "no settings stored for this SuperAlpha".into(),
        ));
    };
    let listed = if selection.trim().is_empty() {
        Vec::new()
    } else {
        crate::superalpha::list_selection(session, governor, &settings, &selection).await?
    };
    let mut missing = Vec::new();
    for id in &listed {
        if store.series(id, pw_sync::pnl::PNL)?.is_none() {
            missing.push(id.clone());
        }
        if missing.len() >= 200 {
            break;
        }
    }
    if !missing.is_empty() {
        let options = pw_sync::pnl::PnlSyncOptions {
            alpha_ids: missing,
            ..pw_sync::pnl::PnlSyncOptions::default()
        };
        let progress = |_: &str| {};
        if let Err(e) = pw_sync::pnl::sync_pnl(session, store, Some(governor), &options, &progress).await {
            tracing::info!("daily PnL of the selection's alphas: {e}");
        }
    }
    Ok(check(
        store,
        alpha_id,
        &settings.region,
        settings.delay,
        &listed,
        crate::supercampaign::mentions_own(&selection),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_store::series::Series;

    fn noise(seed: u64, n: usize) -> Vec<f64> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((s >> 33) as f64 / (1u64 << 31) as f64) - 0.5
            })
            .collect()
    }

    fn submitted(store: &Store, id: &str, os_start: &str) {
        alpha(store, id, "ACTIVE", os_start);
    }

    fn alpha(store: &Store, id: &str, status: &str, os_start: &str) {
        let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": id, "type": "REGULAR", "status": status, "dateCreated": "2023-01-02T00:00:00Z",
            "dateSubmitted": format!("{os_start}T00:00:00Z"),
            "settings": {
                "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
                "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
            },
            "regular": {"code": "rank(close)"},
            "os": {"startDate": os_start}
        }))
        .unwrap();
        store.upsert_alpha(&a, None).unwrap();
    }

    /// Days from 2022-01-03 on.
    fn put(store: &Store, id: &str, pnl: Vec<f64>) {
        let start = day_number("2022-01-03").unwrap();
        let days = (0..pnl.len() as i32).map(|i| start + i).collect();
        store
            .put_series(id, pw_sync::pnl::PNL, &Series::new(days, pnl).unwrap(), "test")
            .unwrap();
    }

    #[test]
    fn components_that_only_worked_before_submission_fail_the_rerun() {
        let store = Store::open_in_memory().unwrap();
        let start = day_number("2022-01-03").unwrap();
        let ids: Vec<String> = (0..3).map(|i| format!("c{i}")).collect();
        for (i, id) in ids.iter().enumerate() {
            // Submitted on day 500: an edge before it, noise after.
            submitted(&store, id, "2023-05-18");
            assert_eq!(day_number("2023-05-18").unwrap() - start, 500);
            let pnl = noise(30 + i as u64, 800)
                .iter()
                .enumerate()
                .map(|(t, e)| if t < 500 { e + 0.08 } else { *e })
                .collect();
            put(&store, id, pnl);
        }
        let r = check(&store, "super", "USA", 1, &ids, true).unwrap();
        assert_eq!(r.gate, GATE);
        assert!(!r.passed, "{r:?}");
        assert!(r.detail.contains("3 of 3 listed"), "{}", r.detail);
    }

    #[test]
    fn without_listed_components_a_self_superalpha_is_split_at_the_pools_os_start() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..3 {
            submitted(&store, &format!("c{i}"), "2023-05-18");
        }
        // Steady edge across the split: kept.
        alpha(&store, "super", "UNSUBMITTED", "2024-01-01");
        put(&store, "super", noise(7, 800).iter().map(|e| e + 0.08).collect());
        let r = check(&store, "super", "USA", 1, &[], true).unwrap();
        assert!(r.passed && r.value.is_some(), "{r:?}");
        assert!(r.detail.contains("BRAIN listed no components"));
        // Non-self with nothing listed: not judged.
        let n = check(&store, "super", "USA", 1, &[], false).unwrap();
        assert!(n.passed && n.value.is_none() && n.detail.starts_with("not judged"));
    }
}
