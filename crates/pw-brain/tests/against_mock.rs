#![allow(clippy::unwrap_used)] // test plumbing

//! End-to-end tests of the client against the in-process mock BRAIN server.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use pw_brain::paging::list_all_alphas;
use pw_brain::{
    AlphaQuery, AuthOutcome, BrainClient, BrainError, CallRecord, CatalogScope, Fetch, Observer, Settings,
    SimulationPoll, SimulationRequest, SimulationStatus,
};
use pw_mock_brain::{MockBrain, MockConfig};

async fn mock(cfg: MockConfig) -> (MockBrain, BrainClient, MockConfig) {
    let m = MockBrain::start(cfg.clone()).await.unwrap();
    let c = BrainClient::new(&m.base_url()).unwrap();
    (m, c, cfg)
}

async fn signed_in(cfg: MockConfig) -> (MockBrain, BrainClient) {
    let (m, c, cfg) = mock(cfg).await;
    match c
        .authenticate(&cfg.email, &cfg.password, Some(14_400))
        .await
        .unwrap()
    {
        AuthOutcome::Authenticated(_) => {}
        other => panic!("expected sign-in, got {other:?}"),
    }
    (m, c)
}

async fn finish(c: &BrainClient, location: &url::Url) -> pw_brain::SimulationResult {
    for _ in 0..50 {
        match c.poll_simulation(location).await.unwrap() {
            SimulationPoll::Pending { retry_after, .. } => tokio::time::sleep(retry_after).await,
            SimulationPoll::Finished(r) => return r,
        }
    }
    panic!("simulation never finished");
}

async fn ready<T>(mut f: impl AsyncFnMut() -> pw_brain::Result<Fetch<T>>) -> T {
    for _ in 0..20 {
        match f().await.unwrap() {
            Fetch::Ready(t) => return t,
            Fetch::Wait(d) => tokio::time::sleep(d).await,
        }
    }
    panic!("resource never became ready");
}

#[tokio::test]
async fn reads_active_competitions_and_account_membership() {
    let (_m, client) = signed_in(MockConfig::default()).await;
    let now = "2026-12-15T20:00:00Z".parse().unwrap();
    let page = client.competitions(now, 0).await.unwrap();
    assert_eq!(page.count, 1);
    let event = client.competition("MOCKCOMP").await.unwrap();
    assert_eq!(page.results, vec![event.clone()]);
    assert!(event.accepts_alpha(now));
    let ipc = serde_json::to_value(event).unwrap();
    assert!(ipc.get("leaderboard").is_none());
    assert!(matches!(
        client.competition("unknown").await,
        Err(BrainError::Http { status: 404, .. })
    ));
}

#[tokio::test]
async fn sign_in_status_and_sign_out() {
    let (_m, c, cfg) = mock(MockConfig::default()).await;
    assert!(c.auth_status().await.unwrap().is_none());

    let AuthOutcome::Authenticated(session) = c.authenticate(&cfg.email, &cfg.password, None).await.unwrap()
    else {
        panic!("sign-in failed");
    };
    assert_eq!(session.info.user_id, "MOCK0001");
    assert!(session.info.permissions.contains(&"MULTI_SIMULATION".to_string()));

    let status = c.auth_status().await.unwrap().unwrap();
    assert!(status.expires_in > 14_000);

    c.sign_out().await.unwrap();
    assert!(!c.has_token());
    assert!(c.auth_status().await.unwrap().is_none());
}

#[tokio::test]
async fn wrong_password_is_reported() {
    let (_m, c, cfg) = mock(MockConfig::default()).await;
    let out = c.authenticate(&cfg.email, "nope", None).await.unwrap();
    assert_eq!(out, AuthOutcome::InvalidCredentials);
}

