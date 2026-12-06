//! Process control for your live alphas: each one's weekly PnL since submission charted against
//! its in-sample weeks (`pw_quant::spc`), so decay, drift and changed volatility show the week they
//! start instead of when Osmosis or the pyramids feel them.

use pw_quant::spc::chart;
pub use pw_quant::spc::{ControlChart, ControlSignal, ControlStatus, WeekPoint};
use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use serde::Serialize;

/// One live alpha's chart, with what identifies it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaControl {
    pub alpha_id: String,
    pub region: Option<String>,
    pub delay: Option<i64>,
    pub universe: Option<String>,
    pub name: Option<String>,
    pub date_submitted: Option<String>,
    pub chart: ControlChart,
}

/// What the watch found across your live alphas.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlWatch {
    /// Most urgent first: out of control, watch, in control, too new, no baseline.
    pub alphas: Vec<AlphaControl>,
    /// Live alphas without stored daily PnL (fetch it on the Data screen).
    pub without_pnl: Vec<String>,
}

fn rank(s: ControlStatus) -> u8 {
    match s {
        ControlStatus::OutOfControl => 0,
        ControlStatus::Watch => 1,
        ControlStatus::InControl => 2,
        ControlStatus::TooNew => 3,
        ControlStatus::NoBaseline => 4,
    }
}

/// Charts every live regular alpha with stored daily PnL (optionally only `alpha_id`).
pub fn watch(store: &Store, alpha_id: Option<&str>) -> pw_store::Result<ControlWatch> {
    let live = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        status: Some("ACTIVE".into()),
        limit: Some(100_000),
        ..AlphaFilter::default()
    })?;
    let mut alphas = Vec::new();
    let mut without_pnl = Vec::new();
    for a in live
        .into_iter()
        .filter(|a| alpha_id.is_none_or(|id| id == a.alpha_id))
    {
        let Some(series) = store.series(&a.alpha_id, pw_sync::pnl::PNL)? else {
            without_pnl.push(a.alpha_id.clone());
            continue;
        };
        let os = a.date_submitted.as_deref().and_then(crate::osmosis::parse_day);
        alphas.push(AlphaControl {
            chart: chart(&series.days, &series.values, os),
            alpha_id: a.alpha_id,
            region: a.region,
            delay: a.delay,
            universe: a.universe,
            name: a.name,
            date_submitted: a.date_submitted,
        });
    }
    alphas.sort_by(|x, y| {
        rank(x.chart.status)
            .cmp(&rank(y.chart.status))
            .then_with(|| {
                let drop = |c: &ControlChart| c.os_sharpe.zip(c.is_sharpe).map_or(0.0, |(o, i)| o - i);
                drop(&x.chart).total_cmp(&drop(&y.chart))
            })
            .then_with(|| x.alpha_id.cmp(&y.alpha_id))
    });
    Ok(ControlWatch { alphas, without_pnl })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_store::series::Series;

    #[test]
    fn live_alphas_are_charted_most_urgent_first() {
        let store = Store::open_in_memory().unwrap();
        let days: Vec<i32> = (19_000..)
            .filter(|d: &i32| (d + 3).rem_euclid(7) < 5)
            .take(500)
            .collect();
        let os_day = days[350];
        let os_date = pw_store::series::date_string(os_day);
        for (id, decay) in [("STEADY1", 0.0), ("DECAY01", 1.0)] {
            let a: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
                "id": id, "type": "REGULAR", "status": "ACTIVE", "dateSubmitted": format!("{os_date}T00:00:00-05:00"),
                "settings": serde_json::to_value(pw_brain::Settings::usa_default()).unwrap(), "regular": {"code": "rank(close)"}
            }))
            .unwrap();
            store.upsert_alpha(&a, None).unwrap();
            let values: Vec<f64> = (0..500)
                .map(|i| {
                    let x = i as f64;
                    let base = 100.0 + 300.0 * ((x * 1.3).sin() + (x * 0.7).sin()) / 1.4;
                    if i >= 350 { base - decay * 260.0 } else { base }
                })
                .collect();
            store
                .put_series(
                    id,
                    pw_sync::pnl::PNL,
                    &Series::new(days.clone(), values).unwrap(),
                    "test",
                )
                .unwrap();
        }
        let w = watch(&store, None).unwrap();
        assert_eq!(w.alphas.len(), 2);
        assert_eq!(w.alphas[0].alpha_id, "DECAY01", "the decayed one first");
        assert_eq!(
            w.alphas[0].chart.status,
            ControlStatus::OutOfControl,
            "{:?}",
            w.alphas[0].chart.signals
        );
        assert_eq!(
            w.alphas[1].chart.status,
            ControlStatus::InControl,
            "{:?}",
            w.alphas[1].chart.signals
        );
        assert_eq!(watch(&store, Some("STEADY1")).unwrap().alphas.len(), 1);
    }
}
