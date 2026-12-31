//! Race Control (roadmap Phase 4) in the app: simulate from the Workbench, watch the queue, and the
//! submit flow. A background runner drives the crash-safe queue while you are signed in, so your
//! simulations run whether or not a campaign is running, and tells you when they finish.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pw_auto::driver;
use pw_auto::race::{self, ManualRequest, Preflight, Queued, Review, SubmitOutcome};
use pw_auto::robust::{self, Instrument, Robustness};
use pw_governor::QuotaView;
use pw_session::SessionState;
use pw_store::now_ms;
use pw_store::queue::{Job, QueueCounts};
use pw_store::race::{ManualTrial, ReviewStep};
use serde::Serialize;

use crate::core::{CmdResult, CommandError, Core};
use crate::research::RunnerStatus;

/// The queue runner's state.
pub struct RaceHub {
    stop: Arc<AtomicBool>,
    status: std::sync::Mutex<RunnerStatus>,
    /// The day (UTC, days since 1970) a low-quota notice was last shown.
    quota_warned: std::sync::Mutex<Option<i64>>,
    submission: tokio::sync::Mutex<()>,
    aqp_allocation: tokio::sync::Mutex<()>,
    pub(crate) spc_write: tokio::sync::Mutex<()>,
}

impl Default for RaceHub {
    fn default() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            status: std::sync::Mutex::new(RunnerStatus::default()),
            quota_warned: std::sync::Mutex::new(None),
            submission: tokio::sync::Mutex::new(()),
            aqp_allocation: tokio::sync::Mutex::new(()),
            spc_write: tokio::sync::Mutex::new(()),
        }
    }
}

impl RaceHub {
    fn set_status(&self, running: bool, message: impl Into<String>) {
        if let Ok(mut s) = self.status.lock() {
            *s = RunnerStatus {
                running,
                message: message.into(),
                updated_at: now_ms(),
            };
        }
    }

    fn status(&self) -> RunnerStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A queue job as the Queue screen shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: String,
    pub state: String,
    pub simulations: usize,
    /// Started by you (Workbench) rather than a campaign.
    pub manual: bool,
    pub priority: i64,
    pub attempts: u32,
    pub not_before: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
    /// Region, delay and language the batch shares.
    pub batch: String,
}

