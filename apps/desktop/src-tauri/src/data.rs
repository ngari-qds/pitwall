//! The Data screen: what this account may use, how much of it is stored, and sync jobs (access,
//! catalog, alphas, PnL) run in the background as resumable tasks. Everything here is also in the
//! CLI (`pitwall sync …`); both run the same jobs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pw_brain::{SettingSpec, SettingsSchema};
use pw_session::SessionState;
use pw_store::access::{AccessRow, ScopeStatus};
use pw_store::now_ms;
use pw_store::tasks::{Task, TaskFilter, TaskState};
use pw_sync::jobs::{SYNC_TASKS, SyncJob, queue_everything, queue_sync, run_queued_syncs, sync_tasks};
use serde::{Deserialize, Serialize};

use crate::core::{CmdResult, CommandError, Core};
use crate::research::RunnerStatus;

const OWNER: &str = "desktop-sync";

/// The sync runner's state, owned by the core.
pub struct DataHub {
    stop: Arc<AtomicBool>,
    status: std::sync::Mutex<RunnerStatus>,
}

impl Default for DataHub {
    fn default() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            status: std::sync::Mutex::new(RunnerStatus::default()),
        }
    }
}

impl DataHub {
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataOverview {
    /// What this account may use, per instrument type, region and delay.
    pub access: Vec<AccessRow>,
    pub access_fetched_at: Option<i64>,
    /// Catalog and alpha coverage per scope.
    pub scopes: Vec<ScopeStatus>,
    pub alphas: i64,
    /// Statuses your mirrored alphas have (ACTIVE, UNSUBMITTED…), most common first.
    pub statuses: Vec<String>,
    pub pnl: pw_store::series::SeriesCoverage,
    pub operators: i64,
    /// When alphas were last synced, whole account (RFC 3339).
    pub alphas_synced_until: Option<String>,
    pub jobs: Vec<Task>,
    pub runner: RunnerStatus,
}

/// A settings form for one scope, built from what BRAIN describes for this account.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsForm {
    /// The alpha type the form is for (`REGULAR` or `SUPER`), and the types the account is offered.
    pub alpha_type: pw_brain::SimulationKind,
    pub alpha_types: Vec<pw_brain::SimulationKind>,
    /// The scope the form is for: the asked parts where offered, else the first offered choice.
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
    pub instrument_types: Vec<String>,
    pub regions: Vec<String>,
    pub delays: Vec<u8>,
    pub universes: Vec<String>,
    pub fields: Vec<SettingSpec>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FormQuery {
    /// `REGULAR` (default) or `SUPER`: each type has its own settings.
    pub alpha_type: Option<pw_brain::SimulationKind>,
    pub instrument_type: Option<String>,
    pub region: Option<String>,
    pub delay: Option<u8>,
    pub universe: Option<String>,
}

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

impl Core {
    pub(crate) fn data(&self) -> &DataHub {
        self.data_hub()
    }

    /// The background sync runner: while signed in, works through queued sync jobs. Runs until
    /// [`DataHub::shutdown`].
    pub async fn run_syncs(self: Arc<Self>) {
        let hub = self.data();
        while !hub.stop.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if !matches!(self.session().state(), SessionState::Active(_)) {
                hub.set_status(false, "waiting for sign-in");
                continue;
            }
            let Ok((_, store)) = self.gate().await else {
                continue;
            };
            let _ = store.wake_tasks(Some("signIn"));
            let _ = store.wake_tasks(None);
            let due = SYNC_TASKS.iter().any(|kind| {
                store
                    .tasks(&TaskFilter {
                        kind: Some((*kind).into()),
                        states: vec![TaskState::Queued],
                        ..TaskFilter::default()
                    })
                    .is_ok_and(|t| t.iter().any(|t| t.not_before <= now_ms()))
            });
            if !due {
                if hub.status().running {
                    hub.set_status(false, "idle");
                }
                continue;
            }
            hub.set_status(true, "syncing");
            let started = now_ms();
            let ran = run_queued_syncs(self.session(), &store, Some(self.governor()), OWNER, &hub.stop).await;
            // Tell you how the jobs that just ran ended.
            if let Ok(jobs) = sync_tasks(&store, 20) {
                let ended: Vec<&Task> = jobs
                    .iter()
                    .filter(|t| t.finished_at.is_some_and(|f| f >= started))
                    .collect();
                let failed = ended.iter().filter(|t| t.state == TaskState::Failed).count();
                if !ended.is_empty() {
                    self.notify(
                        "synced",
                        if failed > 0 {
                            format!("{failed} sync job(s) failed")
                        } else {
                            format!("{} sync job(s) done", ended.len())
                        },
                        ended
                            .iter()
                            .map(|t| t.progress.message.as_str())
                            .filter(|m| !m.is_empty())
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                }
            }
            // The compiler's catalog is rebuilt from the new data on next use.
            self.forget_catalog().await;
            self.flush_calls().await;
            hub.set_status(
                false,
                match ran {
                    Ok(n) => format!("ran {n} sync job(s)"),
                    Err(e) => format!("stopped: {e}"),
                },
            );
        }
    }

