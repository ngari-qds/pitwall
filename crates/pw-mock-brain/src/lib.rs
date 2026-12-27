//! A mock of the WorldQuant BRAIN API that runs inside the test process.
//!
//! It reproduces the behaviours Pitwall must handle correctly: Basic-auth sign-in with a `t` cookie,
//! Persona biometric challenges, token expiry, `Retry-After` polling, multi-simulation parents and
//! children, the daily simulation quota (headers and `429`), `Retry-After` on evidence endpoints, the
//! ~1,000-offset ceiling on alpha listing, and injected server failures.
//!
//! Every response is deterministic for a given expression, so tests can assert exact values.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use serde_json::{Value, json};

/// Behaviour knobs for the mock.
#[derive(Debug, Clone)]
pub struct MockConfig {
    pub email: String,
    pub password: String,
    pub user_id: String,
    pub permissions: Vec<String>,
    /// Require a Persona biometric check before the first sign-in succeeds.
    pub require_biometric: bool,
    pub token_ttl: Duration,
    pub daily_limit: u32,
    /// How many polls answer "in progress" before a simulation completes.
    pub polls_before_complete: u32,
    /// Delay before answering a new simulation, after it was accepted: a client stopped in this
    /// window sent it but never learned where to poll (chaos tests).
    pub reply_delay: Duration,
    /// `Retry-After` value sent while work is in progress, in seconds.
    pub retry_after_secs: f64,
    /// Answer the first request for each alpha's record sets with `Retry-After`.
    pub recordsets_need_retry: bool,
    /// Pre-existing alphas visible through `/users/self/alphas` (for sync tests).
    pub existing_alphas: usize,
    /// What this account may simulate. Drives `OPTIONS /simulations` and the catalog: other
    /// regions have no datasets or fields.
    pub access: Vec<MockRegion>,
    /// Regions the pre-existing alphas are spread across, round robin.
    pub listing_regions: Vec<String>,
    /// Fields reported with no users and no alphas (untouched: the only ones the Operator Ladder
    /// takes); every other field has some.
    pub untouched: Vec<String>,
    /// Every n-th pre-existing alpha is hidden (listed only with `hidden=true`).
    pub hidden_every: Option<usize>,
    /// Osmosis points each pre-existing live (ACTIVE) alpha already holds.
    pub seeded_osmosis_points: Option<i64>,
    /// Simulations (single or multi) that may be in progress at once before BRAIN answers 429
    /// `CONCURRENT_SIMULATION_LIMIT_EXCEEDED` (`None`: no limit).
    pub concurrent_limit: Option<u32>,
    /// A multi-simulation with a failing child cancels its other children (they get no alpha).
    pub fail_batch_on_error: bool,
    /// Days in a row, ending today, with simulations in `/users/self/activities/simulations`.
    pub simulation_streak_days: u32,
    /// `/users/self/activities/pyramid-*`: (region, delay, category id, category name, alphas this
    /// quarter, multiplier).
    pub pyramids: Vec<(String, u8, String, String, u32, f64)>,
}

/// One region the mock account may use.
#[derive(Debug, Clone)]
pub struct MockRegion {
    pub region: String,
    pub delays: Vec<u8>,
    pub universes: Vec<String>,
    pub neutralizations: Vec<String>,
    /// Datasets available here, as (dataset id, category, field ids).
    pub datasets: Vec<(String, String, Vec<String>)>,
}

impl MockRegion {
    pub fn new(region: &str, delays: &[u8], universes: &[&str], datasets: &[(&str, &str, &[&str])]) -> Self {
        Self {
            region: region.into(),
            delays: delays.to_vec(),
            universes: universes.iter().map(|u| (*u).to_string()).collect(),
            neutralizations: ["NONE", "MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY"]
                .iter()
                .map(|n| (*n).to_string())
                .collect(),
            datasets: datasets
                .iter()
                .map(|(d, c, f)| {
                    (
                        (*d).to_string(),
                        (*c).to_string(),
                        f.iter().map(|x| (*x).to_string()).collect(),
                    )
                })
                .collect(),
        }
    }
}

impl MockRegion {
    /// Also offers country neutralization (multi-country regions do).
    pub fn with_country(mut self) -> Self {
        self.neutralizations.push("COUNTRY".into());
        self
    }
}

/// The default account: USA with price-volume and news, EUR with price-volume and fundamentals, ASI
/// with price-volume. EUR and ASI also offer country neutralization.
pub fn default_access() -> Vec<MockRegion> {
    let pv: (&str, &str, &[&str]) = ("pv1", "pv", &["close", "returns", "volume", "industry"]);
    vec![
        MockRegion::new(
            "USA",
            &[1, 0],
            &["TOP3000", "TOP1000", "TOP500", "TOP200"],
            &[pv, ("news12", "news", &["nws12_afterhsz_120_min"])],
        ),
        MockRegion::new(
            "EUR",
            &[1],
            &["TOP2500", "TOP1200"],
            &[
                pv,
                ("fnd6", "fundamental", &["assets", "sales", "operating_income"]),
            ],
        )
        .with_country(),
        MockRegion::new("ASI", &[1], &["MINVOL1M"], &[pv]).with_country(),
    ]
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            email: "researcher@example.com".into(),
            password: "correct horse".into(),
            user_id: "MOCK0001".into(),
            permissions: vec!["MULTI_SIMULATION".into(), "CONSULTANT".into()],
            require_biometric: false,
            token_ttl: Duration::from_secs(14_400),
            daily_limit: 5_000,
            polls_before_complete: 2,
            reply_delay: Duration::ZERO,
            retry_after_secs: 0.01,
            recordsets_need_retry: false,
            existing_alphas: 0,
            access: default_access(),
            listing_regions: vec!["USA".into()],
            untouched: vec!["close".into(), "volume".into()],
            hidden_every: None,
            seeded_osmosis_points: None,
            concurrent_limit: None,
            fail_batch_on_error: false,
            simulation_streak_days: 150,
            pyramids: [
                ("USA", 1, "pv", "Price Volume", 3, 1.2),
                ("USA", 1, "news", "News", 1, 1.5),
                ("EUR", 1, "fundamental", "Fundamental", 0, 1.8),
            ]
            .iter()
            .map(|(r, d, c, n, k, m)| ((*r).into(), *d, (*c).into(), (*n).into(), *k, *m))
            .collect(),
        }
    }
}

#[derive(Debug, Clone)]
struct Sim {
    polls_left: u32,
    children: Vec<String>,
    alpha: Option<String>,
    error: Option<String>,
    /// What a parent echoes back: the first request's type and settings.
    echo: Value,
    /// A top-level simulation (single or multi), which takes one of the account's slots.
    top: bool,
    /// Not run: a sibling in its batch failed.
    cancelled: bool,
}

