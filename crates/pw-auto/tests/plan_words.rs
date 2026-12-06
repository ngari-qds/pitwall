#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A mission planned from typed words without any AI: region, delay, data category and research
//! direction, whatever the letter case.

use std::sync::Arc;

use pw_brain::BrainClient;
use pw_fx::Structure;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_requests_plan_the_same_in_any_letter_case() {
    let mock = MockBrain::start(MockConfig {
        email: "r@example.com".into(),
        password: "pw".into(),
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
    pw_sync::catalog::sync_access(&session, &store, None)
        .await
        .unwrap();
    let eur = ScopeKey::new("EQUITY", "EUR", 1, "TOP2500");
    let field = |id: &str, ds: &str| {
        FieldRow::from_brain(&json!({
            "id": id, "description": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.9,
            "userCount": 100, "alphaCount": 1000
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &eur,
            &[
                field("close", "pv1"),
                field("returns", "pv1"),
                field("est_eps", "anl4"),
                field("est_rev", "anl4"),
            ],
        )
        .unwrap();
    let dataset = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({
            "id": id, "name": id, "category": {"id": cat}, "coverage": 0.9, "valueScore": 2.0,
            "userCount": 100, "alphaCount": 1000, "fieldCount": 2
        }))
        .unwrap()
    };
    store
        .upsert_datasets(&eur, &[dataset("pv1", "pv"), dataset("anl4", "analyst")])
        .unwrap();

    let lower = pw_auto::recommend::plan(&store, "i need eur d1 analyst, single dataset").unwrap();
    let upper = pw_auto::recommend::plan(&store, "I NEED EUR D1 ANALYST, SINGLE DATASET").unwrap();
    assert_eq!(lower.campaigns.len(), 1, "{:?}", lower.warnings);
    for p in [&lower, &upper] {
        let c = &p.campaigns[0].spec;
        assert_eq!((c.scope.region.as_str(), c.scope.delay), ("EUR", 1));
        assert_eq!(c.categories, vec!["analyst".to_string()]);
        assert_eq!(c.structures.len(), 1);
        assert_eq!(c.structures[0].structure, Structure::SingleDataset);
    }
    assert_eq!(lower.campaigns[0].spec, upper.campaigns[0].spec);

    // Other ways of saying a direction.
    for (words, want) in [
        ("eur d1 analyst one field", Structure::SingleField),
        ("Eur D1 Analyst across datasets", Structure::CrossDataset),
        ("eur delay 1 analyst single-field", Structure::SingleField),
    ] {
        let p = pw_auto::recommend::plan(&store, words).unwrap();
        assert_eq!(p.campaigns[0].spec.structures[0].structure, want, "{words}");
    }
}
