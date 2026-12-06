//! The tag Pitwall puts on every alpha it simulates, so they can be found on BRAIN (and in a
//! SuperAlpha selection, `in(tags, "pitwall_kavo")`). Three ways: `pitwall_<handle>` (the default;
//! the handle is short and readable, made once per installation, and yours to change), plain
//! `pitwall`, or tags of your own (up to five).

use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Result, Store, StoreError, now_ms};

/// Every Pitwall tag starts with this.
pub const PREFIX: &str = "pitwall_";
/// The plain tag.
pub const PLAIN: &str = "pitwall";
const HANDLE_KEY: &str = "tag.handle";
const ENABLED_KEY: &str = "tag.enabled";
const MODE_KEY: &str = "tag.mode";
const CUSTOM_KEY: &str = "tag.custom";
/// At most this many tags of your own.
pub const MAX_CUSTOM: usize = 5;
/// A failed tag is tried again after this long, at most [`MAX_ATTEMPTS`] times.
const RETRY_AFTER_MS: i64 = 10 * 60_000;
pub const MAX_ATTEMPTS: i64 = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagState {
    /// The first tag new alphas get (`pitwall_<handle>`, `pitwall`, or your first own tag).
    pub tag: String,
    /// Every tag new alphas get.
    pub tags: Vec<String>,
    /// `handle`, `plain` or `custom`.
    pub mode: String,
    pub handle: String,
    /// Your own tags (kept when another mode is chosen).
    pub custom: Vec<String>,
    pub enabled: bool,
    pub tagged: u64,
    /// Simulated alphas still to tag (failures being retried included).
    pub pending: u64,
    /// Ones that failed every attempt.
    pub failed: u64,
}

/// A readable handle from a seed: consonant-vowel pairs, such as `kavo`.
fn handle_from(seed: &[u8]) -> String {
    const C: &[u8] = b"bdfgklmnprstvz";
    const V: &[u8] = b"aeiou";
    let h = Sha256::digest(seed);
    let mut out = String::new();
    for i in 0..2 {
        out.push(C[h[2 * i] as usize % C.len()] as char);
        out.push(V[h[2 * i + 1] as usize % V.len()] as char);
    }
    out
}

