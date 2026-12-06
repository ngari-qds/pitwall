//! One BRAIN account per device.
//!
//! The first account that signs in on a device owns it, for good. The binding is written to several
//! independent places: the OS credential store, the session folder, and any extra files the app adds
//! (the desktop app and CLI add one in the user's configuration folder). While **any** of them
//! still holds a binding, it is enforced, so losing or deleting one copy does not free the device.
//!
//! Bindings are kept per BRAIN host ("realm"), so a local mock BRAIN used for testing never binds
//! the real one.
//!
//! Enforcement happens twice. A different email is refused before anything is sent to BRAIN, and
//! a different BRAIN user id is refused right after authentication: that session is signed out
//! and nothing is stored.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::secrets::SecretStore;

/// Credential-store service holding the binding; the account is the realm.
pub const SERVICE_DEVICE: &str = "pitwall.device";
/// File name of the binding inside the session folder and the configuration folder.
pub const BINDING_FILE: &str = "device-binding.json";

/// The account this device belongs to, in one realm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    /// Normalised (trimmed, lower-case) BRAIN email.
    pub email: String,
    /// BRAIN user id, once known.
    pub user_id: Option<String>,
    /// Unix seconds.
    pub bound_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BindingFile {
    /// Realm (BRAIN host) → binding.
    #[serde(default)]
    realms: BTreeMap<String, Binding>,
}

/// Reads and writes the device binding for one realm.
pub struct DeviceLock {
    store: Arc<dyn SecretStore>,
    files: Vec<PathBuf>,
    realm: String,
}

impl std::fmt::Debug for DeviceLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceLock")
            .field("realm", &self.realm)
            .field("files", &self.files)
            .finish_non_exhaustive()
    }
}

/// The realm of a BRAIN base URL: its host, plus the port when it is not the default.
pub fn realm_of(base: &url::Url) -> String {
    let host = base.host_str().unwrap_or("unknown").to_ascii_lowercase();
    match base.port() {
        Some(p) => format!("{host}:{p}"),
        None => host,
    }
}

/// The per-user configuration folder Pitwall keeps its device binding in, besides the session
/// folder: `$XDG_CONFIG_HOME/pitwall` (or `~/.config/pitwall`) on Linux, `~/Library/Preferences/pitwall`
/// on macOS, `%APPDATA%\pitwall` on Windows.
pub fn default_config_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        var("APPDATA").map(|d| d.join("pitwall"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Preferences/pitwall"))
    } else {
        var("XDG_CONFIG_HOME")
            .map(|d| d.join("pitwall"))
            .or_else(|| var("HOME").map(|h| h.join(".config/pitwall")))
    }
}

/// An email shown without giving it away: the first two letters of the name and its last, the
/// first letter of the domain, and the top-level domain (`edrinveyl@gmail.com` → `ed•••l@g•••.com`).
/// Text that is not an email is masked the same way as a name.
pub fn mask_email(email: &str) -> String {
    let email = email.trim();
    let mask_part = |part: &str, keep_end: bool| -> String {
        let chars: Vec<char> = part.chars().collect();
        match chars.len() {
            0 => String::new(),
            1 | 2 => format!("{}•••", chars[0]),
            3 => format!("{}•••", chars[..2].iter().collect::<String>()),
            n => format!(
                "{}•••{}",
                chars[..2].iter().collect::<String>(),
                if keep_end {
                    chars[n - 1].to_string()
                } else {
                    String::new()
                }
            ),
        }
    };
    let Some((name, domain)) = email.rsplit_once('@') else {
        return mask_part(email, true);
    };
    let (host, tld) = domain.rsplit_once('.').unwrap_or((domain, ""));
    let host = host.chars().next().map(|c| format!("{c}•••")).unwrap_or_default();
    let tld = if tld.is_empty() {
        String::new()
    } else {
        format!(".{tld}")
    };
    format!("{}@{host}{tld}", mask_part(name, true))
}

fn normalise(email: &str) -> String {
    email.trim().to_lowercase()
}

impl DeviceLock {
    /// `files` are every file copy of the binding (the session folder's copy first).
    pub fn new(store: Arc<dyn SecretStore>, files: Vec<PathBuf>, realm: impl Into<String>) -> Self {
        Self {
            store,
            files,
            realm: realm.into(),
        }
    }

    pub fn realm(&self) -> &str {
        &self.realm
    }

    /// The binding, from whichever copies survive. When copies disagree, the oldest binding wins:
    /// a later, different one can only come from tampering.
    pub fn binding(&self) -> Option<Binding> {
        let mut found: Vec<Binding> = Vec::new();
        match self.store.get(SERVICE_DEVICE, &self.realm) {
            Ok(Some(raw)) => match serde_json::from_str::<Binding>(&raw) {
                Ok(b) => found.push(b),
                Err(e) => tracing::warn!("ignoring an unreadable device binding in the keychain: {e}"),
            },
            Ok(None) => {}
            Err(e) => tracing::warn!("cannot read the device binding from the keychain: {e}"),
        }
        for file in &self.files {
            if let Some(b) = read_file(file).realms.remove(&self.realm) {
                found.push(b);
            }
        }
        found.sort_by_key(|b| b.bound_at);
        let mut oldest = found.first()?.clone();
        // Fill in the user id from any copy of the same email that has it.
        if oldest.user_id.is_none() {
            oldest.user_id = found
                .iter()
                .filter(|b| b.email == oldest.email)
                .find_map(|b| b.user_id.clone());
        }
        Some(oldest)
    }