#[derive(Debug)]
struct Inner {
    cfg: MockConfig,
    base: String,
    tokens: HashMap<String, Instant>,
    inquiries: HashMap<String, bool>,
    biometric_done: bool,
    sims: HashMap<String, Sim>,
    alphas: HashMap<String, Value>,
    recordset_hits: HashMap<String, u32>,
    listing: Vec<Value>,
    next_id: u64,
    quota_remaining: u32,
    fail_queue: Vec<u16>,
    calls: Vec<String>,
    /// Each simulation request received (a multi-simulation's children one by one).
    simulation_bodies: Vec<Value>,
    simulations_started: usize,
}

type Shared = Arc<Mutex<Inner>>;

fn lock(s: &Shared) -> MutexGuard<'_, Inner> {
    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A running mock. Dropping it stops the server.
pub struct MockBrain {
    addr: SocketAddr,
    state: Shared,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for MockBrain {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl MockBrain {
    /// Starts the mock on an ephemeral localhost port.
    pub async fn start(cfg: MockConfig) -> std::io::Result<Self> {
        Self::start_on("127.0.0.1:0", cfg).await
    }

    /// Starts the mock on a chosen address, e.g. `127.0.0.1:8787`.
    pub async fn start_on(addr: &str, cfg: MockConfig) -> std::io::Result<Self> {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let addr = listener.local_addr()?;
        let base = format!("http://{addr}");
        let listing = (0..cfg.existing_alphas)
            .map(|i| existing_alpha(i, &cfg))
            .collect();
        let state = Arc::new(Mutex::new(Inner {
            quota_remaining: cfg.daily_limit,
            cfg,
            base,
            tokens: HashMap::new(),
            inquiries: HashMap::new(),
            biometric_done: false,
            sims: HashMap::new(),
            alphas: HashMap::new(),
            recordset_hits: HashMap::new(),
            listing,
            next_id: 1,
            fail_queue: Vec::new(),
            calls: Vec::new(),
            simulation_bodies: Vec::new(),
            simulations_started: 0,
        }));
        let app = router(Arc::clone(&state));
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self { addr, state, task })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Marks every pending biometric inquiry as completed in the "browser".
    pub fn approve_biometric(&self) {
        let mut s = lock(&self.state);
        for v in s.inquiries.values_mut() {
            *v = true;
        }
    }

    /// The next sign-in needs a biometric check again (BRAIN asks for one every so often).
    pub fn require_biometric_again(&self) {
        let mut s = lock(&self.state);
        s.cfg.require_biometric = true;
        s.biometric_done = false;
    }

    /// Expires every issued token, as if four hours passed.
    pub fn expire_tokens(&self) {
        lock(&self.state).tokens.clear();
    }

    /// The next `times` requests fail with `status`.
    pub fn fail_next(&self, status: u16, times: usize) {
        lock(&self.state)
            .fail_queue
            .extend(std::iter::repeat_n(status, times));
    }

    /// `METHOD /path` of every request received, in order.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.state).calls.clone()
    }

    /// Every simulation request received, as sent (a multi-simulation's children one by one).
    pub fn simulation_requests(&self) -> Vec<Value> {
        lock(&self.state).simulation_bodies.clone()
    }

    /// Number of simulations charged against the quota (multi-simulation children count individually).
    pub fn simulations_started(&self) -> usize {
        lock(&self.state).simulations_started
    }

    pub fn quota_remaining(&self) -> u32 {
        lock(&self.state).quota_remaining
    }

    pub fn set_quota_remaining(&self, n: u32) {
        lock(&self.state).quota_remaining = n;
    }
}

fn competition_fixture() -> Value {
    json!({
        "id": "MOCKCOMP", "name": "Mock Alpha Competition",
        "startDate": "2026-12-01T00:00:00-05:00", "endDate": "2026-12-31T23:59:59-05:00",
        "status": "ACCEPTED", "scoring": "PERFORMANCE", "submissions": false, "teamBased": false,
        "leaderboard": { "user": "unrelated-mock-user" }
    })
}

async fn competitions(axum::extract::RawQuery(query): axum::extract::RawQuery) -> impl IntoResponse {
    if !query.as_deref().is_some_and(|query| {
        query.contains("limit=50") && query.contains("offset=0") && query.contains("endDate!%3C2026-12-15")
    }) {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"detail": "Missing active-event query"})),
        );
    }
    (
        StatusCode::OK,
        axum::Json(json!({"count": 1, "results": [competition_fixture()]})),
    )
}

async fn competition(axum::extract::Path(id): axum::extract::Path<String>) -> impl IntoResponse {
    if id == "MOCKCOMP" {
        (StatusCode::OK, axum::Json(competition_fixture()))
    } else {
        (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"detail": "Unknown competition"})),
        )
    }
}

fn router(state: Shared) -> Router {
    Router::new()
        .route("/authentication", post(sign_in).get(auth_status).delete(sign_out))
        .route("/authentication/persona", post(persona))
        .route(
            "/simulations",
            post(create_simulation).options(simulation_options),
        )
        .route("/simulations/super-selection", get(super_selection))
        .route(
            "/simulations/{id}",
            get(poll_simulation).delete(cancel_simulation),
        )
        .route("/alphas/{id}", get(get_alpha).patch(patch_alpha))
        .route("/alphas/{id}/recordsets/{name}", get(recordset))
        .route("/alphas/{id}/check", get(check))
        .route("/alphas/{id}/correlations/{kind}", get(correlations))
        .route("/alphas/{id}/submit", post(submit).get(submit))
        .route(
            "/users/self/alphas/{id}/before-and-after-performance",
            get(before_after),
        )
        .route("/users/self/alphas", get(list_alphas))
        .route("/users/self", get(user_self))
        .route("/competitions", get(competitions))
        .route("/competitions/{id}", get(competition))
        .route("/users/self/activities/{kind}", get(activity))
        .route("/data-sets", get(datasets))
        .route("/data-fields", get(data_fields))
        .route("/operators", get(operators))
        .layer(axum::middleware::from_fn_with_state(
            Arc::clone(&state),
            record_and_fail,
        ))
        .with_state(state)
}

async fn record_and_fail(
    State(state): State<Shared>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let injected = {
        let mut s = lock(&state);
        s.calls.push(format!("{} {}", req.method(), req.uri().path()));
        if s.fail_queue.is_empty() {
            None
        } else {
            Some(s.fail_queue.remove(0))
        }
    };
    if let Some(code) = injected {
        let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        return (status, axum::Json(json!({"detail": "injected failure"}))).into_response();
    }
    next.run(req).await
}

// ── helpers ────────────────────────────────────────────────────────────────────────────────────

