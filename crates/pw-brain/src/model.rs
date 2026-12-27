//! Request and response types for the BRAIN API.
//!
//! Types keep every field BRAIN sends: unknown fields land in `extra`/`raw`, so a new API field never
//! breaks decoding and nothing is lost on the way to the local database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Simulation settings. Enumerated values (regions, universes, neutralizations…) are strings because the
/// valid set differs by account and over time; `OPTIONS /simulations` is the authority.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub instrument_type: String,
    pub region: String,
    pub universe: String,
    pub delay: u8,
    pub decay: u32,
    pub neutralization: String,
    pub truncation: f64,
    pub pasteurization: String,
    /// Empty for a Python alpha left to handle units in its own code (BRAIN rejects `VERIFY` there).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit_handling: String,
    pub nan_handling: String,
    pub language: String,
    pub visualization: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_trade: Option<String>,
    /// ISO-8601 duration such as `P2Y` or `P1Y6M`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_period: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_handling: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_limit: Option<u32>,
    /// Settings this client does not model yet (for example `maxPosition`).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Settings {
    /// BRAIN's documented defaults for a USA TOP3000 delay-1 Fast Expression simulation.
    pub fn usa_default() -> Self {
        Self {
            instrument_type: "EQUITY".into(),
            region: "USA".into(),
            universe: "TOP3000".into(),
            delay: 1,
            decay: 0,
            neutralization: "INDUSTRY".into(),
            truncation: 0.08,
            pasteurization: "ON".into(),
            unit_handling: "VERIFY".into(),
            nan_handling: "OFF".into(),
            language: "FASTEXPR".into(),
            visualization: false,
            max_trade: None,
            test_period: None,
            simulation_mode: None,
            selection_handling: None,
            selection_limit: None,
            extra: Map::new(),
        }
    }

    /// Fits the settings to their language the way BRAIN requires: Fast Expressions go out as
    /// `FASTEXPR`; a Python alpha may not ask BRAIN to verify units or leave NaNs off, so those two
    /// values are dropped or turned on. Other values pass through.
    pub fn fit_language(&mut self, fast_expression: bool) {
        if fast_expression {
            self.language = "FASTEXPR".into();
            if self.unit_handling.is_empty() {
                self.unit_handling = "VERIFY".into();
            }
            return;
        }
        self.language = self.language.to_ascii_uppercase();
        if self.language == "PYTHON" {
            if self.unit_handling.eq_ignore_ascii_case("VERIFY") {
                self.unit_handling.clear();
            }
            if self.nan_handling.eq_ignore_ascii_case("OFF") {
                self.nan_handling = "ON".into();
            }
        }
    }

    /// True for the region-agnostic scope (`ALL`): its alphas go to BRAIN as `REGION_AGNOSTIC`.
    pub fn region_agnostic(&self) -> bool {
        self.region.trim().eq_ignore_ascii_case("ALL")
    }

    /// Settings that must match for simulations to share one multi-simulation request.
    pub fn batch_key(&self, kind: SimulationKind) -> String {
        format!(
            "{kind:?}|{}|{}|{}|{}",
            self.instrument_type, self.region, self.delay, self.language
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SimulationKind {
    /// One Fast Expression. BRAIN calls one in the `ALL` region `REGION_AGNOSTIC`; requests send
    /// that type for region `ALL` (see [`SimulationRequest::wire_type`]) and it reads back as this.
    #[default]
    #[serde(alias = "REGION_AGNOSTIC")]
    Regular,
    /// A SuperAlpha: a selection expression picks alphas, a combo expression weights them.
    Super,
}

impl SimulationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SimulationKind::Regular => "REGULAR",
            SimulationKind::Super => "SUPER",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SimulationRequest {
    #[serde(rename = "type")]
    pub kind: SimulationKind,
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regular: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combo: Option<String>,
}

impl SimulationRequest {
    pub fn regular(expression: impl Into<String>, settings: Settings) -> Self {
        Self {
            kind: SimulationKind::Regular,
            settings,
            regular: Some(expression.into()),
            selection: None,
            combo: None,
        }
    }

    pub fn superalpha(selection: impl Into<String>, combo: impl Into<String>, settings: Settings) -> Self {
        Self {
            kind: SimulationKind::Super,
            settings,
            regular: None,
            selection: Some(selection.into()),
            combo: Some(combo.into()),
        }
    }

    /// The `type` BRAIN expects: `REGION_AGNOSTIC` for a regular alpha in the `ALL` region.
    pub fn wire_type(&self) -> &'static str {
        match self.kind {
            SimulationKind::Regular if self.settings.region_agnostic() => "REGION_AGNOSTIC",
            k => k.as_str(),
        }
    }
}

impl Serialize for SimulationRequest {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            #[serde(rename = "type")]
            kind: &'static str,
            settings: &'a Settings,
            #[serde(skip_serializing_if = "Option::is_none")]
            regular: Option<&'a String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            selection: Option<&'a String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            combo: Option<&'a String>,
        }
        Wire {
            kind: self.wire_type(),
            settings: &self.settings,
            regular: self.regular.as_ref(),
            selection: self.selection.as_ref(),
            combo: self.combo.as_ref(),
        }
        .serialize(s)
    }
}

