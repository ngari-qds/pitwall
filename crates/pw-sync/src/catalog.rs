//! The catalog follows BRAIN (roadmap 1.5 and 6.1): what this account may use (`OPTIONS
//! /simulations`), the operators, and the datasets and data fields of each scope. Scopes come from
//! the account's own access, never from a fixed list. A sync can be limited to missing or stale
//! scopes, and reports each finished scope so a task can resume after the last one.

use std::time::Duration;

use pw_brain::{BrainError, CatalogScope, SettingsSchema};
use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, OperatorRow, ScopeKey};
use serde::{Deserialize, Serialize};

use crate::SyncError;

/// Longest `Retry-After` sat through inline; longer waits end the run with [`SyncError::Wait`].
const MAX_INLINE_WAIT: Duration = Duration::from_secs(60);
const PAGE: u32 = 50;

/// Which scopes a catalog sync visits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum CatalogMode {
    /// Every chosen scope.
    #[default]
    All,
    /// Only scopes with nothing stored yet.
    Missing,
    /// Scopes not fetched within this many days.
    Stale { days: u32 },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogSyncOptions {
    /// Scopes to sync; empty means every scope the account may use.
    pub scopes: Vec<ScopeKey>,
    /// Also download data fields (otherwise operators and datasets only).
    pub fields: bool,
    pub mode: CatalogMode,
    /// Only these datasets' fields (empty: every dataset in the scope).
    pub datasets: Vec<String>,
    /// Fetch every universe's fields separately. By default a dataset's fields are fetched once
    /// per instrument type, region and delay, and shared with the other universes listing the
    /// dataset (their coverage figures are then marked as inferred).
    pub exact: bool,
}

