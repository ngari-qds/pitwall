#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Osmosis end to end against the mock: mirror alphas and daily PnL, compare every method, save a
//! plan, dry-run it, apply it, and see the next comparison start from the applied points.

use std::sync::Arc;

use pw_auto::osmosis::{self, Options};
use pw_brain::BrainClient;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::catalog::ScopeKey;

#[test]
fn allocation_review_expands_above_the_floor_when_the_extra_alpha_improves_both_windows() {
    let store = Store::open_in_memory().unwrap();
    let first = osmosis::parse_day("2025-01-01").unwrap();
    let mut series_by_id = Vec::new();
    for i in 0..15 {
        let id = format!("candidate-{i}");
        let mut settings = pw_brain::Settings::usa_default();
        settings.simulation_mode = (i == 12).then(|| "FAST_D1".into());
        let alpha = serde_json::from_value(serde_json::json!({
            "id":id, "type":"REGULAR", "status":if i == 13 { "DECOMMISSIONED" } else { "ACTIVE" }, "settings":settings,
            "regular":{"code":format!("rank(field_{i})")},
            "osmosisPoints": if i < 10 { 10_000 } else { 0 },
            "is":{"sharpe":1.9},
            "os":(i != 14).then(|| serde_json::json!({
                "startDate":"2025-01-01", "sharpe":if i == 11 { 1.1 } else { 1.8 },
                "margin":0.001 * (i + 1) as f64, "returns":0.1, "turnover":0.05
            }))
        })).unwrap();
        store.upsert_alpha(&alpha, None).unwrap();
        // Orthogonal, equal-risk components over each 63-day comparison window.
        let pnl = (0..360).map(|t| 1.0 + (f64::from(t * (i + 1)) * std::f64::consts::TAU / 63.0).sin()).collect();
        let series = pw_store::series::Series::new((first..first + 360).collect(), pnl).unwrap();
        series_by_id.push((id, series));
    }
    let mut options = Options { november_review: true, ..Default::default() };
    options.constraints.total_points = 70_000;
    let scope = ScopeKey::new("EQUITY", "USA", 1, "");
    let preview = osmosis::compare(&store, &scope, &options).unwrap();
    let evidence = preview.november_screen.unwrap();
    assert_eq!((evidence.screened, evidence.eligible, evidence.eligible_missing_pnl), (13, 11, 11));
    assert_eq!(preview.missing_pnl.len(), 13);
    assert!(preview.results[0].allocation.is_none());
    for (id, series) in series_by_id {
        store.put_series(&id, "pnl", &series, "test").unwrap();
    }
    let comparison = osmosis::compare(&store, &scope, &options).unwrap();
    assert!(comparison.recommended.is_some(), "{:?}", comparison.results[0].error);
    let allocation = comparison.results[0].allocation.as_ref().unwrap();
    assert_eq!(allocation.points.len(), 12);
    assert!(allocation.points.contains(&("candidate-14".into(), 500)));
    assert_eq!(allocation.points.iter().map(|(_, points)| points).sum::<u32>(), 100_000);
    assert!(allocation.points.iter().all(|(id, _)| !["candidate-11", "candidate-12", "candidate-13"].contains(&id.as_str())));
    if let Some(challenger) = comparison.results.get(1) {
        let revised = challenger.allocation.as_ref().unwrap();
        assert_eq!(revised.points.len(), allocation.points.len());
        assert_eq!(revised.points.iter().map(|(_, points)| points).sum::<u32>(), 100_000);
        let moved: u32 = revised.points.iter().zip(&allocation.points).map(|((id, points), (original, prior))| {
            assert_eq!(id, original);
            points.abs_diff(*prior)
        }).sum();
        assert_eq!(moved, 1_000);
    }
    assert!(comparison.why.iter().any(|line| line.contains("Prior-day 20/126")));
    let shadow = osmosis::shadow_allocation(&store, &scope, Some(allocation.points.clone())).unwrap().unwrap();
    assert_eq!((shadow.book.baseline.len(), shadow.book.challenger.len(), shadow.shared_days), (10, 12, 0));
    assert!(!shadow.eligible_for_review);
    let reopened = osmosis::shadow_allocation(&store, &scope, None).unwrap().unwrap();
    assert_eq!(reopened.book.started_at, shadow.book.started_at);
    assert_eq!(store.point_holders(&scope).unwrap().len(), 10);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn compare_every_method_then_apply_a_plan() {
    let mock = MockBrain::start(MockConfig {
        email: "r@example.com".into(),
        password: "pw".into(),
        existing_alphas: 150,
        // The fifteen live alphas already share the scope's points, as on a real account.
        seeded_osmosis_points: Some(6_666),
        ..MockConfig::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let session = SessionManager::new(
        BrainClient::new(&mock.base_url()).unwrap(),
        Arc::new(MemoryStore::default()),
        dir.path().join("session"),
        SessionConfig::default(),
    );
    session.restore().await;
    session.sign_in("r@example.com", "pw", true).await.unwrap();
    let store = Store::open(dir.path().join("pitwall.db")).unwrap();
    let quiet = |_: &str| {};
    pw_sync::sync_alphas(&session, &store, pw_sync::AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();

    let scopes = store.osmosis_scopes(pw_sync::pnl::PNL).unwrap();
    assert_eq!(scopes.len(), 1);
    assert_eq!((scopes[0].alphas, scopes[0].with_pnl), (15, 0));
    let scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");

    // Without daily PnL nothing can be allocated, and the comparison says why.
    let options = Options::default();
    let empty = osmosis::compare(&store, &scope, &options).unwrap();
    assert_eq!(empty.missing_pnl.len(), 15);
    assert!(empty.results.iter().all(|r| r.allocation.is_none()));

    let active: Vec<String> = store
        .osmosis_alphas(&scope, pw_sync::pnl::PNL)
        .unwrap()
        .into_iter()
        .map(|a| a.alpha_id)
        .collect();
    pw_sync::pnl::sync_pnl(
        &session,
        &store,
        None,
        &pw_sync::pnl::PnlSyncOptions {
            alpha_ids: active,
            ..pw_sync::pnl::PnlSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    let cmp = osmosis::compare(&store, &scope, &options).unwrap();
    assert!(cmp.missing_pnl.is_empty());
    assert_eq!(
        cmp.results.len(),
        osmosis::all_methods().len(),
        "every method is shown"
    );
    let rec = cmp.recommended.expect("a recommendation");
    assert!(!cmp.why.is_empty());
    for r in cmp.results.iter().filter(|r| r.allocation.is_some()) {
        let a = r.allocation.as_ref().unwrap();
        assert_eq!(
            a.points.iter().map(|(_, p)| u64::from(*p)).sum::<u64>(),
            100_000,
            "{}",
            r.label
        );
        assert!(r.recent_sharpe.is_some());
    }
    let opt = cmp
        .results
        .iter()
        .find(|r| matches!(r.method, pw_quant::osmosis::Method::Optimised2y { .. }))
        .unwrap();
    let d = &opt.allocation.as_ref().unwrap().diagnostics;
    assert!(d.test_sharpe.is_some() && d.baseline_test_sharpe.is_some() && d.accepted.is_some());

    let plan = osmosis::save_plan(&store, &cmp, rec, &options).unwrap();
    assert!(osmosis::apply(&session, &store, &plan, false).await.unwrap_err().to_string().contains("Dry-run"));
    let dry = osmosis::apply(&session, &store, &plan, true).await.unwrap();
    assert!(dry.dry_run && dry.patched == 0 && dry.refreshed);
    assert_eq!(dry.holding.len(), 15, "every live alpha holds points now");
    assert_eq!(dry.total_after, 100_000);
    let planned = 15 - dry.others_holding.len();
    assert!(planned >= 10);

    // Setting the new points straight away would push the scope past 100,000: BRAIN refuses.
    let (bigger, _, to) = dry
        .changes
        .iter()
        .find(|(_, before, after)| i64::from(*after) > *before + 10)
        .cloned()
        .expect("some alpha gains points");
    let refused = session
        .run(|c| {
            let id = bigger.clone();
            async move {
                c.set_properties(&id, &serde_json::json!({ "osmosisPoints": to }))
                    .await
            }
        })
        .await;
    assert!(refused.is_err(), "the scope would hold more than 100,000 points");
    session.run(|c| {
        let id = bigger.clone();
        async move { c.set_properties(&id, &serde_json::json!({ "osmosisPoints": 5000 })).await }
    }).await.unwrap();
    assert!(osmosis::apply(&session, &store, &plan, false).await.unwrap_err().to_string().contains("changed since the review"));
    let dry = osmosis::apply(&session, &store, &plan, true).await.unwrap();

    // Apply the reviewed changes only, with reductions before increases.
    let before = mock
        .calls()
        .iter()
        .filter(|c| c.starts_with("PATCH /alphas/"))
        .count();
    let applied = osmosis::apply(&session, &store, &plan, false).await.unwrap();
    assert!(applied.failed.is_empty(), "{:?}", applied.failed);
    assert!(applied.verified);
    assert_eq!(applied.cleared, dry.others_holding.len());
    assert_eq!(applied.patched, dry.changes.len());
    assert_eq!(applied.total_after, 100_000);
    assert_eq!(store.osmosis_plans().unwrap()[0].status, "applied");
    let patches = mock
        .calls()
        .iter()
        .filter(|c| c.starts_with("PATCH /alphas/"))
        .count()
        - before;
    assert_eq!(patches, dry.changes.len());

    // The next comparison starts from what was applied: re-applying changes nothing.
    let again = osmosis::compare(&store, &scope, &options).unwrap();
    assert_eq!(again.current_total, 100_000);
    let same = osmosis::apply(&session, &store, &plan, true).await.unwrap();
    assert!(same.changes.is_empty() && same.others_holding.is_empty());
}
