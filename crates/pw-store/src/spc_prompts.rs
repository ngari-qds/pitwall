//! Prompts for the SPC competition, where an LLM turns a written thesis into a long/short portfolio
//! of global equities. Each prompt is kept with the last output its model gave and that output's
//! instruments: new prompts are checked against the old ones (the same text twice is refused) and
//! coverage across all of them can be counted.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Result, SqlResultExt, Store, StoreError, from_json, new_id, now_ms, to_json};

/// One prompt as kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcPrompt {
    pub id: String,
    pub name: String,
    /// The idea in a sentence.
    pub thesis: String,
    pub prompt_text: String,
    /// The region it targets (Americas, EMEA, APAC), if one.
    pub region: Option<String>,
    /// The sector it targets (one of the eleven), if one.
    pub sector: Option<String>,
    pub frequency: String,
    pub weight: f64,
    /// `you`, `ai`.
    pub source: String,
    /// The last output, as a JSON array in the competition's format.
    pub output_json: Option<String>,
    /// What the last output's check found wrong.
    pub problems: Vec<String>,
    /// The model family and version that produced the output (`Claude`, `claude-…`).
    pub model: Option<String>,
    pub model_version: Option<String>,
    pub run_at: Option<i64>,
    /// `draft` (not run, or its output failed), `tested` (a valid output), `submitted`.
    pub status: String,
    pub submitted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What a prompt is written as, before it is kept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpcPromptDraft {
    /// An existing prompt to change; `None` adds one.
    pub id: Option<String>,
    pub name: String,
    pub thesis: String,
    pub prompt_text: String,
    pub region: Option<String>,
    pub sector: Option<String>,
    pub frequency: String,
    pub weight: f64,
    pub source: String,
}

/// One position of an output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcInstrument {
    pub isin: String,
    pub ticker: String,
    pub mic: String,
    pub company: String,
    pub confidence: f64,
    pub horizon: i64,
    pub ret: f64,
    /// Its GICS sector, when known.
    #[serde(default)]
    pub sector: Option<String>,
    /// What a listing check found: `listed`, `otherExchange`, `notFound` (`None`: not checked).
    #[serde(default)]
    pub listing: Option<String>,
    #[serde(default)]
    pub listing_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpcRunRecord {
    pub id: String,
    pub created_at: i64,
    pub provider: Option<String>,
    pub model_version: Option<String>,
    pub searched: Option<bool>,
    pub searches: Option<i64>,
    pub problems: Vec<String>,
    pub current_prompt: bool,
}

pub struct SpcRunOrigin<'a> {
    pub prompt_text: &'a str,
    pub provider: Option<&'a str>,
    pub searched: Option<bool>,
    pub searches: Option<u64>,
}

/// The same thesis written with other spacing or letter case is the same prompt.
pub fn fingerprint(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let normal: String = text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ");
    hex::encode(Sha256::digest(normal.as_bytes()))
}

const COLUMNS: &str = "id, name, thesis, prompt_text, region, sector, frequency, weight, source, output_json,
    problems_json, model, model_version, run_at, status, submitted_at, created_at, updated_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<SpcPrompt> {
    let problems: String = r.get(10)?;
    Ok(SpcPrompt {
        id: r.get(0)?,
        name: r.get(1)?,
        thesis: r.get(2)?,
        prompt_text: r.get(3)?,
        region: r.get(4)?,
        sector: r.get(5)?,
        frequency: r.get(6)?,
        weight: r.get(7)?,
        source: r.get(8)?,
        output_json: r.get(9)?,
        problems: serde_json::from_str(&problems).unwrap_or_default(),
        model: r.get(11)?,
        model_version: r.get(12)?,
        run_at: r.get(13)?,
        status: r.get(14)?,
        submitted_at: r.get(15)?,
        created_at: r.get(16)?,
        updated_at: r.get(17)?,
    })
}