fn rfc3339(epoch: i64) -> String {
    // Days-from-civil conversion (Howard Hinnant), enough for a mock.
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn parse_rfc3339(s: &str) -> Option<i64> {
    // Accepts `YYYY-MM-DDTHH:MM:SSZ` (and `+00:00`).
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let time = time.trim_end_matches('Z').trim_end_matches("+00:00");
    let mut t = time.split(':').map(|x| x.parse::<i64>());
    let (hh, mm, ss) = (
        t.next()?.ok()?,
        t.next()?.ok()?,
        t.next().and_then(Result::ok).unwrap_or(0),
    );
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400 + hh * 3600 + mm * 60 + ss)
}

fn token_of(headers: &HeaderMap) -> Option<String> {
    let cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    cookie
        .split(';')
        .map(str::trim)
        .find_map(|c| c.strip_prefix("t="))
        .map(str::to_string)
}

fn authorized(s: &mut Inner, headers: &HeaderMap) -> bool {
    let Some(token) = token_of(headers) else {
        return false;
    };
    match s.tokens.get(&token) {
        Some(exp) if *exp > Instant::now() => true,
        Some(_) => {
            s.tokens.remove(&token);
            false
        }
        None => false,
    }
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(json!({"detail": "Incorrect authentication credentials."})),
    )
        .into_response()
}

fn basic_ok(s: &Inner, headers: &HeaderMap) -> bool {
    let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let Some(b64) = v.strip_prefix("Basic ") else {
        return false;
    };
    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64) else {
        return false;
    };
    String::from_utf8_lossy(&raw) == format!("{}:{}", s.cfg.email, s.cfg.password)
}

fn fresh_id(s: &mut Inner, prefix: &str) -> String {
    let id = format!("{prefix}{:06}", s.next_id);
    s.next_id += 1;
    id
}

fn issue_token(s: &mut Inner) -> Response {
    let token = fresh_id(s, "tok");
    s.tokens.insert(token.clone(), Instant::now() + s.cfg.token_ttl);
    let mut h = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&format!("t={token}; httponly; Path=/; secure")) {
        h.insert(header::SET_COOKIE, v);
    }
    let body = json!({"user": {"id": s.cfg.user_id}, "token": {"expiry": s.cfg.token_ttl.as_secs_f64()},
                      "permissions": s.cfg.permissions});
    (StatusCode::CREATED, h, axum::Json(body)).into_response()
}

fn persona_challenge(inquiry: &str) -> Response {
    let mut h = HeaderMap::new();
    h.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("persona"));
    if let Ok(v) = HeaderValue::from_str(&format!("/authentication/persona?inquiry={inquiry}")) {
        h.insert(header::LOCATION, v);
    }
    (
        StatusCode::UNAUTHORIZED,
        h,
        axum::Json(json!({"detail": "BIOMETRICS_REQUIRED"})),
    )
        .into_response()
}

/// Deterministic 64-bit hash (FNV-1a) used to derive stable fake results.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn stats_for(code: &str) -> Value {
    // A program with comments (a rewrite with named steps) simulates as the expression it reduces
    // to, as on BRAIN: the same alpha gets the same results.
    let inlined = code
        .contains("/*")
        .then(|| pw_fx::steps::split(code).map(|s| s.inlined))
        .flatten();
    let h = fnv(inlined.as_deref().unwrap_or(code));
    let sharpe = 0.5 + (h % 250) as f64 / 100.0;
    let turnover = 0.05 + ((h >> 8) % 40) as f64 / 100.0;
    let returns = 0.03 + ((h >> 16) % 15) as f64 / 100.0;
    let fitness = sharpe * (returns / turnover.max(0.125)).sqrt();
    let pass = |ok: bool| if ok { "PASS" } else { "FAIL" };
    json!({
        "sharpe": sharpe, "fitness": fitness, "turnover": turnover, "returns": returns,
        "drawdown": 0.02 + ((h >> 24) % 10) as f64 / 100.0, "margin": 0.0005, "longCount": 1500, "shortCount": 1480,
        "checks": [
            {"name": "LOW_SHARPE", "result": pass(sharpe >= 1.58), "limit": 1.58, "value": sharpe},
            {"name": "LOW_FITNESS", "result": pass(fitness >= 1.0), "limit": 1.0, "value": fitness},
            {"name": "HIGH_TURNOVER", "result": pass(turnover < 0.7), "limit": 0.7, "value": turnover}
        ]
    })
}

/// An alpha simulated in this mock, or one of the account's pre-existing (listed) alphas.
fn find_alpha(s: &Inner, id: &str) -> Option<Value> {
    s.alphas
        .get(id)
        .cloned()
        .or_else(|| s.listing.iter().find(|a| a["id"] == id).cloned())
}

fn daily_pnl(alpha_id: &str, days: usize) -> Vec<f64> {
    let mut state = fnv(alpha_id) | 1;
    let drift = 2_000.0 + (fnv(alpha_id) % 4_000) as f64;
    (0..days)
        .map(|_| {
            // xorshift64*
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let u = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64;
            drift + (u - 0.5) * 120_000.0
        })
        .collect()
}

fn retry_headers(secs: f64) -> HeaderMap {
    let mut h = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&format!("{secs}")) {
        h.insert(header::RETRY_AFTER, v);
    }
    h
}

fn quota_headers(s: &Inner) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in [
        ("x-ratelimit-limit", s.cfg.daily_limit.to_string()),
        ("x-ratelimit-remaining", s.quota_remaining.to_string()),
        ("x-ratelimit-reset", "3600".to_string()),
    ] {
        if let Ok(v) = HeaderValue::from_str(&v) {
            h.insert(k, v);
        }
    }
    h
}

// ── authentication ─────────────────────────────────────────────────────────────────────────────

async fn sign_in(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    if !basic_ok(&s, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"detail": "INVALID_CREDENTIALS"})),
        )
            .into_response();
    }
    if s.cfg.require_biometric && !s.biometric_done {
        let inquiry = fresh_id(&mut s, "inq_");
        s.inquiries.insert(inquiry.clone(), false);
        return persona_challenge(&inquiry);
    }
    issue_token(&mut s)
}

async fn persona(State(state): State<Shared>, headers: HeaderMap, RawQuery(q): RawQuery) -> Response {
    let mut s = lock(&state);
    let inquiry = q.unwrap_or_default().trim_start_matches("inquiry=").to_string();
    if !basic_ok(&s, &headers) {
        return unauthorized();
    }
    match s.inquiries.get(&inquiry) {
        Some(true) => {
            s.biometric_done = true;
            issue_token(&mut s)
        }
        Some(false) => persona_challenge(&inquiry),
        None => (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"detail": "unknown inquiry"})),
        )
            .into_response(),
    }
}

