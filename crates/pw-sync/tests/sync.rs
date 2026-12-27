#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use pw_brain::BrainClient;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use pw_sync::{AlphaSyncOptions, HIGH_WATER_KEY, sync_alphas};

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

async fn rig(existing: usize) -> (MockBrain, tempfile::TempDir, Arc<SessionManager>, Arc<Store>) {
    rig_with(MockConfig {
        existing_alphas: existing,
        ..MockConfig::default()
    })
    .await
}

async fn rig_with(cfg: MockConfig) -> (MockBrain, tempfile::TempDir, Arc<SessionManager>, Arc<Store>) {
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
    (mock, dir, session, store)
}

fn quiet(_: &str) {}

#[tokio::test]
async fn mirrors_every_alpha_past_the_listing_ceiling_with_hashes() {
    let (_mock, _dir, session, store) = rig(2_300).await;
    let report = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    assert_eq!(
        (report.listed, report.stored, report.unreadable),
        (2_300, 2_300, 0)
    );
    assert_eq!(report.hashed, 2_300);
    assert_eq!(report.total, 2_300);
    // The mock answers 400 to any offset at or past 1,000, so success proves the bisection worked.
    assert!(report.windows > 1, "more than ~1,000 alphas needs date bisection");
    assert!(report.pages >= 23);

    // Two expression families in the mock: rank(ts_mean(x, N)) and -rank(ts_delta(x, N)).
    let rows = store
        .alphas(&AlphaFilter {
            limit: Some(10_000),
            ..AlphaFilter::default()
        })
        .unwrap();
    let mut families: Vec<_> = rows.iter().filter_map(|r| r.family_hash.clone()).collect();
    families.sort();
    families.dedup();
    assert_eq!(families.len(), 2);
    assert_eq!(store.family_is_sharpes(&families[0]).unwrap().len(), 1_150);

    let best = store
        .alphas(&AlphaFilter {
            order: AlphaOrder::SharpeDesc,
            limit: Some(1),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert!((best[0].is.unwrap().sharpe.unwrap() - 2.1).abs() < 1e-9);
}

#[tokio::test]
async fn later_syncs_are_incremental() {
    let (mock, _dir, session, store) = rig(50).await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    let mark = store.meta(HIGH_WATER_KEY).unwrap().unwrap();
    let calls = mock.calls().len();

    let second = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    assert_eq!(
        second.listed, 0,
        "the mock's alphas are all older than the overlap day"
    );
    assert_eq!(second.total, 50);
    assert!(second.from.to_rfc3339() < mark);
    assert_eq!(
        mock.calls().len() - calls,
        2,
        "one empty window each for visible and hidden alphas"
    );

    let full = sync_alphas(
        &session,
        &store,
        AlphaSyncOptions {
            full: true,
            ..AlphaSyncOptions::all()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(
        (full.listed, full.total),
        (50, 50),
        "a full re-sync rewrites, never duplicates"
    );
}

#[tokio::test]
async fn a_signed_out_session_cannot_sync() {
    let (mock, _dir, session, store) = rig(5).await;
    session.sign_out(true).await.unwrap();
    let before = mock.calls().len();
    let err = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        pw_sync::SyncError::Session(pw_session::SessionError::Locked(_))
    ));
    assert_eq!(mock.calls().len(), before);
    assert_eq!(store.alpha_count().unwrap(), 0);
}

// ── Daily PnL ────────────────────────────────────────────────────────────────────────────────────

use pw_sync::pnl::{PNL, PnlSyncOptions, sync_pnl};

/// BRAIN asking for longer than one pause (here 21 s) is waited out and asked again, not counted
/// as "still being computed": a sync used to store nothing when any record set asked for more
/// than 20 seconds.
#[tokio::test]
async fn a_long_retry_after_is_waited_out_not_given_up_on() {
    let (_mock, _dir, session, store) = rig_with(MockConfig {
        existing_alphas: 3,
        recordsets_need_retry: true,
        retry_after_secs: 21.0,
        ..MockConfig::default()
    })
    .await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    let report = sync_pnl(&session, &store, None, &PnlSyncOptions::default(), &quiet)
        .await
        .unwrap();
    assert_eq!((report.stored, report.not_ready), (3, 0), "{report:?}");
}

#[tokio::test]
async fn pnl_is_fetched_for_every_alpha_and_waits_for_record_sets_being_computed() {
    let (mock, _dir, session, store) = rig_with(MockConfig {
        existing_alphas: 12,
        recordsets_need_retry: true,
        ..MockConfig::default()
    })
    .await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();

    let report = sync_pnl(&session, &store, None, &PnlSyncOptions::default(), &quiet)
        .await
        .unwrap();
    assert_eq!(
        (report.requested, report.stored, report.not_ready, report.failed),
        (12, 12, 0, 0)
    );
    assert_eq!((report.with_pnl, report.alphas), (12, 12));
    assert_eq!(
        report.requests, 24,
        "each record set answers 'not ready' once, then data"
    );
    assert!(
        !mock.calls().iter().any(|c| c.contains("/recordsets/pnl")),
        "daily-pnl was available"
    );

    let s = store.series("EXIST00003", PNL).unwrap().unwrap();
    assert_eq!(s.len(), 2520);
    assert!(s.days.windows(2).all(|w| w[1] > w[0]));

    // Nothing left to do: the next run makes no requests.
    let again = sync_pnl(&session, &store, None, &PnlSyncOptions::default(), &quiet)
        .await
        .unwrap();
    assert_eq!((again.requested, again.requests), (0, 0));

    // Explicit ids are refetched.
    let one = PnlSyncOptions {
        alpha_ids: vec!["EXIST00003".into()],
        ..PnlSyncOptions::default()
    };
    assert_eq!(
        sync_pnl(&session, &store, None, &one, &quiet)
            .await
            .unwrap()
            .stored,
        1
    );
}

#[tokio::test]
async fn a_short_rate_limit_is_waited_out_and_the_run_carries_on() {
    let (mock, _dir, session, store) = rig(6).await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    let opts = PnlSyncOptions {
        limit: Some(2),
        ..PnlSyncOptions::default()
    };
    assert_eq!(
        sync_pnl(&session, &store, None, &opts, &quiet)
            .await
            .unwrap()
            .stored,
        2
    );
    // A 429 without a long Retry-After: BRAIN's pace is kept (a few seconds), then the rest.
    mock.fail_next(429, 1);
    let carried = sync_pnl(&session, &store, None, &PnlSyncOptions::default(), &quiet)
        .await
        .unwrap();
    assert!(!carried.rate_limited);
    assert_eq!((carried.stored, carried.with_pnl), (4, 6));
}

// ── Slices of the account ────────────────────────────────────────────────────────────────────────

use pw_store::alphas::AlphaScope;

fn region(r: &str) -> AlphaScope {
    AlphaScope {
        region: Some(r.into()),
        ..AlphaScope::default()
    }
}

#[tokio::test]
async fn alphas_sync_per_region_with_their_own_high_water_mark() {
    let (_mock, _dir, session, store) = rig_with(MockConfig {
        existing_alphas: 20,
        listing_regions: vec!["USA".into(), "EUR".into()],
        ..MockConfig::default()
    })
    .await;
    let eur = sync_alphas(
        &session,
        &store,
        AlphaSyncOptions {
            scope: region("eur"),
            ..AlphaSyncOptions::all()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!((eur.listed, eur.in_scope, eur.total), (10, 10, 10));
    assert_eq!(eur.scope, "EUR");
    assert!(
        store
            .meta(&pw_sync::high_water_key(&region("EUR")))
            .unwrap()
            .is_some()
    );
    assert!(
        store.meta(HIGH_WATER_KEY).unwrap().is_none(),
        "a slice does not mark the whole account"
    );

    // PnL for one slice only.
    let r = sync_pnl(
        &session,
        &store,
        None,
        &PnlSyncOptions {
            scope: region("EUR"),
            ..PnlSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(r.stored, 10);

    let all = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    assert_eq!((all.listed, all.total), (20, 20));
    // Missing PnL in USA only.
    assert_eq!(
        store
            .alphas_missing_series_in(PNL, &region("USA"), 100)
            .unwrap()
            .len(),
        10
    );
    assert!(
        store
            .alphas_missing_series_in(PNL, &region("EUR"), 100)
            .unwrap()
            .is_empty()
    );
}

// ── Access and catalog ───────────────────────────────────────────────────────────────────────────

use pw_store::catalog::ScopeKey;
use pw_sync::catalog::{CatalogMode, CatalogSyncOptions, sync_access, sync_catalog};

#[tokio::test]
async fn access_comes_from_the_account_and_drives_the_catalog_sync() {
    let (mock, _dir, session, store) = rig(0).await;
    let access = sync_access(&session, &store, None).await.unwrap();
    assert_eq!(access.regions, vec!["USA", "EUR", "ASI"]);
    let scopes = store.accessible_scopes().unwrap();
    assert_eq!(scopes.len(), access.scopes);
    assert!(scopes.contains(&ScopeKey::new("EQUITY", "EUR", 1, "TOP2500")));
    assert!(
        !scopes.contains(&ScopeKey::new("EQUITY", "EUR", 0, "TOP2500")),
        "EUR has delay 1 only"
    );

    // Every accessible scope, with fields. Each dataset's fields are fetched once per region and
    // delay and shared with the other universes listing it.
    let saves = std::sync::Mutex::new(0usize);
    let opts = CatalogSyncOptions {
        fields: true,
        ..CatalogSyncOptions::default()
    };
    let before = mock
        .calls()
        .iter()
        .filter(|c| c.as_str() == "GET /data-fields")
        .count();
    let mut checkpoint = pw_sync::catalog::CatalogCheckpoint::default();
    let r = sync_catalog(&session, &store, None, &opts, &mut checkpoint, &quiet, &|_, _| {
        *saves.lock().unwrap() += 1
    })
    .await
    .unwrap();
    assert_eq!(r.scopes_synced.len(), scopes.len());
    assert!(
        *saves.lock().unwrap() > scopes.len(),
        "a checkpoint after every scope and dataset"
    );
    let field_requests = mock
        .calls()
        .iter()
        .filter(|c| c.as_str() == "GET /data-fields")
        .count()
        - before;
    // USA D1 lists 2 datasets in 4 universes, USA D0 2 in 4, EUR 2 in 2, ASI 1 in 1: 7 fetches, not 21.
    assert_eq!(field_requests, 7, "one fetch per dataset, region and delay");
    assert!(r.fetches_saved >= 14 && r.shared > 0, "{r:?}");
    let eur = ScopeKey::new("EQUITY", "EUR", 1, "TOP1200");
    let pool = store.field_pool(&eur).unwrap();
    assert!(
        pool.iter().any(|f| f.id == "assets"),
        "EUR has fundamentals (shared from TOP2500)"
    );
    assert!(
        !pool.iter().any(|f| f.id.starts_with("nws12")),
        "but not USA's news data"
    );

    // Missing-only does nothing now: every universe counts as having fields.
    let calls = mock.calls().len();
    let missing = CatalogSyncOptions {
        fields: true,
        mode: CatalogMode::Missing,
        ..CatalogSyncOptions::default()
    };
    let none = sync_catalog(
        &session,
        &store,
        None,
        &missing,
        &mut Default::default(),
        &quiet,
        &|_, _| {},
    )
    .await
    .unwrap();
    assert!(none.scopes_synced.is_empty());
    assert_eq!(none.scopes_skipped.len(), scopes.len());
    assert_eq!(mock.calls().len() - calls, 1, "operators only");
    let status = store.scope_status().unwrap();
    assert!(status.iter().all(|s| s.datasets > 0 && s.fields > 0));

    // Resuming with the finished checkpoint makes no request at all.
    let calls = mock.calls().len();
    sync_catalog(&session, &store, None, &opts, &mut checkpoint, &quiet, &|_, _| {})
        .await
        .unwrap();
    assert_eq!(mock.calls().len(), calls, "everything was already done");

    // Exact mode fetches every universe separately and replaces shared rows.
    let exact = CatalogSyncOptions {
        fields: true,
        exact: true,
        scopes: vec![eur.clone()],
        ..CatalogSyncOptions::default()
    };
    let e = sync_catalog(
        &session,
        &store,
        None,
        &exact,
        &mut Default::default(),
        &quiet,
        &|_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(e.fetches_saved, 0);
    assert!(e.fields > 0);
}

// ── Jobs ─────────────────────────────────────────────────────────────────────────────────────────

use pw_store::tasks::TaskState;
use pw_sync::jobs::{JobOutcome, SyncJob, queue_everything, queue_sync, run_queued_syncs, sync_tasks};

#[tokio::test]
async fn keeper_correlation_job_persists_results_and_counts_unavailable_records() {
    let (_mock, _dir, session, store) = rig(4).await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet).await.unwrap();
    let job = SyncJob::KeeperCorrelations { alpha_ids: vec!["EXIST00002".into(), "absent-alpha".into()] };
    let id = queue_sync(&store, &job).unwrap();
    assert_eq!(queue_sync(&store, &job).unwrap(), id);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let outcome = pw_sync::jobs::run_sync_now(&session, &store, None, &id, "test", &stop).await.unwrap();
    assert!(matches!(outcome, JobOutcome::Done(_)));
    let review = store.review_record("EXIST00002").unwrap();
    assert!(review.prod_at.is_some());
    let task = store.task(&id).unwrap();
    assert_eq!(task.checkpoint["keeperOffset"], 2);
    assert_eq!(task.checkpoint["result"]["unavailable"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_jobs_queue_once_run_in_order_and_record_their_results() {
    let (_mock, _dir, session, store) = rig(8).await;
    let ids = queue_everything(&store, true).unwrap();
    assert_eq!(ids.len(), 5);
    assert_eq!(
        queue_everything(&store, true).unwrap(),
        ids,
        "the same jobs are not queued twice"
    );
    let stop = std::sync::atomic::AtomicBool::new(false);
    let ran = run_queued_syncs(&session, &store, None, "test", &stop)
        .await
        .unwrap();
    assert_eq!(ran, 5);
    for id in &ids {
        let t = store.task(id).unwrap();
        assert_eq!(t.state, TaskState::Done, "{}: {:?}", t.title, t.last_error);
        assert!(t.checkpoint.get("result").is_some());
    }
    // The default fetch is submitted alphas: one live and one decommissioned of the eight.
    assert_eq!(store.alpha_count().unwrap(), 2);
    assert_eq!(store.series_coverage(PNL).unwrap().with_series, 2);
    assert!(!store.accessible_scopes().unwrap().is_empty());
    assert_eq!(sync_tasks(&store, 10).unwrap().len(), 5);
    assert!(store.account_activity().unwrap().is_some());

    // A finished job may be queued again.
    let again = queue_sync(&store, &SyncJob::Access).unwrap();
    assert!(!ids.contains(&again));
    let t = store.task(&again).unwrap();
    assert_eq!(t.kind, "sync.access");
    let out = pw_sync::jobs::run_sync_now(&session, &store, None, &again, "test", &stop)
        .await
        .unwrap();
    assert!(matches!(out, JobOutcome::Done(_)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_signed_out_sync_job_waits_for_sign_in() {
    let (_mock, _dir, session, store) = rig(3).await;
    session.sign_out(true).await.unwrap();
    let id = queue_sync(&store, &SyncJob::Alphas(AlphaSyncOptions::all())).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    run_queued_syncs(&session, &store, None, "test", &stop)
        .await
        .unwrap();
    let t = store.task(&id).unwrap();
    assert_eq!(t.state, TaskState::Waiting);
    assert_eq!(t.wait_reason.as_deref(), Some("signIn"));
}

// ── Fetching like ACE Studio: visible and hidden, resumable ──────────────────────────────────────

#[tokio::test]
async fn hidden_alphas_are_fetched_too() {
    let (mock, _dir, session, store) = rig_with(MockConfig {
        existing_alphas: 50,
        hidden_every: Some(5),
        ..MockConfig::default()
    })
    .await;
    let r = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    assert_eq!((r.listed, r.total), (50, 50), "ten hidden alphas included");
    let listings = mock
        .calls()
        .iter()
        .filter(|c| c.as_str() == "GET /users/self/alphas")
        .count();
    assert_eq!(listings, 2, "one listing for visible alphas, one for hidden");
}

#[tokio::test]
async fn an_interrupted_fetch_continues_where_it_stopped() {
    let (_mock, _dir, session, store) = rig(2_300).await;
    let seen = std::sync::Mutex::new(Vec::new());
    let messages = std::sync::Mutex::new(Vec::new());
    let full = pw_sync::sync_alphas_from(
        &session,
        &store,
        None,
        AlphaSyncOptions::all(),
        None,
        &|m: &str| messages.lock().unwrap().push(m.to_string()),
        &|c: &pw_sync::AlphaCursor| seen.lock().unwrap().push(c.clone()),
    )
    .await
    .unwrap();
    assert_eq!(full.listed, 2_300);
    let messages = messages.lock().unwrap().clone();
    assert!(messages.iter().all(|m| !m.contains("since")), "{messages:?}");
    assert!(
        messages.last().unwrap().contains("2300 of about 2300 found"),
        "{messages:?}"
    );
    let cursors = seen.lock().unwrap().clone();
    assert!(cursors.len() > 2);
    // Resume from a cursor saved part-way: only what was not stored yet is listed again.
    let mid = cursors[cursors.len() / 2].clone();
    assert_eq!(mid.pass, 0);
    let resumed = pw_sync::sync_alphas_from(
        &session,
        &store,
        None,
        AlphaSyncOptions::all(),
        Some(mid.clone()),
        &quiet,
        &|_| {},
    )
    .await
    .unwrap();
    // `pages` carries over from the cursor: what the resume itself spent is the difference.
    let spent = resumed.pages - mid.pages;
    assert!(
        spent < full.pages,
        "{spent} pages resumed vs {} from scratch",
        full.pages
    );
    // The windows left at the interruption are listed as they were: nothing twice.
    assert!(
        resumed.pages <= full.pages,
        "{} pages in all after resuming vs {} from scratch",
        resumed.pages,
        full.pages
    );
    assert_eq!(resumed.listed, 2_300, "the count carries over from the cursor");
    assert_eq!(resumed.total, 2_300);
}

// ── What to fetch: submitted fully by default, unsubmitted when asked ────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn submitted_alphas_are_fetched_fully_by_default_and_unsubmitted_only_when_asked() {
    let (_mock, _dir, session, store) = rig(100).await;
    // The default job: submitted alphas (live and decommissioned), then daily PnL for the live ones.
    let id = queue_sync(&store, &SyncJob::Alphas(AlphaSyncOptions::default())).unwrap();
    assert!(store.task(&id).unwrap().title.contains("submitted alphas"));
    let stop = std::sync::atomic::AtomicBool::new(false);
    let out = pw_sync::jobs::run_sync_now(&session, &store, None, &id, "test", &stop)
        .await
        .unwrap();
    assert!(
        matches!(out, JobOutcome::Done(ref m) if m.contains("Daily PnL stored for 10 live")),
        "{out:?}"
    );
    let all = store
        .alphas(&AlphaFilter {
            limit: Some(1000),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(all.len(), 12, "ten live and two decommissioned alphas");
    assert!(all.iter().all(|a| a.status.as_deref() != Some("UNSUBMITTED")));
    let with_pnl = store.alphas_with_series(pw_sync::pnl::PNL).unwrap();
    assert_eq!(with_pnl.len(), 10, "PnL only for the live ones");
    assert!(with_pnl.iter().all(|id| {
        all.iter()
            .any(|a| &a.alpha_id == id && a.status.as_deref() == Some("ACTIVE"))
    }));

    // Unsubmitted alphas only when asked, with a minimum Sharpe kept out of the warehouse.
    let r = sync_alphas(
        &session,
        &store,
        AlphaSyncOptions {
            set: pw_sync::AlphaSet::Unsubmitted,
            filter: pw_sync::AlphaFetchFilter {
                min_sharpe: Some(1.5),
                ..Default::default()
            },
            ..AlphaSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(r.listed + r.filtered_out, 88);
    assert!(r.filtered_out > 0 && r.listed > 0);
    let unsubmitted = store
        .alphas(&AlphaFilter {
            status: Some("UNSUBMITTED".into()),
            limit: Some(1000),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(unsubmitted.len(), r.listed);
    assert!(unsubmitted.iter().all(|a| a.is.unwrap().sharpe.unwrap() >= 1.5));
    // Asking again is a no-op past the overlap day: the unsubmitted fetch is incremental.
    let again = sync_alphas(
        &session,
        &store,
        AlphaSyncOptions {
            set: pw_sync::AlphaSet::Unsubmitted,
            ..AlphaSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert!(again.from > chrono::DateTime::<chrono::Utc>::UNIX_EPOCH + chrono::Duration::days(365 * 40));
}

#[tokio::test]
async fn account_figures_come_from_brain_and_the_streak_reads_back_past_the_first_window() {
    let (mock, _dir, session, store) = rig(0).await;
    let report = pw_sync::account::sync_account(&session, &store, None, &quiet)
        .await
        .unwrap();
    // 150 days in a row: more than the first 120-day window, so a wider one was asked for.
    assert_eq!(report.streak, Some(150));
    assert!(!report.streak_at_least);
    assert_eq!((report.pyramids, report.active_pyramids), (Some(2), Some(1)));
    assert!(report.unavailable.is_empty(), "{:?}", report.unavailable);
    let sims = mock
        .calls()
        .iter()
        .filter(|c| c.as_str() == "GET /users/self/activities/simulations")
        .count();
    assert_eq!(sims, 2);

    let a = store.account_activity().unwrap().unwrap();
    assert_eq!(a.genius_level.as_deref(), Some("EXPERT"));
    let day = pw_store::series::day_number(&a.quarter_end).unwrap();
    let g = store.genius_stats(day).unwrap();
    assert_eq!((g.streak, g.longest_streak), (Some(150), Some(150)));
    assert_eq!(g.simulations_today, Some(40));
    assert!(g.signals_from_brain && g.pyramids_from_brain);
    assert_eq!(g.pyramids, 2);
    let grid = store.pyramid_grid(day).unwrap();
    assert_eq!(grid.source, "brain");
    let pv = grid.cells.iter().find(|c| c.category == "pv").unwrap();
    assert_eq!((pv.this_quarter, pv.multiplier), (3, Some(1.2)));
    assert_eq!(
        grid.labels.get("fundamental").map(String::as_str),
        Some("Fundamental")
    );
    // Only BRAIN's pyramids: no catalog combination it did not list.
    assert_eq!(grid.cells.len(), 3);
}

#[tokio::test]
async fn an_account_figure_brain_will_not_give_is_noted_and_the_rest_kept() {
    let (mock, _dir, session, store) = rig(0).await;
    mock.fail_next(403, 1);
    let report = pw_sync::account::sync_account(&session, &store, None, &quiet)
        .await
        .unwrap();
    assert_eq!(report.pyramids, None);
    assert_eq!(report.unavailable.len(), 1);
    assert_eq!(report.streak, Some(150));
    let a = store.account_activity().unwrap().unwrap();
    assert!(a.pyramids.is_none() && a.multipliers.is_some());
    // Without BRAIN's counts the quarter is counted from fetched alphas; multipliers still show.
    let day = pw_store::series::day_number(&a.quarter_end).unwrap();
    let grid = store.pyramid_grid(day).unwrap();
    assert_eq!(grid.source, "alphas");
    assert!(grid.cells.iter().any(|c| c.multiplier == Some(1.8)));
}

#[tokio::test]
async fn yearly_stats_and_turnover_are_fetched_beside_pnl_within_a_call_budget() {
    let (_mock, _dir, session, store) = rig_with(MockConfig {
        existing_alphas: 6,
        ..MockConfig::default()
    })
    .await;
    sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    let sets = vec![
        pw_sync::pnl::YEARLY_STATS.to_string(),
        pw_sync::pnl::TURNOVER.to_string(),
        "no-such-set".to_string(),
    ];
    // A budget of 10 calls: six PnL, then four of the twelve other sets.
    let first = sync_pnl(
        &session,
        &store,
        None,
        &PnlSyncOptions {
            sets: sets.clone(),
            max_requests: Some(10),
            ..PnlSyncOptions::default()
        },
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(
        first.requested, 18,
        "6 PnL, 6 yearly stats, 6 turnover; the unknown set is left out"
    );
    assert_eq!((first.requests, first.stored), (10, 6));
    assert!(first.budget_reached);
    assert_eq!(first.left, 8);
    assert_eq!(first.pending.len(), 8);
    // Resume only the exact sets that were held back, even if refresh is enabled.
    let second = pw_sync::pnl::sync_pnl_resuming(
        &session,
        &store,
        None,
        &PnlSyncOptions {
            sets,
            refresh: true,
            ..PnlSyncOptions::default()
        },
        Some(&first.pending),
        &quiet,
    )
    .await
    .unwrap();
    assert_eq!(
        (second.requested, second.stored, second.budget_reached),
        (8, 0, false)
    );
    let yearly = store
        .recordset("EXIST00002", pw_sync::pnl::YEARLY_STATS)
        .unwrap()
        .unwrap();
    assert_eq!(yearly.table.columns[0].name, "year");
    assert!(
        yearly.table.rows.len() >= 6,
        "one row per calendar year of the PnL"
    );
    let turnover = store
        .series("EXIST00002", pw_sync::pnl::TURNOVER)
        .unwrap()
        .unwrap();
    assert_eq!(turnover.len(), 2520);
}

// ── Network trouble ──────────────────────────────────────────────────────────────────────────────

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_request_is_tried_again_and_the_fetch_finishes() {
    let (mock, _dir, session, store) = rig(30).await;
    // Two server errors in a row on the first page: tried again after 2 s, then 4 s.
    mock.fail_next(503, 2);
    let report = sync_alphas(&session, &store, AlphaSyncOptions::all(), &quiet)
        .await
        .unwrap();
    assert_eq!(report.listed, 30);
    // Daily PnL too: one alpha's record set fails once, and is fetched on the next try.
    mock.fail_next(502, 1);
    let p = sync_pnl(&session, &store, None, &PnlSyncOptions::default(), &quiet)
        .await
        .unwrap();
    assert_eq!(p.failed, 0, "{p:?}");
    assert!(p.stored > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_that_cannot_reach_brain_waits_longer_each_time_and_says_what_to_do() {
    let (mock, _dir, session, store) = rig(3).await;
    let id = queue_sync(&store, &SyncJob::Alphas(AlphaSyncOptions::all())).unwrap();
    // More failures than one request's own tries.
    mock.fail_next(503, 5);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let out = pw_sync::jobs::run_sync_now(&session, &store, None, &id, "test", &stop)
        .await
        .unwrap();
    let JobOutcome::Waiting(msg) = out else {
        panic!("waits to try again: {out:?}")
    };
    assert!(
        msg.contains("server error (HTTP 503)") && msg.contains("tries again in 1 minute"),
        "{msg}"
    );
    let t = store.task(&id).unwrap();
    assert_eq!(t.state, TaskState::Queued);
    assert!(t.not_before > pw_store::now_ms() + 50_000, "about a minute later");
    assert!(
        !t.last_error.unwrap_or_default().contains("http"),
        "no addresses in the message"
    );
}