#[tokio::test]
async fn biometric_flow() {
    let (m, c, cfg) = mock(MockConfig {
        require_biometric: true,
        ..MockConfig::default()
    })
    .await;
    let AuthOutcome::BiometricRequired { url } =
        c.authenticate(&cfg.email, &cfg.password, None).await.unwrap()
    else {
        panic!("expected a biometric challenge");
    };
    assert!(url.as_str().contains("/authentication/persona?inquiry="));
    // Not completed in the browser yet.
    assert!(
        c.complete_biometric(&url, &cfg.email, &cfg.password)
            .await
            .unwrap()
            .is_none()
    );
    m.approve_biometric();
    let session = c
        .complete_biometric(&url, &cfg.email, &cfg.password)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.info.user_id, "MOCK0001");
    assert!(c.auth_status().await.unwrap().is_some());
}

#[tokio::test]
async fn expired_token_surfaces_as_unauthorized() {
    let (m, c) = signed_in(MockConfig::default()).await;
    m.expire_tokens();
    assert!(c.auth_status().await.unwrap().is_none());
    let err = c.simulation_options().await.unwrap_err();
    assert!(matches!(err, BrainError::Unauthorized));
    assert!(err.needs_session());
}

#[tokio::test]
async fn single_simulation_end_to_end() {
    let (m, c) = signed_in(MockConfig {
        recordsets_need_retry: true,
        ..MockConfig::default()
    })
    .await;
    let created = c
        .create_simulation(&[SimulationRequest::regular(
            "rank(-returns)",
            Settings::usa_default(),
        )])
        .await
        .unwrap();
    assert_eq!(created.limits.daily_limit, Some(5000));
    assert_eq!(created.limits.daily_remaining, Some(4999));

    let result = finish(&c, &created.location).await;
    assert_eq!(result.status, Some(SimulationStatus::Complete));
    let alpha_id = result.alpha.unwrap();

    let alpha = ready(async || c.get_alpha(&alpha_id).await).await;
    assert_eq!(alpha.regular.unwrap().code.as_deref(), Some("rank(-returns)"));
    assert!(alpha.in_sample.unwrap().sharpe.is_some());

    // First record-set request answers Retry-After; the helper waits and retries.
    let pnl = ready(async || c.recordset(&alpha_id, "daily-pnl").await).await;
    assert_eq!(pnl.rows, 2520);
    assert_eq!(pnl.numbers("pnl").unwrap().len(), 2520);

    let checks = ready(async || c.check(&alpha_id).await).await;
    assert_eq!(checks.len(), 3);

    let corr = ready(async || c.self_correlation(&alpha_id).await).await;
    assert!(corr.max.is_some());
    assert_eq!(corr.table.rows, 3);

    let patched = c
        .set_properties(
            &alpha_id,
            &serde_json::json!({"tags": ["pitwall"], "color": "GREEN"}),
        )
        .await
        .unwrap();
    assert_eq!(patched["color"], "GREEN");
    assert_eq!(m.simulations_started(), 1);
}

#[tokio::test]
async fn multi_simulation_has_children() {
    let (m, c) = signed_in(MockConfig::default()).await;
    let reqs: Vec<_> = ["rank(close)", "rank(open)", "rank(volume)"]
        .iter()
        .map(|e| SimulationRequest::regular(*e, Settings::usa_default()))
        .collect();
    let created = c.create_simulation(&reqs).await.unwrap();
    let parent = finish(&c, &created.location).await;
    assert_eq!(parent.children.len(), 3);
    for child in &parent.children {
        let url = c.base_url().join(&format!("/simulations/{child}")).unwrap();
        let r = finish(&c, &url).await;
        assert!(r.status.unwrap().succeeded());
        assert!(r.alpha.is_some());
    }
    assert_eq!(m.simulations_started(), 3);
    assert_eq!(m.quota_remaining(), 4997);
}