/// Identity of a simulation request for deduplication: SHA-256 over the expression's canonical hash(es)
/// and the normalised settings. Two requests with the same fingerprint produce the same alpha.
///
/// `expression_hashes` are canonical hashes from `pw-fx` (one for a regular alpha; selection then combo
/// for a SuperAlpha). Settings are normalised by sorting keys, so field order never matters.
pub fn fingerprint(kind: SimulationKind, expression_hashes: &[&str], settings: &Settings) -> String {
    let mut h = Sha256::new();
    h.update(format!("{kind:?}\n").as_bytes());
    for e in expression_hashes {
        h.update(e.as_bytes());
        h.update(b"\n");
    }
    h.update(canonical_settings(settings).as_bytes());
    hex::encode(h.finalize())
}

/// Settings as JSON with keys sorted and enum strings upper-cased.
pub fn canonical_settings(settings: &Settings) -> String {
    let value = serde_json::to_value(settings).unwrap_or(Value::Null);
    let sorted: BTreeMap<String, Value> = match value {
        Value::Object(map) => map
            .into_iter()
            .map(|(k, v)| {
                let v = match v {
                    Value::String(s) => Value::String(s.to_ascii_uppercase()),
                    other => other,
                };
                (k, v)
            })
            .collect(),
        _ => BTreeMap::new(),
    };
    serde_json::to_string(&sorted).unwrap_or_default()
}

/// What a SuperAlpha selection is asked about: the scope, the selection and how it selects.
#[derive(Debug, Clone, Copy)]
pub struct SelectionQuery<'a> {
    pub instrument_type: &'a str,
    pub region: &'a str,
    pub delay: u8,
    pub selection: &'a str,
    pub selection_limit: u32,
    pub selection_handling: &'a str,
    /// How many of the picked alphas BRAIN should list with the count (its `limit`).
    pub list: u32,
}

/// BRAIN's answer to a selection: how many alphas it picks, and its message (an error included).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectionCount {
    pub count: Option<u32>,
    pub message: String,
    /// The alphas BRAIN listed with the count (up to the query's `list`), when it lists them.
    #[serde(default)]
    pub alpha_ids: Vec<String>,
    pub raw: Value,
}

/// Final or intermediate state of a simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SimulationStatus {
    Waiting,
    Simulating,
    Cancelled,
    Complete,
    Warning,
    Error,
    Timeout,
    Fail,
    #[serde(other)]
    Unknown,
}

impl SimulationStatus {
    /// Statuses that produced an alpha.
    pub fn succeeded(self) -> bool {
        matches!(self, SimulationStatus::Complete | SimulationStatus::Warning)
    }
}