impl From<Job> for JobView {
    fn from(j: Job) -> Self {
        Self {
            simulations: j.trial_ids.len(),
            manual: j.priority >= driver::MANUAL_PRIORITY,
            batch: j
                .batch_key
                .split('|')
                .skip(1)
                .take(4)
                .collect::<Vec<_>>()
                .join(" · "),
            id: j.id,
            state: j.state,
            priority: j.priority,
            attempts: j.attempts,
            not_before: j.not_before,
            last_error: j.last_error,
            created_at: j.created_at,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueOverview {
    pub counts: QueueCounts,
    pub jobs: Vec<JobView>,
    pub trials: Vec<ManualTrial>,
    pub quota: QuotaView,
    pub runner: RunnerStatus,
    /// Calls to BRAIN in the last hour, per endpoint (errors, rate limits, latency).
    pub api: Vec<pw_store::oplog::EndpointStats>,
    /// Requests with BRAIN now, against the limits you set.
    pub concurrency: pw_store::queue::Concurrency,
    /// Every simulation waiting or with BRAIN now, whatever started it.
    pub active: Vec<ManualTrial>,
    pub processes: Vec<pw_store::race::SimulationProcess>,
    /// Simulations by where they came from (the Queue's tabs).
    pub sources: Vec<pw_store::race::SourceCount>,
    /// New simulations wait until then (ms) after running ones were stopped.
    pub sends_held_until: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResult {
    pub outcome: SubmitOutcome,
    pub review: Review,
}

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

pub(crate) fn race_err(e: race::RaceError) -> CommandError {
    match e {
        race::RaceError::Session(s) => CommandError::from(s),
        race::RaceError::Store(s) => CommandError::from(s),
        race::RaceError::Invalid(m) => invalid(m),
    }
}

impl Core {
    pub(crate) fn consultant(&self) -> bool {
        match self.session().state() {
            SessionState::Active(a) => a.permissions.iter().any(|p| p.eq_ignore_ascii_case("CONSULTANT")),
            _ => false,
        }
    }

    /// The queue runner: while signed in, sends queued simulations and polls running ones.
    pub async fn run_queue(self: Arc<Self>) {
        let hub = self.race_hub();
        while !hub.stop.load(Ordering::Relaxed) {
            let state = self.session().state();
            if !matches!(state, SessionState::Active(_)) {
                // Not active, but the queue only waits on the user when the session truly needs them.
                // One that renews itself (an expired token, BRAIN briefly unreachable) is reconnecting
                // — the keep-alive is already on it — so say so and keep checking, rather than flash a
                // sign-in lock over work that will resume on its own.
                hub.set_status(
                    false,
                    if state.renewing_itself() {
                        "reconnecting to BRAIN…"
                    } else {
                        "waiting for sign-in"
                    },
                );
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            let Ok((_, store)) = self.gate().await else {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            };
            let counts = store.queue_counts().unwrap_or_default();
            if counts.queued + counts.sent + counts.sending == 0 {
                if hub.status().running {
                    hub.set_status(false, "idle");
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            hub.set_status(
                true,
                format!(
                    "{} queued · {} running",
                    counts.queued,
                    counts.sent + counts.sending
                ),
            );
            match driver::step(self.session(), &store, self.governor()).await {
                Ok(report) => {
                    self.announce(&store, &report);
                    if let Some(held) = report.held {
                        hub.set_status(false, format!("held: {held}"));
                    }
                }
                // A BRAIN cause pauses the queue and is shown as such; a local issue at this end
                // never stops it — the step is logged and tried again on the next tick, so the runner
                // stays marked running rather than flashing a lock the user cannot act on.
                Err(e) if e.from_brain() => hub.set_status(false, format!("paused by BRAIN: {e}")),
                Err(e) => {
                    tracing::warn!("queue step hit a local issue; retrying next tick: {e}");
                    hub.set_status(
                        true,
                        format!("{} queued · retrying after a local hiccup", counts.queued),
                    );
                }
            }
            self.warn_quota();
            self.flush_calls().await;
            tokio::time::sleep(driver::next_wait(&store).min(Duration::from_secs(3))).await;
        }
    }

    /// A notice per finished batch, only when an alpha in it beat the absolute Sharpe you chose
    /// (1.58 unless changed), from your own simulations and campaigns alike; failures of your
    /// own simulations are told once per batch.
    fn announce(&self, store: &pw_store::Store, report: &driver::StepReport) {
        let floor = store
            .notice_sharpe()
            .unwrap_or(pw_store::queue::NOTICE_SHARPE_DEFAULT);
        for b in &report.batches {
            let first = b
                .finished
                .first()
                .map(|(t, _)| t.clone())
                .or_else(|| report.failed.first().map(|(t, _)| t.clone()));
            let (source, campaign) = first
                .as_deref()
                .and_then(|t| store.trial_source(t).ok())
                .unwrap_or_else(|| ("workbench".into(), None));
            let from = match (&campaign, source.as_str()) {
                (Some(name), _) => format!("campaign “{name}”"),
                (None, "invent") => "Invent".into(),
                (None, "templates") => "the Template Studio".into(),
                (None, "superalpha") => "the SuperAlpha bench".into(),
                (None, "checks") => "checks".into(),
                _ => "the Workbench".into(),
            };
            if let Some((alpha, sharpe, fitness)) = b.best_trusted(store)
                && sharpe.abs() >= floor
            {
                let flip = if sharpe < 0.0 {
                    " It is negative: with its sign flipped it would be positive."
                } else {
                    ""
                };
                self.notify_alpha(
                    "batch",
                    format!("Potential alpha · Sharpe {sharpe:.2} · Fitness {fitness:.2}"),
                    format!("{alpha} from {from}.{flip} Open Alphas to review it."),
                    &alpha,
                );
            }
        }
        // Only a potential alpha is announced — never merely that a batch or its failures finished.
        // Failed simulations are in the Queue for whoever wants them, without a notification.
    }

    /// Once a day, when the quota falls under its reserve (or a tenth of the limit).
    fn warn_quota(&self) {
        let q = self.governor().quota();
        let (Some(remaining), Some(limit)) = (q.remaining, q.limit) else {
            return;
        };
        let floor = q.reserve_floor.unwrap_or(limit / 10).max(1);
        if remaining > floor {
            return;
        }
        let today = now_ms() / 86_400_000;
        let Ok(mut warned) = self.race_hub().quota_warned.lock() else {
            return;
        };
        if *warned == Some(today) {
            return;
        }
        *warned = Some(today);
        self.notify(
            "quota",
            "Simulation quota is low",
            format!("{remaining} of {limit} simulations left today; automated work now waits."),
        );
    }

    /// Settings for each expression by a plan: the same, the Setup Sheet's for its data, or
    /// spread across chosen settings in turn.
    pub async fn settings_allocate(
        &self,
        base: pw_brain::Settings,
        expressions: Vec<String>,
        plan: pw_auto::allocate::SettingsPlan,
    ) -> CmdResult<Vec<pw_brain::Settings>> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        Ok(pw_auto::allocate::allocate(
            &store,
            cat,
            &base,
            &expressions,
            &plan,
        ))
    }

    pub async fn sim_preflight(&self, request: ManualRequest) -> CmdResult<Preflight> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            race::preflight(&store, cat, &request).map_err(race_err)
        })
        .await
        .map_err(|e| invalid(e.to_string()))?
    }

    /// A Python alpha checked against BRAIN's documented rules, line by line, in its scope.
    pub async fn py_check(
        &self,
        source: String,
        settings: pw_brain::Settings,
    ) -> CmdResult<pw_pyalpha::PyReport> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let scoped = pw_auto::catalog::ScopedCatalog::new(&store, cat, &settings)?;
        Ok(pw_pyalpha::check(&source, &scoped))
    }

    /// A Fast Expression written as a Python alpha: by the rules, or by the AI Engineer when they
    /// cannot (or `ai` asks for it), checked against BRAIN's Python rules in the scope.
    pub async fn py_translate(
        &self,
        expression: String,
        settings: pw_brain::Settings,
        ai: bool,
    ) -> CmdResult<pw_auto::pylane::PyTranslation> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let (crew, _) = pw_auto::connect_crew(store.clone(), &self.keys()).await;
        let out =
            pw_auto::pylane::translate_for_bench(&store, crew.as_ref(), cat, &expression, &settings, ai)
                .await;
        self.flush_calls().await;
        Ok(out)
    }

    /// Promising alphas to lower the correlation of: your unsubmitted regular alphas, best first.
    pub async fn decorrelate_candidates(&self, limit: u32) -> CmdResult<Vec<pw_auto::decorrelate::Original>> {
        let (_, store) = self.gate().await?;
        Ok(pw_auto::decorrelate::candidates(&store, limit)?)
    }

    /// An alpha and its variants (other distributions of the same idea), checked in its scope.
    /// An alpha not stored here is fetched from BRAIN by its id first; `refresh` fetches it again
    /// (its latest code, settings and status) even when it is.
    pub async fn decorrelate_plan(
        &self,
        alpha_id: String,
        refresh: bool,
        goal: pw_auto::decorrelate::Goal,
        field: Option<String>,
    ) -> CmdResult<pw_auto::decorrelate::Plan> {
        let (_, store) = self.gate().await?;
        let id = alpha_id.trim();
        let local = store.alpha(id).is_ok();
        if refresh || !local {
            match pw_auto::decorrelate::fetch_from_brain(self.session(), &store, id).await {
                Ok(()) => self.flush_calls().await,
                // Kept as it was when BRAIN cannot give it now.
                Err(_) if local => {}
                Err(e) => {
                    return Err(invalid(format!(
                        "{e} (it is not among the alphas stored here either)"
                    )));
                }
            }
        }
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::decorrelate::plan_for(&store, cat, alpha_id.trim(), goal, field.as_deref())
        })
        .await
        .map_err(|err| invalid(err.to_string()))?
        .map_err(CommandError::from)
    }

    /// The alpha's genetic offspring: its operators replaced as `spec` asks, each checked in its
    /// scope, reading only its own data.
    pub async fn decorrelate_genetic(
        &self,
        alpha_id: String,
        goal: pw_auto::decorrelate::Goal,
        spec: pw_auto::genetic::GeneticSpec,
    ) -> CmdResult<Vec<pw_auto::decorrelate::Variant>> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::decorrelate::genetic_for(&store, cat, alpha_id.trim(), goal, &spec)
        })
        .await
        .map_err(|err| invalid(err.to_string()))?
        .map_err(CommandError::from)
    }

    /// Field substitutions from the Workbench field picker, checked in the original scope.
    pub async fn decorrelate_field_swaps(
        &self,
        alpha_id: String,
        fields: Vec<String>,
    ) -> CmdResult<Vec<pw_auto::decorrelate::Variant>> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::decorrelate::field_swaps_for(&store, cat, alpha_id.trim(), &fields)
        })
        .await
        .map_err(|err| invalid(err.to_string()))?
        .map_err(CommandError::from)
    }

    /// The simulated variants compared with the original and your live alphas; with `fetch`, a
    /// daily-PnL fetch is queued for the ones that lack it (the comparison fills in when it ends).
    pub async fn decorrelate_compare(
        &self,
        alpha_id: String,
        fetch: bool,
        goal: pw_auto::decorrelate::Goal,
    ) -> CmdResult<(pw_auto::decorrelate::Comparison, Option<String>)> {
        let (_, store) = self.gate().await?;
        let c = pw_auto::decorrelate::compare_for(&store, alpha_id.trim(), goal)?;
        let job = if fetch && !c.missing_pnl.is_empty() {
            Some(
                self.sync_queue(pw_sync::jobs::SyncJob::Pnl(pw_sync::pnl::PnlSyncOptions {
                    alpha_ids: c.missing_pnl.clone(),
                    ..Default::default()
                }))
                .await?,
            )
        } else {
            None
        };
        Ok((c, job))
    }

    /// BRAIN's checks run on every variant that passes the other bars and has not been checked,
    /// then the comparison again, with what each failed.
    pub async fn decorrelate_checks(
        &self,
        alpha_id: String,
        goal: pw_auto::decorrelate::Goal,
    ) -> CmdResult<(pw_auto::decorrelate::Comparison, usize)> {
        let (_, store) = self.gate().await?;
        let id = alpha_id.trim();
        let n = pw_auto::decorrelate::check_passing(self.session(), &store, id, goal)
            .await
            .map_err(invalid);
        self.flush_calls().await;
        let n = n?;
        Ok((pw_auto::decorrelate::compare_for(&store, id, goal)?, n))
    }

    /// Small samples of Python alphas drafted from the matrix fields chosen (by the rules, and by
    /// the AI Engineer when `ai` asks), each checked against BRAIN's Python rules in the scope.
    #[allow(clippy::too_many_arguments)]
    pub async fn py_generate(
        &self,
        fields: Vec<String>,
        settings: pw_brain::Settings,
        count: usize,
        seed: u64,
        ai: bool,
    ) -> CmdResult<pw_auto::pylane::PyGeneration> {
        let (cap, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let crew: Arc<dyn pw_auto::Crew> = if ai {
            self.research_crew(cap.user_id(), &store).await.0
        } else {
            Arc::new(pw_auto::RuleCrew)
        };
        let out = pw_auto::pylane::generate_for_bench(
            &store,
            crew.as_ref(),
            cat,
            &fields,
            &settings,
            count,
            seed,
            ai,
        )
        .await;
        if ai {
            if let Some(error) = &out.ai_error {
                self.notify("ai", "Python alpha research", error);
            } else if out.drafts.iter().any(|draft| draft.by != "rules") {
                self.notify("ai", "Python alpha drafts ready", format!("{} drafts are ready in Workbench → Python alpha.", out.drafts.len()));
            }
        }
        self.flush_calls().await;
        Ok(out)
    }

    /// A research batch of Python alphas (directions, your ideas, a grid, or the next round from
    /// results), compiled with the operator kit and checked, ready to simulate. Built off the async
    /// threads: a large batch checks every alpha against what was simulated before.
    pub async fn py_batch(
        &self,
        req: pw_auto::pylane::PyBatchRequest,
    ) -> CmdResult<pw_auto::pylane::PyBatch> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::pylane::batch(&store, cat, &req)
        })
        .await
        .map_err(|e| CommandError::new("internal", e.to_string()))?
        .map_err(|e| CommandError::new("invalid", e))
    }

    /// Runs a Python alpha on synthetic data with your own Python and NumPy (nothing is sent).
    pub async fn py_harness(
        &self,
        source: String,
        options: pw_pyalpha::harness::HarnessOptions,
    ) -> CmdResult<pw_pyalpha::harness::HarnessReport> {
        let _ = self.gate().await?;
        let fields = pw_pyalpha::check(&source, &pw_fx::NoCatalog).fields;
        // Pitwall's own environment (with NumPy) when it was set up and no Python was asked for.
        let mut options = options;
        let own = pw_pyalpha::harness::own_python(self.home());
        if options.python.trim().is_empty() && std::env::var_os("PITWALL_PYTHON").is_none() && own.exists() {
            options.python = own.display().to_string();
        }
        tokio::task::spawn_blocking(move || pw_pyalpha::harness::run(&source, &fields, &options))
            .await
            .map_err(|e| invalid(e.to_string()))
    }

    /// Makes Pitwall's own Python environment with NumPy in its data folder (from the system's
    /// Python; NumPy comes from PyPI). The harness uses it from then on.
    pub async fn py_setup(&self) -> CmdResult<pw_pyalpha::harness::PythonSetup> {
        let home = self.home().to_path_buf();
        tokio::task::spawn_blocking(move || pw_pyalpha::harness::setup(&home))
            .await
            .map_err(|e| invalid(e.to_string()))?
            .map_err(invalid)
    }

    pub async fn sim_queue(
        &self,
        requests: Vec<ManualRequest>,
        allow_repeat: bool,
    ) -> CmdResult<Vec<Queued>> {
        if requests.is_empty() || requests.len() > race::MAX_QUEUED_AT_ONCE {
            return Err(invalid(format!(
                "queue between 1 and {} simulations at a time",
                race::MAX_QUEUED_AT_ONCE
            )));
        }
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            race::queue_manual(&store, cat, &requests, allow_repeat).map_err(race_err)
        })
        .await
        .map_err(|e| invalid(e.to_string()))?
    }

    pub async fn queue_overview(&self, compact: bool) -> CmdResult<QueueOverview> {
        let (_, store) = self.gate().await?;
        let quota = self.governor().quota();
        let mut concurrency = store.concurrency()?;
        concurrency.brain_paused_secs = quota.paused_secs;
        Ok(QueueOverview {
            counts: store.queue_counts()?,
            jobs: store.jobs(&[], 60)?.into_iter().map(JobView::from).collect(),
            trials: if compact { Vec::new() } else { store.manual_trials(100)? },
            quota,
            runner: self.race_hub().status(),
            api: store.api_stats_since(pw_store::now_ms() - 3_600_000)?,
            concurrency,
            active: if compact { Vec::new() } else { store.queue_trials(None, true, 300)? },
            processes: store.simulation_processes()?,
            sources: store.queue_sources()?,
            sends_held_until: store.sends_held_until()?,
        })
    }

    /// Stops simulations BRAIN is running (the jobs named, or every running one): cancelled on
    /// BRAIN where it allows it, no longer followed either way, and new sends wait two minutes.
    pub async fn queue_stop_running(&self, job_ids: Vec<String>) -> CmdResult<race::StopReport> {
        let (_, store) = self.gate().await?;
        let r = race::stop_running(self.session(), &store, &job_ids)
            .await
            .map_err(race_err)?;
        self.flush_calls().await;
        Ok(r)
    }

    /// Sends again at once instead of waiting for the hold after stopping.
    pub async fn queue_release_sends(&self) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.release_sends()?)
    }

    /// The recent simulations from one source (`workbench`, `invent`, `templates`, `superalpha`,
    /// `campaign`, `checks`, `import`), newest first.
    pub async fn queue_trials(&self, source: Option<String>, limit: u32) -> CmdResult<Vec<ManualTrial>> {
        let (_, store) = self.gate().await?;
        Ok(store.queue_trials(source.as_deref(), false, limit.clamp(1, 1000))?)
    }

    /// Clears from the Queue's view every finished result that showed no potential — of one source,
    /// or of all when none is given. The trial ledger is untouched (append-only): results with
    /// potential and live alphas are kept. Returns how many were cleared.
    pub async fn queue_dismiss_no_potential(&self, source: Option<String>) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        Ok(store.dismiss_no_potential(source.as_deref())?)
    }

    /// How many finished no-potential results a cleanup would clear for a source (or all).
    pub async fn queue_no_potential_count(&self, source: Option<String>) -> CmdResult<u32> {
        let (_, store) = self.gate().await?;
        Ok(store.no_potential_count(source.as_deref())?)
    }

    /// Brings back every result a cleanup cleared from the Queue's view. Returns how many.
    pub async fn queue_restore_dismissed(&self) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        Ok(store.restore_dismissed()?)
    }

    /// The concurrency settings every way of simulating uses, and what is with BRAIN now.
    pub async fn concurrency_get(&self) -> CmdResult<pw_store::queue::Concurrency> {
        let (_, store) = self.gate().await?;
        let mut c = store.concurrency()?;
        c.brain_paused_secs = self.governor().quota().paused_secs;
        Ok(c)
    }

    /// Sets every concurrency setting (within BRAIN's limits).
    pub async fn concurrency_set(
        &self,
        settings: pw_store::queue::ConcurrencySettings,
    ) -> CmdResult<pw_store::queue::Concurrency> {
        let (_, store) = self.gate().await?;
        Ok(store.set_concurrency(&settings)?)
    }

    /// How many requests may be with BRAIN at once (1 to 8; SuperAlphas at most 3).
    pub async fn queue_set_concurrency(&self, limit: u32) -> CmdResult<pw_store::queue::Concurrency> {
        let (_, store) = self.gate().await?;
        store.set_concurrency_limit(limit)?;
        Ok(store.concurrency()?)
    }

    /// Gives failed jobs (all, or the ones named) another go: results BRAIN already has are read
    /// again at no cost, and requests BRAIN refused are sent again with their settings fitted.
    pub async fn queue_retry(&self, job_ids: Vec<String>) -> CmdResult<pw_store::queue::RetryReport> {
        let (_, store) = self.gate().await?;
        Ok(store.retry_failed_jobs(&job_ids)?)
    }

    /// Cancels a job (or one simulation's job) before it reaches BRAIN; with `abandon`, also stops
    /// following one BRAIN is already running (it was charged; its result is not collected).
    pub async fn queue_cancel(
        &self,
        job_id: Option<String>,
        trial_id: Option<String>,
        abandon: bool,
    ) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        match (job_id, trial_id) {
            (Some(j), _) if abandon => Ok(store.abandon_job(&j)?),
            (Some(j), _) => Ok(store.cancel_job(&j)?),
            (None, Some(t)) => Ok(store.cancel_manual_trial(&t)?),
            _ => Err(invalid("name a job or a simulation")),
        }
    }

    /// Cancels many simulations not yet sent at once: the listed ones, or every one from a source,
    /// or every one except the campaigns'. Returns how many.
    pub async fn queue_cancel_many(
        &self,
        source: Option<String>,
        trial_ids: Vec<String>,
    ) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        Ok(store.cancel_queued(source.as_deref(), &trial_ids)?)
    }

    pub async fn submission_review(&self, alpha_id: &str) -> CmdResult<Review> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        race::review(&store, cat, alpha_id, self.consultant()).map_err(race_err)
    }

    pub async fn queue_pause_process(&self, experiment_id: &str, paused: bool) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.pause_simulation_process(experiment_id, paused)?)
    }

    pub async fn queue_stop_process(&self, experiment_id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        store.stop_simulation_process(experiment_id)?;
        let running = store.simulation_process_running_jobs(experiment_id)?;
        drop(store);
        if !running.is_empty() {
            self.queue_stop_running(running).await?;
        }
        Ok(())
    }

    pub async fn queue_dismiss_process(&self, id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.dismiss_simulation_process(id)?)
    }

    pub async fn queue_cancel_process_waiting(&self, experiment_id: &str) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        Ok(store.cancel_simulation_process_waiting(experiment_id)?)
    }

    /// Accepts one checklist item as it is, with a reason kept for good, and returns the review.
    pub async fn submission_waive(&self, alpha_id: &str, item: &str, reason: &str) -> CmdResult<Review> {
        {
            let (_, store) = self.gate().await?;
            race::waive(&store, alpha_id, item, reason).map_err(race_err)?;
        }
        self.submission_review(alpha_id).await
    }

    /// Every robustness instrument for an alpha, with its cost and what it found so far.
    pub async fn robustness(&self, alpha_id: &str) -> CmdResult<Robustness> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        robust::robustness(&store, cat, alpha_id).map_err(race_err)
    }

    /// Queues the chosen instruments' variants that have no result yet.
    pub async fn robustness_run(
        &self,
        alpha_id: &str,
        instruments: Vec<Instrument>,
    ) -> CmdResult<Robustness> {
        {
            let (_, store) = self.gate().await?;
            let catalog = self.compiler_catalog(&store).await?;
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            robust::queue_robustness(&store, cat, alpha_id, &instruments).map_err(race_err)?;
        }
        self.robustness(alpha_id).await
    }

    /// When BRAIN's submission check last answered for this alpha (None: the checks shown come from
    /// its simulation result, not a submission check).
    pub async fn submission_checked_at(&self, alpha_id: &str) -> CmdResult<Option<i64>> {
        let (_, store) = self.gate().await?;
        Ok(store.review_record(alpha_id)?.checks_at)
    }

    /// Fetches one step of the review from BRAIN, then returns the whole review.
    pub async fn submission_fetch(&self, alpha_id: &str, step: &str) -> CmdResult<Review> {
        let step = ReviewStep::parse(step).ok_or_else(|| invalid("step is checks, self, prod or merged"))?;
        let (_, store) = self.gate().await?;
        self.governor().pace().await;
        let fetched = race::fetch_step_with_wait(self.session(), &store, alpha_id, step, std::time::Duration::from_secs(4)).await;
        self.flush_calls().await;
        let ready = fetched.map_err(|e| match e {
            race::RaceError::Session(pw_session::SessionError::Brain(pw_brain::BrainError::RateLimited { .. })) =>
                CommandError::new("rateLimited", e.to_string()),
            _ => race_err(e),
        })?;
        if !ready {
            return Err(CommandError::new(
                "pending",
                "BRAIN is still computing this. Available checks have been saved. Refresh shortly.",
            ));
        }
        drop(store);
        self.submission_review(alpha_id).await
    }

    async fn aqp_allocated(&self, store: &pw_store::Store, event_id: &str) -> CmdResult<usize> {
        let key = format!("aqp.month.{event_id}");
        let mut ids: std::collections::BTreeSet<String> = store
            .meta(&key)?
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_default();
        for hidden in [false, true] {
            self.governor().pace().await;
            let page = self
                .session()
                .run(|client| {
                    let tag = event_id.to_string();
                    async move { client.alphas_with_tag(&tag, hidden).await }
                })
                .await;
            self.flush_calls().await;
            let page = page.map_err(CommandError::from)?;
            if page
                .results
                .iter()
                .any(|alpha| !alpha.tags.iter().any(|tag| tag == event_id))
            {
                return Err(invalid("BRAIN returned Alphas outside the requested AQP tag"));
            }
            ids.extend(page.results.into_iter().map(|alpha| alpha.id));
        }
        for id in &ids {
            store.set_meta(&format!("aqp.alpha.{id}"), event_id)?;
        }
        let history = serde_json::to_string(&ids).map_err(|err| invalid(err.to_string()))?;
        store.set_meta(&key, &history)?;
        Ok(ids.len())
    }

    async fn aqp_check_event(&self, event_id: &str) -> CmdResult<()> {
        if !pw_auto::aqp::is_aqp_tag(event_id) {
            return Err(invalid("Choose a monthly Alpha Quality Project event"));
        }
        self.governor().pace().await;
        let event = self
            .session()
            .run(|client| {
                let id = event_id.to_string();
                async move { client.competition(&id).await }
            })
            .await;
        self.flush_calls().await;
        let event = event.map_err(CommandError::from)?;
        if event.id != event_id || !event.accepts_alpha(chrono::Utc::now()) {
            return Err(invalid(
                "BRAIN does not show this AQP event as open for your account",
            ));
        }
        Ok(())
    }

    pub async fn aqp_plan(&self, event_id: String) -> CmdResult<pw_auto::aqp::Plan> {
        let (_, store) = self.gate().await?;
        self.aqp_check_event(&event_id).await?;
        let allocated = self.aqp_allocated(&store, &event_id).await?;
        tokio::task::spawn_blocking(move || pw_auto::aqp::plan(&store, &event_id, allocated))
            .await
            .map_err(|err| CommandError::new("internal", err.to_string()))?
            .map_err(CommandError::from)
    }

    /// Tag one existing Alpha from the reviewed monthly plan. Re-read its state before writing.
    pub async fn aqp_allocate(&self, event_id: String, alpha_id: String, confirm: bool) -> CmdResult<()> {
        if !confirm {
            return Err(invalid("Confirm this monthly AQP allocation"));
        }
        let _guard = self
            .race_hub()
            .aqp_allocation
            .try_lock()
            .map_err(|_| CommandError::new("pending", "Another AQP allocation is processing"))?;
        let (_, store) = self.gate().await?;
        self.aqp_check_event(&event_id).await?;
        if self.aqp_allocated(&store, &event_id).await? >= pw_auto::aqp::MONTHLY_TARGET {
            return Err(invalid("This month's three AQP places are already filled"));
        }
        self.governor().pace().await;
        let latest = self
            .session()
            .run(|client| {
                let id = alpha_id.clone();
                async move { client.get_alpha(&id).await }
            })
            .await;
        self.flush_calls().await;
        let pw_brain::Fetch::Ready(mut alpha) = latest.map_err(CommandError::from)? else {
            return Err(CommandError::new(
                "pending",
                "BRAIN is still preparing this Alpha",
            ));
        };
        if alpha.status.as_deref() != Some("ACTIVE")
            || alpha.kind != Some(pw_brain::SimulationKind::Regular)
            || !alpha
                .settings
                .as_ref()
                .is_some_and(|settings| settings.region.eq_ignore_ascii_case("USA"))
            || alpha.tags.iter().any(|tag| pw_auto::aqp::is_aqp_tag(tag))
            || pw_auto::aqp::allocated_before(&store, &alpha_id)?
        {
            return Err(invalid(
                "This Alpha is outside the AQP candidate pool or already has an AQP allocation",
            ));
        }
        alpha.tags.push(event_id.clone());
        self.governor().pace().await;
        let result = self
            .session()
            .run(|client| {
                let id = alpha_id.clone();
                let body = serde_json::json!({"tags": alpha.tags});
                async move { client.set_properties(&id, &body).await }
            })
            .await;
        self.flush_calls().await;
        result.map_err(CommandError::from)?;
        store.set_meta(&format!("aqp.alpha.{alpha_id}"), &event_id)?;
        let history_key = format!("aqp.month.{event_id}");
        let mut history: std::collections::BTreeSet<String> = store
            .meta(&history_key)?
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_default();
        history.insert(alpha_id);
        store.set_meta(
            &history_key,
            &serde_json::to_string(&history).map_err(|err| invalid(err.to_string()))?,
        )?;
        let hashes = pw_sync::code_hashes(&alpha);
        store.upsert_alpha(&alpha, hashes.as_ref())?;
        Ok(())
    }

    pub async fn active_competitions(&self) -> CmdResult<Vec<pw_brain::Competition>> {
        self.gate().await?;
        let now = chrono::Utc::now();
        let mut events = Vec::new();
        let mut offset = 0;
        loop {
            self.governor().pace().await;
            let result = self
                .session()
                .run(|client| async move { client.competitions(now, offset).await })
                .await;
            self.flush_calls().await;
            let page = result.map_err(CommandError::from)?;
            if page.results.is_empty() {
                break;
            }
            offset = offset.saturating_add(page.results.len() as u32);
            events.extend(page.results.into_iter().filter(|event| event.active_at(now)));
            if u64::from(offset) >= page.count {
                break;
            }
        }
        events.sort_by(|a, b| a.end_date.cmp(&b.end_date).then_with(|| a.id.cmp(&b.id)));
        Ok(events)
    }

    /// Validate membership and fit before using the ordinary BRAIN Alpha submission route.
    pub async fn competition_submit(
        &self,
        competition_id: &str,
        alpha_id: &str,
        confirm: bool,
    ) -> CmdResult<SubmitResult> {
        if !confirm {
            return Err(invalid("submitting needs your explicit confirmation"));
        }
        if pw_auto::aqp::is_aqp_tag(competition_id) {
            return Err(invalid(
                "Use the monthly AQP allocation to tag an existing active Alpha",
            ));
        }
        self.gate().await?;
        self.governor().pace().await;
        let event = self
            .session()
            .run(|client| {
                let id = competition_id.to_string();
                async move { client.competition(&id).await }
            })
            .await;
        self.flush_calls().await;
        let event = event.map_err(CommandError::from)?;
        if event.id != competition_id || !event.accepts_alpha(chrono::Utc::now()) {
            return Err(invalid(
                "BRAIN does not show this event as open to individual Alpha submissions for your account",
            ));
        }
        self.governor().pace().await;
        let alpha = self
            .session()
            .run(|client| {
                let id = alpha_id.to_string();
                async move { client.get_alpha(&id).await }
            })
            .await;
        self.flush_calls().await;
        let pw_brain::Fetch::Ready(alpha) = alpha.map_err(CommandError::from)? else {
            return Err(CommandError::new(
                "pending",
                "BRAIN is still checking this Alpha's competition eligibility",
            ));
        };
        let checks = alpha
            .in_sample
            .as_ref()
            .map_or(&[][..], |stats| stats.checks.as_slice());
        if !event.matches_alpha(checks) {
            return Err(invalid(format!(
                "BRAIN did not report a passing competition match for {}",
                event.name
            )));
        }
        if !event.active_at(chrono::Utc::now()) {
            return Err(invalid("The competition has closed"));
        }
        self.submission_submit(alpha_id, confirm).await
    }

    /// Submits after your click, only when the review is complete and clean.
    pub async fn submission_submit(&self, alpha_id: &str, confirm: bool) -> CmdResult<SubmitResult> {
        if !confirm {
            return Err(invalid("submitting needs your explicit confirmation"));
        }
        let _submission = self
            .race_hub()
            .submission
            .try_lock()
            .map_err(|_| CommandError::new("pending", "Another Alpha submission is still processing"))?;
        let (_, store) = self.gate().await?;
        let consultant = self.consultant();
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let outcome = race::submit(self.session(), &store, cat, alpha_id, consultant)
            .await
            .map_err(race_err)?;
        self.flush_calls().await;
        if outcome == SubmitOutcome::Submitted {
            self.notify(
                "submitted",
                "Alpha submitted",
                format!("{alpha_id} is now with BRAIN."),
            );
        }
        Ok(SubmitResult {
            outcome,
            review: race::review(&store, cat, alpha_id, consultant).map_err(race_err)?,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use pw_brain::Settings;
    use pw_mock_brain::{MockBrain, MockConfig};
    use pw_session::SessionConfig;
    use pw_session::secrets::MemoryStore;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn simulate_from_the_workbench_watch_the_queue_and_submit() {
        let mock = MockBrain::start(MockConfig {
            email: "r@example.com".into(),
            password: "pw".into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = Arc::new(
            Core::new(
                home.path().to_path_buf(),
                &mock.base_url(),
                Arc::new(MemoryStore::default()),
                SessionConfig::default(),
            )
            .unwrap(),
        );
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        core.set_notifier(Arc::new(move |n: &crate::core::Notice| {
            log.lock().unwrap().push(n.kind)
        }));
        assert_eq!(core.queue_overview(false).await.unwrap_err().kind, "locked");
        core.session().restore().await;
        core.sign_in("r@example.com", "pw", true).await.unwrap();

        let request = |w: u32| ManualRequest {
            expression: format!("rank(ts_mean(returns, {w}))"),
            settings: Settings::usa_default(),
            label: None,
            hypothesis_id: None,
            kind: Default::default(),
            selection: None,
            combo: None,
        };
        let pf = core.sim_preflight(request(5)).await.unwrap();
        assert_eq!(pf.cost, 1);
        // Batches of seven, every batch announced (any Sharpe above zero).
        let c = core.concurrency_get().await.unwrap();
        core.concurrency_set(pw_store::queue::ConcurrencySettings {
            limit: c.limit,
            super_limit: c.super_limit,
            agnostic_limit: c.agnostic_limit,
            lanes: c.lanes,
            agents_tune: c.agents_tune,
            batch_size: Some(7),
            notice_sharpe: Some(0.0),
        })
        .await
        .unwrap();
        let queued = core
            .sim_queue((1..=20).map(|i| request(i * 3)).collect(), false)
            .await
            .unwrap();
        assert!(queued.iter().all(|q| q.job_id.is_some()));
        assert!(core.sim_queue(vec![], false).await.is_err());

        let runner = tokio::spawn(core.clone().run_queue());
        let mut trials = Vec::new();
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let o = core.queue_overview(false).await.unwrap();
            if o.trials.len() == 20 && o.trials.iter().all(|t| t.state == "done") {
                trials = o.trials;
                break;
            }
        }
        // The step that settled the last batches announces them once it returns.
        let batch_notices = || seen.lock().unwrap().iter().filter(|k| **k == "batch").count();
        for _ in 0..100 {
            if batch_notices() >= 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        core.race_hub().shutdown();
        runner.abort();
        assert_eq!(trials.len(), 20, "the runner finished every simulation");
        let batches = batch_notices();
        assert_eq!(batches, 3, "one notice per finished batch of 7, 7 and 6");

        // The review: nothing submits before it is complete and confirmed.
        let mut submitted = false;
        for t in &trials {
            let a = t.alpha_id.clone().unwrap();
            assert_eq!(
                core.submission_submit(&a, true).await.unwrap_err().kind,
                "invalid"
            );
            core.submission_fetch(&a, "checks").await.unwrap();
            core.submission_fetch(&a, "self").await.unwrap();
            core.submission_fetch(&a, "merged").await.unwrap();
            // The mock account is a consultant: production correlation is required as well.
            let mut r = core.submission_fetch(&a, "prod").await.unwrap();
            // BRAIN's items, and the drawdown below the returns (never waived).
            let brain_ok = r
                .checklist
                .iter()
                .filter(|c| (c.step.is_some() || c.key == "drawdown") && c.required)
                .all(|c| c.state == "pass" || c.state == "warn");
            if !brain_ok {
                continue;
            }
            // Pitwall's research items (hypothesis, robustness, description) are still open here;
            // each is accepted with a written reason.
            assert!(!r.ready);
            let open: Vec<String> = r
                .checklist
                .iter()
                .filter(|c| c.required && (c.state == "fail" || c.state == "pending"))
                .map(|c| c.key.clone())
                .collect();
            for k in open {
                r = core
                    .submission_waive(&a, &k, "test: accepted as it is")
                    .await
                    .unwrap();
            }
            let rb = core.robustness(&a).await.unwrap();
            assert!(rb.cost > 0, "nothing run yet");
            if r.ready {
                assert_eq!(
                    core.submission_submit(&a, false).await.unwrap_err().kind,
                    "invalid"
                );
                let s = core.submission_submit(&a, true).await.unwrap();
                assert_eq!(s.outcome, SubmitOutcome::Submitted);
                submitted = true;
                break;
            }
        }
        assert!(submitted, "one of twenty mock alphas passes");
        assert!(seen.lock().unwrap().contains(&"submitted"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn decorrelate_an_alpha_simulate_its_variants_and_compare_them() {
        let mock = MockBrain::start(MockConfig {
            email: "r@example.com".into(),
            password: "pw".into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = Arc::new(
            Core::new(
                home.path().to_path_buf(),
                &mock.base_url(),
                Arc::new(MemoryStore::default()),
                SessionConfig::default(),
            )
            .unwrap(),
        );
        core.session().restore().await;
        core.sign_in("r@example.com", "pw", true).await.unwrap();
        let req = |expression: &str, label: Option<String>| ManualRequest {
            expression: expression.into(),
            settings: Settings::usa_default(),
            label,
            hypothesis_id: None,
            kind: Default::default(),
            selection: None,
            combo: None,
        };
        let runner = tokio::spawn(core.clone().run_queue());
        let wait_done = |n: usize| {
            let core = core.clone();
            async move {
                for _ in 0..300 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let o = core.queue_overview(false).await.unwrap();
                    if o.trials.len() >= n && o.trials.iter().all(|t| t.state == "done") {
                        return o.trials;
                    }
                }
                panic!("the queue did not finish");
            }
        };
        core.sim_queue(vec![req("rank(ts_mean(returns, 21))", None)], false)
            .await
            .unwrap();
        let original = wait_done(1).await[0].alpha_id.clone().unwrap();

        // Variants come from the account's operators: fetch them first.
        {
            let (_, store) = core.gate().await.unwrap();
            let mut requests = 0;
            pw_sync::catalog::sync_operators(core.session(), &store, None, &mut requests)
                .await
                .unwrap();
            core.forget_catalog().await;
        }
        let plan = core
            .decorrelate_plan(original.clone(), false, Default::default(), None)
            .await
            .unwrap();
        assert!(plan.original.expression.contains("ts_mean(returns, 21)"));
        assert!(plan.variants.len() >= 8, "{:?}", plan.variants);
        let field_swaps = core
            .decorrelate_field_swaps(original.clone(), vec!["close".into(), "returns".into()])
            .await
            .unwrap();
        assert_eq!(field_swaps.len(), 1);
        assert_eq!(field_swaps[0].method, "field");
        assert!(field_swaps[0].expression.contains("ts_mean(close, 21)"));
        let label = pw_auto::decorrelate::label_for(&original);
        let chosen: Vec<ManualRequest> = plan
            .variants
            .iter()
            .filter(|v| v.kind == "history" || v.kind == "smooth")
            .take(3)
            .chain(field_swaps.iter())
            .map(|v| req(&v.expression, Some(label.clone())))
            .collect();
        assert_eq!(chosen.len(), 4);
        core.sim_queue(chosen, false).await.unwrap();
        wait_done(5).await;
        core.race_hub().shutdown();
        runner.abort();

        // Before their daily PnL is in, it says so and can fetch it.
        let (before, job) = core
            .decorrelate_compare(original.clone(), true, Default::default())
            .await
            .unwrap();
        assert_eq!(before.rows.len(), 4);
        assert!(before.rows.iter().all(|r| r.needs_pnl && r.sharpe.is_some()));
        assert_eq!(before.missing_pnl.len(), 5, "the original and four variants");
        assert!(job.is_some());
        let (_, store) = core.gate().await.unwrap();
        pw_sync::pnl::sync_pnl(
            core.session(),
            &store,
            None,
            &pw_sync::pnl::PnlSyncOptions {
                alpha_ids: before.missing_pnl.clone(),
                ..Default::default()
            },
            &|_| {},
        )
        .await
        .unwrap();
        let (after, _) = core
            .decorrelate_compare(original, false, Default::default())
            .await
            .unwrap();
        assert!(after.missing_pnl.is_empty(), "{:?}", after.missing_pnl);
        assert!(
            after
                .rows
                .iter()
                .all(|r| r.rho_original.is_some() && !r.needs_pnl),
            "{:#?}",
            after.rows
        );
    }
}
