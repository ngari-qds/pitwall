//! Every sync as a resumable task (roadmap 1.5 and 2.1–2.2): what the account may use, the catalog
//! per scope, alphas (all or a slice) and daily PnL. A job is queued from the app or the CLI, runs in
//! the background, reports progress, and can be paused, resumed, cancelled or deleted like any other
//! task. Work done before an interruption is kept: catalog scopes are checkpointed one by one, alphas
//! and PnL are stored as they arrive, and the next run continues from there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pw_brain::BrainError;
use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::tasks::{NewTask, Progress, Task, TaskFilter, TaskState};
use pw_store::{Store, now_ms};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::catalog::{CatalogMode, CatalogSyncOptions, sync_access, sync_catalog};
use crate::pnl::{PnlSyncOptions, PnlSyncReport, sync_pnl_resuming};
use crate::{AlphaSyncOptions, SyncError};

pub const ACCESS_TASK: &str = "sync.access";
pub const CATALOG_TASK: &str = "sync.catalog";
pub const ALPHAS_TASK: &str = "sync.alphas";
pub const PNL_TASK: &str = "sync.pnl";
pub const ACCOUNT_TASK: &str = "sync.account";
pub const KEEPERS_TASK: &str = "sync.keeper-correlations";
pub const SYNC_TASKS: [&str; 6] = [ACCESS_TASK, CATALOG_TASK, ALPHAS_TASK, PNL_TASK, ACCOUNT_TASK, KEEPERS_TASK];

const LEASE_MS: i64 = 120_000;
const HEARTBEAT: Duration = Duration::from_secs(2);
/// Transient failures (network, BRAIN 5xx) are retried this many times, a minute apart.
const MAX_ATTEMPTS: u32 = 6;
/// Minutes before each try after a network or server failure (every request already tried a few
/// times on its own first).
const RETRY_MINUTES: [u32; 6] = [1, 2, 5, 10, 15, 30];
/// What to do when BRAIN stays out of reach.
const REMEDY: &str = "To fix it: check this computer's internet connection, and any VPN, proxy or firewall in the way (api.worldquantbrain.com must be reachable over HTTPS); if BRAIN's own site is slow or down, wait for it. Then press Retry on this job: it continues where it stopped, without fetching again what it already has.";

/// A network or server failure in plain words, with its cause (not the request's address).
pub fn trouble(b: &BrainError) -> String {
    match b {
        BrainError::Transport(e) => {
            let mut cause: &dyn std::error::Error = e;
            while let Some(next) = cause.source() {
                cause = next;
            }
            let what = if e.is_timeout() {
                "BRAIN did not answer in time"
            } else if e.is_connect() {
                "BRAIN could not be reached"
            } else {
                "The connection to BRAIN dropped"
            };
            let cause = cause.to_string();
            if cause.is_empty() || cause.starts_with("error sending request") {
                format!("{what}, even after trying again a few times.")
            } else {
                format!("{what} ({cause}), even after trying again a few times.")
            }
        }
        BrainError::Http { status, .. } => format!(
            "BRAIN answered with a server error (HTTP {status}), even after trying again a few times."
        ),
        other => format!("{other}."),
    }
}

/// One kind of sync with its options; stored as the task's parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "job")]
pub enum SyncJob {
    /// What this account may use (regions, delays, universes, neutralizations).
    Access,
    Catalog(CatalogSyncOptions),
    Alphas(AlphaSyncOptions),
    Pnl(PnlSyncOptions),
    KeeperCorrelations { #[serde(rename = "alphaIds")] alpha_ids: Vec<String> },
    /// Your account's own figures: pyramid counts and multipliers, daily simulations (the streak)
    /// and submissions, your Genius level.
    Account,
}

impl SyncJob {
    pub fn kind(&self) -> &'static str {
        match self {
            SyncJob::Access => ACCESS_TASK,
            SyncJob::Catalog(_) => CATALOG_TASK,
            SyncJob::Alphas(_) => ALPHAS_TASK,
            SyncJob::Pnl(_) => PNL_TASK,
            SyncJob::KeeperCorrelations { .. } => KEEPERS_TASK,
            SyncJob::Account => ACCOUNT_TASK,
        }
    }

    /// Runs first when several jobs are queued: access, then the catalog and alphas, then PnL.
    fn priority(&self) -> i64 {
        match self {
            SyncJob::Access => 30,
            SyncJob::Account => 28,
            SyncJob::Alphas(_) => 25,
            SyncJob::Catalog(_) => 20,
            SyncJob::Pnl(_) => 10,
            SyncJob::KeeperCorrelations { .. } => 15,
        }
    }

