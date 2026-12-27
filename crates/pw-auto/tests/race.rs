#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Race Control against the mock BRAIN: Workbench simulations go through the crash-safe queue,
//! repeats are reused instead of re-simulated, settings follow the account's options, and nothing is
//! submitted until the review is complete and a person asks.

use std::sync::Arc;

use pw_auto::driver;
use pw_auto::race::{self, Duplicate, ManualRequest, SubmitOutcome};
use pw_brain::{BrainClient, Settings};
use pw_governor::{Governor, GovernorConfig};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::race::ReviewStep;

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

#[test]
fn potential_alpha_alert_skips_untrusted_winners_and_carries_fitness() {
    let store = Store::open_in_memory().unwrap();
    for (id, sharpe, fitness, two_year) in [
        ("flat", 2.9, 2.5, 0.0),
        ("implausible", 5.1, 2.4, 1.0),
        ("trusted", -1.8, -1.3, 1.0),
        ("lower", 1.6, 1.4, 1.0),
    ] {
        let alpha = serde_json::from_value(serde_json::json!({
            "id": id, "type": "REGULAR", "is": { "sharpe": sharpe, "fitness": fitness,
                "checks": [{ "name": "LOW_2Y_SHARPE", "result": "WARNING", "value": two_year }] }
        })).unwrap();
        store.upsert_alpha(&alpha, None).unwrap();
    }
    let batch = driver::BatchDone {
        finished: ["flat", "implausible", "trusted", "lower"].into_iter()
            .map(|id| (format!("trial-{id}"), id.to_owned())).collect(),
        ..Default::default()
    };
    assert_eq!(batch.best_trusted(&store), Some(("trusted".into(), -1.8, -1.3)));
    assert_eq!(store.notice_sharpe().unwrap(), 1.58);
}

async fn rig() -> (
    MockBrain,
    tempfile::TempDir,
    Arc<SessionManager>,
    Arc<Store>,
    Arc<Governor>,
) {
    rig_with(MockConfig::default()).await
}