/// Whether a tag of your own is acceptable: 1 to 40 letters, digits, `_` or `-`.
pub fn valid_custom(tag: &str) -> bool {
    (1..=40).contains(&tag.len())
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether a handle is acceptable: 2 to 12 lowercase letters, digits or `_`.
pub fn valid_handle(h: &str) -> bool {
    (2..=12).contains(&h.len())
        && h.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Store {
    /// This installation's handle, made on first use.
    pub fn tag_handle(&self) -> Result<String> {
        if let Some(h) = self.meta(HANDLE_KEY)?.filter(|h| valid_handle(h)) {
            return Ok(h);
        }
        let seed = format!(
            "{}|{}|{:?}",
            now_ms(),
            std::process::id(),
            std::time::SystemTime::now()
        );
        let h = handle_from(seed.as_bytes());
        self.set_meta(HANDLE_KEY, &h)?;
        Ok(h)
    }

    /// The first tag alphas simulated here get (the one a SuperAlpha selection names).
    pub fn pitwall_tag(&self) -> Result<String> {
        Ok(self
            .pitwall_tags()?
            .into_iter()
            .next()
            .unwrap_or_else(|| PLAIN.to_string()))
    }

    /// `handle` (the default), `plain` or `custom`.
    pub fn tag_mode(&self) -> Result<String> {
        Ok(match self.meta(MODE_KEY)?.as_deref() {
            Some("plain") => "plain".into(),
            Some("custom") if !self.custom_tags()?.is_empty() => "custom".into(),
            _ => "handle".into(),
        })
    }

    /// Your own tags, as saved.
    pub fn custom_tags(&self) -> Result<Vec<String>> {
        Ok(self
            .meta(CUSTOM_KEY)?
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|t| valid_custom(t))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Every tag alphas simulated here get, by the mode chosen.
    pub fn pitwall_tags(&self) -> Result<Vec<String>> {
        Ok(match self.tag_mode()?.as_str() {
            "plain" => vec![PLAIN.to_string()],
            "custom" => self.custom_tags()?,
            _ => vec![format!("{PREFIX}{}", self.tag_handle()?)],
        })
    }

    /// Chooses how alphas are tagged; `custom` with tags of your own (1 to 40 letters, digits, `_`
    /// or `-` each, up to five). Alphas tagged before keep their tags.
    pub fn set_tag_mode(&self, mode: &str, custom: Option<&[String]>) -> Result<()> {
        if let Some(list) = custom {
            let list: Vec<String> = list
                .iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            if list.len() > MAX_CUSTOM || list.iter().any(|t| !valid_custom(t)) {
                return Err(StoreError::Invalid(format!(
                    "up to {MAX_CUSTOM} tags, each 1 to 40 letters, digits, _ or -"
                )));
            }
            let mut unique = list.clone();
            unique.dedup();
            self.set_meta(CUSTOM_KEY, &unique.join(","))?;
        }
        match mode {
            "handle" | "plain" => self.set_meta(MODE_KEY, mode),
            "custom" => {
                if self.custom_tags()?.is_empty() {
                    return Err(StoreError::Invalid("give at least one tag of your own".into()));
                }
                self.set_meta(MODE_KEY, mode)
            }
            other => Err(StoreError::Invalid(format!(
                "unknown tag mode {other}: handle, plain or custom"
            ))),
        }
    }

    /// Chooses the handle (alphas tagged before keep their tag).
    pub fn set_tag_handle(&self, handle: &str) -> Result<String> {
        let h = handle.trim().to_ascii_lowercase();
        let h = h.strip_prefix(PREFIX).unwrap_or(&h).to_string();
        if !valid_handle(&h) {
            return Err(StoreError::Invalid(
                "a handle is 2 to 12 lowercase letters, digits or _".into(),
            ));
        }
        self.set_meta(HANDLE_KEY, &h)?;
        Ok(h)
    }

    pub fn tagging_enabled(&self) -> Result<bool> {
        Ok(self.meta(ENABLED_KEY)?.as_deref() != Some("false"))
    }

    pub fn set_tagging_enabled(&self, on: bool) -> Result<()> {
        self.set_meta(ENABLED_KEY, if on { "true" } else { "false" })
    }

    /// Alphas Pitwall simulated that do not carry its tag yet, with the tags they have (from their
    /// last sync), oldest first. Imported trials are not Pitwall's.
    pub fn untagged_alphas(&self, limit: u32) -> Result<Vec<(String, Vec<String>)>> {
        let tag = self.pitwall_tag()?;
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT t.alpha_id, a.tags_json
             FROM trial t
             LEFT JOIN alpha a ON a.alpha_id = t.alpha_id
             LEFT JOIN alpha_tag g ON g.alpha_id = t.alpha_id
             WHERE t.state = 'done' AND t.alpha_id IS NOT NULL AND t.origin <> 'import'
               AND (g.alpha_id IS NULL
                    OR (g.state = 'failed' AND g.attempts < ?1 AND g.at < ?2))
               AND (a.tags_json IS NULL OR a.tags_json NOT LIKE ?3)
             ORDER BY t.created_at
             LIMIT ?4",
        )?;
        let rows = stmt
            .query_map(
                params![
                    MAX_ATTEMPTS,
                    now_ms() - RETRY_AFTER_MS,
                    format!("%\"{tag}\"%"),
                    limit
                ],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(id, tags)| {
                let tags = tags
                    .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
                    .unwrap_or_default();
                (id, tags)
            })
            .collect())
    }

    /// Records a tag put on BRAIN (with the alpha's tags as they are now), or an attempt that failed.
    pub fn record_tag(
        &self,
        alpha_id: &str,
        tag: &str,
        outcome: std::result::Result<&[String], &str>,
    ) -> Result<()> {
        let conn = self.conn();
        match outcome {
            Ok(tags) => {
                conn.execute(
                    "INSERT INTO alpha_tag (alpha_id, tag, state, attempts, error, at) VALUES (?1, ?2, 'done', 1, NULL, ?3)
                     ON CONFLICT (alpha_id) DO UPDATE SET tag = ?2, state = 'done', attempts = attempts + 1, error = NULL, at = ?3",
                    params![alpha_id, tag, now_ms()],
                )?;
                conn.execute(
                    "UPDATE alpha SET tags_json = ?2 WHERE alpha_id = ?1",
                    params![
                        alpha_id,
                        serde_json::to_string(tags).unwrap_or_else(|_| "[]".into())
                    ],
                )?;
            }
            Err(error) => {
                conn.execute(
                    "INSERT INTO alpha_tag (alpha_id, tag, state, attempts, error, at) VALUES (?1, ?2, 'failed', 1, ?3, ?4)
                     ON CONFLICT (alpha_id) DO UPDATE SET tag = ?2, state = 'failed', attempts = attempts + 1, error = ?3, at = ?4",
                    params![alpha_id, tag, error, now_ms()],
                )?;
            }
        }
        Ok(())
    }

    pub fn tag_state(&self) -> Result<TagState> {
        let handle = self.tag_handle()?;
        let tags = self.pitwall_tags()?;
        let tag = tags.first().cloned().unwrap_or_else(|| PLAIN.to_string());
        let (tagged, failed): (i64, i64) = self.read().query_row(
            "SELECT COALESCE(SUM(state = 'done'), 0), COALESCE(SUM(state = 'failed' AND attempts >= ?1), 0) FROM alpha_tag",
            params![MAX_ATTEMPTS],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let pending = self.untagged_alphas(10_000)?.len() as u64;
        Ok(TagState {
            tag,
            tags,
            mode: self.tag_mode()?,
            handle,
            custom: self.custom_tags()?,
            enabled: self.tagging_enabled()?,
            tagged: tagged as u64,
            pending,
            failed: failed as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_your_own_tags() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        assert!(store.pitwall_tag().unwrap().starts_with(PREFIX));
        store.set_tag_mode("plain", None).unwrap();
        assert_eq!(store.pitwall_tags().unwrap(), vec!["pitwall".to_string()]);
        assert!(store.set_tag_mode("custom", None).is_err(), "no own tags yet");
        store
            .set_tag_mode("custom", Some(&["research-q4".into(), "team_a".into()]))
            .unwrap();
        assert_eq!(
            store.pitwall_tags().unwrap(),
            vec!["research-q4".to_string(), "team_a".to_string()]
        );
        let s = store.tag_state().unwrap();
        assert_eq!((s.mode.as_str(), s.tag.as_str()), ("custom", "research-q4"));
        assert!(store.set_tag_mode("custom", Some(&["bad tag!".into()])).is_err());
        store.set_tag_mode("handle", None).unwrap();
        assert!(store.pitwall_tag().unwrap().starts_with(PREFIX));
        assert_eq!(
            store.custom_tags().unwrap().len(),
            2,
            "your tags are kept for later"
        );
    }

    #[test]
    fn handles_are_short_readable_and_kept() {
        let h = handle_from(b"seed");
        assert_eq!(h.len(), 4);
        assert!(valid_handle(&h));
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        let first = store.pitwall_tag().unwrap();
        assert!(first.starts_with("pitwall_") && first.len() == 12, "{first}");
        assert_eq!(store.pitwall_tag().unwrap(), first, "made once");
        assert_eq!(store.set_tag_handle("pitwall_Lab2").unwrap(), "lab2");
        assert_eq!(store.pitwall_tag().unwrap(), "pitwall_lab2");
        assert!(store.set_tag_handle("no spaces").is_err());
        assert!(store.tagging_enabled().unwrap());
        store.set_tagging_enabled(false).unwrap();
        assert!(!store.tagging_enabled().unwrap());
    }
}
