#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The strategy tools on a small pool: two groups of near-copies and an independent alpha, a
//! catalog with a category nobody has touched, and the combo lab on their daily PnL.

use pw_auto::strategy::{self, ComboRequest, PoolMapOptions};
use pw_brain::Alpha;
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use pw_store::series::Series;
use serde_json::json;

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

fn alpha(id: &str, code: &str, sharpe: f64, submitted: &str) -> Alpha {
    serde_json::from_value(json!({
        "id": id, "type": "REGULAR", "status": "ACTIVE", "dateCreated": submitted, "dateSubmitted": submitted,
        "settings": {
            "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
            "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
            "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
        },
        "regular": {"code": code},
        "is": {"sharpe": sharpe, "fitness": 1.0, "turnover": 0.2},
        "os": {"startDate": "2025-01-01"}
    }))
    .unwrap()
}

#[test]
fn the_pool_map_pyramids_and_combo_lab_read_the_pool() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("pitwall.db")).unwrap();
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let ds = |id: &str, cat: &str| {
        DatasetRow::from_brain(
            &json!({"id": id, "name": id, "category": {"id": cat}, "coverage": 0.9,
            "valueScore": 2.0, "userCount": 10, "alphaCount": 10, "fieldCount": 2}),
        )
        .unwrap()
    };
    store
        .upsert_datasets(
            &usa,
            &[
                ds("pv1", "pv"),
                ds("fnd6", "fundamental"),
                ds("news12", "news"),
                ds("analyst4", "analyst"),
            ],
        )
        .unwrap();
    let f = |id: &str, d: &str| {
        FieldRow::from_brain(
            &json!({"id": id, "description": id, "dataset": {"id": d}, "type": "MATRIX",
            "coverage": 0.9, "userCount": 1, "alphaCount": 1}),
        )
        .unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                f("close", "pv1"),
                f("volume", "pv1"),
                f("assets", "fnd6"),
                f("sales", "fnd6"),
                f("buzz", "news12"),
                f("est_eps", "analyst4"),
            ],
        )
        .unwrap();

    // Submitted this quarter, so they count toward the pyramids.
    let today = (pw_store::now_ms() / 86_400_000) as i32;
    let when = format!("{}T00:00:00Z", pw_store::series::date_string(today));
    let n = 600;
    let pv = noise(1, n);
    let fnd = noise(2, n);
    let drift = |base: &[f64], seed: u64| -> Vec<f64> {
        base.iter()
            .zip(noise(seed, n))
            .map(|(x, e)| x + 0.15 * e + 0.03)
            .collect()
    };
    let pool = [
        ("P1", "rank(close)", 1.6, drift(&pv, 10)),
        ("P2", "rank(-close)", 1.5, drift(&pv, 11)),
        ("P3", "ts_rank(volume, 5)", 1.4, drift(&pv, 12)),
        ("F1", "rank(assets)", 1.3, drift(&fnd, 13)),
        ("F2", "rank(sales)", 1.2, drift(&fnd, 14)),
        (
            "X1",
            "rank(close) + rank(assets)",
            1.1,
            noise(15, n).iter().map(|x| x + 0.03).collect(),
        ),
    ];
    let alphas: Vec<(Alpha, Option<pw_store::alphas::CodeHashes>)> = pool
        .iter()
        .map(|(id, code, s, _)| (alpha(id, code, *s, &when), None))
        .collect();
    store.upsert_alphas(&alphas).unwrap();
    let days: Vec<i32> = (today - n as i32..today).collect();
    for (id, _, _, pnl) in &pool {
        store
            .put_series(
                id,
                pw_sync::pnl::PNL,
                &Series::new(days.clone(), pnl.clone()).unwrap(),
                "test",
            )
            .unwrap();
    }
    // One alpha without PnL is listed, not placed.
    store
        .upsert_alphas(&[(alpha("N1", "rank(buzz)", 0.9, &when), None)])
        .unwrap();

    let map = strategy::pool_map(&store, &PoolMapOptions::default()).unwrap();
    assert_eq!(map.alphas.len(), 6);
    assert_eq!(map.without_pnl, ["N1"]);
    assert_eq!(map.matrix.len(), 36);
    let crowded: Vec<_> = map.clusters.iter().filter(|c| c.crowded).collect();
    assert_eq!(crowded.len(), 1, "{:?}", map.clusters);
    let mut members = crowded[0].members.clone();
    members.sort();
    assert_eq!(members, ["P1", "P2", "P3"]);
    assert_eq!(crowded[0].categories[0], ("pv".to_string(), 3));
    assert!((map.crowded_share - 0.5).abs() < 1e-9);
    // Neighbours in the heatmap order, and a symmetric matrix with ones on the diagonal.
    let pos = |id: &str| map.alphas.iter().position(|a| a.alpha_id == id).unwrap();
    assert_eq!(pos("F1").abs_diff(pos("F2")), 1);
    for i in 0..6 {
        assert_eq!(map.matrix[i * 6 + i], Some(1.0));
        for j in 0..6 {
            assert_eq!(map.matrix[i * 6 + j], map.matrix[j * 6 + i]);
        }
    }

    let o = strategy::overview(&store).unwrap();
    let cell = |c: &str| o.grid.cells.iter().find(|x| x.category == c).unwrap();
    assert_eq!(
        (cell("pv").live, cell("pv").this_quarter),
        (4, 4),
        "P1–P3 and X1 use price data"
    );
    assert_eq!(cell("fundamental").this_quarter, 3, "F1, F2 and X1");
    assert_eq!(
        (o.complete, o.started),
        (2, 1),
        "pv and fundamental count; news has one"
    );
    assert_eq!(o.gaps.len(), 1);
    assert_eq!(o.gaps[0].category, "analyst");
    assert_eq!(o.genius.signals, 7);
    assert_eq!(o.genius.pyramids, 3);

    // The combo lab: the three near-copies add little; adding independent ideas helps.
    let lab = strategy::combo_lab(
        &store,
        &ComboRequest {
            region: "USA".into(),
            delay: 1,
            ..ComboRequest::default()
        },
    )
    .unwrap();
    assert_eq!(lab.members.len(), 6);
    assert_eq!(lab.missing_pnl, ["N1"]);
    assert_eq!(lab.combos.len(), 4);
    assert!(
        lab.combos.windows(2).all(|w| w[0].sharpe >= w[1].sharpe),
        "best first"
    );
    let eq = lab.combos.iter().find(|c| c.label == "Equal weight").unwrap();
    assert!(eq.sharpe > eq.best_single, "{} vs {}", eq.sharpe, eq.best_single);
    let fundamental = strategy::combo_lab(
        &store,
        &ComboRequest {
            region: "USA".into(),
            delay: 1,
            category: Some("fundamental".into()),
            ..ComboRequest::default()
        },
    )
    .unwrap();
    let mut ids: Vec<_> = fundamental.members.iter().map(|m| m.alpha_id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["F1", "F2", "X1"]);
}
