//! The daily digest: once a day, at an hour you choose, what ran in the last 24 hours, what waits
//! to be submitted and the quota left, as a notice (and an OS notification if you allow them).

use chrono::{Local, Timelike};
use pw_store::Store;
use pw_store::campaigns::DayCounts;
use serde::{Deserialize, Serialize};

const KEY: &str = "digest.settings";
const LAST_KEY: &str = "digest.last";

/// Your digest settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DigestSettings {
    pub enabled: bool,
    /// The local hour (0–23) it is sent at, or soon after if the app was closed then.
    pub hour: u8,
}

impl Default for DigestSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            hour: 18,
        }
    }
}

pub fn settings(store: &Store) -> DigestSettings {
    store
        .meta(KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default()
}

pub fn set_settings(store: &Store, s: DigestSettings) -> pw_store::Result<DigestSettings> {
    let s = DigestSettings {
        hour: s.hour.min(23),
        ..s
    };
    store.set_meta(KEY, &serde_json::to_string(&s).unwrap_or_default())?;
    Ok(s)
}

/// The quota as the digest reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaLeft {
    pub remaining: Option<u32>,
    pub limit: Option<u32>,
}

/// One digest.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Digest {
    pub counts: DayCounts,
    pub quota: QuotaLeft,
    pub title: String,
    pub body: String,
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The digest for the 24 hours up to `now_ms`.
pub fn compose(store: &Store, now_ms: i64, quota: QuotaLeft) -> pw_store::Result<Digest> {
    let counts = store.day_counts(now_ms - DAY_MS)?;
    Ok(words(counts, quota))
}

fn words(counts: DayCounts, quota: QuotaLeft) -> Digest {
    let mut parts = Vec::new();
    if counts.sent == 0 {
        parts.push("No simulations in the last 24 hours.".to_string());
    } else {
        let mut s = format!(
            "{} simulation(s) sent, {} with a result",
            counts.sent, counts.done
        );
        if counts.failed > 0 {
            s.push_str(&format!(", {} failed", counts.failed));
        }
        s.push('.');
        parts.push(s);
    }
    if counts.ready > 0 {
        parts.push(format!(
            "{} unsubmitted alpha(s) pass BRAIN's checks: ready to submit.",
            counts.ready
        ));
    }
    if counts.running_campaigns > 0 {
        parts.push(format!("{} campaign(s) running.", counts.running_campaigns));
    }
    match (quota.remaining, quota.limit) {
        (Some(r), Some(l)) => parts.push(format!("Quota: {r} of {l} left today.")),
        (Some(r), None) => parts.push(format!("Quota: {r} left today.")),
        _ => {}
    }
    let title = if counts.ready > 0 {
        format!("Daily digest · {} ready to submit", counts.ready)
    } else {
        "Daily digest".to_string()
    };
    Digest {
        counts,
        quota,
        title,
        body: parts.join(" "),
    }
}

/// Whether today's digest is due now: enabled, past your hour, and not yet sent today (local).
pub fn due(store: &Store) -> bool {
    let s = settings(store);
    if !s.enabled {
        return false;
    }
    let now = Local::now();
    if now.hour() < u32::from(s.hour) {
        return false;
    }
    let today = now.format("%Y-%m-%d").to_string();
    store.meta(LAST_KEY).ok().flatten().as_deref() != Some(today.as_str())
}

/// Records that today's digest was sent.
pub fn mark_sent(store: &Store) -> pw_store::Result<()> {
    store.set_meta(LAST_KEY, &Local::now().format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_say_what_matters() {
        let d = words(
            DayCounts {
                sent: 40,
                done: 37,
                failed: 3,
                ready: 2,
                running_campaigns: 1,
            },
            QuotaLeft {
                remaining: Some(120),
                limit: Some(300),
            },
        );
        assert_eq!(d.title, "Daily digest · 2 ready to submit");
        assert!(
            d.body
                .contains("40 simulation(s) sent, 37 with a result, 3 failed."),
            "{}",
            d.body
        );
        assert!(d.body.contains("120 of 300 left"), "{}", d.body);
        let quiet = words(DayCounts::default(), QuotaLeft::default());
        assert_eq!(quiet.body, "No simulations in the last 24 hours.");
    }

    #[test]
    fn sent_once_a_day() {
        let store = Store::open_in_memory().unwrap();
        set_settings(
            &store,
            DigestSettings {
                enabled: true,
                hour: 0,
            },
        )
        .unwrap();
        assert!(due(&store));
        mark_sent(&store).unwrap();
        assert!(!due(&store));
        set_settings(
            &store,
            DigestSettings {
                enabled: false,
                hour: 0,
            },
        )
        .unwrap();
        assert!(!due(&store));
    }
}