#[tokio::test]
async fn a_parent_without_an_id_still_reports_its_children() {
    // BRAIN's parent is `{"children": [...], "type", "settings", "status"}` with no `id`; when a
    // child fails the parent says ERROR, and every child still carries its own result.
    let (_m, c) = signed_in(MockConfig::default()).await;
    let reqs: Vec<_> = ["rank(close)", "SYNTAX_ERROR(", "rank(volume)"]
        .iter()
        .map(|e| SimulationRequest::regular(*e, Settings::usa_default()))
        .collect();
    let created = c.create_simulation(&reqs).await.unwrap();
    let parent = finish(&c, &created.location).await;
    assert_eq!(parent.children.len(), 3);
    assert!(!parent.id.is_empty(), "the id comes from the polled URL");
    assert_eq!(parent.status, Some(pw_brain::SimulationStatus::Error));
    let mut alphas = 0;
    for child in &parent.children {
        let url = c.base_url().join(&format!("/simulations/{child}")).unwrap();
        let r = finish(&c, &url).await;
        if r.alpha.is_some() {
            alphas += 1;
        } else {
            assert!(r.message.is_some());
        }
    }
    assert_eq!(alphas, 2);
}

#[tokio::test]
async fn languages_and_regions_go_out_the_way_brain_takes_them() {
    let (_m, c) = signed_in(MockConfig::default()).await;
    // A form that picked PYTHON for a Fast Expression: BRAIN refuses it with its own words.
    let mut python = Settings::usa_default();
    python.language = "PYTHON".into();
    let err = c
        .create_simulation(&[SimulationRequest::regular("rank(close)", python.clone())])
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("not allowed for language PYTHON"),
        "{err}"
    );
    // Fitted, the same request goes through as FASTEXPR.
    python.fit_language(true);
    assert_eq!(python.language, "FASTEXPR");
    c.create_simulation(&[SimulationRequest::regular("rank(close)", python)])
        .await
        .unwrap();
    // A real Python alpha keeps Python, with BRAIN's Python rules applied.
    let mut py = Settings::usa_default();
    py.language = "PYTHON".into();
    py.fit_language(false);
    assert_eq!((py.unit_handling.as_str(), py.nan_handling.as_str()), ("", "ON"));
    let body = serde_json::to_value(SimulationRequest::regular("x", py)).unwrap();
    assert!(body["settings"].get("unitHandling").is_none());
    // Region ALL is REGION_AGNOSTIC on the wire, and reads back as a regular alpha.
    let mut all = Settings::usa_default();
    all.region = "ALL".into();
    all.universe = "TOP3000".into();
    let req = SimulationRequest::regular("rank(close)", all);
    let body = serde_json::to_value(&req).unwrap();
    assert_eq!(body["type"], "REGION_AGNOSTIC");
    let back: SimulationRequest = serde_json::from_value(body).unwrap();
    assert_eq!(back, req);
    let created = c.create_simulation(&[req]).await.unwrap();
    let done = finish(&c, &created.location).await;
    assert!(done.alpha.is_some());
}

#[tokio::test]
async fn quota_exhaustion_is_rate_limited() {
    let (m, c) = signed_in(MockConfig::default()).await;
    m.set_quota_remaining(1);
    let reqs = vec![
        SimulationRequest::regular("rank(close)", Settings::usa_default()),
        SimulationRequest::regular("rank(open)", Settings::usa_default()),
    ];
    match c.create_simulation(&reqs).await.unwrap_err() {
        BrainError::RateLimited { retry_after } => assert_eq!(retry_after, Some(Duration::from_secs(3600))),
        other => panic!("expected rate limit, got {other:?}"),
    }
    assert_eq!(m.simulations_started(), 0);
}

#[tokio::test]
async fn validation_and_simulation_errors() {
    let (_m, c) = signed_in(MockConfig::default()).await;
    let mut bad = SimulationRequest::regular("x", Settings::usa_default());
    bad.regular = None;
    assert!(matches!(
        c.create_simulation(&[bad]).await.unwrap_err(),
        BrainError::Validation(_)
    ));

    let created = c
        .create_simulation(&[SimulationRequest::regular(
            "rank(SYNTAX_ERROR",
            Settings::usa_default(),
        )])
        .await
        .unwrap();
    let r = finish(&c, &created.location).await;
    assert_eq!(r.status, Some(SimulationStatus::Error));
    assert_eq!(r.location.unwrap().line, Some(1));
}