async fn auth_status(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    let Some(token) = token_of(&headers) else {
        return StatusCode::NO_CONTENT.into_response();
    };
    if !authorized(&mut s, &headers) {
        return StatusCode::NO_CONTENT.into_response();
    }
    let left = s
        .tokens
        .get(&token)
        .map_or(0.0, |e| e.saturating_duration_since(Instant::now()).as_secs_f64());
    axum::Json(
        json!({"user": {"id": s.cfg.user_id}, "token": {"expiry": left}, "permissions": s.cfg.permissions}),
    )
    .into_response()
}

async fn sign_out(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    if let Some(t) = token_of(&headers) {
        s.tokens.remove(&t);
    }
    StatusCode::NO_CONTENT.into_response()
}

// ── simulations ────────────────────────────────────────────────────────────────────────────────

async fn simulation_options(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let choices =
        |vals: &[String]| -> Value { vals.iter().map(|v| json!({"value": v, "label": v})).collect() };
    let by_region = |f: &dyn Fn(&MockRegion) -> Value| -> Value {
        Value::Object(s.cfg.access.iter().map(|r| (r.region.clone(), f(r))).collect())
    };
    let regions: Vec<String> = s.cfg.access.iter().map(|r| r.region.clone()).collect();
    let delays = by_region(&|r| {
        r.delays
            .iter()
            .map(|d| json!({"value": d, "label": d.to_string()}))
            .collect()
    });
    let universes = by_region(&|r| choices(&r.universes));
    let neutralizations = by_region(&|r| choices(&r.neutralizations));
    let fixed = |vals: &[&str]| -> Value { vals.iter().map(|v| json!({"value": v, "label": v})).collect() };
    axum::Json(json!({"actions": {"POST": {"settings": {"children": {
        "instrumentType": {"type": "choice", "label": "Instrument type", "choices": [{"value": "EQUITY", "label": "Equity"}]},
        "region": {"type": "choice", "label": "Region", "choices": {"instrumentType": {"EQUITY": choices(&regions)}}},
        "universe": {"type": "choice", "label": "Universe", "choices": {"instrumentType": {"EQUITY": {"region": universes}}}},
        "delay": {"type": "choice", "label": "Delay", "choices": {"instrumentType": {"EQUITY": {"region": delays}}}},
        "neutralization": {"type": "choice", "label": "Neutralization", "choices": {"instrumentType": {"EQUITY": {"region": neutralizations}}}},
        "decay": {"type": "integer", "label": "Decay", "minValue": 0, "maxValue": 512},
        "truncation": {"type": "float", "label": "Truncation", "minValue": 0, "maxValue": 1},
        "pasteurization": {"type": "choice", "label": "Pasteurization", "choices": fixed(&["ON", "OFF"])},
        "unitHandling": {"type": "choice", "label": "Unit handling", "choices": fixed(&["VERIFY"])},
        "nanHandling": {"type": "choice", "label": "NaN handling", "choices": fixed(&["ON", "OFF"])},
        "language": {"type": "choice", "label": "Language", "choices": fixed(&["FASTEXPR", "PYTHON"])},
        "visualization": {"type": "boolean", "label": "Visualization"},
        "selectionHandling": {"type": "choice", "label": "Selection handling", "choices": fixed(&["POSITIVE", "NON_ZERO", "NON_NAN"])},
        "selectionLimit": {"type": "integer", "label": "Selection limit", "minValue": 10, "maxValue": 1000}
    }}}}}))
    .into_response()
}

