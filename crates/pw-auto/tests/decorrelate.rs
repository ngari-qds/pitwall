#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Decorrelation works on any alpha BRAIN gives this account, not only the ones stored here: an
//! id that is not stored is fetched (code, settings, status), kept, and its variants written.

use std::sync::Arc;

use pw_brain::BrainClient;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

#[tokio::test]
async fn an_alpha_not_stored_here_is_fetched_from_brain() {
    let mock = MockBrain::start(MockConfig {
        email: EMAIL.into(),
        password: PASSWORD.into(),
        existing_alphas: 6,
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
    session.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    let store = Store::open(dir.path().join("pitwall.db")).unwrap();
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();

    // Not synced: nothing about it is stored yet.
    assert!(store.alpha("EXIST00003").is_err());
    pw_auto::decorrelate::fetch_from_brain(&session, &store, " EXIST00003 ")
        .await
        .unwrap();
    let a = store.alpha("EXIST00003").unwrap();
    let code = a.regular.as_ref().and_then(|c| c.code.clone()).unwrap();
    assert_eq!(code, "-rank(ts_delta(close, 40))");
    assert!(a.settings.is_some(), "its settings came with it");

    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let plan = pw_auto::decorrelate::plan(&store, &catalog, "EXIST00003").unwrap();
    assert_eq!(plan.original.expression, code);
    assert!(!plan.variants.is_empty(), "variants of its idea");
    // It reads close only, and so does every variant.
    assert_eq!(plan.anatomy.fields, ["close"]);
    assert_eq!(plan.field.as_deref(), Some("close"));
    for v in &plan.variants {
        assert_eq!(
            pw_auto::genetic::fields_of(&v.expression, &catalog),
            ["close"],
            "{}",
            v.expression
        );
    }
    // Genetic engineering: its operators replaced, each offspring checked in its scope.
    let bred = pw_auto::decorrelate::genetic_for(
        &store,
        &catalog,
        "EXIST00003",
        pw_auto::decorrelate::Goal::Correlation,
        &pw_auto::genetic::GeneticSpec::default(),
    )
    .unwrap();
    assert!(!bred.is_empty());
    assert!(bred.iter().all(|v| v.method == "genetic"));
    assert!(
        bred.iter().any(|v| !v.expression.contains("ts_delta(")),
        "the time-series operator replaced"
    );
    assert!(
        bred.iter().any(|v| !v.expression.contains("rank(")),
        "the rank replaced"
    );

    // An id BRAIN does not know says so.
    let err = pw_auto::decorrelate::fetch_from_brain(&session, &store, "NOSUCHALPHA")
        .await
        .unwrap_err();
    assert!(err.contains("NOSUCHALPHA"), "{err}");
    assert!(
        pw_auto::decorrelate::fetch_from_brain(&session, &store, "  ")
            .await
            .is_err()
    );
}
