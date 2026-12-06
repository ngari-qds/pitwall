#![allow(clippy::unwrap_used)]
//! A SuperAlpha mirrored from BRAIN hashes the way the Workbench hashes the same request, so it is
//! found as a duplicate and has a family for the integrity statistics.

use pw_auto::race::{ManualRequest, request_identity};
use pw_brain::{Alpha, Settings, SimulationKind};
use serde_json::json;

#[test]
fn a_mirrored_superalpha_hashes_like_the_workbench_request() {
    let req = ManualRequest {
        expression: String::new(),
        settings: Settings::usa_default(),
        label: None,
        hypothesis_id: None,
        kind: SimulationKind::Super,
        selection: Some("own && turnover < 0.3".into()),
        combo: Some("1".into()),
    };
    let (canonical, _) = request_identity(&req, &pw_fx::NoCatalog).unwrap();
    let alpha: Alpha = serde_json::from_value(json!({
        "id": "S1", "type": "SUPER", "status": "UNSUBMITTED",
        "selection": {"code": "own  &&  turnover < 0.3"},
        "combo": {"code": "1"}
    }))
    .unwrap();
    let hashes = pw_sync::code_hashes(&alpha).unwrap();
    assert_eq!(hashes.canonical_hash, canonical);
    assert!(hashes.family_hash.starts_with("super:"));
    // A regular alpha is unchanged.
    let regular: Alpha =
        serde_json::from_value(json!({"id": "R1", "type": "REGULAR", "regular": {"code": "rank(close)"}}))
            .unwrap();
    assert!(
        !pw_sync::code_hashes(&regular)
            .unwrap()
            .canonical_hash
            .starts_with("super:")
    );
}