/// Query parameters as a map (later values win).
fn query_map(q: &str) -> HashMap<String, String> {
    q.split('&')
        .filter_map(|part| {
            let decoded = percent_decode(part);
            let (k, v) = decoded.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

async fn create_simulation(State(state): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    let delay = lock(&state).cfg.reply_delay;
    let response = create_simulation_now(&state, &headers, &body);
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    response
}

fn create_simulation_now(state: &Shared, headers: &HeaderMap, body: &Bytes) -> Response {
    let mut s = lock(state);
    if !authorized(&mut s, headers) {
        return unauthorized();
    }
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"detail": "JSON parse error"})),
        )
            .into_response();
    };
    let requests: Vec<Value> = match value {
        Value::Array(items) => items,
        other => vec![other],
    };
    s.simulation_bodies.extend(requests.iter().cloned());
    if requests.len() > 1 && !s.cfg.permissions.iter().any(|p| p == "MULTI_SIMULATION") {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"detail": "MULTI_SIMULATION permission required"})),
        )
            .into_response();
    }
    for r in &requests {
        let kind = r.get("type").and_then(Value::as_str).unwrap_or("");
        let missing = match kind {
            "REGULAR" | "REGION_AGNOSTIC" => r.get("regular").and_then(Value::as_str).is_none(),
            "SUPER" => r.get("combo").is_none() || r.get("selection").is_none(),
            _ => true,
        };
        if missing || r.get("settings").is_none() {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"regular": ["This field is required."]})),
            )
                .into_response();
        }
        // BRAIN's own language rules, with its wording.
        let setting = |k: &str| {
            r["settings"]
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let language = setting("language");
        let problem = if language == "PYTHON" && setting("nanHandling") == "OFF" {
            Some("NaN handling OFF is not allowed for language PYTHON.")
        } else if language == "PYTHON" && setting("unitHandling") == "VERIFY" {
            Some("Unit handling VERIFY is not allowed for language PYTHON.")
        } else if (setting("region") == "ALL") != (kind == "REGION_AGNOSTIC") && kind != "SUPER" {
            Some("Region ALL is simulated as type REGION_AGNOSTIC, and only region ALL is.")
        } else {
            None
        };
        if let Some(message) = problem {
            return (StatusCode::BAD_REQUEST, axum::Json(json!({"detail": message}))).into_response();
        }
    }
    if let Some(limit) = s.cfg.concurrent_limit {
        let busy = s.sims.values().filter(|x| x.top && x.polls_left > 0).count();
        if busy as u32 >= limit {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                axum::Json(json!({"detail": "CONCURRENT_SIMULATION_LIMIT_EXCEEDED"})),
            )
                .into_response();
        }
    }
    let n = u32::try_from(requests.len()).unwrap_or(u32::MAX);
    if s.quota_remaining < n {
        let mut h = quota_headers(&s);
        h.extend(retry_headers(3600.0));
        return (
            StatusCode::TOO_MANY_REQUESTS,
            h,
            axum::Json(json!({"detail": "SIMULATION_LIMIT_EXCEEDED"})),
        )
            .into_response();
    }
    s.quota_remaining -= n;
    s.simulations_started += requests.len();

    let polls = s.cfg.polls_before_complete;
    let code_of = |r: &Value| {
        r.get("regular")
            .or_else(|| r.get("combo"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let batch_fails = s.cfg.fail_batch_on_error
        && requests.len() > 1
        && requests.iter().any(|r| code_of(r).contains("SYNTAX_ERROR"));
    let single = requests.len() == 1;
    let mut child_ids = Vec::new();
    for r in &requests {
        let id = fresh_id(&mut s, "sim");
        let code = r
            .get("regular")
            .or_else(|| r.get("combo"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let (alpha, error) = if code.contains("SYNTAX_ERROR") {
            (None, Some("Unexpected character".to_string()))
        } else if batch_fails {
            (None, None)
        } else {
            let aid = format!("A{:08X}", fnv(&format!("{code}|{}", r["settings"])) as u32);
            // Created now, and listed with your other alphas, as BRAIN does.
            let created = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(1_760_000_000);
            let mut alpha = json!({
                "id": aid, "type": r["type"], "settings": r["settings"], "status": "UNSUBMITTED",
                "dateCreated": rfc3339(created), "createdEpoch": created, "tags": [],
                "is": stats_for(&code), "os": Value::Null
            });
            let key = if r["type"] == "SUPER" { "combo" } else { "regular" };
            alpha[key] = json!({"code": code, "description": null});
            if !s.listing.iter().any(|a| a["id"] == aid) {
                s.listing.push(alpha.clone());
            }
            s.alphas.insert(aid.clone(), alpha);
            (Some(aid), None)
        };
        s.sims.insert(
            id.clone(),
            Sim {
                polls_left: polls,
                children: vec![],
                cancelled: batch_fails && alpha.is_none() && error.is_none(),
                alpha,
                error,
                echo: json!({"type": r["type"], "settings": r["settings"]}),
                top: single,
            },
        );
        child_ids.push(id);
    }
    let location_id = if child_ids.len() == 1 {
        child_ids.remove(0)
    } else {
        let parent = fresh_id(&mut s, "sim");
        s.sims.insert(
            parent.clone(),
            Sim {
                polls_left: polls,
                children: child_ids,
                alpha: None,
                error: None,
                echo: json!({"type": requests[0]["type"], "settings": requests[0]["settings"]}),
                top: true,
                cancelled: false,
            },
        );
        parent
    };
    let mut h = quota_headers(&s);
    if let Ok(v) = HeaderValue::from_str(&format!("{}/simulations/{location_id}", s.base)) {
        h.insert(header::LOCATION, v);
    }
    (StatusCode::CREATED, h).into_response()
}

/// How many alphas a SuperAlpha selection picks: a stable number from the selection text (an
/// expression with `SYNTAX_ERROR` is refused with BRAIN's shape), capped by the selection limit,
/// listing up to `limit` of the regular alphas the mock holds.
async fn super_selection(State(state): State<Shared>, headers: HeaderMap, RawQuery(q): RawQuery) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let q = query_map(q.as_deref().unwrap_or(""));
    let selection = q.get("selection").cloned().unwrap_or_default();
    if selection.is_empty() || selection.contains("SYNTAX_ERROR") {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"selection": ["Unexpected character"]})),
        )
            .into_response();
    }
    let limit: u64 = q
        .get("selectionLimit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    let count = (fnv(&selection) % 60).min(limit);
    // Like BRAIN, up to `limit` of the picked alphas are listed: here, regular alphas it holds.
    let list: usize = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(10);
    let mut ids: Vec<&String> = s
        .alphas
        .iter()
        .filter(|(_, a)| a["type"] == "REGULAR")
        .map(|(id, _)| id)
        .collect();
    ids.sort();
    let results: Vec<Value> = ids
        .into_iter()
        .take(list.min(count as usize))
        .map(|id| json!({"id": id}))
        .collect();
    axum::Json(json!({"count": count, "message": "", "results": results})).into_response()
}

async fn poll_simulation(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let retry = s.cfg.retry_after_secs;
    let Some(sim) = s.sims.get_mut(&id) else {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    };
    if sim.polls_left > 0 {
        sim.polls_left -= 1;
        return (retry_headers(retry), axum::Json(json!({"progress": 0.5}))).into_response();
    }
    let sim = sim.clone();
    // Like BRAIN, a parent completes only when its children have.
    for child in &sim.children {
        if let Some(c) = s.sims.get_mut(child) {
            c.polls_left = 0;
        }
    }
    let body = if !sim.children.is_empty() {
        // Like BRAIN, a parent has no `id`; it echoes its type and settings, and reports ERROR when
        // any child failed (the children still carry their own alphas and messages).
        let failed = sim
            .children
            .iter()
            .any(|c| s.sims.get(c).is_some_and(|c| c.error.is_some() || c.cancelled));
        json!({"children": sim.children, "type": sim.echo["type"], "settings": sim.echo["settings"],
               "status": if failed { "ERROR" } else { "COMPLETE" }})
    } else if sim.cancelled {
        json!({"id": id, "status": "CANCELLED", "message": "Cancelled: another simulation in the batch failed"})
    } else if let Some(err) = &sim.error {
        json!({"id": id, "status": "ERROR", "message": err,
               "location": {"property": "regular", "line": 1, "start": 0, "end": 1}})
    } else {
        json!({"id": id, "status": "COMPLETE", "alpha": sim.alpha})
    };
    axum::Json(body).into_response()
}

/// `DELETE /simulations/{id}`: cancels a simulation still waiting or running (and, for a
/// multi-simulation, its children); one that already finished answers 409.
async fn cancel_simulation(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let Some(sim) = s.sims.get(&id).cloned() else {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    };
    if sim.polls_left == 0 {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({"detail": "The simulation has already finished."})),
        )
            .into_response();
    }
    for key in std::iter::once(id.clone()).chain(sim.children.iter().cloned()) {
        if let Some(x) = s.sims.get_mut(&key) {
            x.cancelled = true;
            x.polls_left = 0;
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

// ── alphas ─────────────────────────────────────────────────────────────────────────────────────

async fn get_alpha(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    match find_alpha(&s, &id) {
        Some(a) => axum::Json(a).into_response(),
        None => (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response(),
    }
}

async fn patch_alpha(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let Ok(Value::Object(patch)) = serde_json::from_slice::<Value>(&body) else {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"detail": "expected an object"})),
        )
            .into_response();
    };
    // Osmosis: only live alphas hold points, and a region/delay/universe holds at most 100,000.
    if let Some(points) = patch.get("osmosisPoints").and_then(Value::as_i64) {
        let Some(me) = s
            .alphas
            .get(&id)
            .or_else(|| s.listing.iter().find(|a| a["id"] == id))
            .cloned()
        else {
            return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
        };
        if me["status"] != "ACTIVE" {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"osmosisPoints": ["Only submitted, active alphas can hold points."]})),
            )
                .into_response();
        }
        let scope = |a: &Value| {
            (
                a["settings"]["region"].clone(),
                a["settings"]["delay"].clone(),
                a["settings"]["universe"].clone(),
            )
        };
        let others: i64 = s
            .listing
            .iter()
            .chain(s.alphas.values())
            .filter(|a| a["id"] != id && a["status"] == "ACTIVE" && scope(a) == scope(&me))
            .filter_map(|a| a["osmosisPoints"].as_i64())
            .sum();
        if points < 0 || others + points > 100_000 {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"osmosisPoints": [format!(
                    "This would put {} points in the region, delay and universe; the most is 100000.",
                    others + points
                )]})),
            )
                .into_response();
        }
    }
    // Simulated alphas, or the account's listed ones.
    let alpha = match s.alphas.get_mut(&id) {
        Some(a) => a,
        None => match s.listing.iter_mut().find(|a| a["id"] == id) {
            Some(a) => a,
            None => {
                return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
            }
        },
    };
    // Nested parts (`regular.description`) merge into what is there, as BRAIN does.
    for (k, v) in patch {
        match (alpha.get_mut(&k), v) {
            (Some(Value::Object(old)), Value::Object(new)) => old.extend(new),
            (_, v) => alpha[k] = v,
        }
    }
    axum::Json(alpha.clone()).into_response()
}

