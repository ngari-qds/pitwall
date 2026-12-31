//! The crash-safe simulation journal.
//!
//! Every network side effect is preceded by a durable state change:
//!
//! ```text
//! queued ──claim──▶ sending ──POST ok──▶ sent ──result──▶ done
//!    ▲                 │                   │
//!    └──retryable──────┤                   └──error──▶ failed
//!                      └──crash──▶ orphaned (reconcile against BRAIN; never re-sent blindly)
//! ```
//!
//! A job left in `sending` after a crash may or may not have reached BRAIN, and resending it could
//! charge the quota twice. Recovery marks it `orphaned` so the reconciler can look for the alpha
//! first. A job in `sent` has a location and simply resumes polling.

use rusqlite::{OptionalExtension, Row, ToSql, params};
use serde::Serialize;

/// Where the send hold after stopping running simulations is kept (ms since the epoch).
const SEND_HOLD_KEY: &str = "queue.send_hold_until";
/// How long new sends wait after running simulations were stopped.
pub const STOP_HOLD_MS: i64 = 120_000;

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub batch_key: String,
    pub trial_ids: Vec<String>,
    /// The simulation request body(ies) as sent to BRAIN.
    pub request: serde_json::Value,
    pub priority: i64,
    pub state: String,
    pub location_url: Option<String>,
    pub attempts: u32,
    /// Unix ms before which the job should not be touched (retry backoff or next poll).
    pub not_before: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
    /// When the job last changed state (for an orphan: when it was found interrupted).
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    /// Jobs with a location: resume polling.
    pub resumed: Vec<Job>,
    /// Jobs interrupted mid-send: reconcile before deciding to resend.
    pub orphaned: Vec<Job>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueCounts {
    /// Jobs per state (a job is one request to BRAIN of up to ten simulations).
    pub queued: u32,
    pub sending: u32,
    pub sent: u32,
    pub orphaned: u32,
    pub done: u32,
    pub failed: u32,
    pub cancelled: u32,
    /// Simulations waiting to be sent (not counting held ones).
    pub sims_queued: u32,
    /// Simulations held because their campaign is paused.
    pub sims_held: u32,
    /// Simulations BRAIN is running for you now (sent, not finished).
    pub sims_running: u32,
}

/// What [`Store::retry_failed_jobs`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryReport {
    pub jobs: u32,
    /// Simulations BRAIN ran whose results are read again (no new simulation).
    pub reread: u32,
    /// Simulations BRAIN refused, sent again.
    pub resent: u32,
}

/// How many requests may be with BRAIN at once (each a single simulation or a multi-simulation of
/// up to ten). BRAIN allows 8 for your account in all, the website and the API together; 4 is the
/// default so the website keeps room.
pub const CONCURRENCY_DEFAULT: u32 = 4;
pub const CONCURRENCY_MAX: u32 = 8;
/// Without a GLB SuperAlpha, up to three regional SuperAlphas may run.
pub const SUPER_CONCURRENCY: u32 = 3;
pub const GLOBAL_SUPER_CONCURRENCY: u32 = 1;
/// A GLB SuperAlpha can run alongside one SuperAlpha from another region.
pub const REGIONAL_SUPER_WITH_GLOBAL: u32 = 1;
/// Region-agnostic alphas (region `ALL`): BRAIN runs at most 2 at once.
pub const AGNOSTIC_CONCURRENCY: u32 = 2;
/// Campaigns that may have simulations in the queue at once (the others wait their turn).
pub const LANES_DEFAULT: u32 = 1;
pub const LANES_MAX: u32 = 4;
const CONCURRENCY_KEY: &str = "queue.concurrency";
const SUPER_KEY: &str = "queue.concurrency.super";
const AGNOSTIC_KEY: &str = "queue.concurrency.agnostic";
const LANES_KEY: &str = "queue.lanes";
const BATCH_KEY: &str = "queue.batchSize";
const NOTICE_KEY: &str = "queue.noticeSharpe";
/// Simulations per batch (one BRAIN multi-simulation): BRAIN takes at most ten.
pub const BATCH_MAX: u32 = 10;
/// A finished batch is announced only when an alpha in it has at least this absolute Sharpe.
pub const NOTICE_SHARPE_DEFAULT: f64 = 1.58;
const AGENTS_KEY: &str = "queue.concurrency.agents";
const OBSERVED_KEY: &str = "queue.concurrency.observed";
const LAST_REFUSAL_KEY: &str = "queue.concurrency.refused_at";
/// After BRAIN refuses a send for its concurrent-simulation limit, the queue keeps to what was
/// free then (the website may be using the rest) for this long, then tries the setting again.
const OBSERVED_FOR_MS: i64 = 5 * 60_000;

