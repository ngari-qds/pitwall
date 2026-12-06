//! Licences in the app: after every BRAIN sign-in the signed-in account needs a licence you issued
//! (see the `pw-license` crate and `pitwall license`). Builds made without a public key
//! (`PITWALL_LICENSE_PUBKEY` unset at build time) need none, so development builds keep working.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use pw_license::{License, LicenseError};
use pw_session::SessionState;
use serde::Serialize;

use crate::core::{CmdResult, CommandError, Core};

/// The public key this build trusts, set when the app is built.
const BUILT_IN_KEY: Option<&str> = option_env!("PITWALL_LICENSE_PUBKEY");

/// How long a verdict is reused before the file and the clock are read again.
const RECHECK: Duration = Duration::from_secs(600);

/// Where the owner publishes revocations (a signed file in the public releases repo), unless the
/// build names another place (`PITWALL_CONTROL_URL`).
const CONTROL_URL: &str = match option_env!("PITWALL_CONTROL_URL") {
    Some(u) => u,
    None => "https://raw.githubusercontent.com/sigmarift/pitwall-releases/main/control.txt",
};

/// How long a copy keeps working without reaching the owner's revocation list.
const CONTROL_GRACE: u64 = 7 * 86_400;

/// Where a licensed copy reports in (a Cloudflare Worker you run), when the build names one
/// (`PITWALL_CHECKIN_URL`). Without it nothing is reported.
pub(crate) const CHECKIN_URL: Option<&str> = option_env!("PITWALL_CHECKIN_URL");

/// What the window shows about the licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseStatus {
    /// `notRequired` (this build checks no licence), `signedOut`, `valid`, `missing`, `invalid`,
    /// `expired`, `wrongAccount`, `revoked` (by the owner), `unchecked` (the owner's revocation list
    /// was not reached for too long) or `unverified` (BRAIN could not confirm the account).
    pub state: &'static str,
    /// The signed-in BRAIN user id: what you send to get a licence.
    pub user_id: Option<String>,
    /// Who the licence was issued to.
    pub name: Option<String>,
    /// The account the licence is for (when it is for another one).
    pub licensed_user: Option<String>,
    /// Unix seconds; none when it never expires.
    pub expires: Option<u64>,
    pub message: Option<String>,
    /// The licence's own id (licences issued before ids existed have none).
    pub license_id: Option<String>,
    /// Whether this copy reports its use (account, app version, system) to the owner.
    pub reports: bool,
}

/// A verdict: for which account, when it was reached, and what it was.
type Verdict = (String, std::time::Instant, Result<License, LicenseError>);

/// The owner's revocation list as last read, and when it was last reached (trusted unix seconds).
#[derive(Clone)]
struct ControlState {
    control: pw_license::Control,
    reached_at: u64,
}

pub(crate) struct LicenseGate {
    key: Mutex<Option<[u8; 32]>>,
    /// The last verdict.
    cache: Mutex<Option<Verdict>>,
    /// Where revocations are read from; `None` checks none (development builds and tests).
    control_url: Mutex<Option<String>>,
    control: Mutex<Option<ControlState>>,
    /// Whether the list was reached since the app started.
    control_fresh: std::sync::atomic::AtomicBool,
    /// The app's version, for check-ins (set at start).
    version: Mutex<String>,
}