/// Where in the code BRAIN found an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorLocation {
    /// `regular`, `combo` or `selection`.
    pub property: Option<String>,
    pub line: Option<u32>,
    pub start: Option<u32>,
    pub end: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulationResult {
    /// BRAIN leaves this out of a multi-simulation's parent (which lists `children` instead); a poll
    /// fills it from the URL it polled.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub status: Option<SimulationStatus>,
    #[serde(default)]
    pub alpha: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub location: Option<ErrorLocation>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One poll of a simulation's `Location`.
#[derive(Debug, Clone, PartialEq)]
pub enum SimulationPoll {
    /// Still running; wait `retry_after` before polling again.
    Pending {
        retry_after: std::time::Duration,
        progress: Option<f64>,
    },
    Finished(SimulationResult),
}

/// In-sample statistics as BRAIN reports them (Sharpe annualised; returns, turnover etc. as fractions).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    #[serde(default)]
    pub sharpe: Option<f64>,
    #[serde(default)]
    pub fitness: Option<f64>,
    #[serde(default)]
    pub turnover: Option<f64>,
    #[serde(default)]
    pub returns: Option<f64>,
    #[serde(default)]
    pub drawdown: Option<f64>,
    #[serde(default)]
    pub margin: Option<f64>,
    #[serde(default)]
    pub long_count: Option<f64>,
    #[serde(default)]
    pub short_count: Option<f64>,
    #[serde(default)]
    pub pnl: Option<f64>,
    #[serde(default)]
    pub checks: Vec<Check>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// One submission check (`/check` or the `checks` inside IS stats).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub name: String,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub limit: Option<Value>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Check {
    pub fn passed(&self) -> Option<bool> {
        match self.result.as_deref()?.to_ascii_uppercase().as_str() {
            "PASS" => Some(true),
            "FAIL" => Some(false),
            _ => None,
        }
    }
}

/// An alpha as returned by `GET /alphas/{id}`. Only the fields Pitwall relies on are typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Alpha {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: Option<SimulationKind>,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub date_created: Option<String>,
    #[serde(default)]
    pub date_submitted: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub regular: Option<Code>,
    #[serde(default)]
    pub selection: Option<Code>,
    #[serde(default)]
    pub combo: Option<Code>,
    #[serde(default, rename = "is")]
    pub in_sample: Option<Stats>,
    #[serde(default)]
    pub train: Option<Stats>,
    #[serde(default)]
    pub test: Option<Stats>,
    #[serde(default)]
    pub os: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Alpha {
    /// The operator count BRAIN returned for this regular alpha.
    pub fn operator_count(&self) -> Option<u32> {
        let read = |v: &Value| {
            v.as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| v.as_str()?.parse().ok())
        };
        self.regular.as_ref().and_then(|c| c.extra.get("operatorCount")).and_then(read)
            .or_else(|| self.extra.get("operatorCount").and_then(read))
    }

    /// The out-of-sample start date (`os.startDate`), if BRAIN reported one.
    pub fn os_start_date(&self) -> Option<&str> {
        self.os.as_ref()?.get("startDate")?.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Code {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Session information from `GET /authentication`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthInfo {
    pub user_id: String,
    /// Seconds until the token expires.
    pub expires_in: u64,
    pub permissions: Vec<String>,
}

/// A fresh token from a successful sign-in.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthSession {
    pub token: String,
    pub info: AuthInfo,
}

/// Outcome of `POST /authentication`.
#[derive(Debug, Clone, PartialEq)]
pub enum AuthOutcome {
    Authenticated(AuthSession),
    BiometricRequired { url: url::Url },
    CaptchaRequired,
    InvalidCredentials,
}

/// Query for `GET /users/self/alphas`, using the grammar observed in ACE Studio.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AlphaQuery {
    pub limit: u32,
    pub offset: u32,
    pub hidden: Option<bool>,
    /// For example `"UNSUBMITTED"` to exclude unsubmitted alphas (`status!=UNSUBMITTED`).
    pub exclude_status: Option<String>,
    pub kind: Option<SimulationKind>,
    /// Inclusive lower bound on `dateCreated` (RFC 3339).
    pub created_from: Option<chrono::DateTime<chrono::Utc>>,
    /// Exclusive upper bound on `dateCreated` (RFC 3339).
    pub created_before: Option<chrono::DateTime<chrono::Utc>>,
    /// Only this status, for example `"ACTIVE"`.
    pub status: Option<String>,
    /// Only alphas simulated with these settings (`settings.region=…` and so on).
    pub instrument_type: Option<String>,
    pub region: Option<String>,
    pub delay: Option<u8>,
    pub universe: Option<String>,
    /// Inclusive lower bound on the in-sample Sharpe (`is.sharpe>=…`). Used to harvest only the
    /// promising unsubmitted alphas instead of every one.
    pub min_sharpe: Option<f64>,
    /// Inclusive lower bound on the in-sample fitness (`is.fitness>=…`).
    pub min_fitness: Option<f64>,
}

