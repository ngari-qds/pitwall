//! Where secrets live. Never in plain files, never in pickles.

use std::collections::HashMap;
use std::sync::Mutex;

/// Keychain service names. The account is the BRAIN email.
pub const SERVICE_PASSWORD: &str = "pitwall.brain";
pub const SERVICE_TOKEN: &str = "pitwall.brain.token";

#[derive(Debug, thiserror::Error)]
#[error("secret store: {0}")]
pub struct StoreError(pub String);

/// A credential store keyed by `(service, account)`.
pub trait SecretStore: Send + Sync {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, StoreError>;
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), StoreError>;
    /// Deleting a missing entry is not an error.
    fn delete(&self, service: &str, account: &str) -> Result<(), StoreError>;
}

/// In-memory store for tests and for "don't remember me" sessions.
#[derive(Debug, Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<(String, String), String>>,
}

impl MemoryStore {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), String>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .map()
            .get(&(service.to_string(), account.to_string()))
            .cloned())
    }
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), StoreError> {
        self.map()
            .insert((service.to_string(), account.to_string()), secret.to_string());
        Ok(())
    }
    fn delete(&self, service: &str, account: &str) -> Result<(), StoreError> {
        self.map().remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

/// The operating system's credential store.
#[cfg(feature = "os-keychain")]
#[derive(Debug, Default, Clone, Copy)]
pub struct KeychainStore;

#[cfg(feature = "os-keychain")]
impl SecretStore for KeychainStore {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, StoreError> {
        let entry = keyring::Entry::new(service, account).map_err(|e| StoreError(e.to_string()))?;
        match entry.get_password() {
            Ok(s) => Ok(Some(s)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), StoreError> {
        keyring::Entry::new(service, account)
            .and_then(|e| e.set_password(secret))
            .map_err(|e| StoreError(e.to_string()))
    }
    fn delete(&self, service: &str, account: &str) -> Result<(), StoreError> {
        let entry = keyring::Entry::new(service, account).map_err(|e| StoreError(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }
}