async fn rig_with(
    cfg: MockConfig,
) -> (
    MockBrain,
    tempfile::TempDir,
    Arc<SessionManager>,
    Arc<Store>,
    Arc<Governor>,
) {
    let mock = MockBrain::start(MockConfig {
        email: EMAIL.into(),
        password: PASSWORD.into(),
        ..cfg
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
    let store = Arc::new(Store::open(dir.path().join("pitwall.db")).unwrap());
    // What the account may use, as the Data screen would have synced it.
    pw_sync::catalog::sync_access(&session, &store, None)
        .await
        .unwrap();
    (
        mock,
        dir,
        session,
        store,
        Governor::new(GovernorConfig::default()),
    )
}

fn usa() -> Settings {
    let mut s = Settings::usa_default();
    s.neutralization = "SUBINDUSTRY".into();
    s
}

fn req(expression: &str, settings: Settings) -> ManualRequest {
    ManualRequest {
        expression: expression.into(),
        settings,
        label: Some("test".into()),
        hypothesis_id: None,
        kind: Default::default(),
        selection: None,
        combo: None,
    }
}

async fn drain(session: &SessionManager, store: &Store, governor: &Arc<Governor>) {
    // Jobs wait for a concurrency slot, so a big batch takes a few poll rounds.
    for _ in 0..1000 {
        driver::step(session, store, governor).await.unwrap();
        let c = store.queue_counts().unwrap();
        if c.queued + c.sending + c.sent == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    panic!("the queue did not drain: {:?}", store.queue_counts().unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workbench_simulations_reuse_repeats_and_submit_only_after_review() {
    let (mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;

    // Settings the account is not offered are refused before anything is sent.
    let mut eur0 = usa();
    eur0.region = "EUR".into();
    eur0.delay = 0;
    eur0.universe = "TOP2500".into();
    let pf = race::preflight(&store, &catalog, &req("rank(close)", eur0)).unwrap();
    assert!(
        !pf.settings_problems.is_empty(),
        "EUR has no delay 0 in this account"
    );
    assert_eq!(pf.cost, 0);
    let mut bad_neutral = usa();
    bad_neutral.neutralization = "COUNTRY".into();
    assert!(
        !race::settings_problems(&store, &bad_neutral).unwrap().is_empty(),
        "USA does not offer COUNTRY here"
    );

    // Ten expressions, sent as one multi-simulation; a broken one is reported, not sent.
    let mut requests: Vec<ManualRequest> = [3, 5, 10, 21, 42, 63, 126, 252, 7, 14]
        .iter()
        .map(|w| req(&format!("rank(ts_mean(returns, {w}))"), usa()))
        .collect();
    requests.push(req("rank(ts_mean(close, 5)", usa()));
    let pf = race::preflight(&store, &catalog, &requests[0]).unwrap();
    assert!(pf.simulatable && pf.settings_problems.is_empty() && pf.duplicate.is_none());
    assert_eq!(pf.cost, 1);
    let queued = race::queue_manual(&store, &catalog, &requests, false).unwrap();
    assert_eq!(queued.iter().filter(|q| q.job_id.is_some()).count(), 10);
    assert!(queued[10].error.is_some());
    let jobs: std::collections::HashSet<_> = queued.iter().filter_map(|q| q.job_id.clone()).collect();
    assert_eq!(jobs.len(), 1, "same settings: one multi-simulation");
    let before = mock
        .calls()
        .iter()
        .filter(|c| c.starts_with("POST /simulations"))
        .count();
    drain(&session, &store, &governor).await;
    assert_eq!(
        mock.calls()
            .iter()
            .filter(|c| c.starts_with("POST /simulations"))
            .count()
            - before,
        1
    );

    let trials = store.manual_trials(50).unwrap();
    assert_eq!(trials.len(), 10);
    assert!(
        trials
            .iter()
            .all(|t| t.state == "done" && t.alpha_id.is_some() && t.sharpe.is_some())
    );
    assert_eq!(trials[0].label.as_deref(), Some("test"));

    // The same request again is reused at no cost, however it is written.
    let again = race::queue_manual(
        &store,
        &catalog,
        &[req("rank( ts_mean(returns,3) )", usa())],
        false,
    )
    .unwrap();
    assert!(matches!(again[0].reused, Some(Duplicate::Trial { .. })));
    assert!(again[0].job_id.is_none());
    assert_eq!(
        race::preflight(&store, &catalog, &req("rank(ts_mean(returns, 3))", usa()))
            .unwrap()
            .cost,
        0
    );

    // Submitting: refused until the review is complete; then one click submits.
    let alpha = trials[0].alpha_id.clone().unwrap();
    assert!(
        race::submit(&session, &store, &catalog, &alpha, false)
            .await
            .is_err()
    );
    let mut ready = None;
    for t in &trials {
        let a = t.alpha_id.clone().unwrap();
        for step in [
            ReviewStep::Checks,
            ReviewStep::SelfCorrelation,
            ReviewStep::Merged,
        ] {
            assert!(race::fetch_step(&session, &store, &a, step).await.unwrap());
        }
        let r = race::review(&store, &catalog, &a, false).unwrap();
        assert_eq!(r.checklist.len(), 12);
        assert!(!r.ready);
        let brain_ok = r
            .checklist
            .iter()
            .filter(|c| c.key == "checks" || c.key == "selfCorrelation" || c.key == "drawdown")
            .all(|c| c.state == "pass" || c.state == "warn");
        if !brain_ok {
            continue;
        }
        // On top of BRAIN's checks, the research items are open here (no hypothesis, robustness
        // not run, no description). Each can be accepted as it is, with a written reason.
        assert!(
            r.blockers
                .iter()
                .any(|b| b.starts_with("A hypothesis is attached"))
        );
        assert!(race::waive(&store, &a, "checks", "trust me").is_err());
        assert!(
            race::waive(&store, &a, "drawdown", "trust me").is_err(),
            "never waived"
        );
        assert!(race::waive(&store, &a, "deflated", "  ").is_err());
        for c in r
            .checklist
            .iter()
            .filter(|c| c.required && (c.state == "fail" || c.state == "pending"))
        {
            assert!(c.waivable, "{} is BRAIN's to decide", c.key);
            race::waive(&store, &a, &c.key, "test: accepted as it is").unwrap();
        }
        let r = race::review(&store, &catalog, &a, false).unwrap();
        assert!(r.ready, "{:?}", r.blockers);
        assert!(
            r.checklist
                .iter()
                .any(|c| c.key == "hypothesis" && c.waiver.is_some())
        );
        ready = Some(a);
        break;
    }
    let ready = ready.expect("one of ten mock alphas passes the checks");
    // A consultant also needs production correlation.
    assert!(!race::review(&store, &catalog, &ready, true).unwrap().ready);
    assert!(store.review_record(&ready).unwrap().merged.is_some());
    assert_eq!(
        race::submit(&session, &store, &catalog, &ready, false)
            .await
            .unwrap(),
        SubmitOutcome::Submitted
    );
    let after = race::review(&store, &catalog, &ready, false).unwrap();
    assert!(!after.ready, "already submitted");
    assert_eq!(after.status.as_deref(), Some("ACTIVE"));
    assert!(store.review_record(&ready).unwrap().submitted_at.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_simulation_can_be_cancelled_before_it_is_sent() {
    let (_mock, _dir, _session, store, _g) = rig().await;
    let q = race::queue_manual(&store, &pw_fx::NoCatalog, &[req("rank(volume)", usa())], false).unwrap();
    let trial = q[0].trial_id.clone().unwrap();
    store.cancel_manual_trial(&trial).unwrap();
    assert_eq!(store.manual_trials(5).unwrap()[0].state, "cancelled");
    assert!(store.cancel_manual_trial(&trial).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn superalphas_have_their_own_settings_parts_and_jobs() {
    let (mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    // The account's SuperAlpha settings: the selection settings come with the type.
    let settings = race::settings_for_kind(
        &store,
        pw_brain::SimulationKind::Super,
        None,
        Some("USA"),
        Some(1),
        None,
        &serde_json::Map::new(),
    )
    .unwrap();
    assert_eq!(settings.selection_handling.as_deref(), Some("POSITIVE"));
    assert_eq!(settings.selection_limit, Some(10));
    let regular =
        race::settings_for(&store, None, Some("USA"), Some(1), None, &serde_json::Map::new()).unwrap();
    assert!(
        regular.selection_limit.is_none(),
        "a regular alpha takes no selection settings"
    );

    let sa = |selection: &str, combo: &str| ManualRequest {
        expression: String::new(),
        settings: settings.clone(),
        label: Some("super".into()),
        hypothesis_id: None,
        kind: pw_brain::SimulationKind::Super,
        selection: Some(selection.into()),
        combo: Some(combo.into()),
    };
    // Both parts are checked, each in its own scope.
    let pf = race::preflight(&store, &catalog, &sa("rank(turnover)", "")).unwrap();
    assert!(!pf.simulatable && pf.parts.len() == 2);
    assert_eq!(
        pf.parts[1].first_error.as_deref(),
        Some("the combo expression is empty")
    );
    let good = sa("rank(-self_corr)", "generate_stats(alpha)");
    let pf = race::preflight(&store, &catalog, &good).unwrap();
    assert!(pf.simulatable && pf.settings_problems.is_empty(), "{pf:?}");
    assert_eq!(pf.cost, 1);

    // Two SuperAlphas and a regular alpha: each SuperAlpha goes on its own.
    let queued = race::queue_manual(
        &store,
        &catalog,
        &[
            good.clone(),
            sa("rank(-prod_corr)", "generate_stats(alpha)"),
            req("rank(close)", usa()),
        ],
        false,
    )
    .unwrap();
    let jobs: std::collections::HashSet<_> = queued.iter().filter_map(|q| q.job_id.clone()).collect();
    assert_eq!(jobs.len(), 3, "{queued:?}");
    drain(&session, &store, &governor).await;
    let trials = store.manual_trials(10).unwrap();
    let supers: Vec<_> = trials.iter().filter(|t| t.kind == "SUPER").collect();
    assert_eq!(supers.len(), 2);
    assert!(
        supers.iter().all(|t| t.state == "done" && t.alpha_id.is_some()),
        "{supers:?}"
    );
    let body = mock
        .calls()
        .iter()
        .filter(|c| c.starts_with("POST /simulations"))
        .count();
    assert_eq!(body, 3);
    // The same SuperAlpha again reuses the earlier result.
    let again = race::preflight(&store, &catalog, &good).unwrap();
    assert!(again.duplicate.is_some() && again.cost == 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn robustness_instruments_cost_what_is_missing_and_run_as_linked_diagnostics() {
    use pw_auto::robust::{self, INSTRUMENTS, Instrument};
    let (_mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;

    // The alpha, and one of its plateau neighbours simulated already.
    race::queue_manual(
        &store,
        &catalog,
        &[
            req("rank(ts_mean(returns, 21))", usa()),
            req("rank(ts_mean(returns, 42))", usa()),
        ],
        false,
    )
    .unwrap();
    drain(&session, &store, &governor).await;
    let trials = store.manual_trials(10).unwrap();
    let base = trials
        .iter()
        .find(|t| t.expression == "rank(ts_mean(returns, 21), rate=2)")
        .unwrap();
    let alpha = base.alpha_id.clone().unwrap();

    let r = robust::robustness(&store, &catalog, &alpha).unwrap();
    assert_eq!(r.base_trial.as_deref(), Some(base.id.as_str()));
    let plateau = r.instrument(Instrument::Plateau).unwrap();
    let labels: Vec<&str> = plateau.variants.iter().map(|v| v.label.as_str()).collect();
    assert_eq!(labels, ["window 21 → 10", "window 21 → 42"]);
    assert_eq!(plateau.cost, 1, "the 42-day neighbour exists already");
    assert_eq!(plateau.variants[1].state.as_deref(), Some("done"));
    let ablation = r.instrument(Instrument::Ablation).unwrap();
    assert!(
        ablation
            .variants
            .iter()
            .any(|v| v.expression == "ts_mean(returns, 21)")
    );
    let rank = r.instrument(Instrument::Rank).unwrap();
    assert!(
        rank.variants.is_empty() && rank.verdict.state == "skip",
        "ranked already"
    );
    assert!(
        !r.instrument(Instrument::Neutralization)
            .unwrap()
            .variants
            .is_empty(),
        "the account offers other rungs"
    );
    assert!(
        r.instrument(Instrument::Neutralization)
            .unwrap()
            .variants
            .iter()
            .all(|v| v.settings.neutralization != "SUBINDUSTRY")
    );
    assert_eq!(
        r.cost,
        r.instruments.iter().map(|i| i.cost).sum::<u32>(),
        "the total is what is missing"
    );
    assert!(r.free.iter().any(|f| f.key == "stability"));

    // Run everything; existing results are not simulated again.
    let queued = robust::queue_robustness(&store, &catalog, &alpha, &INSTRUMENTS).unwrap();
    assert_eq!(
        queued.iter().filter(|q| q.trial_id.is_some()).count() as u32,
        r.cost
    );
    drain(&session, &store, &governor).await;
    let after = robust::robustness(&store, &catalog, &alpha).unwrap();
    assert_eq!(after.cost, 0);
    for i in &after.instruments {
        assert_ne!(
            i.verdict.state, "pending",
            "{:?}: {}",
            i.instrument, i.verdict.detail
        );
    }
    assert!(
        after
            .instrument(Instrument::Plateau)
            .unwrap()
            .verdict
            .detail
            .starts_with("plateau score")
    );
    // They are diagnostics linked to the alpha's trial, and never wait in the unfiled inbox.
    let diag = store
        .trial(queued.iter().find_map(|q| q.trial_id.as_deref()).unwrap())
        .unwrap();
    assert_eq!(diag.kind, "diagnostic");
    assert_eq!(diag.parent_trial_id.as_deref(), Some(base.id.as_str()));
    let unfiled = store
        .ledger_trials(&pw_store::research::TrialScope::Unfiled, 100)
        .unwrap();
    assert!(unfiled.iter().all(|t| t.kind == "selection"));
    assert_eq!(unfiled.len(), 2);
    // Nothing more to run.
    assert!(
        robust::queue_robustness(&store, &catalog, &alpha, &INSTRUMENTS)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_setup_sheet_explains_itself_and_its_experiment_decides_by_a_fixed_rule() {
    use pw_auto::advisor::{self, Basis};
    use pw_store::catalog::ScopeKey;
    let (_mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    let scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let mut requests = 0;
    pw_sync::catalog::sync_datasets(&session, &store, None, &scope, &mut requests)
        .await
        .unwrap();
    pw_sync::catalog::sync_dataset_fields(&session, &store, None, &scope, "pv1", &mut requests)
        .await
        .unwrap();

    let sheet = advisor::setup_sheet(&store, &catalog, "pv1", &scope).unwrap();
    assert_eq!(sheet.category.as_deref(), Some("pv"));
    let row = |s: &advisor::SetupSheet, k: &str| s.rows.iter().find(|r| r.setting == k).cloned().unwrap();
    let neutral = row(&sheet, "neutralization");
    assert_eq!(neutral.basis, [Basis::Prior]);
    assert_eq!(neutral.confidence, "low");
    assert!(neutral.apply.is_some());
    assert!(row(&sheet, "universe").reason.contains("Coverage is 100%"));
    assert!(sheet.dont_tune.iter().any(|d| d.starts_with("decay")));
    let e = sheet.experiment.clone().unwrap();
    assert!(e.neutralizations.len() >= 2 && e.neutralizations.len() <= 4);
    assert_eq!(e.cells.len(), e.neutralizations.len() * 2);
    assert_eq!(e.cost as usize, e.cells.len());
    assert!(e.decision.is_none(), "nothing has run");

    // The experiment runs once, as advisor trials; then the rule decides.
    let queued = advisor::run_experiment(&store, &catalog, "pv1", &scope).unwrap();
    assert_eq!(
        queued.iter().filter(|q| q.trial_id.is_some()).count(),
        e.cells.len()
    );
    drain(&session, &store, &governor).await;
    assert!(
        advisor::run_experiment(&store, &catalog, "pv1", &scope)
            .unwrap()
            .is_empty()
    );
    let trial = store
        .trial(queued.iter().find_map(|q| q.trial_id.as_deref()).unwrap())
        .unwrap();
    assert_eq!(
        (trial.kind.as_str(), trial.origin.as_str()),
        ("advisor", "advisor")
    );
    let after = advisor::setup_sheet(&store, &catalog, "pv1", &scope).unwrap();
    let d = after.experiment.clone().unwrap().decision.unwrap();
    assert!(
        d.error_basis.starts_with("assumed"),
        "no daily PnL synced: {}",
        d.error_basis
    );
    let n = row(&after, "neutralization");
    assert!(n.basis.contains(&Basis::Tested), "{:?}", n.basis);
    assert_eq!(n.value, d.choice);

    // The rulebook: BRAIN's checks report 1.58 for LOW_SHARPE in this mock.
    let some_alpha = store.trial(&trial.id).unwrap().alpha_id.unwrap();
    pw_auto::race::fetch_step(&session, &store, &some_alpha, ReviewStep::Checks)
        .await
        .unwrap();
    let consultant = advisor::rulebook_view(&store, true).unwrap();
    assert!(
        consultant.stale.iter().all(|s| s.rule.check != "LOW_SHARPE"),
        "1.58 agrees"
    );
    let user = advisor::rulebook_view(&store, false).unwrap();
    let st = user.stale.iter().find(|s| s.rule.check == "LOW_SHARPE").unwrap();
    assert_eq!((st.rule.rulebook, st.rule.brain), (1.25, 1.58));
    advisor::edit_rule(
        &store,
        "sharpe.d1",
        &serde_json::json!(1.58),
        "BRAIN's check says 1.58",
    )
    .unwrap();
    assert!(
        advisor::rulebook_view(&store, false)
            .unwrap()
            .stale
            .iter()
            .all(|s| s.rule.check != "LOW_SHARPE")
    );
    assert!(advisor::edit_rule(&store, "nope", &serde_json::json!(1), "").is_err());
    let report = advisor::advisor_report(&store).unwrap();
    assert!(report.note.contains("so far"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multi_simulation_with_a_failed_child_settles_every_trial_and_never_sends_python() {
    let (mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    // A form that picked PYTHON for Fast Expressions (what BRAIN refused): the queue fits them.
    let mut python = usa();
    python.language = "PYTHON".into();
    let requests: Vec<ManualRequest> = ["rank(close)", "rank(SYNTAX_ERROR)", "rank(volume)"]
        .iter()
        .map(|e| req(e, python.clone()))
        .collect();
    let queued = race::queue_manual(&store, &catalog, &requests, false).unwrap();
    assert!(queued.iter().all(|q| q.job_id.is_some()), "{queued:?}");
    drain(&session, &store, &governor).await;
    // The parent came back without an id and as ERROR; each child settled its own trial.
    let states: Vec<_> = queued
        .iter()
        .map(|q| store.trial(q.trial_id.as_deref().unwrap()).unwrap())
        .collect();
    let done = states.iter().filter(|t| t.alpha_id.is_some()).count();
    assert_eq!(done, 2, "{states:?}");
    assert_eq!(states[1].state, "failed", "{states:?}");
    assert!(mock.calls().iter().any(|c| c.starts_with("POST /simulations")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_jobs_retry_by_rereading_what_brain_ran_and_resending_what_it_refused() {
    use pw_store::ledger::TrialState;
    let (mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    // One job BRAIN accepted whose result Pitwall could not read (as with the parent without an id).
    let ran = race::queue_manual(&store, &catalog, &[req("rank(close)", usa())], false).unwrap();
    driver::step(&session, &store, &governor).await.unwrap();
    let job = store.job(ran[0].job_id.as_deref().unwrap()).unwrap();
    assert_eq!(job.state, "sent");
    store
        .fail_job(&job.id, "unexpected response from BRAIN", None)
        .unwrap();
    store
        .set_trial_state(&job.trial_ids[0], TrialState::Failed, None, None, None)
        .unwrap();
    // One BRAIN refused before running it.
    let refused = race::queue_manual(&store, &catalog, &[req("rank(open)", usa())], false).unwrap();
    let job2 = store.claim_next(pw_store::now_ms()).unwrap().unwrap();
    assert_eq!(Some(job2.id.clone()), refused[0].job_id);
    store
        .fail_job(
            &job2.id,
            "NaN handling OFF is not allowed for language PYTHON.",
            None,
        )
        .unwrap();
    store
        .set_trial_state(&job2.trial_ids[0], TrialState::Failed, None, None, None)
        .unwrap();
    let started = mock.simulations_started();

    let r = store.retry_failed_jobs(&[]).unwrap();
    assert_eq!((r.jobs, r.reread, r.resent), (2, 1, 1));
    drain(&session, &store, &governor).await;
    for q in ran.iter().chain(&refused) {
        let t = store.trial(q.trial_id.as_deref().unwrap()).unwrap();
        assert_eq!(t.state, "done", "{t:?}");
        assert!(t.alpha_id.is_some());
    }
    assert_eq!(
        mock.simulations_started(),
        started + 1,
        "only the refused one is simulated again"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrency_caps_what_is_with_brain_and_superalphas_stop_at_three() {
    let (_mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    assert_eq!(store.concurrency().unwrap().limit, 4, "the default");
    assert!(store.set_concurrency_limit(9).is_err() && store.set_concurrency_limit(0).is_err());
    store.set_concurrency_limit(2).unwrap();
    // Five jobs (different decays, so no batching): two go out, the rest wait for a slot.
    let requests: Vec<ManualRequest> = (0..5)
        .map(|d| {
            let mut s = usa();
            s.decay = d;
            req("rank(close)", s)
        })
        .collect();
    race::queue_manual(&store, &catalog, &requests, true).unwrap();
    driver::step(&session, &store, &governor).await.unwrap();
    let c = store.concurrency().unwrap();
    assert_eq!((c.in_flight, store.queue_counts().unwrap().queued), (2, 3));
    drain(&session, &store, &governor).await;

    // SuperAlphas: at most 3 at once even when the limit allows 8.
    store.set_concurrency_limit(8).unwrap();
    let settings = race::settings_for_kind(
        &store,
        pw_brain::SimulationKind::Super,
        None,
        Some("USA"),
        Some(1),
        None,
        &serde_json::Map::new(),
    )
    .unwrap();
    let supers: Vec<ManualRequest> = ["close", "open", "volume", "vwap", "returns"]
        .iter()
        .map(|f| ManualRequest {
            expression: String::new(),
            settings: settings.clone(),
            label: None,
            hypothesis_id: None,
            kind: pw_brain::SimulationKind::Super,
            selection: Some(format!("rank({f})")),
            combo: Some("generate_stats(alpha)".into()),
        })
        .collect();
    race::queue_manual(&store, &catalog, &supers, true).unwrap();
    driver::step(&session, &store, &governor).await.unwrap();
    let c = store.concurrency().unwrap();
    assert_eq!((c.super_in_flight, c.super_limit), (3, 3));
    drain(&session, &store, &governor).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_bad_expression_does_not_take_its_batch_with_it() {
    let (mock, _dir, session, store, governor) = rig_with(MockConfig {
        fail_batch_on_error: true,
        ..MockConfig::default()
    })
    .await;
    let catalog = pw_fx::NoCatalog;
    // Three expressions with the same settings go out as one multi-simulation; BRAIN fails the
    // middle one and cancels the others.
    let queued = race::queue_manual(
        &store,
        &catalog,
        &[
            req("rank(close)", usa()),
            req("rank(SYNTAX_ERROR)", usa()),
            req("rank(open)", usa()),
        ],
        false,
    )
    .unwrap();
    assert_eq!(store.jobs(&[], 10).unwrap().len(), 1, "one multi-simulation");
    drain(&session, &store, &governor).await;
    let state = |i: usize| store.trial(queued[i].trial_id.as_deref().unwrap()).unwrap();
    assert_eq!(state(0).state, "done", "{:?}", state(0));
    assert_eq!(state(1).state, "failed");
    assert_eq!(state(2).state, "done");
    assert!(
        mock.simulations_started() >= 5,
        "the two cancelled ones went again on their own"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_brain_waits_instead_of_failing() {
    // BRAIN has room for one simulation (the website holds the rest).
    let (_mock, _dir, session, store, governor) = rig_with(MockConfig {
        concurrent_limit: Some(1),
        polls_before_complete: 50,
        ..MockConfig::default()
    })
    .await;
    let catalog = pw_fx::NoCatalog;
    store
        .set_concurrency(&pw_store::queue::ConcurrencySettings {
            limit: 3,
            super_limit: 3,
            agnostic_limit: 2,
            lanes: 1,
            agents_tune: false,
            batch_size: None,
            notice_sharpe: None,
        })
        .unwrap();
    let requests: Vec<ManualRequest> = (0..3)
        .map(|d| {
            let mut s = usa();
            s.decay = d;
            req("rank(close)", s)
        })
        .collect();
    let queued = race::queue_manual(&store, &catalog, &requests, true).unwrap();
    let report = driver::step(&session, &store, &governor).await.unwrap();
    assert!(
        report
            .held
            .as_deref()
            .unwrap_or_default()
            .contains("slots are full"),
        "{report:?}"
    );
    let c = store.concurrency().unwrap();
    assert_eq!(
        (c.in_flight, c.effective, c.limit),
        (1, 1, 3),
        "keeps to what BRAIN had room for"
    );
    assert!(c.observed_until.is_some());
    for q in &queued {
        let t = store.trial(q.trial_id.as_deref().unwrap()).unwrap();
        assert_ne!(t.state, "failed", "nothing fails for a full BRAIN");
    }
    // The next step sends nothing more while one is out.
    let report = driver::step(&session, &store, &governor).await.unwrap();
    assert_eq!(report.sent, 0);
    // A new setting is tried as it is.
    let c = store
        .set_concurrency(&pw_store::queue::ConcurrencySettings {
            limit: 2,
            super_limit: 2,
            agnostic_limit: 1,
            lanes: 2,
            agents_tune: true,
            batch_size: None,
            notice_sharpe: None,
        })
        .unwrap();
    assert_eq!(
        (
            c.effective,
            c.super_limit,
            c.agnostic_limit,
            c.lanes,
            c.agents_tune
        ),
        (2, 2, 1, 2, true)
    );
    assert!(
        store
            .set_concurrency(&pw_store::queue::ConcurrencySettings {
                agnostic_limit: 3,
                ..pw_store::queue::ConcurrencySettings {
                    limit: 2,
                    super_limit: 2,
                    agnostic_limit: 1,
                    lanes: 1,
                    agents_tune: false,
                    batch_size: None,
                    notice_sharpe: None,
                }
            })
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simulations_go_in_batches_of_your_size_and_each_batch_reports_once() {
    let (_mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    let c = store.concurrency().unwrap();
    assert_eq!(c.batch_size, 10, "ten unless you choose fewer");
    assert!((c.notice_sharpe - 1.58).abs() < 1e-9);
    store
        .set_concurrency(&pw_store::queue::ConcurrencySettings {
            limit: 2,
            super_limit: 2,
            agnostic_limit: 1,
            lanes: 1,
            agents_tune: false,
            batch_size: Some(4),
            notice_sharpe: Some(0.5),
        })
        .unwrap();
    assert!(
        store
            .set_concurrency(&pw_store::queue::ConcurrencySettings {
                limit: 2,
                super_limit: 2,
                agnostic_limit: 1,
                lanes: 1,
                agents_tune: false,
                batch_size: Some(11),
                notice_sharpe: None,
            })
            .is_err(),
        "BRAIN takes at most ten"
    );
    let c = store.concurrency().unwrap();
    assert_eq!((c.batch_size, c.notice_sharpe), (4, 0.5));
    let requests: Vec<ManualRequest> = (0..10)
        .map(|i| req(&format!("rank(ts_mean(close, {}))", 3 + i), usa()))
        .collect();
    race::queue_manual(&store, &catalog, &requests, false).unwrap();
    let mut sizes: Vec<usize> = store
        .jobs(&[], 50)
        .unwrap()
        .iter()
        .map(|j| j.trial_ids.len())
        .collect();
    sizes.sort_unstable();
    assert_eq!(sizes, vec![2, 4, 4], "batches of four, the rest in one");
    // Each batch is reported once, when all of it has its result; never more than two at once.
    let mut batches = Vec::new();
    for _ in 0..1000 {
        let report = driver::step(&session, &store, &governor).await.unwrap();
        assert!(store.concurrency().unwrap().in_flight <= 2);
        batches.extend(report.batches);
        let q = store.queue_counts().unwrap();
        if q.queued + q.sending + q.sent == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let mut done: Vec<usize> = batches.iter().map(|b| b.size).collect();
    done.sort_unstable();
    assert_eq!(done, vec![2, 4, 4]);
    for b in &batches {
        assert_eq!(b.finished.len(), b.size);
        let (alpha, sharpe) = b.best(&store).expect("a best alpha");
        assert!(b.finished.iter().any(|(_, a)| *a == alpha));
        for (_, a) in &b.finished {
            let s = store.alpha(a).unwrap().in_sample.unwrap().sharpe.unwrap();
            assert!(s.abs() <= sharpe.abs() + 1e-12, "the best by absolute Sharpe");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn python_alphas_are_checked_then_simulated_one_at_a_time_with_their_lookback() {
    let (mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    let mut py = usa();
    py.language = "PYTHON".into();
    py.unit_handling = String::new();
    py.nan_handling = "ON".into();
    let good = "from brain.alphas import alpha\nimport numpy as np\n\nLOOKBACK_DAYS = 6\n\n\n@alpha(data=[\"close\"], store=[])\ndef reversal(data, store):\n    if data.close.shape[0] < 6:\n        return np.full(data.close.shape[1], np.nan, dtype=np.float32)\n    a = -(data.close[-1] / data.close[-6] - 1)\n    a[~data.universe[-1].astype(bool)] = np.nan\n    return a.astype(np.float32)\n";
    // A float64 return is caught by the checks.
    let bad = good.replace("return a.astype(np.float32)", "return a");
    let pf = race::preflight(&store, &catalog, &req(&bad, py.clone())).unwrap();
    assert!(!pf.simulatable);
    assert!(
        pf.parts[0]
            .first_error
            .as_deref()
            .unwrap_or_default()
            .contains("PY0008"),
        "{pf:?}"
    );
    // A good one passes its checks and costs one simulation; its lookback comes from its code.
    let pf = race::preflight(&store, &catalog, &req(good, py.clone())).unwrap();
    assert!(pf.simulatable, "{pf:?}");
    assert_eq!(pf.parts[0].part, "python");
    assert!(pf.settings_problems.is_empty(), "{pf:?}");
    assert_eq!(pf.cost, 1);
    // Without a lookback anywhere, it says so; in GLB, BRAIN does not run it.
    let unstated = good.replace("LOOKBACK_DAYS = 6\n", "");
    assert!(
        race::python_problems(&req(&unstated, py.clone()))
            .iter()
            .any(|p| p.contains("lookback")),
    );
    let mut glb = py.clone();
    glb.region = "GLB".into();
    assert!(
        race::python_problems(&req(good, glb))
            .iter()
            .any(|p| p.contains("GLB"))
    );
    // Two go out as two simulations (BRAIN does not multi-simulate Python), each with its lookback.
    let other = good
        .replace("data.close[-6]", "data.close[-5]")
        .replace("reversal", "reversal5");
    let queued = race::queue_manual(
        &store,
        &catalog,
        &[req(good, py.clone()), req(&other, py.clone())],
        false,
    )
    .unwrap();
    assert!(
        queued.iter().all(|q| q.job_id.is_some() && q.trial_id.is_some()),
        "{queued:?}"
    );
    assert_ne!(queued[0].job_id, queued[1].job_id, "one simulation each");
    drain(&session, &store, &governor).await;
    let bodies: Vec<serde_json::Value> = mock
        .simulation_requests()
        .into_iter()
        .filter(|b| b["settings"]["language"] == "PYTHON")
        .collect();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert!(
        bodies
            .iter()
            .all(|b| b["settings"]["lookback"] == 6 && b["settings"].get("unitHandling").is_none()),
        "{bodies:?}"
    );
    for q in &queued {
        let t = store.trial(q.trial_id.as_deref().unwrap()).unwrap();
        assert_eq!(t.state, "done", "{t:?}");
        assert!(t.alpha_id.is_some());
    }
    // A Fast Expression on a form that picked Python still goes out, as FASTEXPR.
    let fx = race::queue_manual(&store, &catalog, &[req("rank(close)", py.clone())], false).unwrap();
    assert!(fx[0].job_id.is_some(), "{fx:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_operator_goes_out_with_its_keywords_written() {
    let (_mock, _dir, _session, store, _governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    let pf = race::preflight(&store, &catalog, &req("rank(ts_decay_linear(close, 10))", usa())).unwrap();
    assert_eq!(
        pf.sent_as,
        ["rank(ts_decay_linear(close, 10, dense=false), rate=2)"],
        "{pf:?}"
    );
    let written = race::preflight(&store, &catalog, &req("rank(close, rate=2)", usa())).unwrap();
    assert!(written.sent_as.is_empty(), "nothing to add");
    let queued = race::queue_manual(
        &store,
        &catalog,
        &[req("rank(ts_decay_linear(close, 10))", usa())],
        false,
    )
    .unwrap();
    assert_eq!(
        queued[0].expression,
        "rank(ts_decay_linear(close, 10, dense=false), rate=2)"
    );
    let job = store.jobs(&[], 10).unwrap().into_iter().next().expect("a job");
    let body = job.request.to_string();
    assert!(body.contains("dense=false") && body.contains("rate=2"), "{body}");
    // The same alpha with its defaults written is the same alpha: reused, not sent again.
    let again = race::queue_manual(
        &store,
        &catalog,
        &[req(
            "rank(ts_decay_linear(close, 10, dense=false), rate=2)",
            usa(),
        )],
        false,
    )
    .unwrap();
    assert!(again[0].reused.is_some(), "{again:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn running_simulations_can_be_stopped_and_new_ones_wait_two_minutes() {
    let (_mock, _dir, session, store, governor) = rig_with(MockConfig {
        polls_before_complete: 1_000,
        ..MockConfig::default()
    })
    .await;
    let catalog = pw_fx::NoCatalog;
    race::queue_manual(
        &store,
        &catalog,
        &[req("rank(close)", usa()), req("rank(volume)", usa())],
        false,
    )
    .unwrap();
    // Sent, and still running on BRAIN.
    pw_auto::driver::step(&session, &store, &governor).await.unwrap();
    let running = store.jobs(&["sending", "sent"], 10).unwrap();
    assert!(!running.is_empty(), "sent and running");

    let r = race::stop_running(&session, &store, &[]).await.unwrap();
    assert_eq!(r.stopped, running.len());
    assert_eq!(r.cancelled_on_brain, running.len(), "the mock cancels them");
    let until = store.sends_held_until().unwrap().expect("sends held");
    assert!(until > pw_store::now_ms() + 100_000, "about two minutes");
    assert!(store.jobs(&["sending", "sent"], 10).unwrap().is_empty());
    assert!(
        store
            .manual_trials(10)
            .unwrap()
            .iter()
            .all(|t| t.state == "cancelled"),
        "their simulations are cancelled"
    );

    // Something new waits for the hold.
    race::queue_manual(&store, &catalog, &[req("rank(returns)", usa())], false).unwrap();
    let held = pw_auto::driver::step(&session, &store, &governor).await.unwrap();
    assert!(
        held.held
            .as_deref()
            .unwrap_or_default()
            .contains("after running ones were stopped"),
        "{held:?}"
    );
    assert!(
        store.jobs(&["sending", "sent"], 10).unwrap().is_empty(),
        "nothing sent while held"
    );
    // You may choose not to wait.
    store.release_sends().unwrap();
    pw_auto::driver::step(&session, &store, &governor).await.unwrap();
    assert_eq!(store.jobs(&["sending", "sent"], 10).unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn python_research_batches_compile_simulate_and_refine() {
    use pw_auto::pylane::{self, PyBatchRequest};
    use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
    let (_mock, _dir, session, store, governor) = rig().await;
    let catalog = pw_fx::NoCatalog;
    let scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, kind: &str| {
        FieldRow::from_brain(&serde_json::json!({
            "id": id, "description": id, "dataset": {"id": ds}, "type": kind, "coverage": 0.9, "userCount": 3
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &scope,
            &[
                field("close", "pv1", "MATRIX"),
                field("volume", "pv1", "MATRIX"),
                field("sales", "fundamental6", "MATRIX"),
                field("assets", "fundamental6", "MATRIX"),
                field("news_events", "news12", "VECTOR"),
            ],
        )
        .unwrap();
    let ds = |id: &str, cat: &str| {
        DatasetRow::from_brain(&serde_json::json!({"id": id, "name": id, "category": {"id": cat}})).unwrap()
    };
    store
        .upsert_datasets(
            &scope,
            &[
                ds("pv1", "pv"),
                ds("fundamental6", "fundamental"),
                ds("news12", "news"),
            ],
        )
        .unwrap();
    let mut py = usa();
    py.language = "PYTHON".into();
    let req = PyBatchRequest {
        settings: Some(py),
        fields: ["close", "volume", "sales", "assets", "news_events"]
            .map(String::from)
            .to_vec(),
        directions: vec!["reversion".into(), "value".into()],
        count: 8,
        ..PyBatchRequest::default()
    };
    let batch = pylane::batch(&store, &catalog, &req).unwrap();
    assert_eq!(batch.items.len(), 8, "{:?}", batch.notes);
    assert!(
        batch
            .notes
            .iter()
            .any(|n| n.contains("news_events") && n.contains("VECTOR")),
        "{:?}",
        batch.notes
    );
    for i in &batch.items {
        assert!(i.report.is_simulatable(), "{}", i.code);
        assert_eq!(i.settings.language, "PYTHON");
        assert_eq!(i.settings.extra["lookback"], i.lookback);
    }
    // A fundamental is forward-filled; the value ideas use the sector neutralization they come with.
    let value = batch
        .items
        .iter()
        .find(|i| i.origin == "direction:value")
        .expect("a value idea");
    assert_eq!(value.settings.neutralization, "SECTOR");
    assert!(value.code.contains("ffill("), "{}", value.code);
    // Simulated in the Race queue, one each.
    let requests: Vec<race::ManualRequest> = batch
        .items
        .iter()
        .map(|i| race::ManualRequest {
            expression: i.code.clone(),
            settings: i.settings.clone(),
            label: Some(i.why.clone()),
            hypothesis_id: None,
            kind: Default::default(),
            selection: None,
            combo: None,
        })
        .collect();
    let queued = race::queue_manual(&store, &catalog, &requests, false).unwrap();
    assert!(queued.iter().all(|q| q.trial_id.is_some()), "{queued:?}");
    drain(&session, &store, &governor).await;
    // The same batch again makes only new ones.
    let again = pylane::batch(&store, &catalog, &req).unwrap();
    assert!(
        again
            .items
            .iter()
            .all(|i| !batch.items.iter().any(|b| b.code == i.code))
    );
    // The next round from the results.
    let next = pylane::batch(
        &store,
        &catalog,
        &PyBatchRequest {
            settings: req.settings.clone(),
            refine_trials: queued.iter().filter_map(|q| q.trial_id.clone()).collect(),
            count: 6,
            ..PyBatchRequest::default()
        },
    )
    .unwrap();
    assert!(!next.items.is_empty(), "{:?}", next.notes);
    assert!(
        next.items.iter().all(|i| i.origin == "refine"),
        "{:?}",
        next.items.iter().map(|i| &i.origin).collect::<Vec<_>>()
    );
}

/// A field this scope lists as MATRIX but whose stale global type is VECTOR (BRAIN's listing
/// disagrees, as with fundamental90 fields): the batch's field-kind check uses the scope's own
/// kind, so the alpha is still made instead of every candidate failing PY0009 ("0 of 1 made").
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn python_batch_trusts_the_scopes_field_kind_over_a_wrong_global_type() {
    use pw_auto::pylane::{self, PyBatchRequest};
    use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
    let (_mock, _dir, _session, store, _governor) = rig().await;
    let scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    store
        .upsert_fields(
            &scope,
            &[FieldRow::from_brain(&serde_json::json!({
                "id": "close", "description": "close", "dataset": {"id": "pv1"},
                "type": "MATRIX", "coverage": 0.9, "userCount": 3
            }))
            .unwrap()],
        )
        .unwrap();
    store
        .upsert_datasets(
            &scope,
            &[DatasetRow::from_brain(
                &serde_json::json!({"id": "pv1", "name": "pv1", "category": {"id": "pv"}}),
            )
            .unwrap()],
        )
        .unwrap();
    // A catalog that wrongly reports close as a vector field (its stale global type). The batch
    // must trust the scope's MATRIX listing and still make the alpha.
    let mut wrong = pw_fx::MemoryCatalog::default();
    wrong.add_field(pw_fx::FieldInfo {
        id: "close".into(),
        kind: pw_fx::FieldKind::Vector,
        dataset: Some("pv1".into()),
        category: Some("pv".into()),
    });
    let mut py = usa();
    py.language = "PYTHON".into();
    let batch = pylane::batch(
        &store,
        &wrong,
        &PyBatchRequest {
            settings: Some(py),
            fields: vec!["close".into()],
            directions: vec!["reversion".into()],
            count: 1,
            ..PyBatchRequest::default()
        },
    )
    .unwrap();
    assert!(
        !batch.items.is_empty(),
        "the alpha should still be made: {:?}",
        batch.notes
    );
}
