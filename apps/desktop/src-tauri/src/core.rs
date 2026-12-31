//! The desktop app's behaviour, independent of Tauri so it can be tested against the mock BRAIN.
//!
//! Every command except the session ones passes through [`Core::gate`]: without an active session
//! nothing touches BRAIN or the account database, whatever the web view asks for.

use std::path::PathBuf;
use std::sync::Arc;

use pw_brain::{BrainClient, Observer, Observers};
use pw_fx::{CheckOptions, FieldKind, MemoryCatalog, NoCatalog, Scope, Severity, line_col};
use pw_governor::{Governor, GovernorConfig};
use pw_session::secrets::SecretStore;
use pw_session::{Capability, SessionConfig, SessionError, SessionManager, SessionState};
use pw_store::catalog::{FieldHit, ScopeKey};
use pw_store::oplog::ApiCallBuffer;
use pw_store::{Store, StoreError, paths};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// An error the web view can show. `kind` lets it pick the right screen or message.
/// One operator of the account, as the compiler reads its definition.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorRef {
    pub name: String,
    pub scopes: Vec<String>,
    pub category: Option<String>,
    pub definition: Option<String>,
    pub description: Option<String>,
    /// Parameters a call must give (placeholders such as `nth = k` included).
    pub required: Vec<String>,
    /// Parameters with a real default a call may leave out.
    pub optional: Vec<String>,
    /// Parameters given by name only.
    pub by_name: Vec<String>,
    pub variadic: bool,
    /// Parameters BRAIN said are required (or by name) in this account's simulations.
    pub learned: Vec<String>,
    /// BRAIN's level for it (`ALL`: open to every account).
    pub level: Option<String>,
    /// Whether this account uses it (see `pw_store::catalog::OperatorRow::access`).
    pub access: String,
    pub usable: bool,
    /// Why it is withheld, or what confirmed it.
    pub access_note: Option<String>,
    /// How Pitwall uses it (`pw_auto::oprules`): what it does, and the forms the Ladder and the
    /// generators write it in.
    pub how: Option<String>,
    pub forms: Vec<String>,
}

/// An operator in the bundled reference catalog that this account's list does not include: shown,
/// never used.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceOnly {
    pub name: String,
    pub category: String,
    pub scopes: Vec<String>,
    pub definition: String,
    pub description: String,
    pub documentation: Option<String>,
}

/// The account's operators, and what its own failed simulations taught.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorReference {
    pub operators: Vec<OperatorRef>,
    /// Operators of the bundled reference that BRAIN's list for this account does not include.
    pub not_listed: Vec<ReferenceOnly>,
    pub learned: Vec<pw_store::refusals::FxParam>,
    pub refusals: Vec<pw_store::refusals::FxRefusal>,
    /// How BRAIN wants keyword values written here (quoted or bare), per operator and keyword.
    pub quoting: Vec<pw_store::refusals::FxQuoting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub kind: &'static str,
    pub message: String,
}