    /// The datasets a scope offers, for choosing the data a simulation may use.
    pub async fn scope_datasets(
        &self,
        scope: pw_store::catalog::ScopeKey,
    ) -> CmdResult<Vec<pw_store::catalog::PoolDataset>> {
        let (_, store) = self.gate().await?;
        let scope = pw_store::catalog::ScopeKey::new(
            &scope.instrument_type,
            &scope.region,
            scope.delay,
            &scope.universe,
        );
        Ok(store.dataset_pool(&scope)?)
    }

    /// The fields of some datasets in a scope (all of them when none are named), with what each
    /// measures, for choosing the data a simulation may use.
    pub async fn scope_fields(
        &self,
        scope: pw_store::catalog::ScopeKey,
        datasets: Vec<String>,
    ) -> CmdResult<Vec<ScopeField>> {
        let (_, store) = self.gate().await?;
        let scope = pw_store::catalog::ScopeKey::new(
            &scope.instrument_type,
            &scope.region,
            scope.delay,
            &scope.universe,
        );
        tokio::task::spawn_blocking(move || Ok(store
            .field_pool_for_datasets(&scope, &datasets)?
            .into_iter()
            .map(|f| {
                let meaning = pw_auto::semantics::meaning(&f.id, f.description.as_deref());
                ScopeField {
                    meaning: if f.kind.eq_ignore_ascii_case("GROUP") {
                        "group".into()
                    } else {
                        meaning.label().into()
                    },
                    reducer: f
                        .kind
                        .eq_ignore_ascii_case("VECTOR")
                        .then(|| meaning.reducer().to_string()),
                    not_signal: pw_auto::untapped::not_a_signal(&f.id, f.description.as_deref())
                        .map(str::to_string),
                    field: f,
                }
            })
            .collect()))
            .await
            .map_err(|e| CommandError::new("internal", format!("field catalog: {e}")))?
    }

    /// Re-reads one dataset's fields from BRAIN for a scope — only that dataset, not the whole
    /// catalog — so its fields and each field's user and alpha counts are current. Returns how many
    /// fields it saw. For the Data screen's per-dataset refresh.
    pub async fn refresh_dataset(
        &self,
        scope: pw_store::catalog::ScopeKey,
        dataset: String,
    ) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        let scope = pw_store::catalog::ScopeKey::new(
            &scope.instrument_type,
            &scope.region,
            scope.delay,
            &scope.universe,
        );
        let dataset = dataset.trim().to_string();
        if dataset.is_empty() {
            return Err(invalid("choose a dataset to refresh"));
        }
        let mut requests = 0usize;
        let n = pw_sync::catalog::sync_dataset_fields(
            self.session(),
            &store,
            Some(&**self.governor()),
            &scope,
            &dataset,
            &mut requests,
        )
        .await?;
        self.forget_catalog().await;
        self.flush_calls().await;
        Ok(n)
    }

    /// Every correction of a field's or a dataset's type (yours, and the ones learned from BRAIN).
    pub async fn field_kinds(&self) -> CmdResult<Vec<pw_store::catalog::KindCorrection>> {
        let (_, store) = self.gate().await?;
        Ok(store.kind_corrections()?)
    }

