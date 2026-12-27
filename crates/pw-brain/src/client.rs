//! The HTTP client.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use reqwest::header::{ACCEPT, AUTHORIZATION, COOKIE, HeaderMap, LOCATION, SET_COOKIE, WWW_AUTHENTICATE};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

use crate::account::{
    Activity, ActivityKind, PyramidCount, PyramidMultiplier, parse_pyramid_counts, parse_pyramid_multipliers,
};
use crate::error::{BrainError, Result};
use crate::limits::{RateLimits, retry_after};
use crate::model::{
    Alpha, AlphaQuery, AuthInfo, AuthOutcome, AuthSession, Check, Competition, Page, SelectionCount,
    SelectionQuery, SimulationPoll, SimulationRequest, SimulationResult,
};
use crate::recordset::RecordSet;

/// Production API root.
pub const DEFAULT_BASE_URL: &str = "https://api.worldquantbrain.com";

/// `Accept` header ACE Studio sends for versioned list endpoints.
const ACCEPT_V4: &str = "application/json;version=4.0";

/// A finished call, reported to the [`Observer`]. `endpoint` is a template such as `/alphas/{id}`, so
/// logs never contain alpha IDs or expressions.
#[derive(Debug, Clone)]
pub struct CallRecord {
    pub method: Method,
    pub endpoint: &'static str,
    pub status: Option<u16>,
    pub latency: Duration,
    pub limits: RateLimits,
    /// What BRAIN answered, in short: its message for an error (up to 300 characters), "still
    /// processing" with the wait it asked for, or the network error. `None` for a plain success.
    pub detail: Option<String>,
}

/// Methods a probe may use: nothing that changes state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeMethod {
    Get,
    Options,
}

/// What a probe saw. `headers` maps lower-case names to values, with sensitive values masked.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeResponse {
    pub status: u16,
    pub headers: std::collections::BTreeMap<String, String>,
    pub body: Option<Value>,
}

/// Receives every call for logging and for the quota/rate governor.
pub trait Observer: Send + Sync {
    fn on_call(&self, call: &CallRecord);
    /// BRAIN answered 429 (a rate limit, not the concurrency limit), asking to come back after
    /// `retry_after` when it said.
    fn on_rate_limited(&self, _endpoint: &'static str, _retry_after: Option<Duration>) {}
    /// How long every request must still wait before going out (all BRAIN work pauses after a
    /// rate limit). `None` lets it go.
    fn hold(&self) -> Option<Duration> {
        None
    }
}

/// Forwards every call to several observers, in order (for example the governor and the call log).
pub struct Observers(pub Vec<Arc<dyn Observer>>);

impl Observer for Observers {
    fn on_call(&self, call: &CallRecord) {
        for o in &self.0 {
            o.on_call(call);
        }
    }
    fn on_rate_limited(&self, endpoint: &'static str, retry_after: Option<Duration>) {
        for o in &self.0 {
            o.on_rate_limited(endpoint, retry_after);
        }
    }
    fn hold(&self) -> Option<Duration> {
        self.0.iter().filter_map(|o| o.hold()).max()
    }
}

/// Either the resource, or BRAIN asking us to come back after a delay (`Retry-After`).
#[derive(Debug, Clone, PartialEq)]
pub enum Fetch<T> {
    Ready(T),
    Wait(Duration),
}

impl<T> Fetch<T> {
    pub fn ready(self) -> Option<T> {
        match self {
            Fetch::Ready(t) => Some(t),
            Fetch::Wait(_) => None,
        }
    }
}

/// A simulation accepted by BRAIN.
#[derive(Debug, Clone, PartialEq)]
pub struct Created {
    /// Absolute URL to poll for progress.
    pub location: Url,
    pub limits: RateLimits,
}

/// Correlation table with its extremes (`/correlations/self` and `/correlations/prod`).
#[derive(Debug, Clone, PartialEq)]
pub struct Correlations {
    pub table: RecordSet,
    pub max: Option<f64>,
    pub min: Option<f64>,
}

/// Account scope for catalog queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogScope {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
}

/// Client for the BRAIN API. Cheap to clone; clones share the connection pool and session token.
#[derive(Clone)]
pub struct BrainClient {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    base: Url,
    token: RwLock<Option<String>>,
    observer: Option<Arc<dyn Observer>>,
    /// BRAIN's own time from the last response's `Date` header (unix seconds), and when it came.
    server_clock: std::sync::Mutex<Option<(u64, Instant)>>,
}

impl std::fmt::Debug for BrainClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrainClient")
            .field("base", &self.inner.base.as_str())
            .finish_non_exhaustive()
    }
}

impl BrainClient {
    pub fn new(base: &str) -> Result<Self> {
        Self::with_observer(base, None)
    }

    pub fn with_observer(base: &str, observer: Option<Arc<dyn Observer>>) -> Result<Self> {
        let base = Url::parse(base).map_err(|e| BrainError::Decode(format!("invalid base URL: {e}")))?;
        let http = reqwest::Client::builder()
            .user_agent(concat!("Pitwall/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base,
                token: RwLock::new(None),
                observer,
                server_clock: std::sync::Mutex::new(None),
            }),
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.inner.base
    }

