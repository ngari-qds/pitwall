use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

const KEY: &str = "research.community_drafts";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityDraft {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub updated_at: i64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CommunityEdit {
    Save { id: Option<String>, kind: String, title: String, body: String },
    Delete { id: String },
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
                CommunityEdit::Delete { id } => drafts.retain(|draft| draft.id != id),
                CommunityEdit::Save { id, kind, title, body } => {
                    let title = title.trim();
                    let body = body.trim();
                    if title.is_empty() || title.chars().count() > 160 || body.is_empty() || body.chars().count() > 20_000
                        || !matches!(kind.as_str(), "question" | "tip" | "idea" | "discussion" | "feedback") {
                        return Err(StoreError::Invalid("Choose a draft type and enter a title and body within their limits.".into()));
                    }
                    if let Some(id) = &id {
                        if !drafts.iter().any(|draft| &draft.id == id) {
                            return Err(StoreError::Invalid("This Community draft was deleted.".into()));
                        }
                        drafts.retain(|draft| &draft.id != id);
                    }
                    drafts.insert(0, CommunityDraft {
                        id: id.unwrap_or_else(new_id), kind, title: title.into(), body: body.into(), updated_at: now_ms(),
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
