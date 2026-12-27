//! The simulation driver: moves jobs through the crash-safe queue journal (roadmap 4.2).
//!
//! One [`step`] sends what is queued (one multi-simulation of up to ten per call, reserved
//! against the governor first), polls what is due, and records finished simulations on their
//! trials. Every state change is written before the network call it guards, so a crash at any
//! point leaves a job either queued (not sent), orphaned (maybe sent: reconcile, never resend
//! blindly) or sent (resume polling). [`recover`] runs once at start-up.

use std::sync::Arc;
use std::time::Duration;

use pw_brain::{BrainError, Fetch, SimulationPoll, SimulationRequest, SimulationResult};
use pw_governor::{Governor, Priority, Refusal};
use pw_session::{SessionError, SessionManager};
use pw_store::queue::Job;
use pw_store::{Store, now_ms};
use serde::Serialize;
use serde_json::Value;

/// Jobs at or above this priority were started by you (the Workbench) and reserve quota as manual
/// work, which the governor's reserve does not hold back.
pub const MANUAL_PRIORITY: i64 = 100;
/// How long a claimed poll is held before another process may take it.
const POLL_HOLD_MS: i64 = 60_000;

/// What one step did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepReport {
    pub sent: usize,
    pub polled: usize,
    /// (trial id, alpha id) for every simulation that produced an alpha.
    pub finished: Vec<(String, String)>,
    /// (trial id, error) for every simulation that failed.
    pub failed: Vec<(String, String)>,
    /// Why nothing was sent although work was queued.
    pub held: Option<String>,
    /// Alphas that got Pitwall's tag on BRAIN this step.
    pub tagged: usize,
    /// Batches (one BRAIN multi-simulation each) that finished this step, whole.
    pub batches: Vec<BatchDone>,
}

/// A batch that finished: every simulation in it has its result (children BRAIN did not run go
/// again on their own, as batches of their own).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchDone {
    pub job_id: String,
    /// Simulations the batch settled (finished or failed).
    pub size: usize,
    /// (trial id, alpha id) for each simulation in it that produced an alpha.
    pub finished: Vec<(String, String)>,
    pub failed: usize,
}

impl BatchDone {
    /// Highest absolute Sharpe among trusted results with both headline metrics.
    pub fn best_trusted(&self, store: &Store) -> Option<(String, f64, f64)> {
        self.finished.iter().filter_map(|(_, id)| {
            let stats = store.alpha(id).ok()?.in_sample?;
            let (sharpe, fitness) = (stats.sharpe?, stats.fitness?);
            (sharpe.is_finite() && fitness.is_finite() && crate::judge::unreliable(&stats).is_none())
                .then(|| (id.clone(), sharpe, fitness))
        }).max_by(|a, b| {
            a.1.abs().total_cmp(&b.1.abs())
                .then_with(|| a.2.abs().total_cmp(&b.2.abs()))
                .then_with(|| b.0.cmp(&a.0))
        })
    }