    pub fn title(&self) -> String {
        match self {
            SyncJob::Access => "Sync what this account may use".into(),
            SyncJob::Account => "Fetch your pyramid counts, streak and submissions from BRAIN".into(),
            SyncJob::Catalog(o) => {
                let what = if o.fields {
                    "datasets and fields"
                } else {
                    "datasets"
                };
                let scopes = match o.scopes.len() {
                    0 => "every accessible scope".to_string(),
                    1 => o.scopes[0].label(),
                    n => format!("{n} scopes"),
                };
                let mode = match o.mode {
                    CatalogMode::All => String::new(),
                    CatalogMode::Missing => ", missing only".into(),
                    CatalogMode::Stale { days } => format!(", older than {days} days"),
                };
                format!("Sync catalog {what}: {scopes}{mode}")
            }
            SyncJob::Alphas(o) => format!(
                "Fetch {}{}{}",
                o.label(),
                if o.fetches_pnl() { ", with daily PnL" } else { "" },
                if o.full { " (full)" } else { "" }
            ),
            SyncJob::KeeperCorrelations { alpha_ids } => format!("Refresh production correlation · {} shortlist alphas", alpha_ids.len()),
            SyncJob::Pnl(o) => format!(
                "Sync daily PnL{}: {}{}{}",
                if o.sets.is_empty() {
                    String::new()
                } else {
                    format!(" and {}", o.sets.join(", "))
                },
                if o.alpha_ids.is_empty() {
                    o.scope.label()
                } else {
                    format!("{} alphas", o.alpha_ids.len())
                },
                if o.refresh { " (refresh)" } else { "" },
                o.max_requests
                    .map(|m| format!(", at most {m} API calls"))
                    .unwrap_or_default()
            ),
        }
    }

    pub fn from_task(task: &Task) -> Result<Self, SyncError> {
        serde_json::from_value(task.params.clone())
            .map_err(|e| SyncError::Unexpected(format!("sync task {}: {e}", task.id)))
    }
}

/// Queues a sync job, or returns the unfinished task already queued for the same job.
pub fn queue_sync(store: &Store, job: &SyncJob) -> Result<String, SyncError> {
    if let SyncJob::KeeperCorrelations { alpha_ids } = job
        && (alpha_ids.is_empty() || alpha_ids.len() > 1_000 || alpha_ids.iter().any(|id|
            id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        ))
    {
        return Err(SyncError::Unexpected("Choose 1–1000 valid shortlist alpha IDs".into()));
    }
    let params = serde_json::to_value(job).map_err(|e| SyncError::Unexpected(e.to_string()))?;
    let open = store.tasks(&TaskFilter {
        kind: Some(job.kind().into()),
        states: vec![
            TaskState::Queued,
            TaskState::Running,
            TaskState::Waiting,
            TaskState::Paused,
        ],
        ..TaskFilter::default()
    })?;
    if let Some(t) = open.into_iter().find(|t| t.params == params) {
        return Ok(t.id);
    }
    Ok(store.create_task(&NewTask {
        kind: job.kind().into(),
        title: job.title(),
        params,
        priority: job.priority(),
        ..NewTask::default()
    })?)
}

/// "Sync everything": access, the account's own figures, the catalog of every accessible scope (missing scopes only, with
/// fields if asked), new alphas, and PnL for alphas missing it. Returns the task ids.
pub fn queue_everything(store: &Store, fields: bool) -> Result<Vec<String>, SyncError> {
    [
        SyncJob::Access,
        SyncJob::Account,
        SyncJob::Catalog(CatalogSyncOptions {
            fields,
            mode: CatalogMode::Missing,
            ..CatalogSyncOptions::default()
        }),
        SyncJob::Alphas(AlphaSyncOptions::default()),
        SyncJob::Pnl(PnlSyncOptions::default()),
    ]
    .iter()
    .map(|j| queue_sync(store, j))
    .collect()
}