impl AlphaQuery {
    /// Query-string without the leading `?`. Comparison operators are part of the parameter names, so
    /// this is built by hand rather than with a form serializer.
    pub fn to_query_string(&self) -> String {
        let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        let mut parts = vec![
            format!("limit={}", self.limit.clamp(1, 100)),
            format!("offset={}", self.offset),
            "order=-dateCreated".to_string(),
        ];
        if let Some(h) = self.hidden {
            parts.push(format!("hidden={h}"));
        }
        if let Some(s) = &self.exclude_status {
            parts.push(format!("status!={}", enc(s)));
        }
        if let Some(k) = self.kind {
            parts.push(format!(
                "type={}",
                if k == SimulationKind::Regular {
                    "REGULAR"
                } else {
                    "SUPER"
                }
            ));
        }
        let ts =
            |t: &chrono::DateTime<chrono::Utc>| enc(&t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        if let Some(t) = &self.created_from {
            parts.push(format!("dateCreated>={}", ts(t)));
        }
        if let Some(t) = &self.created_before {
            parts.push(format!("dateCreated<{}", ts(t)));
        }
        if let Some(s) = &self.status {
            parts.push(format!("status={}", enc(s)));
        }
        if let Some(v) = &self.instrument_type {
            parts.push(format!("settings.instrumentType={}", enc(v)));
        }
        if let Some(v) = &self.region {
            parts.push(format!("settings.region={}", enc(v)));
        }
        if let Some(v) = self.delay {
            parts.push(format!("settings.delay={v}"));
        }
        if let Some(v) = &self.universe {
            parts.push(format!("settings.universe={}", enc(v)));
        }
        // Metric filters: the comparison is part of the parameter name, as with dateCreated.
        if let Some(s) = self.min_sharpe {
            parts.push(format!("is.sharpe>={s}"));
        }
        if let Some(f) = self.min_fitness {
            parts.push(format!("is.fitness>={f}"));
        }
        parts.join("&")
    }
}

/// Account-visible competition fields used by Pitwall. BRAIN also returns leaderboard identities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Competition {
    pub id: String,
    pub name: String,
    pub start_date: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub end_date: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub status: Option<String>,
    pub scoring: Option<String>,
    pub submissions: Option<bool>,
    pub team_based: Option<bool>,
}

impl Competition {
    pub fn active_at(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.start_date.is_some_and(|date| date <= now) && self.end_date.is_some_and(|date| now <= date)
    }

    /// These events score ordinary Alpha submissions after BRAIN verifies an Alpha's event match.
    pub fn accepts_alpha(&self, now: chrono::DateTime<chrono::Utc>) -> bool {
        self.active_at(now)
            && self.status.as_deref() == Some("ACCEPTED")
            && self.scoring.as_deref() == Some("PERFORMANCE")
            && self.submissions == Some(false)
            && self.team_based == Some(false)
    }

    pub fn matches_alpha(&self, checks: &[Check]) -> bool {
        checks.iter().any(|check| {
            check.name == "MATCHES_COMPETITION"
                && check.passed() == Some(true)
                && check
                    .extra
                    .get("competitions")
                    .and_then(Value::as_array)
                    .or_else(|| check.extra.get("matched").and_then(Value::as_array))
                    .is_some_and(|matches| {
                        matches
                            .iter()
                            .any(|event| event.get("id").and_then(Value::as_str) == Some(self.id.as_str()))
                    })
        })
    }
}

