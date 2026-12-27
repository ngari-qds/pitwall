//! Daily PnL for every alpha in the warehouse (roadmap 2.2), and on request BRAIN's other record
//! sets for the same alphas: yearly statistics (kept as BRAIN serves them) and daily turnover.
//!
//! Uses the `daily-pnl` record set; where BRAIN does not serve it, the cumulative `pnl` record set is
//! differenced instead. Record sets are computed on demand, so BRAIN may answer "not ready yet" with
//! `Retry-After`; those alphas are retried a few times within the run and otherwise left for the next
//! run. A rate limit stops the run early, as does the run's API call budget when one is set; nothing
//! is lost, and the next run picks up where it stopped.

use std::collections::BTreeMap;
use std::time::Duration;

use pw_brain::{BrainError, Fetch, RecordSet};
use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::Store;
use pw_store::alphas::AlphaScope;
use pw_store::series::{Series, day_number};
use serde::{Deserialize, Serialize};

use crate::SyncError;

pub const PNL: &str = "pnl";
/// BRAIN's yearly statistics, stored as a record set.
pub const YEARLY_STATS: &str = "yearly-stats";
/// BRAIN's daily turnover, stored as a series beside daily PnL.
pub const TURNOVER: &str = "turnover";
/// The record sets a PnL sync can fetch beside daily PnL.
pub const EXTRA_SETS: [&str; 2] = [YEARLY_STATS, TURNOVER];
/// Record sets are heavy for BRAIN: one alpha's every this long at most, well under its rate limit
/// (the governor's own pacing and any pause BRAIN asks for still apply on top).
const SPACING: Duration = Duration::from_millis(700);
/// Passes over the alphas BRAIN is still computing, at most. A pass over many alphas takes minutes,
/// so by the next one most are ready.
const RETRY_ROUNDS: usize = 200;
/// How long a run keeps waiting for record sets BRAIN is still computing (a SuperAlpha's can take
/// several minutes) before it leaves them for the next run: a fetch should end with every alpha's
/// PnL, not stop while BRAIN is still working on it.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PnlSyncOptions {
    /// At most this many alphas per run (newest first). `None` means every alpha missing PnL.
    pub limit: Option<u32>,
    /// Only these alphas (refetching them even if they already have PnL).
    pub alpha_ids: Vec<String>,
    /// Only alphas in this slice of the account (region, delay, universe, status).
    pub scope: AlphaScope,
    /// Refetch every alpha in the scope, not only those missing PnL (for example after BRAIN
    /// extended the series).
    pub refresh: bool,
    /// Also refetch PnL fetched more than this many days ago (a live alpha's PnL grows daily).
    pub stale_days: Option<u32>,
    /// BRAIN's other record sets to fetch ([`EXTRA_SETS`]): for the alphas given, or else for the
    /// alphas in the scope that lack them.
    pub sets: Vec<String>,
    /// Stop after this many API calls; what is left waits for the next run.
    pub max_requests: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PnlSyncReport {
    pub requested: usize,
    pub stored: usize,
    /// Still being computed by BRAIN after the retries; the next run tries again.
    pub not_ready: usize,
    /// Neither record set exists for these alphas (for example, failed simulations).
    pub unavailable: usize,
    pub failed: usize,
    /// True when BRAIN rate-limited the run and it stopped early.
    pub rate_limited: bool,
    pub requests: usize,
    pub with_pnl: i64,
    pub alphas: i64,
    /// Other record sets stored, by name.
    pub sets_stored: BTreeMap<String, usize>,
    /// True when the run stopped at its API call budget; `left` were not fetched.
    pub budget_reached: bool,
    pub left: usize,
    /// Exact alpha and record-set pairs still owed by this run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<(String, String)>,
    #[serde(default)]
    pub retry_after_ms: u64,
}

enum Got {
    Ready(Series, &'static str),
    Table(pw_brain::RecordTable),
    Wait(Duration),
    Missing,
}

/// One thing to fetch for an alpha: its daily PnL, or another record set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Pnl,
    Set(&'static str),
}

impl What {
    fn name(self) -> &'static str {
        match self {
            Self::Pnl => PNL,
            Self::Set(name) => name,
        }
    }
}

