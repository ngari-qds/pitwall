//! "Ask your records" (roadmap 10.4): full-text search over what you and the crew wrote, your
//! alphas and your simulations with their results, with the place each hit comes from so answers
//! can cite it. The index is derived data: it is rebuilt
//! from its source tables whenever their contents change (checked by a cheap fingerprint), so it
//! never disagrees with them and needs no triggers.

use serde::Serialize;

use crate::{Result, Store};

const FINGERPRINT_KEY: &str = "recall.fingerprint";

/// Each source: its kind, a query listing `(ref, at, title, body)`, and a fingerprint query that
/// changes whenever the source does.
const SOURCES: [(&str, &str, &str); 11] = [
    (
        "hypothesis",
        "SELECT id, updated_at, title, concat_ws(' ', idea, mechanism, counterparty, data_rationale, kill_criteria, status)
         FROM hypothesis",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM hypothesis",
    ),
    (
        "decision",
        "SELECT d.hypothesis_id, d.at, d.kind || ' · ' || h.title, d.rationale
         FROM decision d JOIN hypothesis h ON h.id = d.hypothesis_id",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(at), 0) FROM decision",
    ),
    (
        "note",
        "SELECT COALESCE(hypothesis_id, alpha_id, id), updated_at,
                CASE WHEN alpha_id IS NOT NULL THEN 'Note on ' || alpha_id ELSE 'Note' END, body_md
         FROM note",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM note",
    ),
    (
        "lesson",
        "SELECT id, updated_at, statement, status || ' · ' || source FROM lesson",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM lesson",
    ),
    (
        "mission",
        "SELECT id, updated_at, intent, concat_ws(' ', status, json_extract(plan_json, '$.title'),
                json_extract(plan_json, '$.summary'))
         FROM mission WHERE deleted_at IS NULL",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM mission",
    ),
    (
        "campaign",
        "SELECT id, updated_at, name, concat_ws(' ', objective, status, stop_reason)
         FROM campaign WHERE deleted_at IS NULL",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM campaign",
    ),
    (
        "journal",
        "SELECT COALESCE(campaign_id, mission_id, ''), at, kind || ' · ' || actor, message FROM journal",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) FROM journal",
    ),
    (
        "crew",
        "SELECT thread, created_at, from_role || ' to ' || to_role || ' · ' || kind, body FROM crew_message",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) FROM crew_message",
    ),
    (
        "template",
        "SELECT a.id, a.created_at, a.name, concat_ws(' ', a.template, a.rationale)
         FROM archetype a
         WHERE a.deleted_at IS NULL AND a.version = (SELECT MAX(version) FROM archetype b WHERE b.id = a.id)",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(created_at), 0) || ':' || COUNT(deleted_at) FROM archetype",
    ),
    (
        // Your alphas (the newest 20,000): code or SuperAlpha parts, name, tags, scope and figures.
        "alpha",
        "SELECT a.alpha_id, a.synced_at,
                a.alpha_id || ' · ' || COALESCE(a.region, '') || ' D' || COALESCE(a.delay, '') || ' ' ||
                COALESCE(a.universe, '') || ' · ' || COALESCE(a.status, ''),
                concat_ws(' ', a.code, a.selection, a.combo, a.name, a.category, a.color,
                          replace(replace(replace(a.tags_json, '[', ''), ']', ''), '\"', ''),
                          'Sharpe ' || printf('%.2f', m.sharpe), 'fitness ' || printf('%.2f', m.fitness),
                          'turnover ' || printf('%.1f%%', 100 * m.turnover), 'returns ' || printf('%.1f%%', 100 * m.returns))
         FROM alpha a LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
         ORDER BY a.date_created DESC LIMIT 20000",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(synced_at), 0) FROM alpha",
    ),
    (
        // Your simulations (the newest 20,000): expression, scope, state and result.
        "trial",
        "SELECT COALESCE(t.alpha_id, t.id), t.updated_at,
                'Simulation · ' || COALESCE(json_extract(t.settings_json, '$.region'), '') || ' D' ||
                COALESCE(json_extract(t.settings_json, '$.delay'), '') || ' ' ||
                COALESCE(json_extract(t.settings_json, '$.universe'), '') || ' · ' || t.state,
                concat_ws(' ', e.source_text, json_extract(t.settings_json, '$.neutralization'),
                          'decay ' || json_extract(t.settings_json, '$.decay'),
                          'Sharpe ' || printf('%.2f', m.sharpe), 'fitness ' || printf('%.2f', m.fitness),
                          'turnover ' || printf('%.1f%%', 100 * m.turnover),
                          json_extract(t.error_json, '$.message'), t.alpha_id)
         FROM trial t JOIN expression e ON e.id = t.expression_id
         LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
         ORDER BY t.created_at DESC LIMIT 20000",
        "SELECT COUNT(*) || ':' || COALESCE(MAX(updated_at), 0) FROM trial",
    ),
];

