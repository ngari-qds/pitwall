//! Model lists, remembered for a while per service and key, so saving a setting or testing a
//! provider does not ask every service for its models again. A different address or key is a
//! different entry (the key itself is not kept, only a hash of it); failures are not remembered.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::types::ModelInfo;

/// How long a hosted service's list is reused.
pub const REMOTE_TTL: Duration = Duration::from_secs(600);
/// How long a local runtime's list is reused (models are pulled and removed more often).
pub const LOCAL_TTL: Duration = Duration::from_secs(15);

/// Each entry's list, with when it was fetched.
type Lists = HashMap<String, (Instant, Vec<ModelInfo>)>;

static LISTS: LazyLock<Mutex<Lists>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The entry for a service at `base` reached with `key`.
pub fn entry(kind: &str, base: &str, key: Option<&str>) -> String {
    let mut h = DefaultHasher::new();
    key.unwrap_or_default().trim().hash(&mut h);
    format!("{kind}|{base}|{:x}", h.finish())
}

pub fn get(entry: &str, ttl: Duration) -> Option<Vec<ModelInfo>> {
    let lists = LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    lists
        .get(entry)
        .filter(|(at, _)| at.elapsed() < ttl)
        .map(|(_, l)| l.clone())
}

pub fn put(entry: String, list: &[ModelInfo]) {
    let mut lists = LISTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    lists.insert(entry, (Instant::now(), list.to_vec()));
}

/// Forgets every remembered list (the next listing asks each service again).
pub fn forget() {
    LISTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}