/// Daily values from a record set's `date` and `pnl` columns, skipping rows without both.
fn parse(rs: &RecordSet, cumulative: bool) -> Option<Series> {
    parse_column(rs, "pnl", cumulative)
}

/// Daily values from a record set's `date` column and a numeric column.
fn parse_column(rs: &RecordSet, column: &str, cumulative: bool) -> Option<Series> {
    let dates = rs.texts("date")?;
    let values = rs.numbers(column)?;
    let mut days = Vec::with_capacity(values.len());
    let mut vals = Vec::with_capacity(values.len());
    let mut previous: Option<f64> = None;
    for (d, v) in dates.iter().zip(values) {
        let (Some(day), true) = (d.as_deref().and_then(day_number), v.is_finite()) else {
            continue;
        };
        if days.last().is_some_and(|last| *last >= day) {
            continue;
        }
        let value = if cumulative {
            let daily = v - previous.unwrap_or(0.0);
            previous = Some(v);
            daily
        } else {
            v
        };
        days.push(day);
        vals.push(value);
    }
    Series::new(days, vals).ok()
}

async fn fetch_one(
    session: &SessionManager,
    governor: Option<&Governor>,
    id: &str,
    requests: &mut usize,
) -> Result<Got, SyncError> {
    for (name, cumulative, source) in [
        ("daily-pnl", false, "daily-pnl"),
        ("pnl", true, "pnl (differenced)"),
    ] {
        let id = id.to_string();
        let res = crate::catalog::call(session, governor, requests, |c| {
            let id = id.clone();
            async move { c.recordset(&id, name).await }
        });
        match res.await {
            Ok(Fetch::Ready(rs)) => {
                if let Some(s) = parse(&rs, cumulative) {
                    return Ok(Got::Ready(s, source));
                }
            }
            Ok(Fetch::Wait(d)) => return Ok(Got::Wait(d)),
            Err(SyncError::Session(SessionError::Brain(BrainError::Http { status: 404, .. }))) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Got::Missing)
}

/// One of BRAIN's other record sets for an alpha.
async fn fetch_set(
    session: &SessionManager,
    governor: Option<&Governor>,
    id: &str,
    name: &'static str,
    requests: &mut usize,
) -> Result<Got, SyncError> {
    let id = id.to_string();
    let res = crate::catalog::call(session, governor, requests, |c| {
        let id = id.clone();
        async move { c.recordset(&id, name).await }
    });
    match res.await {
        Ok(Fetch::Ready(rs)) if name == TURNOVER => {
            Ok(parse_column(&rs, TURNOVER, false).map_or(Got::Missing, |s| Got::Ready(s, TURNOVER)))
        }
        Ok(Fetch::Ready(rs)) if rs.rows > 0 => Ok(Got::Table(rs.table())),
        Ok(Fetch::Ready(_)) => Ok(Got::Missing),
        Ok(Fetch::Wait(d)) => Ok(Got::Wait(d)),
        Err(SyncError::Session(SessionError::Brain(BrainError::Http { status: 404, .. }))) => {
            Ok(Got::Missing)
        }
        Err(e) => Err(e),
    }
}

/// The record sets asked for, as known names (unknown ones are left out).
fn extra_sets(asked: &[String]) -> Vec<&'static str> {
    EXTRA_SETS
        .iter()
        .copied()
        .filter(|s| asked.iter().any(|a| a.trim().eq_ignore_ascii_case(s)))
        .collect()
}

/// Alphas in a row that BRAIN could not be reached for (after each one's own retries) before the
/// fetch stops and waits to resume, instead of counting the rest as failed.
const MAX_NETWORK_FAILURES: u32 = 3;