#[tokio::test]
async fn transient_server_errors_are_classified() {
    let (m, c) = signed_in(MockConfig::default()).await;
    m.fail_next(503, 1);
    let err = c.simulation_options().await.unwrap_err();
    assert!(err.is_transient(), "{err:?}");
    assert!(c.simulation_options().await.is_ok());
}

#[tokio::test]
async fn full_history_listing_bisects_past_the_offset_ceiling() {
    let (_m, c) = signed_in(MockConfig {
        existing_alphas: 2_300,
        ..MockConfig::default()
    })
    .await;
    // A naive offset beyond the ceiling is refused.
    let mut q = AlphaQuery {
        limit: 50,
        offset: 1_000,
        ..AlphaQuery::default()
    };
    assert!(matches!(
        c.list_alphas(&q).await.unwrap_err(),
        BrainError::Validation(_)
    ));
    q.offset = 0;

    let from: DateTime<Utc> = DateTime::from_timestamp(1_600_000_000, 0).unwrap();
    let before: DateTime<Utc> = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
    let (all, stats) = list_all_alphas(&c, &q, from, before).await.unwrap();
    assert_eq!(all.len(), 2_300);
    assert!(stats.windows > 3, "{stats:?}");
}

#[tokio::test]
async fn catalog_endpoints() {
    let (_m, c) = signed_in(MockConfig::default()).await;
    let scope = CatalogScope {
        instrument_type: "EQUITY".into(),
        region: "USA".into(),
        delay: 1,
        universe: "TOP3000".into(),
    };
    assert_eq!(c.datasets(&scope).await.unwrap().count, 2);
    let all = c.data_fields(&scope, None, 50, 0).await.unwrap();
    assert!(all.results.iter().any(|f| f["type"] == "VECTOR"));
    let pv1 = c.data_fields(&scope, Some("pv1"), 50, 0).await.unwrap();
    assert!(!pv1.results.is_empty());
    assert!(
        pv1.results.iter().all(|f| f["dataset"]["id"] == "pv1"),
        "filtered by dataset"
    );
    // Another region's catalog differs, as accounts' and regions' data do.
    let eur = CatalogScope {
        region: "EUR".into(),
        universe: "TOP2500".into(),
        ..scope.clone()
    };
    let eur_sets = c.datasets(&eur).await.unwrap();
    assert!(eur_sets.results.iter().any(|d| d["id"] == "fnd6"));
    assert!(!eur_sets.results.iter().any(|d| d["id"] == "news12"));
    let ops = c.operators().await.unwrap();
    assert!(ops.iter().any(|o| o["name"] == "ts_rank"));
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CallRecord>>);

impl Observer for Recorder {
    fn on_call(&self, call: &CallRecord) {
        self.0.lock().unwrap().push(call.clone());
    }
}

#[tokio::test]
async fn observer_sees_templates_not_ids() {
    let cfg = MockConfig::default();
    let m = MockBrain::start(cfg.clone()).await.unwrap();
    let rec = Arc::new(Recorder::default());
    let c = BrainClient::with_observer(&m.base_url(), Some(rec.clone())).unwrap();
    c.authenticate(&cfg.email, &cfg.password, None).await.unwrap();
    let created = c
        .create_simulation(&[SimulationRequest::regular("rank(close)", Settings::usa_default())])
        .await
        .unwrap();
    let r = finish(&c, &created.location).await;
    let _ = c.get_alpha(r.alpha.as_deref().unwrap()).await.unwrap();

    let calls = rec.0.lock().unwrap();
    let endpoints: Vec<&str> = calls.iter().map(|c| c.endpoint).collect();
    assert!(endpoints.contains(&"/simulations/{id}"));
    assert!(endpoints.contains(&"/alphas/{id}"));
    assert!(calls.iter().any(|c| c.limits.daily_remaining == Some(4999)));
    assert!(calls.iter().all(|c| !c.endpoint.contains('A')));
}