async fn recordset(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path((id, name)): Path<(String, String)>,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    if find_alpha(&s, &id).is_none() {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    }
    if s.cfg.recordsets_need_retry {
        let hits = s.recordset_hits.entry(format!("{id}/{name}")).or_insert(0);
        *hits += 1;
        if *hits == 1 {
            return (retry_headers(s.cfg.retry_after_secs), axum::Json(json!({}))).into_response();
        }
    }
    let days = 2520;
    let pnl = daily_pnl(&id, days);
    let dates: Vec<String> = (0..days)
        .map(|i| rfc3339(1_450_000_000 + i as i64 * 86_400)[..10].to_string())
        .collect();
    let body = match name.as_str() {
        "daily-pnl" => json!({
            "schema": {"name": "daily-pnl", "title": "Daily PnL", "properties": [
                {"name": "date", "title": "Date", "type": "date"}, {"name": "pnl", "title": "PnL", "type": "amount"}]},
            "records": dates.iter().zip(&pnl).map(|(d, p)| json!([d, p])).collect::<Vec<_>>()
        }),
        "pnl" => {
            let mut c = 0.0;
            json!({
                "schema": {"name": "pnl", "title": "PnL", "properties": [
                    {"name": "date", "title": "Date", "type": "date"}, {"name": "pnl", "title": "PnL", "type": "amount"}]},
                "records": dates.iter().zip(&pnl).map(|(d, p)| { c += p; json!([d, c]) }).collect::<Vec<_>>()
            })
        }
        "turnover" => json!({
            "schema": {"name": "turnover", "title": "Turnover", "properties": [
                {"name": "date", "title": "Date", "type": "date"}, {"name": "turnover", "title": "Turnover", "type": "percent"}]},
            "records": dates.iter().enumerate().map(|(i, d)| json!([d, 0.1 + (i % 7) as f64 / 100.0])).collect::<Vec<_>>()
        }),
        "yearly-stats" => {
            // One row per calendar year of the PnL, with the columns BRAIN reports.
            let mut rows: Vec<Value> = Vec::new();
            let mut i = 0;
            while i < dates.len() {
                let year = &dates[i][..4];
                let mut j = i;
                while j < dates.len() && &dates[j][..4] == year {
                    j += 1;
                }
                let v = &pnl[i..j];
                let n = v.len() as f64;
                let mean = v.iter().sum::<f64>() / n;
                let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0)).sqrt();
                let sharpe = if sd > 0.0 { mean / sd * 252f64.sqrt() } else { 0.0 };
                rows.push(json!([
                    year.parse::<i64>().unwrap_or(0),
                    v.iter().sum::<f64>(),
                    20_000_000,
                    1500,
                    1480,
                    0.12,
                    sharpe,
                    0.06,
                    0.03,
                    0.0005,
                    sharpe * 0.8,
                    "IS"
                ]));
                i = j;
            }
            json!({
                "schema": {"name": "yearly-stats", "title": "Yearly Stats", "properties": [
                    {"name": "year", "title": "Year", "type": "year"}, {"name": "pnl", "title": "PnL", "type": "amount"},
                    {"name": "bookSize", "title": "Book Size", "type": "amount"}, {"name": "longCount", "title": "Long Count", "type": "integer"},
                    {"name": "shortCount", "title": "Short Count", "type": "integer"}, {"name": "turnover", "title": "Turnover", "type": "percent"},
                    {"name": "sharpe", "title": "Sharpe", "type": "decimal"}, {"name": "returns", "title": "Returns", "type": "percent"},
                    {"name": "drawdown", "title": "Drawdown", "type": "percent"}, {"name": "margin", "title": "Margin", "type": "permyriad"},
                    {"name": "fitness", "title": "Fitness", "type": "decimal"}, {"name": "stage", "title": "Stage", "type": "string"}]},
                "records": rows
            })
        }
        _ => return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response(),
    };
    axum::Json(body).into_response()
}

async fn check(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    match find_alpha(&s, &id) {
        Some(a) => axum::Json(json!({"is": {"checks": a["is"]["checks"]}})).into_response(),
        None => (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response(),
    }
}

async fn correlations(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path((id, kind)): Path<(String, String)>,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    if find_alpha(&s, &id).is_none() {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    }
    let max = 0.2 + (fnv(&format!("{id}{kind}")) % 60) as f64 / 100.0;
    axum::Json(json!({
        "schema": {"name": kind, "properties": [
            {"name": "min", "type": "decimal"}, {"name": "max", "type": "decimal"}, {"name": "alphas", "type": "integer"}]},
        "records": [[-1.0, 0.0, 120], [0.0, 0.5, 300], [0.5, max, 4]],
        "max": max, "min": -0.31
    }))
    .into_response()
}

async fn before_after(State(state): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let Some(alpha) = find_alpha(&s, &id) else {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    };
    let sharpe = alpha["is"]["sharpe"].as_f64().unwrap_or(1.0);
    axum::Json(json!({
        "stats": {
            "before": {"sharpe": 2.10, "fitness": 1.62, "returns": 0.081, "drawdown": 0.043, "turnover": 0.21},
            "after": {"sharpe": 2.10 + sharpe / 40.0, "fitness": 1.65, "returns": 0.083, "drawdown": 0.042, "turnover": 0.22}
        }
    }))
    .into_response()
}

async fn submit(
    State(state): State<Shared>,
    method: Method,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let Some(alpha) = s.alphas.get_mut(&id) else {
        return (StatusCode::NOT_FOUND, axum::Json(json!({"detail": "Not found."}))).into_response();
    };
    let failing = alpha["is"]["checks"]
        .as_array()
        .is_some_and(|c| c.iter().any(|x| x["result"] == "FAIL"));
    if failing {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"detail": "checks failed"})),
        )
            .into_response();
    }
    if method == Method::POST {
        alpha["status"] = json!("ACTIVE");
        if let Some(listed) = s.listing.iter_mut().find(|a| a["id"] == id) {
            listed["status"] = json!("ACTIVE");
        }
    }
    StatusCode::OK.into_response()
}

