//! Operational logs: every BRAIN call (for the API-citizenship dashboard) and every AI call (so you
//! can inspect exactly what left the machine).

use std::sync::Mutex;

use pw_brain::{CallRecord, Observer};
use rusqlite::params;
use serde::Serialize;

use crate::{Result, Store, now_ms};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiCall {
    pub ts: i64,
    pub method: String,
    /// The endpoint template, never a concrete URL: `/alphas/{id}`, not an alpha id.
    pub path_template: String,
    pub status: Option<u16>,
    pub latency_ms: i64,
    pub rl_day_remaining: Option<u32>,
    pub rl_min_remaining: Option<u32>,
    pub rl_sec_remaining: Option<u32>,
    /// What BRAIN answered, in short (its message for an error, "still processing"…).
    pub detail: Option<String>,
}

impl From<&CallRecord> for ApiCall {
    fn from(c: &CallRecord) -> Self {
        Self {
            ts: now_ms(),
            method: c.method.to_string(),
            path_template: c.endpoint.to_string(),
            status: c.status,
            latency_ms: i64::try_from(c.latency.as_millis()).unwrap_or(i64::MAX),
            rl_day_remaining: c.limits.daily_remaining,
            rl_min_remaining: c.limits.minute_remaining,
            rl_sec_remaining: c.limits.second_remaining,
            detail: c.detail.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCall {
    pub provider: String,
    pub model: String,
    /// Which feature made the call, for example `"explain-alpha"`.
    pub feature: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cost_estimate: Option<f64>,
    pub privacy_mode: String,
    /// The start of what was sent, for the transmission log.
    pub payload_preview: Option<String>,
    /// The start of what came back, or why the request failed.
    pub response_preview: Option<String>,
    /// The provider answered.
    pub ok: bool,
}

/// Per-endpoint call statistics over a time window.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointStats {
    pub method: String,
    pub path_template: String,
    pub calls: i64,
    pub errors: i64,
    pub rate_limited: i64,
    pub mean_latency_ms: f64,
}

impl Store {
    pub fn log_api_calls(&self, calls: &[ApiCall]) -> Result<()> {
        if calls.is_empty() {
            return Ok(());
        }
        self.tx(|tx| {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO api_call_log (ts, method, path_template, status, latency_ms, rl_day_remaining,
                    rl_min_remaining, rl_sec_remaining, detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for c in calls {
                stmt.execute(params![
                    c.ts,
                    c.method,
                    c.path_template,
                    c.status,
                    c.latency_ms,
                    c.rl_day_remaining,
                    c.rl_min_remaining,
                    c.rl_sec_remaining,
                    c.detail
                ])?;
            }
            Ok(())
        })
    }

    pub fn api_stats_since(&self, since_ms: i64) -> Result<Vec<EndpointStats>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT method, path_template, COUNT(*),
                    COALESCE(SUM(status IS NULL OR status >= 400), 0),
                    COALESCE(SUM(status = 429), 0),
                    AVG(latency_ms)
             FROM api_call_log WHERE ts >= ?1
             GROUP BY method, path_template ORDER BY COUNT(*) DESC",
        )?;
        let rows = stmt
            .query_map([since_ms], |r| {
                Ok(EndpointStats {
                    method: r.get(0)?,
                    path_template: r.get(1)?,
                    calls: r.get(2)?,
                    errors: r.get(3)?,
                    rate_limited: r.get(4)?,
                    mean_latency_ms: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The most recent daily-quota figure BRAIN reported, with when it was reported (Unix ms).
    pub fn last_reported_quota(&self) -> Result<Option<(u32, i64)>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .read()
            .query_row(
                "SELECT rl_day_remaining, ts FROM api_call_log WHERE rl_day_remaining IS NOT NULL
                 ORDER BY ts DESC, id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Deletes call-log rows older than `before_ms`. Returns how many were removed.
    pub fn prune_api_log(&self, before_ms: i64) -> Result<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM api_call_log WHERE ts < ?1", [before_ms])?)
    }

    pub fn log_ai_call(&self, c: &AiCall) -> Result<()> {
        self.conn().execute(
            "INSERT INTO ai_call_log (ts, provider, model, feature, input_tokens, output_tokens, cache_read_tokens,
                cost_estimate, privacy_mode, payload_preview, response_preview, ok)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                now_ms(),
                c.provider,
                c.model,
                c.feature,
                c.input_tokens,
                c.output_tokens,
                c.cache_read_tokens,
                c.cost_estimate,
                c.privacy_mode,
                c.payload_preview,
                c.response_preview,
                c.ok
            ],
        )?;
        Ok(())
    }
}

/// What one provider's model used over a window: calls, how many failed or hit a rate limit, and the
/// tokens sent and received — for the usage meter (free keys run out quietly otherwise).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiUsage {
    pub provider: String,
    pub model: String,
    pub calls: i64,
    pub failures: i64,
    /// Failures that read as a rate limit or quota (HTTP 429, "rate", "quota").
    pub rate_limited: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub last_ts: i64,
}

impl Store {
    /// AI usage per provider and model since `since_ms`, the busiest first.
    pub fn ai_usage_since(&self, since_ms: i64) -> Result<Vec<AiUsage>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT provider, model, COUNT(*),
                    SUM(CASE WHEN ok THEN 0 ELSE 1 END),
                    SUM(CASE WHEN NOT ok AND (lower(coalesce(response_preview, '')) LIKE '%rate%'
                                           OR lower(coalesce(response_preview, '')) LIKE '%quota%'
                                           OR coalesce(response_preview, '') LIKE '%429%') THEN 1 ELSE 0 END),
                    coalesce(SUM(input_tokens), 0), coalesce(SUM(output_tokens), 0), MAX(ts)
             FROM ai_call_log WHERE ts >= ?1
             GROUP BY provider, model
             ORDER BY COUNT(*) DESC, provider, model",
        )?;
        let rows = stmt
            .query_map([since_ms], |r| {
                Ok(AiUsage {
                    provider: r.get(0)?,
                    model: r.get(1)?,
                    calls: r.get(2)?,
                    failures: r.get(3)?,
                    rate_limited: r.get(4)?,
                    input_tokens: r.get(5)?,
                    output_tokens: r.get(6)?,
                    last_ts: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// One row of the AI transmission log.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCallRow {
    pub id: i64,
    pub ts: i64,
    #[serde(flatten)]
    pub call: AiCall,
}

impl Store {
    /// The latest AI calls, newest first.
    pub fn ai_calls(&self, limit: u32) -> Result<Vec<AiCallRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, ts, provider, model, feature, input_tokens, output_tokens, cache_read_tokens, cost_estimate,
                    privacy_mode, payload_preview, response_preview, ok
             FROM ai_call_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit], |r| {
                Ok(AiCallRow {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    call: AiCall {
                        provider: r.get(2)?,
                        model: r.get(3)?,
                        feature: r.get(4)?,
                        input_tokens: r.get(5)?,
                        output_tokens: r.get(6)?,
                        cache_read_tokens: r.get(7)?,
                        cost_estimate: r.get(8)?,
                        privacy_mode: r.get(9)?,
                        payload_preview: r.get(10)?,
                        response_preview: r.get(11)?,
                        ok: r.get(12)?,
                    },
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// A page of the API log and the sources it can be filtered by.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiLogPage {
    pub rows: Vec<ApiLogRow>,
    pub sources: Vec<String>,
}

/// One line of the API log: a BRAIN call or an AI provider's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiLogRow {
    pub ts: i64,
    /// `brain`, or the AI provider's id.
    pub source: String,
    /// `brain` or `ai`.
    pub kind: String,
    /// The endpoint (`GET /alphas/{id}`) or the AI feature and model.
    pub what: String,
    /// The HTTP status for BRAIN; none for AI.
    pub status: Option<u16>,
    pub ok: bool,
    pub latency_ms: Option<i64>,
    /// Tokens in and out (AI).
    pub tokens: Option<i64>,
    /// What was sent (AI: the start of it).
    pub sent: Option<String>,
    /// What came back, in short.
    pub response: Option<String>,
}

impl Store {
    /// The API log, newest first: BRAIN's calls and every AI provider's, or one source (`brain`,
    /// `ai` for every AI provider, or a provider's id), optionally only failures.
    pub fn api_log(&self, source: Option<&str>, failures_only: bool, limit: u32) -> Result<Vec<ApiLogRow>> {
        let limit = limit.clamp(1, 2_000);
        let mut out = Vec::new();
        let want_brain = matches!(source, None | Some("brain"));
        let want_ai = source != Some("brain");
        let conn = self.read();
        if want_brain {
            let mut stmt = conn.prepare(
                "SELECT ts, method, path_template, status, latency_ms, detail FROM api_call_log
                 WHERE (?1 = 0 OR status IS NULL OR status >= 400) ORDER BY ts DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![failures_only, limit], |r| {
                let status: Option<u16> = r.get(3)?;
                Ok(ApiLogRow {
                    ts: r.get(0)?,
                    source: "brain".into(),
                    kind: "brain".into(),
                    what: format!("{} {}", r.get::<_, String>(1)?, r.get::<_, String>(2)?),
                    ok: status.is_some_and(|s| s < 400),
                    status,
                    latency_ms: r.get(4)?,
                    tokens: None,
                    sent: None,
                    response: r.get(5)?,
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }
        if want_ai {
            let provider = source.filter(|s| *s != "ai");
            let mut stmt = conn.prepare(
                "SELECT ts, provider, model, feature, input_tokens + output_tokens, payload_preview, response_preview, ok
                 FROM ai_call_log WHERE (?1 IS NULL OR provider = ?1) AND (?2 = 0 OR ok = 0)
                 ORDER BY ts DESC LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![provider, failures_only, limit], |r| {
                Ok(ApiLogRow {
                    ts: r.get(0)?,
                    source: r.get(1)?,
                    kind: "ai".into(),
                    what: format!("{} · {}", r.get::<_, String>(3)?, r.get::<_, String>(2)?),
                    status: None,
                    ok: r.get(7)?,
                    latency_ms: None,
                    tokens: r.get(4)?,
                    sent: r.get(5)?,
                    response: r.get(6)?,
                })
            })?;
            for row in rows {
                out.push(row?);
            }
        }
        out.sort_by_key(|r| std::cmp::Reverse(r.ts));
        out.truncate(limit as usize);
        Ok(out)
    }

    /// The sources the API log has: `brain` and each AI provider that was called.
    pub fn api_log_sources(&self) -> Result<Vec<String>> {
        let conn = self.read();
        let mut out = vec!["brain".to_string()];
        let mut stmt = conn.prepare("SELECT DISTINCT provider FROM ai_call_log ORDER BY provider")?;
        for p in stmt.query_map([], |r| r.get::<_, String>(0))? {
            out.push(p?);
        }
        Ok(out)
    }
}

/// A BRAIN client observer that buffers calls in memory; [`flush`](Self::flush) writes them in one
/// transaction. Observers run on the request path, so they must not touch the disk themselves.
#[derive(Debug, Default)]
pub struct ApiCallBuffer {
    pending: Mutex<Vec<ApiCall>>,
}

impl ApiCallBuffer {
    pub fn flush(&self, store: &Store) -> Result<usize> {
        let calls = std::mem::take(
            &mut *self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        store.log_api_calls(&calls)?;
        Ok(calls.len())
    }

    pub fn len(&self) -> usize {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Observer for ApiCallBuffer {
    fn on_call(&self, call: &CallRecord) {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(ApiCall::from(call));
    }
}