    /// The alpha with the largest absolute in-sample Sharpe, with that Sharpe (signed).
    pub fn best(&self, store: &Store) -> Option<(String, f64)> {
        self.finished
            .iter()
            .filter_map(|(_, a)| {
                let s = store.alpha(a).ok()?.in_sample?.sharpe?;
                s.is_finite().then(|| (a.clone(), s))
            })
            .max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DriverError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Store(#[from] pw_store::StoreError),
}

impl DriverError {
    /// Whether BRAIN — its API, or the session it backs — is the cause, rather than a local system
    /// issue at this end (the account database). Only a BRAIN cause should pause the queue: a local
    /// hiccup is logged and retried on the next step, so simulations never stop for something here.
    pub fn from_brain(&self) -> bool {
        match self {
            // A session error that is itself a local store failure is not BRAIN's doing.
            DriverError::Session(SessionError::Store(_)) => false,
            DriverError::Session(_) => true,
            DriverError::Store(_) => false,
        }
    }
}

/// Start-up: jobs interrupted mid-send become orphans; those with a location reached BRAIN and
/// resume polling. Orphans without one are left to [`reconcile`], which looks for their alphas at
/// BRAIN before anything is sent again. Returns how many orphans wait for reconciliation.
pub fn recover(store: &Store) -> Result<usize, DriverError> {
    let rec = store.recover()?;
    // Polls held by the process that stopped are due again now.
    let now = now_ms();
    for job in &rec.resumed {
        if job.not_before > now {
            store.reschedule_poll(&job.id, now)?;
        }
    }
    let mut waiting = 0;
    for job in rec.orphaned {
        // A job with a location reached BRAIN: keep polling (mark_sent accepts orphaned jobs).
        if let Some(loc) = &job.location_url {
            store.mark_sent(&job.id, loc, now_ms())?;
            continue;
        }
        waiting += 1;
    }
    Ok(waiting)
}

/// How long an interrupted send may still turn up at BRAIN (a simulation can run this long)
/// before it is considered never received and is sent again.
pub const RECONCILE_WINDOW_MS: i64 = 30 * 60_000;

/// What [`reconcile`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reconciled {
    /// Orphans whose alphas were found at BRAIN (recorded; nothing resent).
    pub found: usize,
    /// Orphans still within the window: looked for again later.
    pub waiting: usize,
    /// Orphans past the window with nothing at BRAIN: queued to be sent again.
    pub requeued: usize,
}

fn same_settings(a: &pw_brain::Settings, b: &pw_brain::Settings) -> bool {
    a.instrument_type.eq_ignore_ascii_case(&b.instrument_type)
        && a.region.eq_ignore_ascii_case(&b.region)
        && a.universe.eq_ignore_ascii_case(&b.universe)
        && a.delay == b.delay
        && a.decay == b.decay
        && a.neutralization.eq_ignore_ascii_case(&b.neutralization)
        && (a.truncation - b.truncation).abs() < 1e-9
}

/// Settles interrupted sends without risking a double charge: each orphan's requests are looked
/// for among the alphas BRAIN created since the job was queued (same expression by canonical hash,
/// same settings). Found: the trials take those alphas. Not found yet: looked for again in a
/// minute, until [`RECONCILE_WINDOW_MS`] has passed; only then is the job sent again.
pub async fn reconcile(session: &SessionManager, store: &Store) -> Result<Reconciled, DriverError> {
    reconcile_at(session, store, now_ms()).await
}

/// [`reconcile`] as of `now` (tests use it to let the window pass).
pub async fn reconcile_at(
    session: &SessionManager,
    store: &Store,
    now: i64,
) -> Result<Reconciled, DriverError> {
    let mut out = Reconciled::default();
    let due: Vec<Job> = store
        .jobs(&["orphaned"], 200)?
        .into_iter()
        .filter(|j| j.not_before <= now)
        .collect();
    for job in due {
        if let Some(loc) = &job.location_url {
            store.mark_sent(&job.id, loc, now)?;
            continue;
        }
        let requests: Vec<SimulationRequest> =
            serde_json::from_value::<Vec<SimulationRequest>>(job.request.clone())
                .or_else(|_| {
                    serde_json::from_value::<SimulationRequest>(job.request.clone()).map(|r| vec![r])
                })
                .unwrap_or_default();
        let from = chrono::DateTime::from_timestamp_millis(job.created_at - 60_000).unwrap_or_default();
        let until = chrono::Utc::now() + chrono::Duration::minutes(1);
        let base = pw_brain::AlphaQuery {
            hidden: Some(false),
            ..pw_brain::AlphaQuery::default()
        };
        let (rows, _) = session
            .run(|c| {
                let base = base.clone();
                async move { pw_brain::paging::list_all_alphas(&c, &base, from, until).await }
            })
            .await?;
        let alphas: Vec<pw_brain::Alpha> = rows
            .into_iter()
            .filter_map(|r| serde_json::from_value(r).ok())
            .collect();
        let matched: Vec<Option<pw_brain::Alpha>> = requests
            .iter()
            .map(|r| {
                let wanted = r.regular.as_deref().and_then(pw_fx::canonical).map(|c| c.hash);
                alphas
                    .iter()
                    .find(|a| {
                        let code = a
                            .regular
                            .as_ref()
                            .and_then(|c| c.code.as_deref())
                            .and_then(pw_fx::canonical)
                            .map(|c| c.hash);
                        wanted.is_some()
                            && code == wanted
                            && a.settings.as_ref().is_some_and(|s| same_settings(s, &r.settings))
                    })
                    .cloned()
            })
            .collect();
        if matched.iter().any(Option::is_some) {
            for a in matched.iter().flatten() {
                let hashes = pw_sync::code_hashes(a);
                store.upsert_alpha(a, hashes.as_ref())?;
            }
            let outcomes: Vec<(String, Option<String>)> = job
                .trial_ids
                .iter()
                .cloned()
                .zip(matched.iter().map(|m| m.as_ref().map(|a| a.id.clone())))
                .collect();
            store.resolve_orphan(&job.id, &outcomes)?;
            out.found += 1;
        } else if now - job.updated_at < RECONCILE_WINDOW_MS {
            store.defer_orphan(&job.id, now + 60_000)?;
            out.waiting += 1;
        } else {
            store.requeue_orphan(&job.id)?;
            out.requeued += 1;
        }
    }
    Ok(out)
}

/// Fits settings to what BRAIN accepts for the code they carry: anything that parses as a Fast
/// Expression (and every SuperAlpha) goes out as `FASTEXPR`, whatever language a form picked; only
/// code asked for as Python, that is not a Fast Expression, keeps Python and its rules.
pub fn fit_settings(settings: &mut pw_brain::Settings, kind: pw_brain::SimulationKind, code: &[&str]) {
    let python = settings.language.eq_ignore_ascii_case("PYTHON")
        && kind == pw_brain::SimulationKind::Regular
        && !code.iter().any(|c| pw_fx::canonical(c).is_some());
    settings.fit_language(!python);
}

/// [`fit_settings`] for a request about to be sent (old queued jobs included).
pub fn fit_request(r: &mut SimulationRequest) {
    let code: Vec<&str> = [&r.regular, &r.selection, &r.combo]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut settings = r.settings.clone();
    fit_settings(&mut settings, r.kind, &code);
    r.settings = settings;
}

/// Sends at most one queued job and polls every due one.
pub async fn step(
    session: &SessionManager,
    store: &Store,
    governor: &Arc<Governor>,
) -> Result<StepReport, DriverError> {
    let mut report = StepReport::default();
    // Sends interrupted by a crash (here or in another process) are settled before anything new.
    store.orphan_stale_sends(now_ms())?;
    reconcile(session, store).await?;
    // Fill the free concurrency slots (default 4, at most 8; SuperAlphas at most 3).
    // A send that BRAIN or the governor holds back stops the round; one refused for good does not.
    while report.held.is_none() && send_one(session, store, governor, &mut report).await? {}
    for job in store.due_polls(now_ms())? {
        // The CLI and the app share the database: only the process that claims a poll makes it.
        if !store.claim_poll(&job.id, now_ms(), POLL_HOLD_MS)? {
            continue;
        }
        report.polled += 1;
        poll_job(session, store, &job, &mut report).await?;
    }
    tag_some(session, store, governor, &mut report).await?;
    Ok(report)
}

/// Alphas tagged per step: a light touch next to sends and polls.
const TAGS_PER_STEP: u32 = 3;

/// Puts Pitwall's tags (`pitwall_<handle>`, `pitwall` or your own) on alphas it simulated, a few per step and paced like
/// every request, so they can be found on BRAIN and picked by a SuperAlpha selection. The alpha's
/// own tags are kept. A failure is tried again later; a locked session waits for the next step.
async fn tag_some(
    session: &SessionManager,
    store: &Store,
    governor: &Arc<Governor>,
    report: &mut StepReport,
) -> Result<(), DriverError> {
    if !store.tagging_enabled()? {
        return Ok(());
    }
    let tag = store.pitwall_tag()?;
    let ours = store.pitwall_tags()?;
    for (alpha_id, mut tags) in store.untagged_alphas(TAGS_PER_STEP)? {
        for t in &ours {
            if !tags.contains(t) {
                tags.push(t.clone());
            }
        }
        governor.pace().await;
        let body = serde_json::json!({ "tags": tags });
        let result = session
            .run(|c| {
                let id = alpha_id.clone();
                let body = body.clone();
                async move { c.set_properties(&id, &body).await }
            })
            .await;
        match result {
            Ok(_) => {
                store.record_tag(&alpha_id, &tag, Ok(&tags))?;
                report.tagged += 1;
            }
            Err(SessionError::Locked(_)) => return Ok(()),
            Err(e) => store.record_tag(&alpha_id, &tag, Err(&e.to_string()))?,
        }
    }
    Ok(())
}

/// How long until the queue next needs attention (capped at a minute).
pub fn next_wait(store: &Store) -> Duration {
    match store.next_wakeup() {
        Ok(Some(at)) => Duration::from_millis((at - now_ms()).clamp(200, 60_000) as u64),
        _ => Duration::from_secs(2),
    }
}

/// Sends the next queued job if a concurrency slot is free. Returns whether it claimed one.
async fn send_one(
    session: &SessionManager,
    store: &Store,
    governor: &Arc<Governor>,
    report: &mut StepReport,
) -> Result<bool, DriverError> {
    // Peek first so a refusal does not leave a claimed job behind.
    let counts = store.queue_counts()?;
    if counts.queued == 0 {
        return Ok(false);
    }
    // Running simulations were just stopped: their slots free on BRAIN's side after a while.
    if let Some(until) = store.sends_held_until()? {
        let secs = ((until - now_ms()) / 1000).max(1);
        report.held = Some(format!(
            "new simulations wait {secs}s after running ones were stopped, while BRAIN frees their slots"
        ));
        return Ok(false);
    }
    // One setting for everything: requests at once (less for a while after BRAIN said its limit
    // was full, since the website shares the slots), SuperAlphas and region-agnostic alphas apart.
    let c = store.concurrency()?;
    if c.in_flight >= c.effective {
        return Ok(false);
    }
    let job = match store.claim_next_limited(
        now_ms(),
        c.super_in_flight < c.super_limit,
        c.agnostic_in_flight < c.agnostic_limit,
    )? {
        Some(j) => j,
        None => return Ok(false),
    };
    let requests: Vec<SimulationRequest> =
        match serde_json::from_value::<Vec<SimulationRequest>>(job.request.clone())
            .or_else(|_| serde_json::from_value::<SimulationRequest>(job.request.clone()).map(|r| vec![r]))
        {
            Ok(mut r) => {
                r.iter_mut().for_each(fit_request);
                r
            }
            Err(e) => {
                store.fail_job(&job.id, &format!("unreadable request: {e}"), None)?;
                fail_trials(store, &job, "unreadable request", report)?;
                return Ok(true);
            }
        };
    let priority = if job.priority >= MANUAL_PRIORITY {
        Priority::Manual
    } else {
        Priority::Automated
    };
    let reservation = match governor.reserve(requests.len() as u32, priority) {
        Ok(r) => r,
        Err(refusal) => {
            let retry_in = match &refusal {
                Refusal::QuotaExhausted { resets_in_secs } => resets_in_secs.unwrap_or(3_600),
                Refusal::ReserveProtected { .. } => 3_600,
                Refusal::CircuitOpen { retry_in_secs } => *retry_in_secs,
            };
            store.fail_job(
                &job.id,
                &refusal.to_string(),
                Some(now_ms() + retry_in as i64 * 1_000),
            )?;
            report.held = Some(refusal.to_string());
            return Ok(true);
        }
    };
    let _slot = governor.slot().await;
    governor.pace().await;
    let sent = session
        .run(|c| {
            let requests = requests.clone();
            async move { c.create_simulation(&requests).await }
        })
        .await;
    match sent {
        Ok(created) => {
            reservation.sent(&created.limits);
            store.mark_sent(&job.id, created.location.as_str(), now_ms() + 2_000)?;
            report.sent += requests.len();
        }
        Err(SessionError::Brain(BrainError::ConcurrencyLimit)) => {
            // Nothing wrong with the request: every slot is busy (the website shares them). Keep
            // to what we have out for a while and send this one when a slot frees up.
            // Ours out, not counting this one (still marked as sending).
            let out = store.concurrency()?.in_flight.saturating_sub(1);
            store.note_concurrency_refusal(out)?;
            store.fail_job(
                &job.id,
                &BrainError::ConcurrencyLimit.to_string(),
                Some(now_ms() + 15_000),
            )?;
            report.held = Some(format!(
                "BRAIN's simulation slots are full ({out} of ours out; the website shares them): waiting for one to free up"
            ));
            return Ok(false);
        }
        Err(SessionError::Brain(e)) if e.is_transient() => {
            store.fail_job(&job.id, &e.to_string(), Some(now_ms() + 60_000))?;
            report.held = Some(e.to_string());
        }
        Err(SessionError::Brain(e)) if requests.len() > 1 => {
            // BRAIN refused the batch as a whole: send each simulation on its own, so only the one
            // at fault fails.
            store.split_job(&job.id, &e.to_string())?;
        }
        Err(SessionError::Brain(e)) => {
            store.fail_job(&job.id, &e.to_string(), None)?;
            fail_trials(store, &job, &e.to_string(), report)?;
        }
        Err(other) => {
            // Locked or store trouble: put the job back untouched; the caller decides to wait.
            store.fail_job(&job.id, &other.to_string(), Some(now_ms() + 30_000))?;
            return Err(other.into());
        }
    }
    Ok(true)
}

/// How long a simulation may stay with BRAIN before Pitwall stops waiting: SuperAlphas take
/// longer.
pub const MAX_WITH_BRAIN_MS: i64 = 60 * 60_000;
pub const MAX_SUPER_WITH_BRAIN_MS: i64 = 120 * 60_000;

fn max_with_brain(job: &Job) -> i64 {
    let is_super = |v: &Value| {
        v.get("type")
            .and_then(Value::as_str)
            .is_some_and(|t| t.eq_ignore_ascii_case("SUPER"))
    };
    let sup = match &job.request {
        Value::Array(a) => a.iter().any(is_super),
        v => is_super(v),
    };
    if sup {
        MAX_SUPER_WITH_BRAIN_MS
    } else {
        MAX_WITH_BRAIN_MS
    }
}

async fn poll_job(
    session: &SessionManager,
    store: &Store,
    job: &Job,
    report: &mut StepReport,
) -> Result<(), DriverError> {
    let Some(location) = job.location_url.as_deref().and_then(|l| url::Url::parse(l).ok()) else {
        store.fail_job(&job.id, "sent without a location", None)?;
        return Ok(());
    };
    let polled = session
        .run(|c| {
            let location = location.clone();
            async move { c.poll_simulation(&location).await }
        })
        .await;
    let result = match polled {
        Ok(SimulationPoll::Pending { retry_after, .. }) => {
            // Bounded: a simulation BRAIN has not finished in its time is failed with why, not
            // waited on forever.
            let limit = max_with_brain(job);
            let with_brain = now_ms() - job.updated_at;
            if with_brain > limit {
                let why = format!(
                    "BRAIN has not finished this simulation after {} minutes, so Pitwall stopped waiting for it; BRAIN may be overloaded: try again later, or simulate it on the website to see what BRAIN says",
                    with_brain / 60_000
                );
                store.fail_job(&job.id, &why, None)?;
                fail_trials(store, job, &why, report)?;
                return Ok(());
            }
            let wait = retry_after.as_millis().clamp(500, 120_000) as i64;
            store.reschedule_poll(&job.id, now_ms() + wait)?;
            return Ok(());
        }
        Ok(SimulationPoll::Finished(r)) => r,
        Err(SessionError::Brain(e)) if e.is_transient() => {
            store.reschedule_poll(&job.id, now_ms() + 30_000)?;
            return Ok(());
        }
        Err(SessionError::Brain(e)) => {
            store.fail_job(&job.id, &e.to_string(), None)?;
            fail_trials(store, job, &e.to_string(), report)?;
            return Ok(());
        }
        Err(other) => return Err(other.into()),
    };
    // A multi-simulation that failed as a whole, before naming its children: each simulation
    // goes again on its own, so only the one at fault fails.
    if result.children.is_empty() && job.trial_ids.len() > 1 && !result.status.is_some_and(|s| s.succeeded())
    {
        let why = result
            .message
            .clone()
            .unwrap_or_else(|| "the batch failed".into());
        store.split_job(&job.id, &why)?;
        return Ok(());
    }
    // A multi-simulation lists children in request order; a single one carries its alpha.
    let outcomes: Vec<SimulationResult> = if result.children.is_empty() {
        vec![result]
    } else {
        let mut out = Vec::new();
        for child in &result.children {
            let r = session
                .run(|c| {
                    let child = child.clone();
                    async move { c.poll_simulation_id(&child).await }
                })
                .await;
            match r {
                Ok(SimulationPoll::Finished(r)) => out.push(r),
                Ok(SimulationPoll::Pending { .. }) => {
                    store.reschedule_poll(&job.id, now_ms() + 2_000)?;
                    return Ok(());
                }
                Err(SessionError::Brain(e)) if e.is_transient() => {
                    store.reschedule_poll(&job.id, now_ms() + 30_000)?;
                    return Ok(());
                }
                Err(SessionError::Brain(e)) => out.push(SimulationResult {
                    id: child.clone(),
                    status: Some(pw_brain::SimulationStatus::Error),
                    alpha: None,
                    parent: None,
                    children: vec![],
                    message: Some(e.to_string()),
                    location: None,
                    extra: Default::default(),
                }),
                Err(other) => return Err(other.into()),
            }
        }
        out
    };
    // Children BRAIN did not run because a sibling failed (or for its concurrency limit) go again
    // on their own; only a child that failed on its own merits fails.
    let requests: Vec<Value> = match &job.request {
        Value::Array(a) => a.clone(),
        other => vec![other.clone()],
    };
    let (finished_before, failed_before) = (report.finished.len(), report.failed.len());
    let mut again: Vec<(String, Value)> = Vec::new();
    for (i, (trial_id, outcome)) in job.trial_ids.iter().zip(&outcomes).enumerate() {
        if outcome.alpha.is_none()
            && job.trial_ids.len() > 1
            && not_its_fault(outcome)
            && let Some(r) = requests.get(i)
        {
            again.push((trial_id.clone(), r.clone()));
        }
    }
    if !again.is_empty() {
        store.requeue_trials(job, &again)?;
    }
    for (trial_id, outcome) in job.trial_ids.iter().zip(outcomes) {
        if again.iter().any(|(t, _)| t == trial_id) {
            continue;
        }
        match (&outcome.alpha, outcome.status) {
            (Some(alpha), status) if status.is_none_or(|s| s.succeeded()) => {
                store.set_trial_state(
                    trial_id,
                    pw_store::ledger::TrialState::Done,
                    Some(&outcome.id),
                    Some(alpha),
                    None,
                )?;
                // Mirror the alpha so the funnel can read its statistics and checks.
                if let Ok(Fetch::Ready(a)) = session
                    .run(|c| {
                        let alpha = alpha.clone();
                        async move { c.get_alpha(&alpha).await }
                    })
                    .await
                {
                    let hashes = pw_sync::code_hashes(&a);
                    store.upsert_alpha(&a, hashes.as_ref())?;
                }
                report.finished.push((trial_id.clone(), alpha.clone()));
            }
            _ => {
                let error = outcome
                    .message
                    .clone()
                    .unwrap_or_else(|| "simulation failed".into());
                let json = serde_json::json!({ "message": error, "location": outcome.location });
                store.set_trial_state(
                    trial_id,
                    pw_store::ledger::TrialState::Failed,
                    Some(&outcome.id),
                    None,
                    Some(&json),
                )?;
                crate::refusals::learn_from_trial(store, trial_id, &error);
                report.failed.push((trial_id.clone(), error));
            }
        }
    }
    store.finish_job(&job.id)?;
    let finished = report.finished[finished_before..].to_vec();
    let failed = report.failed.len() - failed_before;
    if !finished.is_empty() || failed > 0 {
        report.batches.push(BatchDone {
            job_id: job.id.clone(),
            size: finished.len() + failed,
            finished,
            failed,
        });
    }
    Ok(())
}

/// Whether a child that produced no alpha failed because of something else: BRAIN cancelled it
/// (a sibling failed) or had no slot for it. Such a child is sent again, not failed.
fn not_its_fault(outcome: &SimulationResult) -> bool {
    let message = outcome
        .message
        .as_deref()
        .unwrap_or_default()
        .to_ascii_uppercase();
    outcome.status == Some(pw_brain::SimulationStatus::Cancelled)
        || message.contains("CONCURRENT")
        || message.contains("CANCELLED")
        || message.contains("CANCELED")
}

fn fail_trials(store: &Store, job: &Job, error: &str, report: &mut StepReport) -> Result<(), DriverError> {
    for t in &job.trial_ids {
        let json = serde_json::json!({ "message": error });
        // A trial may already be final; ignore that.
        let _ = store.set_trial_state(t, pw_store::ledger::TrialState::Failed, None, None, Some(&json));
        crate::refusals::learn_from_trial(store, t, error);
        report.failed.push((t.clone(), error.to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn a_brain_cause_is_told_apart_from_a_local_one() {
        use pw_brain::BrainError;
        use pw_session::SessionState;
        // BRAIN's doing: its API, or a session that can no longer reach or satisfy it. These pause.
        assert!(DriverError::Session(SessionError::Brain(BrainError::ConcurrencyLimit)).from_brain());
        assert!(
            DriverError::Session(SessionError::Locked(SessionState::SignedOut { email: None })).from_brain()
        );
        // This end's doing: the account database, or the credential store. Neither stops the queue —
        // the step is logged and tried again.
        assert!(!DriverError::Store(pw_store::StoreError::NotFound("x".into())).from_brain());
        assert!(
            !DriverError::Session(SessionError::Store(pw_session::secrets::StoreError(
                "keychain".into()
            )))
            .from_brain()
        );
    }

    #[test]
    fn superalphas_get_longer_with_brain_than_regular_simulations() {
        let job = |request: Value| Job {
            id: "j".into(),
            batch_key: String::new(),
            trial_ids: vec!["t".into()],
            request,
            priority: 0,
            state: "sent".into(),
            location_url: None,
            attempts: 1,
            not_before: 0,
            last_error: None,
            created_at: 0,
            updated_at: 0,
        };
        assert_eq!(
            max_with_brain(&job(serde_json::json!({"type": "REGULAR"}))),
            MAX_WITH_BRAIN_MS
        );
        assert_eq!(
            max_with_brain(&job(serde_json::json!({"type": "SUPER"}))),
            MAX_SUPER_WITH_BRAIN_MS
        );
        assert_eq!(
            max_with_brain(&job(serde_json::json!([{"type": "REGULAR"}, {"type": "SUPER"}]))),
            MAX_SUPER_WITH_BRAIN_MS
        );
    }
}
