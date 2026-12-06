//! # pw-session: the BRAIN session and the login gate
//!
//! Replaces ACE Studio's `session.pkl`. A pickle is a plaintext bearer token that also executes code
//! when loaded. Here:
//!
//! * The password (only with "remember me") and the session token live in the OS credential store
//!   ([`secrets::KeychainStore`]). The only file on disk is `profile.json`, which holds the email and no
//!   secrets.
//! * Restoring a valid session needs no network round trip, so the app opens signed in.
//! * An expiring or rejected token is renewed silently when a password is remembered. Renewal is
//!   single-flight inside the process (a mutex) and across processes (a lock file plus a re-read of
//!   the stored token), so the desktop app and the CLI never sign in twice for the same expiry.
//! * Every BRAIN call needs a [`Capability`], which only an active session can produce. Code that is
//!   not signed in cannot reach BRAIN at all: the login gate is a type, not a check someone may forget.
//! * Failed renewals never retry on their own. Repeated wrong passwords make BRAIN demand a captcha,
//!   so a rejected password locks the session until the user acts.
//! * One BRAIN account per device ([`device`]): the first account that signs in owns the device, and
//!   no other account can sign in on it.

pub mod device;
pub mod secrets;

use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pw_brain::{AuthOutcome, AuthSession, BrainClient, BrainError};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

pub use crate::device::mask_email;
use crate::device::{BINDING_FILE, DeviceLock, realm_of};
use crate::secrets::{SERVICE_PASSWORD, SERVICE_TOKEN, SecretStore, StoreError};

/// Seconds since the Unix epoch, from an injectable clock so tests can move time.
pub trait Clock: Send + Sync {
    fn now(&self) -> u64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[derive(Clone)]
pub struct SessionConfig {
    /// Renew when less than this remains, if a password is remembered.
    pub refresh_threshold: Duration,
    /// Below this a token counts as expired. Leaves room for a long request to finish.
    pub min_valid: Duration,
    /// Token lifetime to ask BRAIN for (it caps it at 14,400 seconds).
    pub token_expiry_secs: u32,
    /// How long to wait for another process that is renewing the same session.
    pub lock_timeout: Duration,
    pub clock: Arc<dyn Clock>,
    /// Extra copies of the device binding besides the session folder's (the apps add one in the
    /// user's configuration folder; see [`device::default_config_dir`]).
    pub device_binding_files: Vec<PathBuf>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            refresh_threshold: Duration::from_secs(30 * 60),
            min_valid: Duration::from_secs(5 * 60),
            token_expiry_secs: 14_400,
            lock_timeout: Duration::from_secs(30),
            clock: Arc::new(SystemClock),
            device_binding_files: Vec::new(),
        }
    }
}

impl std::fmt::Debug for SessionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionConfig")
            .field("refresh_threshold", &self.refresh_threshold)
            .field("min_valid", &self.min_valid)
            .field("token_expiry_secs", &self.token_expiry_secs)
            .field("device_binding_files", &self.device_binding_files)
            .finish_non_exhaustive()
    }
}

/// Why a session that existed can no longer be used without the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum LockReason {
    /// The token expired and no password is remembered.
    Expired,
    /// BRAIN rejected the remembered password (changed elsewhere?). It has been forgotten.
    PasswordRejected,
    /// Too many failed sign-ins: BRAIN wants a captcha, which only its website can show.
    CaptchaRequired,
    /// The token expired and BRAIN could not be reached to renew it. Renewal is retried on next use.
    Unreachable(String),
    /// The session ended (in use, or while the app was closed) and BRAIN wants a biometric check
    /// to renew it. Nothing is opened by itself: the check, and its Persona link, start when you
    /// ask ([`SessionManager::request_biometric`]).
    BiometricRequired,
}

impl LockReason {
    /// Whether the app clears this itself, with no action from the user: an expired token renews
    /// from the remembered password, and an unreachable BRAIN is tried again on the next use. A
    /// rejected password, a captcha, or a biometric check all need the user, so those are not.
    pub fn self_clearing(&self) -> bool {
        matches!(self, LockReason::Expired | LockReason::Unreachable(_))
    }
}