/// Unfinished and recent sync tasks, newest first.
pub fn sync_tasks(store: &Store, limit: u32) -> Result<Vec<Task>, SyncError> {
    let mut out = Vec::new();
    for kind in SYNC_TASKS {
        out.extend(store.tasks(&TaskFilter {
            kind: Some(kind.into()),
            limit: Some(limit),
            ..TaskFilter::default()
        })?);
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    out.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome", content = "message")]
pub enum JobOutcome {
    Done(String),
    Waiting(String),
    /// Paused, cancelled or shut down part-way; the work so far is kept.
    Stopped,
    Failed(String),
}

struct Shared {
    progress: Progress,
    checkpoint: Value,
    dirty: bool,
}

/// Runs one claimed sync task to its end, keeping its lease, progress and checkpoint current.
pub async fn run_sync_task(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    task: &Task,
    owner: &str,
    stop: &AtomicBool,
) -> JobOutcome {
    let job = match SyncJob::from_task(task) {
        Ok(j) => j,
        Err(e) => {
            let msg = e.to_string();
            let _ = store.fail_task(&task.id, owner, &msg, None);
            return JobOutcome::Failed(msg);
        }
    };
    let shared = Arc::new(Mutex::new(Shared {
        progress: Progress::default(),
        checkpoint: if task.checkpoint.is_object() {
            task.checkpoint.clone()
        } else {
            json!({})
        },
        dirty: false,
    }));
    let retry_work: Option<Vec<(String, String)>> = task.checkpoint.get("pnlPending")
        .and_then(|value| serde_json::from_value(value.clone()).ok());
    let progress = {
        let shared = shared.clone();
        move |m: &str| {
            if let Ok(mut s) = shared.lock() {
                s.progress.message = m.to_string();
                s.dirty = true;
            }
        }
    };
    let work = async {
        match &job {
            SyncJob::Access => {
                let r = sync_access(session, store, governor).await?;
                let msg = format!(
                    "This account may use {} region/delay combinations ({} scopes): {}.",
                    r.combinations,
                    r.scopes,
                    r.regions.join(", ")
                );
                Ok::<_, SyncError>((msg, json!(r)))
            }
            SyncJob::KeeperCorrelations { alpha_ids } => {
                use pw_brain::Fetch;
                use pw_store::race::ReviewStep;
                let start = task.checkpoint.get("keeperOffset").and_then(Value::as_u64).unwrap_or_default() as usize;
                let mut missing = task.checkpoint.get("keeperMissing").and_then(Value::as_u64).unwrap_or_default();
                let mut requests = 0;
                for (index, id) in alpha_ids.iter().enumerate().skip(start) {
                    let result = crate::catalog::call(session, governor, &mut requests, |client| {
                        async move { client.prod_correlation(id).await }
                    }).await;
                    match result {
                        Ok(Fetch::Ready(corr)) if corr.max.is_some() => {
                            store.save_review_step(id, ReviewStep::ProdCorrelation, &json!({
                                "max": corr.max, "min": corr.min, "table": corr.table
                            }))?;
                        }
                        Ok(Fetch::Wait(wait)) => return Err(SyncError::Wait(wait.max(Duration::from_secs(1)))),
                        Ok(Fetch::Ready(_))
                        | Err(SyncError::Session(SessionError::Brain(BrainError::Http { status: 404, .. }))) => missing += 1,
                        Err(error) => return Err(error),
                    }
                    let done = index + 1;
                    let p = Progress {
                        done: done as u64, total: Some(alpha_ids.len() as u64),
                        message: format!("Checked {done}/{} · {missing} unavailable", alpha_ids.len()),
                    };
                    let checkpoint = json!({ "keeperOffset": done, "keeperMissing": missing });
                    store.heartbeat_task(&task.id, owner, LEASE_MS, Some(&p), Some(&checkpoint))?;
                    if let Ok(mut state) = shared.lock() {
                        state.progress = p;
                        state.checkpoint = checkpoint;
                        state.dirty = false;
                    }
                }
                let message = format!("Checked {} · {missing} unavailable", alpha_ids.len());
                Ok((message, json!({ "checked": alpha_ids.len(), "unavailable": missing })))
            }
            SyncJob::Account => {
                let r = crate::account::sync_account(session, store, governor, &progress).await?;
                let streak = match r.streak {
                    Some(n) if r.streak_at_least => format!("streak at least {n} days"),
                    Some(n) => format!("streak {n} days"),
                    None => "streak not available".into(),
                };
                let pyramids = match (r.pyramids, r.active_pyramids) {
                    (Some(p), Some(a)) => {
                        format!("{p} pyramids with alphas this quarter, {a} with 3 or more")
                    }
                    _ => "pyramid counts not available".into(),
                };
                let mut msg = format!("{}: {pyramids}; {streak}.", r.quarter);
                if !r.unavailable.is_empty() {
                    msg.push_str(&format!(" Not given by BRAIN: {}.", r.unavailable.join("; ")));
                }
                Ok((msg, json!(r)))
            }
            SyncJob::Catalog(o) => {
                // A resumed job skips the scopes and datasets already stored.
                let mut checkpoint: crate::catalog::CatalogCheckpoint = task
                    .checkpoint
                    .get("catalog")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let save = |c: &crate::catalog::CatalogCheckpoint, _: &crate::catalog::CatalogSyncReport| {
                    if let Ok(mut s) = shared.lock() {
                        s.checkpoint["catalog"] = json!(c);
                        s.progress.done = (c.datasets_done.len() + c.fields_done.len()) as u64;
                        s.dirty = true;
                    }
                };
                let r = sync_catalog(session, store, governor, o, &mut checkpoint, &progress, &save).await?;
                let msg = format!(
                    "Synced {} scope(s) ({} datasets{}); {} already current.{}",
                    r.scopes_synced.len(),
                    r.datasets,
                    if o.fields {
                        format!(", {} fields", r.fields)
                    } else {
                        String::new()
                    },
                    r.scopes_skipped.len(),
                    if r.fetches_saved > 0 {
                        format!(
                            " {} field fetches saved by sharing datasets across universes.",
                            r.fetches_saved
                        )
                    } else {
                        String::new()
                    }
                );
                Ok((msg, json!(r)))
            }
            SyncJob::Alphas(o) => {
                // A resumed job continues from the last stored window.
                let cursor: Option<crate::AlphaCursor> = task
                    .checkpoint
                    .get("alphaCursor")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
                let save = |c: &crate::AlphaCursor| {
                    if let Ok(mut s) = shared.lock() {
                        s.checkpoint["alphaCursor"] = json!(c);
                        s.progress.done = c.found as u64;
                        s.progress.total = (!c.expected.is_empty()).then(|| c.expected.iter().sum());
                        // Persist each completed date window so a pause or exit during the next
                        // BRAIN request resumes after the last committed batch.
                        s.dirty = store.heartbeat_task(
                            &task.id, owner, LEASE_MS, Some(&s.progress), Some(&s.checkpoint),
                        ).is_err();
                    }
                };
                let listed = task.checkpoint.get("alphasListed").and_then(Value::as_bool) == Some(true);
                let r = if listed {
                    task.checkpoint
                        .get("alphaReport")
                        .and_then(|v| serde_json::from_value::<crate::AlphaSyncReport>(v.clone()).ok())
                } else {
                    None
                };
                // Live submitted alphas bring their daily PnL in a second step; say which step runs.
                let two_steps = o.fetches_pnl();
                let listing = |m: &str| {
                    if two_steps {
                        progress(&format!("Step 1 of 2 · alphas: {m}"));
                    } else {
                        progress(m);
                    }
                };
                let r = match r {
                    Some(r) => r,
                    None => {
                        let r = crate::sync_alphas_from(
                            session,
                            store,
                            governor,
                            o.clone(),
                            cursor,
                            &listing,
                            &save,
                        )
                        .await?;
                        if let Ok(mut s) = shared.lock() {
                            s.checkpoint["alphasListed"] = json!(true);
                            s.checkpoint["alphaReport"] = json!(r);
                            s.dirty = true;
                        }
                        r
                    }
                };
                let mut msg = format!(
                    "Fetched {} {} alphas ({} in {}){}; {} in the warehouse.",
                    r.listed,
                    r.set.label(),
                    r.in_scope,
                    r.scope,
                    if r.filtered_out > 0 {
                        format!(", {} left out by the filters", r.filtered_out)
                    } else {
                        String::new()
                    },
                    r.total
                );
                let mut report = json!(r);
                // Live submitted alphas are fetched fully: their daily PnL follows.
                if o.fetches_pnl() {
                    let scope = pw_store::alphas::AlphaScope {
                        status: Some("ACTIVE".into()),
                        ..o.scope.clone()
                    };
                    // The alphas' progress is complete; the PnL step reports its own.
                    if let Ok(mut s) = shared.lock() {
                        s.progress.total = None;
                        s.dirty = true;
                    }
                    let pnl_progress = |m: &str| progress(&format!("Step 2 of 2 · daily PnL: {m}"));
                    let p = sync_pnl_resuming(
                        session,
                        store,
                        governor,
                        &PnlSyncOptions {
                            scope,
                            stale_days: Some(2),
                            ..PnlSyncOptions::default()
                        },
                        retry_work.as_deref(),
                        &pnl_progress,
                    )
                    .await?;
                    msg.push_str(&format!(
                        " Daily PnL stored for {} live alpha(s){}.",
                        p.stored,
                        if p.not_ready > 0 {
                            format!("; {} still being computed by BRAIN", p.not_ready)
                        } else {
                            String::new()
                        }
                    ));
                    report["pnl"] = json!(p);
                }
                Ok((msg, report))
            }
            SyncJob::Pnl(o) => {
                let r = sync_pnl_resuming(session, store, governor, o, retry_work.as_deref(), &progress).await?;
                let mut msg = format!(
                    "Stored daily PnL for {} alphas; {} of {} alphas now have PnL.",
                    r.stored, r.with_pnl, r.alphas
                );
                for (set, n) in &r.sets_stored {
                    msg.push_str(&format!(" Stored {set} for {n} alphas."));
                }
                if r.budget_reached {
                    msg.push_str(&format!(
                        " Stopped at the budget of {} API calls; {} left for the next run.",
                        r.requests, r.left
                    ));
                }
                if r.not_ready > 0 {
                    msg.push_str(&format!(
                        " {} are still being computed by BRAIN.",
                        r.not_ready
                    ));
                }
                Ok((msg, json!(r)))
            }
        }
    };

    // Keeps the lease and shows progress; ends the run when the task is paused or cancelled.
    let watch = async {
        loop {
            tokio::time::sleep(HEARTBEAT).await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let (p, c) = match shared.lock() {
                Ok(mut s) => {
                    let dirty = std::mem::take(&mut s.dirty);
                    (
                        dirty.then(|| s.progress.clone()),
                        dirty.then(|| s.checkpoint.clone()),
                    )
                }
                Err(_) => (None, None),
            };
            if store
                .heartbeat_task(&task.id, owner, LEASE_MS, p.as_ref(), c.as_ref())
                .is_err()
            {
                return;
            }
        }
    };

    let result = tokio::select! {
        r = work => Some(r),
        () = watch => None,
    };
    let Some(result) = result else {
        return JobOutcome::Stopped;
    };
    match result {
        Ok((msg, mut report)) => {
            let checkpoint = shared
                .lock()
                .map(|s| s.checkpoint.clone())
                .unwrap_or_else(|_| json!({}));
            let mut checkpoint = if checkpoint.is_object() {
                checkpoint
            } else {
                json!({})
            };
            let pnl_result = if task.kind == PNL_TASK { Some(&mut report) } else { report.get_mut("pnl") };
            let mut wait = None;
            let mut pending_exhausted = false;
            if let Some((result, pnl)) = pnl_result.and_then(|result| {
                let pnl = serde_json::from_value::<PnlSyncReport>(result.clone()).ok()?;
                Some((result, pnl))
            }) {
                let passes = checkpoint["pnlPasses"].as_u64().unwrap_or(0) + 1;
                checkpoint["pnlPasses"] = json!(passes);
                checkpoint["pnlPending"] = json!(pnl.pending);
                if let Some(result) = result.as_object_mut() { result.remove("pending"); }
                if !pnl.pending.is_empty() && !pnl.budget_reached && passes < u64::from(MAX_ATTEMPTS) {
                    let reason = if pnl.rate_limited { "rateLimit" } else { "pnlPreparing" };
                    let delay = pnl.retry_after_ms.max(if pnl.rate_limited { 300_000 } else { 120_000 });
                    let due = now_ms().saturating_add(i64::try_from(delay).unwrap_or(i64::MAX));
                    wait = Some((reason, due));
                } else if !pnl.pending.is_empty() && !pnl.budget_reached {
                    pending_exhausted = true;
                    checkpoint["pnlPasses"] = json!(0);
                }
            }
            checkpoint["result"] = report;
            let progress = Progress {
                done: u64::from(wait.is_none() && !pending_exhausted),
                total: wait.is_none().then_some(1),
                message: msg.clone(),
            };
            if store.heartbeat_task(&task.id, owner, LEASE_MS, Some(&progress), Some(&checkpoint)).is_err() {
                return JobOutcome::Stopped;
            }
            if let Some((reason, due)) = wait {
                return if store.wait_task(&task.id, owner, reason, due).is_ok() {
                    JobOutcome::Waiting(reason.into())
                } else {
                    JobOutcome::Stopped
                };
            }
            if pending_exhausted {
                let msg = format!("{msg} Automatic retries ended; Retry fetches the outstanding record sets.");
                let _ = store.fail_task(&task.id, owner, &msg, None);
                return JobOutcome::Failed(msg);
            }
            if store.finish_task(&task.id, owner, &msg).is_ok() { JobOutcome::Done(msg) } else { JobOutcome::Stopped }
        }
        Err(e) => {
            // Keep the checkpoint so the next run skips what is done.
            if let Ok(s) = shared.lock() {
                let _ =
                    store.heartbeat_task(&task.id, owner, LEASE_MS, Some(&s.progress), Some(&s.checkpoint));
            }
            settle_error(store, task, owner, e)
        }
    }
}

fn settle_error(store: &Store, task: &Task, owner: &str, e: SyncError) -> JobOutcome {
    let now = now_ms();
    let wait = |reason: &str, until: i64| {
        let _ = store.wait_task(&task.id, owner, reason, until);
        JobOutcome::Waiting(reason.to_string())
    };
    match e {
        SyncError::Session(SessionError::Locked(_)) => wait("signIn", i64::MAX),
        SyncError::Wait(d) => wait(
            "rateLimit",
            now + i64::try_from(d.as_millis()).unwrap_or(i64::MAX / 2),
        ),
        SyncError::Session(SessionError::Brain(BrainError::RateLimited { retry_after })) => wait(
            "rateLimit",
            now + i64::try_from(retry_after.unwrap_or(Duration::from_secs(60)).as_millis()).unwrap_or(60_000),
        ),
        SyncError::Session(SessionError::Brain(ref b))
            if b.is_transient() && task.attempts < MAX_ATTEMPTS =>
        {
            // Longer each time: a short outage passes within the first waits, a long one does
            // not use up every attempt in a few minutes.
            let minutes = RETRY_MINUTES[usize::try_from(task.attempts.saturating_sub(1))
                .unwrap_or(0)
                .min(RETRY_MINUTES.len() - 1)];
            let msg = format!(
                "{} Pitwall keeps its place and tries again in {minutes} minute{} (attempt {} of {MAX_ATTEMPTS}).",
                trouble(b),
                if minutes == 1 { "" } else { "s" },
                task.attempts.max(1)
            );
            let _ = store.fail_task(&task.id, owner, &msg, Some(now + i64::from(minutes) * 60_000));
            JobOutcome::Waiting(msg)
        }
        SyncError::Session(SessionError::Brain(ref b)) if b.is_transient() => {
            let msg = format!(
                "{} It failed {MAX_ATTEMPTS} times over about an hour, so the job stopped; it keeps its place. {}",
                trouble(b),
                REMEDY
            );
            let _ = store.fail_task(&task.id, owner, &msg, None);
            JobOutcome::Failed(msg)
        }
        other => {
            let msg = other.to_string();
            let _ = store.fail_task(&task.id, owner, &msg, None);
            JobOutcome::Failed(msg)
        }
    }
}

/// Runs queued sync tasks one after another until none is due (or `stop` turns true). Returns
/// how many ran.
pub async fn run_queued_syncs(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    owner: &str,
    stop: &AtomicBool,
) -> Result<usize, SyncError> {
    let mut ran = 0;
    while !stop.load(Ordering::Relaxed) {
        store.wake_tasks(None)?;
        let Some(task) = store.claim_task(owner, &SYNC_TASKS, LEASE_MS)? else {
            break;
        };
        let outcome = run_sync_task(session, store, governor, &task, owner, stop).await;
        ran += 1;
        if matches!(outcome, JobOutcome::Waiting(ref r) if r == "signIn") {
            break;
        }
    }
    Ok(ran)
}

/// Claims and runs one sync task in the foreground (the CLI's `--wait`).
pub async fn run_sync_now(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    task_id: &str,
    owner: &str,
    stop: &AtomicBool,
) -> Result<JobOutcome, SyncError> {
    store.wake_tasks(None)?;
    let Some(task) = store.claim_task_id(task_id, owner, LEASE_MS)? else {
        let t = store.task(task_id)?;
        return Ok(match t.state {
            TaskState::Waiting => JobOutcome::Waiting(t.wait_reason.unwrap_or_default()),
            TaskState::Done => JobOutcome::Done(t.progress.message),
            TaskState::Running => JobOutcome::Waiting("running elsewhere".into()),
            other => JobOutcome::Failed(format!("the task is {}", other.as_str())),
        });
    };
    Ok(run_sync_task(session, store, governor, &task, owner, stop).await)
}