/// One page of a paginated list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    #[serde(default)]
    pub count: u64,
    #[serde(default = "Vec::new")]
    pub results: Vec<T>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn competition_requires_active_accepted_individual_entry_and_exact_pass() {
        let mut event: Competition = serde_json::from_value(serde_json::json!({
            "id": "EVENT", "name": "Research event", "status": "ACCEPTED", "scoring": "PERFORMANCE",
            "startDate": "2026-12-07T00:00:00-05:00", "endDate": "2026-12-31T23:59:59-05:00",
            "submissions": false, "teamBased": false
        }))
        .unwrap();
        let now = "2026-12-15T20:00:00Z".parse().unwrap();
        assert!(event.accepts_alpha(now));
        assert!(!event.accepts_alpha("2027-01-02T00:00:00Z".parse().unwrap()));
        event.submissions = Some(true);
        assert!(!event.accepts_alpha(now));

        let check = |result: &str, field: &str, id: &str| -> Check {
            serde_json::from_value(serde_json::json!({
                "name": "MATCHES_COMPETITION", "result": result, (field): [{"id": id}]
            }))
            .unwrap()
        };
        assert!(event.matches_alpha(&[check("PASS", "competitions", "EVENT")]));
        assert!(event.matches_alpha(&[check("PASS", "matched", "EVENT")]));
        assert!(!event.matches_alpha(&[check("PENDING", "competitions", "EVENT")]));
        assert!(!event.matches_alpha(&[check("PASS", "competitions", "EVENT2")]));
        assert!(!event.matches_alpha(&[check("PASS", "unmatched", "EVENT")]));
    }

    #[test]
    fn request_serialises_like_the_brain_examples() {
        let r = SimulationRequest::regular("rank(-returns)", Settings::usa_default());
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["type"], "REGULAR");
        assert_eq!(v["settings"]["instrumentType"], "EQUITY");
        assert_eq!(v["settings"]["nanHandling"], "OFF");
        assert_eq!(v["regular"], "rank(-returns)");
        assert!(v.get("combo").is_none());
    }

    #[test]
    fn fingerprint_ignores_case_and_field_order_but_not_values() {
        let a = Settings::usa_default();
        let mut b = a.clone();
        b.neutralization = "industry".into();
        assert_eq!(
            fingerprint(SimulationKind::Regular, &["h"], &a),
            fingerprint(SimulationKind::Regular, &["h"], &b)
        );
        b.decay = 4;
        assert_ne!(
            fingerprint(SimulationKind::Regular, &["h"], &a),
            fingerprint(SimulationKind::Regular, &["h"], &b)
        );
        assert_ne!(
            fingerprint(SimulationKind::Regular, &["h"], &a),
            fingerprint(SimulationKind::Regular, &["g"], &a)
        );
    }

    #[test]
    fn unknown_fields_survive_a_round_trip() {
        let json = r#"{"id":"A1","type":"REGULAR","newField":42,"is":{"sharpe":1.6,"checks":[{"name":"LOW_SHARPE","result":"PASS","limit":1.58,"value":1.6}],"brandNew":"x"}}"#;
        let a: Alpha = serde_json::from_str(json).unwrap();
        assert_eq!(a.extra["newField"], 42);
        let stats = a.in_sample.as_ref().unwrap();
        assert_eq!(stats.sharpe, Some(1.6));
        assert_eq!(stats.checks[0].passed(), Some(true));
        assert_eq!(stats.extra["brandNew"], "x");
    }

    #[test]
    fn alpha_query_matches_observed_grammar() {
        let q = AlphaQuery {
            limit: 50,
            offset: 100,
            hidden: Some(false),
            exclude_status: Some("UNSUBMITTED".into()),
            kind: Some(SimulationKind::Regular),
            created_from: Some(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()),
            ..AlphaQuery::default()
        };
        assert_eq!(
            q.to_query_string(),
            "limit=50&offset=100&order=-dateCreated&hidden=false&status!=UNSUBMITTED&type=REGULAR&dateCreated>=2023-11-14T22%3A13%3A20Z"
        );
        let scoped = AlphaQuery {
            limit: 10,
            status: Some("ACTIVE".into()),
            region: Some("EUR".into()),
            delay: Some(1),
            universe: Some("TOP2500".into()),
            ..AlphaQuery::default()
        };
        assert!(
            scoped
                .to_query_string()
                .ends_with("status=ACTIVE&settings.region=EUR&settings.delay=1&settings.universe=TOP2500")
        );
        // Harvest: unsubmitted alphas above metric thresholds, not every one.
        let harvest = AlphaQuery {
            limit: 100,
            status: Some("UNSUBMITTED".into()),
            min_sharpe: Some(1.58),
            min_fitness: Some(1.0),
            ..AlphaQuery::default()
        };
        assert!(
            harvest
                .to_query_string()
                .ends_with("status=UNSUBMITTED&is.sharpe>=1.58&is.fitness>=1")
        );
    }

    #[test]
    fn unknown_status_does_not_break_decoding() {
        let r: SimulationResult = serde_json::from_str(r#"{"id":"s","status":"QUEUED_SOMEWHERE"}"#).unwrap();
        assert_eq!(r.status, Some(SimulationStatus::Unknown));
    }
}
