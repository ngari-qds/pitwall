//! # pw-governor: being a good BRAIN API citizen
//!
//! One governor per account, shared by every front door (app, CLI, Python, MCP). It enforces the rules in
//! `docs/BRAIN-API.md` §4:
//!
//! - **Daily quota.** Tracks BRAIN's `X-Ratelimit-*` headers and refuses automated work that would dip
//!   into a reserve kept for your own manual simulations (default 10%).
//! - **Request pacing.** Honours the per-minute and per-second headers, and never exceeds a local
//!   ceiling even when BRAIN sends no headers.
//! - **Concurrency.** Caps in-flight simulation batches below the platform maximum.
//! - **Circuit breaker.** Repeated server errors pause traffic instead of retrying in a tight loop.
//!
//! - **Rate-limit pause.** When BRAIN answers 429 (a rate limit, not the concurrency limit), every
//!   request from every front door waits until the time BRAIN recommended (`Retry-After`), and the
//!   wait doubles if BRAIN answers 429 again soon after (at most [`MAX_HOLD`]). Signing in is exempt.
//!
//! Deferring work that BRAIN asked to come back to in an hour is the queue's job.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use pw_brain::{CallRecord, Observer, RateLimits};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// The longest every request is held after repeated rate limits.
pub const MAX_HOLD: Duration = Duration::from_secs(15 * 60);
/// The wait after a 429 that names no time.
pub const DEFAULT_HOLD: Duration = Duration::from_secs(30);
/// Rate limits further apart than this start the backoff over.
const LIMIT_MEMORY: Duration = Duration::from_secs(20 * 60);

#[derive(Debug, Clone, PartialEq)]
pub struct GovernorConfig {
    /// Fraction of the daily quota that automated work may not use (kept for manual research).
    pub reserve_fraction: f64,
    /// Maximum in-flight simulation requests (a multi-simulation counts once).
    pub max_concurrent: usize,
    /// Local ceiling on requests per second, applied even when BRAIN sends no rate headers.
    pub max_requests_per_second: f64,
    /// Requests to keep in hand in BRAIN's per-minute window before pausing.
    pub minute_margin: u32,
    /// Consecutive server errors that open the circuit breaker.
    pub breaker_threshold: u32,
    pub breaker_cooldown: Duration,
}

impl Default for GovernorConfig {
    fn default() -> Self {
        Self {
            reserve_fraction: 0.10,
            max_concurrent: 2,
            max_requests_per_second: 4.0,
            minute_margin: 1,
            breaker_threshold: 5,
            breaker_cooldown: Duration::from_secs(60),
        }
    }
}

/// Who wants the simulations: you, at the keyboard, or automation working on your behalf.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Manual,
    Automated,
}

/// Why simulations cannot be reserved right now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Refusal {
    /// The daily quota is used up until the reset.
    QuotaExhausted { resets_in_secs: Option<u64> },
    /// Automated work would dip into the manual reserve. `available` is what automation may still use.
    ReserveProtected { available: u32 },
    /// Recent server errors; traffic resumes after the cooldown.
    CircuitOpen { retry_in_secs: u64 },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::QuotaExhausted { .. } => write!(f, "daily simulation quota is used up"),
            Refusal::ReserveProtected { available } => {
                write!(
                    f,
                    "only {available} simulations are left for automation; the rest is your manual reserve"
                )
            }
            Refusal::CircuitOpen { retry_in_secs } => {
                write!(f, "BRAIN is returning errors; pausing for {retry_in_secs} s")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// What the UI's quota meter shows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct QuotaView {
    pub limit: Option<u32>,
    pub remaining: Option<u32>,
    /// Simulations reserved by work that has not reached BRAIN yet.
    pub reserved: u32,
    pub resets_in_secs: Option<u64>,
    pub reserve_floor: Option<u32>,
    /// Every BRAIN request waits this long still: BRAIN answered 429 and asked to come back later.
    pub paused_secs: Option<u64>,
    /// Rate limits in a row (the wait doubles with each).
    pub rate_limits: u32,
}