impl Store {
    /// Keeps a new prompt, or a change to one. The same text as another prompt is refused, so
    /// nothing is submitted twice; a changed text loses its output (it has to be run again).
    pub fn save_spc_prompt(&self, d: &SpcPromptDraft) -> Result<SpcPrompt> {
        let text = d.prompt_text.trim();
        if text.is_empty() {
            return Err(StoreError::Invalid("the prompt has no text".into()));
        }
        if text.chars().count() > 10_000 {
            return Err(StoreError::Invalid(format!(
                "the prompt is {} characters; the competition takes at most 10,000",
                text.chars().count()
            )));
        }
        let name = d.name.trim();
        if name.is_empty() {
            return Err(StoreError::Invalid("the prompt needs a name".into()));
        }
        let frequency = if d.frequency.trim().is_empty() {
            "Weekly"
        } else {
            d.frequency.trim()
        };
        let weight = (d.weight.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let print = fingerprint(text);
        let now = now_ms();
        let clash: Option<(String, String)> = self
            .conn()
            .query_row(
                "SELECT id, name FROM spc_prompt WHERE fingerprint = ?1 AND deleted_at IS NULL",
                [&print],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((other, other_name)) = &clash
            && d.id.as_deref() != Some(other.as_str())
        {
            return Err(StoreError::Refused(format!(
                "the same prompt is already kept as \"{other_name}\" ({other})"
            )));
        }
        let id = match &d.id {
            Some(id) => {
                let before = self.spc_prompt(id)?;
                let changed = before.prompt_text != text;
                self.conn().execute(
                    "UPDATE spc_prompt SET name = ?2, thesis = ?3, prompt_text = ?4, region = ?5, sector = ?6,
                        frequency = ?7, weight = ?8, fingerprint = ?9, updated_at = ?10,
                        output_json = CASE WHEN ?11 THEN NULL ELSE output_json END,
                        problems_json = CASE WHEN ?11 THEN '[]' ELSE problems_json END,
                        model = CASE WHEN ?11 THEN NULL ELSE model END,
                        model_version = CASE WHEN ?11 THEN NULL ELSE model_version END,
                        run_at = CASE WHEN ?11 THEN NULL ELSE run_at END,
                        status = CASE WHEN ?11 AND status != 'submitted' THEN 'draft' ELSE status END
                     WHERE id = ?1",
                    params![
                        id,
                        name,
                        d.thesis.trim(),
                        text,
                        d.region,
                        d.sector,
                        frequency,
                        weight,
                        print,
                        now,
                        changed
                    ],
                ).refusable()?;
                if changed {
                    self.conn()
                        .execute("DELETE FROM spc_instrument WHERE prompt_id = ?1", [id])?;
                }
                id.clone()
            }
            None => {
                let id = format!("SPC{}", &new_id()[16..]);
                self.conn().execute(
                    "INSERT INTO spc_prompt (id, name, thesis, prompt_text, region, sector, frequency, weight,
                        fingerprint, source, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
                    params![
                        id,
                        name,
                        d.thesis.trim(),
                        text,
                        d.region,
                        d.sector,
                        frequency,
                        weight,
                        print,
                        if d.source.is_empty() { "you" } else { d.source.as_str() },
                        now
                    ],
                ).refusable()?;
                id
            }
        };
        self.spc_prompt(&id)
    }

    pub fn spc_prompt(&self, id: &str) -> Result<SpcPrompt> {
        self.read()
            .query_row(
                &format!("SELECT {COLUMNS} FROM spc_prompt WHERE id = ?1 AND deleted_at IS NULL"),
                [id],
                row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("SPC prompt {id}")))
    }

    /// Every kept prompt, newest first.
    pub fn spc_prompts(&self) -> Result<Vec<SpcPrompt>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLUMNS} FROM spc_prompt WHERE deleted_at IS NULL ORDER BY created_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records what the prompt's model gave: the output, what its check found, the model, and the
    /// output's instruments (only when the output passed). A passing output makes the prompt
    /// `tested`; a failing one leaves it a `draft`.
    pub fn record_spc_output(
        &self,
        id: &str,
        output_json: &str,
        problems: &[String],
        model: Option<&str>,
        model_version: Option<&str>,
        instruments: &[SpcInstrument],
    ) -> Result<SpcPrompt> {
        self.record_spc_output_for(id, output_json, problems, model, model_version, instruments, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_spc_output_for(
        &self,
        id: &str,
        output_json: &str,
        problems: &[String],
        model: Option<&str>,
        model_version: Option<&str>,
        instruments: &[SpcInstrument],
        origin: Option<SpcRunOrigin<'_>>,
    ) -> Result<SpcPrompt> {
        let passed = problems.is_empty();
        self.tx(|tx| {
            let time = now_ms();
            let problems = to_json(problems)?;
            if let Some(origin) = origin {
                let current: Option<String> = tx.query_row(
                    "SELECT prompt_text FROM spc_prompt WHERE id = ?1 AND deleted_at IS NULL",
                    [id], |row| row.get(0),
                ).optional()?;
                if current.as_deref() != Some(origin.prompt_text) {
                    return Err(StoreError::Invalid("The prompt was edited during this run. Run the current version again.".into()));
                }
                tx.execute(
                    "INSERT INTO spc_prompt_run (run_id, prompt_id, prompt_text, created_at, provider, model_version, searched, searches, output_json, problems_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![new_id(), id, origin.prompt_text, time, origin.provider, model_version, origin.searched,
                        origin.searches.map(|value| value.min(i64::MAX as u64) as i64), output_json, problems],
                )?;
            }
            let n = tx.execute(
                "UPDATE spc_prompt SET output_json = ?2, problems_json = ?3, model = ?4, model_version = ?5,
                    run_at = ?6, updated_at = ?6,
                    status = CASE WHEN status = 'submitted' THEN status WHEN ?7 THEN 'tested' ELSE 'draft' END
                 WHERE id = ?1 AND deleted_at IS NULL",
                params![
                    id,
                    output_json,
                    problems,
                    model,
                    model_version,
                    time,
                    passed
                ],
            )?;
            if n == 0 {
                return Err(StoreError::NotFound(format!("SPC prompt {id}")));
            }
            tx.execute("DELETE FROM spc_instrument WHERE prompt_id = ?1", [id])?;
            if passed {
                for i in instruments {
                    tx.execute(
                        "INSERT OR REPLACE INTO spc_instrument (prompt_id, isin, ticker, mic, company, confidence, horizon, ret,
                            sector, listing, listing_detail)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![id, i.isin, i.ticker, i.mic, i.company, i.confidence, i.horizon, i.ret, i.sector, i.listing, i.listing_detail],
                    )?;
                }
            }
            Ok(())
        })?;
        self.spc_prompt(id)
    }

