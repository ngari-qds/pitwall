//! When an AI agent could not answer and the rules stood in: kept so the app can say so, the way
//! it reports other failures, instead of falling back in silence.

use serde::{Deserialize, Serialize};

use crate::{Result, Store, now_ms};

const KEY: &str = "ai.failures";
/// The most kept (the oldest go first).
const KEEP: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFailure {
    /// The agent (`Engineer`, `Strategist`, …).
    pub role: String,
    pub reason: String,
    pub at: i64,
}

impl Store {
    pub fn record_ai_failure(&self, role: &str, reason: &str) -> Result<()> {
        let mut all = self.ai_failures(0)?;
        all.push(AiFailure {
            role: role.into(),
            reason: reason.chars().take(400).collect(),
            at: now_ms(),
        });
        if all.len() > KEEP {
            let drop = all.len() - KEEP;
            all.drain(..drop);
        }
        self.set_meta(KEY, &serde_json::to_string(&all)?)
    }

    /// Failures after `since` (ms), oldest first.
    pub fn ai_failures(&self, since: i64) -> Result<Vec<AiFailure>> {
        let all: Vec<AiFailure> = match self.meta(KEY)? {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(all.into_iter().filter(|f| f.at > since).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_kept_and_read_from_a_time() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.ai_failures(0).unwrap().is_empty());
        s.record_ai_failure("Engineer", "401 invalid key").unwrap();
        let all = s.ai_failures(0).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].role, "Engineer");
        assert!(s.ai_failures(all[0].at).unwrap().is_empty());
    }
}