/// One place in your records that matches.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallHit {
    /// `hypothesis`, `decision`, `note`, `lesson`, `mission`, `campaign`, `journal`, `crew`,
    /// `template`, `alpha` or `trial`.
    pub kind: String,
    /// What to open: a hypothesis, mission, campaign, crew thread, template or alpha id (a
    /// simulation's alpha, or its own id while it has none).
    pub r#ref: String,
    /// Unix ms.
    pub at: i64,
    pub title: String,
    /// The matching passage, with the matched words in `[` `]`.
    pub snippet: String,
    /// The whole text (for an answer to quote), cut at 1,200 characters.
    pub text: String,
}

/// Words from a question, as an FTS5 query that cannot be malformed: each word quoted, the last
/// one also as a prefix. Very short words and common question words are left out.
fn fts_query(question: &str, any: bool) -> Option<String> {
    const SKIP: [&str; 24] = [
        "the", "a", "an", "and", "or", "of", "to", "in", "on", "for", "with", "what", "which", "who", "how",
        "why", "when", "did", "does", "do", "is", "are", "was", "my",
    ];
    let words: Vec<String> = question
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() > 1 && !SKIP.contains(&w.as_str()))
        .collect();
    if words.is_empty() {
        return None;
    }
    let n = words.len();
    let terms: Vec<String> = words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            if i + 1 == n && w.chars().count() >= 3 {
                // The last word may still be being typed: match it as a prefix too.
                format!("\"{w}\"*")
            } else {
                format!("\"{w}\"")
            }
        })
        .collect();
    Some(terms.join(if any { " OR " } else { " AND " }))
}