    pub fn spc_run_history(&self, id: &str) -> Result<Vec<SpcRunRecord>> {
        let conn = self.read();
        let mut query = conn.prepare(
            "SELECT r.run_id, r.created_at, r.provider, r.model_version, r.searched, r.searches, r.problems_json,
                    p.prompt_text = r.prompt_text
             FROM spc_prompt_run r JOIN spc_prompt p ON p.id = r.prompt_id
             WHERE r.prompt_id = ?1 AND p.deleted_at IS NULL
             ORDER BY r.created_at DESC, r.rowid DESC LIMIT 30",
        )?;
        let rows = query.query_map([id], |row| {
            let problems: String = row.get(6)?;
            Ok(SpcRunRecord {
                id: row.get(0)?, created_at: row.get(1)?, provider: row.get(2)?,
                model_version: row.get(3)?, searched: row.get(4)?, searches: row.get(5)?,
                problems: from_json(&problems).unwrap_or_default(), current_prompt: row.get(7)?,
            })
        })?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    pub fn set_studio_weight(&self, id: &str, weight: f64, run: &str) -> Result<()> {
        let count = self.conn().execute(
            "UPDATE spc_prompt SET weight = ?2, updated_at = ?4
             WHERE id = ?1 AND source = 'research-studio' AND status = 'tested' AND deleted_at IS NULL
             AND ?3 = (SELECT r.run_id FROM spc_prompt_run r WHERE r.prompt_id = ?1
                  AND r.prompt_text = spc_prompt.prompt_text AND r.created_at = spc_prompt.run_at
                  ORDER BY r.created_at DESC, r.rowid DESC LIMIT 1)",
            params![id, weight, run, now_ms()],
        )?;
        if count != 1 { return Err(StoreError::Refused("The reviewed SPC run has changed.".into())); }
        Ok(())
    }

    /// The raw output from a specific run of the current revision.
    pub fn spc_run_output(&self, id: &str, run_id: &str) -> Result<Option<String>> {
        Ok(self.read().query_row(
            "SELECT r.output_json FROM spc_prompt_run r JOIN spc_prompt p ON p.id = r.prompt_id
             WHERE p.id = ?1 AND r.run_id = ?2 AND r.prompt_text = p.prompt_text AND p.deleted_at IS NULL",
            params![id, run_id], |row| row.get(0),
        ).optional()?)
    }

    /// The instruments of every kept prompt's last passing output, by prompt.
    pub fn spc_instruments(&self) -> Result<Vec<(String, SpcInstrument)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT i.prompt_id, i.isin, i.ticker, i.mic, i.company, i.confidence, i.horizon, i.ret,
                    i.sector, i.listing, i.listing_detail
             FROM spc_instrument i JOIN spc_prompt p ON p.id = i.prompt_id
             WHERE p.deleted_at IS NULL ORDER BY i.prompt_id, i.isin",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    SpcInstrument {
                        isin: r.get(1)?,
                        ticker: r.get(2)?,
                        mic: r.get(3)?,
                        company: r.get(4)?,
                        confidence: r.get(5)?,
                        horizon: r.get(6)?,
                        ret: r.get(7)?,
                        sector: r.get(8)?,
                        listing: r.get(9)?,
                        listing_detail: r.get(10)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records each instrument's sector (`isin → sector`) for a prompt's output.
    pub fn set_spc_sectors(
        &self,
        prompt_id: &str,
        sectors: &std::collections::HashMap<String, String>,
    ) -> Result<()> {
        self.tx(|tx| {
            for (isin, sector) in sectors {
                tx.execute(
                    "UPDATE spc_instrument SET sector = ?3 WHERE prompt_id = ?1 AND isin = ?2",
                    params![prompt_id, isin, sector],
                )?;
            }
            Ok(())
        })
    }

    /// Records what a listing check found for an instrument of a prompt's output.
    pub fn set_spc_listing(&self, prompt_id: &str, isin: &str, listing: &str, detail: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE spc_instrument SET listing = ?3, listing_detail = ?4 WHERE prompt_id = ?1 AND isin = ?2",
            params![prompt_id, isin, listing, detail],
        )?;
        Ok(())
    }