/// Fetches daily PnL for alphas that lack it (or for `options.alpha_ids`) and stores it, with the
/// other record sets asked for.
pub async fn sync_pnl(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    options: &PnlSyncOptions,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Result<PnlSyncReport, SyncError> {
    sync_pnl_resuming(session, store, governor, options, None, progress).await
}

/// Continues the exact alpha and record-set pairs from a previous report when given a checkpoint.
pub async fn sync_pnl_resuming(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    options: &PnlSyncOptions,
    pending: Option<&[(String, String)]>,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Result<PnlSyncReport, SyncError> {
    let mut queue = match pending {
        Some(pairs) => pairs.iter().filter_map(|(id, name)| {
            let what = if name == PNL {
                What::Pnl
            } else {
                What::Set(extra_sets(std::slice::from_ref(name)).into_iter().next()?)
            };
            Some((id.clone(), what))
        }).collect(),
        None => pnl_queue(store, options)?,
    };
    let mut report = PnlSyncReport { requested: queue.len(), ..PnlSyncReport::default() };
    let budget = options.max_requests.map(|m| m as usize);

    let mut network_failures = 0u32;
    let mut waiting_since: Option<std::time::Instant> = None;
    'rounds: for round in 0..=RETRY_ROUNDS {
        if queue.is_empty() {
            break;
        }
        if round > 0 {
            progress(&format!(
                "{} record sets were still being computed; retrying…",
                queue.len()
            ));
        }
        let mut waiting = Vec::new();
        let mut retry_at = std::time::Instant::now();
        let total = queue.len();
        for (i, (id, what)) in queue.iter().enumerate() {
            if budget.is_some_and(|b| report.requests >= b) {
                report.budget_reached = true;
                report.left = total - i + waiting.len();
                report.not_ready = waiting.len();
                report.pending = pending_pairs(waiting.iter().chain(&queue[i..]));
                break 'rounds;
            }
            if i % 25 == 0 {
                progress(&format!(
                    "{} {}/{}…",
                    match what {
                        What::Pnl => "PnL",
                        What::Set(s) => s,
                    },
                    i + 1,
                    total
                ));
            }
            if i > 0 && governor.is_some() {
                tokio::time::sleep(SPACING).await;
            }
            let got = match what {
                What::Pnl => fetch_one(session, governor, id, &mut report.requests).await,
                What::Set(name) => fetch_set(session, governor, id, name, &mut report.requests).await,
            };
            if got.is_ok() {
                network_failures = 0;
            }
            match got {
                Ok(Got::Ready(series, source)) => match what {
                    What::Pnl => {
                        store.put_series(id, PNL, &series, source)?;
                        report.stored += 1;
                    }
                    What::Set(name) => {
                        store.put_series(id, name, &series, name)?;
                        *report.sets_stored.entry(name.to_string()).or_default() += 1;
                    }
                },
                Ok(Got::Table(table)) => {
                    if let What::Set(name) = what {
                        store.put_recordset(id, name, &table)?;
                        *report.sets_stored.entry(name.to_string()).or_default() += 1;
                    }
                }
                Ok(Got::Wait(d)) => {
                    let now = std::time::Instant::now();
                    retry_at = retry_at.max(now.checked_add(d).unwrap_or(now + PATIENCE));
                    waiting.push((id.clone(), *what));
                }
                Ok(Got::Missing) => report.unavailable += 1,
                Err(e @ (SyncError::Session(SessionError::Brain(BrainError::RateLimited { .. }))
                    | SyncError::Wait(_))) => {
                    let delay = match e {
                        SyncError::Wait(delay) => Some(delay),
                        SyncError::Session(SessionError::Brain(BrainError::RateLimited { retry_after })) => retry_after,
                        _ => None,
                    };
                    let wait = retry_at.saturating_duration_since(std::time::Instant::now());
                    report.retry_after_ms = u64::try_from(wait.max(delay.unwrap_or_default()).as_millis()).unwrap_or(u64::MAX);
                    report.rate_limited = true;
                    report.not_ready += waiting.len();
                    report.pending = pending_pairs(waiting.iter().chain(&queue[i..]));
                    break 'rounds;
                }
                Err(SyncError::Session(SessionError::Locked(state))) => {
                    return Err(SyncError::Session(SessionError::Locked(state)));
                }
                Err(e) => {
                    // BRAIN stayed unreachable through every retry, for several alphas in a row:
                    // the connection is down, not one alpha. Stop so the job pauses and resumes
                    // with what is left, instead of marking every alpha after this one failed.
                    if matches!(&e, SyncError::Session(s) if crate::catalog::is_network(s)) {
                        network_failures += 1;
                        if network_failures >= MAX_NETWORK_FAILURES {
                            return Err(e);
                        }
                    }
                    tracing::warn!("a record set for an alpha failed: {e}");
                    report.failed += 1;
                }
            }
        }
        if waiting.is_empty() {
            queue.clear();
            break;
        }
        let since = *waiting_since.get_or_insert_with(std::time::Instant::now);
        let wait = retry_at.saturating_duration_since(std::time::Instant::now()).max(Duration::from_millis(10));
        if round == RETRY_ROUNDS || since.elapsed().saturating_add(wait) >= PATIENCE {
            report.not_ready += waiting.len();
            report.pending = pending_pairs(&waiting);
            report.retry_after_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
            break;
        }
        tokio::time::sleep(wait).await;
        queue = waiting;
    }

    let coverage = store.series_coverage(PNL)?;
    report.with_pnl = coverage.with_series;
    report.alphas = coverage.alphas;
    Ok(report)
}

fn pending_pairs<'a>(work: impl IntoIterator<Item = &'a (String, What)>) -> Vec<(String, String)> {
    work.into_iter().map(|(id, what)| (id.clone(), what.name().into())).collect()
}

