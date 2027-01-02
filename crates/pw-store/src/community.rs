use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

const KEY: &str = "research.community_drafts";
const USED_EVIDENCE: &str = "research.community_used_evidence";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityChart {
    pub original: [f64; 3],
    pub variant: [f64; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDraft {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub updated_at: i64,
    #[serde(default)]
    pub chart: Option<CommunityChart>,
    #[serde(default)]
    pub chart_brief: Option<String>,
    #[serde(default)]
    pub published_at: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CommunityEdit {
    Save {
        id: Option<String>, kind: String, title: String, body: String,
        evidence: Option<String>, chart: Option<CommunityChart>,
        #[serde(rename = "chartBrief")]
        chart_brief: Option<String>,
    },
    Delete { id: String },
    MarkPublished { id: String },
}

fn words(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty()).map(str::to_lowercase).collect()
}

fn repeated(a: &str, b: &str) -> bool {
    let a = words(a);
    let b = words(b);
    if a == b {
        return true;
    }
    let left: std::collections::BTreeSet<_> = a.windows(3).collect();
    let right: std::collections::BTreeSet<_> = b.windows(3).collect();
    let same = left.intersection(&right).count();
    let total = left.len() + right.len() - same;
    total >= 12 && same * 100 >= total * 85
}

impl Store {
    pub fn community_drafts(&self, edit: Option<CommunityEdit>) -> Result<Vec<CommunityDraft>> {
        let Some(edit) = edit else {
            return self.meta(KEY)?.map_or_else(|| Ok(Vec::new()), |data| from_json(&data));
        };
        self.tx(|tx| {
            let data: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = ?1", [KEY], |row| row.get(0)).optional()?;
            let mut drafts: Vec<CommunityDraft> = data.map_or_else(|| Ok(Vec::new()), |data| from_json(&data))?;
            match edit {
                CommunityEdit::MarkPublished { id } => {
                    let draft = drafts.iter_mut().find(|draft| draft.id == id)
                        .ok_or_else(|| StoreError::Invalid("This Community draft was deleted.".into()))?;
                    draft.published_at.get_or_insert_with(now_ms);
                }
                CommunityEdit::Delete { id } => {
                    if drafts.iter().any(|draft| draft.id == id && draft.published_at.is_some()) {
                        return Err(StoreError::Invalid("Published posts are kept for duplicate checks.".into()));
                    }
                    drafts.retain(|draft| draft.id != id);
                }
                CommunityEdit::Save { id, kind, title, body, evidence, chart, chart_brief } => {
                    let title = title.trim();
                    let body = body.trim();
                    if title.is_empty() || title.chars().count() > 160 || body.is_empty() || body.chars().count() > 20_000
                        || !matches!(kind.as_str(), "question" | "tip" | "idea" | "discussion" | "feedback") {
                        return Err(StoreError::Invalid("Choose a draft type and enter a title and body within their limits.".into()));
                    }
                    if let Some(id) = &id {
                        let saved = drafts.iter().find(|draft| &draft.id == id)
                            .ok_or_else(|| StoreError::Invalid("This Community draft was deleted.".into()))?;
                        if saved.published_at.is_some() {
                            return Err(StoreError::Invalid("Published posts are kept as originally recorded.".into()));
                        }
                        drafts.retain(|draft| &draft.id != id);
                    }
                    if chart_brief.as_ref().is_some_and(|brief| brief.chars().count() > 3_000) {
                        return Err(StoreError::Invalid("The chart brief must fit in 3,000 characters.".into()));
                    }
                    if drafts.iter().any(|draft| words(&draft.title) == words(title) || repeated(&draft.body, body)) {
                        return Err(StoreError::Invalid("A saved Community draft already covers this text. Open it or choose a different research question.".into()));
                    }
                    if let Some(evidence) = evidence {
                        if id.is_some() || evidence.len() > 256 || evidence.is_empty() {
                            return Err(StoreError::Invalid("Invalid Community evidence reference.".into()));
                        }
                        let data: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = ?1", [USED_EVIDENCE], |row| row.get(0)).optional()?;
                        let mut used: std::collections::BTreeSet<String> = data.map_or_else(|| Ok(Default::default()), |data| from_json(&data))?;
                        if !used.insert(evidence) {
                            return Err(StoreError::Invalid("This topic or comparison has already been drafted. Choose a new research question.".into()));
                        }
                        tx.execute(
                            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                            params![USED_EVIDENCE, to_json(&used)?],
                        )?;
                    }
                    drafts.insert(0, CommunityDraft {
                        id: id.unwrap_or_else(new_id), kind, title: title.into(), body: body.into(), updated_at: now_ms(),
                        chart, chart_brief, published_at: None,
                    });
                }
            }
            tx.execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![KEY, to_json(&drafts)?],
            )?;
            Ok(drafts)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comparison_can_only_be_drafted_once() -> Result<()> {
        let store = Store::open_in_memory()?;
        let draft = |body: &str, evidence: Option<&str>| CommunityEdit::Save {
            id: None, kind: "tip".into(), title: "Smoothing comparison".into(), body: body.into(),
            evidence: evidence.map(str::to_owned), chart: None, chart_brief: None,
        };
        let original = store.community_drafts(Some(draft("Smoothing reduced turnover.", Some("evidence-1"))))?;
        assert!(store.community_drafts(Some(draft("SMOOTHING reduced turnover!", None))).is_err());
        store.community_drafts(Some(CommunityEdit::Delete { id: original[0].id.clone() }))?;
        assert!(store.community_drafts(Some(draft("A different wording.", Some("evidence-1")))).is_err());
        Ok(())
    }

    #[test]
    fn a_knowledge_post_can_keep_a_chart_brief_without_alpha_data() -> Result<()> {
        let store = Store::open_in_memory()?;
        let make = |title: &str, body: &str| CommunityEdit::Save {
            id: None, kind: "discussion".into(), title: title.into(), body: body.into(),
            evidence: Some("topic:point in time validation".into()),
            chart: None, chart_brief: Some("Diagram the observation and availability dates.".into()),
        };
        store.community_drafts(Some(make("Point-in-time validation", "Start with the availability date.")))?;
        let saved = store.community_drafts(None)?;
        assert!(saved[0].chart.is_none());
        assert_eq!(saved[0].chart_brief.as_deref(), Some("Diagram the observation and availability dates."));
        let id = saved[0].id.clone();
        assert!(store.community_drafts(Some(CommunityEdit::MarkPublished { id: id.clone() }))?[0].published_at.is_some());
        assert!(store.community_drafts(Some(CommunityEdit::Delete { id })).is_err());
        assert!(store.community_drafts(Some(make("Publication lags", "Check the timestamps as seen by each simulated rebalance."))).is_err());
        Ok(())
    }
}