/// A listed alpha shaped like BRAIN's: settings, code from two expression families, IS statistics.
/// One alpha per hour; even indices are `rank(ts_mean(<field>, N))`, odd ones `-rank(ts_delta(<field>, N))`.
fn existing_alpha(i: usize, cfg: &MockConfig) -> Value {
    let region = cfg
        .listing_regions
        .get(i % cfg.listing_regions.len().max(1))
        .cloned()
        .unwrap_or_else(|| "USA".into());
    let universe = cfg
        .access
        .iter()
        .find(|r| r.region == region)
        .and_then(|r| r.universes.first().cloned())
        .unwrap_or_else(|| "TOP3000".into());
    let created = 1_700_000_000 + i as i64 * 3600;
    let field = ["close", "volume", "returns"][i % 3];
    let window = [5, 10, 20, 40, 60][i % 5];
    let code = if i.is_multiple_of(2) {
        format!("rank(ts_mean({field}, {window}))")
    } else {
        format!("-rank(ts_delta({field}, {window}))")
    };
    let sharpe = 0.5 + (i % 17) as f64 / 10.0;
    json!({
        "id": format!("EXIST{i:05}"),
        "hidden": cfg.hidden_every.is_some_and(|n| n > 0 && i.is_multiple_of(n)),
        "type": "REGULAR",
        // Every tenth alpha is submitted and live; a few submitted ones were decommissioned.
        "status": if i.is_multiple_of(10) { "ACTIVE" } else if i % 25 == 5 { "DECOMMISSIONED" } else { "UNSUBMITTED" },
        "osmosisPoints": if i.is_multiple_of(10) { cfg.seeded_osmosis_points.map_or(Value::Null, |p| json!(p)) } else { Value::Null },
        "dateCreated": rfc3339(created),
        "createdEpoch": created,
        "name": null,
        "tags": [],
        "settings": {
            "instrumentType": "EQUITY", "region": region, "universe": universe, "delay": 1, "decay": 4,
            "neutralization": "INDUSTRY", "truncation": 0.08, "pasteurization": "ON",
            "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
        },
        "regular": {"code": code},
        "is": {"sharpe": sharpe, "fitness": sharpe * 0.8, "turnover": 0.12 + (i % 7) as f64 / 50.0,
               "returns": 0.05 + (i % 5) as f64 / 100.0, "drawdown": 0.04, "margin": 0.0006,
               "longCount": 1500, "shortCount": 1480, "pnl": 1_000_000.0 * sharpe, "checks": []}
    })
}

/// Days since 1970-01-01 to `YYYY-MM-DD`.
fn civil(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

async fn user_self(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    axum::Json(json!({"id": s.cfg.user_id, "geniusLevel": "EXPERT"})).into_response()
}

/// Daily simulations (a run of `simulation_streak_days` ending today, after a gap) and submissions,
/// and the pyramid counts and multipliers.
async fn activity(
    State(state): State<Shared>,
    headers: HeaderMap,
    Path(kind): Path<String>,
    RawQuery(q): RawQuery,
) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let pyramid = |p: &(String, u8, String, String, u32, f64)| json!({"region": p.0, "delay": p.1, "category": {"id": p.2, "name": p.3}});
    match kind.as_str() {
        "pyramid-alphas" => {
            let list: Vec<Value> = s
                .cfg
                .pyramids
                .iter()
                .map(|p| {
                    let mut v = pyramid(p);
                    v["alphaCount"] = json!(p.4);
                    v
                })
                .collect();
            return axum::Json(json!({"pyramids": list})).into_response();
        }
        "pyramid-multipliers" => {
            let list: Vec<Value> = s
                .cfg
                .pyramids
                .iter()
                .map(|p| {
                    let mut v = pyramid(p);
                    v["multiplier"] = json!(p.5);
                    v
                })
                .collect();
            return axum::Json(json!({"pyramids": list})).into_response();
        }
        "simulations" | "submissions" => {}
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64 / 86_400);
    let since = q
        .unwrap_or_default()
        .split('&')
        .map(percent_decode)
        .find_map(|p| p.strip_prefix("date>=").map(str::to_string))
        .unwrap_or_default();
    let first = i64::from(s.cfg.simulation_streak_days);
    let records: Vec<Value> = (0..=first + 30)
        .rev()
        .map(|back| today - back)
        .filter(|d| civil(*d) > since)
        .filter_map(|d| {
            let back = today - d;
            let n = if kind == "submissions" {
                u32::from(back % 9 == 0)
            } else if back < first {
                40
            } else if back == first {
                0
            } else {
                12
            };
            (n > 0 || kind == "simulations").then(|| json!([civil(d), n]))
        })
        .collect();
    axum::Json(json!({"type": "DAILY", "yesterday": {"value": 40}, "records": {"records": records}}))
        .into_response()
}

async fn list_alphas(State(state): State<Shared>, headers: HeaderMap, RawQuery(q): RawQuery) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let q = q.unwrap_or_default();
    let mut limit = 50usize;
    let mut offset = 0usize;
    let (mut from, mut before) = (i64::MIN, i64::MAX);
    for part in q.split('&') {
        let decoded = percent_decode(part);
        if let Some(v) = decoded.strip_prefix("limit=") {
            limit = v.parse().unwrap_or(50);
        } else if let Some(v) = decoded.strip_prefix("offset=") {
            offset = v.parse().unwrap_or(0);
        } else if let Some(v) = decoded.strip_prefix("dateCreated>=") {
            from = parse_rfc3339(v).unwrap_or(i64::MIN);
        } else if let Some(v) = decoded.strip_prefix("dateCreated<") {
            before = parse_rfc3339(v).unwrap_or(i64::MAX);
        }
    }
    let filters = query_map(&q);
    let want = |a: &Value, key: &str, path: &str| {
        filters.get(key).is_none_or(|v| {
            let got = a.pointer(path).map(|x| match x {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            });
            got.as_deref() == Some(v.as_str())
        })
    };
    if offset >= 1000 {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"offset": ["Ensure this value is less than 1000."]})),
        )
            .into_response();
    }
    let mut matching: Vec<&Value> = s
        .listing
        .iter()
        .filter(|a| {
            a["createdEpoch"]
                .as_i64()
                .is_some_and(|t| t >= from && t < before)
        })
        .filter(|a| {
            // `hidden` defaults to false, as on BRAIN.
            filters
                .get("hidden")
                .is_none_or(|h| a["hidden"].as_bool().unwrap_or(false).to_string() == *h)
                && want(a, "status", "/status")
                && filters
                    .get("status!")
                    .is_none_or(|v| a["status"].as_str() != Some(v.as_str()))
                && want(a, "type", "/type")
                && want(a, "settings.region", "/settings/region")
                && want(a, "settings.delay", "/settings/delay")
                && want(a, "settings.universe", "/settings/universe")
        })
        .collect();
    matching.sort_by_key(|a| std::cmp::Reverse(a["createdEpoch"].as_i64()));
    let count = matching.len();
    let results: Vec<Value> = matching
        .into_iter()
        .skip(offset)
        .take(limit.min(100))
        .cloned()
        .collect();
    axum::Json(json!({"count": count, "results": results})).into_response()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ── catalog ────────────────────────────────────────────────────────────────────────────────────