fn pnl_queue(store: &Store, options: &PnlSyncOptions) -> Result<Vec<(String, What)>, SyncError> {
    let limit = options.limit.unwrap_or(u32::MAX);
    let pnl_ids = if !options.alpha_ids.is_empty() {
        options.alpha_ids.clone()
    } else if options.refresh {
        let mut ids = store.alpha_ids_in(&options.scope)?;
        ids.truncate(limit as usize);
        ids
    } else if let Some(days) = options.stale_days {
        let before = pw_store::now_ms() - i64::from(days) * 86_400_000;
        store.alphas_with_stale_series_in(PNL, &options.scope, before, limit)?
    } else {
        store.alphas_missing_series_in(PNL, &options.scope, limit)?
    };
    let mut queue: Vec<_> = pnl_ids.into_iter().map(|id| (id, What::Pnl)).collect();
    for set in extra_sets(&options.sets) {
        let ids = if !options.alpha_ids.is_empty() {
            options.alpha_ids.clone()
        } else if options.refresh {
            let mut ids = store.alpha_ids_in(&options.scope)?;
            ids.truncate(limit as usize);
            ids
        } else if set == TURNOVER {
            store.alphas_missing_series_in(TURNOVER, &options.scope, limit)?
        } else {
            store.alphas_missing_recordset_in(set, &options.scope, limit)?
        };
        queue.extend(ids.into_iter().map(|id| (id, What::Set(set))));
    }
    Ok(queue)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn rs(rows: &[(&str, Option<f64>)]) -> RecordSet {
        let records: Vec<serde_json::Value> = rows.iter().map(|(d, v)| serde_json::json!([d, v])).collect();
        RecordSet::from_json(serde_json::json!({
            "schema": {"name": "pnl", "properties": [
                {"name": "date", "type": "date"}, {"name": "pnl", "type": "amount"}]},
            "records": records
        }))
        .unwrap()
    }

    #[test]
    fn parses_daily_and_differences_cumulative() {
        let daily = parse(
            &rs(&[("2026-01-02", Some(10.0)), ("2026-01-05", Some(-4.0))]),
            false,
        )
        .unwrap();
        assert_eq!(daily.values, vec![10.0, -4.0]);
        assert_eq!(daily.days[1] - daily.days[0], 3);
        let cum = parse(
            &rs(&[
                ("2026-01-02", Some(10.0)),
                ("2026-01-05", Some(6.0)),
                ("2026-01-06", Some(9.0)),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(cum.values, vec![10.0, -4.0, 3.0]);
    }

    #[test]
    fn skips_gaps_and_out_of_order_rows() {
        let s = parse(
            &rs(&[
                ("2026-01-02", Some(1.0)),
                ("bad", Some(2.0)),
                ("2026-01-03", None),
                ("2026-01-01", Some(3.0)),
                ("2026-01-05", Some(4.0)),
            ]),
            false,
        )
        .unwrap();
        assert_eq!(s.values, vec![1.0, 4.0]);
        assert!(parse(&rs(&[]), false).is_none());
    }
}