    /// BRAIN's current time (unix seconds), from the `Date` header of its last response and the
    /// time since: a clock the user's computer cannot set. `None` before any response.
    pub fn server_now(&self) -> Option<u64> {
        let guard = self.inner.server_clock.lock().ok()?;
        let (at, seen) = (*guard)?;
        Some(at + seen.elapsed().as_secs())
    }

    fn note_server_time(&self, headers: &reqwest::header::HeaderMap) {
        if let Some(t) = server_time(headers)
            && let Ok(mut g) = self.inner.server_clock.lock()
        {
            *g = Some((t, Instant::now()));
        }
    }

    /// Installs (or clears) the session token. Only the session manager should call this.
    pub fn set_token(&self, token: Option<String>) {
        if let Ok(mut t) = self.inner.token.write() {
            *t = token;
        }
    }

    pub fn has_token(&self) -> bool {
        self.inner.token.read().is_ok_and(|t| t.is_some())
    }

    fn url(&self, path: &str) -> Result<Url> {
        self.inner
            .base
            .join(path)
            .map_err(|e| BrainError::Decode(format!("bad path {path}: {e}")))
    }

    fn request(&self, method: Method, url: Url) -> RequestBuilder {
        let mut rb = self.inner.http.request(method, url);
        if let Ok(guard) = self.inner.token.read()
            && let Some(token) = guard.as_ref()
        {
            rb = rb.header(COOKIE, format!("t={token}"));
        }
        rb
    }

    /// Sends a request and reports it to the observer. Does not interpret the status. While BRAIN
    /// asked everyone to wait (a 429), the request waits first; signing in never does.
    async fn send(&self, endpoint: &'static str, rb: RequestBuilder) -> Result<Response> {
        if let Some(observer) = &self.inner.observer
            && !endpoint.starts_with("/authentication")
        {
            while let Some(wait) = observer.hold().filter(|d| !d.is_zero()) {
                // In short steps, so a hold lifted early (or extended) is seen.
                tokio::time::sleep(wait.min(Duration::from_secs(5))).await;
            }
        }
        let started = Instant::now();
        let (client, request) = rb.build_split();
        let request = request?;
        let method = request.method().clone();
        let mut detail: Option<String> = None;
        let executed = client.execute(request).await;
        if let Ok(resp) = &executed {
            self.note_server_time(resp.headers());
        }
        let outcome = match executed {
            // An error is read here (a 429 to tell a rate limit, where everything pauses, from the
            // concurrency limit, where only new simulations wait), its message kept for the log,
            // then handed on unchanged.
            Ok(resp) if resp.status().is_client_error() || resp.status().is_server_error() => {
                let (status, version, headers) = (resp.status(), resp.version(), resp.headers().clone());
                let body = resp.bytes().await.unwrap_or_default();
                let text = String::from_utf8_lossy(&body);
                if status == StatusCode::TOO_MANY_REQUESTS {
                    let concurrent = text.to_ascii_uppercase().contains("CONCURRENT");
                    if !concurrent && let Some(observer) = &self.inner.observer {
                        observer.on_rate_limited(endpoint, retry_after(&headers));
                    }
                }
                let message = text.split_whitespace().collect::<Vec<_>>().join(" ");
                detail = Some(if message.is_empty() {
                    status.canonical_reason().unwrap_or("error").to_string()
                } else {
                    truncate(&message, 300)
                });
                let mut rebuilt = http::Response::builder().status(status).version(version);
                for (k, v) in &headers {
                    rebuilt = rebuilt.header(k, v);
                }
                rebuilt
                    .body(body)
                    .map(Response::from)
                    .map_err(|e| BrainError::Decode(format!("could not read a {status} response: {e}")))
                    .map(Ok)?
            }
            Ok(resp) => {
                if let Some(wait) = retry_after(resp.headers()) {
                    detail = Some(format!(
                        "still processing: asked to come back in {}s",
                        wait.as_secs()
                    ));
                }
                Ok(resp)
            }
            Err(e) => {
                detail = Some(truncate(&e.to_string(), 300));
                Err(e)
            }
        };
        if let Some(observer) = &self.inner.observer {
            observer.on_call(&CallRecord {
                method,
                endpoint,
                status: outcome.as_ref().ok().map(|r| r.status().as_u16()),
                latency: started.elapsed(),
                limits: outcome
                    .as_ref()
                    .map(|r| RateLimits::from_headers(r.headers()))
                    .unwrap_or_default(),
                detail,
            });
        }
        Ok(outcome?)
    }