/// What a catalog sync has finished, so a resumed run skips it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CatalogCheckpoint {
    pub operators: bool,
    /// Scope labels whose dataset list is stored.
    pub datasets_done: Vec<String>,
    /// `<scope or group>|<dataset>` whose fields are stored (and shared).
    pub fields_done: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSyncReport {
    pub operators: usize,
    pub scopes_synced: Vec<String>,
    pub scopes_skipped: Vec<String>,
    pub datasets: usize,
    pub fields: usize,
    /// Field rows shared to other universes instead of fetched again.
    pub shared: usize,
    /// Field fetches saved by sharing (one per dataset and extra universe).
    pub fetches_saved: usize,
    pub requests: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessReport {
    pub combinations: usize,
    pub regions: Vec<String>,
    pub scopes: usize,
}

/// Tries again after a dropped connection, a timeout or a server error (5xx, 408): this many
/// times, waiting [`RETRY_BASE`] doubled each time (2, 4, 8, 16 seconds) before giving up.
pub(crate) const NETWORK_RETRIES: u32 = 4;
const RETRY_BASE: Duration = Duration::from_secs(2);

/// True for a failure that a later try of the same request may not meet: a dropped connection, a
/// timeout, a server error. Rate limits are waited out separately.
pub(crate) fn is_network(e: &SessionError) -> bool {
    matches!(e, SessionError::Brain(b) if b.is_transient()
        && !matches!(b, BrainError::RateLimited { .. } | BrainError::ConcurrencyLimit))
}

/// One paced call behind the session gate: every request waits its turn with the governor (BRAIN's
/// per-second and per-minute windows), short rate limits are waited out (long ones end the run),
/// and a dropped connection or server error is tried again a few times with growing waits.
pub(crate) async fn call<T, F, Fut>(
    session: &SessionManager,
    governor: Option<&Governor>,
    requests: &mut usize,
    mut f: F,
) -> Result<T, SyncError>
where
    F: FnMut(pw_brain::BrainClient) -> Fut,
    Fut: Future<Output = pw_brain::Result<T>>,
{
    let mut tries = 0u32;
    loop {
        if let Some(g) = governor {
            g.pace().await;
        }
        *requests += 1;
        match session.run(&mut f).await {
            Ok(v) => return Ok(v),
            Err(SessionError::Brain(BrainError::RateLimited { retry_after })) => {
                let wait = retry_after.unwrap_or(Duration::from_secs(5));
                if wait > MAX_INLINE_WAIT {
                    return Err(SyncError::Wait(wait));
                }
                tokio::time::sleep(wait).await;
            }
            Err(e) if is_network(&e) && tries < NETWORK_RETRIES => {
                tries += 1;
                let wait = RETRY_BASE * 2u32.pow(tries - 1);
                tracing::warn!(
                    "BRAIN request failed ({e}); trying again in {}s ({tries}/{NETWORK_RETRIES})",
                    wait.as_secs()
                );
                tokio::time::sleep(wait).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Fetches what this account may use and stores it.
pub async fn sync_access(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
) -> Result<AccessReport, SyncError> {
    let mut requests = 0;
    let options = call(session, governor, &mut requests, |c| async move {
        c.simulation_options().await
    })
    .await?;
    let schema = SettingsSchema::from_options(&options).ok_or(SyncError::Unexpected(
        "BRAIN's settings description (OPTIONS /simulations) has no settings".into(),
    ))?;
    let combinations = store.save_settings_schema(&schema)?;
    let mut regions: Vec<String> = schema.access().into_iter().map(|a| a.region).collect();
    regions.dedup();
    Ok(AccessReport {
        combinations,
        regions,
        scopes: store.accessible_scopes()?.len(),
    })
}

pub async fn sync_operators(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    requests: &mut usize,
) -> Result<usize, SyncError> {
    let ops: Vec<OperatorRow> = call(
        session,
        governor,
        requests,
        |c| async move { c.operators().await },
    )
    .await?
    .iter()
    .filter_map(OperatorRow::from_brain)
    .collect();
    store.sync_operators(&ops)?;
    Ok(ops.len())
}

fn brain_scope(scope: &ScopeKey) -> CatalogScope {
    CatalogScope {
        instrument_type: scope.instrument_type.clone(),
        region: scope.region.clone(),
        delay: scope.delay,
        universe: scope.universe.clone(),
    }
}

/// The datasets listed in one scope. Returns how many.
pub async fn sync_datasets(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    scope: &ScopeKey,
    requests: &mut usize,
) -> Result<usize, SyncError> {
    let brain = brain_scope(scope);
    let page = call(session, governor, requests, |c| {
        let s = brain.clone();
        async move { c.datasets(&s).await }
    })
    .await?;
    let datasets: Vec<DatasetRow> = page.results.iter().filter_map(DatasetRow::from_brain).collect();
    let before = store.dataset_ids(scope)?;
    store.upsert_datasets(scope, &datasets)?;
    // A dataset missing from a complete listing is no longer offered here.
    let complete = page.results.len() as u64 >= page.count;
    let listed: Vec<String> = datasets.iter().map(|d| d.id.clone()).collect();
    store.note_dataset_listing(scope, &before, &listed, complete)?;
    Ok(datasets.len())
}

/// Every field of one dataset in one scope, page by page. Returns how many.
pub async fn sync_dataset_fields(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    scope: &ScopeKey,
    dataset: &str,
    requests: &mut usize,
) -> Result<usize, SyncError> {
    let brain = brain_scope(scope);
    let mut offset = 0u32;
    let mut total = 0;
    let started = pw_store::now_ms();
    loop {
        let page = call(session, governor, requests, |c| {
            let s = brain.clone();
            let d = dataset.to_string();
            async move { c.data_fields(&s, Some(&d), PAGE, offset).await }
        })
        .await?;
        let rows: Vec<FieldRow> = page.results.iter().filter_map(FieldRow::from_brain).collect();
        store.upsert_fields(scope, &rows)?;
        total += rows.len();
        offset += PAGE;
        if page.results.is_empty() || u64::from(offset) >= page.count {
            break;
        }
    }
    // Every page was read: what was not listed this time is gone from this scope.
    store.note_field_listing(scope, dataset, started)?;
    Ok(total)
}

/// Datasets (and, if `options.fields`, data fields) of one scope, fetched exactly for it.
/// Returns (datasets, fields).
pub async fn sync_scope(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    scope: &ScopeKey,
    options: &CatalogSyncOptions,
    requests: &mut usize,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Result<(usize, usize), SyncError> {
    progress(&format!("Datasets in {}…", scope.label()));
    let datasets = sync_datasets(session, store, governor, scope, requests).await?;
    let mut fields = 0;
    if options.fields {
        let targets = if options.datasets.is_empty() {
            store.dataset_ids(scope)?
        } else {
            options.datasets.clone()
        };
        for (i, d) in targets.iter().enumerate() {
            progress(&format!(
                "Fields of {d} in {} ({}/{})…",
                scope.label(),
                i + 1,
                targets.len()
            ));
            fields += sync_dataset_fields(session, store, governor, scope, d, requests).await?;
        }
    }
    Ok((datasets, fields))
}

/// Whether a scope needs visiting under `mode`.
pub fn needs_sync(
    store: &Store,
    scope: &ScopeKey,
    fields: bool,
    mode: CatalogMode,
) -> Result<bool, SyncError> {
    if mode == CatalogMode::All {
        return Ok(true);
    }
    let label = scope.label();
    let ds = store.catalog_fetched_at("datasets", &label)?;
    let fs = if fields {
        store.catalog_fetched_at("fields", &label)?
    } else {
        ds
    };
    Ok(match mode {
        CatalogMode::All => true,
        CatalogMode::Missing => ds.is_none() || fs.is_none(),
        CatalogMode::Stale { days } => {
            let cutoff = pw_store::now_ms() - i64::from(days) * 86_400_000;
            ds.is_none_or(|t| t < cutoff) || fs.is_none_or(|t| t < cutoff)
        }
    })
}

/// The catalog in two resumable phases. First the dataset list of every chosen scope (one request
/// each). Then fields: unless `exact`, each dataset's fields are fetched once per instrument type,
/// region and delay (in the first universe listing it) and shared with the other universes that list
/// it, which saves most requests because many datasets are present in every universe. `checkpoint`
/// says what an earlier, interrupted run already finished; `save` is called after each step.
pub async fn sync_catalog(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    options: &CatalogSyncOptions,
    checkpoint: &mut CatalogCheckpoint,
    progress: &(dyn Fn(&str) + Send + Sync),
    save: &(dyn Fn(&CatalogCheckpoint, &CatalogSyncReport) + Send + Sync),
) -> Result<CatalogSyncReport, SyncError> {
    let mut report = CatalogSyncReport::default();
    let scopes = if options.scopes.is_empty() {
        if store.access()?.is_empty() {
            progress("Fetching what this account may use…");
            sync_access(session, store, governor).await?;
        }
        store.accessible_scopes()?
    } else {
        options.scopes.clone()
    };
    if !checkpoint.operators {
        progress("Operators…");
        report.operators = sync_operators(session, store, governor, &mut report.requests).await?;
        checkpoint.operators = true;
        save(checkpoint, &report);
    }

    // Phase 1: dataset lists.
    let mut chosen = Vec::new();
    for (i, scope) in scopes.iter().enumerate() {
        let label = scope.label();
        let already = checkpoint.datasets_done.contains(&label);
        if !already && !needs_sync(store, scope, options.fields, options.mode)? {
            report.scopes_skipped.push(label);
            continue;
        }
        chosen.push(scope.clone());
        if already {
            continue;
        }
        progress(&format!(
            "{}dataset list of {label} ({}/{})…",
            if options.fields { "Step 1 of 2 · " } else { "" },
            i + 1,
            scopes.len()
        ));
        report.datasets += sync_datasets(session, store, governor, scope, &mut report.requests).await?;
        checkpoint.datasets_done.push(label);
        save(checkpoint, &report);
    }

    // Phase 2: fields, grouped by instrument type, region and delay.
    if options.fields {
        let mut groups: Vec<(String, Vec<ScopeKey>)> = Vec::new();
        for s in &chosen {
            let key = format!("{}·{}·{}", s.instrument_type, s.region, s.delay);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(s.clone()),
                None => groups.push((key, vec![s.clone()])),
            }
        }
        for (group, members) in &groups {
            // Which universes list each dataset, in BRAIN's universe order.
            let mut by_dataset: Vec<(String, Vec<ScopeKey>)> = Vec::new();
            for m in members {
                for d in store.dataset_ids(m)? {
                    if !options.datasets.is_empty() && !options.datasets.contains(&d) {
                        continue;
                    }
                    match by_dataset.iter_mut().find(|(x, _)| *x == d) {
                        Some((_, v)) => v.push(m.clone()),
                        None => by_dataset.push((d, vec![m.clone()])),
                    }
                }
            }
            let total = by_dataset.len();
            for (i, (dataset, listing)) in by_dataset.iter().enumerate() {
                if options.exact {
                    for scope in listing {
                        let key = format!("{}|{dataset}", scope.label());
                        if checkpoint.fields_done.contains(&key) {
                            continue;
                        }
                        progress(&format!(
                            "Step 2 of 2 · fields of {dataset} in {} ({}/{total})…",
                            scope.label(),
                            i + 1
                        ));
                        report.fields += sync_dataset_fields(
                            session,
                            store,
                            governor,
                            scope,
                            dataset,
                            &mut report.requests,
                        )
                        .await?;
                        checkpoint.fields_done.push(key);
                        save(checkpoint, &report);
                    }
                    continue;
                }
                let key = format!("{group}|{dataset}");
                if checkpoint.fields_done.contains(&key) {
                    continue;
                }
                let source = &listing[0];
                progress(&format!(
                    "Step 2 of 2 · fields of {dataset} in {group} ({}/{total}{})…",
                    i + 1,
                    if listing.len() > 1 {
                        format!(", shared with {} universes", listing.len())
                    } else {
                        String::new()
                    }
                ));
                report.fields +=
                    sync_dataset_fields(session, store, governor, source, dataset, &mut report.requests)
                        .await?;
                report.shared += store.share_fields(dataset, source, listing)?;
                report.fetches_saved += listing.len() - 1;
                checkpoint.fields_done.push(key);
                save(checkpoint, &report);
            }
        }
    }
    // Each chosen scope's fields are now complete, also one that lists no dataset with fields:
    // marked, so a "missing" sync does not visit it again (it used to, every time).
    if options.fields && options.datasets.is_empty() {
        for s in &chosen {
            store.note_fields_fetched(s)?;
        }
    }
    report.scopes_synced = chosen.iter().map(ScopeKey::label).collect();
    Ok(report)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_scope_without_fields_is_not_visited_again_by_a_missing_sync() {
        let store = Store::open_in_memory().unwrap();
        let scope = ScopeKey::new("EQUITY", "ALL", 1, "TOPDIV3000");
        // Its dataset list came back empty: no field was ever stored for it.
        store.upsert_datasets(&scope, &[]).unwrap();
        assert!(
            needs_sync(&store, &scope, true, CatalogMode::Missing).unwrap(),
            "fields never fetched"
        );
        // The fields step finished for it (with nothing to fetch): it is complete.
        store.note_fields_fetched(&scope).unwrap();
        assert!(!needs_sync(&store, &scope, true, CatalogMode::Missing).unwrap());
        // "Every chosen scope" still visits it when asked.
        assert!(needs_sync(&store, &scope, true, CatalogMode::All).unwrap());
    }
}