/// What the UI renders. Everything except `Active` shows the sign-in or lock screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum SessionState {
    /// Reading the profile and keychain at start-up.
    Restoring,
    /// No session: show sign-in. `email` pre-fills the form.
    #[serde(rename_all = "camelCase")]
    SignedOut {
        email: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Authenticating {
        email: String,
    },
    /// Finish the Persona check in a browser at `url`, then call [`SessionManager::complete_biometric`].
    #[serde(rename_all = "camelCase")]
    BiometricRequired {
        email: String,
        url: String,
    },
    Active(ActiveSession),
    #[serde(rename_all = "camelCase")]
    Locked {
        email: String,
        reason: LockReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSession {
    pub email: String,
    pub user_id: String,
    /// Unix seconds.
    pub expires_at: u64,
    pub permissions: Vec<String>,
    /// True when the session can renew itself (a password is remembered).
    pub renewable: bool,
    /// True when the session survives a restart. False when the OS has no usable credential store
    /// (for example, Linux without a Secret Service): the session then lives in memory only.
    pub persistent: bool,
}

impl SessionState {
    /// The email this state is about, if any.
    pub fn email(&self) -> Option<&str> {
        match self {
            SessionState::Restoring => None,
            SessionState::SignedOut { email } => email.as_deref(),
            SessionState::Authenticating { email }
            | SessionState::BiometricRequired { email, .. }
            | SessionState::Locked { email, .. } => Some(email),
            SessionState::Active(a) => Some(&a.email),
        }
    }

    /// The same state with its email masked ([`mask_email`]): what a screen may show.
    pub fn masked(mut self) -> Self {
        match &mut self {
            SessionState::Restoring => {}
            SessionState::SignedOut { email } => {
                if let Some(e) = email.as_mut() {
                    *e = mask_email(e);
                }
            }
            SessionState::Authenticating { email }
            | SessionState::BiometricRequired { email, .. }
            | SessionState::Locked { email, .. } => *email = mask_email(email),
            SessionState::Active(a) => a.email = mask_email(&a.email),
        }
        self
    }

    /// Whether the app is getting itself back to a usable session with no action from the user:
    /// reading the keychain at start-up, signing in, or locked for a reason it clears itself (an
    /// expired token, or BRAIN briefly unreachable). Background work waits through these rather than
    /// treating them as a sign-in the user must complete.
    pub fn renewing_itself(&self) -> bool {
        match self {
            SessionState::Restoring | SessionState::Authenticating { .. } => true,
            SessionState::Locked { reason, .. } => reason.self_clearing(),
            _ => false,
        }
    }
}

/// Proof of an active session. Only this crate can create one, so anything that takes a
/// `&Capability` is unreachable while signed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    generation: u64,
    user_id: String,
    expires_at: u64,
}

impl Capability {
    pub fn user_id(&self) -> &str {
        &self.user_id
    }
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    /// Nothing BRAIN-related can run until the user acts. Carries the state to show.
    #[error("not signed in to BRAIN")]
    Locked(SessionState),
    #[error("email or password is incorrect")]
    InvalidCredentials,
    #[error("BRAIN requires a captcha; sign in on the website once, then try again")]
    CaptchaRequired,
    #[error("no biometric sign-in is in progress")]
    NoPendingBiometric,
    /// This device belongs to another BRAIN account. Carries the owner's masked email.
    #[error("this device belongs to the BRAIN account {owner}; Pitwall allows one account per device")]
    DeviceBound { owner: String },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Brain(#[from] BrainError),
    #[error("session profile: {0}")]
    Io(#[from] io::Error),
    /// The stored session said one account and BRAIN another: the stored record was changed.
    #[error("the saved session does not match the account BRAIN reports; sign in again")]
    AccountMismatch,
}

/// The non-secret part of a session, in `profile.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub email: Option<String>,
    pub remember: bool,
    pub last_biometric_at: Option<u64>,
}

/// The token as stored in the credential store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenRecord {
    token: String,
    user_id: String,
    obtained_at: u64,
    expires_at: u64,
    permissions: Vec<String>,
}

struct PendingBiometric {
    email: String,
    password: String,
    remember: bool,
    url: url::Url,
}

#[derive(Default)]
struct Current {
    profile: Profile,
    record: Option<TokenRecord>,
    /// A token BRAIN rejected even though the clock says it is valid.
    dead: Option<String>,
    generation: u64,
    pending: Option<PendingBiometric>,
    /// Whether the current token is in the credential store.
    persistent: bool,
    /// The token and user id BRAIN itself confirmed (at sign-in, or by asking it since). A session
    /// read back from the credential store is unconfirmed until BRAIN says whose it is.
    confirmed: Option<(String, String)>,
}

pub struct SessionManager {
    client: BrainClient,
    store: Arc<dyn SecretStore>,
    device: DeviceLock,
    dir: PathBuf,
    cfg: SessionConfig,
    state: watch::Sender<SessionState>,
    current: Mutex<Current>,
    /// Serializes sign-in and renewal within this process.
    renewal: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for SessionManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionManager")
            .field("dir", &self.dir)
            .field("state", &*self.state.borrow())
            .finish_non_exhaustive()
    }
}