impl CommandError {
    pub(crate) fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl From<SessionError> for CommandError {
    fn from(e: SessionError) -> Self {
        let kind = match &e {
            SessionError::Locked(_) | SessionError::NoPendingBiometric => "locked",
            SessionError::InvalidCredentials => "invalidCredentials",
            SessionError::DeviceBound { .. } => "deviceBound",
            SessionError::CaptchaRequired => "captcha",
            SessionError::Brain(b) if b.is_transient() => "network",
            SessionError::Brain(_) => "internal",
            SessionError::Store(_) | SessionError::Io(_) => "store",
            SessionError::AccountMismatch => "locked",
        };
        Self::new(kind, e.to_string())
    }
}

impl From<pw_sync::SyncError> for CommandError {
    fn from(e: pw_sync::SyncError) -> Self {
        match e {
            pw_sync::SyncError::Session(s) => CommandError::from(s),
            pw_sync::SyncError::Store(s) => CommandError::from(s),
            pw_sync::SyncError::Wait(_) => Self::new("rateLimited", e.to_string()),
            pw_sync::SyncError::Unexpected(m) => Self::new("brain", m),
        }
    }
}

impl From<StoreError> for CommandError {
    fn from(e: StoreError) -> Self {
        Self::new("store", e.to_string())
    }
}

pub type CmdResult<T> = Result<T, CommandError>;

const OS_NOTIFICATIONS_KEY: &str = "app.osNotifications";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub home: String,
    pub preview: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub remaining: u32,
    pub reported_at: i64,
    /// The daily limit and the reserve kept for your own work, once BRAIN has reported a limit
    /// in this run (nothing is assumed before that).
    pub limit: Option<u32>,
    pub reserve: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSummary {
    pub alphas: i64,
    pub hypotheses: HypothesisCounts,
    pub queue: pw_store::queue::QueueCounts,
    pub quota: Option<Quota>,
    pub catalog: pw_store::catalog::CatalogStats,
    /// When alphas were last synced (RFC 3339), if ever.
    pub alphas_synced_until: Option<String>,
    /// How many alphas have daily PnL synced.
    pub pnl: pw_store::series::SeriesCoverage,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisCounts {
    pub total: usize,
    pub active: usize,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FxScope {
    Regular,
    Selection,
    Combo,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxCheckArgs {
    pub source: String,
    pub scope: FxScope,
    pub neutralization: Option<String>,
    pub nan_handling: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxFix {
    pub title: String,
    pub replacement: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxDiagnostic {
    pub code: &'static str,
    pub severity: &'static str,
    pub message: String,
    pub help: Option<String>,
    /// UTF-16 offsets, so the web view can select the span in a textarea.
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub column: usize,
    pub fix: Option<FxFix>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxCanonical {
    pub hash: String,
    pub family_hash: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxField {
    pub name: String,
    pub kind: &'static str,
    pub dataset: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxAnalysis {
    pub operator_count: usize,
    pub unique_fields: usize,
    pub fields: Vec<FxField>,
    pub datasets: Vec<String>,
    pub categories: Vec<String>,
    pub max_lookback: Option<u32>,
    pub power_pool_structure: bool,
    pub single_dataset: Option<bool>,
    /// Research structure class: single field, single dataset, cross-dataset (≤ 2 categories) or wide.
    pub structure: Option<pw_fx::Structure>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxReport {
    pub simulatable: bool,
    pub diagnostics: Vec<FxDiagnostic>,
    pub canonical: Option<FxCanonical>,
    pub formatted: Option<String>,
    pub analysis: Option<FxAnalysis>,
    pub duplicates: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeArg {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
}

fn kind_name(k: FieldKind) -> &'static str {
    match k {
        FieldKind::Matrix => "MATRIX",
        FieldKind::Vector => "VECTOR",
        FieldKind::Group => "GROUP",
        FieldKind::Unknown => "UNKNOWN",
    }
}

/// Byte offset in `s` to a UTF-16 offset (what JavaScript strings use).
fn utf16(s: &str, byte: usize) -> usize {
    let byte = byte.min(s.len());
    let mut b = byte;
    while !s.is_char_boundary(b) {
        b -= 1;
    }
    s[..b].encode_utf16().count()
}

pub struct Core {
    home: PathBuf,
    session: Arc<SessionManager>,
    calls: Arc<ApiCallBuffer>,
    governor: Arc<Governor>,
    store: Mutex<Option<(String, Arc<Store>)>>,
    secrets: Arc<dyn SecretStore>,
    research: crate::research::Research,
    data: crate::data::DataHub,
    race: crate::race::RaceHub,
    /// Shows a notice in the window and, when allowed, as an OS notification (set by the app).
    notifier: std::sync::OnceLock<Notifier>,
    os_notifications: std::sync::atomic::AtomicBool,
    /// Whether the computer is kept awake while research runs.
    pub(crate) keep_awake: std::sync::atomic::AtomicBool,
    /// The research agents' processes.
    agents: crate::agentruns::Procs,
    /// Who may use the app: the licence check after sign-in.
    license: crate::license::LicenseGate,
}

/// Receives every [`Notice`].
pub type Notifier = Arc<dyn Fn(&Notice) + Send + Sync>;

/// Something worth telling you about while you look elsewhere: simulations done, quota low,
/// sign-in needed, a sync finished.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub kind: &'static str,
    pub title: String,
    pub body: String,
    /// Also show it as an OS notification (your setting; on by default).
    pub os: bool,
    /// The alpha it is about, when it is about one (the window offers to open it on BRAIN).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha_id: Option<String>,
}

impl Core {
    pub fn new(
        home: PathBuf,
        brain_url: &str,
        secrets: Arc<dyn SecretStore>,
        session_cfg: SessionConfig,
    ) -> CmdResult<Self> {
        let governor = Governor::new(GovernorConfig::default());
        let calls = Arc::new(ApiCallBuffer::default());
        let observer: Arc<dyn Observer> = Arc::new(Observers(vec![governor.clone(), calls.clone()]));
        let client = BrainClient::with_observer(brain_url, Some(observer))
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        let session = SessionManager::new(client, secrets.clone(), paths::session_dir(&home), session_cfg);
        Ok(Self {
            home,
            session,
            calls,
            governor,
            store: Mutex::new(None),
            secrets,
            research: crate::research::Research::default(),
            data: crate::data::DataHub::default(),
            race: crate::race::RaceHub::default(),
            notifier: std::sync::OnceLock::new(),
            os_notifications: std::sync::atomic::AtomicBool::new(true),
            keep_awake: std::sync::atomic::AtomicBool::new(true),
            agents: crate::agentruns::Procs::default(),
            license: crate::license::LicenseGate::default(),
        })
    }

    pub(crate) fn license_gate(&self) -> &crate::license::LicenseGate {
        &self.license
    }

    pub fn session(&self) -> &Arc<SessionManager> {
        &self.session
    }

    pub(crate) fn governor(&self) -> &Arc<Governor> {
        &self.governor
    }

    pub(crate) fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.secrets
    }

    pub fn research(&self) -> &crate::research::Research {
        &self.research
    }

    pub(crate) fn data_hub(&self) -> &crate::data::DataHub {
        &self.data
    }

    pub(crate) fn race_hub(&self) -> &crate::race::RaceHub {
        &self.race
    }

    pub(crate) fn agent_procs(&self) -> &crate::agentruns::Procs {
        &self.agents
    }

    /// Where notices go; the app sets this once at start.
    pub fn set_notifier(&self, f: Notifier) {
        let _ = self.notifier.set(f);
    }

    pub(crate) fn native_notices_enabled(&self) -> bool {
        self.os_notifications.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn notify(&self, kind: &'static str, title: impl Into<String>, body: impl Into<String>) {
        if let Some(f) = self.notifier.get() {
            f(&Notice {
                kind,
                title: title.into(),
                body: body.into(),
                os: self.os_notifications.load(std::sync::atomic::Ordering::Relaxed),
                alpha_id: None,
            });
        }
    }

    /// A notice about one alpha.
    pub(crate) fn notify_alpha(
        &self,
        kind: &'static str,
        title: impl Into<String>,
        body: impl Into<String>,
        alpha_id: &str,
    ) {
        if let Some(f) = self.notifier.get() {
            f(&Notice {
                kind,
                title: title.into(),
                body: body.into(),
                os: self.os_notifications.load(std::sync::atomic::Ordering::Relaxed),
                alpha_id: Some(alpha_id.to_string()),
            });
        }
    }

    /// Whether notices also appear as OS notifications (kept per account).
    pub async fn notifications_set(&self, enabled: bool) -> CmdResult<bool> {
        let (_, store) = self.gate().await?;
        store.set_meta(OS_NOTIFICATIONS_KEY, if enabled { "on" } else { "off" })?;
        self.os_notifications
            .store(enabled, std::sync::atomic::Ordering::Relaxed);
        Ok(enabled)
    }

    pub async fn notifications_get(&self) -> CmdResult<bool> {
        let (_, store) = self.gate().await?;
        let on = store.meta(OS_NOTIFICATIONS_KEY)?.is_none_or(|v| v != "off");
        self.os_notifications
            .store(on, std::sync::atomic::Ordering::Relaxed);
        Ok(on)
    }

    /// The data folder.
    pub(crate) fn home(&self) -> &std::path::Path {
        &self.home
    }

    /// Drops the cached compiler catalog, so the next check sees newly synced fields.
    pub(crate) async fn forget_catalog(&self) {
    }

    /// What this install is. `version` is the app's own (tauri.conf.json, the number the updater
    /// compares), not the Rust crate's, which stays at the workspace version.
    pub fn app_info(&self, version: String) -> AppInfo {
        AppInfo {
            version,
            home: self.home.display().to_string(),
            preview: false,
        }
    }

    // ── Session ──────────────────────────────────────────────────────────────────────────────────

    pub async fn sign_in(&self, email: &str, password: &str, remember: bool) -> CmdResult<SessionState> {
        // The window only knows the remembered email masked; that text means "the remembered one".
        let remembered = self.session.state().email().map(str::to_string);
        let email = match remembered {
            Some(known) if email.trim() == pw_session::mask_email(&known) => known,
            _ => email.trim().to_string(),
        };
        Ok(self.session.sign_in(&email, password, remember).await?)
    }

    /// The URL of the pending biometric check. Only this URL is ever opened; the web view cannot
    /// make the app open anything else.
    pub fn biometric_url(&self) -> CmdResult<String> {
        match self.session.state() {
            SessionState::BiometricRequired { url, .. } => Ok(url),
            _ => Err(CommandError::new("locked", "no biometric check is pending")),
        }
    }

    pub async fn complete_biometric(&self) -> CmdResult<SessionState> {
        Ok(self.session.complete_biometric().await?)
    }

    /// After a session ended in use: starts the biometric check because you asked.
    pub async fn request_biometric(&self) -> CmdResult<SessionState> {
        Ok(self.session.request_biometric().await?)
    }

    /// The session ended: every queued and running task waits for sign-in. Returns how many.
    pub async fn hold_tasks_for_sign_in(&self) -> usize {
        let store = self.store.lock().await.as_ref().map(|(_, s)| s.clone());
        match store.map(|s| s.hold_tasks_for_sign_in()) {
            Some(Ok(n)) => n,
            Some(Err(e)) => {
                tracing::warn!("could not hold the tasks: {e}");
                0
            }
            None => 0,
        }
    }

    pub async fn sign_out(&self, forget: bool) -> CmdResult<SessionState> {
        self.flush_calls().await;
        self.session.sign_out(forget).await?;
        *self.store.lock().await = None;
        Ok(self.session.state())
    }

    /// Called periodically: renews a remembered session before it expires, and locks one that has
    /// run out so the window shows the lock screen at once rather than on the next click. Does
    /// nothing while signed out or locked for a reason only the user can fix.
    pub async fn keep_alive(&self) {
        // Active: renew before it runs out. Locked because BRAIN could not be reached (a network
        // drop, the computer waking from sleep): try again every tick, so work left running
        // overnight resumes by itself once the network is back instead of waiting for you.
        let retry = matches!(
            self.session.state(),
            SessionState::Active(_)
                | SessionState::Locked {
                    reason: pw_session::LockReason::Unreachable(_),
                    ..
                }
        );
        if retry && let Err(e) = self.session.ensure_active().await {
            tracing::info!("session check: {e}");
        }
    }

    // ── The gate ─────────────────────────────────────────────────────────────────────────────────

    /// An active session and its account database, or `locked`.
    pub(crate) async fn gate(&self) -> CmdResult<(Capability, Arc<Store>)> {
        let cap = self.session.ensure_active().await?;
        let user = self.licensed_user(cap.user_id()).await?;
        self.license_check(&user)?;
        let mut slot = self.store.lock().await;
        if let Some((user, store)) = slot.as_ref()
            && user == cap.user_id()
        {
            return Ok((cap, store.clone()));
        }
        let store = Arc::new(Store::open(paths::account_db(&self.home, cap.user_id()))?);
        let on = store.meta(OS_NOTIFICATIONS_KEY)?.is_none_or(|v| v != "off");
        self.os_notifications
            .store(on, std::sync::atomic::Ordering::Relaxed);
        *slot = Some((cap.user_id().to_string(), store.clone()));
        Ok((cap, store))
    }

    /// Writes buffered BRAIN call records to the account database.
    pub async fn flush_calls(&self) {
        let store = self.store.lock().await.as_ref().map(|(_, s)| s.clone());
        if let Some(store) = store
            && let Err(e) = self.calls.flush(&store)
        {
            tracing::warn!("could not write the API call log: {e}");
        }
    }

    // ── Commands behind the gate ─────────────────────────────────────────────────────────────────

    pub async fn home_summary(&self) -> CmdResult<HomeSummary> {
        let (_, store) = self.gate().await?;
        let hypotheses = store.hypotheses()?;
        Ok(HomeSummary {
            alphas: store.alpha_count()?,
            hypotheses: HypothesisCounts {
                total: hypotheses.len(),
                active: hypotheses
                    .iter()
                    .filter(|h| h.status == pw_store::ledger::HypothesisStatus::Active)
                    .count(),
            },
            queue: store.queue_counts()?,
            quota: {
                let live = self.governor.quota();
                store
                    .last_reported_quota()?
                    .map(|(remaining, reported_at)| Quota {
                        remaining,
                        reported_at,
                        limit: live.limit,
                        reserve: live.reserve_floor,
                    })
            },
            catalog: store.catalog_stats()?,
            alphas_synced_until: store.meta(pw_sync::HIGH_WATER_KEY)?,
            pnl: store.series_coverage(pw_sync::pnl::PNL)?,
        })
    }

    /// Fetches your submitted alphas (live and decommissioned). The Data screen queues the same
    /// fetch by region as a job, with daily PnL.
    pub async fn sync_alphas(&self, full: bool) -> CmdResult<pw_sync::AlphaSyncReport> {
        let (_, store) = self.gate().await?;
        let progress = |m: &str| tracing::info!("{m}");
        let report = pw_sync::sync_alphas(
            &self.session,
            &store,
            // Your submitted alphas: unsubmitted ones are not fetched (the ones Pitwall simulated
            // are already in your records).
            pw_sync::AlphaSyncOptions {
                full,
                ..pw_sync::AlphaSyncOptions::default()
            },
            &progress,
        )
        .await
        .map_err(CommandError::from);
        self.flush_calls().await;
        report
    }

    /// Downloads daily PnL for alphas missing it (or for `alpha_ids`), paced by the governor.
    pub async fn sync_pnl(
        &self,
        limit: Option<u32>,
        alpha_ids: Vec<String>,
        sets: Vec<String>,
    ) -> CmdResult<pw_sync::pnl::PnlSyncReport> {
        let (_, store) = self.gate().await?;
        let progress = |m: &str| tracing::info!("{m}");
        let options = pw_sync::pnl::PnlSyncOptions {
            limit,
            alpha_ids,
            sets,
            ..pw_sync::pnl::PnlSyncOptions::default()
        };
        let report = pw_sync::pnl::sync_pnl(&self.session, &store, Some(&self.governor), &options, &progress)
            .await
            .map_err(CommandError::from);
        self.flush_calls().await;
        report
    }

    /// One of BRAIN's record sets for an alpha (yearly statistics…), if fetched.
    pub async fn alpha_recordset(
        &self,
        alpha_id: &str,
        name: &str,
    ) -> CmdResult<Option<pw_store::recordsets::StoredSet>> {
        let (_, store) = self.gate().await?;
        Ok(store.recordset(alpha_id, name)?)
    }

    /// An alpha's daily PnL, if synced.
    pub async fn alpha_pnl(&self, alpha_id: &str) -> CmdResult<Option<pw_store::series::Series>> {
        let (_, store) = self.gate().await?;
        Ok(store.series(alpha_id, pw_sync::pnl::PNL)?)
    }

    /// Your alphas whose daily PnL most closely tracks this one. `None` before its PnL is synced.
    pub async fn alpha_correlations(
        &self,
        alpha_id: &str,
        scope: pw_store::integrity::CorrelationScope,
        top: usize,
    ) -> CmdResult<Option<Vec<pw_store::integrity::Correlated>>> {
        let (_, store) = self.gate().await?;
        Ok(store.local_correlations(alpha_id, scope, top.clamp(1, 100))?)
    }

    pub async fn alpha_integrity(
        &self,
        alpha_id: &str,
    ) -> CmdResult<Option<pw_store::integrity::FamilyIntegrity>> {
        let (_, store) = self.gate().await?;
        Ok(store.family_integrity(alpha_id, pw_store::integrity::ASSUMED_IS_DAYS)?)
    }

    pub async fn alphas(
        &self,
        filter: &pw_store::alphas::AlphaFilter,
    ) -> CmdResult<Vec<pw_store::alphas::AlphaRow>> {
        let (_, store) = self.gate().await?;
        let mut filter = filter.clone();
        filter.limit = Some(filter.limit.unwrap_or(500).min(5_000));
        Ok(store.alphas(&filter)?)
    }

    /// How many alphas a filter matches (its page aside).
    pub async fn alphas_matching(&self, filter: &pw_store::alphas::AlphaFilter) -> CmdResult<i64> {
        let (_, store) = self.gate().await?;
        Ok(store.alphas_matching(filter)?)
    }

    /// The compiler's catalog, built once from the stored operators and fields (with data
    /// categories, and what BRAIN refused or said is required in this account's simulations), and
    /// built again once something new was learned from a failed simulation.
    pub(crate) async fn compiler_catalog(&self, store: &Arc<Store>) -> CmdResult<Option<Arc<MemoryCatalog>>> {
        let store = store.clone();
        tokio::task::spawn_blocking(move || store.cached_compiler_catalog(pw_auto::catalog::compiler_catalog))
            .await
            .map_err(|e| CommandError::new("internal", e.to_string()))?
            .map_err(CommandError::from)
    }

    pub async fn fx_check(&self, args: &FxCheckArgs) -> CmdResult<FxReport> {
        let (_, store) = self.gate().await?;
        let options = CheckOptions {
            scope: match args.scope {
                FxScope::Regular => Scope::Regular,
                FxScope::Selection => Scope::Selection,
                FxScope::Combo => Scope::Combo,
            },
            neutralization: args.neutralization.as_ref().map(|n| n.to_ascii_uppercase()),
            nan_handling: args.nan_handling,
            ..CheckOptions::default()
        };
        let catalog = self.compiler_catalog(&store).await?;
        let src = &args.source;
        let report = match &catalog {
            Some(c) => pw_fx::check(src, c.as_ref(), &options),
            None => pw_fx::check(src, &NoCatalog, &options),
        };
        let duplicates = match &report.canonical {
            Some(c) => store.alphas_with_canonical_hash(&c.hash)?,
            None => Vec::new(),
        };
        Ok(FxReport {
            simulatable: report.is_simulatable(),
            diagnostics: report
                .diagnostics
                .iter()
                .map(|d| {
                    let at = line_col(src, d.span.start);
                    FxDiagnostic {
                        code: d.code,
                        severity: match d.severity {
                            Severity::Error => "error",
                            Severity::Warning => "warning",
                            Severity::Info => "info",
                        },
                        message: d.message.clone(),
                        help: d.help.clone(),
                        start: utf16(src, d.span.start),
                        end: utf16(src, d.span.end),
                        line: at.line,
                        column: at.column,
                        fix: d.fix.as_ref().map(|f| FxFix {
                            title: f.title.clone(),
                            replacement: f.replacement.clone(),
                            start: utf16(src, f.span.start),
                            end: utf16(src, f.span.end),
                        }),
                    }
                })
                .collect(),
            canonical: report.canonical.as_ref().map(|c| FxCanonical {
                hash: c.hash.clone(),
                family_hash: c.family_hash.clone(),
                text: c.text.clone(),
            }),
            formatted: report.formatted.clone(),
            analysis: report.analysis.as_ref().map(|a| FxAnalysis {
                operator_count: a.operator_count,
                unique_fields: a.unique_fields_excluding_groups,
                fields: a
                    .fields
                    .iter()
                    .map(|f| FxField {
                        name: f.name.clone(),
                        kind: kind_name(f.kind),
                        dataset: f.dataset.clone(),
                    })
                    .collect(),
                datasets: a.datasets.clone(),
                categories: a.categories.clone(),
                max_lookback: a.max_lookback,
                power_pool_structure: a.classification.power_pool_structure,
                single_dataset: a.classification.single_dataset,
                structure: a.classification.structure,
            }),
            duplicates,
        })
    }

    pub async fn catalog_search(
        &self,
        query: &str,
        scope: Option<&ScopeArg>,
        kind: Option<&str>,
        limit: u32,
    ) -> CmdResult<Vec<FieldHit>> {
        let (_, store) = self.gate().await?;
        let key = scope.map(|s| ScopeKey::new(&s.instrument_type, &s.region, s.delay, &s.universe));
        Ok(store.search_fields_kind(query, key.as_ref(), kind, limit.clamp(1, 500))?)
    }

    /// The account's operators as the compiler reads them: each one's required and optional
    /// parameters (placeholders such as `nth = k` count as required) and what BRAIN said about
    /// them in this account's own simulations, with the keyword values it refused.
    pub async fn operator_reference(&self) -> CmdResult<OperatorReference> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let learned = store.fx_params()?;
        let mut operators: Vec<OperatorRef> = store
            .operators(false)?
            .into_iter()
            .filter(|o| o.available)
            .map(|o| {
                let sig = catalog
                    .as_ref()
                    .and_then(|c| c.operators.get(&o.name))
                    .and_then(|i| i.signature.clone());
                let names = |keep: &dyn Fn(&pw_fx::Param) -> bool| -> Vec<String> {
                    sig.as_ref()
                        .map(|s| {
                            s.params
                                .iter()
                                .filter(|p| keep(p))
                                .map(|p| p.name.clone())
                                .collect()
                        })
                        .unwrap_or_default()
                };
                OperatorRef {
                    required: names(&|p| p.required()),
                    optional: names(&|p| !p.required()),
                    by_name: names(&|p| p.by_name || (!p.required() && !p.alternative)),
                    variadic: sig.as_ref().is_some_and(|s| s.variadic),
                    learned: learned
                        .iter()
                        .filter(|l| l.operator == o.name)
                        .map(|l| l.param.clone())
                        .collect(),
                    usable: o.usable(),
                    access_note: match o.access.as_str() {
                        "gone" | "denied" | "off" => Some(pw_auto::catalog::withheld_reason(&o)),
                        _ => o.access_note.clone(),
                    },
                    how: pw_auto::oprules::rule(&o.name).map(|r| r.how.to_string()),
                    forms: pw_auto::oprules::rule(&o.name)
                        .map(|r| r.forms.iter().map(|(f, _)| f.to_string()).collect())
                        .unwrap_or_default(),
                    access: o.access,
                    level: o.level,
                    name: o.name,
                    scopes: o.scopes,
                    category: o.category,
                    definition: o.definition,
                    description: o.description,
                }
            })
            .collect();
        operators.sort_by(|a, b| a.category.cmp(&b.category).then(a.name.cmp(&b.name)));
        let listed: std::collections::HashSet<&str> = operators.iter().map(|o| o.name.as_str()).collect();
        let not_listed = pw_auto::opref::reference()
            .values()
            .filter(|r| !listed.contains(r.name.as_str()))
            .map(|r| ReferenceOnly {
                name: r.name.clone(),
                category: r.category.clone(),
                scopes: r.scopes.clone(),
                definition: r.definition.clone(),
                description: r.description.clone(),
                documentation: r.documentation.clone(),
            })
            .collect();
        Ok(OperatorReference {
            operators,
            not_listed,
            learned,
            refusals: store.fx_refusals()?,
            quoting: store.fx_quoting()?,
        })
    }

    /// Forgets what BRAIN's refusals taught (after BRAIN changed an operator, or your level
    /// changed): parameter rules, refused values, quoting, and operators it refused.
    pub async fn operator_forget_learned(&self) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        store.clear_fx_refusals()?;
        store.forget_operator_denials()?;
        Ok(())
    }

    /// Your choice for an operator: use it (`Some(true)`: your account has it), never
    /// (`Some(false)`), or let Pitwall decide (`None`). Every generator, template and AI draft
    /// follows it from the next draft on.
    pub async fn operator_access(&self, name: &str, choice: Option<bool>) -> CmdResult<OperatorReference> {
        let (_, store) = self.gate().await?;
        store.set_operator_access(name, choice)?;
        self.operator_reference().await
    }

    /// The operators this account may use, optionally only those for one expression scope
    /// (`REGULAR`, `SELECTION` or `COMBO`: a SuperAlpha's parts have their own operators).
    pub async fn catalog_operators(
        &self,
        scope: Option<&str>,
    ) -> CmdResult<Vec<pw_store::catalog::OperatorRow>> {
        let (_, store) = self.gate().await?;
        let mut ops = store.operators(true)?;
        if let Some(scope) = scope {
            ops.retain(|o| o.scopes.is_empty() || o.scopes.iter().any(|s| s.eq_ignore_ascii_case(scope)));
        }
        Ok(ops)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use pw_mock_brain::{MockBrain, MockConfig};
    use pw_session::secrets::MemoryStore;

    const EMAIL: &str = "researcher@example.com";
    const PASSWORD: &str = "pw";

    async fn rig() -> (MockBrain, tempfile::TempDir, Core) {
        let mock = MockBrain::start(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            existing_alphas: 12,
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = Core::new(
            home.path().to_path_buf(),
            &mock.base_url(),
            Arc::new(MemoryStore::default()),
            SessionConfig::default(),
        )
        .unwrap();
        core.session().restore().await;
        (mock, home, core)
    }

    fn args(source: &str) -> FxCheckArgs {
        FxCheckArgs {
            source: source.into(),
            scope: FxScope::Regular,
            neutralization: None,
            nan_handling: None,
        }
    }

    #[tokio::test]
    async fn every_command_is_gated() {
        let (mock, _home, core) = rig().await;
        assert_eq!(core.home_summary().await.unwrap_err().kind, "locked");
        assert_eq!(
            core.fx_check(&args("rank(close)")).await.unwrap_err().kind,
            "locked"
        );
        assert_eq!(
            core.catalog_search("close", None, None, 10).await.unwrap_err().kind,
            "locked"
        );
        assert_eq!(core.biometric_url().unwrap_err().kind, "locked");
        assert!(mock.calls().is_empty());
    }

    #[tokio::test]
    async fn a_licence_is_needed_when_the_build_asks_for_one() {
        let (_mock, home, core) = rig().await;
        let (private, public) = pw_license::keygen().unwrap();
        core.license_gate()
            .set_key(Some(pw_license::public_key(&public).unwrap()));
        assert_eq!(core.license_status().await.state, "signedOut");
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();

        // Signed in, no licence: every gated command refuses — not only home, but a local check and
        // a catalog read too, so a command that forgot to go through the gate would be caught here.
        assert_eq!(core.home_summary().await.unwrap_err().kind, "unlicensed");
        assert_eq!(
            core.fx_check(&args("rank(close)")).await.unwrap_err().kind,
            "unlicensed"
        );
        assert_eq!(
            core.catalog_search("close", None, None, 10).await.unwrap_err().kind,
            "unlicensed"
        );
        let status = core.license_status().await;
        assert_eq!(
            (status.state, status.user_id.as_deref()),
            ("missing", Some("MOCK0001"))
        );

        let lic = |user: &str, expires: Option<u64>| pw_license::License {
            v: 1,
            user: user.into(),
            name: "Tester".into(),
            issued: 0,
            expires,
            id: None,
        };
        // Another account's licence, an expired one and a forged one are refused and not kept.
        let other = pw_license::issue(&private, &lic("SOMEONE9", None)).unwrap();
        assert_eq!(core.license_install(&other).await.unwrap_err().kind, "unlicensed");
        let old = pw_license::issue(&private, &lic("MOCK0001", Some(1))).unwrap();
        assert_eq!(core.license_install(&old).await.unwrap_err().kind, "unlicensed");
        let (stranger, _) = pw_license::keygen().unwrap();
        let forged = pw_license::issue(&stranger, &lic("MOCK0001", None)).unwrap();
        assert_eq!(
            core.license_install(&forged).await.unwrap_err().kind,
            "unlicensed"
        );
        assert!(!home.path().join("license.txt").exists());

        let good = pw_license::issue(&private, &lic("MOCK0001", Some(u64::MAX))).unwrap();
        let status = core.license_install(&good).await.unwrap();
        assert_eq!((status.state, status.name.as_deref()), ("valid", Some("Tester")));
        assert!(core.home_summary().await.is_ok());

        // A licence file edited by hand stops working.
        std::fs::write(home.path().join("license.txt"), other).unwrap();
        assert_eq!(core.license_status().await.state, "wrongAccount");
        assert_eq!(core.home_summary().await.unwrap_err().kind, "unlicensed");

        // Builds without a key need no licence.
        core.license_gate().set_key(None);
        assert_eq!(core.license_status().await.state, "notRequired");
        assert!(core.home_summary().await.is_ok());
    }

    #[tokio::test]
    async fn revocations_and_an_unreachable_list_lock_the_app() {
        let (_mock, home, core) = rig().await;
        let (private, public) = pw_license::keygen().unwrap();
        core.license_gate()
            .set_key(Some(pw_license::public_key(&public).unwrap()));
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        let now = core.trusted_now();
        let licence = pw_license::issue(
            &private,
            &pw_license::License {
                v: 1,
                user: "MOCK0001".into(),
                name: "Tester".into(),
                issued: now - 10,
                expires: None,
                id: Some("L1".into()),
            },
        )
        .unwrap();
        let list = |revoked: Vec<pw_license::Revoked>| {
            pw_license::sign_control(
                &private,
                &pw_license::Control {
                    v: 1,
                    issued: now,
                    revoked,
                },
            )
            .unwrap()
        };
        // The owner's list was never reached: a licence is not accepted yet.
        core.license_gate().set_control(home.path(), None, 0);
        assert_eq!(
            core.license_install(&licence).await.unwrap_err().kind,
            "unlicensed"
        );
        // Reached, nothing revoked: it works.
        core.license_gate()
            .set_control(home.path(), Some(&list(Vec::new())), now);
        assert_eq!(core.license_install(&licence).await.unwrap().state, "valid");
        assert!(core.home_summary().await.is_ok());
        // The owner revokes it: every command refuses and the status says why.
        let revoked = list(vec![pw_license::Revoked {
            license: Some("L1".into()),
            user: None,
            reason: "shared".into(),
            at: now,
        }]);
        core.license_gate().set_control(home.path(), Some(&revoked), now);
        assert_eq!(core.home_summary().await.unwrap_err().kind, "unlicensed");
        let status = core.license_status().await;
        assert_eq!(status.state, "revoked");
        assert!(status.message.unwrap_or_default().contains("shared"));
        // A list last reached over a week ago stops the app until it is reached again.
        core.license_gate()
            .set_control(home.path(), Some(&list(Vec::new())), now - 8 * 86_400);
        assert_eq!(core.license_status().await.state, "unchecked");
        // Deleting the kept list does not help: unreached is refused too.
        std::fs::remove_file(home.path().join("license-control.txt")).unwrap();
        core.license_gate().set_control(home.path(), None, 0);
        assert_eq!(core.license_status().await.state, "unchecked");
    }

    #[tokio::test]
    async fn an_edited_saved_session_cannot_borrow_another_accounts_licence() {
        let mock = MockBrain::start(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemoryStore::default());
        let first = Core::new(
            home.path().to_path_buf(),
            &mock.base_url(),
            secrets.clone(),
            SessionConfig::default(),
        )
        .unwrap();
        first.session().restore().await;
        first.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        // Someone edits the saved session to name another account, which holds a licence.
        let service = pw_session::secrets::SERVICE_TOKEN;
        let account = EMAIL.trim().to_lowercase();
        let saved = secrets.get(service, &account).unwrap().unwrap();
        let mut record: serde_json::Value = serde_json::from_str(&saved).unwrap();
        record["userId"] = "LICENSED1".into();
        secrets.set(service, &account, &record.to_string()).unwrap();
        let (private, public) = pw_license::keygen().unwrap();
        let licence = pw_license::issue(
            &private,
            &pw_license::License {
                v: 1,
                user: "LICENSED1".into(),
                name: "Someone".into(),
                issued: 0,
                expires: None,
                id: None,
            },
        )
        .unwrap();
        std::fs::write(home.path().join("license.txt"), licence).unwrap();

        let second = Core::new(
            home.path().to_path_buf(),
            &mock.base_url(),
            secrets.clone(),
            SessionConfig::default(),
        )
        .unwrap();
        second
            .license_gate()
            .set_key(Some(pw_license::public_key(&public).unwrap()));
        second.session().restore().await;
        // BRAIN says whose session it is: the edited record is refused and nothing opens.
        assert!(second.home_summary().await.is_err());
        assert!(!matches!(second.session().state(), SessionState::Active(_)));
    }

    #[tokio::test]
    async fn an_expiring_licence_stops_at_once_not_after_the_recheck_window() {
        let (_mock, home, core) = rig().await;
        let (private, public) = pw_license::keygen().unwrap();
        core.license_gate()
            .set_key(Some(pw_license::public_key(&public).unwrap()));
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let exp = now + 3_600;
        let soon = pw_license::issue(
            &private,
            &pw_license::License {
                v: 1,
                user: "MOCK0001".into(),
                name: "Tester".into(),
                issued: 0,
                expires: Some(exp),
                id: None,
            },
        )
        .unwrap();
        assert_eq!(core.license_install(&soon).await.unwrap().state, "valid");
        assert!(core.home_summary().await.is_ok(), "valid before expiry");
        // The data folder now records a time past the licence's end (the clock moved on). Although the
        // good verdict was just cached, the next command must refuse at once rather than ride the
        // cache for the rest of the recheck window.
        std::fs::write(home.path().join("license.seen"), (exp + 10).to_string()).unwrap();
        assert_eq!(core.home_summary().await.unwrap_err().kind, "unlicensed");
        assert_eq!(core.license_status().await.state, "expired");
    }

    #[tokio::test]
    async fn signed_in_commands_work() {
        let (_mock, _home, core) = rig().await;
        assert_eq!(
            core.sign_in(EMAIL, "nope", true).await.unwrap_err().kind,
            "invalidCredentials"
        );
        assert!(matches!(
            core.sign_in(EMAIL, PASSWORD, true).await.unwrap(),
            SessionState::Active(_)
        ));

        let summary = core.home_summary().await.unwrap();
        assert_eq!(summary.alphas, 0);
        assert!(summary.quota.is_none());

        // A non-ASCII comment before the error: offsets must be UTF-16 for the web view.
        let report = core
            .fx_check(&args("/* é */ rank(ts_mean(close, 37)"))
            .await
            .unwrap();
        assert!(!report.simulatable);
        let syntax = report.diagnostics.iter().find(|d| d.code == "FX0001").unwrap();
        assert_eq!(syntax.line, 1);
        let ok = core.fx_check(&args("rank(-ts_mean(close, 20))")).await.unwrap();
        assert!(ok.simulatable);
        assert!(ok.canonical.is_some());
        assert_eq!(ok.analysis.unwrap().operator_count, 3);

        assert!(core.catalog_search("close", None, None, 10).await.unwrap().is_empty());
        // The app fetches submitted alphas only; the warehouse statistics below want every alpha
        // the mock account has, so they are listed straight through pw-sync.
        assert_eq!(core.sync_alphas(false).await.unwrap().total, 3, "submitted ones");
        let (_, store) = core.gate().await.unwrap();
        let report = pw_sync::sync_alphas(
            core.session(),
            &store,
            pw_sync::AlphaSyncOptions {
                full: true,
                ..pw_sync::AlphaSyncOptions::all()
            },
            &|_: &str| {},
        )
        .await
        .unwrap();
        assert_eq!(report.total, 12);
        let filter = pw_store::alphas::AlphaFilter {
            min_sharpe: Some(1.0),
            ..Default::default()
        };
        let rows = core.alphas(&filter).await.unwrap();
        assert!(!rows.is_empty() && rows.iter().all(|r| r.is.unwrap().sharpe.unwrap() >= 1.0));
        assert!(core.home_summary().await.unwrap().alphas_synced_until.is_some());
        let integrity = core.alpha_integrity(&rows[0].alpha_id).await.unwrap().unwrap();
        assert_eq!(integrity.family_size, 6);
        assert!(core.alpha_pnl(&rows[0].alpha_id).await.unwrap().is_none());
        let pnl = core.sync_pnl(None, vec![], vec![]).await.unwrap();
        assert_eq!((pnl.stored, pnl.with_pnl), (12, 12));
        assert_eq!(
            core.alpha_pnl(&rows[0].alpha_id).await.unwrap().unwrap().len(),
            2520
        );
        let exact = core.alpha_integrity(&rows[0].alpha_id).await.unwrap().unwrap();
        assert_eq!(exact.method, pw_store::integrity::Method::DailyPnl);
        let correlated = core
            .alpha_correlations(
                &rows[0].alpha_id,
                pw_store::integrity::CorrelationScope::SameRegion,
                5,
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(correlated.len(), 5);
        assert_eq!(core.home_summary().await.unwrap().pnl.with_series, 12);
        assert_eq!(core.alpha_integrity("NOPE").await.unwrap_err().kind, "store");
        assert!(matches!(
            core.sign_out(false).await.unwrap(),
            SessionState::SignedOut { .. }
        ));
        assert_eq!(core.home_summary().await.unwrap_err().kind, "locked");
    }

    #[derive(Debug)]
    struct TestClock(std::sync::atomic::AtomicU64);

    impl pw_session::Clock for TestClock {
        fn now(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// SPC prompts: kept once, checked as the competition validates them, ready to submit by hand.
    #[tokio::test]
    async fn spc_prompts_are_kept_checked_and_never_repeated() {
        let (_mock, _home, core) = rig().await;
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        let o = core.spc_overview().await.unwrap();
        assert!(o.prompts.is_empty() && o.coverage.instruments == 0);
        assert!(o.coverage.short.iter().any(|s| s.contains("500")));
        let draft = pw_store::spc_prompts::SpcPromptDraft {
            name: "FCF quality".into(),
            prompt_text: "Find 50 global companies whose free cash flow yield rose for three quarters while their debt fell. confidence_score, investment_horizon, return_prediction, isin, mic as JSON.".into(),
            sector: Some("industrials".into()),
            frequency: "weekly".into(),
            weight: 0.5,
            ..Default::default()
        };
        let v = core.spc_save(draft.clone()).await.unwrap();
        assert_eq!(
            v.prompt.sector.as_deref(),
            Some("Industrials"),
            "known names in any case"
        );
        assert_eq!(v.prompt.frequency, "Weekly");
        assert!(v.states_format);
        // The same idea reworded slightly is a repeat.
        let mut again = draft.clone();
        again.prompt_text = draft.prompt_text.replace("50", "fifty");
        assert_eq!(core.spc_save(again).await.unwrap_err().kind, "invalid");
        // Without an AI provider, generating and running say so.
        let no_provider = core.spc_generate(String::new(), None, None).await.unwrap_err();
        assert_eq!(no_provider.kind, "invalid");
        assert!(no_provider.message.contains("Enable a text provider"));
        assert_eq!(
            core.spc_run(v.prompt.id.clone(), true, None).await.unwrap_err().kind,
            "invalid"
        );
        assert_eq!(
            core.spc_run(v.prompt.id.clone(), false, None).await.unwrap_err().kind,
            "ai"
        );
        // A passing sample keeps the user's choices and offers a frequency based on the horizons.
        let out = r#"[{"company_name":"Apple Inc.","ticker":"AAPL","isin":"US0378331005","mic":"XNAS","confidence_score":0.8,"investment_horizon":60,"return_prediction":0.05},
                     {"company_name":"SAP SE","ticker":"SAP","isin":"DE0007164600","mic":"XETR","confidence_score":-0.4,"investment_horizon":40,"return_prediction":0.03}]"#;
        let c = core
            .spc_check(
                v.prompt.id.clone(),
                out.into(),
                Some("claude".into()),
                Some("claude-test".into()),
            )
            .await
            .unwrap();
        assert_eq!(c.prompt.status, "tested");
        assert!(c.check.as_ref().unwrap().problems.is_empty());
        assert_eq!(c.prompt.model.as_deref(), Some("Claude"));
        assert_eq!(c.prompt.frequency, "Weekly");
        assert_eq!(c.suggested_frequency.as_deref(), Some("Monthly"));
        assert_eq!(c.prompt.weight, 0.5);
        assert!(c.segments.contains(&"Americas".to_string()) && c.segments.contains(&"EMEA".to_string()));
        let o = core.spc_overview().await.unwrap();
        assert_eq!(o.coverage.instruments, 2);
        assert_eq!(
            core.spc_mark(c.prompt.id.clone(), true)
                .await
                .unwrap()
                .prompt
                .status,
            "submitted"
        );
        // A prompt's sector preference gives no evidence about its returned instruments.
        assert!(!c.segments.contains(&"Industrials".to_string()), "{:?}", c.segments);
        assert!(c.instruments.iter().all(|i| i.sector.is_none()));
        // A position a listing check found no such ISIN for is dropped, the rest kept as they are.
        {
            let (_, store) = core.gate().await.unwrap();
            store
                .set_spc_listing(&c.prompt.id, "DE0007164600", "notFound", "test")
                .unwrap();
            store
                .set_spc_listing(&c.prompt.id, "US0378331005", "listed", "test")
                .unwrap();
        }
        let dropped = core.spc_drop_unlisted(c.prompt.id.clone()).await.unwrap();
        assert_eq!(dropped.check.as_ref().unwrap().positions.len(), 1);
        assert_eq!(dropped.instruments[0].listing.as_deref(), Some("listed"));
        // A broken output keeps its problems.
        let bad = core
            .spc_check(c.prompt.id.clone(), "not json".into(), None, None)
            .await
            .unwrap();
        assert!(!bad.check.unwrap().problems.is_empty());
        core.spc_delete(c.prompt.id.clone()).await.unwrap();
        assert!(core.spc_overview().await.unwrap().prompts.is_empty());
    }

    #[tokio::test]
    async fn desktop_spc_uses_the_selected_anthropic_model_and_server_search() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (_brain, _home, core) = rig().await;
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/", listener.local_addr().unwrap());
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let writes = seen.clone();
        let server = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut bytes = Vec::new();
                let end = loop {
                    let mut chunk = [0_u8; 8192];
                    let count = socket.read(&mut chunk).await.unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&chunk[..count]);
                    if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") { break end + 4; }
                };
                let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                if !head.starts_with("post /v3/mapping") {
                    assert!(head.contains("x-api-key: test-anthropic-token"));
                }
                let length = head.lines().find_map(|line| line.strip_prefix("content-length:")?.trim().parse::<usize>().ok()).unwrap_or(0);
                while bytes.len() < end + length {
                    let mut chunk = [0_u8; 8192];
                    let count = socket.read(&mut chunk).await.unwrap();
                    assert!(count > 0);
                    bytes.extend_from_slice(&chunk[..count]);
                }
                let body = if head.starts_with("post /v3/mapping") {
                    let request: serde_json::Value = serde_json::from_slice(&bytes[end..end + length]).unwrap();
                    assert_eq!(request[0]["idValue"], "DE0007164600");
                    assert_eq!(request[0]["micCode"], "XETR");
                    assert_eq!(request[1]["idValue"], "US0378331005");
                    serde_json::json!([
                        {"data":[{"name":"SAP SE","ticker":"SAP","exchCode":"GY"}]},
                        {"data":[{"name":"Apple Inc","ticker":"AAPL","exchCode":"US"}]}
                    ])
                } else if head.starts_with("get /v1/models") {
                    serde_json::json!({"data": [{"id": "claude-sonnet-5", "display_name": "Claude Sonnet 5", "capabilities": {"server_tools": {"web_search": {"supported": true}}}}], "has_more": false})
                } else {
                    assert!(head.starts_with("post /v1/messages"));
                    let request = serde_json::from_slice(&bytes[end..end + length]).unwrap();
                    writes.lock().unwrap().push(request);
                    let output = serde_json::json!({"positions": [
                        {"company_name":"SAP SE", "ticker":"SAP", "isin":"DE0007164600", "mic":"XETR", "confidence_score":0.6, "investment_horizon":30, "return_prediction":0.04},
                        {"company_name":"Apple Inc", "ticker":"WRONG", "isin":"US0378331005", "mic":"XNAS", "confidence_score":0.4, "investment_horizon":30, "return_prediction":0.02}
                    ]});
                    serde_json::json!({"model":"claude-sonnet-5", "stop_reason":"end_turn", "usage":{"input_tokens":150,"output_tokens":75,"server_tool_use":{"web_search_requests":2}}, "content":[{"type":"text", "text":output.to_string()}]})
                }.to_string();
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let settings = pw_auto::AiSettings {
            providers: vec![pw_ai::ProviderConfig { id: "anthropic".into(), preset: "anthropic".into(), base_url: Some(base_url.clone()), ..Default::default() }],
            ..Default::default()
        };
        core.ai_save(&settings).await.unwrap();
        core.ai_set_key(Some("anthropic"), Some("test-anthropic-token")).await.unwrap();
        core.research_mode(Some("ai")).await.unwrap();
        let overview = core.spc_overview().await.unwrap();
        assert!(overview.execution_models.iter().any(|model| model.provider == "anthropic" && model.model == "claude-sonnet-5" && model.can_search));
        let draft = core.spc_save(pw_store::spc_prompts::SpcPromptDraft { name: "Supplier margin fixture".into(),
            prompt_text: "Search for verified supplier margin disclosures. Return company_name, ticker, isin, mic, confidence_score, investment_horizon, return_prediction as JSON.".into(), ..Default::default() }).await.unwrap();
        let result = core.spc_run_using(draft.prompt.id, true, Some(("anthropic".into(), "claude-sonnet-5".into())), &base_url).await.unwrap();
        assert_eq!(result.last_run.unwrap().searches, 2);
        let check = result.check.unwrap();
        assert!(check.problems.is_empty());
        assert_eq!(check.positions[0].ticker, "SAP");
        assert_eq!(check.positions.len(), 1);
        assert_eq!(result.instruments[0].listing.as_deref(), Some("listed"));
        assert!(check.warnings.iter().any(|warning| warning.contains("WRONG")));
        assert_eq!(seen.lock().unwrap().last().unwrap()["tools"][0]["name"], "web_search");
        server.abort();
    }

    /// Reset starts the account over: records, backups and exports gone, still signed in.
    #[tokio::test]
    async fn reset_removes_everything_but_the_sign_in() {
        let (_mock, home, core) = rig().await;
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        core.sync_alphas(true).await.unwrap();
        assert!(core.home_summary().await.unwrap().alphas > 0);
        core.backup_now().await.unwrap();
        std::fs::create_dir_all(home.path().join("exports")).unwrap();
        std::fs::write(home.path().join("exports/x.csv"), "a\n").unwrap();
        assert_eq!(
            core.data_reset("reset".into(), false).await.unwrap_err().kind,
            "invalid"
        );
        let r = core.data_reset("RESET".into(), false).await.unwrap();
        assert!(r.database.rows > 0 && r.files >= 2, "{r:?}");
        assert_eq!(
            core.home_summary().await.unwrap().alphas,
            0,
            "signed in, with nothing"
        );
        assert!(
            core.data_care().await.unwrap().backups.is_empty(),
            "no backups left"
        );
        assert!(!home.path().join("exports").exists());
    }

    #[tokio::test]
    async fn keep_alive_renews_or_locks_as_the_token_runs_out() {
        let mock = MockBrain::start(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let clock = Arc::new(TestClock(std::sync::atomic::AtomicU64::new(1_800_000_000)));
        let core = Core::new(
            home.path().to_path_buf(),
            &mock.base_url(),
            Arc::new(MemoryStore::default()),
            SessionConfig {
                clock: clock.clone(),
                ..SessionConfig::default()
            },
        )
        .unwrap();
        core.session().restore().await;
        let sign_ins = || {
            mock.calls()
                .iter()
                .filter(|c| c.as_str() == "POST /authentication")
                .count()
        };

        // Remembered: renewed in the background 20 minutes before expiry.
        core.sign_in(EMAIL, PASSWORD, true).await.unwrap();
        core.keep_alive().await;
        assert_eq!(sign_ins(), 1, "nothing to do while comfortably valid");
        clock
            .0
            .fetch_add(14_400 - 20 * 60, std::sync::atomic::Ordering::SeqCst);
        core.keep_alive().await;
        assert_eq!(sign_ins(), 2);
        assert!(matches!(core.session().state(), SessionState::Active(_)));

        // Not remembered: locked as soon as the token runs out.
        core.sign_in(EMAIL, PASSWORD, false).await.unwrap();
        clock.0.fetch_add(14_400, std::sync::atomic::Ordering::SeqCst);
        core.keep_alive().await;
        assert!(matches!(core.session().state(), SessionState::Locked { .. }));
        let before = sign_ins();
        core.keep_alive().await;
        assert_eq!(sign_ins(), before, "a locked session is left alone");
    }

    #[test]
    fn utf16_offsets() {
        assert_eq!(utf16("é rank", 3), 2);
        assert_eq!(utf16("😀x", 4), 2);
        assert_eq!(utf16("abc", 99), 3);
    }
}