impl Default for LicenseGate {
    fn default() -> Self {
        // A key that does not parse closes the app to everyone rather than opening it to anyone.
        let key = BUILT_IN_KEY.filter(|k| !k.trim().is_empty()).map(|k| {
            pw_license::public_key(k).unwrap_or_else(|_| {
                tracing::error!("PITWALL_LICENSE_PUBKEY is not a valid public key: no licence will verify");
                [0; 32]
            })
        });
        let control_url = key.map(|_| CONTROL_URL.to_string());
        Self {
            key: Mutex::new(key),
            cache: Mutex::new(None),
            control_url: Mutex::new(control_url),
            control: Mutex::new(None),
            control_fresh: std::sync::atomic::AtomicBool::new(false),
            version: Mutex::new(String::new()),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn file(home: &Path) -> PathBuf {
    home.join("license.txt")
}

/// The private signing key, present only on the owner's machine (`pitwall license keygen`).
pub(crate) fn signing_key_path(home: &Path) -> PathBuf {
    home.join("license-signing.key")
}

fn seen_file(home: &Path) -> PathBuf {
    home.join("license.seen")
}

fn control_file(home: &Path) -> PathBuf {
    home.join("license-control.txt")
}

fn control_at_file(home: &Path) -> PathBuf {
    home.join("license-control.at")
}

/// This installation's random id, for check-ins (so two machines on one account show as two).
fn install_id(home: &Path) -> String {
    let path = home.join("install-id");
    if let Some(id) = std::fs::read_to_string(&path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() >= 8)
    {
        return id;
    }
    let id = pw_license::new_id().unwrap_or_else(|_| format!("{:x}", unix_now()));
    let _ = std::fs::write(&path, &id);
    id
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Now, but never earlier than the latest time this data folder has seen: setting the computer's
/// clock back does not bring an expired licence back.
fn guarded_now(home: &Path) -> u64 {
    let now = unix_now();
    let seen = std::fs::read_to_string(seen_file(home))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    if now > seen + 3_600 {
        let _ = std::fs::write(seen_file(home), now.to_string());
    }
    now.max(seen)
}

impl LicenseGate {
    /// For tests: trust this key instead of the built-in one (`None` turns licensing off).
    #[cfg(test)]
    pub(crate) fn set_key(&self, key: Option<[u8; 32]>) {
        *lock(&self.key) = key;
        *lock(&self.cache) = None;
        *lock(&self.control_url) = None;
    }

    /// For tests: read revocations from this list (as if just fetched) at `now`.
    #[cfg(test)]
    pub(crate) fn set_control(&self, home: &Path, text: Option<&str>, reached_at: u64) {
        *lock(&self.control_url) = Some("test://control".into());
        *lock(&self.control) = None;
        let _ = std::fs::remove_file(control_file(home));
        let _ = std::fs::remove_file(control_at_file(home));
        if let (Some(t), Some(key)) = (text, self.key()) {
            let control = pw_license::read_control(&key, t).unwrap_or_default();
            self.keep_control(home, t, control, reached_at);
        }
        self.forget();
    }

    pub(crate) fn set_version(&self, version: String) {
        *lock(&self.version) = version;
    }

    fn version(&self) -> String {
        lock(&self.version).clone()
    }

    pub(crate) fn required(&self) -> bool {
        self.key().is_some()
    }

    fn control_url(&self) -> Option<String> {
        lock(&self.control_url).clone()
    }

    /// The list as last read: from memory, else from the data folder.
    fn control_state(&self, home: &Path, key: &[u8; 32]) -> Option<ControlState> {
        if let Some(c) = lock(&self.control).clone() {
            return Some(c);
        }
        let text = std::fs::read_to_string(control_file(home)).ok()?;
        let control = pw_license::read_control(key, &text).ok()?;
        let reached_at = std::fs::read_to_string(control_at_file(home))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let state = ControlState { control, reached_at };
        *lock(&self.control) = Some(state.clone());
        Some(state)
    }

    fn keep_control(&self, home: &Path, text: &str, control: pw_license::Control, reached_at: u64) {
        let _ = std::fs::write(control_file(home), format!("{}\n", text.trim()));
        let _ = std::fs::write(control_at_file(home), reached_at.to_string());
        *lock(&self.control) = Some(ControlState { control, reached_at });
        self.control_fresh
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The owner's revocations applied to `license`: revoked, or not reached for too long.
    fn control_check(
        &self,
        home: &Path,
        key: &[u8; 32],
        license: &License,
        now: u64,
    ) -> Result<(), LicenseError> {
        if self.control_url().is_none() {
            return Ok(());
        }
        let Some(state) = self.control_state(home, key) else {
            return Err(LicenseError::Unchecked);
        };
        if let Some(r) = state.control.revocation_of(license) {
            return Err(LicenseError::Revoked {
                reason: r.reason.clone(),
            });
        }
        if state.reached_at == 0 || now.saturating_sub(state.reached_at) > CONTROL_GRACE {
            return Err(LicenseError::Unchecked);
        }
        Ok(())
    }

    /// Reads the owner's revocation list now. A list older than the one already held is ignored;
    /// a missing list (the owner has published none) counts as reached and empty.
    pub(crate) async fn refresh_control(&self, home: &Path, now: u64) -> Result<(), String> {
        let (Some(url), Some(key)) = (self.control_url(), self.key()) else {
            return Ok(());
        };
        if url.starts_with("test://") {
            return Ok(());
        }
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        // A query string the CDN has not cached, so a fresh revocation is seen at once.
        let resp = client
            .get(format!("{url}?t={now}"))
            .send()
            .await
            .map_err(|e| format!("could not reach the owner's revocation list: {e}"))?;
        let held = self.control_state(home, &key);
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            // The owner has published no list yet: nothing is revoked.
            match held {
                Some(h) => self.keep_reached_only(home, h, now),
                None => self.keep_reached(
                    home,
                    None,
                    pw_license::Control {
                        v: 1,
                        issued: 0,
                        revoked: Vec::new(),
                    },
                    now,
                ),
            }
            self.forget();
            return Ok(());
        }
        if !resp.status().is_success() {
            return Err(format!("the owner's revocation list answered {}", resp.status()));
        }
        let text = resp.text().await.map_err(|e| e.to_string())?;
        let control = pw_license::read_control(&key, &text)
            .map_err(|e| format!("the revocation list does not check out: {e}"))?;
        match held {
            Some(h) if h.control.issued > control.issued => {
                // An older list than the one held (a stale copy): keep ours, but it was reached.
                self.keep_reached_only(home, h, now);
            }
            _ => self.keep_control(home, &text, control, now),
        }
        self.forget();
        Ok(())
    }

    fn keep_reached_only(&self, home: &Path, held: ControlState, now: u64) {
        let _ = std::fs::write(control_at_file(home), now.to_string());
        *lock(&self.control) = Some(ControlState {
            reached_at: now,
            ..held
        });
        self.control_fresh
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    fn keep_reached(&self, home: &Path, text: Option<String>, control: pw_license::Control, now: u64) {
        match text {
            Some(t) => self.keep_control(home, &t, control, now),
            None => {
                // No signed text to keep (the owner published none yet): remember the reach only.
                let _ = std::fs::remove_file(control_file(home));
                let _ = std::fs::write(control_at_file(home), now.to_string());
                *lock(&self.control) = Some(ControlState {
                    control,
                    reached_at: now,
                });
                self.control_fresh
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    pub(crate) fn control_fresh(&self) -> bool {
        self.control_fresh.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn key(&self) -> Option<[u8; 32]> {
        *lock(&self.key)
    }

    fn forget(&self) {
        *lock(&self.cache) = None;
    }

    fn verdict(&self, home: &Path, key: &[u8; 32], user: &str, now: u64) -> Result<License, LicenseError> {
        if let Some((who, at, verdict)) = lock(&self.cache).as_ref()
            && who == user
            && at.elapsed() < RECHECK
        {
            // Honour expiry even within the recheck window: a licence that has run out since it was
            // cached must stop working at once, not keep working for up to RECHECK longer.
            if let Ok(license) = verdict
                && let Some(exp) = license.expires
                && now >= exp
            {
                return Err(LicenseError::Expired { at: exp });
            }
            return verdict.clone();
        }
        let verdict = match std::fs::read_to_string(file(home)) {
            Ok(text) => pw_license::verify(key, &text, user, now)
                .and_then(|l| self.control_check(home, key, &l, now).map(|()| l)),
            Err(_) => Err(LicenseError::Malformed),
        };
        *lock(&self.cache) = Some((user.to_string(), std::time::Instant::now(), verdict.clone()));
        verdict
    }
}

fn blank(state: &'static str, user: Option<String>) -> LicenseStatus {
    LicenseStatus {
        state,
        user_id: user,
        name: None,
        licensed_user: None,
        expires: None,
        message: None,
        license_id: None,
        reports: CHECKIN_URL.is_some(),
    }
}

fn status_of(user: &str, verdict: Result<License, LicenseError>, has_file: bool) -> LicenseStatus {
    let mut s = blank("valid", Some(user.to_string()));
    match verdict {
        Ok(l) => {
            s.name = Some(l.name);
            s.expires = l.expires;
            s.license_id = l.id;
        }
        Err(_) if !has_file => s.state = "missing",
        Err(e) => {
            s.message = Some(e.to_string());
            match e {
                LicenseError::Expired { at } => {
                    s.state = "expired";
                    s.expires = Some(at);
                }
                LicenseError::WrongAccount { licensed } => {
                    s.state = "wrongAccount";
                    s.licensed_user = Some(licensed);
                }
                LicenseError::Revoked { .. } => s.state = "revoked",
                LicenseError::Unchecked => s.state = "unchecked",
                _ => s.state = "invalid",
            }
        }
    }
    s
}

impl Core {
    /// The time a licence is judged at: never earlier than BRAIN's own clock (from its responses,
    /// which the computer's clock cannot move) nor than this data folder has seen.
    pub(crate) fn trusted_now(&self) -> u64 {
        let local = guarded_now(self.home());
        match self.session().client().server_now() {
            // Never earlier than BRAIN says: setting the computer's clock back changes nothing.
            Some(brain) if brain > local => {
                let _ = std::fs::write(seen_file(self.home()), brain.to_string());
                brain
            }
            _ => local,
        }
    }

    /// Every gated command passes here: the signed-in account (as BRAIN confirmed it) needs a
    /// licence (when the build asks for one).
    pub(crate) fn license_check(&self, user: &str) -> CmdResult<()> {
        let gate = self.license_gate();
        let Some(key) = gate.key() else {
            return Ok(());
        };
        let now = self.trusted_now();
        gate.verdict(self.home(), &key, user, now)
            .map(|_| ())
            .map_err(|e| CommandError::new("unlicensed", e.to_string()))
    }

    /// The account BRAIN confirms is signed in: a session read back from the keychain is checked
    /// with BRAIN once, so an edited record cannot borrow another account's licence.
    pub(crate) async fn licensed_user(&self, cap_user: &str) -> CmdResult<String> {
        if !self.license_gate().required() {
            return Ok(cap_user.to_string());
        }
        Ok(self.session().confirm_user().await?)
    }

    pub async fn license_status(&self) -> LicenseStatus {
        let gate = self.license_gate();
        let user = match self.session().state() {
            SessionState::Active(a) => Some(a.user_id),
            _ => None,
        };
        let Some(key) = gate.key() else {
            return blank("notRequired", user);
        };
        let Some(user) = user else {
            return blank("signedOut", None);
        };
        let user = match self.session().confirm_user().await {
            Ok(u) => u,
            Err(e) => {
                let mut s = blank("unverified", Some(user));
                s.message = Some(format!("BRAIN could not confirm the signed-in account: {e}"));
                return s;
            }
        };
        if !gate.control_fresh() {
            let now = self.trusted_now();
            if let Err(e) = gate.refresh_control(self.home(), now).await {
                tracing::info!("licence status: {e}");
            }
        }
        gate.forget();
        let verdict = gate.verdict(self.home(), &key, &user, self.trusted_now());
        status_of(&user, verdict, file(self.home()).exists())
    }

    /// Reads the owner's revocation list again, then the status.
    pub async fn license_refresh(&self) -> LicenseStatus {
        let now = self.trusted_now();
        if let Err(e) = self.license_gate().refresh_control(self.home(), now).await {
            let mut s = self.license_status().await;
            if s.state != "valid" && s.state != "notRequired" {
                s.message = Some(e);
            }
            return s;
        }
        self.license_status().await
    }

    /// Checks a pasted licence against the signed-in account (as BRAIN confirms it) and the owner's
    /// revocations, and keeps it only if it is good.
    pub async fn license_install(&self, text: &str) -> CmdResult<LicenseStatus> {
        let gate = self.license_gate();
        let Some(key) = gate.key() else {
            return Ok(self.license_status().await);
        };
        if !matches!(self.session().state(), SessionState::Active(_)) {
            return Err(CommandError::new("locked", "sign in to BRAIN first"));
        }
        let user = self.session().confirm_user().await?;
        if !gate.control_fresh() {
            let _ = gate.refresh_control(self.home(), self.trusted_now()).await;
        }
        let now = self.trusted_now();
        pw_license::verify(&key, text, &user, now)
            .and_then(|l| gate.control_check(self.home(), &key, &l, now).map(|()| l))
            .map_err(|e| CommandError::new("unlicensed", e.to_string()))?;
        let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let path = file(self.home());
        let tmp = path.with_extension("txt.tmp");
        std::fs::write(&tmp, format!("{compact}\n"))
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| CommandError::new("store", format!("could not save the licence: {e}")))?;
        gate.forget();
        Ok(self.license_status().await)
    }

    /// Keeps the revocation list current and reports in: every few hours while signed in (every
    /// few minutes while the list cannot be reached).
    pub async fn run_license_watch(self: std::sync::Arc<Self>) {
        tokio::time::sleep(Duration::from_secs(45)).await;
        loop {
            let mut wait = Duration::from_secs(3 * 3_600);
            if self.license_gate().required() && matches!(self.session().state(), SessionState::Active(_)) {
                let now = self.trusted_now();
                if let Err(e) = self.license_gate().refresh_control(self.home(), now).await {
                    tracing::info!("licence watch: {e}");
                    wait = Duration::from_secs(300);
                }
                if let Err(e) = self.check_in().await {
                    tracing::info!("check-in: {e}");
                }
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Reports this copy's use to the owner's check-in service (when the build names one): the
    /// licence (so the service can verify it), the account, app version and system.
    async fn check_in(&self) -> Result<(), String> {
        let Some(url) = CHECKIN_URL else {
            return Ok(());
        };
        let SessionState::Active(active) = self.session().state() else {
            return Ok(());
        };
        let Ok(text) = std::fs::read_to_string(file(self.home())) else {
            return Ok(());
        };
        let body = serde_json::json!({
            "license": text.trim(),
            "user": active.user_id,
            "install": install_id(self.home()),
            "version": self.license_gate().version(),
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        });
        let resp = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?
            .post(format!("{}/checkin", url.trim_end_matches('/')))
            .json(&body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            Ok(())
        } else {
            Err(format!("the check-in service answered {}", resp.status()))
        }
    }

    /// Whether this machine holds the licence signing key, so it can issue licences — the owner's
    /// machine, where `pitwall license keygen` wrote `license-signing.key` into the data folder.
    pub fn license_can_issue(&self) -> bool {
        signing_key_path(self.home()).exists()
    }

    /// Issues a licence for a BRAIN account, signed with this machine's key. `days` `None` never
    /// expires. The person pastes the returned text into Pitwall after signing in.
    pub fn license_issue(&self, user: &str, name: &str, days: Option<u32>) -> CmdResult<Issued> {
        let user = user.trim();
        let name = name.trim();
        if user.is_empty() {
            return Err(CommandError::new("invalid", "the BRAIN user id is required"));
        }
        let path = signing_key_path(self.home());
        let private = std::fs::read_to_string(&path).map_err(|e| {
            CommandError::new(
                "invalid",
                format!(
                    "no signing key at {} ({e}); make one with `pitwall license keygen`",
                    path.display()
                ),
            )
        })?;
        let issued = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let expires = days.map(|d| issued + u64::from(d) * 86_400);
        let license = License {
            v: 1,
            user: user.to_string(),
            name: name.to_string(),
            issued,
            expires,
            id: Some(pw_license::new_id().map_err(|e| CommandError::new("internal", e.to_string()))?),
        };
        let text = pw_license::issue(&private, &license)
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        crate::owner::remember_issued(self.home(), &license, &text)?;
        Ok(Issued {
            license: text,
            user: license.user,
            name: license.name,
            expires,
            id: license.id,
        })
    }
}

/// A freshly issued licence: the text to send, and who it is for.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issued {
    pub license: String,
    pub user: String,
    pub name: String,
    pub expires: Option<u64>,
    pub id: Option<String>,
}

/// What pressing Uninstall did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Uninstall {
    /// The system's uninstaller was started (the app should close so it can remove it).
    pub started: bool,
    /// What to do next, in words.
    pub message: String,
}

/// Starts this system's way of removing Pitwall, at the user's request. Windows runs the
/// installer's uninstaller; elsewhere the user is shown how (an app cannot remove itself there
/// without their password).
pub fn uninstall() -> Uninstall {
    let exe = std::env::current_exe().ok();
    if cfg!(windows) {
        if let Some(u) = exe
            .as_ref()
            .and_then(|e| e.parent())
            .map(|d| d.join("uninstall.exe"))
            .filter(|p| p.exists())
        {
            return match std::process::Command::new(&u).spawn() {
                Ok(_) => Uninstall {
                    started: true,
                    message: "The uninstaller is open; Pitwall closes so it can be removed.".into(),
                },
                Err(e) => Uninstall {
                    started: false,
                    message: format!(
                        "Could not start the uninstaller ({e}). Remove Pitwall in Settings → Apps."
                    ),
                },
            };
        }
        return Uninstall {
            started: false,
            message: "Remove Pitwall in Windows Settings → Apps → Installed apps.".into(),
        };
    }
    if cfg!(target_os = "macos") {
        return Uninstall {
            started: false,
            message: "Quit Pitwall, then drag Pitwall from Applications to the Bin.".into(),
        };
    }
    if let Ok(image) = std::env::var("APPIMAGE") {
        return Uninstall {
            started: false,
            message: format!("Quit Pitwall, then delete {image}."),
        };
    }
    Uninstall {
        started: false,
        message: "Quit Pitwall, then remove it with your package manager (for example `sudo apt remove pitwall` or `sudo dnf remove pitwall`).".into(),
    }
}