const PROFILE_FILE: &str = "profile.json";
const LOCK_FILE: &str = "session.lock";

fn account(email: &str) -> String {
    email.trim().to_lowercase()
}

impl SessionManager {
    /// `dir` holds `profile.json` and the renewal lock file. Call [`restore`](Self::restore) next.
    pub fn new(
        client: BrainClient,
        store: Arc<dyn SecretStore>,
        dir: impl Into<PathBuf>,
        cfg: SessionConfig,
    ) -> Arc<Self> {
        let dir: PathBuf = dir.into();
        let mut files = vec![dir.join(BINDING_FILE)];
        files.extend(cfg.device_binding_files.iter().cloned());
        let device = DeviceLock::new(store.clone(), files, realm_of(client.base_url()));
        Arc::new(Self {
            client,
            store,
            device,
            dir,
            cfg,
            state: watch::channel(SessionState::Restoring).0,
            current: Mutex::new(Current::default()),
            renewal: tokio::sync::Mutex::new(()),
        })
    }

    pub fn client(&self) -> &BrainClient {
        &self.client
    }

    pub fn state(&self) -> SessionState {
        self.state.borrow().clone()
    }

    /// State changes, for the UI.
    pub fn subscribe(&self) -> watch::Receiver<SessionState> {
        self.state.subscribe()
    }