#[derive(Debug)]
struct State {
    daily_limit: Option<u32>,
    daily_remaining: Option<u32>,
    daily_reset_at: Option<Instant>,
    minute_remaining: Option<u32>,
    minute_reset_at: Option<Instant>,
    second_remaining: Option<u32>,
    second_reset_at: Option<Instant>,
    reserved: u32,
    consecutive_errors: u32,
    open_until: Option<Instant>,
    next_request_at: Instant,
    /// Every request waits until then (BRAIN answered 429).
    hold_until: Option<Instant>,
    /// Rate limits in a row, and when the last one came.
    limits_in_a_row: u32,
    last_limit_at: Option<Instant>,
}

/// The governor. Share it as `Arc<Governor>`; it also implements [`Observer`] for the BRAIN client.
#[derive(Debug)]
pub struct Governor {
    cfg: GovernorConfig,
    state: Mutex<State>,
    slots: Arc<Semaphore>,
}

impl Governor {
    pub fn new(cfg: GovernorConfig) -> Arc<Self> {
        let slots = Arc::new(Semaphore::new(cfg.max_concurrent.max(1)));
        Arc::new(Self {
            cfg,
            slots,
            state: Mutex::new(State {
                daily_limit: None,
                daily_remaining: None,
                daily_reset_at: None,
                minute_remaining: None,
                minute_reset_at: None,
                second_remaining: None,
                second_reset_at: None,
                reserved: 0,
                consecutive_errors: 0,
                open_until: None,
                next_request_at: Instant::now(),
                hold_until: None,
                limits_in_a_row: 0,
                last_limit_at: None,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Updates limits and the breaker from one finished call.
    pub fn observe(&self, limits: &RateLimits, status: Option<u16>) {
        let now = Instant::now();
        let mut s = self.lock();
        if let Some(l) = limits.daily_limit {
            s.daily_limit = Some(l);
        }
        if let Some(r) = limits.daily_remaining {
            s.daily_remaining = Some(r);
        }
        if let Some(secs) = limits.daily_reset_secs {
            s.daily_reset_at = Some(now + Duration::from_secs(secs));
        }
        if let Some(r) = limits.minute_remaining {
            if s.minute_remaining.is_none() || s.minute_reset_at.is_none_or(|t| t <= now) {
                s.minute_reset_at = Some(now + Duration::from_secs(60));
            }
            s.minute_remaining = Some(r);
        }
        if let Some(r) = limits.second_remaining {
            if s.second_reset_at.is_none_or(|t| t <= now) {
                s.second_reset_at = Some(now + Duration::from_secs(1));
            }
            s.second_remaining = Some(r);
        }
        match status {
            Some(code) if code >= 500 => {
                s.consecutive_errors += 1;
                if s.consecutive_errors >= self.cfg.breaker_threshold {
                    s.open_until = Some(now + self.cfg.breaker_cooldown);
                }
            }
            None => {} // transport failure: not counted, the network may just be down
            Some(429) => {}
            Some(_) => {
                s.consecutive_errors = 0;
                s.open_until = None;
                // A request that went out after the pause ended and was answered: the backoff
                // starts over.
                if s.hold_until.is_none_or(|t| t <= now) {
                    s.limits_in_a_row = 0;
                }
            }
        }
    }

    /// BRAIN answered 429: every request waits until the time it recommended, doubled for each
    /// rate limit in a row (at most [`MAX_HOLD`]). Returns the wait.
    pub fn rate_limited(&self, retry_after: Option<Duration>) -> Duration {
        let now = Instant::now();
        let mut s = self.lock();
        if s.last_limit_at
            .is_some_and(|t| now.duration_since(t) > LIMIT_MEMORY)
        {
            s.limits_in_a_row = 0;
        }
        // Requests already in flight when the pause began answer 429 too; they are one event.
        let already_holding = s.hold_until.is_some_and(|t| t > now);
        if !already_holding {
            s.limits_in_a_row = s.limits_in_a_row.saturating_add(1);
        }
        s.last_limit_at = Some(now);
        let base = retry_after.unwrap_or(DEFAULT_HOLD).max(Duration::from_secs(1));
        let factor = 1u32 << s.limits_in_a_row.saturating_sub(1).min(6);
        let wait = (base * factor).min(MAX_HOLD).max(base.min(MAX_HOLD));
        let until = now + wait;
        s.hold_until = Some(s.hold_until.map_or(until, |t| t.max(until)));
        s.hold_until.map_or(wait, |t| t.saturating_duration_since(now))
    }

    /// How long every request must still wait after a rate limit (`None` when none).
    pub fn held_for(&self) -> Option<Duration> {
        let now = Instant::now();
        self.lock()
            .hold_until
            .filter(|t| *t > now)
            .map(|t| t.duration_since(now))
    }

    pub fn quota(&self) -> QuotaView {
        let s = self.lock();
        let now = Instant::now();
        QuotaView {
            limit: s.daily_limit,
            remaining: s.daily_remaining,
            reserved: s.reserved,
            resets_in_secs: s
                .daily_reset_at
                .map(|t| t.saturating_duration_since(now).as_secs()),
            reserve_floor: s.daily_limit.map(|l| self.reserve_floor(l)),
            paused_secs: s
                .hold_until
                .filter(|t| *t > now)
                .map(|t| t.duration_since(now).as_secs().max(1)),
            rate_limits: s.limits_in_a_row,
        }
    }

    fn reserve_floor(&self, limit: u32) -> u32 {
        (f64::from(limit) * self.cfg.reserve_fraction.clamp(0.0, 1.0)).ceil() as u32
    }

    /// Reserves `n` simulations from today's quota. The reservation is released when dropped unless
    /// [`Reservation::sent`] is called after BRAIN accepted the request.
    pub fn reserve(self: &Arc<Self>, n: u32, priority: Priority) -> Result<Reservation, Refusal> {
        let now = Instant::now();
        let mut s = self.lock();
        if let Some(until) = s.open_until
            && until > now
        {
            return Err(Refusal::CircuitOpen {
                retry_in_secs: until.duration_since(now).as_secs().max(1),
            });
        }
        if let Some(remaining) = s.daily_remaining {
            let free = remaining.saturating_sub(s.reserved);
            if free < n {
                return Err(Refusal::QuotaExhausted {
                    resets_in_secs: s
                        .daily_reset_at
                        .map(|t| t.saturating_duration_since(now).as_secs()),
                });
            }
            if priority == Priority::Automated
                && let Some(limit) = s.daily_limit
            {
                let floor = self.reserve_floor(limit);
                let available = free.saturating_sub(floor);
                if available < n {
                    return Err(Refusal::ReserveProtected { available });
                }
            }
        }
        s.reserved += n;
        Ok(Reservation {
            governor: Arc::clone(self),
            n,
            settled: false,
        })
    }

    /// Waits for a concurrency slot for one simulation request (single or multi).
    pub async fn slot(&self) -> OwnedSemaphorePermit {
        // The semaphore is never closed, so acquisition cannot fail.
        match Arc::clone(&self.slots).acquire_owned().await {
            Ok(p) => p,
            Err(_) => unreachable!("governor semaphore is never closed"),
        }
    }

    /// Waits until a request may be sent: local pacing, BRAIN's per-second and per-minute windows, and
    /// the circuit breaker. Call before every request.
    pub async fn pace(&self) {
        loop {
            let wait = {
                let now = Instant::now();
                let mut s = self.lock();
                let mut until = s.next_request_at;
                if let Some(t) = s.open_until {
                    until = until.max(t);
                }
                if let Some(t) = s.hold_until {
                    until = until.max(t);
                }
                if s.second_remaining == Some(0)
                    && let Some(t) = s.second_reset_at
                {
                    until = until.max(t);
                }
                if s.minute_remaining.is_some_and(|r| r <= self.cfg.minute_margin)
                    && let Some(t) = s.minute_reset_at
                {
                    until = until.max(t);
                }
                if until <= now {
                    let interval = Duration::from_secs_f64(1.0 / self.cfg.max_requests_per_second.max(0.01));
                    s.next_request_at = now + interval;
                    // Windows are refreshed by the next response's headers; until then assume one used.
                    if let Some(r) = s.second_remaining.as_mut() {
                        *r = r.saturating_sub(1);
                    }
                    if let Some(r) = s.minute_remaining.as_mut() {
                        *r = r.saturating_sub(1);
                    }
                    if s.second_reset_at.is_some_and(|t| t <= now) {
                        s.second_remaining = None;
                    }
                    if s.minute_reset_at.is_some_and(|t| t <= now) {
                        s.minute_remaining = None;
                    }
                    None
                } else {
                    Some(until - now)
                }
            };
            match wait {
                None => return,
                Some(d) => tokio::time::sleep(d).await,
            }
        }
    }
}

impl Observer for Governor {
    fn on_call(&self, call: &CallRecord) {
        self.observe(&call.limits, call.status);
    }
    fn on_rate_limited(&self, endpoint: &'static str, retry_after: Option<Duration>) {
        let wait = self.rate_limited(retry_after);
        tracing::warn!(
            "BRAIN answered 429 on {endpoint}: every BRAIN request waits {} s (asked {:?})",
            wait.as_secs(),
            retry_after.map(|d| d.as_secs())
        );
    }
    fn hold(&self) -> Option<Duration> {
        self.held_for()
    }
}

/// Simulations held against today's quota.
#[derive(Debug)]
pub struct Reservation {
    governor: Arc<Governor>,
    n: u32,
    settled: bool,
}

impl Reservation {
    pub fn count(&self) -> u32 {
        self.n
    }

    /// BRAIN accepted the request. The quota headers on its response now reflect the spend, so the
    /// reservation is released without double counting. If no headers arrived, the local count is
    /// reduced instead.
    pub fn sent(mut self, limits: &RateLimits) {
        let mut s = self.governor.lock();
        s.reserved = s.reserved.saturating_sub(self.n);
        if limits.daily_remaining.is_none()
            && let Some(r) = s.daily_remaining.as_mut()
        {
            *r = r.saturating_sub(self.n);
        }
        self.settled = true;
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.settled {
            let mut s = self.governor.lock();
            s.reserved = s.reserved.saturating_sub(self.n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(limit: u32, remaining: u32) -> RateLimits {
        RateLimits {
            daily_limit: Some(limit),
            daily_remaining: Some(remaining),
            daily_reset_secs: Some(3600),
            ..RateLimits::default()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_rate_limit_pauses_every_request_for_the_time_brain_asked_then_backs_off() {
        let g = Governor::new(GovernorConfig::default());
        assert!(g.held_for().is_none());
        // BRAIN asks for 60 s: everything waits that long.
        assert_eq!(
            g.rate_limited(Some(Duration::from_secs(60))),
            Duration::from_secs(60)
        );
        // Requests in flight answering 429 too are the same event: no extra doubling.
        assert_eq!(
            g.rate_limited(Some(Duration::from_secs(60))),
            Duration::from_secs(60)
        );
        assert_eq!(g.quota().paused_secs, Some(60));
        let started = Instant::now();
        g.pace().await;
        assert!(
            started.elapsed() >= Duration::from_secs(60),
            "pace waits for the pause"
        );
        assert!(g.held_for().is_none());
        // A second rate limit soon after doubles the wait.
        assert_eq!(
            g.rate_limited(Some(Duration::from_secs(60))),
            Duration::from_secs(120)
        );
        tokio::time::advance(Duration::from_secs(121)).await;
        // A clean answer after the pause starts the backoff over; no time named waits 30 s.
        g.observe(&RateLimits::default(), Some(200));
        assert_eq!(g.rate_limited(None), DEFAULT_HOLD);
        // Never more than the ceiling.
        tokio::time::advance(Duration::from_secs(31)).await;
        assert!(g.rate_limited(Some(Duration::from_secs(3_600))) <= MAX_HOLD);
    }

    #[test]
    fn unknown_quota_does_not_block() {
        let g = Governor::new(GovernorConfig::default());
        assert!(g.reserve(10, Priority::Automated).is_ok());
    }

    #[test]
    fn automation_cannot_touch_the_manual_reserve() {
        let g = Governor::new(GovernorConfig::default());
        g.observe(&limits(5000, 520), Some(201));
        // Reserve floor is 500, so automation may use 20.
        assert_eq!(
            g.reserve(21, Priority::Automated).unwrap_err(),
            Refusal::ReserveProtected { available: 20 }
        );
        let r = g.reserve(20, Priority::Automated).unwrap();
        assert_eq!(g.quota().reserved, 20);
        // Manual work may still use the reserve.
        assert!(g.reserve(400, Priority::Manual).is_ok());
        drop(r);
    }

    #[test]
    fn exhausted_quota_is_refused() {
        let g = Governor::new(GovernorConfig::default());
        g.observe(&limits(5000, 3), Some(201));
        assert!(matches!(
            g.reserve(4, Priority::Manual),
            Err(Refusal::QuotaExhausted {
                resets_in_secs: Some(_)
            })
        ));
    }

    #[test]
    fn reservations_release_on_drop_and_settle_on_send() {
        let g = Governor::new(GovernorConfig::default());
        g.observe(&limits(5000, 100), Some(201));
        {
            let _r = g.reserve(10, Priority::Manual).unwrap();
            assert_eq!(g.quota().reserved, 10);
        }
        assert_eq!(g.quota().reserved, 0);

        let r = g.reserve(10, Priority::Manual).unwrap();
        r.sent(&RateLimits::default()); // no headers: count down locally
        assert_eq!(g.quota().remaining, Some(90));
        assert_eq!(g.quota().reserved, 0);
    }

    #[test]
    fn breaker_opens_after_repeated_server_errors_and_closes_on_success() {
        let g = Governor::new(GovernorConfig {
            breaker_threshold: 3,
            ..GovernorConfig::default()
        });
        for _ in 0..3 {
            g.observe(&RateLimits::default(), Some(503));
        }
        assert!(matches!(
            g.reserve(1, Priority::Manual),
            Err(Refusal::CircuitOpen { .. })
        ));
        g.observe(&RateLimits::default(), Some(200));
        assert!(g.reserve(1, Priority::Manual).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn pacing_respects_local_ceiling_and_minute_window() {
        let g = Governor::new(GovernorConfig {
            max_requests_per_second: 2.0,
            ..GovernorConfig::default()
        });
        let start = Instant::now();
        for _ in 0..5 {
            g.pace().await;
        }
        // 5 requests at 2/s: the 5th waits 2 s.
        assert!(Instant::now() - start >= Duration::from_millis(2000));

        g.observe(
            &RateLimits {
                minute_remaining: Some(1),
                ..RateLimits::default()
            },
            Some(200),
        );
        let before = Instant::now();
        g.pace().await;
        assert!(
            Instant::now() - before >= Duration::from_secs(59),
            "should wait for the minute window"
        );
    }

    #[tokio::test]
    async fn concurrency_slots_are_bounded() {
        let g = Governor::new(GovernorConfig {
            max_concurrent: 2,
            ..GovernorConfig::default()
        });
        let a = g.slot().await;
        let _b = g.slot().await;
        let waiting = tokio::time::timeout(Duration::from_millis(50), g.slot()).await;
        assert!(waiting.is_err(), "third slot must wait");
        drop(a);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), g.slot())
                .await
                .is_ok()
        );
    }
}