    /// Maps error statuses to [`BrainError`]; passes successes through.
    async fn ok(resp: Response) -> Result<Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let headers = resp.headers().clone();
        let body = resp.text().await.unwrap_or_default();
        Err(match status {
            StatusCode::UNAUTHORIZED => BrainError::Unauthorized,
            StatusCode::TOO_MANY_REQUESTS if body.to_ascii_uppercase().contains("CONCURRENT") => {
                BrainError::ConcurrencyLimit
            }
            StatusCode::TOO_MANY_REQUESTS => BrainError::RateLimited {
                retry_after: retry_after(&headers),
            },
            StatusCode::BAD_REQUEST => {
                BrainError::Validation(serde_json::from_str(&body).unwrap_or(Value::String(body)))
            }
            _ => BrainError::Http {
                status: status.as_u16(),
                body: truncate(&body, 2000),
            },
        })
    }

    async fn json<T: DeserializeOwned>(resp: Response) -> Result<T> {
        let bytes = resp.bytes().await?;
        serde_json::from_slice(&bytes)
            .map_err(|e| BrainError::Decode(format!("{e}: {}", truncate_bytes(&bytes))))
    }

    /// GET a resource that may answer with `Retry-After` while it is being prepared.
    async fn fetch_json(&self, endpoint: &'static str, url: Url, accept_v4: bool) -> Result<Fetch<Value>> {
        let mut rb = self.request(Method::GET, url);
        if accept_v4 {
            rb = rb.header(ACCEPT, ACCEPT_V4);
        }
        let resp = Self::ok(self.send(endpoint, rb).await?).await?;
        if let Some(wait) = retry_after(resp.headers()) {
            return Ok(Fetch::Wait(wait));
        }
        let bytes = resp.bytes().await?;
        if bytes.is_empty() {
            return Ok(Fetch::Ready(Value::Null));
        }
        serde_json::from_slice(&bytes)
            .map(Fetch::Ready)
            .map_err(|e| BrainError::Decode(format!("{e}: {}", truncate_bytes(&bytes))))
    }

    // ── API discovery ──────────────────────────────────────────────────────────────────────────

    /// A read-only request for learning the API's shape (`pitwall probe`, `pitwall doctor`). Only GET
    /// and OPTIONS can be sent. The response keeps header values only for non-sensitive headers (rate
    /// limits, caching, content type); cookies and every other header are reduced to `<present>`.
    pub async fn probe(
        &self,
        endpoint: &'static str,
        method: ProbeMethod,
        path_and_query: &str,
        accept_v4: bool,
        extra_headers: &[(&str, &str)],
    ) -> Result<ProbeResponse> {
        let url = self.url(path_and_query)?;
        let method = match method {
            ProbeMethod::Get => Method::GET,
            ProbeMethod::Options => Method::OPTIONS,
        };
        let mut rb = self.request(method, url);
        if accept_v4 {
            rb = rb.header(ACCEPT, ACCEPT_V4);
        }
        for (k, v) in extra_headers {
            rb = rb.header(*k, *v);
        }
        let resp = self.send(endpoint, rb).await?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(name, value)| {
                let n = name.as_str().to_ascii_lowercase();
                let keep = n.starts_with("x-ratelimit")
                    || matches!(
                        n.as_str(),
                        "retry-after"
                            | "etag"
                            | "last-modified"
                            | "cache-control"
                            | "content-type"
                            | "allow"
                            | "www-authenticate"
                            | "vary"
                    );
                let v = if keep {
                    value.to_str().unwrap_or("<binary>").to_string()
                } else {
                    "<present>".into()
                };
                (n, v)
            })
            .collect();
        let bytes = resp.bytes().await?;
        let body = serde_json::from_slice(&bytes).ok();
        Ok(ProbeResponse {
            status,
            headers,
            body,
        })
    }

    // ── Authentication ───────────────────────────────────────────────────────────────────────────

    fn basic(email: &str, password: &str) -> String {
        let raw = format!("{email}:{password}");
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw))
    }

    /// Signs in with email and password. On success the client starts using the new token.
    /// `expiry_secs` asks for a token lifetime (BRAIN accepts 1–14,400 seconds).
    pub async fn authenticate(
        &self,
        email: &str,
        password: &str,
        expiry_secs: Option<u32>,
    ) -> Result<AuthOutcome> {
        let url = self.url("/authentication")?;
        let mut rb = self
            .inner
            .http
            .post(url.clone())
            .header(AUTHORIZATION, Self::basic(email, password));
        if let Some(e) = expiry_secs {
            rb = rb.json(&serde_json::json!({ "expiry": e.clamp(1, 14_400) }));
        }
        let resp = self.send("/authentication", rb).await?;
        self.read_auth_outcome(resp, &url).await
    }

    /// Completes a biometric sign-in after the user finished Persona in the browser.
    /// Returns `Ok(None)` while the check is not complete yet.
    pub async fn complete_biometric(
        &self,
        url: &Url,
        email: &str,
        password: &str,
    ) -> Result<Option<AuthSession>> {
        let rb = self
            .inner
            .http
            .post(url.clone())
            .header(AUTHORIZATION, Self::basic(email, password));
        let resp = self.send("/authentication/persona", rb).await?;
        match self.read_auth_outcome(resp, url).await? {
            AuthOutcome::Authenticated(s) => Ok(Some(s)),
            AuthOutcome::BiometricRequired { .. } | AuthOutcome::InvalidCredentials => Ok(None),
            AuthOutcome::CaptchaRequired => Err(BrainError::CaptchaRequired),
        }
    }

    async fn read_auth_outcome(&self, resp: Response, request_url: &Url) -> Result<AuthOutcome> {
        let status = resp.status();
        if status == StatusCode::CREATED || status == StatusCode::OK {
            let token = token_from_cookies(resp.headers()).ok_or_else(|| {
                BrainError::Decode("sign-in succeeded but no session cookie was set".into())
            })?;
            let body: Value = Self::json(resp).await?;
            let info =
                auth_info(&body).ok_or_else(|| BrainError::Decode("sign-in response without user".into()))?;
            self.set_token(Some(token.clone()));
            return Ok(AuthOutcome::Authenticated(AuthSession { token, info }));
        }
        if status == StatusCode::UNAUTHORIZED {
            let headers = resp.headers().clone();
            let is_persona = headers
                .get(WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.eq_ignore_ascii_case("persona"));
            if is_persona {
                let location = headers
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| BrainError::Decode("biometric challenge without a Location".into()))?;
                let url = request_url
                    .join(location)
                    .map_err(|e| BrainError::Decode(format!("bad biometric URL: {e}")))?;
                return Ok(AuthOutcome::BiometricRequired { url });
            }
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            if body.get("recaptcha").is_some() {
                return Ok(AuthOutcome::CaptchaRequired);
            }
            return Ok(AuthOutcome::InvalidCredentials);
        }
        Self::ok(resp).await?;
        Err(BrainError::Decode(format!("unexpected sign-in status {status}")))
    }

    /// The current session, or `None` when the token is missing or expired.
    pub async fn auth_status(&self) -> Result<Option<AuthInfo>> {
        if !self.has_token() {
            return Ok(None);
        }
        let resp = self
            .send(
                "/authentication",
                self.request(Method::GET, self.url("/authentication")?),
            )
            .await?;
        match resp.status() {
            StatusCode::NO_CONTENT | StatusCode::UNAUTHORIZED => Ok(None),
            s if s.is_success() => Ok(auth_info(&Self::json::<Value>(resp).await?)),
            _ => Self::ok(resp).await.map(|_| None),
        }
    }

    /// Signs out and forgets the token.
    pub async fn sign_out(&self) -> Result<()> {
        if self.has_token() {
            let resp = self
                .send(
                    "/authentication",
                    self.request(Method::DELETE, self.url("/authentication")?),
                )
                .await?;
            if !matches!(resp.status(), StatusCode::UNAUTHORIZED) {
                Self::ok(resp).await?;
            }
        }
        self.set_token(None);
        Ok(())
    }

    // ── Simulations ──────────────────────────────────────────────────────────────────────────────

    /// The settings schema and allowed values for this account (`OPTIONS /simulations`).
    pub async fn simulation_options(&self) -> Result<Value> {
        let resp = Self::ok(
            self.send(
                "/simulations",
                self.request(Method::OPTIONS, self.url("/simulations")?),
            )
            .await?,
        )
        .await?;
        Self::json(resp).await
    }

    /// Starts one simulation, or a multi-simulation of 2–10 compatible requests.
    pub async fn create_simulation(&self, requests: &[SimulationRequest]) -> Result<Created> {
        let body = match requests {
            [] => return Err(BrainError::Decode("no simulation requests".into())),
            [one] => serde_json::to_value(one),
            many if many.len() <= 10 => serde_json::to_value(many),
            _ => {
                return Err(BrainError::Decode(
                    "a multi-simulation holds at most 10 requests".into(),
                ));
            }
        }
        .map_err(|e| BrainError::Decode(e.to_string()))?;
        let rb = self.request(Method::POST, self.url("/simulations")?).json(&body);
        let resp = Self::ok(self.send("/simulations", rb).await?).await?;
        let limits = RateLimits::from_headers(resp.headers());
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| BrainError::Decode("simulation accepted without a Location".into()))?;
        let location = self
            .inner
            .base
            .join(location)
            .map_err(|e| BrainError::Decode(e.to_string()))?;
        Ok(Created { location, limits })
    }

    /// Polls a simulation once.
    pub async fn poll_simulation(&self, location: &Url) -> Result<SimulationPoll> {
        let resp = Self::ok(
            self.send("/simulations/{id}", self.request(Method::GET, location.clone()))
                .await?,
        )
        .await?;
        let wait = retry_after(resp.headers());
        let body: Value = Self::json(resp).await?;
        let progress = body.get("progress").and_then(Value::as_f64);
        if let Some(wait) = wait {
            return Ok(SimulationPoll::Pending {
                retry_after: wait,
                progress,
            });
        }
        // Retry-After paces polling; it is not the state. BRAIN can answer WORKING without it, so a
        // status that is still running (with no alpha yet) is pending too.
        let status = body
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_ascii_uppercase();
        let running = matches!(
            status.as_str(),
            "WAITING"
                | "SIMULATING"
                | "WORKING"
                | "RUNNING"
                | "PENDING"
                | "QUEUED"
                | "IN_PROGRESS"
                | "PROCESSING"
        );
        if running && body.get("alpha").is_none_or(Value::is_null) {
            return Ok(SimulationPoll::Pending {
                retry_after: std::time::Duration::from_millis(1_500),
                progress,
            });
        }
        let mut result: SimulationResult =
            serde_json::from_value(body).map_err(|e| BrainError::Decode(e.to_string()))?;
        if result.id.is_empty() {
            result.id = location
                .path_segments()
                .and_then(|mut p| p.next_back())
                .unwrap_or_default()
                .to_string();
        }
        Ok(SimulationPoll::Finished(result))
    }

    /// Asks BRAIN to cancel a simulation that is waiting or running (`DELETE` on its progress
    /// location). `true` when BRAIN accepted; `false` when it has nothing to cancel there (already
    /// finished, or cancelling is not offered: 404, 405, 409). A cancelled simulation's slot may
    /// take a little while to free on BRAIN's side.
    pub async fn cancel_simulation(&self, location: &Url) -> Result<bool> {
        let resp = self
            .send(
                "/simulations/{id}",
                self.request(Method::DELETE, location.clone()),
            )
            .await?;
        match resp.status().as_u16() {
            200..=299 => Ok(true),
            404 | 405 | 409 | 410 => Ok(false),
            _ => Self::ok(resp).await.map(|_| true),
        }
    }

    /// Polls a simulation by ID, typically a child of a finished multi-simulation. A child can still be
    /// in progress briefly after its parent reports completion, so this returns a poll result too.
    pub async fn poll_simulation_id(&self, id: &str) -> Result<SimulationPoll> {
        let url = self.url(&format!("/simulations/{}", seg(id)))?;
        self.poll_simulation(&url).await
    }

    // ── Alphas ───────────────────────────────────────────────────────────────────────────────────

    pub async fn get_alpha(&self, id: &str) -> Result<Fetch<Alpha>> {
        decode_fetch(self.get_raw_alpha(id).await?)
    }

    pub async fn get_raw_alpha(&self, id: &str) -> Result<Fetch<Value>> {
        let url = self.url(&format!("/alphas/{}", seg(id)))?;
        self.fetch_json("/alphas/{id}", url, false).await
    }

    pub async fn recordset(&self, id: &str, name: &str) -> Result<Fetch<RecordSet>> {
        let url = self.url(&format!("/alphas/{}/recordsets/{}", seg(id), seg(name)))?;
        match self
            .fetch_json("/alphas/{id}/recordsets/{name}", url, false)
            .await?
        {
            Fetch::Wait(d) => Ok(Fetch::Wait(d)),
            Fetch::Ready(v) => RecordSet::from_json(v).map(Fetch::Ready),
        }
    }

    /// How many of your alphas a SuperAlpha selection picks (`GET /simulations/super-selection`),
    /// without simulating anything. BRAIN answers `{count, message}` and lists picked alphas under
    /// `results` (up to `limit`); the ids it lists are read and the whole answer is returned.
    pub async fn super_selection(&self, q: &SelectionQuery<'_>) -> Result<Fetch<SelectionCount>> {
        let mut url = self.url("/simulations/super-selection")?;
        url.query_pairs_mut()
            .append_pair("settings.instrumentType", q.instrument_type)
            .append_pair("settings.region", q.region)
            .append_pair("settings.delay", &q.delay.to_string())
            .append_pair("selection", q.selection)
            .append_pair("limit", &q.list.clamp(1, 1000).to_string())
            .append_pair("selectionLimit", &q.selection_limit.to_string())
            .append_pair("selectionHandling", q.selection_handling);
        match self
            .fetch_json("/simulations/super-selection", url, false)
            .await?
        {
            Fetch::Wait(d) => Ok(Fetch::Wait(d)),
            Fetch::Ready(v) => Ok(Fetch::Ready(SelectionCount {
                count: v.get("count").and_then(Value::as_u64).map(|c| c as u32),
                message: v
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                alpha_ids: listed_ids(&v),
                raw: v,
            })),
        }
    }

    /// Submission checks (`GET /alphas/{id}/check`).
    pub async fn check(&self, id: &str) -> Result<Fetch<Vec<Check>>> {
        let url = self.url(&format!("/alphas/{}/check", seg(id)))?;
        match self.fetch_json("/alphas/{id}/check", url, false).await? {
            Fetch::Wait(d) => Ok(Fetch::Wait(d)),
            Fetch::Ready(v) => {
                let checks = v
                    .get("is")
                    .and_then(|is| is.get("checks"))
                    .cloned()
                    .unwrap_or(Value::Array(vec![]));
                serde_json::from_value(checks)
                    .map(Fetch::Ready)
                    .map_err(|e| BrainError::Decode(e.to_string()))
            }
        }
    }

    pub async fn self_correlation(&self, id: &str) -> Result<Fetch<Correlations>> {
        self.correlations(id, "self", "/alphas/{id}/correlations/self")
            .await
    }

    pub async fn prod_correlation(&self, id: &str) -> Result<Fetch<Correlations>> {
        self.correlations(id, "prod", "/alphas/{id}/correlations/prod")
            .await
    }

    async fn correlations(
        &self,
        id: &str,
        kind: &str,
        endpoint: &'static str,
    ) -> Result<Fetch<Correlations>> {
        let url = self.url(&format!("/alphas/{}/correlations/{kind}", seg(id)))?;
        match self.fetch_json(endpoint, url, false).await? {
            Fetch::Wait(d) => Ok(Fetch::Wait(d)),
            Fetch::Ready(v) => {
                let max = v.get("max").and_then(Value::as_f64);
                let min = v.get("min").and_then(Value::as_f64);
                Ok(Fetch::Ready(Correlations {
                    table: RecordSet::from_json(v)?,
                    max,
                    min,
                }))
            }
        }
    }

    /// How adding the alpha would change your merged performance
    /// (`GET /users/self/alphas/{id}/before-and-after-performance`; shape to verify, kept raw).
    pub async fn before_after_performance(&self, id: &str) -> Result<Fetch<Value>> {
        let url = self.url(&format!(
            "/users/self/alphas/{}/before-and-after-performance",
            seg(id)
        ))?;
        self.fetch_json("/users/self/alphas/{id}/before-and-after-performance", url, false)
            .await
    }

    /// Updates alpha properties with a JSON patch such as `{"tags": ["x"], "color": "GREEN"}`.
    pub async fn set_properties(&self, id: &str, patch: &Value) -> Result<Value> {
        let url = self.url(&format!("/alphas/{}", seg(id)))?;
        let resp = Self::ok(
            self.send("/alphas/{id}", self.request(Method::PATCH, url).json(patch))
                .await?,
        )
        .await?;
        Self::json(resp).await
    }

    /// Asks BRAIN to submit an alpha. Poll [`Self::submission_status`] while it returns `Wait`.
    pub async fn submit(&self, id: &str) -> Result<Fetch<bool>> {
        let url = self.url(&format!("/alphas/{}/submit", seg(id)))?;
        let resp = self
            .send("/alphas/{id}/submit", self.request(Method::POST, url))
            .await?;
        submission_outcome(resp).await
    }

    pub async fn submission_status(&self, id: &str) -> Result<Fetch<bool>> {
        let url = self.url(&format!("/alphas/{}/submit", seg(id)))?;
        let resp = self
            .send("/alphas/{id}/submit", self.request(Method::GET, url))
            .await?;
        submission_outcome(resp).await
    }

    /// Tag equality follows the BRAIN Alpha-list UI's singular `tag` parameter.
    pub async fn alphas_with_tag(&self, tag: &str, hidden: bool) -> Result<Page<Alpha>> {
        let mut url = self.url("/users/self/alphas")?;
        url.query_pairs_mut()
            .append_pair("limit", "8")
            .append_pair("offset", "0")
            .append_pair("hidden", if hidden { "true" } else { "false" })
            .append_pair("tag", tag);
        match self.fetch_json("/users/self/alphas", url, true).await? {
            Fetch::Ready(body) => {
                serde_json::from_value(body).map_err(|err| BrainError::Decode(err.to_string()))
            }
            Fetch::Wait(wait) => Err(BrainError::RateLimited {
                retry_after: Some(wait),
            }),
        }
    }

    pub async fn spc_submissions(&self, offset: u32) -> Result<Page<Value>> {
        let mut url = self.url("/competitions/spc/submissions")?;
        url.query_pairs_mut()
            .append_pair("limit", "25")
            .append_pair("offset", &offset.to_string());
        self.page("/competitions/spc/submissions", url).await
    }

    pub async fn spc_submission_options(&self) -> Result<Value> {
        let url = self.url("/competitions/spc/submissions")?;
        let response = self
            .send(
                "/competitions/spc/submissions",
                self.request(Method::OPTIONS, url),
            )
            .await?;
        Self::json(Self::ok(response).await?).await
    }

    pub async fn spc_submit(&self, body: &Value) -> Result<Value> {
        let url = self.url("/competitions/spc/submissions")?;
        let response = self
            .send(
                "/competitions/spc/submissions",
                self.request(Method::POST, url).json(body),
            )
            .await?;
        Self::json(Self::ok(response).await?).await
    }

    pub async fn spc_set_weight(&self, id: &str, weight: f64) -> Result<()> {
        let url = self.url(&format!("/competitions/spc/submissions/{}", seg(id)))?;
        let request = self
            .request(Method::PATCH, url)
            .json(&serde_json::json!({"weight": weight}));
        Self::ok(self.send("/competitions/spc/submissions/{id}", request).await?).await?;
        Ok(())
    }

    /// A page of events BRAIN considers current or upcoming for this account.
    pub async fn competitions(
        &self,
        now: chrono::DateTime<chrono::Utc>,
        offset: u32,
    ) -> Result<Page<Competition>> {
        let mut url = self.url("/competitions")?;
        let date = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        url.set_query(Some(&format!("limit=50&offset={offset}&endDate!<{date}")));
        match self.fetch_json("/competitions", url, false).await? {
            Fetch::Ready(body) => {
                serde_json::from_value(body).map_err(|err| BrainError::Decode(err.to_string()))
            }
            Fetch::Wait(wait) => Err(BrainError::RateLimited {
                retry_after: Some(wait),
            }),
        }
    }

    pub async fn competition(&self, id: &str) -> Result<Competition> {
        let url = self.url(&format!("/competitions/{}", seg(id)))?;
        match self.fetch_json("/competitions/{id}", url, false).await? {
            Fetch::Ready(body) => {
                serde_json::from_value(body).map_err(|err| BrainError::Decode(err.to_string()))
            }
            Fetch::Wait(wait) => Err(BrainError::RateLimited {
                retry_after: Some(wait),
            }),
        }
    }

    /// One page of your own alphas.
    pub async fn list_alphas(&self, query: &AlphaQuery) -> Result<Page<Value>> {
        let mut url = self.url("/users/self/alphas")?;
        url.set_query(Some(&query.to_query_string()));
        match self.fetch_json("/users/self/alphas", url, true).await? {
            Fetch::Ready(v) => serde_json::from_value(v).map_err(|e| BrainError::Decode(e.to_string())),
            Fetch::Wait(d) => Err(BrainError::RateLimited { retry_after: Some(d) }),
        }
    }

    // ── Account activity ─────────────────────────────────────────────────────────────────────────

    /// Your daily simulations or submissions from the day after `since` (`YYYY-MM-DD`) on.
    pub async fn activity(&self, kind: ActivityKind, since: Option<&str>) -> Result<Activity> {
        let mut url = self.url(kind.path())?;
        if let Some(d) = since {
            url.query_pairs_mut().append_pair("date>", d);
        }
        let v = self.ready(kind.path(), url).await?;
        Ok(Activity::parse(&v))
    }

    /// The pyramids holding your alphas submitted between two days (`YYYY-MM-DD`), with how many.
    pub async fn pyramid_alphas(&self, start: &str, end: &str) -> Result<Vec<PyramidCount>> {
        let mut url = self.url("/users/self/activities/pyramid-alphas")?;
        url.query_pairs_mut()
            .append_pair("startDate", start)
            .append_pair("endDate", end);
        let v = self.ready("/users/self/activities/pyramid-alphas", url).await?;
        Ok(parse_pyramid_counts(&v))
    }

    /// Every pyramid's current multiplier.
    pub async fn pyramid_multipliers(&self) -> Result<Vec<PyramidMultiplier>> {
        let url = self.url("/users/self/activities/pyramid-multipliers")?;
        let v = self
            .ready("/users/self/activities/pyramid-multipliers", url)
            .await?;
        Ok(parse_pyramid_multipliers(&v))
    }

    /// Your Genius level (`GET /users/self`). Only the level is read: nothing personal is kept.
    pub async fn genius_level(&self) -> Result<Option<String>> {
        let url = self.url("/users/self")?;
        let v = self.ready("/users/self", url).await?;
        Ok(["geniusLevel", "level"]
            .iter()
            .find_map(|k| v.get(*k).and_then(Value::as_str))
            .map(str::to_string))
    }

    async fn ready(&self, endpoint: &'static str, url: Url) -> Result<Value> {
        match self.fetch_json(endpoint, url, false).await? {
            Fetch::Ready(v) => Ok(v),
            Fetch::Wait(d) => Err(BrainError::RateLimited { retry_after: Some(d) }),
        }
    }

    // ── Catalog ──────────────────────────────────────────────────────────────────────────────────

    fn scoped(&self, path: &str, scope: &CatalogScope) -> Result<Url> {
        let mut url = self.url(path)?;
        url.query_pairs_mut()
            .append_pair("instrumentType", &scope.instrument_type)
            .append_pair("region", &scope.region)
            .append_pair("delay", &scope.delay.to_string())
            .append_pair("universe", &scope.universe);
        Ok(url)
    }

    pub async fn datasets(&self, scope: &CatalogScope) -> Result<Page<Value>> {
        let url = self.scoped("/data-sets", scope)?;
        self.page("/data-sets", url).await
    }

    pub async fn data_fields(
        &self,
        scope: &CatalogScope,
        dataset_id: Option<&str>,
        limit: u32,
        offset: u32,
    ) -> Result<Page<Value>> {
        let mut url = self.scoped("/data-fields", scope)?;
        {
            let mut q = url.query_pairs_mut();
            if let Some(d) = dataset_id {
                q.append_pair("dataset.id", d);
            }
            q.append_pair("limit", &limit.clamp(1, 50).to_string())
                .append_pair("offset", &offset.to_string());
        }
        self.page("/data-fields", url).await
    }

    async fn page(&self, endpoint: &'static str, url: Url) -> Result<Page<Value>> {
        match self.fetch_json(endpoint, url, true).await? {
            Fetch::Ready(v) => serde_json::from_value(v).map_err(|e| BrainError::Decode(e.to_string())),
            Fetch::Wait(d) => Err(BrainError::RateLimited { retry_after: Some(d) }),
        }
    }

    /// The operator catalog for this account.
    pub async fn operators(&self) -> Result<Vec<Value>> {
        let resp = Self::ok(
            self.send("/operators", self.request(Method::GET, self.url("/operators")?))
                .await?,
        )
        .await?;
        let v: Value = Self::json(resp).await?;
        match v {
            Value::Array(items) => Ok(items),
            Value::Object(mut o) => match o.remove("results") {
                Some(Value::Array(items)) => Ok(items),
                _ => Err(BrainError::Decode("operators response without a list".into())),
            },
            _ => Err(BrainError::Decode("operators response without a list".into())),
        }
    }
}