/// Requests with BRAIN now, against the limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Concurrency {
    pub account_limit: u32,
    /// Your setting: requests at once.
    pub limit: u32,
    /// What the queue keeps to now: the setting, or less for a while after BRAIN said its limit
    /// was full (the website shares the same slots).
    pub effective: u32,
    pub super_limit: u32,
    pub global_super_limit: u32,
    pub regional_super_with_global_limit: u32,
    pub agnostic_limit: u32,
    pub in_flight: u32,
    pub super_in_flight: u32,
    pub global_super_in_flight: u32,
    pub agnostic_in_flight: u32,
    /// Campaigns that may simulate at once; the others wait for a turn.
    pub lanes: u32,
    /// Whether the agents may tune the setting (within BRAIN's limits).
    pub agents_tune: bool,
    /// When the lower cap after a refusal ends (ms), if one is in force.
    pub observed_until: Option<i64>,
    /// Simulations sent together as one batch (one BRAIN multi-simulation), 1 to 10. Each batch
    /// takes one of the requests at once above.
    pub batch_size: u32,
    /// A finished batch is announced only when an alpha in it has an absolute Sharpe above this.
    pub notice_sharpe: f64,
    /// Every BRAIN request waits this long still (BRAIN answered 429); filled in by the app.
    #[serde(default)]
    pub brain_paused_secs: Option<u64>,
}

struct InFlight {
    total: u32,
    super_alphas: u32,
    global_super: u32,
    agnostic: u32,
}

fn simulation_usage(conn: &rusqlite::Connection) -> Result<InFlight> {
    Ok(conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(batch_key LIKE 'Super|%'), 0),
                COALESCE(SUM(batch_key LIKE 'Super|%|GLB|%'), 0),
                COALESCE(SUM(batch_key LIKE 'Regular|%|ALL|%'), 0)
         FROM queue_job WHERE state IN ('sending', 'sent', 'orphaned')",
        [],
        |row| {
            Ok(InFlight {
                total: row.get(0)?,
                super_alphas: row.get(1)?,
                global_super: row.get(2)?,
                agnostic: row.get(3)?,
            })
        },
    )?)
}

/// The concurrency settings you choose; every way of simulating uses them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConcurrencySettings {
    pub limit: u32,
    pub super_limit: u32,
    pub agnostic_limit: u32,
    pub lanes: u32,
    pub agents_tune: bool,
    /// Simulations per batch (1 to 10); missing keeps the current one.
    #[serde(default)]
    pub batch_size: Option<u32>,
    /// The absolute Sharpe a finished batch must beat to be announced; missing keeps the current one.
    #[serde(default)]
    pub notice_sharpe: Option<f64>,
}

/// `not_before` of a job held while its campaign is paused: never due until released.
pub const HELD: i64 = i64::MAX;

const JOB_COLUMNS: &str =
    "id, batch_key, trial_ids_json, request_json, priority, state, location_url, attempts,
    not_before, last_error, created_at, updated_at";

const STOPPED_CAMPAIGN_TRIAL: &str = "SELECT 1 FROM json_each(queue_job.trial_ids_json) AS member
    JOIN trial_campaign tc ON tc.trial_id = member.value
    LEFT JOIN campaign c ON c.id = tc.campaign_id
    LEFT JOIN mission m ON m.id = c.mission_id
    WHERE c.id IS NULL OR c.status = 'stopped' OR c.deleted_at IS NOT NULL
       OR m.status = 'stopped' OR m.deleted_at IS NOT NULL";

const PAUSED_EXPERIMENT_TRIAL: &str = "SELECT 1 FROM json_each(queue_job.trial_ids_json) AS member
    JOIN trial t ON t.id = member.value
    JOIN meta pause ON pause.key = 'queue.pause.' || json_extract(t.capsule_json, '$.experimentId')";

fn job_row(r: &Row<'_>) -> rusqlite::Result<(Job, String, String)> {
    Ok((
        Job {
            id: r.get(0)?,
            batch_key: r.get(1)?,
            trial_ids: Vec::new(),
            request: serde_json::Value::Null,
            priority: r.get(4)?,
            state: r.get(5)?,
            location_url: r.get(6)?,
            attempts: r.get(7)?,
            not_before: r.get(8)?,
            last_error: r.get(9)?,
            created_at: r.get(10)?,
            updated_at: r.get(11)?,
        },
        r.get(2)?,
        r.get(3)?,
    ))
}

fn finish((mut job, trials, request): (Job, String, String)) -> Result<Job> {
    job.trial_ids = from_json(&trials)?;
    job.request = from_json(&request)?;
    Ok(job)
}

/// Longer than any single send (POST) takes; a job `sending` for longer was interrupted.
pub const SEND_TIMEOUT_MS: i64 = 120_000;