    fn current(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> u64 {
        self.cfg.clock.now()
    }

    fn set_state(&self, s: SessionState) {
        self.state.send_replace(s);
    }

    // ── Start-up ─────────────────────────────────────────────────────────────────────────────────

    /// Restores the last session from disk and the credential store. A stored token that is still
    /// valid is used as is, without a network call; an expiring one is renewed if possible.
    pub async fn restore(&self) -> SessionState {
        let profile = match self.read_profile() {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("ignoring unreadable session profile: {e}");
                Profile::default()
            }
        };
        let Some(email) = profile.email.clone() else {
            self.set_state(SessionState::SignedOut { email: None });
            return self.state();
        };
        if self.device.check_email(&email).is_err() {
            tracing::error!(
                "the saved session belongs to an account other than this device's; not restoring it"
            );
            self.set_state(SessionState::SignedOut { email: None });
            return self.state();
        }
        let record = match self.read_token(&email) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("cannot read the stored session token: {e}");
                None
            }
        };
        {
            let mut cur = self.current();
            cur.persistent = record.is_some();
            cur.profile = profile;
            cur.record = record;
            cur.confirmed = None;
            cur.dead = None;
            cur.generation += 1;
        }
        let usable = self.usable_record();
        match usable {
            Some(rec) => {
                self.client.set_token(Some(rec.token.clone()));
                self.set_state(SessionState::Active(self.active_view(&email, &rec)));
                if self.remaining(&rec) < self.cfg.refresh_threshold.as_secs() {
                    let _ = self.renew(None).await;
                }
            }
            None => {
                self.set_state(SessionState::Locked {
                    email: email.clone(),
                    reason: LockReason::Expired,
                });
                // Renews by itself where BRAIN allows it; a biometric check waits for your click.
                let _ = self.renew(None).await;
            }
        }
        self.state()
    }

    // ── Interactive sign-in ──────────────────────────────────────────────────────────────────────

    /// Signs in with a password the user typed. With `remember`, the password goes to the credential
    /// store so the session can renew itself.
    pub async fn sign_in(
        &self,
        email: &str,
        password: &str,
        remember: bool,
    ) -> Result<SessionState, SessionError> {
        let _guard = self.renewal.lock().await;
        let email = email.trim().to_string();
        if let Err(owner) = self.device.check_email(&email) {
            return Err(SessionError::DeviceBound {
                owner: mask_email(&owner.email),
            });
        }
        let before = self.state();
        self.set_state(SessionState::Authenticating { email: email.clone() });
        let outcome = self
            .client
            .authenticate(&email, password, Some(self.cfg.token_expiry_secs))
            .await;
        match outcome {
            Ok(AuthOutcome::Authenticated(session)) => {
                if let Err(e) = self
                    .adopt_checked(&email, password, remember, session, false)
                    .await
                {
                    self.set_state(before);
                    return Err(e);
                }
                Ok(self.state())
            }
            Ok(AuthOutcome::BiometricRequired { url }) => {
                self.current().pending = Some(PendingBiometric {
                    email: email.clone(),
                    password: password.to_string(),
                    remember,
                    url: url.clone(),
                });
                self.set_state(SessionState::BiometricRequired {
                    email,
                    url: url.to_string(),
                });
                Ok(self.state())
            }
            Ok(AuthOutcome::CaptchaRequired) => {
                self.set_state(before);
                Err(SessionError::CaptchaRequired)
            }
            Ok(AuthOutcome::InvalidCredentials) => {
                self.set_state(before);
                Err(SessionError::InvalidCredentials)
            }
            Err(e) => {
                self.set_state(before);
                Err(e.into())
            }
        }
    }

    /// Call after the user finished the Persona check in the browser. Returns the new state, which
    /// stays `BiometricRequired` while BRAIN has not seen the check complete.
    pub async fn complete_biometric(&self) -> Result<SessionState, SessionError> {
        let _guard = self.renewal.lock().await;
        let (url, email, password, remember) = {
            let cur = self.current();
            let p = cur.pending.as_ref().ok_or(SessionError::NoPendingBiometric)?;
            (p.url.clone(), p.email.clone(), p.password.clone(), p.remember)
        };
        match self.client.complete_biometric(&url, &email, &password).await? {
            Some(session) => {
                self.current().pending = None;
                if let Err(e) = self
                    .adopt_checked(&email, &password, remember, session, true)
                    .await
                {
                    self.set_state(SessionState::SignedOut { email: None });
                    return Err(e);
                }
            }
            None => self.set_state(SessionState::BiometricRequired {
                email,
                url: url.to_string(),
            }),
        }
        Ok(self.state())
    }

    /// After a session ended and BRAIN wants a biometric check: starts the check now, because you
    /// asked. BRAIN is always asked for a fresh link with the remembered password (and may sign in
    /// without a check at all), so the link you get has not been sitting unused.
    pub async fn request_biometric(&self) -> Result<SessionState, SessionError> {
        let _guard = self.renewal.lock().await;
        let SessionState::Locked {
            email,
            reason: LockReason::BiometricRequired,
        } = self.state()
        else {
            return Ok(self.state());
        };
        let password = self
            .current()
            .pending
            .as_ref()
            .map(|p| p.password.clone())
            .or_else(|| self.store.get(SERVICE_PASSWORD, &account(&email)).ok().flatten());
        let Some(password) = password else {
            self.current().pending = None;
            self.set_state(SessionState::Locked {
                email,
                reason: LockReason::Expired,
            });
            return Ok(self.state());
        };
        match self
            .client
            .authenticate(&email, &password, Some(self.cfg.token_expiry_secs))
            .await?
        {
            AuthOutcome::Authenticated(session) => {
                self.current().pending = None;
                self.adopt_checked(&email, &password, true, session, false)
                    .await?;
            }
            AuthOutcome::BiometricRequired { url } => {
                self.current().pending = Some(PendingBiometric {
                    email: email.clone(),
                    password,
                    remember: true,
                    url: url.clone(),
                });
                self.set_state(SessionState::BiometricRequired {
                    email,
                    url: url.to_string(),
                });
            }
            AuthOutcome::CaptchaRequired => {
                let _ = self.lock(&email, LockReason::CaptchaRequired);
            }
            AuthOutcome::InvalidCredentials => {
                self.store.delete(SERVICE_PASSWORD, &account(&email))?;
                self.current().profile.remember = false;
                let profile = self.current().profile.clone();
                self.write_profile(&profile)?;
                let _ = self.lock(&email, LockReason::PasswordRejected);
            }
        }
        Ok(self.state())
    }

    /// Abandons a biometric sign-in in progress.
    pub fn cancel_biometric(&self) {
        let pending = self.current().pending.take();
        if let Some(p) = pending {
            self.set_state(SessionState::SignedOut { email: Some(p.email) });
        }
    }

    /// Signs out at BRAIN and removes the stored token and remembered password, so the next start
    /// does not sign in again. `forget` also removes the email that pre-fills the sign-in form.
    pub async fn sign_out(&self, forget: bool) -> Result<(), SessionError> {
        let _guard = self.renewal.lock().await;
        if let Err(e) = self.client.sign_out().await {
            tracing::warn!("BRAIN sign-out failed; removing the local session anyway: {e}");
        }
        self.client.set_token(None);
        let profile = {
            let mut cur = self.current();
            cur.record = None;
            cur.pending = None;
            cur.generation += 1;
            cur.profile.remember = false;
            cur.profile.clone()
        };
        if let Some(email) = &profile.email {
            self.store.delete(SERVICE_TOKEN, &account(email))?;
            self.store.delete(SERVICE_PASSWORD, &account(email))?;
        }
        let email = if forget {
            self.current().profile = Profile::default();
            self.remove_profile()?;
            None
        } else {
            self.write_profile(&profile)?;
            profile.email
        };
        self.set_state(SessionState::SignedOut { email });
        Ok(())
    }

    // ── The gate ─────────────────────────────────────────────────────────────────────────────────

    /// A capability for an active session, without renewing anything. `None` while locked.
    pub fn capability(&self) -> Option<Capability> {
        if !matches!(*self.state.borrow(), SessionState::Active(_)) {
            return None;
        }
        let cur = self.current();
        let rec = cur.record.as_ref()?;
        let alive = cur.dead.as_deref() != Some(rec.token.as_str())
            && rec.expires_at.saturating_sub(self.now()) >= self.cfg.min_valid.as_secs();
        alive.then(|| Capability {
            generation: cur.generation,
            user_id: rec.user_id.clone(),
            expires_at: rec.expires_at,
        })
    }

    /// A capability for a session that will stay valid for a while, renewing the token first if
    /// needed and possible.
    pub async fn ensure_active(&self) -> Result<Capability, SessionError> {
        if let Some(cap) = self.comfortable() {
            return Ok(cap);
        }
        self.renew(None).await
    }

    /// The signed-in BRAIN user id as BRAIN itself reports it. A session read back from the credential
    /// store is confirmed once by asking BRAIN whose session it is (`GET /authentication`); a stored
    /// record that names another account is discarded and you sign in again. Needs BRAIN once per
    /// token: offline, an unconfirmed session stays unconfirmed (an error).
    pub async fn confirm_user(&self) -> Result<String, SessionError> {
        let cap = self.ensure_active().await?;
        let (token, user) = {
            let cur = self.current();
            let Some(rec) = cur.record.as_ref() else {
                return Err(SessionError::Locked(self.state()));
            };
            if let Some((t, u)) = &cur.confirmed
                && *t == rec.token
            {
                return Ok(u.clone());
            }
            (rec.token.clone(), rec.user_id.clone())
        };
        match self.client.auth_status().await? {
            Some(info) if info.user_id.trim().eq_ignore_ascii_case(user.trim()) => {
                let mut cur = self.current();
                if cur.record.as_ref().is_some_and(|r| r.token == token) {
                    cur.confirmed = Some((token, info.user_id.clone()));
                }
                Ok(info.user_id)
            }
            Some(_) => {
                tracing::error!("the stored session names another account than BRAIN reports; discarding it");
                let email = {
                    let mut cur = self.current();
                    cur.record = None;
                    cur.confirmed = None;
                    cur.profile.email.clone()
                };
                self.client.set_token(None);
                if let Some(e) = &email
                    && let Err(err) = self.store.delete(SERVICE_TOKEN, &account(e))
                {
                    tracing::warn!("could not remove the stored session: {err}");
                }
                self.set_state(SessionState::SignedOut { email });
                Err(SessionError::AccountMismatch)
            }
            None => {
                // BRAIN no longer accepts the token: renew (a fresh sign-in is confirmed by BRAIN).
                self.handle_unauthorized(&cap).await?;
                let cur = self.current();
                match (&cur.confirmed, &cur.record) {
                    (Some((t, u)), Some(r)) if *t == r.token => Ok(u.clone()),
                    _ => Err(SessionError::Locked(self.state())),
                }
            }
        }
    }

    /// Call when BRAIN answered 401 to a request made with `failed`. The token is dead whatever the
    /// clock says; renews unless another task already did.
    pub async fn handle_unauthorized(&self, failed: &Capability) -> Result<Capability, SessionError> {
        self.renew(Some(failed.generation)).await
    }

    /// Runs a BRAIN call behind the gate. A 401 renews the session once and retries.
    pub async fn run<T, F, Fut>(&self, mut call: F) -> Result<T, SessionError>
    where
        F: FnMut(BrainClient) -> Fut,
        Fut: Future<Output = pw_brain::Result<T>>,
    {
        let cap = self.ensure_active().await?;
        match call(self.client.clone()).await {
            Err(BrainError::Unauthorized) => {
                self.handle_unauthorized(&cap).await?;
                Ok(call(self.client.clone()).await?)
            }
            other => Ok(other?),
        }
    }

    /// The fast path: active, and either comfortably valid or not renewable anyway.
    fn comfortable(&self) -> Option<Capability> {
        let cap = self.capability()?;
        let remaining = cap.expires_at.saturating_sub(self.now());
        let renewable = self.current().profile.remember;
        (remaining >= self.cfg.refresh_threshold.as_secs() || !renewable).then_some(cap)
    }

    /// Renews the session. A biometric check BRAIN asks for never starts by itself, at start-up or
    /// while in use: the session locks and waits until you ask ([`Self::request_biometric`]), so a
    /// Persona link is only fetched when you are there to use it.
    async fn renew(&self, failed_generation: Option<u64>) -> Result<Capability, SessionError> {
        let _guard = self.renewal.lock().await;

        // A 401 on a token that has since been replaced needs nothing.
        {
            let mut cur = self.current();
            match failed_generation {
                Some(g) if g == cur.generation => {
                    cur.dead = cur.record.as_ref().map(|r| r.token.clone());
                }
                Some(_) => {
                    drop(cur);
                    if let Some(cap) = self.capability() {
                        return Ok(cap);
                    }
                }
                None => {}
            }
        }
        if failed_generation.is_none()
            && let Some(cap) = self.comfortable()
        {
            return Ok(cap);
        }

        // Only renew automatically from states where that cannot make things worse.
        match self.state() {
            SessionState::Active(_)
            | SessionState::Restoring
            | SessionState::Locked {
                reason: LockReason::Expired | LockReason::Unreachable(_),
                ..
            } => {}
            other => return Err(SessionError::Locked(other)),
        }
        let Some(email) = self.current().profile.email.clone() else {
            self.set_state(SessionState::SignedOut { email: None });
            return Err(SessionError::Locked(self.state()));
        };

        // Another process may be renewing the same session; wait for it, then look at what it stored.
        let _file_lock = self.lock_file().await;
        match self.read_token(&email) {
            Ok(Some(stored)) => {
                let fresh = {
                    let cur = self.current();
                    cur.dead.as_deref() != Some(stored.token.as_str())
                        && cur.record.as_ref().is_none_or(|r| r.token != stored.token)
                };
                if fresh && self.remaining(&stored) >= self.cfg.min_valid.as_secs() {
                    tracing::debug!("adopting a session renewed by another process");
                    return Ok(self.adopt_record(&email, stored));
                }
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("cannot read the stored session token: {e}"),
        }

        let password = match self.store.get(SERVICE_PASSWORD, &account(&email)) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("cannot read the remembered password: {e}");
                None
            }
        };
        let Some(password) = password else {
            return self.keep_or_lock(&email, LockReason::Expired, None);
        };

        let outcome = self
            .client
            .authenticate(&email, &password, Some(self.cfg.token_expiry_secs))
            .await;
        match outcome {
            Ok(AuthOutcome::Authenticated(session)) => {
                self.adopt_checked(&email, &password, true, session, false)
                    .await?;
                self.capability()
                    .ok_or_else(|| SessionError::Locked(self.state()))
            }
            Ok(AuthOutcome::BiometricRequired { url }) => {
                self.current().pending = Some(PendingBiometric {
                    email: email.clone(),
                    password,
                    remember: true,
                    url: url.clone(),
                });
                self.lock(&email, LockReason::BiometricRequired)
            }
            Ok(AuthOutcome::CaptchaRequired) => self.lock(&email, LockReason::CaptchaRequired),
            Ok(AuthOutcome::InvalidCredentials) => {
                // Retrying a rejected password only earns a captcha.
                self.store.delete(SERVICE_PASSWORD, &account(&email))?;
                self.current().profile.remember = false;
                let profile = self.current().profile.clone();
                self.write_profile(&profile)?;
                self.lock(&email, LockReason::PasswordRejected)
            }
            Err(e) if e.is_transient() => {
                let reason = LockReason::Unreachable(e.to_string());
                self.keep_or_lock(&email, reason, Some(e))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// When renewal is impossible: keep using the current token while it lasts, otherwise lock.
    fn keep_or_lock(
        &self,
        email: &str,
        reason: LockReason,
        error: Option<BrainError>,
    ) -> Result<Capability, SessionError> {
        if let Some(cap) = self.capability() {
            return Ok(cap);
        }
        self.client.set_token(None);
        self.set_state(SessionState::Locked {
            email: email.to_string(),
            reason,
        });
        Err(match error {
            Some(e) => SessionError::Brain(e),
            None => SessionError::Locked(self.state()),
        })
    }

    fn lock(&self, email: &str, reason: LockReason) -> Result<Capability, SessionError> {
        self.client.set_token(None);
        self.set_state(SessionState::Locked {
            email: email.to_string(),
            reason,
        });
        Err(SessionError::Locked(self.state()))
    }

    // ── Bookkeeping ──────────────────────────────────────────────────────────────────────────────

    fn remaining(&self, rec: &TokenRecord) -> u64 {
        rec.expires_at.saturating_sub(self.now())
    }

    fn usable_record(&self) -> Option<TokenRecord> {
        let cur = self.current();
        let rec = cur.record.clone()?;
        (cur.dead.as_deref() != Some(rec.token.as_str())
            && self.remaining(&rec) >= self.cfg.min_valid.as_secs())
        .then_some(rec)
    }

    fn active_view(&self, email: &str, rec: &TokenRecord) -> ActiveSession {
        let (renewable, persistent) = {
            let cur = self.current();
            (cur.profile.remember, cur.persistent)
        };
        ActiveSession {
            email: email.to_string(),
            user_id: rec.user_id.clone(),
            expires_at: rec.expires_at,
            permissions: rec.permissions.clone(),
            renewable,
            persistent,
        }
    }

    fn adopt_record(&self, email: &str, rec: TokenRecord) -> Capability {
        self.client.set_token(Some(rec.token.clone()));
        let cap = {
            let mut cur = self.current();
            cur.generation += 1;
            cur.dead = None;
            if cur.confirmed.as_ref().is_some_and(|(t, _)| *t != rec.token) {
                cur.confirmed = None;
            }
            cur.record = Some(rec.clone());
            Capability {
                generation: cur.generation,
                user_id: rec.user_id.clone(),
                expires_at: rec.expires_at,
            }
        };
        self.set_state(SessionState::Active(self.active_view(email, &rec)));
        cap
    }

    /// [`adopt_session`](Self::adopt_session), but only for the device's own account. Another account
    /// is signed out at BRAIN at once and nothing of it is stored. The first account to get here binds
    /// the device.
    async fn adopt_checked(
        &self,
        email: &str,
        password: &str,
        remember: bool,
        session: AuthSession,
        biometric: bool,
    ) -> Result<(), SessionError> {
        if let Err(owner) = self.device.check_user(email, &session.info.user_id) {
            let ours = self.current().record.as_ref().map(|r| r.token.clone());
            self.client.set_token(Some(session.token.clone()));
            if let Err(e) = self.client.sign_out().await {
                tracing::warn!("could not sign the refused session out at BRAIN: {e}");
            }
            self.client.set_token(ours);
            return Err(SessionError::DeviceBound {
                owner: mask_email(&owner.email),
            });
        }
        let user_id = session.info.user_id.clone();
        self.adopt_session(email, password, remember, session, biometric)?;
        self.device.bind(email, &user_id, self.now());
        Ok(())
    }

    /// The device's BRAIN account, if one has signed in on it (masked email).
    pub fn device_owner(&self) -> Option<String> {
        self.device.binding().map(|b| mask_email(&b.email))
    }

    /// Stores a fresh token (and the password, with `remember`) and activates it.
    fn adopt_session(
        &self,
        email: &str,
        password: &str,
        remember: bool,
        session: AuthSession,
        biometric: bool,
    ) -> Result<(), SessionError> {
        let now = self.now();
        let lifetime = match session.info.expires_in {
            0 => u64::from(self.cfg.token_expiry_secs),
            s => s,
        };
        let rec = TokenRecord {
            token: session.token,
            user_id: session.info.user_id,
            obtained_at: now,
            expires_at: now + lifetime,
            permissions: session.info.permissions,
        };
        let key = account(email);
        // A different account signing in replaces the previous one's secrets.
        let previous = self.current().profile.email.clone();
        if let Some(prev) = previous.filter(|p| account(p) != key) {
            for service in [SERVICE_TOKEN, SERVICE_PASSWORD] {
                if let Err(e) = self.store.delete(service, &account(&prev)) {
                    tracing::warn!("could not remove the previous account's secrets: {e}");
                }
            }
        }
        // Without a usable credential store the session still works, in memory only: signing in must
        // not fail because the OS cannot keep a secret.
        let token_json = serde_json::to_string(&rec).map_err(|e| StoreError(e.to_string()))?;
        let persistent = match self.store.set(SERVICE_TOKEN, &key, &token_json) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("the session will not survive a restart: {e}");
                false
            }
        };
        let remember = if remember && persistent {
            match self.store.set(SERVICE_PASSWORD, &key, password) {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("the password could not be remembered: {e}");
                    false
                }
            }
        } else {
            if let Err(e) = self.store.delete(SERVICE_PASSWORD, &key) {
                tracing::warn!("could not remove a remembered password: {e}");
            }
            false
        };
        let profile = {
            let mut cur = self.current();
            cur.persistent = persistent;
            cur.profile.email = Some(email.to_string());
            cur.profile.remember = remember;
            if biometric {
                cur.profile.last_biometric_at = Some(now);
            }
            cur.profile.clone()
        };
        self.write_profile(&profile)?;
        let confirmed = (rec.token.clone(), rec.user_id.clone());
        self.adopt_record(email, rec);
        self.current().confirmed = Some(confirmed);
        Ok(())
    }

    fn read_token(&self, email: &str) -> Result<Option<TokenRecord>, StoreError> {
        let Some(raw) = self.store.get(SERVICE_TOKEN, &account(email))? else {
            return Ok(None);
        };
        match serde_json::from_str(&raw) {
            Ok(rec) => Ok(Some(rec)),
            Err(e) => {
                tracing::warn!("discarding a malformed stored token: {e}");
                Ok(None)
            }
        }
    }

    fn profile_path(&self) -> PathBuf {
        self.dir.join(PROFILE_FILE)
    }

    fn read_profile(&self) -> io::Result<Profile> {
        match std::fs::read(self.profile_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Profile::default()),
            Err(e) => Err(e),
        }
    }

    /// Atomic: write a temporary file, then rename over the old one.
    fn write_profile(&self, profile: &Profile) -> io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{PROFILE_FILE}.tmp"));
        let bytes = serde_json::to_vec_pretty(profile).map_err(io::Error::other)?;
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, self.profile_path())
    }

    fn remove_profile(&self) -> io::Result<()> {
        match std::fs::remove_file(self.profile_path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The cross-process renewal lock. Released when the returned file is dropped. If it cannot be
    /// taken in time, renewal goes ahead anyway: a duplicate sign-in is better than a stuck app.
    async fn lock_file(&self) -> Option<File> {
        let file = match open_lock_file(&self.dir) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("cannot open the session lock file: {e}");
                return None;
            }
        };
        let deadline = tokio::time::Instant::now() + self.cfg.lock_timeout;
        loop {
            match file.try_lock() {
                Ok(()) => return Some(file),
                Err(std::fs::TryLockError::WouldBlock) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(e) => {
                    tracing::warn!("renewing without the session lock: {e}");
                    return None;
                }
            }
        }
    }
}