async fn submission_outcome(resp: Response) -> Result<Fetch<bool>> {
    if let Some(wait) = retry_after(resp.headers()) {
        return Ok(Fetch::Wait(wait));
    }
    let status = resp.status();
    if status == StatusCode::OK || status == StatusCode::CREATED {
        return Ok(Fetch::Ready(true));
    }
    if status == StatusCode::FORBIDDEN || status == StatusCode::CONFLICT {
        return Ok(Fetch::Ready(false));
    }
    BrainClient::ok(resp).await.map(|_| Fetch::Ready(false))
}

fn decode_fetch<T: DeserializeOwned>(f: Fetch<Value>) -> Result<Fetch<T>> {
    match f {
        Fetch::Wait(d) => Ok(Fetch::Wait(d)),
        Fetch::Ready(v) => serde_json::from_value(v)
            .map(Fetch::Ready)
            .map_err(|e| BrainError::Decode(e.to_string())),
    }
}

/// Percent-encodes one path segment.
fn seg(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn token_from_cookies(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|cookie| {
            let first = cookie.split(';').next()?.trim();
            let (name, value) = first.split_once('=')?;
            (name.trim() == "t" && !value.is_empty()).then(|| value.trim().to_string())
        })
}

fn auth_info(body: &Value) -> Option<AuthInfo> {
    Some(AuthInfo {
        user_id: body.get("user")?.get("id")?.as_str()?.to_string(),
        expires_in: body
            .get("token")
            .and_then(|t| t.get("expiry"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as u64,
        permissions: body
            .get("permissions")
            .and_then(Value::as_array)
            .map(|p| p.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let cut = (0..=max).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
    format!("{}…", &s[..cut])
}

fn truncate_bytes(b: &[u8]) -> String {
    truncate(&String::from_utf8_lossy(b), 300)
}

/// The alpha ids a selection preview lists: `results` (or `alphas`) as objects with an `id`, or as
/// bare ids.
fn listed_ids(v: &Value) -> Vec<String> {
    ["results", "alphas"]
        .iter()
        .filter_map(|k| v.get(*k).and_then(Value::as_array))
        .flatten()
        .filter_map(|x| {
            x.get("id")
                .and_then(Value::as_str)
                .or_else(|| x.get("alpha").and_then(|a| a.get("id")).and_then(Value::as_str))
                .or_else(|| x.as_str())
                .map(str::to_string)
        })
        .collect()
}

/// The time in a response's `Date` header (unix seconds), when it has a readable one.
fn server_time(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let text = headers.get(reqwest::header::DATE)?.to_str().ok()?;
    let t = chrono::DateTime::parse_from_rfc2822(text.trim()).ok()?;
    u64::try_from(t.timestamp()).ok()
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn brain_time_reads_the_date_header() {
        let mut h = reqwest::header::HeaderMap::new();
        assert_eq!(server_time(&h), None);
        h.insert(
            reqwest::header::DATE,
            "Sat, 28 Nov 2026 10:00:00 GMT".parse().unwrap(),
        );
        assert_eq!(server_time(&h), Some(1_795_860_000));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn reads_the_session_cookie() {
        let mut h = HeaderMap::new();
        h.append(SET_COOKIE, HeaderValue::from_static("other=1; Path=/"));
        h.append(
            SET_COOKIE,
            HeaderValue::from_static("t=abc.def.ghi; httponly; Path=/; secure"),
        );
        assert_eq!(token_from_cookies(&h).as_deref(), Some("abc.def.ghi"));
        let mut cleared = HeaderMap::new();
        cleared.append(
            SET_COOKIE,
            HeaderValue::from_static("t=; expires=Thu, 01-Jan-1970 00:00:00 GMT"),
        );
        assert_eq!(token_from_cookies(&cleared), None);
    }

    #[test]
    fn parses_auth_info() {
        let v = serde_json::json!({"user": {"id": "XY123"}, "token": {"expiry": 14399.5}, "permissions": ["MULTI_SIMULATION"]});
        let i = auth_info(&v).unwrap();
        assert_eq!(i.user_id, "XY123");
        assert_eq!(i.expires_in, 14399);
        assert_eq!(i.permissions, ["MULTI_SIMULATION"]);
    }

    #[test]
    fn a_selection_preview_lists_its_alphas() {
        let v = serde_json::json!({"count": 3, "results": [{"id": "a1"}, {"alpha": {"id": "a2"}}, "a3"]});
        assert_eq!(listed_ids(&v), ["a1", "a2", "a3"]);
        assert!(listed_ids(&serde_json::json!({"count": 0, "message": ""})).is_empty());
    }

    #[test]
    fn segments_are_encoded() {
        assert_eq!(seg("a/b c"), "a%2Fb+c");
    }
}