    /// Treats a field (`field:<id>`) or a whole dataset (`dataset:<id>`) as MATRIX or VECTOR in
    /// every scope, or (with no kind) as each scope's listing says again.
    pub async fn set_field_kind(&self, target: String, kind: Option<String>) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        store
            .set_kind_correction(&target, kind.as_deref(), "you", None)
            .map_err(|e| match e {
                pw_store::StoreError::Invalid(m) => invalid(m),
                other => other.into(),
            })?;
        Ok(())
    }

    pub async fn data_overview(&self) -> CmdResult<DataOverview> {
        let (_, store) = self.gate().await?;
        let runner = self.data().status();
        tokio::task::spawn_blocking(move || {
            let mut jobs = sync_tasks(&store, 30)?;
            for job in &mut jobs {
                if let Some(checkpoint) = job.checkpoint.as_object_mut()
                    && let Some(pending) = checkpoint.remove("pnlPending")
                    && let Some(pending) = pending.as_array()
                {
                    checkpoint.insert("pnlPendingCount".into(), serde_json::json!(pending.len()));
                }
            }
            Ok(DataOverview {
                access: store.access()?,
                access_fetched_at: store.access_fetched_at()?,
                scopes: store.scope_status()?,
                alphas: store.alpha_count()?,
                statuses: store.alpha_statuses()?,
                pnl: store.series_coverage(pw_sync::pnl::PNL)?,
                operators: store.catalog_stats()?.operators,
                alphas_synced_until: store.meta(pw_sync::HIGH_WATER_KEY)?,
                jobs,
                runner,
            })
        }).await.map_err(|e| invalid(e.to_string()))?
    }

    /// Queues a sync job (or returns the one already queued for it); the runner picks it up.
    pub async fn sync_queue(&self, job: SyncJob) -> CmdResult<String> {
        let (_, store) = self.gate().await?;
        // Alphas are fetched by region (or all regions at once): your submitted ones, with daily
        // PnL for the live ones. Unsubmitted alphas are not fetched; the ones Pitwall simulated
        // are in your records already.
        let job = match job {
            SyncJob::Alphas(mut o) => {
                if o.set != pw_sync::AlphaSet::Submitted {
                    return Err(invalid(
                        "unsubmitted alphas are no longer fetched (it takes many requests); the alphas Pitwall simulated are already in your records",
                    ));
                }
                o.scope = pw_store::alphas::AlphaScope {
                    region: o.scope.region.clone(),
                    ..Default::default()
                };
                o.filter = pw_sync::AlphaFetchFilter::default();
                SyncJob::Alphas(o)
            }
            SyncJob::Pnl(mut p) => {
                p.scope = pw_store::alphas::AlphaScope {
                    region: p.scope.region.clone(),
                    status: p.scope.status.clone(),
                    ..Default::default()
                };
                SyncJob::Pnl(p)
            }
            other => other,
        };
        if let SyncJob::Catalog(o) = &job {
            for s in &o.scopes {
                if store.may_use(s)? == Some(false) {
                    return Err(invalid(format!("this account may not use {}", s.label())));
                }
            }
        }
        Ok(queue_sync(&store, &job)?)
    }

    pub async fn sync_everything(&self, fields: bool) -> CmdResult<Vec<String>> {
        let (_, store) = self.gate().await?;
        Ok(queue_everything(&store, fields)?)
    }

    /// The settings form for a scope (anything left out is the account's first offered choice).
    pub async fn settings_form(&self, q: FormQuery) -> CmdResult<Option<SettingsForm>> {
        let (_, store) = self.gate().await?;
        let Some(schema) = store.settings_schema()? else {
            return Ok(None);
        };
        Ok(Some(form(&schema, &q)))
    }
}

