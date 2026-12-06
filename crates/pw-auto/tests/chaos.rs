#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Chaos (roadmap 4.8): the driver is killed at random points (any await: mid-send, mid-poll,
//! mid-reconciliation) and restarted, again and again. At the end every simulation has exactly one
//! result, and BRAIN ran each request exactly once: an interrupted send is reconciled against what
//! BRAIN created, never blindly resent.

use std::sync::Arc;
use std::time::Duration;

use pw_auto::driver;
use pw_auto::race::{self, ManualRequest};
use pw_brain::{BrainClient, Settings};
use pw_governor::{Governor, GovernorConfig};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::queue::SEND_TIMEOUT_MS;

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

/// A small deterministic generator, so a failure can be replayed.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn random_kills_lose_nothing_and_duplicate_nothing() {
    let mock = MockBrain::start(MockConfig {
        email: EMAIL.into(),
        password: PASSWORD.into(),
        polls_before_complete: 1,
        // BRAIN accepts a simulation, then answers a little later: kills land in between too.
        reply_delay: Duration::from_millis(15),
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
    let path = dir.path().join("pitwall.db");
    let governor = Governor::new(GovernorConfig::default());

    // 200 simulations: twenty multi-simulation jobs of ten.
    let requests: Vec<ManualRequest> = (0..200)
        .map(|i| ManualRequest {
            expression: format!("rank(ts_mean(returns, {}))", i + 2),
            settings: Settings::usa_default(),
            label: None,
            hypothesis_id: None,
            kind: Default::default(),
            selection: None,
            combo: None,
        })
        .collect();
    {
        let store = Store::open(&path).unwrap();
        let q = race::queue_manual(&store, &pw_fx::NoCatalog, &requests, false).unwrap();
        assert_eq!(q.iter().filter(|x| x.trial_id.is_some()).count(), 200);
    }

    let mut rng = Lcg(0x5EED);
    let mut kills = 0;
    let mut restarts = 0;
    let mut reconciled = driver::Reconciled::default();
    for round in 0..2_000 {
        // Each round is a fresh process: the database is reopened and recovered.
        let store = Store::open(&path).unwrap();
        if round > 0 {
            restarts += 1;
            // The process that died may have been mid-send: by now its send would have ended.
            store
                .orphan_stale_sends(pw_store::now_ms() + SEND_TIMEOUT_MS + 1)
                .unwrap();
            driver::recover(&store).unwrap();
            // Let the reconciliation window pass for sends that never reached BRAIN.
            let jump = pw_store::now_ms() + driver::RECONCILE_WINDOW_MS + 120_000;
            match tokio::time::timeout(
                Duration::from_millis(rng.next(40)),
                driver::reconcile_at(&session, &store, jump),
            )
            .await
            {
                Ok(r) => {
                    let r = r.unwrap();
                    reconciled.found += r.found;
                    reconciled.requeued += r.requeued;
                }
                Err(_) => {
                    kills += 1;
                    continue;
                }
            }
        }
        // Run the driver for a few steps, then kill it at a random moment.
        let budget = Duration::from_millis(1 + rng.next(60));
        let run = async {
            for _ in 0..50 {
                driver::step(&session, &store, &governor).await.unwrap();
            }
        };
        if tokio::time::timeout(budget, run).await.is_err() {
            kills += 1;
        }
        let trials = store.manual_trials(500).unwrap();
        if trials.iter().all(|t| t.state == "done" || t.state == "failed") {
            break;
        }
    }

    // A last restart runs to the end uninterrupted (on a loaded machine the random budgets can be
    // too short for every step to finish within the rounds above).
    let store = Store::open(&path).unwrap();
    // Sends cut off by the last kill become orphans stamped at `later`; the reconcile below looks
    // from past their whole window, so each is either found at BRAIN or sent again.
    let later = pw_store::now_ms() + SEND_TIMEOUT_MS + 1;
    store.orphan_stale_sends(later).unwrap();
    driver::recover(&store).unwrap();
    let jump = later + driver::RECONCILE_WINDOW_MS + 120_000;
    let r = driver::reconcile_at(&session, &store, jump).await.unwrap();
    reconciled.found += r.found;
    reconciled.requeued += r.requeued;
    // Bounded by time, not steps: a step that finds nothing due returns at once.
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    while std::time::Instant::now() < deadline {
        let c = store.queue_counts().unwrap();
        if c.queued + c.sending + c.sent + c.orphaned == 0 {
            break;
        }
        let r = driver::step(&session, &store, &governor).await.unwrap();
        if r.sent == 0 && r.finished.is_empty() && r.failed.is_empty() {
            tokio::time::sleep(driver::next_wait(&store).min(Duration::from_millis(50))).await;
        }
    }
    let trials = store.manual_trials(500).unwrap();
    assert_eq!(trials.len(), 200);
    let failed: Vec<_> = trials.iter().filter(|t| t.state != "done").collect();
    if !failed.is_empty() {
        for j in store.jobs(&[], 500).unwrap() {
            if j.state != "done" {
                eprintln!("JOB {j:?}");
            }
        }
        eprintln!("COUNTS {:?}", store.queue_counts().unwrap());
    }
    assert!(
        failed.is_empty(),
        "{} not done after {kills} kills: {:?}",
        failed.len(),
        failed.first()
    );
    assert!(
        trials.iter().all(|t| t.alpha_id.is_some()),
        "every simulation has its alpha"
    );
    assert_eq!(
        mock.simulations_started(),
        200,
        "BRAIN ran each request exactly once ({kills} kills, {restarts} restarts)"
    );
    assert!(kills > 10, "the test killed the driver often ({kills})");
    eprintln!(
        "{kills} kills, {restarts} restarts, interrupted sends: {} found at BRAIN, {} never reached it",
        reconciled.found, reconciled.requeued
    );
    assert!(
        reconciled.found > 0,
        "some sends reached BRAIN before the kill and were reconciled"
    );
    assert!(
        reconciled.requeued > 0,
        "some kills came before the send reached BRAIN"
    );
    let c = store.queue_counts().unwrap();
    assert_eq!((c.queued, c.sending, c.sent, c.orphaned), (0, 0, 0, 0));
}
