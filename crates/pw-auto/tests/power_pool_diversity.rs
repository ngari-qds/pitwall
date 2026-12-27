use pw_auto::powerpool::{Marks, PickOrder, pick};
use pw_store::{Store, series::Series};
use serde_json::json;

#[test]
fn pool_orders_by_correlation_and_reports_evidence_for_rejected_pairs() {
    let store = Store::open_in_memory().unwrap();
    for (id, sharpe) in [("A", 2.5), ("B", 2.2), ("C", 1.9), ("D", 1.6), ("E", 1.5)] {
        let alpha = serde_json::from_value(json!({
            "id": id, "type": "REGULAR", "status": "UNSUBMITTED",
            "settings": {
                "instrumentType": "EQUITY", "region": "USA", "delay": 1, "universe": "TOP3000",
                "decay": 4, "neutralization": "SUBINDUSTRY", "truncation": 0.08,
                "pasteurization": "ON", "unitHandling": "VERIFY", "nanHandling": "OFF",
                "language": "FASTEXPR", "visualization": false
            },
            "regular": {"code":"rank(close)"},
            "is": {"sharpe":sharpe,"fitness":1.2,"turnover":0.1,"returns":0.12,"drawdown":0.03}
        })).unwrap();
        store.upsert_alpha(&alpha, None).unwrap();
    }
    let days: Vec<_> = (20_000..20_080).collect();
    let alternating = |index: usize| if index % 2 == 0 { 1.0 } else { -1.0 };
    let orthogonal = |index: usize| if (index / 2) % 2 == 0 { 1.0 } else { -1.0 };
    for (id, values) in [
        ("A", (0..80).map(alternating).collect()),
        ("B", (0..80).map(|i| 0.6 * alternating(i) + 0.8 * orthogonal(i)).collect()),
        ("C", (0..80).map(orthogonal).collect()),
        ("D", (0..80).map(|i| -alternating(i)).collect()),
    ] {
        store.put_series(id, pw_sync::pnl::PNL, &Series::new(days.clone(), values).unwrap(), "fixture").unwrap();
    }
    let mut marks = Marks { count: 2, max_pairwise: 0.85, require_overlap: true, ..Marks::default() };
    let strongest = pick(&store, &marks).unwrap();
    assert_eq!(strongest.picked.iter().map(|row| row.alpha_id.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    marks.ordering = PickOrder::LowestAverage;
    assert_eq!(pick(&store, &marks).unwrap().picked[1].alpha_id, "C");
    marks.ordering = PickOrder::LowestWorstPair;
    let diversified = pick(&store, &marks).unwrap();
    assert_eq!(diversified.picked[1].alpha_id, "C");
    let conflict = diversified.correlated.iter().find(|row| row.alpha_id == "D").unwrap();
    assert_eq!(conflict.compared_with.as_deref(), Some("A"));
    assert_eq!(conflict.max_correlation, Some(1.0));
    assert_eq!(conflict.shared_days, Some(80));
    assert!(diversified.missed.iter().any(|row| row.alpha_id == "E" && row.fails.as_deref().unwrap().contains("shared PnL")));
}