/// Resolves each scope part to an offered choice (the asked one if offered, else the first) and
/// builds the form for it.
pub fn form(schema: &SettingsSchema, q: &FormQuery) -> SettingsForm {
    let pick = |offered: Vec<String>, asked: &Option<String>| -> String {
        asked
            .as_ref()
            .and_then(|a| offered.iter().find(|o| o.eq_ignore_ascii_case(a)).cloned())
            .or_else(|| offered.first().cloned())
            .unwrap_or_default()
    };
    let instrument_types = schema.instrument_types();
    let it = pick(instrument_types.clone(), &q.instrument_type);
    let regions = schema.regions(&it);
    let region = pick(regions.clone(), &q.region);
    let delays = schema.delays(&it, &region);
    let delay = q
        .delay
        .filter(|d| delays.contains(d))
        .or_else(|| delays.first().copied())
        .unwrap_or(1);
    let universes = schema.universes(&it, &region, delay);
    let universe = pick(universes.clone(), &q.universe);
    let alpha_types = schema.alpha_types();
    let alpha_type = q
        .alpha_type
        .filter(|t| alpha_types.contains(t))
        .unwrap_or_default();
    SettingsForm {
        alpha_type,
        alpha_types,
        instrument_type: it.clone(),
        region: region.clone(),
        delay,
        universe: universe.clone(),
        fields: schema.form_for(
            alpha_type,
            &it,
            &region,
            delay,
            (!universe.is_empty()).then_some(universe.as_str()),
        ),
        instrument_types,
        regions,
        delays,
        universes,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use pw_mock_brain::{MockBrain, MockConfig};
    use pw_session::SessionConfig;
    use pw_session::secrets::MemoryStore;
    use pw_store::alphas::AlphaScope;
    use pw_sync::AlphaSyncOptions;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_data_screen_syncs_what_the_account_may_use() {
        let mock = MockBrain::start(MockConfig {
            email: "r@example.com".into(),
            password: "pw".into(),
            existing_alphas: 6,
            listing_regions: vec!["USA".into(), "EUR".into()],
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
        assert_eq!(core.data_overview().await.unwrap_err().kind, "locked");
        core.session().restore().await;
        core.sign_in("r@example.com", "pw", true).await.unwrap();
        let empty = core.data_overview().await.unwrap();
        assert!(empty.access.is_empty() && empty.scopes.is_empty());
        assert!(core.settings_form(FormQuery::default()).await.unwrap().is_none());

        // Queue everything plus one region's alphas; the runner does the rest.
        let ids = core.sync_everything(false).await.unwrap();
        assert_eq!(ids.len(), 5);
        let eur = core
            .sync_queue(SyncJob::Alphas(AlphaSyncOptions {
                full: true,
                scope: AlphaScope {
                    region: Some("EUR".into()),
                    ..AlphaScope::default()
                },
                ..AlphaSyncOptions::default()
            }))
            .await
            .unwrap();
        // Unsubmitted alphas are not fetched.
        assert_eq!(
            core.sync_queue(SyncJob::Alphas(AlphaSyncOptions::all()))
                .await
                .unwrap_err()
                .kind,
            "invalid"
        );
        let runner = tokio::spawn(core.clone().run_syncs());
        let mut done = false;
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let o = core.data_overview().await.unwrap();
            if o.jobs.len() == 6 && o.jobs.iter().all(|t| t.state == TaskState::Done) {
                done = true;
                break;
            }
        }
        core.data().shutdown();
        runner.abort();
        assert!(done, "{:?}", core.data_overview().await.unwrap().jobs);

        let o = core.data_overview().await.unwrap();
        assert!(o.access.iter().any(|a| a.region == "EUR"));
        assert!(
            o.scopes.iter().all(|s| s.datasets > 0),
            "the catalog of every scope"
        );
        // "Sync everything" fetches submitted alphas (one live, one decommissioned of the six), and
        // the EUR job the submitted EUR ones: two, each with its PnL. Unsubmitted ones stay out.
        assert_eq!((o.alphas, o.pnl.with_series), (2, 2));
        let eur_job = o.jobs.iter().find(|t| t.id == eur).unwrap();
        assert!(eur_job.title.contains("EUR"));

        // The settings form comes from the account's own choices.
        let f = core
            .settings_form(FormQuery {
                region: Some("eur".into()),
                ..FormQuery::default()
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(f.delays, vec![1]);
        assert!(f.universes.contains(&"TOP2500".to_string()));
        assert!(f.fields.iter().any(|s| s.name == "neutralization"));
        // A scope the account lacks is refused.
        let refused = core
            .sync_queue(SyncJob::Catalog(pw_sync::catalog::CatalogSyncOptions {
                scopes: vec![pw_store::catalog::ScopeKey::new("EQUITY", "JPN", 1, "TOP500")],
                ..Default::default()
            }))
            .await
            .unwrap_err();
        assert_eq!(refused.kind, "invalid");
    }
}

/// A field of a scope with what it measures (`price`, `count`, `date or time`, `group`…) and, for a
/// VECTOR field, the reducer Pitwall gives it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeField {
    #[serde(flatten)]
    pub field: pw_store::catalog::PoolField,
    pub meaning: String,
    pub reducer: Option<String>,
    /// Why it is bookkeeping (an id, a timestamp, an update flag…) rather than data, when it is.
    pub not_signal: Option<String>,
}