impl Store {
    /// Adds a job and marks its trials queued, atomically.
    pub fn enqueue(
        &self,
        batch_key: &str,
        trial_ids: &[String],
        request: &serde_json::Value,
        priority: i64,
    ) -> Result<String> {
        if trial_ids.is_empty() {
            return Err(StoreError::Invalid("a job needs at least one trial".into()));
        }
        let id = new_id();
        let now = now_ms();
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO queue_job (id, batch_key, trial_ids_json, request_json, priority, state, created_at,
                    updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?6)",
                params![id, batch_key, to_json(trial_ids)?, to_json(request)?, priority, now],
            )?;
            let blocked: bool = tx.query_row(
                &format!("SELECT EXISTS({STOPPED_CAMPAIGN_TRIAL}) FROM queue_job WHERE id = ?1"),
                [&id], |row| row.get(0),
            )?;
            if blocked {
                return Err(StoreError::Refused("simulation belongs to a stopped campaign".into()));
            }
            for t in trial_ids {
                let n = tx.execute(
                    "UPDATE trial SET state = 'queued', updated_at = ?2 WHERE id = ?1 AND state = 'planned'",
                    params![t, now],
                )?;
                if n == 0 {
                    return Err(StoreError::Invalid(format!("trial {t} is not a planned trial")));
                }
            }
            Ok(id)
        })
    }

    /// The concurrency limit set (default 4, between 1 and 8).
    pub fn concurrency_limit(&self) -> Result<u32> {
        Ok(self
            .meta(CONCURRENCY_KEY)?
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(CONCURRENCY_DEFAULT)
            .clamp(1, CONCURRENCY_MAX))
    }

    pub fn set_concurrency_limit(&self, n: u32) -> Result<()> {
        if !(1..=CONCURRENCY_MAX).contains(&n) {
            return Err(StoreError::Invalid(format!(
                "concurrency is between 1 and {CONCURRENCY_MAX} requests at once"
            )));
        }
        self.set_meta(CONCURRENCY_KEY, &n.to_string())
    }

    fn meta_u32(&self, key: &str, default: u32, max: u32) -> Result<u32> {
        Ok(self
            .meta(key)?
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(default)
            .clamp(1, max))
    }

    /// Sets every concurrency setting at once (each within BRAIN's limits).
    pub fn set_concurrency(&self, s: &ConcurrencySettings) -> Result<Concurrency> {
        let check = |n: u32, max: u32, what: &str| {
            if (1..=max).contains(&n) {
                Ok(())
            } else {
                Err(StoreError::Invalid(format!("{what} is between 1 and {max}")))
            }
        };
        check(s.limit, CONCURRENCY_MAX, "requests at once")?;
        check(s.super_limit, SUPER_CONCURRENCY, "SuperAlphas at once")?;
        check(
            s.agnostic_limit,
            AGNOSTIC_CONCURRENCY,
            "region-agnostic alphas at once",
        )?;
        check(s.lanes, LANES_MAX, "campaigns at once")?;
        self.set_meta(CONCURRENCY_KEY, &s.limit.to_string())?;
        self.set_meta(SUPER_KEY, &s.super_limit.to_string())?;
        self.set_meta(AGNOSTIC_KEY, &s.agnostic_limit.to_string())?;
        self.set_meta(LANES_KEY, &s.lanes.to_string())?;
        self.set_meta(AGENTS_KEY, if s.agents_tune { "true" } else { "false" })?;
        if let Some(b) = s.batch_size {
            check(b, BATCH_MAX, "simulations per batch")?;
            self.set_meta(BATCH_KEY, &b.to_string())?;
        }
        if let Some(n) = s.notice_sharpe {
            if !(0.0..=10.0).contains(&n) {
                return Err(StoreError::Invalid(
                    "the Sharpe to announce a batch is between 0 and 10".into(),
                ));
            }
            self.set_meta(NOTICE_KEY, &n.to_string())?;
        }
        // A new setting is tried as it is.
        self.set_meta(OBSERVED_KEY, "")?;
        self.concurrency()
    }

    /// BRAIN refused a send because its concurrent-simulation limit was full with `in_flight` of
    /// ours out: keep to that many for a while (the rest is in use elsewhere, such as the website).
    pub fn note_concurrency_refusal(&self, in_flight: u32) -> Result<()> {
        let cap = in_flight.max(1);
        self.set_meta(LAST_REFUSAL_KEY, &now_ms().to_string())?;
        self.set_meta(
            OBSERVED_KEY,
            &serde_json::json!({ "cap": cap, "until": now_ms() + OBSERVED_FOR_MS }).to_string(),
        )
    }

    /// When BRAIN last refused a send for its concurrency limit (ms), if ever.
    pub fn last_concurrency_refusal(&self) -> Result<Option<i64>> {
        Ok(self.meta(LAST_REFUSAL_KEY)?.and_then(|v| v.parse().ok()))
    }

    fn observed_cap(&self) -> Result<Option<(u32, i64)>> {
        let v = self.meta(OBSERVED_KEY)?;
        Ok(v.and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
            .and_then(|v| {
                let until = v.get("until")?.as_i64()?;
                let cap = v.get("cap")?.as_u64()? as u32;
                (until > now_ms()).then_some((cap, until))
            }))
    }

    /// Requests with BRAIN now (sending, sent, or interrupted while sending), and the limits.
    pub fn concurrency(&self) -> Result<Concurrency> {
        let limit = self.concurrency_limit()?;
        let usage = simulation_usage(&self.read())?;
        let observed = self.observed_cap()?;
        Ok(Concurrency {
            account_limit: CONCURRENCY_MAX,
            limit,
            effective: observed.map_or(limit, |(cap, _)| cap.min(limit)),
            super_limit: self
                .meta_u32(SUPER_KEY, SUPER_CONCURRENCY, SUPER_CONCURRENCY)?
                .min(limit),
            global_super_limit: GLOBAL_SUPER_CONCURRENCY,
            regional_super_with_global_limit: REGIONAL_SUPER_WITH_GLOBAL,
            agnostic_limit: self
                .meta_u32(AGNOSTIC_KEY, AGNOSTIC_CONCURRENCY, AGNOSTIC_CONCURRENCY)?
                .min(limit),
            in_flight: usage.total,
            super_in_flight: usage.super_alphas,
            global_super_in_flight: usage.global_super,
            agnostic_in_flight: usage.agnostic,
            lanes: self.meta_u32(LANES_KEY, LANES_DEFAULT, LANES_MAX)?,
            agents_tune: self.meta(AGENTS_KEY)?.as_deref() == Some("true"),
            observed_until: observed.map(|(_, until)| until),
            batch_size: self.batch_size()?,
            notice_sharpe: self.notice_sharpe()?,
            brain_paused_secs: None,
        })
    }

    /// Simulations sent together as one batch (one BRAIN multi-simulation), 1 to 10 (10 unless
    /// you chose otherwise). Every way of simulating cuts its work into batches of this size.
    pub fn batch_size(&self) -> Result<u32> {
        self.meta_u32(BATCH_KEY, BATCH_MAX, BATCH_MAX)
    }

    /// The absolute Sharpe an alpha in a finished batch must beat for the batch to be announced.
    pub fn notice_sharpe(&self) -> Result<f64> {
        Ok(self
            .meta(NOTICE_KEY)?
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(NOTICE_SHARPE_DEFAULT))
    }

    /// Splits a job into one job per simulation, back in the queue: when BRAIN refuses or fails a
    /// multi-simulation as a whole, each expression goes again on its own, so one bad expression
    /// does not take the others with it. Returns how many jobs were made.
    pub fn split_job(&self, job_id: &str, why: &str) -> Result<usize> {
        let job = self.job(job_id)?;
        let requests: Vec<serde_json::Value> = match &job.request {
            serde_json::Value::Array(a) => a.clone(),
            other => vec![other.clone()],
        };
        if requests.len() != job.trial_ids.len() || requests.len() < 2 {
            return Err(StoreError::Invalid(format!("job {job_id} cannot be split")));
        }
        let now = now_ms();
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE queue_job SET state = 'cancelled', last_error = ?2, updated_at = ?3
                 WHERE id = ?1 AND state IN ('sending', 'sent', 'orphaned')",
                params![job_id, format!("split into single simulations: {why}"), now],
            )?;
            if n == 0 {
                return Err(StoreError::Refused(format!("job {job_id} is not with BRAIN")));
            }
            let stopped: bool = tx.query_row(
                &format!("SELECT EXISTS({STOPPED_CAMPAIGN_TRIAL}) FROM queue_job WHERE id = ?1"),
                [job_id], |row| row.get(0),
            )?;
            if stopped {
                set_trials(tx, job_id, "cancelled", now)?;
                return Ok(0);
            }
            for (trial, request) in job.trial_ids.iter().zip(&requests) {
                tx.execute(
                    "INSERT INTO queue_job (id, batch_key, trial_ids_json, request_json, priority, state, created_at,
                        updated_at, not_before)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?6, ?6)",
                    params![
                        new_id(),
                        job.batch_key,
                        to_json(&vec![trial.clone()])?,
                        to_json(&vec![request.clone()])?,
                        job.priority,
                        now
                    ],
                )?;
                tx.execute(
                    "UPDATE trial SET state = 'queued', updated_at = ?2
                     WHERE id = ?1 AND state NOT IN ('done', 'failed', 'cancelled')",
                    params![trial, now],
                )?;
            }
            Ok(requests.len())
        })
    }

    /// Puts some of a finished job's simulations back in the queue, one job each (children BRAIN
    /// cancelled because a sibling failed, or refused for its concurrency limit).
    pub fn requeue_trials(&self, job: &Job, trials: &[(String, serde_json::Value)]) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            for (trial, request) in trials {
                let changed = tx.execute(
                    "INSERT INTO queue_job (id, batch_key, trial_ids_json, request_json, priority, state, created_at,
                        updated_at, not_before)
                     SELECT ?1, ?2, ?3, ?4, ?5, 'queued', ?6, ?6, ?6
                     WHERE NOT EXISTS (
                         SELECT 1 FROM trial_campaign tc LEFT JOIN campaign c ON c.id = tc.campaign_id
                         LEFT JOIN mission m ON m.id = c.mission_id
                         WHERE tc.trial_id = ?7 AND (c.id IS NULL OR c.status = 'stopped'
                           OR c.deleted_at IS NOT NULL OR m.status = 'stopped' OR m.deleted_at IS NOT NULL))",
                    params![
                        new_id(),
                        job.batch_key,
                        to_json(&vec![trial.clone()])?,
                        to_json(&vec![request.clone()])?,
                        job.priority,
                        now,
                        trial
                    ],
                )?;
                tx.execute(
                    "UPDATE trial SET state = ?3, updated_at = ?2
                     WHERE id = ?1 AND state NOT IN ('done', 'failed', 'cancelled')",
                    params![trial, now, if changed == 0 { "cancelled" } else { "queued" }],
                )?;
            }
            Ok(())
        })
    }

    /// Takes the highest-priority ready job and marks it `sending`. Call this *before* the POST.
    pub fn claim_next(&self, now: i64) -> Result<Option<Job>> {
        self.claim_next_within(now, true)
    }

    /// [`Store::claim_next`], skipping SuperAlpha jobs unless `allow_super` (their own limit is full).
    pub fn claim_next_within(&self, now: i64, allow_super: bool) -> Result<Option<Job>> {
        self.claim_next_limited(now, allow_super, true)
    }

    /// [`Store::claim_next`], skipping SuperAlpha and region-agnostic jobs whose own limits are full.
    pub fn claim_next_limited(
        &self,
        now: i64,
        allow_super: bool,
        allow_agnostic: bool,
    ) -> Result<Option<Job>> {
        self.tx(|tx| Self::claim_ready(tx, now, allow_super, allow_super, allow_agnostic))
    }

    /// Reserves an eligible slot and claims its job in the same transaction.
    pub fn claim_next_for_dispatch(&self, now: i64) -> Result<Option<Job>> {
        let limits = self.concurrency()?;
        if limits.in_flight >= limits.effective {
            return Ok(None);
        }
        self.tx(|tx| {
            let usage = simulation_usage(tx)?;
            if usage.total >= limits.effective {
                return Ok(None);
            }
            let regional = usage.super_alphas.saturating_sub(usage.global_super);
            let super_room = usage.super_alphas < limits.super_limit;
            let allow_regional = super_room
                && (usage.global_super == 0
                    || (usage.global_super == limits.global_super_limit
                        && regional < limits.regional_super_with_global_limit));
            let allow_global = super_room
                && usage.global_super < limits.global_super_limit
                && regional <= limits.regional_super_with_global_limit;
            Self::claim_ready(
                tx,
                now,
                allow_regional,
                allow_global,
                usage.agnostic < limits.agnostic_limit,
            )
        })
    }

    fn claim_ready(
        tx: &rusqlite::Transaction<'_>,
        now: i64,
        allow_regional_super: bool,
        allow_global_super: bool,
        allow_agnostic: bool,
    ) -> Result<Option<Job>> {
        let row = tx
            .query_row(
                    &format!(
                        "SELECT {JOB_COLUMNS} FROM queue_job WHERE state = 'queued' AND not_before <= ?1
                           AND (?2 OR batch_key NOT LIKE 'Super|%' OR batch_key LIKE 'Super|%|GLB|%')
                           AND (?3 OR batch_key NOT LIKE 'Super|%|GLB|%')
                           AND (?4 OR batch_key NOT LIKE 'Regular|%|ALL|%')
                           AND NOT EXISTS ({STOPPED_CAMPAIGN_TRIAL})
                           AND NOT EXISTS ({PAUSED_EXPERIMENT_TRIAL})
                         ORDER BY priority DESC, created_at, id LIMIT 1"
                    ),
                params![now, allow_regional_super, allow_global_super, allow_agnostic],
                job_row,
            )
            .optional()?;
        let Some(row) = row else { return Ok(None) };
        let mut job = finish(row)?;
        tx.execute(
            "UPDATE queue_job SET state = 'sending', attempts = attempts + 1, updated_at = ?2 WHERE id = ?1",
            params![job.id, now],
        )?;
        job.state = "sending".into();
        job.attempts += 1;
        Ok(Some(job))
    }

    /// Pauses or releases sends for a manual experiment, while allowing existing BRAIN calls to finish.
    pub fn pause_simulation_process(&self, experiment_id: &str, paused: bool) -> Result<()> {
        self.hold_simulation_process(experiment_id, paused.then_some("1"))
    }

    pub fn stop_simulation_process(&self, experiment_id: &str) -> Result<()> {
        self.hold_simulation_process(experiment_id, Some("stopped"))
    }

    fn hold_simulation_process(&self, experiment_id: &str, hold: Option<&str>) -> Result<()> {
        if experiment_id.is_empty() || experiment_id.len() > 64
            || !experiment_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(StoreError::Invalid("invalid simulation process ID".into()));
        }
        let key = format!("queue.pause.{experiment_id}");
        if let Some(value) = hold {
            self.set_meta(&key, value)?;
        } else {
            self.conn().execute("DELETE FROM meta WHERE key = ?1", [&key])?;
        }
        Ok(())
    }

    pub fn simulation_process_running_jobs(&self, experiment_id: &str) -> Result<Vec<String>> {
        let conn = self.read();
        let mut statement = conn.prepare(
            "SELECT id FROM queue_job WHERE state IN ('sending', 'sent') AND EXISTS (
                SELECT 1 FROM json_each(queue_job.trial_ids_json) AS member
                JOIN trial t ON t.id = member.value
                WHERE json_extract(t.capsule_json, '$.experimentId') = ?1
            )",
        )?;
        let rows = statement.query_map([experiment_id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The POST succeeded: record where to poll, and mark the trials running.
    pub fn mark_sent(&self, job_id: &str, location_url: &str, next_poll_at: i64) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE queue_job SET state = 'sent', location_url = ?2, not_before = ?3, last_error = NULL,
                    updated_at = ?4
                 WHERE id = ?1 AND state IN ('sending', 'orphaned')",
                params![job_id, location_url, next_poll_at, now],
            )?;
            if n == 0 {
                return Err(StoreError::Invalid(format!("job {job_id} was not being sent")));
            }
            set_trials(tx, job_id, "running", now)
        })
    }

    /// Polls due now.
    pub fn due_polls(&self, now: i64) -> Result<Vec<Job>> {
        self.jobs_where(
            "state = 'sent' AND not_before <= ?1 ORDER BY not_before, id",
            &[&now],
        )
    }

    /// The earliest time any job becomes ready, so a scheduler can sleep until then.
    pub fn next_wakeup(&self) -> Result<Option<i64>> {
        Ok(self.read().query_row(
            "SELECT MIN(not_before) FROM queue_job WHERE state IN ('queued', 'sent')",
            [],
            |r| r.get(0),
        )?)
    }

    pub fn reschedule_poll(&self, job_id: &str, next_poll_at: i64) -> Result<()> {
        self.conn().execute(
            // `updated_at` keeps when the job was sent: how long it has been with BRAIN.
            "UPDATE queue_job SET not_before = ?2 WHERE id = ?1 AND state = 'sent'",
            params![job_id, next_poll_at],
        )?;
        Ok(())
    }

    /// The simulation finished. Trial results are recorded separately with `set_trial_state`.
    pub fn finish_job(&self, job_id: &str) -> Result<()> {
        self.transition(job_id, "done", &["sent", "orphaned"], None, None)
    }

    /// A failure. `retry_at` puts the job back in the queue (for example after a 429 or a 5xx on the
    /// POST); `None` fails it and its unfinished trials for good.
    pub fn fail_job(&self, job_id: &str, error: &str, retry_at: Option<i64>) -> Result<()> {
        match retry_at {
            // Only a job that never reached BRAIN goes back in the queue; a sent one would be charged twice.
            Some(at) => self.transition(job_id, "queued", &["sending", "orphaned"], Some(error), Some(at)),
            None => self.transition(
                job_id,
                "failed",
                &["sending", "sent", "orphaned"],
                Some(error),
                None,
            ),
        }
    }

    /// Gives failed jobs another go without charging twice. A job BRAIN accepted (it has a
    /// location) goes back to `sent`, so its result is read again (BRAIN keeps finished
    /// simulations); a job BRAIN refused goes back to `queued` and is sent again (the driver fits
    /// its settings first). Their failed trials, and campaign candidates rejected only because the
    /// simulation failed, are reopened. `job_ids` empty means every failed job.
    pub fn retry_failed_jobs(&self, job_ids: &[String]) -> Result<RetryReport> {
        let now = now_ms();
        let failed = self.jobs_where("state = 'failed' ORDER BY created_at, id", &[])?;
        let mut report = RetryReport::default();
        self.tx(|tx| {
            for job in failed
                .iter()
                .filter(|j| job_ids.is_empty() || job_ids.contains(&j.id))
            {
                let (state, trial_state) = if job.location_url.is_some() {
                    ("sent", "running")
                } else {
                    ("queued", "queued")
                };
                let changed = tx.execute(
                    &format!("UPDATE queue_job SET state = ?2, not_before = ?3, last_error = NULL, updated_at = ?3
                     WHERE id = ?1 AND state = 'failed' AND NOT EXISTS ({STOPPED_CAMPAIGN_TRIAL})"),
                    params![job.id, state, now],
                )?;
                if changed == 0 {
                    continue;
                }
                if job.location_url.is_some() {
                    report.reread += job.trial_ids.len() as u32;
                } else {
                    report.resent += job.trial_ids.len() as u32;
                }
                for t in &job.trial_ids {
                    tx.execute(
                        "UPDATE trial SET state = ?2, error_json = NULL, updated_at = ?3
                         WHERE id = ?1 AND state = 'failed' AND alpha_id IS NULL",
                        params![t, trial_state, now],
                    )?;
                    tx.execute(
                        "UPDATE candidate SET stage = 'queued', reject_gate = NULL, updated_at = ?2
                         WHERE trial_id = ?1 AND stage = 'rejected' AND reject_gate = 'simulation'",
                        params![t, now],
                    )?;
                }
                report.jobs += 1;
            }
            Ok(())
        })?;
        Ok(report)
    }

    /// Cancels a job that has not been sent. A sent simulation cannot be recalled.
    pub fn cancel_job(&self, job_id: &str) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE queue_job SET state = 'cancelled', updated_at = ?2
                 WHERE id = ?1 AND state IN ('queued', 'orphaned')",
                params![job_id, now],
            )?;
            if n == 0 {
                return Err(StoreError::Refused(format!(
                    "job {job_id} is already with BRAIN or finished; it cannot be cancelled"
                )));
            }
            set_trials(tx, job_id, "cancelled", now)
        })
    }

    /// Run once at start-up, before any new work. A job left `sending` for longer than a send can
    /// take was interrupted; a younger one may belong to another process still sending it (the CLI
    /// and the app share the database) and is left alone.
    pub fn recover(&self) -> Result<Recovery> {
        self.orphan_stale_sends(now_ms())?;
        Ok(Recovery {
            resumed: self.jobs_where("state = 'sent' ORDER BY not_before, id", &[])?,
            orphaned: self.jobs_where("state = 'orphaned' ORDER BY created_at, id", &[])?,
        })
    }

    /// Marks jobs `sending` since before `now - SEND_TIMEOUT_MS` as orphaned (their sender stopped).
    /// Returns how many.
    pub fn orphan_stale_sends(&self, now: i64) -> Result<usize> {
        Ok(self.conn().execute(
            "UPDATE queue_job SET state = 'orphaned', updated_at = ?1,
                last_error = 'interrupted while sending; check BRAIN before resending'
             WHERE state = 'sending' AND updated_at <= ?2",
            params![now, now - SEND_TIMEOUT_MS],
        )?)
    }

    /// An orphaned job is not found at BRAIN yet: look again after `until`.
    pub fn defer_orphan(&self, job_id: &str, until: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE queue_job SET not_before = ?2 WHERE id = ?1 AND state = 'orphaned'",
            params![job_id, until],
        )?;
        Ok(())
    }

    /// An orphaned job did reach BRAIN: its trials take the alphas found for them; a trial with no
    /// alpha is failed (never resent, so it cannot be charged twice).
    pub fn resolve_orphan(&self, job_id: &str, outcomes: &[(String, Option<String>)]) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE queue_job SET state = 'done', last_error = 'reconciled after an interruption', updated_at = ?2
                 WHERE id = ?1 AND state = 'orphaned'",
                params![job_id, now],
            )?;
            if n == 0 {
                return Err(StoreError::Invalid(format!("job {job_id} is not orphaned")));
            }
            for (trial, alpha) in outcomes {
                match alpha {
                    Some(a) => tx.execute(
                        "UPDATE trial SET state = 'done', alpha_id = ?2, updated_at = ?3 WHERE id = ?1",
                        params![trial, a, now],
                    )?,
                    None => tx.execute(
                        "UPDATE trial SET state = 'failed', updated_at = ?2,
                            error_json = '{\"message\":\"interrupted while being sent; BRAIN has no result for it, so it was not resent\"}'
                         WHERE id = ?1",
                        params![trial, now],
                    )?,
                };
            }
            Ok(())
        })
    }

    /// An orphaned job's simulation was not found at BRAIN: send it again.
    pub fn requeue_orphan(&self, job_id: &str) -> Result<()> {
        let n = self.conn().execute(
            &format!("UPDATE queue_job SET state = 'queued', not_before = 0, updated_at = ?2
             WHERE id = ?1 AND state = 'orphaned' AND NOT EXISTS ({STOPPED_CAMPAIGN_TRIAL})"),
            params![job_id, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::Invalid(format!("job {job_id} is not orphaned")));
        }
        Ok(())
    }

    pub fn job(&self, job_id: &str) -> Result<Job> {
        let row = self
            .read()
            .query_row(
                &format!("SELECT {JOB_COLUMNS} FROM queue_job WHERE id = ?1"),
                [job_id],
                job_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("job {job_id}")))?;
        finish(row)
    }

    /// Takes a due poll for this process: pushes the job's next poll `hold_ms` ahead, so another
    /// process (the CLI and the app share the database) does not poll it at the same time.
    /// Returns false when the poll is not due or someone else took it.
    pub fn claim_poll(&self, job_id: &str, now: i64, hold_ms: i64) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE queue_job SET not_before = ?3, updated_at = ?2
             WHERE id = ?1 AND state = 'sent' AND not_before <= ?2",
            params![job_id, now, now + hold_ms],
        )?;
        Ok(n == 1)
    }

    /// Recent jobs, newest first, optionally only in some states.
    pub fn jobs(&self, states: &[&str], limit: u32) -> Result<Vec<Job>> {
        let filter = if states.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = states
                .iter()
                .map(|s| format!("'{}'", s.replace('\'', "''")))
                .collect();
            format!(" WHERE state IN ({})", list.join(", "))
        };
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {JOB_COLUMNS} FROM queue_job{filter} ORDER BY created_at DESC, id LIMIT ?1"
        ))?;
        let rows = stmt
            .query_map([limit], job_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(finish).collect()
    }

    pub fn queue_counts(&self) -> Result<QueueCounts> {
        let conn = self.read();
        let mut stmt = conn.prepare("SELECT state, COUNT(*) FROM queue_job GROUP BY state")?;
        let mut counts = QueueCounts::default();
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?;
        for row in rows {
            let (state, n) = row?;
            match state.as_str() {
                "queued" => counts.queued = n,
                "sending" => counts.sending = n,
                "sent" => counts.sent = n,
                "orphaned" => counts.orphaned = n,
                "done" => counts.done = n,
                "failed" => counts.failed = n,
                "cancelled" => counts.cancelled = n,
                _ => {}
            }
        }
        let (queued, held, running): (u32, u32, u32) = conn.query_row(
            &format!("SELECT
                COALESCE(SUM(CASE WHEN state = 'queued' AND NOT held THEN n END), 0),
                COALESCE(SUM(CASE WHEN state = 'queued' AND held THEN n END), 0),
                COALESCE(SUM(CASE WHEN state IN ('sending', 'sent') THEN n END), 0)
             FROM (
                SELECT state, json_array_length(trial_ids_json) AS n,
                    CASE WHEN state = 'queued' THEN not_before >= ?1 OR EXISTS ({PAUSED_EXPERIMENT_TRIAL}) ELSE 0 END AS held
                FROM queue_job WHERE state IN ('queued', 'sending', 'sent')
             )"),
            [HELD],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        counts.sims_queued = queued;
        counts.sims_held = held;
        counts.sims_running = running;
        Ok(counts)
    }

    /// Queue jobs (in `states`) holding any of a campaign's simulations.
    pub fn campaign_jobs(&self, campaign_id: &str, states: &[&str]) -> Result<Vec<String>> {
        let list: Vec<String> = states
            .iter()
            .map(|s| format!("'{}'", s.replace('\'', "''")))
            .collect();
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT DISTINCT j.id FROM queue_job j, json_each(j.trial_ids_json) t
             JOIN trial_campaign tc ON tc.trial_id = t.value
             WHERE tc.campaign_id = ?1 AND j.state IN ({})",
            list.join(", ")
        ))?;
        let rows = stmt
            .query_map([campaign_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Holds (or releases) a campaign's queued jobs, so nothing of a paused campaign is sent.
    /// Returns how many jobs changed.
    pub fn hold_campaign_jobs(&self, campaign_id: &str, hold: bool) -> Result<usize> {
        let jobs = self.campaign_jobs(campaign_id, &["queued"])?;
        let now = now_ms();
        let mut n = 0;
        for j in jobs {
            n += self.conn().execute(
                "UPDATE queue_job SET not_before = ?2, updated_at = ?3 WHERE id = ?1 AND state = 'queued'",
                params![j, if hold { HELD } else { 0 }, now],
            )?;
        }
        Ok(n)
    }

    /// Cancels a campaign's jobs not yet sent. Returns how many.
    pub fn cancel_campaign_jobs(&self, campaign_id: &str) -> Result<usize> {
        self.tx(|tx| {
            let mut stmt = tx.prepare(
                "UPDATE queue_job SET state = 'cancelled', updated_at = ?2
                 WHERE state IN ('queued', 'orphaned') AND EXISTS (
                     SELECT 1 FROM json_each(queue_job.trial_ids_json) member
                     JOIN trial_campaign tc ON tc.trial_id = member.value
                     WHERE tc.campaign_id = ?1)
                 RETURNING id",
            )?;
            let jobs = stmt.query_map(params![campaign_id, now_ms()], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            drop(stmt);
            for job in &jobs {
                set_trials(tx, job, "cancelled", now_ms())?;
            }
            Ok(jobs.len())
        })
    }

    /// Stops following a job BRAIN is already running: it is marked cancelled here and its result,
    /// if BRAIN finishes it, is not collected. The simulation was already charged.
    /// New simulations are not sent before `until` (ms): after running ones were stopped, BRAIN
    /// needs a moment to free their slots, and sending at once would be refused or count twice.
    pub fn hold_sends(&self, until: i64) -> Result<()> {
        self.set_meta(SEND_HOLD_KEY, &until.to_string())
    }

    /// When new sends may start again, if they are held now.
    pub fn sends_held_until(&self) -> Result<Option<i64>> {
        Ok(self
            .meta(SEND_HOLD_KEY)?
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|t| *t > now_ms()))
    }

    /// Lets new sends go at once (you chose not to wait).
    pub fn release_sends(&self) -> Result<()> {
        self.set_meta(SEND_HOLD_KEY, "0")
    }

    pub fn abandon_job(&self, job_id: &str) -> Result<()> {
        self.stop_job(job_id, "stopped following; BRAIN may still finish it")
    }

    /// Stops a job in any unfinished state, with what happened to it on BRAIN's side.
    pub fn stop_job(&self, job_id: &str, note: &str) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE queue_job SET state = 'cancelled', last_error = ?3, updated_at = ?2
                 WHERE id = ?1 AND state IN ('queued', 'orphaned', 'sending', 'sent')",
                params![job_id, now, note],
            )?;
            if n == 0 {
                return Err(StoreError::Refused(format!("job {job_id} has already finished")));
            }
            set_trials(tx, job_id, "cancelled", now)
        })
    }

    fn jobs_where(&self, clause: &str, args: &[&dyn ToSql]) -> Result<Vec<Job>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!("SELECT {JOB_COLUMNS} FROM queue_job WHERE {clause}"))?;
        let rows = stmt
            .query_map(args, job_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(finish).collect()
    }

    fn transition(
        &self,
        job_id: &str,
        state: &str,
        from: &[&str],
        error: Option<&str>,
        not_before: Option<i64>,
    ) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            let current: String = tx
                .query_row("SELECT state FROM queue_job WHERE id = ?1", [job_id], |r| {
                    r.get(0)
                })
                .optional()?
                .ok_or_else(|| StoreError::NotFound(format!("job {job_id}")))?;
            if !from.contains(&current.as_str()) {
                return Err(StoreError::Refused(format!(
                    "job {job_id} cannot go from {current} to {state}"
                )));
            }
            let state = if state == "queued" && tx.query_row(
                &format!("SELECT EXISTS({STOPPED_CAMPAIGN_TRIAL}) FROM queue_job WHERE id = ?1"),
                [job_id], |row| row.get(0),
            )? { "cancelled" } else { state };
            tx.execute(
                "UPDATE queue_job SET state = ?2, last_error = COALESCE(?3, last_error),
                    not_before = COALESCE(?4, not_before), updated_at = ?5
                 WHERE id = ?1",
                params![job_id, state, error, not_before, now],
            )?;
            match state {
                "queued" => set_trials(tx, job_id, "queued", now),
                "failed" => set_trials(tx, job_id, "failed", now),
                "cancelled" => set_trials(tx, job_id, "cancelled", now),
                _ => Ok(()),
            }
        })
    }
}

/// Moves the job's unfinished trials to `state`.
fn set_trials(tx: &rusqlite::Transaction<'_>, job_id: &str, state: &str, now: i64) -> Result<()> {
    let ids: String = tx.query_row(
        "SELECT trial_ids_json FROM queue_job WHERE id = ?1",
        [job_id],
        |r| r.get(0),
    )?;
    for t in from_json::<Vec<String>>(&ids)? {
        tx.execute(
            "UPDATE trial SET state = ?2, updated_at = ?3
             WHERE id = ?1 AND state NOT IN ('done', 'failed', 'cancelled')",
            params![t, state, now],
        )?;
    }
    Ok(())
}