fn open_lock_file(dir: &Path) -> io::Result<File> {
    std::fs::create_dir_all(dir)?;
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_FILE))
}

#[cfg(test)]
mod mask_tests {
    use super::*;

    #[test]
    fn an_email_is_shown_without_giving_it_away() {
        assert_eq!(mask_email("edrinveyl@gmail.com"), "ed•••l@g•••.com");
        assert_eq!(mask_email("ab@example.co.uk"), "a•••@e•••.uk");
        assert_eq!(mask_email("x@y"), "x•••@y•••");
        assert_eq!(mask_email("researcher"), "re•••r");
        assert!(!mask_email("edrinveyl@gmail.com").contains("rinvey"));
        let s = SessionState::Locked {
            email: "edrinveyl@gmail.com".into(),
            reason: LockReason::Expired,
        }
        .masked();
        assert_eq!(s.email(), Some("ed•••l@g•••.com"));
    }

    #[test]
    fn a_session_that_renews_itself_is_told_apart_from_one_that_needs_you() {
        let locked = |reason| SessionState::Locked {
            email: "e".into(),
            reason,
        };
        // Clears itself: an expired token (renewed from the remembered password) and a BRAIN that
        // could not be reached (tried again). Background work waits through these.
        assert!(locked(LockReason::Expired).renewing_itself());
        assert!(locked(LockReason::Unreachable("timeout".into())).renewing_itself());
        assert!(SessionState::Restoring.renewing_itself());
        assert!(SessionState::Authenticating { email: "e".into() }.renewing_itself());
        // Needs you: a rejected password, a captcha, a biometric check, or no session at all.
        assert!(!locked(LockReason::PasswordRejected).renewing_itself());
        assert!(!locked(LockReason::CaptchaRequired).renewing_itself());
        assert!(!locked(LockReason::BiometricRequired).renewing_itself());
        assert!(!SessionState::SignedOut { email: None }.renewing_itself());
        assert!(LockReason::Expired.self_clearing() && !LockReason::PasswordRejected.self_clearing());
    }
}