    /// Refuses an email that is not the device's account. Call before contacting BRAIN.
    pub fn check_email(&self, email: &str) -> Result<(), Binding> {
        match self.binding() {
            Some(b) if b.email != normalise(email) => Err(b),
            _ => Ok(()),
        }
    }

    /// Refuses a BRAIN user that is not the device's account. Call after authentication.
    pub fn check_user(&self, email: &str, user_id: &str) -> Result<(), Binding> {
        match self.binding() {
            Some(b) if b.email != normalise(email) => Err(b),
            Some(b) if b.user_id.as_deref().is_some_and(|u| u != user_id) => Err(b),
            _ => Ok(()),
        }
    }

    /// Records the binding everywhere it is kept. Re-binding the same account refreshes missing
    /// copies; it never replaces a different account.
    pub fn bind(&self, email: &str, user_id: &str, now: u64) {
        let binding = match self.binding() {
            Some(b) if b.email != normalise(email) => {
                tracing::error!("refusing to rebind a device that belongs to another account");
                return;
            }
            Some(mut b) => {
                b.user_id.get_or_insert_with(|| user_id.to_string());
                b
            }
            None => Binding {
                email: normalise(email),
                user_id: Some(user_id.to_string()),
                bound_at: now,
            },
        };
        match serde_json::to_string(&binding) {
            Ok(json) => {
                if let Err(e) = self.store.set(SERVICE_DEVICE, &self.realm, &json) {
                    tracing::warn!("could not record the device binding in the keychain: {e}");
                }
            }
            Err(e) => tracing::warn!("could not encode the device binding: {e}"),
        }
        for file in &self.files {
            let mut contents = read_file(file);
            contents.realms.insert(self.realm.clone(), binding.clone());
            if let Err(e) = write_file(file, &contents) {
                tracing::warn!("could not record the device binding in {}: {e}", file.display());
            }
        }
    }
}

fn read_file(path: &Path) -> BindingFile {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!(
                "ignoring an unreadable device binding file {}: {e}",
                path.display()
            );
            BindingFile::default()
        }),
        Err(_) => BindingFile::default(),
    }
}

fn write_file(path: &Path, contents: &BindingFile) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(contents).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryStore;

    fn lock(dir: &Path, store: Arc<MemoryStore>) -> DeviceLock {
        DeviceLock::new(
            store,
            vec![
                dir.join("session").join(BINDING_FILE),
                dir.join("config").join(BINDING_FILE),
            ],
            "api.worldquantbrain.com",
        )
    }

    #[test]
    fn the_first_account_owns_the_device_and_every_copy_enforces_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        let l = lock(dir.path(), store.clone());
        assert!(l.binding().is_none());
        assert!(l.check_email("anyone@example.com").is_ok());

        l.bind("Jane@Example.com ", "JD0001", 100);
        assert!(l.check_email("jane@example.com").is_ok());
        assert!(l.check_user("JANE@example.com", "JD0001").is_ok());
        assert_eq!(
            l.check_email("other@example.com").unwrap_err().email,
            "jane@example.com"
        );
        assert!(l.check_user("jane@example.com", "XX9999").is_err());

        // Losing the keychain copy and one file still leaves the device bound.
        store.delete(SERVICE_DEVICE, "api.worldquantbrain.com").unwrap();
        std::fs::remove_file(dir.path().join("session").join(BINDING_FILE)).unwrap();
        assert!(
            lock(dir.path(), store.clone())
                .check_email("other@example.com")
                .is_err()
        );

        // A rebind attempt for another account changes nothing.
        let l = lock(dir.path(), store.clone());
        l.bind("other@example.com", "OT0001", 200);
        assert_eq!(l.binding().unwrap().email, "jane@example.com");
        // And signing in again as the owner restores the missing copies.
        l.bind("jane@example.com", "JD0001", 300);
        assert!(
            store
                .get(SERVICE_DEVICE, "api.worldquantbrain.com")
                .unwrap()
                .is_some()
        );
        assert!(dir.path().join("session").join(BINDING_FILE).exists());
    }

    #[test]
    fn a_tampered_copy_loses_to_the_oldest_binding() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        lock(dir.path(), store.clone()).bind("jane@example.com", "JD0001", 100);
        let forged = BindingFile {
            realms: [(
                "api.worldquantbrain.com".to_string(),
                Binding {
                    email: "mallory@example.com".into(),
                    user_id: Some("MA0001".into()),
                    bound_at: 900,
                },
            )]
            .into(),
        };
        write_file(&dir.path().join("config").join(BINDING_FILE), &forged).unwrap();
        let l = lock(dir.path(), store);
        assert_eq!(l.binding().unwrap().email, "jane@example.com");
        assert!(l.check_email("mallory@example.com").is_err());
    }

    #[test]
    fn realms_are_separate_and_emails_are_masked() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::default());
        lock(dir.path(), store.clone()).bind("jane@example.com", "JD0001", 100);
        let mock = DeviceLock::new(
            store,
            vec![dir.path().join("config").join(BINDING_FILE)],
            "127.0.0.1:8787",
        );
        assert!(mock.check_email("researcher@example.com").is_ok());
        assert_eq!(
            realm_of(&url::Url::parse("https://api.worldquantbrain.com").unwrap()),
            "api.worldquantbrain.com"
        );
        assert_eq!(
            realm_of(&url::Url::parse("http://127.0.0.1:8787").unwrap()),
            "127.0.0.1:8787"
        );
        assert_eq!(mask_email("jane.doe@example.com"), "ja•••e@e•••.com");
        assert_eq!(mask_email("jo@example.com"), "j•••@e•••.com");
    }
}