    /// Marks a prompt as submitted by you (or back to what its output says).
    pub fn set_spc_submitted(&self, id: &str, submitted: bool) -> Result<SpcPrompt> {
        let now = now_ms();
        let n = self.conn().execute(
            "UPDATE spc_prompt SET
                status = CASE WHEN ?2 THEN 'submitted' WHEN output_json IS NOT NULL AND problems_json = '[]' THEN 'tested' ELSE 'draft' END,
                submitted_at = CASE WHEN ?2 THEN ?3 ELSE NULL END, updated_at = ?3
             WHERE id = ?1 AND deleted_at IS NULL",
            params![id, submitted, now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("SPC prompt {id}")));
        }
        self.spc_prompt(id)
    }

    /// Moves a prompt to the trash in one go; its text may then be used again.
    pub fn delete_spc_prompt(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE spc_prompt SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    /// Prompts kept since `since` (the competition takes at most 50 a day).
    pub fn spc_prompts_since(&self, since: i64) -> Result<i64> {
        Ok(self.read().query_row(
            "SELECT COUNT(*) FROM spc_prompt WHERE created_at >= ?1",
            [since],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn draft(text: &str) -> SpcPromptDraft {
        SpcPromptDraft {
            name: "FCF quality".into(),
            prompt_text: text.into(),
            frequency: "Weekly".into(),
            weight: 0.456,
            ..Default::default()
        }
    }

    #[test]
    fn prompts_are_kept_once_and_their_output_counts() {
        let s = Store::open_in_memory().unwrap();
        let p = s
            .save_spc_prompt(&draft("Buy firms with rising free cash flow."))
            .unwrap();
        assert_eq!((p.status.as_str(), p.weight), ("draft", 0.46));
        // The same text, spaced or cased otherwise, is the same prompt.
        assert!(matches!(
            s.save_spc_prompt(&draft("buy firms   with rising FREE cash flow.")),
            Err(StoreError::Refused(_))
        ));
        assert!(s.save_spc_prompt(&draft(&"x".repeat(10_001))).is_err());
        let i = SpcInstrument {
            isin: "US0378331005".into(),
            ticker: "AAPL".into(),
            mic: "XNAS".into(),
            company: "Apple Inc.".into(),
            confidence: 0.8,
            horizon: 20,
            ret: 0.04,
            sector: Some("Information Technology".into()),
            listing: None,
            listing_detail: None,
        };
        let t = s
            .record_spc_output(
                &p.id,
                "[]",
                &[],
                Some("Claude"),
                Some("claude-x"),
                std::slice::from_ref(&i),
            )
            .unwrap();
        assert_eq!(t.status, "tested");
        assert_eq!(s.spc_instruments().unwrap().len(), 1);
        s.set_spc_listing(&p.id, "US0378331005", "listed", "AAPL on XNAS")
            .unwrap();
        let mut sectors = std::collections::HashMap::new();
        sectors.insert("US0378331005".to_string(), "Health Care".to_string());
        s.set_spc_sectors(&p.id, &sectors).unwrap();
        let (_, kept) = &s.spc_instruments().unwrap()[0];
        assert_eq!(
            (kept.listing.as_deref(), kept.sector.as_deref()),
            (Some("listed"), Some("Health Care"))
        );
        // A failing output keeps it a draft and counts no instruments.
        let f = s
            .record_spc_output(&p.id, "[", &["not JSON".into()], None, None, &[i])
            .unwrap();
        assert_eq!((f.status.as_str(), f.problems.len()), ("draft", 1));
        assert!(s.spc_instruments().unwrap().is_empty());
        assert_eq!(s.set_spc_submitted(&p.id, true).unwrap().status, "submitted");
        // Changing the text drops the output: it must be run again.
        let mut edit = draft("Buy firms with rising free cash flow and falling debt.");
        edit.id = Some(p.id.clone());
        let e = s.save_spc_prompt(&edit).unwrap();
        assert!(e.output_json.is_none());
        s.delete_spc_prompt(&p.id).unwrap();
        assert!(s.spc_prompts().unwrap().is_empty());
        // Deleted, its text may be used again.
        s.save_spc_prompt(&draft("Buy firms with rising free cash flow and falling debt."))
            .unwrap();
    }
}