impl Store {
    /// Rebuilds the index when a source changed since the last build. Returns whether it rebuilt.
    pub fn refresh_recall(&self) -> Result<bool> {
        let mut conn = self.conn();
        let mut fingerprint = String::new();
        for (kind, _, fp) in SOURCES {
            let v: String = conn.query_row(fp, [], |r| r.get(0))?;
            fingerprint.push_str(kind);
            fingerprint.push('=');
            fingerprint.push_str(&v);
            fingerprint.push(';');
        }
        let stored: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [FINGERPRINT_KEY], |r| {
                r.get(0)
            })
            .ok();
        if stored.as_deref() == Some(fingerprint.as_str()) {
            return Ok(false);
        }
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM recall_fts", [])?;
        for (kind, list, _) in SOURCES {
            tx.execute(
                &format!(
                    "WITH src (r, a, t, b) AS ({list})
                     INSERT INTO recall_fts (kind, ref, at, title, body) SELECT ?1, r, a, t, b FROM src"
                ),
                [kind],
            )?;
        }
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [FINGERPRINT_KEY, &fingerprint],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// The places in your records that best match `question` (all its words, or any of them when
    /// none match all), best first.
    pub fn recall(&self, question: &str, limit: u32) -> Result<Vec<RecallHit>> {
        self.refresh_recall()?;
        for any in [false, true] {
            let Some(q) = fts_query(question, any) else {
                return Ok(Vec::new());
            };
            let conn = self.read();
            let mut stmt = conn.prepare(
                "SELECT kind, ref, at, title, snippet(recall_fts, -1, '[', ']', ' … ', 24), substr(body, 1, 1200)
                 FROM recall_fts WHERE recall_fts MATCH ?1
                 ORDER BY bm25(recall_fts, 0.0, 0.0, 0.0, 4.0, 1.0) LIMIT ?2",
            )?;
            let hits = stmt
                .query_map(rusqlite::params![q, limit.clamp(1, 100)], |r| {
                    Ok(RecallHit {
                        kind: r.get(0)?,
                        r#ref: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        at: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                        title: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                        snippet: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        text: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !hits.is_empty() {
                return Ok(hits);
            }
        }
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::ledger::HypothesisDraft;

    #[test]
    fn questions_become_safe_queries() {
        assert_eq!(
            fts_query("What did I try on volume?", false).as_deref(),
            Some("\"try\" AND \"volume\"*")
        );
        assert_eq!(fts_query("a \" OR NEAR( x", true).as_deref(), Some("\"near\"*"));
        assert_eq!(fts_query("?? !!", false), None);
    }

    #[test]
    fn finds_alphas_and_simulations_with_their_results() {
        use crate::ledger::{NewExpression, NewTrial, Origin, TrialKind};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        let alpha: pw_brain::Alpha = serde_json::from_value(serde_json::json!({
            "id": "AB12", "type": "REGULAR", "status": "ACTIVE", "dateCreated": "2026-01-02T00:00:00Z",
            "tags": ["pead"], "name": "Analyst drift",
            "settings": {
                "instrumentType": "EQUITY", "region": "EUR", "universe": "TOP2500", "delay": 1, "decay": 4,
                "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
            },
            "regular": {"code": "rank(ts_delta(est_eps, 21))"},
            "is": {"sharpe": 1.63, "fitness": 1.2, "turnover": 0.18, "returns": 0.07}
        }))
        .unwrap();
        store.upsert_alpha(&alpha, None).unwrap();
        let e = store
            .intern_expression(&NewExpression {
                canonical_hash: "h1".into(),
                family_hash: "f1".into(),
                canonical_text: "rank(ts_rank(volume, 5))".into(),
                source_text: "rank(ts_rank(volume, 5))".into(),
                ..NewExpression::default()
            })
            .unwrap();
        let t = store
            .record_trial(&NewTrial {
                hypothesis_id: None,
                expression_id: e,
                settings_json:
                    r#"{"region":"USA","delay":1,"universe":"TOP3000","neutralization":"INDUSTRY","decay":2}"#
                        .into(),
                request_hash: "r1".into(),
                kind: TrialKind::Selection,
                origin: Origin::Human,
                parent_trial_id: None,
                negation_of: None,
                capsule: serde_json::json!({}),
            })
            .unwrap();
        let hits = store.recall("est_eps EUR", 10).unwrap();
        assert_eq!((hits[0].kind.as_str(), hits[0].r#ref.as_str()), ("alpha", "AB12"));
        assert!(hits[0].text.contains("Sharpe 1.63"), "{}", hits[0].text);
        let sims = store.recall("ts_rank volume", 10).unwrap();
        let sim = sims.iter().find(|h| h.kind == "trial").unwrap();
        assert_eq!(sim.r#ref, t, "no alpha yet: the simulation itself");
        assert!(sim.title.contains("USA D1 TOP3000"), "{}", sim.title);
    }

    #[test]
    fn finds_hypotheses_and_notes_and_follows_changes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        let h = store
            .create_hypothesis(&HypothesisDraft {
                title: "Volume bursts revert".into(),
                idea: "Stocks with a sudden burst of trading give back part of the move".into(),
                mechanism: "Liquidity providers absorb forced trades".into(),
                ..HypothesisDraft::default()
            })
            .unwrap();
        store
            .add_note(Some(&h), None, "Tried ts_rank on volume over 5 days: weak in EUR")
            .unwrap();
        let hits = store.recall("volume burst", 10).unwrap();
        assert_eq!(hits[0].kind, "hypothesis");
        assert_eq!(hits[0].r#ref, h);
        assert!(hits[0].snippet.contains('['), "{}", hits[0].snippet);
        assert!(
            !hits.iter().any(|x| x.kind == "note"),
            "the note has no burst in it"
        );
        let volume = store.recall("volume", 10).unwrap();
        assert!(
            volume
                .iter()
                .any(|x| x.kind == "note" && x.r#ref == h && x.title == "Note")
        );
        // Any word, when no record has them all.
        assert!(!store.recall("volume zebra", 10).unwrap().is_empty());
        assert!(store.recall("zebra", 10).unwrap().is_empty());
        // A change is seen on the next question; nothing changed means no rebuild.
        assert!(!store.refresh_recall().unwrap());
        store
            .add_note(Some(&h), None, "Analyst revisions might explain it")
            .unwrap();
        assert_eq!(store.recall("analyst revisions", 10).unwrap().len(), 1);
    }
}