async fn datasets(State(state): State<Shared>, headers: HeaderMap, RawQuery(q): RawQuery) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let q = query_map(&q.unwrap_or_default());
    let region = q.get("region").cloned().unwrap_or_default();
    let results: Vec<Value> = s
        .cfg
        .access
        .iter()
        .filter(|r| r.region.eq_ignore_ascii_case(&region))
        .flat_map(|r| r.datasets.iter())
        .map(|(id, cat, fields)| {
            let crowded = cat == "pv";
            json!({"id": id, "name": format!("{id} ({cat})"), "category": {"id": cat, "name": cat},
                   "coverage": if crowded { 1.0 } else { 0.7 }, "valueScore": if crowded { 1.0 } else { 5.0 },
                   "userCount": if crowded { 50000 } else { 900 }, "alphaCount": if crowded { 900000 } else { 4000 },
                   "fieldCount": fields.len()})
        })
        .collect();
    axum::Json(json!({"count": results.len(), "results": results})).into_response()
}

async fn data_fields(State(state): State<Shared>, headers: HeaderMap, RawQuery(q): RawQuery) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let q = query_map(&q.unwrap_or_default());
    let region = q.get("region").cloned().unwrap_or_default();
    let dataset = q.get("dataset.id").cloned();
    let limit: usize = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50);
    let offset: usize = q.get("offset").and_then(|v| v.parse().ok()).unwrap_or(0);
    let untouched = s.cfg.untouched.clone();
    let all: Vec<Value> = s
        .cfg
        .access
        .iter()
        .filter(|r| r.region.eq_ignore_ascii_case(&region))
        .flat_map(|r| r.datasets.iter())
        .filter(|(id, _, _)| dataset.as_ref().is_none_or(|d| d == id))
        .flat_map(|(id, cat, fields)| {
            let untouched = untouched.clone();
            fields.iter().map(move |f| {
                let kind = if f == "industry" { "GROUP" } else if f.starts_with("nws") { "VECTOR" } else { "MATRIX" };
                let (users, alphas) = if untouched.contains(f) { (0, 0) } else { (10, 100) };
                json!({"id": f, "description": format!("{f} (mock)"), "dataset": {"id": id}, "category": {"id": cat},
                       "type": kind, "coverage": if cat == "pv" { 1.0 } else { 0.71 }, "dateCoverage": 0.98,
                       "userCount": users, "alphaCount": alphas})
            })
        })
        .collect();
    let count = all.len();
    let page: Vec<Value> = all.into_iter().skip(offset).take(limit).collect();
    axum::Json(json!({"count": count, "results": page})).into_response()
}

async fn operators(State(state): State<Shared>, headers: HeaderMap) -> Response {
    let mut s = lock(&state);
    if !authorized(&mut s, &headers) {
        return unauthorized();
    }
    let op = |name: &str, def: &str, cat: &str, scope: &[&str]| json!({"name": name, "definition": def, "category": cat, "scope": scope, "description": format!("{name} (mock)")});
    let regular: &[&str] = &["REGULAR", "COMBO"];
    let mut list = vec![
        op(
            "rank",
            "rank(x, rate=2)",
            "Cross Sectional",
            &["REGULAR", "COMBO", "SELECTION"],
        ),
        op("generate_stats", "generate_stats(alpha)", "Special", &["COMBO"]),
        op("vec_avg", "vec_avg(x)", "Vector", &["REGULAR"]),
    ];
    for (def, category) in [
        ("zscore(x)", "Cross Sectional"),
        ("winsorize(x, std=4)", "Cross Sectional"),
        ("ts_mean(x, d)", "Time Series"),
        ("ts_rank(x, d, constant = 0)", "Time Series"),
        ("ts_delta(x, d)", "Time Series"),
        ("ts_zscore(x, d)", "Time Series"),
        ("ts_std_dev(x, d)", "Time Series"),
        ("ts_av_diff(x, d)", "Time Series"),
        ("ts_sum(x, d)", "Time Series"),
        ("ts_decay_linear(x, d, dense = false)", "Time Series"),
        ("ts_corr(x, y, d)", "Time Series"),
        ("ts_backfill(x, lookback = d, k=1)", "Time Series"),
        ("group_rank(x, group)", "Group"),
        ("group_neutralize(x, group)", "Group"),
        ("group_zscore(x, group)", "Group"),
        ("abs(x)", "Arithmetic"),
        ("log(x)", "Arithmetic"),
        ("sign(x)", "Arithmetic"),
        ("add(x, y, filter = false)", "Arithmetic"),
        ("subtract(x, y, filter=false)", "Arithmetic"),
        ("multiply(x, y, ..., filter=false)", "Arithmetic"),
        ("divide(x, y)", "Arithmetic"),
    ] {
        let name = def.split('(').next().unwrap_or(def);
        list.push(op(name, def, category, regular));
    }
    axum::Json(json!(list)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_round_trips() {
        for t in [0_i64, 1_700_000_000, 1_760_000_000, 951_782_400] {
            assert_eq!(parse_rfc3339(&rfc3339(t)), Some(t), "{t}");
        }
        assert_eq!(rfc3339(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    #[test]
    fn deterministic_results() {
        assert_eq!(stats_for("rank(close)"), stats_for("rank(close)"));
        assert_eq!(
            stats_for("/* idea */\nclose_rank = rank(close);\n-close_rank"),
            stats_for("-rank(close)")
        );
        assert_eq!(daily_pnl("A1", 10), daily_pnl("A1", 10));
        assert_ne!(daily_pnl("A1", 10), daily_pnl("A2", 10));
    }
}
