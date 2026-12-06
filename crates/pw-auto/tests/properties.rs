#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Alpha properties edited on BRAIN for several alphas at once, mirrored locally once accepted; and
//! alphas compared side by side from the warehouse.

use std::sync::Arc;

use pw_auto::properties::{PropertyEdit, edit_properties};
use pw_brain::BrainClient;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::alphas::AlphaFilter;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bulk_edits_reach_brain_and_the_mirror() {
    let mock = MockBrain::start(MockConfig {
        email: "r@example.com".into(),
        password: "pw".into(),
        existing_alphas: 12,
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
    let all = store.alphas(&AlphaFilter::default()).unwrap();
    let ids: Vec<String> = all.iter().take(3).map(|a| a.alpha_id.clone()).collect();

    let edit = PropertyEdit {
        color: Some("green".into()),
        description: Some("Short-term reversal in liquid names".into()),
        add_tags: vec!["reversal".into()],
        ..PropertyEdit::default()
    };
    let mut asked = ids.clone();
    asked.push("NOPE".into());
    let r = edit_properties(&session, &store, None, &asked, &edit)
        .await
        .unwrap();
    assert_eq!((r.changed, r.failed), (3, 1), "{:?}", r.outcomes);
    let tagged = store
        .alphas(&AlphaFilter {
            tag: Some("reversal".into()),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(tagged.len(), 3);
    assert!(tagged.iter().all(|a| a.color.as_deref() == Some("GREEN")));
    let raw = store.alpha(&ids[0]).unwrap();
    assert_eq!(
        raw.regular.as_ref().and_then(|c| c.description.as_deref()),
        Some("Short-term reversal in liquid names")
    );
    // The mock kept the code next to the description.
    assert!(raw.regular.as_ref().and_then(|c| c.code.as_deref()).is_some());

    // Removing the tag and the colour; others keep theirs.
    let undo = PropertyEdit {
        color: Some(String::new()),
        remove_tags: vec!["reversal".into()],
        ..PropertyEdit::default()
    };
    let r = edit_properties(&session, &store, None, &ids[..1], &undo)
        .await
        .unwrap();
    assert_eq!(r.changed, 1);
    let green = store
        .alphas(&AlphaFilter {
            color: Some("GREEN".into()),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(green.len(), 2);
    let none = store
        .alphas(&AlphaFilter {
            color: Some("NONE".into()),
            ids: Some(vec![ids[0].clone()]),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(none.len(), 1);
    assert!(none[0].tags.iter().all(|t| t != "reversal"));
    assert_eq!(store.alpha_tags().unwrap(), vec![("reversal".to_string(), 2)]);

    // A bad colour is refused before anything is sent.
    assert!(
        edit_properties(
            &session,
            &store,
            None,
            &ids,
            &PropertyEdit {
                color: Some("ORANGE".into()),
                ..PropertyEdit::default()
            }
        )
        .await
        .is_err()
    );

    // Compared side by side: correlation needs daily PnL, so fetch it for two.
    pw_sync::pnl::sync_pnl(
        &session,
        &store,
        None,
        &pw_sync::pnl::PnlSyncOptions {
            alpha_ids: ids[..2].to_vec(),
            ..pw_sync::pnl::PnlSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    let c = store.compare_alphas(&ids).unwrap();
    assert_eq!(c.alphas.len(), 3);
    assert!(c.correlation[0][1].is_some());
    assert_eq!(c.correlation[0][2], None, "no PnL for the third");
    assert!(!c.years.is_empty());
    assert!(store.compare_alphas(&ids[..1]).is_err());
}
